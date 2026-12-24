#![cfg_attr(not(test), windows_subsystem = "windows")]

use lancafe::billing::{open_time_billable_pesos, prepaid_seconds_for_pesos};
use lancafe::config::{
    acquire_server_single_instance, cleanup_old_update_binary, focus_existing_server_window,
    report_fatal_startup_error, AppConfig, AppRole, DataPaths, APP_VERSION,
};
use lancafe::db::Database;
use lancafe::net::client::{current_process_ram_mb, LanClient};
use lancafe::net::protocol::StopReason;
use lancafe::net::server::LanServer;
use lancafe::security::kbd_hook::{evaluate_key_event, KeyDecision, VK_LWIN, VK_TAB, VK_U};
use lancafe::security::os_detect::classify_build;
use lancafe::security::policies::{
    apply_lockdown_policies, compute_drive_mask, restore_lockdown_policies, RestrictionConfig,
};
use lancafe::security::{
    InMemoryRegBackend, LockExecutionMode, RegRoot, RegValue, RegistryBackend, SecurityAction,
    SecurityJournal,
};
use lancafe::ui_server;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::time::Duration;

fn attach_parent_console_if_present() {
    unsafe {
        use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

fn enable_dpi_awareness() {
    unsafe {
        use windows_sys::Win32::UI::HiDpi::{
            SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        };
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

fn run_server_self_test(paths: &DataPaths) -> Result<(), String> {
    let root_existed = paths.root.exists();
    let scratch = paths.root.join("selftest_tmp");
    let _ = std::fs::remove_dir_all(&scratch);
    let test_paths = DataPaths::from_root(scratch.clone());
    test_paths.ensure_dirs().map_err(|e| e.to_string())?;

    let result = (|| -> Result<(), String> {
        if open_time_billable_pesos(3600, 360, 1) != 10
            || open_time_billable_pesos(3660, 360, 1) != 11
            || prepaid_seconds_for_pesos(10, 360) != 3600
        {
            return Err("Billing math verification failed".into());
        }
        let tier = classify_build(22631);
        if compute_drive_mask(&['D', 'E']) != 24 {
            return Err("NoDrives D:+E: mask must be 24".into());
        }
        if evaluate_key_event(VK_LWIN, false, false, false, false, false, false, true, false)
            != KeyDecision::Block
            || evaluate_key_event(VK_TAB, true, false, false, false, true, false, true, false)
                != KeyDecision::Block
            || evaluate_key_event(VK_U, true, true, true, false, true, false, true, false)
                != KeyDecision::TriggerAdminModal
        {
            return Err("Keyboard lockdown matrix check failed".into());
        }
        let reg = InMemoryRegBackend::new();
        let j = SecurityJournal::new();
        let snap = apply_lockdown_policies(&reg, None, RestrictionConfig::default(), tier, &j)
            .map_err(|e| e.to_string())?;
        if reg.get_value(RegRoot::Hkcu, lancafe::security::policies::POL_EXPLORER, "NoDrives")
            != Some(RegValue::Dword(24))
            || reg.get_value(
                RegRoot::Hklm,
                lancafe::security::policies::POL_EXPLORER,
                "NoViewOnDrive",
            ) != Some(RegValue::Dword(24))
        {
            return Err("Dual-hive NoDrives / NoViewOnDrive policy check failed".into());
        }
        restore_lockdown_policies(&reg, &snap, &j).map_err(|e| e.to_string())?;

        let db = Database::open(&test_paths.db_file).map_err(|e| e.to_string())?;
        let srv_paths = DataPaths::from_root(scratch.join("srv"));
        let server =
            LanServer::start(db.clone(), srv_paths, "127.0.0.1", 0, 0, "SelfTestCafe".into())
                .map_err(|e| e.to_string())?;

        let cli_paths = DataPaths::from_root(scratch.join("cli"));
        let cli_cfg = AppConfig {
            role: AppRole::Client,
            station_name: "PC-TEST".into(),
            udp_port: server.udp_port,
            tcp_port: server.tcp_port,
            ..AppConfig::default()
        };
        let client = LanClient::start(
            cli_cfg,
            cli_paths,
            LockExecutionMode::SimulatedHeadless,
            Some(Ipv4Addr::LOCALHOST),
            SecurityJournal::new(),
        )
        .map_err(|e| e.to_string())?;

        let mut connected = false;
        for _ in 0..40 {
            if client.connected.load(std::sync::atomic::Ordering::Relaxed)
                && !server.list_stations_snapshot().is_empty()
            {
                connected = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if !connected {
            client.stop();
            server.stop();
            return Err("Client failed to auto-discover & complete AEAD handshake".into());
        }

        let tid = server.list_stations_snapshot()[0].id.clone();
        server
            .start_prepaid(&tid, 1000, 3600, Some(1), None, 360, "Guest")
            .map_err(|e| e.to_string())?;
        std::thread::sleep(Duration::from_millis(250));
        server
            .stop_session(&tid, StopReason::ZeroTime)
            .map_err(|e| e.to_string())?;
        std::thread::sleep(Duration::from_millis(250));

        let events = client.journal.snapshot();
        let saw_cleanup = events
            .iter()
            .any(|e| matches!(e, SecurityAction::SessionCleanupExecuted { .. }));
        let saw_clip = events
            .iter()
            .any(|e| matches!(e, SecurityAction::ClipboardCleared));

        client.stop();
        server.stop();
        drop(client);
        drop(server);
        drop(db);

        if !saw_cleanup || !saw_clip {
            return Err("SimulatedHeadless cleanup/clipboard journal missing session-end actions".into());
        }

        let ram_mb = current_process_ram_mb();
        println!("Server self-test RAM working set: {ram_mb} MB (budget: < 100 MB)");
        if ram_mb >= 100 {
            return Err(format!("RAM footprint {ram_mb} MB exceeded 100 MB budget"));
        }
        Ok(())
    })();

    for _ in 0..25 {
        if !scratch.exists() || std::fs::remove_dir_all(&scratch).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    if !root_existed {
        let _ = std::fs::remove_dir(&paths.root);
    }
    result
}

fn main() {
    enable_dpi_awareness();
    cleanup_old_update_binary();
    let args: Vec<String> = std::env::args().collect();

    let mut data_dir_override: Option<PathBuf> = None;
    let mut mode_flag: Option<&str> = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--data-dir" if i + 1 < args.len() => {
                data_dir_override = Some(PathBuf::from(&args[i + 1]));
                i += 2;
                continue;
            }
            "--server" | "--self-test" | "--help" | "--version" => {
                mode_flag = Some(args[i].as_str());
            }
            _ => {}
        }
        i += 1;
    }

    let exec_mode = LockExecutionMode::resolve(false);

    if matches!(mode_flag, Some("--self-test" | "--help" | "--version")) {
        attach_parent_console_if_present();
    }

    if mode_flag == Some("--version") {
        println!("LanCafeServer {APP_VERSION} (Windows 10/11 Cashier Console & LAN Hub)");
        return;
    }
    if mode_flag == Some("--help") {
        println!("LanCafeServer {APP_VERSION}");
        println!("  (default)          Launch LanCafe Server Console (never runs installer wizard)");
        println!("  --self-test        Run headless SimulatedHeadless Server+Client verification");
        println!("  --data-dir <path>  Override canonical data directory");
        return;
    }

    let paths = match DataPaths::resolve_for_mode(data_dir_override.as_deref(), exec_mode, false) {
        Ok(p) => p,
        Err(e) => {
            report_fatal_startup_error(
                None,
                exec_mode,
                "LanCafe Server Startup Error",
                &format!("Could not resolve data folder: {e}"),
            );
            std::process::exit(1);
        }
    };

    if mode_flag == Some("--self-test") {
        if let Err(e) = run_server_self_test(&paths) {
            eprintln!("SERVER SELF-TEST FAILED: {e}");
            std::process::exit(1);
        }
        println!("SERVER SELF-TEST PASSED");
        return;
    }

    // Strict Server Single-Instance Guard: re-launching brings the existing Server Console to the front!
    let _guard = match acquire_server_single_instance(exec_mode) {
        Some(g) => g,
        None => {
            if !focus_existing_server_window(exec_mode) {
                report_fatal_startup_error(
                    Some(&paths),
                    exec_mode,
                    "LanCafe Server Already Running",
                    "Another instance of LanCafeServer.exe is already running on this PC.\nCheck your taskbar or Task Manager if the window is minimized.",
                );
            }
            return;
        }
    };

    let mut cfg = paths.load_config();
    cfg.role = AppRole::Server;
    if let Err(e) = ui_server::run_server_gui(cfg, paths.clone()) {
        report_fatal_startup_error(
            Some(&paths),
            exec_mode,
            "LanCafe Server Startup Error",
            &e,
        );
        std::process::exit(1);
    }
}
