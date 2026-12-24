use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

/// Supervises the interactive desktop `--client-agent` process from Session 0 (`SYSTEM`).
pub fn run_agent_supervisor(stop: Arc<AtomicBool>) {
    let exe_path = match std::env::current_exe() {
        Ok(p) => p,
        Err(_) => return,
    };
    let work_dir = exe_path.parent().unwrap_or_else(|| Path::new("."));
    let cmd_line = format!("\"{}\" --client-agent", exe_path.display());

    while !stop.load(Ordering::Relaxed) {
        // v1.6.1: If an interactive `--client-agent` is ALREADY running (e.g. spawned by LAN Auto-Updater
        // or previous logon), DO NOT spawn a duplicate process! Spawning duplicates every 250ms wasted CPU
        // and previously triggered `signal_open_client_hub`, keeping the Client Hub stuck open.
        if crate::config::is_client_single_instance_active(crate::security::LockExecutionMode::Live) {
            thread::sleep(Duration::from_millis(500));
            continue;
        }
        if let Some(proc_handle) = spawn_in_active_console_session(&cmd_line, work_dir) {
            unsafe {
                use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
                use windows_sys::Win32::System::Threading::WaitForSingleObject;

                while !stop.load(Ordering::Relaxed) {
                    if WaitForSingleObject(proc_handle, 250) == WAIT_OBJECT_0 {
                        break;
                    }
                }
                let _ = CloseHandle(proc_handle);
            }
        }
        // Respawn delay capped at 250ms so the kiosk stays locked across sign-out/kill attempts
        thread::sleep(Duration::from_millis(250));
    }
}

/// Launches `--client-agent` elevated inside the active interactive console session (`winsta0\default`).
/// Uses the service's own elevated `SYSTEM` token duplicated with `TokenSessionId` so binaries with
/// `<requestedExecutionLevel level="requireAdministrator" />` never fail with `ERROR_ELEVATION_REQUIRED (740)`.
fn spawn_in_active_console_session(
    cmd_line: &str,
    work_dir: &Path,
) -> Option<windows_sys::Win32::Foundation::HANDLE> {
    unsafe {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::Security::{
            DuplicateTokenEx, SecurityImpersonation, SetTokenInformation, TokenPrimary,
            TokenSessionId,
        };
        const MAXIMUM_ALLOWED: u32 = 0x0200_0000;
        use windows_sys::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
        use windows_sys::Win32::System::RemoteDesktop::{
            WTSGetActiveConsoleSessionId, WTSQueryUserToken,
        };
        use windows_sys::Win32::System::Threading::{
            CreateProcessAsUserW, GetCurrentProcess, OpenProcessToken, CREATE_UNICODE_ENVIRONMENT,
            PROCESS_INFORMATION, STARTUPINFOW,
        };

        let session_id = WTSGetActiveConsoleSessionId();
        if session_id == u32::MAX {
            return None;
        }

        // Wait until an interactive user session is actually logged on to `session_id`
        let mut user_token: windows_sys::Win32::Foundation::HANDLE = std::ptr::null_mut();
        if WTSQueryUserToken(session_id, &mut user_token) == 0 {
            return None;
        }
        let mut env_block: *mut core::ffi::c_void = std::ptr::null_mut();
        let _ = CreateEnvironmentBlock(&mut env_block, user_token, 0);
        let _ = CloseHandle(user_token);

        // Duplicate our own elevated SYSTEM token and retarget it to the active console session ID
        let mut sys_token: windows_sys::Win32::Foundation::HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), MAXIMUM_ALLOWED, &mut sys_token) == 0 {
            if !env_block.is_null() {
                let _ = DestroyEnvironmentBlock(env_block);
            }
            return None;
        }

        let mut primary_token: windows_sys::Win32::Foundation::HANDLE = std::ptr::null_mut();
        let dup_ok = DuplicateTokenEx(
            sys_token,
            MAXIMUM_ALLOWED,
            std::ptr::null(),
            SecurityImpersonation,
            TokenPrimary,
            &mut primary_token,
        );
        let _ = CloseHandle(sys_token);
        if dup_ok == 0 {
            if !env_block.is_null() {
                let _ = DestroyEnvironmentBlock(env_block);
            }
            return None;
        }

        let set_ok = SetTokenInformation(
            primary_token,
            TokenSessionId,
            &session_id as *const u32 as *const core::ffi::c_void,
            std::mem::size_of::<u32>() as u32,
        );
        if set_ok == 0 {
            let _ = CloseHandle(primary_token);
            if !env_block.is_null() {
                let _ = DestroyEnvironmentBlock(env_block);
            }
            return None;
        }

        let mut cmd_w = to_wide_null(cmd_line);
        let work_w = to_wide_null(&work_dir.to_string_lossy());
        let mut desktop_w = to_wide_null("winsta0\\default");
        let mut si: STARTUPINFOW = std::mem::zeroed();
        si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
        si.lpDesktop = desktop_w.as_mut_ptr();
        let mut pi: PROCESS_INFORMATION = std::mem::zeroed();

        let created = CreateProcessAsUserW(
            primary_token,
            std::ptr::null(),
            cmd_w.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            0,
            CREATE_UNICODE_ENVIRONMENT,
            env_block,
            work_w.as_ptr(),
            &si,
            &mut pi,
        );

        if !env_block.is_null() {
            let _ = DestroyEnvironmentBlock(env_block);
        }
        let _ = CloseHandle(primary_token);

        if created != 0 {
            let _ = CloseHandle(pi.hThread);
            Some(pi.hProcess)
        } else {
            None
        }
    }
}

/// Spawns an application or shell (games, browsers, Explorer) inside the **active logged-in interactive
/// user's desktop token**, never as `NT AUTHORITY\SYSTEM`.
/// When the Client agent itself already runs under the user's token (`WTSQueryUserToken` fails),
/// falls back cleanly to `std::process::Command`.
pub fn spawn_as_interactive_user(exe_path: &Path, args: &str, work_dir: Option<&Path>) -> bool {
    let raw_str = exe_path.to_string_lossy();
    let trimmed_raw = raw_str.trim();
    if trimmed_raw.starts_with("http://") || trimmed_raw.starts_with("https://") {
        // Safely open Web Shortcuts in the interactive user's default browser (never elevated as SYSTEM!)
        if trimmed_raw.contains('"') || trimmed_raw.contains('\n') || trimmed_raw.contains('\r') {
            return false;
        }
        let explorer = Path::new(r"C:\Windows\explorer.exe");
        let quoted_url = format!("\"{trimmed_raw}\"");
        return spawn_as_interactive_user(explorer, &quoted_url, Some(Path::new(r"C:\Windows")));
    }

    let wd = work_dir
        .or_else(|| exe_path.parent())
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let trimmed_args = args.trim();
    let cmd_line = if trimmed_args.is_empty() {
        format!("\"{}\"", exe_path.display())
    } else {
        format!("\"{}\" {}", exe_path.display(), trimmed_args)
    };

    unsafe {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::Security::{
            DuplicateTokenEx, SecurityImpersonation, TokenPrimary,
        };
        use windows_sys::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
        use windows_sys::Win32::System::RemoteDesktop::{
            WTSGetActiveConsoleSessionId, WTSQueryUserToken,
        };
        use windows_sys::Win32::System::Threading::{
            CreateProcessAsUserW, CREATE_UNICODE_ENVIRONMENT, PROCESS_INFORMATION, STARTUPINFOW,
        };
        const MAXIMUM_ALLOWED: u32 = 0x0200_0000;

        let session_id = WTSGetActiveConsoleSessionId();
        if session_id != u32::MAX {
            let mut user_token: windows_sys::Win32::Foundation::HANDLE = std::ptr::null_mut();
            if WTSQueryUserToken(session_id, &mut user_token) != 0 {
                let mut primary_token: windows_sys::Win32::Foundation::HANDLE = std::ptr::null_mut();
                let dup_ok = DuplicateTokenEx(
                    user_token,
                    MAXIMUM_ALLOWED,
                    std::ptr::null(),
                    SecurityImpersonation,
                    TokenPrimary,
                    &mut primary_token,
                );
                let _ = CloseHandle(user_token);
                if dup_ok != 0 {
                    let mut env_block: *mut core::ffi::c_void = std::ptr::null_mut();
                    let _ = CreateEnvironmentBlock(&mut env_block, primary_token, 0);
                    let mut cmd_w = to_wide_null(&cmd_line);
                    let work_w = to_wide_null(&wd.to_string_lossy());
                    let mut desktop_w = to_wide_null("winsta0\\default");
                    let mut si: STARTUPINFOW = std::mem::zeroed();
                    si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
                    si.lpDesktop = desktop_w.as_mut_ptr();
                    let mut pi: PROCESS_INFORMATION = std::mem::zeroed();

                    let created = CreateProcessAsUserW(
                        primary_token,
                        std::ptr::null(),
                        cmd_w.as_mut_ptr(),
                        std::ptr::null(),
                        std::ptr::null(),
                        0,
                        CREATE_UNICODE_ENVIRONMENT,
                        env_block,
                        work_w.as_ptr(),
                        &si,
                        &mut pi,
                    );
                    if !env_block.is_null() {
                        let _ = DestroyEnvironmentBlock(env_block);
                    }
                    let _ = CloseHandle(primary_token);
                    if created != 0 {
                        let _ = CloseHandle(pi.hThread);
                        let _ = CloseHandle(pi.hProcess);
                        return true;
                    }
                }
            }
        }
    }

    let mut cmd = std::process::Command::new(exe_path);
    cmd.current_dir(wd);
    if !trimmed_args.is_empty() {
        for part in trimmed_args.split_whitespace() {
            cmd.arg(part);
        }
    }
    cmd.spawn().is_ok()
}
