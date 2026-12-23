use crate::security::watchdog::parse_allowlist_csv;
use crate::security::{LockExecutionMode, SecurityAction, SecurityJournal};
use std::collections::HashSet;

pub const PROTECTED_CORE_PROCESSES: &[&str] = &[
    "system",
    "idle",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "services.exe",
    "lsass.exe",
    "svchost.exe",
    "fontdrvhost.exe",
    "winlogon.exe",
    "dwm.exe",
    "explorer.exe",
    "sihost.exe",
    "taskhostw.exe",
    "shellexperiencehost.exe",
    "startmenuexperiencehost.exe",
    "searchhost.exe",
    "textinputhost.exe",
    "runtimebroker.exe",
    "ctfmon.exe",
    "audiodg.exe",
    "conhost.exe",
    "lancafe.exe",
];

pub const GAME_LAUNCHER_PROCESSES: &[&str] = &[
    "steam.exe",
    "steamwebhelper.exe",
    "riotclientservices.exe",
    "riotclientux.exe",
    "epicgameslauncher.exe",
    "battle.net.exe",
    "agent.exe",
    "robloxplayerbeta.exe",
];

pub fn should_terminate_on_session_end(
    exe_name: &str,
    close_launchers: bool,
    allowlist: &HashSet<String>,
) -> bool {
    let lower = exe_name.to_ascii_lowercase();
    if PROTECTED_CORE_PROCESSES.contains(&lower.as_str()) || allowlist.contains(&lower) {
        return false;
    }
    if !close_launchers && GAME_LAUNCHER_PROCESSES.contains(&lower.as_str()) {
        return false;
    }
    true
}

/// Two-stage session-end user app cleanup + clipboard privacy wipe.
/// Strictly simulated in `SimulatedHeadless` so dev session apps & clipboard are never touched.
pub fn execute_session_end_cleanup(
    exec_mode: LockExecutionMode,
    close_launchers: bool,
    allowlist_csv: &str,
    journal: &SecurityJournal,
) {
    journal.record(SecurityAction::SessionCleanupExecuted { close_launchers });
    journal.record(SecurityAction::ClipboardCleared);

    if !exec_mode.is_live() {
        return;
    }

    let allow = parse_allowlist_csv(allowlist_csv);

    unsafe {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard};
        use windows_sys::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        };
        use windows_sys::Win32::System::Threading::{
            GetCurrentProcess, GetCurrentProcessId, OpenProcess, OpenProcessToken,
            TerminateProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
        };
        use windows_sys::Win32::Security::TOKEN_QUERY;

        // 1. Wipe clipboard privacy
        if OpenClipboard(std::ptr::null_mut()) != 0 {
            let _ = EmptyClipboard();
            let _ = CloseClipboard();
        }

        // 2. Capture current user's session ID to avoid touching SYSTEM/services
        let mut self_session: u32 = 0;
        let _ = windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId(
            GetCurrentProcessId(),
            &mut self_session,
        );
        let mut self_token: windows_sys::Win32::Foundation::HANDLE = std::ptr::null_mut();
        let _ = OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut self_token);
        if !self_token.is_null() {
            let _ = CloseHandle(self_token);
        }

        // Stage 1: graceful WM_CLOSE to top-level windows in this session
        let self_pid = GetCurrentProcessId();
        let mut ctx = EnumCtx { self_pid, self_session };
        let _ = windows_sys::Win32::UI::WindowsAndMessaging::EnumWindows(
            Some(enum_close_windows),
            &mut ctx as *mut EnumCtx as isize,
        );
        std::thread::sleep(std::time::Duration::from_millis(1200));

        // Stage 2: force-terminate remaining non-protected processes in same session
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap != windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
            let mut pe: PROCESSENTRY32W = std::mem::zeroed();
            pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            if Process32FirstW(snap, &mut pe) != 0 {
                loop {
                    let pid = pe.th32ProcessID;
                    if pid != self_pid && pid > 4 {
                        let mut sess_id = u32::MAX;
                        if windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId(pid, &mut sess_id) != 0
                            && sess_id == self_session
                        {
                            let end = pe.szExeFile.iter().position(|&c| c == 0).unwrap_or(pe.szExeFile.len());
                            let name = String::from_utf16_lossy(&pe.szExeFile[..end]);
                            if should_terminate_on_session_end(&name, close_launchers, &allow) {
                                let h = OpenProcess(
                                    PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
                                    0,
                                    pid,
                                );
                                if !h.is_null() {
                                    let _ = TerminateProcess(h, 0);
                                    let _ = CloseHandle(h);
                                }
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
}

struct EnumCtx {
    self_pid: u32,
    self_session: u32,
}

unsafe extern "system" fn enum_close_windows(
    hwnd: windows_sys::Win32::Foundation::HWND,
    lparam: isize,
) -> i32 {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE,
    };
    let ctx = &*(lparam as *const EnumCtx);
    if IsWindowVisible(hwnd) != 0 {
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid != 0 && pid != ctx.self_pid {
            let mut sid: u32 = u32::MAX;
            if windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId(pid, &mut sid) != 0
                && sid == ctx.self_session
            {
                let _ = PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
        }
    }
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanup_protects_os_and_allowlist() {
        let allow = parse_allowlist_csv("discord.exe, vgtray.exe");
        assert!(!should_terminate_on_session_end("explorer.exe", true, &allow));
        assert!(!should_terminate_on_session_end("dwm.exe", true, &allow));
        assert!(!should_terminate_on_session_end("lancafe.exe", true, &allow));
        assert!(!should_terminate_on_session_end("discord.exe", true, &allow));
        assert!(should_terminate_on_session_end("steam.exe", true, &allow));
        assert!(!should_terminate_on_session_end("steam.exe", false, &allow));
        assert!(should_terminate_on_session_end("chrome.exe", true, &allow));
    }
}
