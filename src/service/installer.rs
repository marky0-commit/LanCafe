use crate::config::{verify_password, AppConfig, AppRole, DataPaths, APP_VERSION, DEFAULT_TCP_PORT, DEFAULT_UDP_PORT};
use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::security::policies::{lift_all_lockdown_policies, refresh_explorer_shell};
use crate::security::{LockExecutionMode, SecurityJournal, WinRegBackend};
use crate::service::SERVICE_NAME;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;

pub const FW_RULE_UDP: &str = "LanCafe Discovery (UDP-In)";
pub const FW_RULE_TCP: &str = "LanCafe Control (TCP-In)";
pub const RUN_KEY_PATH: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";
pub const RUN_VALUE_SERVER: &str = "LanCafeServer";
pub const RUN_VALUE_CLIENT_AGENT: &str = "LanCafeClientAgent";
pub const UNINSTALL_KEY_PATH: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\LanCafe";
pub const TASK_NAME_SERVER: &str = r"LanCafe\LanCafeServer";
pub const TASK_NAME_CLIENT: &str = r"LanCafe\LanCafeClient";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UninstallDataChoice {
    KeepData,
    DeleteEverything,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstallSpec {
    pub install_dir: String,
    pub cfg: AppConfig,
    pub admin_user: String,
    pub admin_pass: String,
    #[serde(default)]
    pub admin_pass_hash: Option<String>,
    pub default_rate_sec: i64,
    pub is_server: bool,
    #[serde(default)]
    pub preserve_existing_config: bool,
}

/// Validates an installation directory against path traversal (`..`) and Windows shell
/// metacharacters (`&`, `|`, `<`, `>`, `^`, `%`, `!`, `"`, `;`, control chars).
pub fn validate_install_dir(raw: &str) -> AppResult<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::Policy("Installation directory cannot be empty".into()));
    }
    const FORBIDDEN: &[char] = &['&', '|', '<', '>', '^', '%', '!', '"', ';', '\r', '\n', '\0'];
    if trimmed.chars().any(|c| FORBIDDEN.contains(&c) || c.is_control()) {
        return Err(AppError::Policy(
            "Installation directory contains forbidden shell characters".into(),
        ));
    }
    let pb = PathBuf::from(trimmed);
    if pb.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return Err(AppError::Policy(
            "Installation directory must not contain '..' parent traversal".into(),
        ));
    }
    Ok(pb)
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct HostnameSyncResult {
    pub previous_hostname: String,
    pub sanitized_hostname: String,
    pub changed: bool,
    pub reboot_required: bool,
}

/// Sanitizes a station label for Windows NetBIOS/DNS Computer Name rules:
/// ASCII alphanumeric and hyphens only, max 15 characters, no leading/trailing hyphen.
/// Prefixes `"PC-"` if all remaining characters are numeric.
pub fn sanitize_windows_hostname(raw: &str) -> Option<String> {
    let mut cleaned = String::with_capacity(raw.len());
    let mut last_dash = false;
    for ch in raw.trim().chars() {
        let mapped = if ch == ' ' || ch == '_' || ch == '-' {
            Some('-')
        } else if ch.is_ascii_alphanumeric() {
            Some(ch.to_ascii_uppercase())
        } else {
            None
        };
        if let Some(c) = mapped {
            if c == '-' {
                if !cleaned.is_empty() && !last_dash {
                    cleaned.push('-');
                    last_dash = true;
                }
            } else {
                cleaned.push(c);
                last_dash = false;
            }
        }
    }
    while cleaned.ends_with('-') {
        cleaned.pop();
    }
    if cleaned.is_empty() {
        return None;
    }
    if cleaned.chars().all(|c| c.is_ascii_digit()) {
        cleaned = format!("PC-{cleaned}");
    }
    if cleaned.len() > 15 {
        cleaned.truncate(15);
        while cleaned.ends_with('-') {
            cleaned.pop();
        }
    }
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

/// Updates Windows Computer/Device Name (`ComputerNamePhysicalDnsHostname` + NetBIOS) strictly in `Live` mode.
/// In `SimulatedHeadless`, computes the rename preview without modifying the host PC name.
pub fn sync_windows_computer_name(
    exec_mode: LockExecutionMode,
    raw_station_label: &str,
) -> AppResult<HostnameSyncResult> {
    let previous = crate::config::detect_hostname();
    let Some(sanitized) = sanitize_windows_hostname(raw_station_label) else {
        return Ok(HostnameSyncResult {
            previous_hostname: previous.clone(),
            sanitized_hostname: previous,
            changed: false,
            reboot_required: false,
        });
    };
    let would_change = !previous.eq_ignore_ascii_case(&sanitized);
    if !exec_mode.is_live() || !would_change {
        return Ok(HostnameSyncResult {
            previous_hostname: previous,
            sanitized_hostname: sanitized,
            changed: would_change,
            reboot_required: would_change,
        });
    }

    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::SystemInformation::{
        ComputerNamePhysicalDnsHostname, ComputerNamePhysicalNetBIOS, SetComputerNameExW,
    };

    let wide: Vec<u16> = OsStr::new(&sanitized)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let ok_dns = SetComputerNameExW(ComputerNamePhysicalDnsHostname, wide.as_ptr());
        let ok_nb = SetComputerNameExW(ComputerNamePhysicalNetBIOS, wide.as_ptr());
        if ok_dns == 0 && ok_nb == 0 {
            return Err(AppError::Policy(format!(
                "Failed to rename Windows PC to '{sanitized}' (Administrator required)"
            )));
        }
    }

    Ok(HostnameSyncResult {
        previous_hostname: previous,
        sanitized_hostname: sanitized,
        changed: true,
        reboot_required: true,
    })
}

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

/// Native COM `.lnk` creator using `IShellLinkW` + `IPersistFile` (zero PowerShell spawn).
pub fn create_shortcut_lnk(
    target_exe: &Path,
    args: &str,
    work_dir: &Path,
    description: &str,
    lnk_path: &Path,
) -> AppResult<()> {
    use windows::core::{Interface, HSTRING, PCWSTR};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

    if let Some(parent) = lnk_path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    unsafe {
        let hr_init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let should_uninit = hr_init.is_ok();

        let res = (|| -> AppResult<()> {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| AppError::Policy(format!("COM ShellLink failed: {e}")))?;
            let target_h = HSTRING::from(target_exe.to_string_lossy().as_ref());
            let args_h = HSTRING::from(args);
            let work_h = HSTRING::from(work_dir.to_string_lossy().as_ref());
            let desc_h = HSTRING::from(description);

            link.SetPath(PCWSTR(target_h.as_ptr()))
                .map_err(|e| AppError::Policy(format!("SetPath failed: {e}")))?;
            link.SetArguments(PCWSTR(args_h.as_ptr()))
                .map_err(|e| AppError::Policy(format!("SetArguments failed: {e}")))?;
            link.SetWorkingDirectory(PCWSTR(work_h.as_ptr()))
                .map_err(|e| AppError::Policy(format!("SetWorkingDirectory failed: {e}")))?;
            link.SetDescription(PCWSTR(desc_h.as_ptr()))
                .map_err(|e| AppError::Policy(format!("SetDescription failed: {e}")))?;
            let _ = link.SetIconLocation(PCWSTR(target_h.as_ptr()), 0);

            let persist: IPersistFile = link
                .cast()
                .map_err(|e| AppError::Policy(format!("IPersistFile cast failed: {e}")))?;
            let lnk_h = HSTRING::from(lnk_path.to_string_lossy().as_ref());
            persist
                .Save(PCWSTR(lnk_h.as_ptr()), true)
                .map_err(|e| AppError::Policy(format!("Save .lnk failed: {e}")))?;
            Ok(())
        })();

        if should_uninit {
            CoUninitialize();
        }
        res
    }
}

fn server_shortcut_paths() -> (Option<PathBuf>, Option<PathBuf>) {
    let desktop = std::env::var("PUBLIC")
        .ok()
        .map(|p| PathBuf::from(p).join("Desktop").join("LanCafe Server.lnk"))
        .filter(|p| p.parent().map(|d| d.exists()).unwrap_or(false))
        .or_else(|| {
            std::env::var("USERPROFILE")
                .ok()
                .map(|p| PathBuf::from(p).join("Desktop").join("LanCafe Server.lnk"))
        });

    let start_menu = std::env::var("ProgramData")
        .ok()
        .map(|p| {
            PathBuf::from(p)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs")
                .join("LanCafe")
                .join("LanCafe Server.lnk")
        })
        .or_else(|| {
            std::env::var("APPDATA").ok().map(|p| {
                PathBuf::from(p)
                    .join("Microsoft")
                    .join("Windows")
                    .join("Start Menu")
                    .join("Programs")
                    .join("LanCafe")
                    .join("LanCafe Server.lnk")
            })
        });
    (desktop, start_menu)
}

fn client_games_shortcut_path() -> Option<PathBuf> {
    std::env::var("PUBLIC")
        .ok()
        .map(|p| PathBuf::from(p).join("Desktop").join("LanCafe Games.lnk"))
        .filter(|p| p.parent().map(|d| d.exists()).unwrap_or(false))
        .or_else(|| {
            std::env::var("USERPROFILE")
                .ok()
                .map(|p| PathBuf::from(p).join("Desktop").join("LanCafe Games.lnk"))
        })
}

/// Role-based shortcuts policy (`v1.4`):
/// - Server Mode: creates Desktop + Start Menu `LanCafe Server.lnk` (`--server`), removes `LanCafe Games.lnk`.
/// - Client Mode: creates a single safe Desktop **`LanCafe Games.lnk`** (`--open-hub`) so customers can reopen
///   the Client Hub without exposing setup/uninstall/admin controls, and removes any `LanCafe Server.lnk`.
pub fn manage_role_shortcuts(
    exec_mode: LockExecutionMode,
    is_server: bool,
    installed_exe: &Path,
) -> AppResult<()> {
    if !exec_mode.is_live() {
        return Ok(());
    }
    let (desktop, start_menu) = server_shortcut_paths();
    let client_games = client_games_shortcut_path();
    let work_dir = installed_exe.parent().unwrap_or_else(|| Path::new("."));
    if is_server {
        if let Some(d) = desktop {
            let _ = create_shortcut_lnk(installed_exe, "--server", work_dir, "LanCafe Server Console", &d);
        }
        if let Some(sm) = start_menu {
            let _ = create_shortcut_lnk(installed_exe, "--server", work_dir, "LanCafe Server Console", &sm);
        }
        if let Some(cg) = client_games {
            let _ = std::fs::remove_file(cg);
        }
    } else {
        if let Some(d) = desktop {
            let _ = std::fs::remove_file(d);
        }
        if let Some(sm) = start_menu {
            let _ = std::fs::remove_file(&sm);
            if let Some(folder) = sm.parent() {
                let _ = std::fs::remove_dir(folder);
            }
        }
        if let Some(cg) = client_games {
            let _ = create_shortcut_lnk(
                installed_exe,
                "--open-hub",
                work_dir,
                "Open LanCafe Client Hub — Browse Games, Redeem Codes & Chat",
                &cg,
            );
        }
    }
    Ok(())
}

/// Removes all Server and Client shortcuts during uninstall.
pub fn remove_all_shortcuts(exec_mode: LockExecutionMode) {
    if !exec_mode.is_live() {
        return;
    }
    let (desktop, start_menu) = server_shortcut_paths();
    if let Some(d) = desktop {
        let _ = std::fs::remove_file(d);
    }
    if let Some(sm) = start_menu {
        let _ = std::fs::remove_file(&sm);
        if let Some(folder) = sm.parent() {
            let _ = std::fs::remove_dir(folder);
        }
    }
    if let Some(cg) = client_games_shortcut_path() {
        let _ = std::fs::remove_file(cg);
    }
}

/// Firewall rules scoped strictly to Private & Domain LAN profiles.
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

fn clear_legacy_run_entries() {
    use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_SET_VALUE};
    use winreg::RegKey;
    if let Ok(key) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(RUN_KEY_PATH, KEY_SET_VALUE) {
        let _ = key.delete_value(RUN_VALUE_SERVER);
        let _ = key.delete_value(RUN_VALUE_CLIENT_AGENT);
    }
}

fn delete_scheduled_task(name: &str) {
    let _ = Command::new("schtasks").args(["/Delete", "/TN", name, "/F"]).output();
}

fn create_high_privilege_logon_task(task_name: &str, exe_path: &Path, arg: &str) -> AppResult<()> {
    let tr = format!("\"{}\" {arg}", exe_path.display());
    let status = Command::new("schtasks")
        .args(["/Create", "/TN", task_name, "/TR", &tr, "/SC", "ONLOGON", "/RL", "HIGHEST", "/F"])
        .status()?;
    if !status.success() {
        return Err(AppError::Policy(format!(
            "Failed to create elevated Scheduled Task '{task_name}' (Admin required)"
        )));
    }
    Ok(())
}

pub fn register_server_autostart(exec_mode: LockExecutionMode, exe_path: &Path) -> AppResult<()> {
    if !exec_mode.is_live() {
        return Ok(());
    }
    // Clear legacy HKLM\...\Run entries (Windows blocks requireAdministrator binaries in Run)
    clear_legacy_run_entries();
    delete_scheduled_task(TASK_NAME_CLIENT);
    create_high_privilege_logon_task(TASK_NAME_SERVER, exe_path, "--server")
}

/// Stops any running `LanCafeClientSvc` service and other `lancafe.exe` instances cleanly
/// before replacing files during an in-place Update or Repair.
pub fn stop_existing_lancafe_processes_for_upgrade(exec_mode: LockExecutionMode) {
    if !exec_mode.is_live() {
        return;
    }
    let _ = Command::new("sc").args(["stop", SERVICE_NAME]).output();
    for _ in 0..25 {
        if let Ok(out) = Command::new("sc").args(["query", SERVICE_NAME]).output() {
            let text = String::from_utf8_lossy(&out.stdout);
            if text.contains("STOPPED") || !out.status.success() {
                break;
            }
        } else {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    terminate_other_lancafe_processes();
    std::thread::sleep(std::time::Duration::from_millis(350));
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

    // Explicitly write strictly quoted REG_EXPAND_SZ ImagePath to eliminate any unquoted service path risk
    {
        use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_SET_VALUE, REG_EXPAND_SZ};
        use winreg::{RegKey, RegValue};
        let svc_key_path = format!(r"SYSTEM\CurrentControlSet\Services\{SERVICE_NAME}");
        if let Ok(svc_key) = RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey_with_flags(&svc_key_path, KEY_SET_VALUE)
        {
            let wide: Vec<u16> = bin_path.encode_utf16().chain(std::iter::once(0)).collect();
            let bytes: Vec<u8> = wide.iter().flat_map(|u| u.to_le_bytes()).collect();
            let _ = svc_key.set_raw_value(
                "ImagePath",
                &RegValue {
                    bytes,
                    vtype: REG_EXPAND_SZ,
                },
            );
        }
    }

    let _ = Command::new("sc")
        .args(["failure", SERVICE_NAME, "reset=0", "actions=restart/1000/restart/1000/restart/1000"])
        .output();

    // v1.4.1: LanCafeClientSvc is the SOLE authoritative Client launcher.
    // Remove legacy HKLM\...\Run entries AND both Scheduled Tasks to eliminate dual-launch race!
    clear_legacy_run_entries();
    delete_scheduled_task(TASK_NAME_CLIENT);
    delete_scheduled_task(TASK_NAME_SERVER);

    let _ = Command::new("sc").args(["start", SERVICE_NAME]).output();
    Ok(())
}

pub fn register_uninstall_entry(exec_mode: LockExecutionMode, install_dir: &Path, exe_path: &Path) {
    if !exec_mode.is_live() {
        return;
    }
    use winreg::enums::*;
    use winreg::RegKey;
    if let Ok((key, _)) = RegKey::predef(HKEY_LOCAL_MACHINE).create_subkey(UNINSTALL_KEY_PATH) {
        let _ = key.set_value("DisplayName", &"LanCafe");
        let _ = key.set_value("DisplayVersion", &APP_VERSION);
        let _ = key.set_value("Publisher", &"Mark Harvey Dolera");
        let _ = key.set_value("InstallLocation", &install_dir.to_string_lossy().as_ref());
        let _ = key.set_value("UninstallString", &format!("\"{}\" --uninstall", exe_path.display()));
    }
}

/// Real single-file Windows Installer execution (Fresh Install, Update, or Repair).
/// In `SimulatedHeadless`, copies exe + writes `data/config.json` (+ Server DB) ONLY inside `spec.install_dir`
/// without touching `C:\Program Files`, Registry, Firewall, Services, or Shortcuts.
pub fn perform_windows_install(
    exec_mode: LockExecutionMode,
    spec: &InstallSpec,
) -> AppResult<PathBuf> {
    let install_dir = validate_install_dir(&spec.install_dir)?;
    if exec_mode.is_live() && !is_elevated() {
        return Err(AppError::Policy(
            "Installing into Program Files requires Administrator rights".into(),
        ));
    }

    // Stop any running Client service / tray instances before replacing lancafe.exe
    stop_existing_lancafe_processes_for_upgrade(exec_mode);

    std::fs::create_dir_all(&install_dir)?;
    let target_exe = install_dir.join("lancafe.exe");

    let cur_exe = std::env::current_exe()?;
    if !cur_exe
        .to_string_lossy()
        .eq_ignore_ascii_case(&target_exe.to_string_lossy())
    {
        if let Err(_copy_err) = std::fs::copy(&cur_exe, &target_exe) {
            // If an existing executable is temporarily held open, rotate it aside and copy cleanly
            let rotated = install_dir.join(format!(
                "lancafe.exe.old.{}",
                crate::config::now_utc_ms()
            ));
            let _ = std::fs::rename(&target_exe, &rotated);
            std::fs::copy(&cur_exe, &target_exe)?;
        }
    }

    let target_paths = DataPaths::from_root(install_dir.join("data"));
    target_paths.ensure_dirs()?;

    let final_cfg = if spec.preserve_existing_config && target_paths.config_file.is_file() {
        let mut existing = target_paths.load_config();
        existing.install_dir = install_dir.to_string_lossy().into_owned();
        existing.installed = true;
        target_paths.save_config(&existing)?;
        existing
    } else {
        let mut cfg = spec.cfg.clone();
        cfg.install_dir = install_dir.to_string_lossy().into_owned();
        cfg.installed = true;
        target_paths.save_config(&cfg)?;

        if spec.is_server {
            let db = Database::open(&target_paths.db_file)?;
            db.set_setting("cafe_name", &cfg.cafe_name)?;
            db.set_setting("hidden_drives_mask", &cfg.hidden_drives_mask.to_string())?;
            db.upsert_tariff(Some(1), "Standard Rate", spec.default_rate_sec.max(10), 1, true)?;
            if let Some(ref prehash) = spec.admin_pass_hash {
                let _ = db.ensure_admin_password_hash(&spec.admin_user, prehash)?;
            } else if !spec.admin_pass.is_empty() {
                let _ = db.ensure_admin_password(&spec.admin_user, &spec.admin_pass)?;
            }
        } else {
            // Sync Windows Device/Computer Name strictly on Client installs (no-op in SimulatedHeadless)
            let _ = sync_windows_computer_name(exec_mode, &cfg.station_name);
        }
        cfg
    };

    let final_is_server = if spec.preserve_existing_config && final_cfg.role != AppRole::Unconfigured {
        final_cfg.role == AppRole::Server
    } else {
        spec.is_server
    };

    if exec_mode.is_live() {
        // v1.4.1 Security Hardening: lock <install_dir>\data strictly to SYSTEM + Administrators.
        // Removes inherited BUILTIN\Users read/modify access so customers cannot tamper with DB/keys/session files.
        let _ = Command::new("icacls")
            .args([
                target_paths.root.to_string_lossy().as_ref(),
                "/inheritance:r",
                "/grant:r",
                "*S-1-5-18:(OI)(CI)F",
                "/grant:r",
                "*S-1-5-32-544:(OI)(CI)F",
                "/T",
                "/Q",
            ])
            .output();

        let u = if final_cfg.udp_port == 0 { DEFAULT_UDP_PORT } else { final_cfg.udp_port };
        let t = if final_cfg.tcp_port == 0 { DEFAULT_TCP_PORT } else { final_cfg.tcp_port };
        install_firewall_rules(exec_mode, u, t)?;
        if final_is_server {
            register_server_autostart(exec_mode, &target_exe)?;
        } else {
            register_client_service(exec_mode, &target_exe)?;
        }
        register_uninstall_entry(exec_mode, &install_dir, &target_exe);
        manage_role_shortcuts(exec_mode, final_is_server, &target_exe)?;
    }

    Ok(target_exe)
}

/// Triggers UAC elevation for `--apply-install <spec_path>` and waits for completion.
pub fn spawn_elevated_install_and_wait(spec_path: &Path) -> AppResult<()> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
    use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

    let exe = std::env::current_exe()?;
    let verb_w: Vec<u16> = OsStr::new("runas").encode_wide().chain(std::iter::once(0)).collect();
    let file_w: Vec<u16> = exe.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let params = format!("--apply-install \"{}\"", spec_path.display());
    let params_w: Vec<u16> = OsStr::new(&params).encode_wide().chain(std::iter::once(0)).collect();

    unsafe {
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS;
        info.lpVerb = verb_w.as_ptr();
        info.lpFile = file_w.as_ptr();
        info.lpParameters = params_w.as_ptr();
        info.nShow = SW_HIDE;

        if ShellExecuteExW(&mut info) == 0 {
            return Err(AppError::Policy("UAC elevation cancelled or denied".into()));
        }
        if !info.hProcess.is_null() {
            let _ = WaitForSingleObject(info.hProcess, INFINITE);
            let mut exit_code: u32 = 1;
            let _ = GetExitCodeProcess(info.hProcess, &mut exit_code);
            let _ = CloseHandle(info.hProcess);
            if exit_code != 0 {
                return Err(AppError::Policy(format!("Elevated installer exited with code {exit_code}")));
            }
        }
    }
    Ok(())
}

/// Maintenance-Mode-Only Client Uninstall Gate (anti-tamper).
/// Server installs and unconfigured setups can always uninstall freely.
/// Installed Clients require either active Maintenance Mode (`maintenance_active.flag`)
/// OR a valid Admin password (verified offline against `offline_admin_hash`).
pub fn check_client_uninstall_authorized(
    paths: &DataPaths,
    cfg: &AppConfig,
    admin_password_attempt: Option<&str>,
) -> bool {
    if cfg.role != AppRole::Client || !cfg.installed {
        return true;
    }
    if paths.maintenance_flag_file().is_file() {
        return true;
    }
    if let Some(pw) = admin_password_attempt {
        if !cfg.offline_admin_hash.is_empty() && verify_password(pw, &cfg.offline_admin_hash) {
            return true;
        }
    }
    false
}

pub fn run_uninstall(
    exec_mode: LockExecutionMode,
    paths: &DataPaths,
    cfg: &AppConfig,
    choice: UninstallDataChoice,
    admin_password_attempt: Option<&str>,
) -> AppResult<String> {
    if !check_client_uninstall_authorized(paths, cfg, admin_password_attempt) {
        return Err(AppError::Auth(
            "Client uninstall is blocked outside Maintenance Mode. Enable Maintenance Mode from the Server or enter the Admin password.".into(),
        ));
    }

    let journal = SecurityJournal::new();
    let install_dir_raw = if !cfg.install_dir.trim().is_empty() {
        cfg.install_dir.clone()
    } else {
        paths
            .root
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_string_lossy()
            .into_owned()
    };
    let install_dir = validate_install_dir(&install_dir_raw)?;

    if exec_mode.is_live() {
        let _ = Command::new("sc").args(["stop", SERVICE_NAME]).output();
        let _ = Command::new("sc").args(["delete", SERVICE_NAME]).output();
        delete_scheduled_task(TASK_NAME_CLIENT);
        delete_scheduled_task(TASK_NAME_SERVER);
        remove_firewall_rules(exec_mode);
        clear_legacy_run_entries();
        let _ = winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
            .delete_subkey_all(UNINSTALL_KEY_PATH);
        remove_all_shortcuts(exec_mode);

        // Unconditionally clear every LanCafe HKLM + HKCU policy so Windows is 100% restored
        let backend = WinRegBackend;
        let _ = lift_all_lockdown_policies(&backend, &journal);
        refresh_explorer_shell(exec_mode, true, &journal);

        // Kill any OTHER running lancafe.exe instances
        terminate_other_lancafe_processes();

        let _ = std::fs::remove_file(paths.maintenance_flag_file());
        if choice == UninstallDataChoice::DeleteEverything {
            let _ = std::fs::remove_dir_all(&paths.root);
        }

        // Schedule delayed self-delete for installed lancafe.exe (+ install_dir when purging everything)
        let exe_path = install_dir.join("lancafe.exe");
        let cmd_str = if choice == UninstallDataChoice::DeleteEverything {
            format!(
                "ping 127.0.0.1 -n 3 > nul & del /F /Q \"{}\" & rmdir /S /Q \"{}\"",
                exe_path.display(),
                install_dir.display()
            )
        } else {
            format!("ping 127.0.0.1 -n 3 > nul & del /F /Q \"{}\"", exe_path.display())
        };
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = Command::new("cmd.exe")
            .args(["/C", &cmd_str])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();

        Ok(match choice {
            UninstallDataChoice::KeepData => {
                "LanCafe uninstalled. Policies restored and database/config preserved.".into()
            }
            UninstallDataChoice::DeleteEverything => {
                "LanCafe completely uninstalled. All policies restored and all files removed.".into()
            }
        })
    } else {
        // SimulatedHeadless: only touch files inside install_dir (used by unit tests inside .build_tmp)
        let _ = std::fs::remove_file(install_dir.join("lancafe.exe"));
        let _ = std::fs::remove_file(paths.maintenance_flag_file());
        if choice == UninstallDataChoice::DeleteEverything {
            let _ = std::fs::remove_dir_all(&paths.root);
        }
        Ok(format!(
            "SimulatedHeadless uninstall ({choice:?}) completed cleanly (no OS state modified)."
        ))
    }
}

fn terminate_other_lancafe_processes() {
    unsafe {
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        };
        use windows_sys::Win32::System::Threading::{
            GetCurrentProcessId, OpenProcess, TerminateProcess, PROCESS_TERMINATE,
        };
        let self_pid = GetCurrentProcessId();
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return;
        }
        let mut pe: PROCESSENTRY32W = std::mem::zeroed();
        pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut pe) != 0 {
            loop {
                if pe.th32ProcessID != self_pid && pe.th32ProcessID > 4 {
                    let end = pe.szExeFile.iter().position(|&c| c == 0).unwrap_or(pe.szExeFile.len());
                    let name = String::from_utf16_lossy(&pe.szExeFile[..end]);
                    if name.eq_ignore_ascii_case("lancafe.exe") {
                        let h = OpenProcess(PROCESS_TERMINATE, 0, pe.th32ProcessID);
                        if !h.is_null() {
                            let _ = TerminateProcess(h, 0);
                            let _ = CloseHandle(h);
                        }
                    }
                }
                if Process32NextW(snap, &mut pe) == 0 {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppRole;

    #[test]
    fn simulated_windows_installer_stays_inside_workspace() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(".build_tmp")
            .join(format!("mock_install_{}", crate::config::new_uuid_v4()));
        let spec = InstallSpec {
            install_dir: dir.to_string_lossy().into_owned(),
            cfg: AppConfig {
                role: AppRole::Server,
                cafe_name: "TestInstallCafe".into(),
                ..AppConfig::default()
            },
            admin_user: "admin".into(),
            admin_pass: "secret123".into(),
            admin_pass_hash: None,
            default_rate_sec: 360,
            is_server: true,
            preserve_existing_config: false,
        };
        let exe_out = perform_windows_install(LockExecutionMode::SimulatedHeadless, &spec).unwrap();
        assert!(exe_out.exists());
        let saved = DataPaths::from_root(dir.join("data")).load_config();
        assert!(saved.installed);
        assert_eq!(saved.cafe_name, "TestInstallCafe");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn install_dir_validation_and_upgrade_preserves_data() {
        // Security gate: reject shell metacharacters and parent directory traversal
        assert!(validate_install_dir("").is_err());
        assert!(validate_install_dir(r"C:\Program Files\LanCafe & calc.exe").is_err());
        assert!(validate_install_dir(r"C:\Program Files\..\Windows\System32").is_err());
        assert!(validate_install_dir(r"C:\Program Files\LanCafe|whoami").is_err());
        assert!(validate_install_dir(r"C:\Program Files\LanCafe").is_ok());

        // Upgrade with preserve_existing_config MUST preserve existing config.json & DB data
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(".build_tmp")
            .join(format!("mock_upgrade_{}", crate::config::new_uuid_v4()));
        let init_spec = InstallSpec {
            install_dir: dir.to_string_lossy().into_owned(),
            cfg: AppConfig {
                role: AppRole::Server,
                cafe_name: "PreservedCafe".into(),
                station_name: "CASHIER-01".into(),
                ..AppConfig::default()
            },
            admin_user: "admin".into(),
            admin_pass: "strongpass123".into(),
            admin_pass_hash: None,
            default_rate_sec: 300,
            is_server: true,
            preserve_existing_config: false,
        };
        perform_windows_install(LockExecutionMode::SimulatedHeadless, &init_spec).unwrap();

        let upgrade_spec = InstallSpec {
            install_dir: dir.to_string_lossy().into_owned(),
            cfg: AppConfig {
                role: AppRole::Client, // should be ignored because preserve_existing_config is true!
                cafe_name: "ShouldNotOverwrite".into(),
                ..AppConfig::default()
            },
            admin_user: "admin".into(),
            admin_pass: String::new(),
            admin_pass_hash: None,
            default_rate_sec: 600,
            is_server: false,
            preserve_existing_config: true,
        };
        let exe_out = perform_windows_install(LockExecutionMode::SimulatedHeadless, &upgrade_spec).unwrap();
        assert!(exe_out.exists());
        let saved = DataPaths::from_root(dir.join("data")).load_config();
        assert_eq!(saved.role, AppRole::Server);
        assert_eq!(saved.cafe_name, "PreservedCafe");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn windows_hostname_sanitization_and_simulated_sync() {
        assert_eq!(sanitize_windows_hostname("PC-01"), Some("PC-01".to_string()));
        assert_eq!(
            sanitize_windows_hostname("VIP_02 Gaming Station LongName"),
            Some("VIP-02-GAMING-S".to_string())
        );
        assert_eq!(sanitize_windows_hostname("05"), Some("PC-05".to_string()));
        assert_eq!(sanitize_windows_hostname("---"), None);
        assert_eq!(sanitize_windows_hostname("  vip__09!!  "), Some("VIP-09".to_string()));
        assert_eq!(sanitize_windows_hostname("ABCDEFGHJKLMNO-P"), Some("ABCDEFGHJKLMNO".to_string()));

        let before = crate::config::detect_hostname();
        let res = sync_windows_computer_name(
            LockExecutionMode::SimulatedHeadless,
            "UNITTEST-FAKE-PC",
        )
        .unwrap();
        assert_eq!(res.sanitized_hostname, "UNITTEST-FAKE-P");
        assert!(res.sanitized_hostname.len() <= 15);
        // Active dev machine hostname MUST remain untouched in SimulatedHeadless
        assert_eq!(crate::config::detect_hostname(), before);
    }

    #[test]
    fn protected_client_uninstall_requires_maintenance_or_admin_password() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(".build_tmp")
            .join(format!("uninst_gate_{}", crate::config::new_uuid_v4()));
        let paths = DataPaths::from_root(dir.join("data"));
        paths.ensure_dirs().unwrap();
        let exe = dir.join("lancafe.exe");
        std::fs::write(&exe, b"MZ-MOCK").unwrap();

        let hash = crate::config::hash_password("ownerpass").unwrap();
        let cfg = AppConfig {
            role: AppRole::Client,
            installed: true,
            install_dir: dir.to_string_lossy().into_owned(),
            offline_admin_hash: hash,
            ..AppConfig::default()
        };
        paths.save_config(&cfg).unwrap();

        // Locked Client without password or Maintenance flag -> DENIED
        assert!(!check_client_uninstall_authorized(&paths, &cfg, None));
        assert!(!check_client_uninstall_authorized(&paths, &cfg, Some("wrong")));
        assert!(run_uninstall(LockExecutionMode::SimulatedHeadless, &paths, &cfg, UninstallDataChoice::KeepData, Some("wrong")).is_err());
        assert!(exe.exists());

        // Valid Admin password -> KeepData removes exe but preserves data/config.json
        assert!(check_client_uninstall_authorized(&paths, &cfg, Some("ownerpass")));
        run_uninstall(LockExecutionMode::SimulatedHeadless, &paths, &cfg, UninstallDataChoice::KeepData, Some("ownerpass")).unwrap();
        assert!(!exe.exists());
        assert!(paths.config_file.exists());

        // Maintenance flag -> DeleteEverything purges data/ too
        std::fs::write(&exe, b"MZ-MOCK").unwrap();
        std::fs::write(paths.maintenance_flag_file(), b"1").unwrap();
        assert!(check_client_uninstall_authorized(&paths, &cfg, None));
        run_uninstall(LockExecutionMode::SimulatedHeadless, &paths, &cfg, UninstallDataChoice::DeleteEverything, None).unwrap();
        assert!(!exe.exists());
        assert!(!paths.root.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
