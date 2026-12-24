pub use crate::config::{
    sanitize_windows_hostname, sync_windows_computer_name, HostnameSyncResult,
};
use crate::config::{
    harden_and_heal_data_dir_acls, verify_password, AppConfig, AppRole, DataPaths, APP_VERSION,
    CLIENT_EXE_NAME, DEFAULT_MIN_OPEN_PESOS, DEFAULT_TCP_PORT, DEFAULT_UDP_PORT, LEGACY_EXE_NAME,
    SERVER_EXE_NAME, SETUP_EXE_NAME,
};
use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::security::policies::{lift_all_lockdown_policies, refresh_explorer_shell};
use crate::security::{LockExecutionMode, SecurityJournal, WinRegBackend};
use crate::service::payload::{
    extract_client_binary, extract_server_binary, has_embedded_payloads, write_pe_binary_safely,
};
use crate::service::updater::make_mock_pe_x64_bytes;
use crate::service::SERVICE_NAME;
use serde::{Deserialize, Serialize};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn hidden_cmd(prog: &str) -> Command {
    let mut c = Command::new(prog);
    c.creation_flags(CREATE_NO_WINDOW);
    c
}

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

fn default_min_open_pesos() -> i64 {
    DEFAULT_MIN_OPEN_PESOS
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
    #[serde(default = "default_min_open_pesos")]
    pub default_min_open_pesos: i64,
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
            let _ = create_shortcut_lnk(installed_exe, "", work_dir, "LanCafe Server Console", &d);
        }
        if let Some(sm) = start_menu {
            let _ = create_shortcut_lnk(installed_exe, "", work_dir, "LanCafe Server Console", &sm);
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
    let _ = hidden_cmd("netsh")
        .args(["advfirewall", "firewall", "delete", "rule", &format!("name={FW_RULE_UDP}")])
        .output();
    let _ = hidden_cmd("netsh")
        .args(["advfirewall", "firewall", "delete", "rule", &format!("name={FW_RULE_TCP}")])
        .output();

    let s1 = hidden_cmd("netsh")
        .args([
            "advfirewall", "firewall", "add", "rule",
            &format!("name={FW_RULE_UDP}"),
            "dir=in", "action=allow", "protocol=UDP",
            &format!("localport={udp_port}"),
            "profile=private,domain",
        ])
        .status()?;
    let s2 = hidden_cmd("netsh")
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
    let _ = hidden_cmd("netsh")
        .args(["advfirewall", "firewall", "delete", "rule", &format!("name={FW_RULE_UDP}")])
        .output();
    let _ = hidden_cmd("netsh")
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
    let _ = hidden_cmd("schtasks").args(["/Delete", "/TN", name, "/F"]).output();
}

fn create_high_privilege_logon_task(task_name: &str, exe_path: &Path, arg: &str) -> AppResult<()> {
    let tr = if arg.trim().is_empty() {
        format!("\"{}\"", exe_path.display())
    } else {
        format!("\"{}\" {arg}", exe_path.display())
    };
    let status = hidden_cmd("schtasks")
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
    // Clear legacy HKLM\...\Run entries and any previous Client service/task if changing role
    clear_legacy_run_entries();
    delete_scheduled_task(TASK_NAME_CLIENT);
    let _ = hidden_cmd("sc").args(["stop", SERVICE_NAME]).output();
    let _ = hidden_cmd("sc").args(["delete", SERVICE_NAME]).output();
    create_high_privilege_logon_task(TASK_NAME_SERVER, exe_path, "")
}

/// Stops any running `LanCafeClientSvc` service and other `lancafe.exe` instances cleanly
/// before replacing files during an in-place Update or Repair.
pub fn stop_existing_lancafe_processes_for_upgrade(exec_mode: LockExecutionMode) {
    if !exec_mode.is_live() {
        return;
    }
    let _ = hidden_cmd("sc").args(["stop", SERVICE_NAME]).output();
    for _ in 0..25 {
        if let Ok(out) = hidden_cmd("sc").args(["query", SERVICE_NAME]).output() {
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
    let _ = hidden_cmd("sc").args(["stop", SERVICE_NAME]).output();
    let _ = hidden_cmd("sc").args(["delete", SERVICE_NAME]).output();
    let status = hidden_cmd("sc")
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

    let _ = hidden_cmd("sc")
        .args(["failure", SERVICE_NAME, "reset=0", "actions=restart/1000/restart/1000/restart/1000"])
        .output();

    // v1.4.1: LanCafeClientSvc is the SOLE authoritative Client launcher.
    // Remove legacy HKLM\...\Run entries AND both Scheduled Tasks to eliminate dual-launch race!
    clear_legacy_run_entries();
    delete_scheduled_task(TASK_NAME_CLIENT);
    delete_scheduled_task(TASK_NAME_SERVER);

    let _ = hidden_cmd("sc").args(["start", SERVICE_NAME]).output();
    Ok(())
}

pub fn register_uninstall_entry(exec_mode: LockExecutionMode, install_dir: &Path, setup_exe_path: &Path) {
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
        let _ = key.set_value("UninstallString", &format!("\"{}\" --uninstall", setup_exe_path.display()));
    }
}

/// Real self-extracting Windows Installer execution (Fresh Install, Update, Repair, or Legacy v1.4 Migration).
/// Extracts dedicated `LanCafeServer.exe` (+ `updates\LanCafeClient.exe`) for Server installs OR
/// ultra-light `LanCafeClient.exe` for Client installs, cleans up obsolete legacy `lancafe.exe`,
/// caches `LanCafe-Setup.exe` for Add/Remove Programs, and preserves `<InstallDir>\data\` on Update/Repair.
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

    // Stop any running LanCafeClientSvc & app processes before extracting new binaries
    stop_existing_lancafe_processes_for_upgrade(exec_mode);

    std::fs::create_dir_all(&install_dir)?;
    let target_paths = DataPaths::from_root(install_dir.join("data"));
    target_paths.ensure_dirs()?;

    // Heal any broken empty-DACL files in data\ (from v1.4.1/v1.5.0) BEFORE reading config.json or opening SQLite!
    harden_and_heal_data_dir_acls(exec_mode, &target_paths.root);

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
            db.upsert_tariff(
                Some(1),
                "Standard Rate",
                spec.default_rate_sec.max(10),
                spec.default_min_open_pesos.max(0),
                true,
            )?;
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

    // Extract dedicated role-specific binary (or mock PE in SimulatedHeadless unit tests)
    let target_exe = if final_is_server {
        let srv_exe = install_dir.join(SERVER_EXE_NAME);
        let bundled_cli = install_dir.join("updates").join(CLIENT_EXE_NAME);
        if has_embedded_payloads() {
            extract_server_binary(&srv_exe)?;
            extract_client_binary(&bundled_cli)?;
        } else if !exec_mode.is_live() {
            write_pe_binary_safely(&make_mock_pe_x64_bytes(80_000), &srv_exe)?;
            write_pe_binary_safely(&make_mock_pe_x64_bytes(48_000), &bundled_cli)?;
        } else {
            return Err(AppError::Policy(
                "This installer binary was built without embedded app payloads".into(),
            ));
        }
        // Remove obsolete Client exe if migrating from Client -> Server
        let _ = std::fs::remove_file(install_dir.join(CLIENT_EXE_NAME));
        srv_exe
    } else {
        let cli_exe = install_dir.join(CLIENT_EXE_NAME);
        if has_embedded_payloads() {
            extract_client_binary(&cli_exe)?;
        } else if !exec_mode.is_live() {
            write_pe_binary_safely(&make_mock_pe_x64_bytes(48_000), &cli_exe)?;
        } else {
            return Err(AppError::Policy(
                "This installer binary was built without embedded app payloads".into(),
            ));
        }
        // Remove obsolete Server exe + updates folder if migrating from Server -> Client
        let _ = std::fs::remove_file(install_dir.join(SERVER_EXE_NAME));
        let _ = std::fs::remove_dir_all(install_dir.join("updates"));
        cli_exe
    };

    // Automatic Legacy v1.3 / v1.4 Migration Cleanup: remove old monolithic lancafe.exe while keeping data/ 100% intact
    let legacy_exe = install_dir.join(LEGACY_EXE_NAME);
    if legacy_exe.is_file() {
        let _ = std::fs::remove_file(&legacy_exe);
    }

    // Cache LanCafe-Setup.exe inside install_dir so Add/Remove Programs --uninstall works cleanly
    let cached_setup = install_dir.join(SETUP_EXE_NAME);
    if exec_mode.is_live() {
        if let Ok(cur_exe) = std::env::current_exe() {
            if !cur_exe
                .to_string_lossy()
                .eq_ignore_ascii_case(&cached_setup.to_string_lossy())
            {
                let _ = std::fs::copy(&cur_exe, &cached_setup);
            }
        }
    }

    if exec_mode.is_live() {
        // Properly lock <install_dir>\data to SYSTEM + Administrators and reset child inheritance cleanly
        // (never uses /T with (OI)(CI) so existing files like lancafe.db keep full inherited (I)(F) access).
        harden_and_heal_data_dir_acls(exec_mode, &target_paths.root);

        let u = if final_cfg.udp_port == 0 { DEFAULT_UDP_PORT } else { final_cfg.udp_port };
        let t = if final_cfg.tcp_port == 0 { DEFAULT_TCP_PORT } else { final_cfg.tcp_port };
        install_firewall_rules(exec_mode, u, t)?;
        if final_is_server {
            register_server_autostart(exec_mode, &target_exe)?;
        } else {
            register_client_service(exec_mode, &target_exe)?;
        }
        register_uninstall_entry(exec_mode, &install_dir, &cached_setup);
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

        // Kill any running LanCafe app processes (Server, Client, or legacy lancafe.exe)
        terminate_other_lancafe_processes();

        let _ = std::fs::remove_file(paths.maintenance_flag_file());
        let _ = std::fs::remove_file(install_dir.join(SERVER_EXE_NAME));
        let _ = std::fs::remove_file(install_dir.join(CLIENT_EXE_NAME));
        let _ = std::fs::remove_file(install_dir.join(LEGACY_EXE_NAME));
        let _ = std::fs::remove_dir_all(install_dir.join("updates"));
        if choice == UninstallDataChoice::DeleteEverything {
            let _ = std::fs::remove_dir_all(&paths.root);
        }

        // Schedule delayed self-delete for cached LanCafe-Setup.exe (+ install_dir when purging everything)
        let setup_path = install_dir.join(SETUP_EXE_NAME);
        let cmd_str = if choice == UninstallDataChoice::DeleteEverything {
            format!(
                "ping 127.0.0.1 -n 3 > nul & del /F /Q \"{}\" & rmdir /S /Q \"{}\"",
                setup_path.display(),
                install_dir.display()
            )
        } else {
            format!("ping 127.0.0.1 -n 3 > nul & del /F /Q \"{}\"", setup_path.display())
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
        let _ = std::fs::remove_file(install_dir.join(SERVER_EXE_NAME));
        let _ = std::fs::remove_file(install_dir.join(CLIENT_EXE_NAME));
        let _ = std::fs::remove_file(install_dir.join(LEGACY_EXE_NAME));
        let _ = std::fs::remove_dir_all(install_dir.join("updates"));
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
                    if name.eq_ignore_ascii_case(LEGACY_EXE_NAME)
                        || name.eq_ignore_ascii_case(SERVER_EXE_NAME)
                        || name.eq_ignore_ascii_case(CLIENT_EXE_NAME)
                    {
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
            default_min_open_pesos: 5,
            is_server: true,
            preserve_existing_config: false,
        };
        let exe_out = perform_windows_install(LockExecutionMode::SimulatedHeadless, &spec).unwrap();
        assert!(exe_out.exists());
        assert_eq!(
            exe_out.file_name().and_then(|n| n.to_str()),
            Some(SERVER_EXE_NAME)
        );
        assert!(dir.join("updates").join(CLIENT_EXE_NAME).is_file());
        let saved = DataPaths::from_root(dir.join("data")).load_config();
        assert!(saved.installed);
        assert_eq!(saved.cafe_name, "TestInstallCafe");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_v14_single_exe_migrates_to_v15_dedicated_binaries() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(".build_tmp")
            .join(format!("legacy_mig_{}", crate::config::new_uuid_v4()));
        let paths = DataPaths::from_root(dir.join("data"));
        paths.ensure_dirs().unwrap();
        std::fs::write(dir.join(LEGACY_EXE_NAME), b"MZ-LEGACY-V14").unwrap();
        paths
            .save_config(&AppConfig {
                role: AppRole::Server,
                cafe_name: "LegacyCafe".into(),
                installed: true,
                install_dir: dir.to_string_lossy().into_owned(),
                ..AppConfig::default()
            })
            .unwrap();
        let db = Database::open(&paths.db_file).unwrap();
        db.create_user("bob", "member123", "member", "Bob", 1500).unwrap();
        drop(db);

        let mig_spec = InstallSpec {
            install_dir: dir.to_string_lossy().into_owned(),
            cfg: AppConfig::default(),
            admin_user: "admin".into(),
            admin_pass: String::new(),
            admin_pass_hash: None,
            default_rate_sec: 360,
            default_min_open_pesos: 5,
            is_server: true,
            preserve_existing_config: true,
        };
        let out_exe = perform_windows_install(LockExecutionMode::SimulatedHeadless, &mig_spec).unwrap();
        assert_eq!(out_exe, dir.join(SERVER_EXE_NAME));
        assert!(dir.join(SERVER_EXE_NAME).is_file());
        assert!(dir.join("updates").join(CLIENT_EXE_NAME).is_file());
        assert!(!dir.join(LEGACY_EXE_NAME).exists(), "Obsolete lancafe.exe must be cleaned up");
        assert_eq!(paths.load_config().cafe_name, "LegacyCafe");
        let db2 = Database::open(&paths.db_file).unwrap();
        assert_eq!(db2.list_users(Some("member")).unwrap().len(), 1);
        drop(db2);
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
            default_min_open_pesos: 5,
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
            default_min_open_pesos: 5,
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
