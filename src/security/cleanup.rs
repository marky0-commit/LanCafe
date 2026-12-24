use crate::security::watchdog::parse_allowlist_csv;
use crate::security::{LockExecutionMode, SecurityAction, SecurityJournal};
use std::collections::{HashMap, HashSet};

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
    "lancafeserver.exe",
    "lancafeclient.exe",
    "lancafe-setup.exe",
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

pub const PROTECTED_SHELL_WINDOW_CLASSES: &[&str] = &[
    "progman",
    "shell_traywnd",
    "secondarytraywnd",
    "workerw",
    "notifyiconoverflowwindow",
    "windows.ui.core.corewindow",
    "xamlexplorerhostislandwindow",
];

pub fn is_protected_shell_window_class(cls: &str) -> bool {
    let lower = cls.trim().to_ascii_lowercase();
    PROTECTED_SHELL_WINDOW_CLASSES.contains(&lower.as_str())
}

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

/// Runs session-end cleanup off the UI/network thread in `Live` mode so lock/unlock transitions are instant.
/// Runs synchronously in `SimulatedHeadless` for deterministic unit tests.
pub fn spawn_session_end_cleanup(
    exec_mode: LockExecutionMode,
    close_launchers: bool,
    allowlist_csv: String,
    journal: SecurityJournal,
) {
    if !exec_mode.is_live() {
        execute_session_end_cleanup(exec_mode, close_launchers, &allowlist_csv, &journal);
        return;
    }
    let _ = std::thread::Builder::new()
        .name("lancafe-cleanup".into())
        .spawn(move || {
            execute_session_end_cleanup(exec_mode, close_launchers, &allowlist_csv, &journal);
        });
}

/// Two-stage session-end user app cleanup + clipboard privacy wipe.
/// Filters out `explorer.exe` and Windows shell classes so `WM_CLOSE` never triggers
/// Explorer's `"Restrictions: This operation has been cancelled..."` modal dialog.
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
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard};
        use windows_sys::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        };
        use windows_sys::Win32::System::Threading::{
            GetCurrentProcessId, OpenProcess, TerminateProcess,
            PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
        };

        // 1. Wipe clipboard privacy
        if OpenClipboard(std::ptr::null_mut()) != 0 {
            let _ = EmptyClipboard();
            let _ = CloseClipboard();
        }

        // 2. Snapshot current session PID -> lowercase exe name before EnumWindows
        let self_pid = GetCurrentProcessId();
        let mut self_session: u32 = 0;
        let _ = windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId(
            self_pid,
            &mut self_session,
        );

        let mut pid_names: HashMap<u32, String> = HashMap::new();
        let snap_pre = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap_pre != INVALID_HANDLE_VALUE {
            let mut pe: PROCESSENTRY32W = std::mem::zeroed();
            pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            if Process32FirstW(snap_pre, &mut pe) != 0 {
                loop {
                    let pid = pe.th32ProcessID;
                    if pid != self_pid && pid > 4 {
                        let mut sess_id = u32::MAX;
                        if windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId(pid, &mut sess_id) != 0
                            && sess_id == self_session
                        {
                            let end = pe.szExeFile.iter().position(|&c| c == 0).unwrap_or(pe.szExeFile.len());
                            let name = String::from_utf16_lossy(&pe.szExeFile[..end]).to_ascii_lowercase();
                            pid_names.insert(pid, name);
                        }
                    }
                    if Process32NextW(snap_pre, &mut pe) == 0 {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap_pre);
        }

        // Stage 1: graceful WM_CLOSE ONLY to non-protected customer app windows (NEVER explorer/Progman/taskbar!)
        let mut ctx = EnumCtx {
            self_pid,
            self_session,
            close_launchers,
            allow: &allow,
            pid_names: &pid_names,
        };
        let _ = windows_sys::Win32::UI::WindowsAndMessaging::EnumWindows(
            Some(enum_close_windows),
            &mut ctx as *mut EnumCtx as isize,
        );
        std::thread::sleep(std::time::Duration::from_millis(250));

        // Stage 2: silently force-terminate remaining non-protected processes in same session
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap != INVALID_HANDLE_VALUE {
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

struct EnumCtx<'a> {
    self_pid: u32,
    self_session: u32,
    close_launchers: bool,
    allow: &'a HashSet<String>,
    pid_names: &'a HashMap<u32, String>,
}

unsafe extern "system" fn enum_close_windows(
    hwnd: windows_sys::Win32::Foundation::HWND,
    lparam: isize,
) -> i32 {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE,
    };
    let ctx = &*(lparam as *const EnumCtx);
    if IsWindowVisible(hwnd) == 0 {
        return 1;
    }

    // Never send WM_CLOSE to Desktop, Taskbar, or Windows Shell host windows
    let mut cls_buf = [0u16; 96];
    let n = GetClassNameW(hwnd, cls_buf.as_mut_ptr(), cls_buf.len() as i32);
    if n > 0 {
        let cls_name = String::from_utf16_lossy(&cls_buf[..n as usize]);
        if is_protected_shell_window_class(&cls_name) {
            return 1;
        }
    }

    let mut pid: u32 = 0;
    GetWindowThreadProcessId(hwnd, &mut pid);
    if pid == 0 || pid == ctx.self_pid {
        return 1;
    }

    let mut sid: u32 = u32::MAX;
    if windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId(pid, &mut sid) == 0
        || sid != ctx.self_session
    {
        return 1;
    }

    // Only close windows belonging to processes explicitly eligible for termination
    let Some(exe_name) = ctx.pid_names.get(&pid) else {
        return 1;
    };
    if should_terminate_on_session_end(exe_name, ctx.close_launchers, ctx.allow) {
        let _ = PostMessageW(hwnd, WM_CLOSE, 0, 0);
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
        // Windows shell window classes must NEVER receive WM_CLOSE
        assert!(is_protected_shell_window_class("Progman"));
        assert!(is_protected_shell_window_class("Shell_TrayWnd"));
        assert!(is_protected_shell_window_class("SecondaryTrayWnd"));
        assert!(is_protected_shell_window_class("WorkerW"));
        assert!(!is_protected_shell_window_class("Chrome_WidgetWin_1"));
    }
}
