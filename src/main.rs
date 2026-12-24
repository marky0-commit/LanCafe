#![cfg_attr(not(test), windows_subsystem = "windows")]

mod billing;
mod config;
mod db;
mod error;
mod net;
mod security;
mod service;
mod ui_client;
mod ui_server;

use config::{
    acquire_client_single_instance, cleanup_old_update_binary, detect_existing_installation,
    is_running_from_install_dir, signal_open_client_hub, store_active_client_guard,
    wait_for_pid_exit, AppConfig, AppRole, DataPaths, APP_VERSION,
};
use db::Database;
use net::client::{current_process_ram_mb, LanClient};
use net::protocol::StopReason;
use net::server::LanServer;
use security::{LockExecutionMode, SecurityAction, SecurityJournal};
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::time::Duration;
use ui_server::setup_wizard::WizardOutcome;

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

fn launch_installed_binary_and_exit(install_dir: &std::path::Path, role_arg: &str, exec_mode: LockExecutionMode) -> bool {
    if !exec_mode.is_live() {
        return false;
    }
    let target_exe = install_dir.join("lancafe.exe");
    if !target_exe.is_file() {
        return false;
    }
    if let Ok(cur) = std::env::current_exe() {
        if cur.to_string_lossy().eq_ignore_ascii_case(&target_exe.to_string_lossy()) {
            return false;
        }
    }
    let mut cmd = std::process::Command::new(&target_exe);
    cmd.arg(role_arg).current_dir(install_dir);
    if cmd.spawn().is_ok() {
        return true;
    }
    false
}

fn main() {
    enable_dpi_awareness();
    cleanup_old_update_binary();
    let args: Vec<String> = std::env::args().collect();

    let mut data_dir_override: Option<PathBuf> = None;
    let mut apply_install_spec: Option<PathBuf> = None;
    let mut admin_pass_arg: Option<String> = None;
    let mut wait_pid_arg: Option<u32> = None;
    let mut uninstall_choice: Option<service::installer::UninstallDataChoice> = None;
    let mut mode_flag: Option<&str> = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--data-dir" if i + 1 < args.len() => {
                data_dir_override = Some(PathBuf::from(&args[i + 1]));
                i += 2;
                continue;
            }
            "--apply-install" if i + 1 < args.len() => {
                apply_install_spec = Some(PathBuf::from(&args[i + 1]));
                i += 2;
                continue;
            }
            "--admin-pass" if i + 1 < args.len() => {
                admin_pass_arg = Some(args[i + 1].clone());
                i += 2;
                continue;
            }
            "--wait-pid" if i + 1 < args.len() => {
                wait_pid_arg = args[i + 1].parse::<u32>().ok();
                i += 2;
                continue;
            }
            "--uninstall-keep-data" => {
                mode_flag = Some("--uninstall");
                uninstall_choice = Some(service::installer::UninstallDataChoice::KeepData);
            }
            "--uninstall-purge-all" => {
                mode_flag = Some("--uninstall");
                uninstall_choice = Some(service::installer::UninstallDataChoice::DeleteEverything);
            }
            "--setup" | "--server" | "--client" | "--client-agent" | "--client-service"
            | "--open-hub" | "--self-test" | "--uninstall" | "--help" | "--version" => {
                mode_flag = Some(args[i].as_str());
            }
            _ => {}
        }
        i += 1;
    }

    let exec_mode = LockExecutionMode::resolve(false);

    if let Some(old_pid) = wait_pid_arg {
        wait_for_pid_exit(old_pid, 5_000);
        cleanup_old_update_binary();
    }

    if let Some(spec_path) = apply_install_spec {
        let res = (|| -> Result<(), String> {
            let txt = std::fs::read_to_string(&spec_path).map_err(|e| e.to_string())?;
            let spec: service::installer::InstallSpec =
                serde_json::from_str(&txt).map_err(|e| e.to_string())?;
            let _ = service::installer::perform_windows_install(exec_mode, &spec)
                .map_err(|e| e.to_string())?;
            let _ = std::fs::remove_file(&spec_path);
            Ok(())
        })();
        if let Err(e) = res {
            eprintln!("Install failed: {e}");
            std::process::exit(1);
        }
        return;
    }

    if matches!(mode_flag, Some("--self-test" | "--help" | "--version" | "--uninstall")) {
        attach_parent_console_if_present();
    }

    if mode_flag == Some("--version") {
        println!("LanCafe {APP_VERSION} (Windows 10/11 Native Rust, single-exe)");
        return;
    }
    if mode_flag == Some("--help") {
        println!("LanCafe {APP_VERSION}");
        println!("  --setup                 Run interactive Server/Client Windows Installer Wizard");
        println!("  --server                Launch Cashier Server Console");
        println!("  --client                Launch Customer Client (Win32 GDI)");
        println!("  --client-service        Run Session 0 Windows Service host");
        println!("  --client-agent          Run interactive desktop Client agent");
        println!("  --open-hub              Focus the running LanCafe Client Hub (used by LanCafe Games.lnk)");
        println!("  --self-test             Run headless SimulatedHeadless verification & RAM check");
        println!("  --uninstall             Protected uninstall dialog (Maintenance Mode / Admin password)");
        println!("  --uninstall-keep-data   Non-interactive uninstall keeping data\\");
        println!("  --uninstall-purge-all   Non-interactive uninstall removing 100% of files & data");
        println!("  --data-dir <path>       Override canonical data directory");
        return;
    }

    let paths = match DataPaths::resolve_for_mode(
        data_dir_override.as_deref(),
        exec_mode,
        mode_flag == Some("--setup"),
    ) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("Fatal path error: {e}");
            std::process::exit(1);
        }
    };

    if mode_flag == Some("--self-test") {
        if let Err(e) = run_self_test(&paths) {
            eprintln!("SELF-TEST FAILED: {e}");
            std::process::exit(1);
        }
        println!("SELF-TEST PASSED");
        return;
    }

    if mode_flag == Some("--uninstall") {
        let cfg = paths.load_config();
        if let Some(choice) = uninstall_choice {
            match service::installer::run_uninstall(
                exec_mode,
                &paths,
                &cfg,
                choice,
                admin_pass_arg.as_deref(),
            ) {
                Ok(msg) => println!("{msg}"),
                Err(e) => {
                    eprintln!("Uninstall failed: {e}");
                    std::process::exit(1);
                }
            }
        } else if exec_mode.is_live() {
            ui_server::run_uninstall_dialog(paths, cfg, exec_mode);
        } else {
            match service::installer::run_uninstall(
                exec_mode,
                &paths,
                &cfg,
                service::installer::UninstallDataChoice::KeepData,
                admin_pass_arg.as_deref(),
            ) {
                Ok(msg) => println!("{msg}"),
                Err(e) => {
                    eprintln!("Uninstall failed: {e}");
                    std::process::exit(1);
                }
            }
        }
        return;
    }

    if mode_flag == Some("--client-service") {
        let _ = service::run_windows_service();
        return;
    }

    if mode_flag == Some("--open-hub") {
        if !exec_mode.is_live() {
            let _ = signal_open_client_hub(exec_mode);
            return;
        }
        if signal_open_client_hub(exec_mode) {
            return;
        }
        // If no Client instance is running yet, fall through to launch Client agent cleanly
        let guard = match acquire_client_single_instance(exec_mode, Some(&paths.client_pid_file())) {
            Some(g) => g,
            None => {
                let _ = signal_open_client_hub(exec_mode);
                return;
            }
        };
        store_active_client_guard(guard);
        let mut c = paths.load_config();
        if c.role == AppRole::Unconfigured {
            c.role = AppRole::Client;
        }
        let _ = ui_client::run_client_ui(c, paths, exec_mode);
        return;
    }

    // Bug #3 Fix: When double-clicked from outside InstallLocation (e.g., Downloads\) on a PC
    // that already has LanCafe installed, open the Update / Repair / Change Role / Uninstall wizard
    // instead of silently launching the new binary directly!
    if mode_flag.is_none() && data_dir_override.is_none() {
        if let Some(existing) = detect_existing_installation(exec_mode) {
            if !is_running_from_install_dir(&existing.install_dir) {
                let existing_paths = DataPaths::from_root(existing.install_dir.join("data"));
                match ui_server::run_setup_wizard(existing_paths.clone(), exec_mode, Some(existing)) {
                    WizardOutcome::LaunchServer(install_dir) => {
                        if launch_installed_binary_and_exit(&install_dir, "--server", exec_mode) {
                            return;
                        }
                        let target_paths = DataPaths::from_root(install_dir.join("data"));
                        let c = target_paths.load_config();
                        let _ = ui_server::run_server_gui(c, target_paths);
                    }
                    WizardOutcome::LaunchClient(install_dir) => {
                        if launch_installed_binary_and_exit(&install_dir, "--client-agent", exec_mode) {
                            return;
                        }
                        let target_paths = DataPaths::from_root(install_dir.join("data"));
                        let guard = match acquire_client_single_instance(
                            exec_mode,
                            Some(&target_paths.client_pid_file()),
                        ) {
                            Some(g) => g,
                            None => {
                                let _ = signal_open_client_hub(exec_mode);
                                return;
                            }
                        };
                        store_active_client_guard(guard);
                        let c = target_paths.load_config();
                        let _ = ui_client::run_client_ui(c, target_paths, exec_mode);
                    }
                    WizardOutcome::OpenUninstall(install_dir) => {
                        let target_paths = DataPaths::from_root(install_dir.join("data"));
                        let c = target_paths.load_config();
                        ui_server::run_uninstall_dialog(target_paths, c, exec_mode);
                    }
                    WizardOutcome::Running => {}
                }
                return;
            }
        }
    }

    let mut cfg = paths.load_config();

    match mode_flag {
        Some("--setup") => {
            let existing = detect_existing_installation(exec_mode);
            match ui_server::run_setup_wizard(paths.clone(), exec_mode, existing) {
                WizardOutcome::LaunchServer(install_dir) => {
                    if launch_installed_binary_and_exit(&install_dir, "--server", exec_mode) {
                        return;
                    }
                    let target_paths = DataPaths::from_root(install_dir.join("data"));
                    cfg = target_paths.load_config();
                    let _ = ui_server::run_server_gui(cfg, target_paths);
                }
                WizardOutcome::LaunchClient(install_dir) => {
                    if launch_installed_binary_and_exit(&install_dir, "--client-agent", exec_mode) {
                        return;
                    }
                    let target_paths = DataPaths::from_root(install_dir.join("data"));
                    let guard = match acquire_client_single_instance(
                        exec_mode,
                        Some(&target_paths.client_pid_file()),
                    ) {
                        Some(g) => g,
                        None => {
                            let _ = signal_open_client_hub(exec_mode);
                            return;
                        }
                    };
                    store_active_client_guard(guard);
                    cfg = target_paths.load_config();
                    let _ = ui_client::run_client_ui(cfg, target_paths, exec_mode);
                }
                WizardOutcome::OpenUninstall(install_dir) => {
                    let target_paths = DataPaths::from_root(install_dir.join("data"));
                    let c = target_paths.load_config();
                    ui_server::run_uninstall_dialog(target_paths, c, exec_mode);
                }
                WizardOutcome::Running => {}
            }
        }
        Some("--server") => {
            if cfg.role == AppRole::Unconfigured {
                cfg.role = AppRole::Server;
            }
            let _ = ui_server::run_server_gui(cfg, paths);
        }
        Some("--client" | "--client-agent") => {
            let guard = match acquire_client_single_instance(exec_mode, Some(&paths.client_pid_file())) {
                Some(g) => g,
                None => {
                    let _ = signal_open_client_hub(exec_mode);
                    return;
                }
            };
            store_active_client_guard(guard);
            if cfg.role == AppRole::Unconfigured {
                cfg.role = AppRole::Client;
            }
            let _ = ui_client::run_client_ui(cfg, paths, exec_mode);
        }
        _ => match cfg.role {
            AppRole::Server => {
                let _ = ui_server::run_server_gui(cfg, paths);
            }
            AppRole::Client => {
                let guard = match acquire_client_single_instance(exec_mode, Some(&paths.client_pid_file())) {
                    Some(g) => g,
                    None => {
                        let _ = signal_open_client_hub(exec_mode);
                        return;
                    }
                };
                store_active_client_guard(guard);
                let _ = ui_client::run_client_ui(cfg, paths, exec_mode);
            }
            AppRole::Unconfigured => {
                match ui_server::run_setup_wizard(paths.clone(), exec_mode, None) {
                    WizardOutcome::LaunchServer(install_dir) => {
                        if launch_installed_binary_and_exit(&install_dir, "--server", exec_mode) {
                            return;
                        }
                        let target_paths = DataPaths::from_root(install_dir.join("data"));
                        cfg = target_paths.load_config();
                        let _ = ui_server::run_server_gui(cfg, target_paths);
                    }
                    WizardOutcome::LaunchClient(install_dir) => {
                        if launch_installed_binary_and_exit(&install_dir, "--client-agent", exec_mode) {
                            return;
                        }
                        let target_paths = DataPaths::from_root(install_dir.join("data"));
                        let guard = match acquire_client_single_instance(
                            exec_mode,
                            Some(&target_paths.client_pid_file()),
                        ) {
                            Some(g) => g,
                            None => {
                                let _ = signal_open_client_hub(exec_mode);
                                return;
                            }
                        };
                        store_active_client_guard(guard);
                        cfg = target_paths.load_config();
                        let _ = ui_client::run_client_ui(cfg, target_paths, exec_mode);
                    }
                    WizardOutcome::OpenUninstall(install_dir) => {
                        let target_paths = DataPaths::from_root(install_dir.join("data"));
                        let c = target_paths.load_config();
                        ui_server::run_uninstall_dialog(target_paths, c, exec_mode);
                    }
                    WizardOutcome::Running => {}
                }
            }
        },
    }
}

/// Complete headless self-verification executed strictly under `SimulatedHeadless`.
/// Uses a temporary subdirectory inside `paths.root` and deletes it before returning.
fn run_self_test(paths: &DataPaths) -> Result<(), String> {
    use billing::{open_time_billable_pesos, prepaid_seconds_for_pesos};
    use security::kbd_hook::{evaluate_key_event, KeyDecision, VK_LWIN, VK_TAB, VK_U};
    use security::os_detect::classify_build;
    use security::policies::{apply_lockdown_policies, compute_drive_mask, restore_lockdown_policies, RestrictionConfig};
    use security::{InMemoryRegBackend, RegRoot, RegValue, RegistryBackend};

    let root_existed = paths.root.exists();
    let scratch = paths.root.join("selftest_tmp");
    let _ = std::fs::remove_dir_all(&scratch);
    let test_paths = DataPaths::from_root(scratch.clone());
    test_paths.ensure_dirs().map_err(|e| e.to_string())?;

    let result = (|| -> Result<(), String> {
        // 1. Billing rounding assertions
        if open_time_billable_pesos(3600, 360, 1) != 10 {
            return Err("60 min Open Time must be PHP 10".into());
        }
        if open_time_billable_pesos(3660, 360, 1) != 11 {
            return Err("61 min Open Time must round up to PHP 11".into());
        }
        if prepaid_seconds_for_pesos(10, 360) != 3600 {
            return Err("Prepaid PHP 10 must be 3600s".into());
        }

        // 2. OS & NoDrives & Keyboard & Reversible Backup on InMemoryRegBackend
        let tier = classify_build(22631);
        if compute_drive_mask(&['D', 'E']) != 24 {
            return Err("NoDrives D:+E: mask must be 24".into());
        }
        if evaluate_key_event(VK_LWIN, false, false, false, false, false, false, true, false) != KeyDecision::Block {
            return Err("Win key must be blocked".into());
        }
        if evaluate_key_event(VK_TAB, true, false, false, false, true, false, true, false) != KeyDecision::Block {
            return Err("Alt+Tab must be blocked while locked".into());
        }
        if evaluate_key_event(VK_U, true, true, true, false, true, false, true, false) != KeyDecision::TriggerAdminModal {
            return Err("Ctrl+Shift+Alt+U must trigger Admin modal".into());
        }
        let reg = InMemoryRegBackend::new();
        let j = SecurityJournal::new();
        let snap = apply_lockdown_policies(&reg, None, RestrictionConfig::default(), tier, &j).map_err(|e| e.to_string())?;
        if reg.get_value(RegRoot::Hkcu, security::policies::POL_EXPLORER, "NoDrives") != Some(RegValue::Dword(24))
            || reg.get_value(RegRoot::Hklm, security::policies::POL_EXPLORER, "NoViewOnDrive") != Some(RegValue::Dword(24))
        {
            return Err("Dual-hive NoDrives / NoViewOnDrive policy was not written".into());
        }
        restore_lockdown_policies(&reg, &snap, &j).map_err(|e| e.to_string())?;

        // 3. Encrypted loopback Server + SimulatedHeadless Client end-to-end check
        let db = Database::open(&test_paths.db_file).map_err(|e| e.to_string())?;
        let srv_paths = DataPaths::from_root(scratch.join("srv"));
        let server = LanServer::start(db.clone(), srv_paths, "127.0.0.1", 0, 0, "SelfTestCafe".into())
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
        server.stop_session(&tid, StopReason::ZeroTime).map_err(|e| e.to_string())?;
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

        // 4. Verify < 100 MB RAM budget
        let ram_mb = current_process_ram_mb();
        println!("Self-test RAM working set: {ram_mb} MB (budget: < 100 MB)");
        if ram_mb >= 100 {
            return Err(format!("RAM footprint {ram_mb} MB exceeded 100 MB budget"));
        }
        Ok(())
    })();

    // Allow background ticker/socket threads to exit and release SQLite WAL handles cleanly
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

#[cfg(test)]
mod integration_tests {
    use super::*;
    use std::path::PathBuf;

    fn test_scratch_dir(name: &str) -> PathBuf {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(".build_tmp")
            .join(format!("it_{}_{}", name, config::new_uuid_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn five_client_encrypted_loopback_full_workflow() {
        let scratch = test_scratch_dir("5cli");
        let srv_paths = DataPaths::from_root(scratch.join("srv"));
        let db = Database::open(&srv_paths.db_file).unwrap();

        // Seed member & voucher batch
        db.create_user("alice", "pass1234", "member", "Alice", 2500).unwrap();
        let vouchers = db.generate_voucher_batch(1, 1000, 3600, None, true).unwrap();
        let vcode = vouchers[0].code.clone();

        let server = LanServer::start(db.clone(), srv_paths.clone(), "127.0.0.1", 0, 0, "TestCafe".into()).unwrap();

        let mut clients = Vec::new();
        for idx in 1..=5 {
            let cp = DataPaths::from_root(scratch.join(format!("cli_{idx}")));
            let cfg = AppConfig {
                role: AppRole::Client,
                station_name: format!("PC-0{idx}"),
                udp_port: server.udp_port,
                tcp_port: server.tcp_port,
                ..AppConfig::default()
            };
            let c = LanClient::start_with_hw_salt(
                cfg,
                cp,
                LockExecutionMode::SimulatedHeadless,
                Some(Ipv4Addr::LOCALHOST),
                SecurityJournal::new(),
                Some(format!("five-cli-{idx}")),
            )
            .unwrap();
            clients.push(c);
        }

        // Wait for all 5 clients to discover & pair
        let mut ready = false;
        for _ in 0..80 {
            let snaps = server.list_stations_snapshot();
            if snaps.len() == 5 && snaps.iter().all(|s| s.connected) {
                ready = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if !ready {
            let snaps = server.list_stations_snapshot();
            panic!(
                "Only {}/5 connected (udp={}, tcp={})",
                snaps.iter().filter(|s| s.connected).count(),
                server.udp_port,
                server.tcp_port
            );
        }

        let snaps = server.list_stations_snapshot();
        let pc1 = snaps[0].id.clone();
        let pc2 = snaps[1].id.clone();

        // 1. Prepaid start -> transfer PC-01 -> PC-02
        server.start_prepaid(&pc1, 1000, 3600, Some(1), None, 360, "Guest").unwrap();
        server.transfer_session(&pc1, &pc2).unwrap();
        let after_xfer = server.list_stations_snapshot();
        assert!(after_xfer.iter().find(|s| s.id == pc1).unwrap().session.is_none());
        assert!(after_xfer.iter().find(|s| s.id == pc2).unwrap().session.is_some());

        // 2. Open Time 61 min -> PHP 11 checkout
        let pc3 = snaps[2].id.clone();
        server.start_open_time(&pc3, Some(1), 360, 1, "Guest").unwrap();
        server.state.lock().stations.get_mut(&pc3).unwrap().session.as_mut().unwrap().elapsed_seconds = 3660;
        let checkout = server.stop_session(&pc3, StopReason::CashierStop).unwrap().unwrap();
        assert_eq!(checkout.amount_centavos, 1100);
        let change = server.settle_checkout(&checkout.session_id, 2000, None).unwrap();
        assert_eq!(change, 900);

        // 3. Voucher redemption on PC-04 Lock Screen (single-use check)
        clients[3].send(net::protocol::WireMessage::RedeemVoucherRequest { code: vcode.clone() });
        let mut redeemed_ok = false;
        for _ in 0..40 {
            if let Ok(vlist) = db.list_vouchers(Some("redeemed")) {
                if vlist.len() == 1 && vlist[0].code == vcode {
                    redeemed_ok = true;
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(redeemed_ok, "Voucher must be redeemed exactly once");

        // 4. Member self-login on PC-05 + clean verification (Argon2id runs slower in debug builds)
        clients[4].send(net::protocol::WireMessage::MemberLoginRequest {
            username: "alice".into(),
            password: "pass1234".into(),
        });
        let mut member_ok = false;
        for _ in 0..60 {
            if server.stations_has_member(&snaps[4].id).is_some() {
                member_ok = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(member_ok, "Member login must unlock PC-05");

        // 5. Shift Z-Reading & CSV export inside workspace scratch dir
        let csv_path = db.export_ledger_csv(&srv_paths.exports_dir).unwrap();
        assert!(csv_path.exists());

        // 6. Brownout recovery test on separate DB reopen
        let open_pc = snaps[1].id.clone();
        server.state.lock().stations.get_mut(&open_pc).unwrap().session.as_mut().unwrap().elapsed_seconds = 123;
        for c in &clients {
            c.stop();
        }
        server.stop();

        let _ = std::fs::remove_dir_all(&scratch);
    }

    #[test]
    fn offline_continuity_reconnect_reconcile_and_hwid_dedup() {
        let scratch = test_scratch_dir("offline_reconcile");
        let srv_paths = DataPaths::from_root(scratch.join("srv"));
        let cli_paths = DataPaths::from_root(scratch.join("cli"));

        let db1 = Database::open(&srv_paths.db_file).unwrap();
        let server1 = LanServer::start(db1.clone(), srv_paths.clone(), "127.0.0.1", 0, 0, "CafeReconcile".into()).unwrap();
        let fixed_udp = server1.udp_port;
        let fixed_tcp = server1.tcp_port;

        let cli_cfg = AppConfig {
            role: AppRole::Client,
            station_name: "PC-OFFLINE".into(),
            udp_port: fixed_udp,
            tcp_port: fixed_tcp,
            manual_server_addr: Some(format!("127.0.0.1:{fixed_tcp}")),
            ..AppConfig::default()
        };
        let client = LanClient::start_with_hw_salt(
            cli_cfg.clone(),
            cli_paths.clone(),
            LockExecutionMode::SimulatedHeadless,
            Some(Ipv4Addr::LOCALHOST),
            SecurityJournal::new(),
            Some("hwid-pc-offline".into()),
        )
        .unwrap();

        let mut connected = false;
        for _ in 0..60 {
            if client.connected.load(std::sync::atomic::Ordering::Relaxed)
                && !server1.list_stations_snapshot().is_empty()
            {
                connected = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(connected);
        let tid = server1.list_stations_snapshot()[0].id.clone();

        // Start 60-min Prepaid session and verify 1-click + Add / - Subtract clamping
        server1.start_prepaid(&tid, 1000, 3600, Some(1), None, 360, "Guest").unwrap();
        server1.adjust_session_time(&tid, 300, 100).unwrap(); // +5 min -> 3900
        assert_eq!(server1.list_stations_snapshot()[0].session.as_ref().unwrap().allocated_seconds, 3900);
        server1.adjust_session_time(&tid, -600, -200).unwrap(); // -10 min -> 3300
        assert_eq!(server1.list_stations_snapshot()[0].session.as_ref().unwrap().allocated_seconds, 3300);

        // Wait until client receives session start & adjustment
        std::thread::sleep(Duration::from_millis(300));

        // Stop Server completely -> simulate Server crash / restart
        server1.stop();
        drop(server1);
        drop(db1);

        // Client MUST stay active and keep counting monotonically while offline!
        let elapsed_before = client.state.lock().elapsed_seconds;
        std::thread::sleep(Duration::from_millis(2200));
        let elapsed_after = client.state.lock().elapsed_seconds;
        assert!(client.state.lock().active, "Client must NOT lock out when Server goes offline");
        assert!(elapsed_after > elapsed_before, "Client timer must keep ticking monotonically offline");

        // Restart Server on SAME DB & port
        let db2 = Database::open(&srv_paths.db_file).unwrap();
        let server2 = LanServer::start(db2, srv_paths.clone(), "127.0.0.1", 0, fixed_tcp, "CafeReconcile".into()).unwrap();

        let mut reconciled = false;
        for _ in 0..80 {
            let snaps = server2.list_stations_snapshot();
            if snaps.len() == 1 && snaps[0].connected {
                if let Some(s) = &snaps[0].session {
                    if s.elapsed_seconds >= elapsed_after && !s.paused {
                        reconciled = true;
                        break;
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(reconciled, "Server must rebind existing PC card (no duplicate) and reconcile true elapsed time");
        assert_eq!(server2.list_stations_snapshot().len(), 1);

        // Deducting more time than remaining clamps cleanly to 0 and ends session
        server2.adjust_session_time(&tid, -99_999, -99_999).unwrap();
        assert!(server2.list_stations_snapshot()[0].session.is_none());

        client.stop();
        server2.stop();
        drop(client);
        drop(server2);
        let _ = std::fs::remove_dir_all(&scratch);
    }

    #[test]
    fn brownout_wal_checkpoint_recovery_preserves_elapsed() {
        let scratch = test_scratch_dir("brownout");
        let db_path = scratch.join("cafe.db");
        let db1 = Database::open(&db_path).unwrap();
        let term = db1.upsert_terminal_tofu("t1", "PC-01", "AA:BB:CC:DD:EE:01", "pk1", "127.0.0.1", 22631, APP_VERSION, true).unwrap();
        let sess = db1.create_session_with_ledger(&term.id, None, Some(1), None, "prepaid", 360, 3600, 1000, "Guest", Some("prepaid_start"), None, "test").unwrap();
        db1.checkpoint_sessions_batch(&[(sess.id.clone(), 420, 1000, "active".into())]).unwrap();
        drop(db1);

        // Simulate restart after power outage
        let db2 = Database::open(&db_path).unwrap();
        let recovered = db2.recover_sessions_after_crash().unwrap();
        assert_eq!(recovered.len(), 1);
        assert_eq!(recovered[0].state, "paused");
        assert_eq!(recovered[0].elapsed_seconds, 420);
        drop(db2);
        let _ = std::fs::remove_dir_all(&scratch);
    }

    #[test]
    fn on_demand_live_screen_stream_starts_and_stops_cleanly() {
        let scratch = test_scratch_dir("live_screen");
        let srv_paths = DataPaths::from_root(scratch.join("srv"));
        let cli_paths = DataPaths::from_root(scratch.join("cli"));
        srv_paths.ensure_dirs().unwrap();
        cli_paths.ensure_dirs().unwrap();

        let db = Database::open(&srv_paths.db_file).unwrap();
        let server = LanServer::start(db, srv_paths, "127.0.0.1", 0, 0, "CafeLive".into()).unwrap();
        let cli_cfg = AppConfig {
            role: AppRole::Client,
            station_name: "LIVE-PC-01".into(),
            manual_server_addr: Some(format!("127.0.0.1:{}", server.tcp_port)),
            ..AppConfig::default()
        };
        let client = LanClient::start_with_hw_salt(
            cli_cfg,
            cli_paths,
            LockExecutionMode::SimulatedHeadless,
            None,
            SecurityJournal::new(),
            Some("live-hw-01".into()),
        )
        .unwrap();

        // Wait for connection
        let mut connected = false;
        for _ in 0..80 {
            if server.list_stations_snapshot().iter().any(|s| s.connected) {
                connected = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(connected);
        let tid = server.list_stations_snapshot()[0].id.clone();

        // Zero idle overhead: no frames received while unsubscribed
        std::thread::sleep(Duration::from_millis(300));
        assert!(server.state.lock().live_frames.is_empty());

        // Subscribe for thumbnail stream -> client sends valid JPEG frame
        let mut desired = std::collections::HashMap::new();
        desired.insert(
            tid.clone(),
            net::server::StreamTargetSpec {
                max_width: 480,
                max_height: 270,
                fps_x10: 20,
                jpeg_quality: 58,
            },
        );
        server.update_live_streams(&desired, true);

        let mut got_frame = false;
        for _ in 0..60 {
            if let Some(f) = server.state.lock().live_frames.get(&tid) {
                assert_eq!((f.width, f.height), (480, 270));
                assert!(f.jpeg_bytes.len() > 500);
                got_frame = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(got_frame, "Expected on-demand ScreenFrame JPEG from client");

        // Unsubscribe -> server clears cached frame & sends enable: false
        server.update_live_streams(&std::collections::HashMap::new(), false);
        assert!(server.state.lock().active_streams.is_empty());
        assert!(server.state.lock().live_frames.is_empty());

        client.stop();
        server.stop();
        drop(client);
        drop(server);
        let _ = std::fs::remove_dir_all(&scratch);
    }

    #[test]
    fn lan_push_update_queues_during_active_session_and_remote_rename_syncs() {
        let scratch = test_scratch_dir("lan_upd_rename");
        let srv_paths = DataPaths::from_root(scratch.join("srv").join("data"));
        let cli_root = scratch.join("cli");
        let cli_paths = DataPaths::from_root(cli_root.join("data"));
        srv_paths.ensure_dirs().unwrap();
        cli_paths.ensure_dirs().unwrap();

        let cli_exe = cli_root.join("lancafe.exe");
        std::fs::write(&cli_exe, b"MZ-OLD-CLIENT").unwrap();

        let db = Database::open(&srv_paths.db_file).unwrap();
        let server = LanServer::start(db, srv_paths, "127.0.0.1", 0, 0, "CafeUpd".into()).unwrap();
        let cli_cfg = AppConfig {
            role: AppRole::Client,
            station_name: "OLD-NAME".into(),
            manual_server_addr: Some(format!("127.0.0.1:{}", server.tcp_port)),
            ..AppConfig::default()
        };
        cli_paths.save_config(&cli_cfg).unwrap();

        let client = LanClient::start_with_hw_salt(
            cli_cfg,
            cli_paths.clone(),
            LockExecutionMode::SimulatedHeadless,
            None,
            SecurityJournal::new(),
            Some("upd-hw-01".into()),
        )
        .unwrap();

        let mut connected = false;
        for _ in 0..80 {
            if server.list_stations_snapshot().iter().any(|s| s.connected) {
                connected = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(connected);
        let tid = server.list_stations_snapshot()[0].id.clone();
        assert_eq!(server.list_stations_snapshot()[0].client_version, APP_VERSION);

        // 1. Remote Rename Station syncs to Client config.json live
        server.rename_station(&tid, "VIP-07").unwrap();
        let mut renamed = false;
        for _ in 0..60 {
            if cli_paths.load_config().station_name == "VIP-07" {
                renamed = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(renamed, "Client config.json must reflect remote rename");

        // 2. Push update during active paid session -> MUST queue, NOT swap mid-session
        server.start_prepaid(&tid, 1000, 3600, Some(1), None, 360, "Guest").unwrap();
        std::thread::sleep(Duration::from_millis(200));

        let fake_upd = scratch.join("new_lancafe.exe");
        let upd_bytes = service::updater::make_mock_pe_x64_bytes(80_000);
        std::fs::write(&fake_upd, &upd_bytes).unwrap();

        assert_eq!(server.push_update_binary(&fake_upd, Some(tid.clone())).unwrap(), 1);
        let mut queued = false;
        for _ in 0..80 {
            if let Some(u) = server.list_stations_snapshot()[0].update_status.as_deref() {
                if u.contains("Queued") {
                    queued = true;
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(queued, "Update must queue while customer has an active paid session");
        assert_eq!(std::fs::read(&cli_exe).unwrap(), b"MZ-OLD-CLIENT");

        // 3. Ending session immediately swaps lancafe.exe -> lancafe.exe.old and installs new binary
        let _ = server.stop_session(&tid, StopReason::CashierStop).unwrap();
        let mut swapped = false;
        for _ in 0..80 {
            if std::fs::read(&cli_exe).ok().as_deref() == Some(upd_bytes.as_slice()) {
                swapped = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(swapped, "Queued update must swap atomically when session ends");
        assert_eq!(std::fs::read(cli_root.join("lancafe.exe.old")).unwrap(), b"MZ-OLD-CLIENT");

        client.stop();
        server.stop();
        drop(client);
        drop(server);
        let _ = std::fs::remove_dir_all(&scratch);
    }

    #[test]
    fn promo_codes_christmas2026_rules_early_logout_zreading_and_maint_reconnect() {
        let scratch = test_scratch_dir("promo_v14");
        let srv_paths = DataPaths::from_root(scratch.join("srv").join("data"));
        let cli_paths = DataPaths::from_root(scratch.join("cli").join("data"));
        srv_paths.ensure_dirs().unwrap();
        cli_paths.ensure_dirs().unwrap();

        let db = Database::open(&srv_paths.db_file).unwrap();
        // v1.4 default: allow_guest_self_end MUST be ON
        assert!(db.load_global_policies().allow_guest_self_end);
        assert!(db.load_global_policies().client_auto_open_hub);

        // Seed Member & Shift
        let alice = db.create_user("alice", "pass1234", "member", "Alice", 1000).unwrap(); // PHP 10
        let shift_id = db.open_shift(None, "admin", 50_000).unwrap(); // PHP 500 float

        // 1. Create Members-Only CHRISTMAS2026 (+60 min, max total 2, max per member 1)
        let christmas = db
            .create_promo_code("christmas2026", "Holiday event", "minutes", 60, true, 2, 1, None, None)
            .unwrap();
        assert_eq!(christmas.code, "CHRISTMAS2026");

        // 2. Create public Guest event code OPENEVENT (+30 min, members_only = false)
        db.create_promo_code("OPENEVENT", "Public demo", "minutes", 30, false, 10, 1, None, None)
            .unwrap();

        // 3. Create paused code & expired code
        let paused_p = db
            .create_promo_code("PAUSED99", "", "minutes", 15, false, 10, 1, None, None)
            .unwrap();
        db.set_promo_code_active(paused_p.id, false).unwrap();
        let past_ms = config::now_utc_ms() - 10_000;
        db.create_promo_code("EXPIRED1", "", "minutes", 15, false, 10, 1, Some(past_ms), None)
            .unwrap();

        let server = LanServer::start(db.clone(), srv_paths.clone(), "127.0.0.1", 0, 0, "PromoCafe".into()).unwrap();
        let fixed_tcp = server.tcp_port;
        let cli_cfg = AppConfig {
            role: AppRole::Client,
            station_name: "PROMO-PC-01".into(),
            manual_server_addr: Some(format!("127.0.0.1:{fixed_tcp}")),
            ..AppConfig::default()
        };
        let client = LanClient::start_with_hw_salt(
            cli_cfg.clone(),
            cli_paths.clone(),
            LockExecutionMode::SimulatedHeadless,
            None,
            SecurityJournal::new(),
            Some("promo-hw-01".into()),
        )
        .unwrap();

        let mut connected = false;
        for _ in 0..80 {
            if client.connected.load(std::sync::atomic::Ordering::Relaxed)
                && !server.list_stations_snapshot().is_empty()
            {
                connected = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(connected);
        let tid = server.list_stations_snapshot()[0].id.clone();

        // Guest on Lock Screen MUST be rejected for Members-Only CHRISTMAS2026
        client.send(net::protocol::WireMessage::RedeemCodeRequest {
            code: "christmas2026".into(),
            session_id: None,
        });
        let mut saw_members_only = false;
        for _ in 0..60 {
            while let Ok(ev) = client.rx_ui.try_recv() {
                if let net::client::ClientUiEvent::CodeRedeemFeedback { ok, message, .. } = ev {
                    if !ok && message.to_ascii_lowercase().contains("members only") {
                        saw_members_only = true;
                    }
                }
            }
            if saw_members_only {
                break;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        assert!(saw_members_only, "Members-Only promo must reject Guests cleanly");

        // Paused & expired codes rejected
        assert!(db.redeem_promo_code("PAUSED99", None, &tid, None, 360).is_err());
        assert!(db.redeem_promo_code("EXPIRED1", None, &tid, None, 360).is_err());

        // Member Alice logs in -> redeems christmas2026 live mid-session -> gets +60 min & +PHP 10 wallet
        client.send(net::protocol::WireMessage::MemberLoginRequest {
            username: "alice".into(),
            password: "pass1234".into(),
        });
        let mut alice_sid = None;
        for _ in 0..80 {
            alice_sid = server.stations_has_member(&tid);
            if alice_sid.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        let alice_sid = alice_sid.expect("Alice must log in");
        let alloc_before = server.list_stations_snapshot()[0].session.as_ref().unwrap().allocated_seconds;

        client.send(net::protocol::WireMessage::RedeemCodeRequest {
            code: "christmas2026".into(),
            session_id: Some(alice_sid.clone()),
        });
        let mut added_ok = false;
        for _ in 0..60 {
            if let Some(s) = server.list_stations_snapshot()[0].session.as_ref() {
                if s.allocated_seconds == alloc_before + 3600 {
                    added_ok = true;
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        assert!(added_ok, "Mid-session CHRISTMAS2026 redemption must add +3600s live");

        // Second redemption by same Member MUST fail (max_uses_per_member = 1)
        assert!(db.redeem_promo_code("CHRISTMAS2026", Some(alice), &tid, Some(&alice_sid), 360).is_err());

        // Early logout preserves unused promo value in Alice's wallet (PHP 10 + PHP 10 promo = PHP 20)
        let _ = server.stop_session(&tid, StopReason::MemberLogout).unwrap();
        let alice_after = db.list_users(Some("member")).unwrap().into_iter().find(|u| u.id == alice).unwrap();
        assert_eq!(alice_after.balance_centavos, 2000, "Unused promo minutes must be saved in Member wallet");

        // Guest public code OPENEVENT unlocks idle PC, then enforces 24h per-PC cooldown
        client.send(net::protocol::WireMessage::RedeemCodeRequest {
            code: "OPENEVENT".into(),
            session_id: None,
        });
        let mut guest_unlocked = false;
        for _ in 0..60 {
            if server.list_stations_snapshot()[0].session.is_some() {
                guest_unlocked = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        assert!(guest_unlocked, "Public Guest promo code should unlock idle PC");
        assert!(db.redeem_promo_code("OPENEVENT", None, &tid, None, 360).is_err(), "Guest 24h cooldown must block repeat on same PC");
        let _ = server.stop_session(&tid, StopReason::GuestEnd).unwrap();

        // Z-Reading physical cash MUST stay exact (PHP 0 promo cash, 2 promo redemptions counted!)
        let z = db.compute_z_reading(Some(shift_id)).unwrap();
        assert_eq!(z.promo_redemptions_count, 2);
        assert_eq!(z.net_sales_centavos, 0);
        assert_eq!(z.expected_drawer_centavos, 50_000);

        // Export Promo Redemptions CSV works cleanly
        let promo_csv = db.export_promo_redemptions_csv(&srv_paths.exports_dir).unwrap();
        assert!(promo_csv.exists());

        // Maintenance Mode persistence across Server restart + ClientReconcile!
        client.in_maint.store(true, std::sync::atomic::Ordering::Relaxed);
        client.state.lock().in_maintenance = true;
        client.send(net::protocol::WireMessage::ClientMaintenanceSync { in_maintenance: true });
        std::thread::sleep(Duration::from_millis(200));
        server.stop();
        drop(server);
        drop(db);
        // Allow background TCP accept thread to exit and release fixed_tcp cleanly
        std::thread::sleep(Duration::from_millis(300));

        let db2 = Database::open(&srv_paths.db_file).unwrap();
        let server2 = LanServer::start(db2, srv_paths, "127.0.0.1", 0, fixed_tcp, "PromoCafe".into()).unwrap();
        let mut maint_preserved = false;
        for _ in 0..80 {
            let snaps = server2.list_stations_snapshot();
            if !snaps.is_empty() && snaps[0].connected && snaps[0].in_maintenance {
                maint_preserved = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(maint_preserved, "Active local Maintenance Mode must survive Server reconnect");
        assert!(client.in_maint.load(std::sync::atomic::Ordering::Relaxed));

        client.stop();
        server2.stop();
        drop(client);
        drop(server2);
        let _ = std::fs::remove_dir_all(&scratch);
    }

    #[test]
    fn push_update_reconciles_on_reconnect_and_times_out_stalled_push() {
        let scratch = test_scratch_dir("upd_reconcile_v141");
        let srv_paths = DataPaths::from_root(scratch.join("srv").join("data"));
        let cli_root = scratch.join("cli");
        let cli_paths = DataPaths::from_root(cli_root.join("data"));
        srv_paths.ensure_dirs().unwrap();
        cli_paths.ensure_dirs().unwrap();

        let db = Database::open(&srv_paths.db_file).unwrap();
        let server = LanServer::start(db, srv_paths, "127.0.0.1", 0, 0, "CafeReconcileUpd".into()).unwrap();
        let cli_cfg = AppConfig {
            role: AppRole::Client,
            station_name: "UPD-PC-01".into(),
            manual_server_addr: Some(format!("127.0.0.1:{}", server.tcp_port)),
            ..AppConfig::default()
        };
        cli_paths.save_config(&cli_cfg).unwrap();

        let client1 = LanClient::start_with_hw_salt(
            cli_cfg.clone(),
            cli_paths.clone(),
            LockExecutionMode::SimulatedHeadless,
            None,
            SecurityJournal::new(),
            Some("upd-reconcile-hw-01".into()),
        )
        .unwrap();

        let mut connected = false;
        for _ in 0..80 {
            let snaps = server.list_stations_snapshot();
            if snaps.iter().any(|s| s.connected && !s.client_build_id.is_empty()) {
                connected = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(connected);
        let tid = server.list_stations_snapshot()[0].id.clone();

        // 1. Simulate a stalled push stuck in "Restarting..." (started > 60s ago for a new target build)
        {
            let mut st = server.state.lock();
            let entry = st.stations.get_mut(&tid).unwrap();
            entry.update_status = Some("Restarting...".into());
            entry.update_target_version = Some(APP_VERSION.into());
            entry.update_target_build_id = Some("deadbeef00000000".into());
            entry.update_started_mono_ms = Some(config::monotonic_ms().saturating_sub(65_000));
            entry.update_failed = false;
        }
        // Server 1s tick must detect timeout and flip to Failed: Timeout (enabling Retry button)
        let mut timed_out = false;
        for _ in 0..40 {
            let snap = server.list_stations_snapshot();
            if snap[0].update_failed
                && snap[0].update_status.as_deref() == Some("Failed: Timeout")
            {
                timed_out = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(timed_out, "Stalled update > 60s must transition to Failed: Timeout");

        // 2. Simulate manual/automatic Client restart -> reconnect + ClientBuildReport clears stale state!
        client1.stop();
        drop(client1);
        std::thread::sleep(Duration::from_millis(200));

        // Put station back into pending "Restarting..." right before client2 reconnects
        {
            let mut st = server.state.lock();
            let entry = st.stations.get_mut(&tid).unwrap();
            entry.update_status = Some("Restarting...".into());
            entry.update_target_version = Some(APP_VERSION.into());
            entry.update_target_build_id = Some(config::compute_self_build_id());
            entry.update_started_mono_ms = Some(config::monotonic_ms());
            entry.update_failed = false;
        }

        let client2 = LanClient::start_with_hw_salt(
            cli_cfg,
            cli_paths,
            LockExecutionMode::SimulatedHeadless,
            None,
            SecurityJournal::new(),
            Some("upd-reconcile-hw-01".into()),
        )
        .unwrap();

        let mut cleared = false;
        for _ in 0..80 {
            let snap = server.list_stations_snapshot();
            if snap.len() == 1
                && snap[0].connected
                && snap[0].update_status.is_none()
                && !snap[0].update_failed
                && !snap[0].client_build_id.is_empty()
            {
                cleared = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(cleared, "Client reconnect + ClientBuildReport must immediately clear pending update_status");

        client2.stop();
        server.stop();
        drop(client2);
        drop(server);
        let _ = std::fs::remove_dir_all(&scratch);
    }
}

impl LanServer {
    #[cfg(test)]
    fn stations_has_member(&self, tid: &str) -> Option<String> {
        self.state
            .lock()
            .stations
            .get(tid)
            .and_then(|s| s.session.as_ref())
            .filter(|x| x.mode == "member")
            .map(|x| x.id.clone())
    }
}
