use crate::security::policies::RestrictionConfig;
use crate::security::LockExecutionMode;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

pub const TASK_MGR_NAMES: &[&str] = &[
    "taskmgr.exe",
    "procexp.exe",
    "procexp64.exe",
    "processhacker.exe",
    "systeminformer.exe",
];

pub const SETTINGS_NAMES: &[&str] = &[
    "systemsettings.exe",
    "control.exe",
    "msconfig.exe",
    "netplwiz.exe",
];

pub const REGEDIT_SHELL_NAMES: &[&str] = &[
    "regedit.exe",
    "regedt32.exe",
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "wt.exe",
    "windowsterminal.exe",
    "openconsole.exe",
    "mmc.exe",
];

pub fn is_forbidden_process_for_cfg(
    exe_name: &str,
    cfg: &RestrictionConfig,
    allowlist: &HashSet<String>,
) -> bool {
    is_forbidden_process_with_blacklist(exe_name, cfg, allowlist, &HashSet::new())
}

pub fn is_forbidden_process_with_blacklist(
    exe_name: &str,
    cfg: &RestrictionConfig,
    allowlist: &HashSet<String>,
    blacklist: &HashSet<String>,
) -> bool {
    let lower = exe_name.to_ascii_lowercase();
    if allowlist.contains(&lower) {
        return false;
    }
    if blacklist.contains(&lower) && !crate::service::sys_inspect::is_protected_system_exe(&lower) {
        return true;
    }
    if cfg.block_task_manager && TASK_MGR_NAMES.contains(&lower.as_str()) {
        return true;
    }
    if cfg.block_control_panel_settings && SETTINGS_NAMES.contains(&lower.as_str()) {
        return true;
    }
    if cfg.block_regedit_shells && REGEDIT_SHELL_NAMES.contains(&lower.as_str()) {
        return true;
    }
    false
}

pub fn normalize_blocked_exe_name(raw: &str) -> Option<String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return None;
    }
    let base = trimmed
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    if base.is_empty() || base.len() > 120 {
        return None;
    }
    let with_ext = if base.ends_with(".exe") {
        base
    } else {
        format!("{base}.exe")
    };
    if crate::service::sys_inspect::is_protected_system_exe(&with_ext) {
        return None;
    }
    Some(with_ext)
}

pub fn parse_blocked_apps_csv(csv: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for item in csv.split(',') {
        if let Some(norm) = normalize_blocked_exe_name(item) {
            if seen.insert(norm.clone()) {
                out.push(norm);
            }
        }
    }
    out
}

pub fn parse_allowlist_csv(csv: &str) -> HashSet<String> {
    csv.split(',')
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Spawns the 300ms silent interactive-session process watchdog (strictly disabled outside Live mode).
/// Replaces Explorer's modal-popping `DisallowRun` policy so blocked tools & cafe-blacklisted apps
/// close cleanly with zero popups.
pub fn spawn_process_watchdog(
    exec_mode: LockExecutionMode,
    in_maintenance: Arc<AtomicBool>,
    restrictions: Arc<parking_lot::Mutex<RestrictionConfig>>,
    allowlist_csv: Arc<parking_lot::Mutex<String>>,
    blocked_apps: Arc<parking_lot::Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
) {
    if !exec_mode.is_live() {
        return;
    }
    let _ = thread::Builder::new()
        .name("lancafe-watchdog".into())
        .spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(300));
                if in_maintenance.load(Ordering::Relaxed) {
                    continue;
                }
                let cfg = *restrictions.lock();
                let allow = parse_allowlist_csv(&allowlist_csv.lock());
                let bl: HashSet<String> = blocked_apps.lock().iter().cloned().collect();
                enforce_forbidden_once(&cfg, &allow, &bl);
            }
        });
}

fn enforce_forbidden_once(
    cfg: &RestrictionConfig,
    allowlist: &HashSet<String>,
    blacklist: &HashSet<String>,
) {
    unsafe {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        };
        use windows_sys::Win32::System::Threading::{
            GetCurrentProcessId, OpenProcess, TerminateProcess, PROCESS_TERMINATE,
        };

        let self_pid = GetCurrentProcessId();
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
            return;
        }
        let mut pe: PROCESSENTRY32W = std::mem::zeroed();
        pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut pe) != 0 {
            loop {
                if pe.th32ProcessID != self_pid && pe.th32ProcessID > 4 {
                    let end = pe.szExeFile.iter().position(|&c| c == 0).unwrap_or(pe.szExeFile.len());
                    let name = String::from_utf16_lossy(&pe.szExeFile[..end]);
                    if is_forbidden_process_with_blacklist(&name, cfg, allowlist, blacklist) {
                        let h = OpenProcess(PROCESS_TERMINATE, 0, pe.th32ProcessID);
                        if !h.is_null() {
                            let _ = TerminateProcess(h, 1);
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

    #[test]
    fn watchdog_respects_granular_toggles() {
        let allow = HashSet::new();
        let mut cfg = RestrictionConfig::default();
        assert!(is_forbidden_process_for_cfg("Taskmgr.exe", &cfg, &allow));
        assert!(is_forbidden_process_for_cfg("wt.exe", &cfg, &allow));
        assert!(is_forbidden_process_for_cfg("SystemSettings.exe", &cfg, &allow));

        cfg.block_task_manager = false;
        assert!(!is_forbidden_process_for_cfg("Taskmgr.exe", &cfg, &allow));
        assert!(is_forbidden_process_for_cfg("wt.exe", &cfg, &allow));

        cfg.block_regedit_shells = false;
        assert!(!is_forbidden_process_for_cfg("cmd.exe", &cfg, &allow));
        assert!(!is_forbidden_process_for_cfg("wt.exe", &cfg, &allow));
        assert!(!is_forbidden_process_for_cfg("regedit.exe", &cfg, &allow));
    }
}
