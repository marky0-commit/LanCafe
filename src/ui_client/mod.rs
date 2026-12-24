pub mod lock_overlay;
pub mod session_hud;

use crate::config::{AppConfig, DataPaths};
use crate::net::client::{ClientUiEvent, LanClient};
use crate::security::backup::PolicyBackupSnapshot;
use crate::security::kbd_hook::{install_keyboard_hook, remove_keyboard_hook, SharedHookState};
use crate::security::os_detect::detect_windows_version;
use crate::security::policies::{
    apply_lockdown_policies, lift_all_lockdown_policies, refresh_explorer_shell, RestrictionConfig,
};
use crate::security::watchdog::spawn_process_watchdog;
use crate::security::{LockExecutionMode, SecurityJournal, WinRegBackend};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::ptr::null_mut;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use windows_sys::Win32::Foundation::{HINSTANCE, HWND};
use windows_sys::Win32::UI::Controls::{
    TTTOOLINFOW, TTM_ADDTOOLW, TTM_SETMAXTIPWIDTH, TTF_IDISHWND, TTF_SUBCLASS, TTS_ALWAYSTIP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, SendMessageW, WS_EX_TOPMOST, WS_POPUP};

pub fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

/// Creates a native Win32 tooltip host window (`tooltips_class32`).
pub unsafe fn create_tooltip_host(hinst: HINSTANCE, owner: HWND) -> HWND {
    let cls = wide("tooltips_class32");
    let tip = CreateWindowExW(
        WS_EX_TOPMOST,
        cls.as_ptr(),
        std::ptr::null(),
        WS_POPUP | TTS_ALWAYSTIP,
        0,
        0,
        0,
        0,
        owner,
        null_mut(),
        hinst,
        std::ptr::null(),
    );
    if !tip.is_null() {
        SendMessageW(tip, TTM_SETMAXTIPWIDTH, 0, 320);
    }
    tip
}

/// Attaches a hover tooltip string to any child HWND control.
pub unsafe fn attach_win32_tooltip(tip_hwnd: HWND, owner: HWND, ctrl: HWND, text: &str) {
    if tip_hwnd.is_null() || ctrl.is_null() {
        return;
    }
    let mut text_w = wide(text);
    let mut ti: TTTOOLINFOW = std::mem::zeroed();
    ti.cbSize = std::mem::size_of::<TTTOOLINFOW>() as u32;
    ti.uFlags = TTF_IDISHWND | TTF_SUBCLASS;
    ti.hwnd = owner;
    ti.uId = ctrl as usize;
    ti.lpszText = text_w.as_mut_ptr();
    SendMessageW(tip_hwnd, TTM_ADDTOOLW, 0, &ti as *const TTTOOLINFOW as isize);
}

/// Launches the pure Win32 GDI Client (~8-18 MB RAM, 0.00% GPU).
/// Strictly refuses to create topmost windows or hooks unless `exec_mode == Live`.
pub fn run_client_ui(cfg: AppConfig, paths: DataPaths, exec_mode: LockExecutionMode) -> Result<(), String> {
    let journal = SecurityJournal::new();
    let client = LanClient::start(cfg.clone(), paths.clone(), exec_mode, None, journal.clone())
        .map_err(|e| e.to_string())?;

    if !exec_mode.is_live() {
        return Ok(());
    }

    let os_ver = detect_windows_version();
    let backend = WinRegBackend;
    let init_restrictions = RestrictionConfig {
        hidden_drives_mask: cfg.hidden_drives_mask,
        ..RestrictionConfig::default()
    };
    let backup = apply_lockdown_policies(
        &backend,
        Some(&paths.policy_backup_file),
        init_restrictions,
        os_ver.tier,
        &journal,
    )
    .ok();
    refresh_explorer_shell(exec_mode, init_restrictions.effective_drives_mask() > 0, &journal);

    let hook_state = Arc::new(SharedHookState::default());
    let _ = install_keyboard_hook(exec_mode, hook_state.clone(), &journal);

    let in_maint = Arc::new(AtomicBool::new(false));
    let restrictions = Arc::new(parking_lot::Mutex::new(init_restrictions));
    let allowlist = Arc::new(parking_lot::Mutex::new(crate::config::DEFAULT_ALLOWLIST_CSV.to_string()));
    spawn_process_watchdog(
        exec_mode,
        in_maint.clone(),
        restrictions.clone(),
        allowlist.clone(),
        client.stop.clone(),
    );

    let maint_flag = paths.maintenance_flag_file();
    let ui_res = lock_overlay::run_win32_client_loop(
        cfg,
        client.clone(),
        hook_state,
        in_maint,
        restrictions,
        allowlist,
        backup,
        paths.policy_backup_file,
        maint_flag.clone(),
        journal.clone(),
    );

    let _ = std::fs::remove_file(&maint_flag);
    remove_keyboard_hook(exec_mode, &journal);
    client.stop();
    if let Some(_snap) = PolicyBackupSnapshot::load(&paths.config_file.with_file_name("policy_backup.json")) {
        let _ = lift_all_lockdown_policies(&backend, &journal);
        refresh_explorer_shell(exec_mode, true, &journal);
    }
    ui_res
}

#[allow(dead_code)]
pub fn handle_ui_event_summary(ev: &ClientUiEvent) -> Option<String> {
    match ev {
        ClientUiEvent::LowTimeToast { remaining_seconds } => {
            Some(format!("{} remaining — see Cashier to top up!", crate::config::format_duration_hms(*remaining_seconds)))
        }
        ClientUiEvent::ChatReceived { sender, body } => Some(format!("{sender}: {body}")),
        _ => None,
    }
}
