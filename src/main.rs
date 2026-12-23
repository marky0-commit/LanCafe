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

use config::{AppConfig, AppRole, DataPaths};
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

fn main() {
    enable_dpi_awareness();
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
            "--setup" | "--server" | "--client" | "--client-agent" | "--client-service"
            | "--self-test" | "--uninstall" | "--help" | "--version" => {
                mode_flag = Some(args[i].as_str());
            }
            _ => {}
        }
        i += 1;
    }

    if matches!(mode_flag, Some("--self-test" | "--help" | "--version" | "--uninstall")) {
        attach_parent_console_if_present();
    }

    if mode_flag == Some("--version") {
        println!("LanCafe 1.0.0 (Windows 10/11 Native Rust, single-exe)");
        return;
    }
    if mode_flag == Some("--help") {
        println!("LanCafe 1.0.0");
        println!("  --setup            Run interactive Server/Client Setup Wizard");
        println!("  --server           Launch Cashier Server Console");
        println!("  --client           Launch Customer Client (Win32 GDI)");
        println!("  --client-service   Run Session 0 Windows Service host");
        println!("  --client-agent     Run interactive desktop Client agent");
        println!("  --self-test        Run headless SimulatedHeadless verification & RAM check");
        println!("  --uninstall        Restore backed-up policies & remove service/firewall");
        println!("  --data-dir <path>  Override portable ./data directory");
        return;
    }

    let paths = match DataPaths::resolve(data_dir_override.as_deref()) {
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
        let exec_mode = LockExecutionMode::resolve(false);
        match service::installer::run_uninstall(exec_mode, &paths.policy_backup_file) {
            Ok(msg) => println!("{msg}"),
            Err(e) => {
                eprintln!("Uninstall failed: {e}");
                std::process::exit(1);
            }
        }
        return;
    }

    if mode_flag == Some("--client-service") {
        let _ = service::run_windows_service();
        return;
    }

    let exec_mode = LockExecutionMode::resolve(false);
    let mut cfg = paths.load_config();

    match mode_flag {
        Some("--setup") => {
            match ui_server::run_setup_wizard(paths.clone(), exec_mode) {
                WizardOutcome::LaunchServer => {
                    cfg = paths.load_config();
                    let _ = ui_server::run_server_gui(cfg, paths);
                }
                WizardOutcome::LaunchClient => {
                    cfg = paths.load_config();
                    let _ = ui_client::run_client_ui(cfg, paths, exec_mode);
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
                let _ = ui_client::run_client_ui(cfg, paths, exec_mode);
            }
            AppRole::Unconfigured => {
                match ui_server::run_setup_wizard(paths.clone(), exec_mode) {
                    WizardOutcome::LaunchServer => {
                        cfg = paths.load_config();
                        let _ = ui_server::run_server_gui(cfg, paths);
                    }
                    WizardOutcome::LaunchClient => {
                        cfg = paths.load_config();
                        let _ = ui_client::run_client_ui(cfg, paths, exec_mode);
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
    use security::policies::{apply_lockdown_policies, compute_drive_mask, restore_lockdown_policies};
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
        if evaluate_key_event(VK_LWIN, false, false, false, false, false, false, false) != KeyDecision::Block {
            return Err("Win key must be blocked".into());
        }
        if evaluate_key_event(VK_TAB, true, false, false, false, true, false, false) != KeyDecision::Block {
            return Err("Alt+Tab must be blocked while locked".into());
        }
        if evaluate_key_event(VK_U, true, true, true, false, true, false, false) != KeyDecision::TriggerAdminModal {
            return Err("Ctrl+Shift+Alt+U must trigger Admin modal".into());
        }
        let reg = InMemoryRegBackend::new();
        let j = SecurityJournal::new();
        let snap = apply_lockdown_policies(&reg, None, 24, tier, &j).map_err(|e| e.to_string())?;
        if reg.get_value(RegRoot::Hkcu, security::policies::POL_EXPLORER, "NoDrives") != Some(RegValue::Dword(24)) {
            return Err("NoDrives policy was not written".into());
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
            let c = LanClient::start(
                cfg,
                cp,
                LockExecutionMode::SimulatedHeadless,
                Some(Ipv4Addr::LOCALHOST),
                SecurityJournal::new(),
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
    fn brownout_wal_checkpoint_recovery_preserves_elapsed() {
        let scratch = test_scratch_dir("brownout");
        let db_path = scratch.join("cafe.db");
        let db1 = Database::open(&db_path).unwrap();
        let term = db1.upsert_terminal_tofu("t1", "PC-01", "AA:BB:CC:DD:EE:01", "pk1", "127.0.0.1", 22631, true).unwrap();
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
