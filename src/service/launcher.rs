use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

/// Supervises the interactive desktop `--client-agent` process from Session 0.
pub fn run_agent_supervisor(stop: Arc<AtomicBool>) {
    let exe_path = match std::env::current_exe() {
        Ok(p) => p.to_string_lossy().into_owned(),
        Err(_) => return,
    };
    let cmd_line = format!("\"{exe_path}\" --client-agent");

    while !stop.load(Ordering::Relaxed) {
        if let Some(proc_handle) = spawn_in_active_console_session(&cmd_line) {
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
        // Respawn delay capped at 250ms per architecture spec
        thread::sleep(Duration::from_millis(250));
    }
}

fn spawn_in_active_console_session(cmd_line: &str) -> Option<windows_sys::Win32::Foundation::HANDLE> {
    unsafe {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::Security::{
            DuplicateTokenEx, SecurityIdentification, TokenPrimary,
        };
        const MAXIMUM_ALLOWED: u32 = 0x0200_0000;
        use windows_sys::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
        use windows_sys::Win32::System::RemoteDesktop::{
            WTSGetActiveConsoleSessionId, WTSQueryUserToken,
        };
        use windows_sys::Win32::System::Threading::{
            CreateProcessAsUserW, CREATE_UNICODE_ENVIRONMENT, PROCESS_INFORMATION, STARTUPINFOW,
        };

        let session_id = WTSGetActiveConsoleSessionId();
        if session_id == u32::MAX {
            return None;
        }
        let mut user_token: windows_sys::Win32::Foundation::HANDLE = std::ptr::null_mut();
        if WTSQueryUserToken(session_id, &mut user_token) == 0 {
            return None;
        }
        let mut primary_token: windows_sys::Win32::Foundation::HANDLE = std::ptr::null_mut();
        let dup_ok = DuplicateTokenEx(
            user_token,
            MAXIMUM_ALLOWED,
            std::ptr::null(),
            SecurityIdentification,
            TokenPrimary,
            &mut primary_token,
        );
        let _ = CloseHandle(user_token);
        if dup_ok == 0 {
            return None;
        }

        let mut env_block: *mut core::ffi::c_void = std::ptr::null_mut();
        let _ = CreateEnvironmentBlock(&mut env_block, primary_token, 0);

        let mut cmd_w = to_wide_null(cmd_line);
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
            std::ptr::null(),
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
