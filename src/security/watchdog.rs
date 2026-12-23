use crate::security::LockExecutionMode;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

pub const FORBIDDEN_PROCESS_NAMES: &[&str] = &[
    "taskmgr.exe",
    "regedit.exe",
    "regedt32.exe",
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "wt.exe",
    "windowsterminal.exe",
    "openconsole.exe",
    "systemsettings.exe",
    "control.exe",
    "mmc.exe",
    "msconfig.exe",
    "netplwiz.exe",
    "procexp.exe",
    "procexp64.exe",
    "processhacker.exe",
    "systeminformer.exe",
];

pub fn is_forbidden_process(exe_name: &str, allowlist: &HashSet<String>) -> bool {
    let lower = exe_name.to_ascii_lowercase();
    if allowlist.contains(&lower) {
        return false;
    }
    FORBIDDEN_PROCESS_NAMES.contains(&lower.as_str())
}

pub fn parse_allowlist_csv(csv: &str) -> HashSet<String> {
    csv.split(',')
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Spawns the 500ms interactive-user-SID process watchdog (strictly disabled outside Live mode).
pub fn spawn_process_watchdog(
    exec_mode: LockExecutionMode,
    in_maintenance: Arc<AtomicBool>,
    allowlist_csv: Arc<parking_lot::Mutex<String>>,
    stop: Arc<AtomicBool>,
) {
    if !exec_mode.is_live() {
        return;
    }
    let _ = thread::Builder::new()
        .name("lancafe-watchdog".into())
        .spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(500));
                if in_maintenance.load(Ordering::Relaxed) {
                    continue;
                }
                let allow = parse_allowlist_csv(&allowlist_csv.lock());
                enforce_forbidden_once(&allow);
            }
        });
}

fn enforce_forbidden_once(allowlist: &HashSet<String>) {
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
                    if is_forbidden_process(&name, allowlist) {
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
