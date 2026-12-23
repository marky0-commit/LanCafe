use crate::config::{DEFAULT_TCP_PORT, DEFAULT_UDP_PORT};
use crate::error::{AppError, AppResult};
use crate::security::backup::PolicyBackupSnapshot;
use crate::security::policies::restore_lockdown_policies;
use crate::security::{LockExecutionMode, SecurityJournal, WinRegBackend};
use crate::service::SERVICE_NAME;
use std::path::Path;
use std::process::Command;

pub const FW_RULE_UDP: &str = "LanCafe Discovery (UDP-In)";
pub const FW_RULE_TCP: &str = "LanCafe Control (TCP-In)";
pub const RUN_KEY_PATH: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";
pub const RUN_VALUE_SERVER: &str = "LanCafeServer";

pub fn is_elevated() -> bool {
    unsafe {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

        let mut token: windows_sys::Win32::Foundation::HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elev = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut ret_len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            &mut elev as *mut _ as *mut _,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        );
        let _ = CloseHandle(token);
        ok != 0 && elev.TokenIsElevated != 0
    }
}

/// Optional elevated firewall rule setup scoped strictly to Private & Domain LAN profiles.
pub fn install_firewall_rules(exec_mode: LockExecutionMode, udp_port: u16, tcp_port: u16) -> AppResult<()> {
    if !exec_mode.is_live() {
        return Ok(());
    }
    let _ = Command::new("netsh")
        .args(["advfirewall", "firewall", "delete", "rule", &format!("name={FW_RULE_UDP}")])
        .output();
    let _ = Command::new("netsh")
        .args(["advfirewall", "firewall", "delete", "rule", &format!("name={FW_RULE_TCP}")])
        .output();

    let s1 = Command::new("netsh")
        .args([
            "advfirewall", "firewall", "add", "rule",
            &format!("name={FW_RULE_UDP}"),
            "dir=in", "action=allow", "protocol=UDP",
            &format!("localport={udp_port}"),
            "profile=private,domain",
        ])
        .status()?;
    let s2 = Command::new("netsh")
        .args([
            "advfirewall", "firewall", "add", "rule",
            &format!("name={FW_RULE_TCP}"),
            "dir=in", "action=allow", "protocol=TCP",
            &format!("localport={tcp_port}"),
            "profile=private,domain",
        ])
        .status()?;
    if !s1.success() || !s2.success() {
        return Err(AppError::Policy("Failed to add Windows Firewall rules (Admin required)".into()));
    }
    Ok(())
}

pub fn remove_firewall_rules(exec_mode: LockExecutionMode) {
    if !exec_mode.is_live() {
        return;
    }
    let _ = Command::new("netsh")
        .args(["advfirewall", "firewall", "delete", "rule", &format!("name={FW_RULE_UDP}")])
        .output();
    let _ = Command::new("netsh")
        .args(["advfirewall", "firewall", "delete", "rule", &format!("name={FW_RULE_TCP}")])
        .output();
}

pub fn register_server_autostart(exec_mode: LockExecutionMode, exe_path: &Path) -> AppResult<()> {
    if !exec_mode.is_live() {
        return Ok(());
    }
    use winreg::enums::*;
    use winreg::RegKey;
    let hkcu = RegKey::predef(HKEY_LOCAL_MACHINE);
    let (key, _) = hkcu.create_subkey(RUN_KEY_PATH)?;
    let cmd = format!("\"{}\" --server", exe_path.display());
    key.set_value(RUN_VALUE_SERVER, &cmd)?;
    Ok(())
}

pub fn register_client_service(exec_mode: LockExecutionMode, exe_path: &Path) -> AppResult<()> {
    if !exec_mode.is_live() {
        return Ok(());
    }
    let bin_path = format!("\"{}\" --client-service", exe_path.display());
    let _ = Command::new("sc").args(["stop", SERVICE_NAME]).output();
    let _ = Command::new("sc").args(["delete", SERVICE_NAME]).output();
    let status = Command::new("sc")
        .args([
            "create",
            SERVICE_NAME,
            &format!("binPath={bin_path}"),
            "start=auto",
            "DisplayName=LanCafe Client Service",
        ])
        .status()?;
    if !status.success() {
        return Err(AppError::Policy("Failed to register LanCafeClientSvc (Admin required)".into()));
    }
    let _ = Command::new("sc")
        .args(["failure", SERVICE_NAME, "reset=0", "actions=restart/1000/restart/1000/restart/1000"])
        .output();
    let _ = Command::new("sc").args(["start", SERVICE_NAME]).output();
    Ok(())
}

pub fn install_system_mode(exec_mode: LockExecutionMode, is_server: bool, udp_port: u16, tcp_port: u16) -> AppResult<()> {
    if !exec_mode.is_live() {
        return Ok(());
    }
    if !is_elevated() {
        return Err(AppError::Policy("System deployment requires Administrator privileges".into()));
    }
    let exe = std::env::current_exe()?;
    let u = if udp_port == 0 { DEFAULT_UDP_PORT } else { udp_port };
    let t = if tcp_port == 0 { DEFAULT_TCP_PORT } else { tcp_port };
    install_firewall_rules(exec_mode, u, t)?;
    if is_server {
        register_server_autostart(exec_mode, &exe)?;
    } else {
        register_client_service(exec_mode, &exe)?;
    }
    Ok(())
}

pub fn run_uninstall(exec_mode: LockExecutionMode, backup_path: &Path) -> AppResult<String> {
    let journal = SecurityJournal::new();
    if exec_mode.is_live() {
        let _ = Command::new("sc").args(["stop", SERVICE_NAME]).output();
        let _ = Command::new("sc").args(["delete", SERVICE_NAME]).output();
        remove_firewall_rules(exec_mode);
        if let Ok(key) = winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
            .open_subkey_with_flags(RUN_KEY_PATH, winreg::enums::KEY_SET_VALUE)
        {
            let _ = key.delete_value(RUN_VALUE_SERVER);
        }
        if let Some(snap) = PolicyBackupSnapshot::load(backup_path) {
            let backend = WinRegBackend;
            let _ = restore_lockdown_policies(&backend, &snap, &journal);
        }
        Ok("LanCafe service, firewall rules, autostart, and backed-up policies restored.".into())
    } else {
        Ok("SimulatedHeadless uninstall completed cleanly (no OS state modified).".into())
    }
}
