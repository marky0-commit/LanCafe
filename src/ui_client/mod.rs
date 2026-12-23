pub mod lock_overlay;
pub mod session_hud;

use crate::config::{AppConfig, DataPaths};
use crate::net::client::{ClientUiEvent, LanClient};
use crate::security::backup::PolicyBackupSnapshot;
use crate::security::kbd_hook::{install_keyboard_hook, remove_keyboard_hook, SharedHookState};
use crate::security::os_detect::detect_windows_version;
use crate::security::policies::{apply_lockdown_policies, restore_lockdown_policies};
use crate::security::watchdog::spawn_process_watchdog;
use crate::security::{LockExecutionMode, SecurityJournal, WinRegBackend};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

/// Launches the pure Win32 GDI Client (~8-16 MB RAM, 0.00% GPU).
/// Strictly refuses to create topmost windows or hooks unless `exec_mode == Live`.
pub fn run_client_ui(cfg: AppConfig, paths: DataPaths, exec_mode: LockExecutionMode) -> Result<(), String> {
    let journal = SecurityJournal::new();
    let client = LanClient::start(cfg.clone(), paths.clone(), exec_mode, None, journal.clone())
        .map_err(|e| e.to_string())?;

    if !exec_mode.is_live() {
        // In SimulatedHeadless mode, never create lock overlays or hooks on dev desktop.
        return Ok(());
    }

    let os_ver = detect_windows_version();
    let backend = WinRegBackend;
    let backup = apply_lockdown_policies(
        &backend,
        Some(&paths.policy_backup_file),
        cfg.hidden_drives_mask,
        os_ver.tier,
        &journal,
    )
    .ok();

    let hook_state = Arc::new(SharedHookState::default());
    let _ = install_keyboard_hook(exec_mode, hook_state.clone(), &journal);

    let in_maint = Arc::new(AtomicBool::new(false));
    let allowlist = Arc::new(parking_lot::Mutex::new(crate::config::DEFAULT_ALLOWLIST_CSV.to_string()));
    spawn_process_watchdog(exec_mode, in_maint.clone(), allowlist.clone(), client.stop.clone());

    let ui_res = lock_overlay::run_win32_client_loop(
        cfg,
        client.clone(),
        hook_state,
        in_maint,
        allowlist,
        backup,
        paths.policy_backup_file,
        journal.clone(),
    );

    remove_keyboard_hook(exec_mode, &journal);
    client.stop();
    if let Some(snap) = PolicyBackupSnapshot::load(&paths.config_file.with_file_name("policy_backup.json")) {
        let _ = restore_lockdown_policies(&backend, &snap, &journal);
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
