use lancafe::config::{
    self, acquire_server_single_instance, report_fatal_startup_error, AppConfig, AppRole,
    DataPaths, APP_VERSION, CLIENT_EXE_NAME,
};
use lancafe::db::Database;
use lancafe::net;
use lancafe::net::client::LanClient;
use lancafe::net::protocol::StopReason;
use lancafe::net::server::LanServer;
use lancafe::security::{LockExecutionMode, SecurityJournal};
use lancafe::service;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::time::Duration;

fn test_scratch_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(".build_tmp")
        .join(format!("it_{}_{}", name, config::new_uuid_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn stations_has_member(server: &LanServer, tid: &str) -> Option<String> {
    server
        .state
        .lock()
        .stations
        .get(tid)
        .and_then(|s| s.session.as_ref())
        .filter(|x| x.mode == "member")
        .map(|x| x.id.clone())
}

#[test]
fn five_client_encrypted_loopback_full_workflow() {
    let scratch = test_scratch_dir("5cli");
    let srv_paths = DataPaths::from_root(scratch.join("srv"));
    let db = Database::open(&srv_paths.db_file).unwrap();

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

    let mut ready = false;
    for _ in 0..80 {
        let snaps = server.list_stations_snapshot();
        if snaps.len() == 5 && snaps.iter().all(|s| s.connected) {
            ready = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(ready, "All 5 clients must discover & pair");

    let snaps = server.list_stations_snapshot();
    let pc1 = snaps[0].id.clone();
    let pc2 = snaps[1].id.clone();

    server.start_prepaid(&pc1, 1000, 3600, Some(1), None, 360, "Guest").unwrap();
    server.transfer_session(&pc1, &pc2).unwrap();
    let after_xfer = server.list_stations_snapshot();
    assert!(after_xfer.iter().find(|s| s.id == pc1).unwrap().session.is_none());
    assert!(after_xfer.iter().find(|s| s.id == pc2).unwrap().session.is_some());

    let pc3 = snaps[2].id.clone();
    server.start_open_time(&pc3, Some(1), 360, 1, "Guest").unwrap();
    server.state.lock().stations.get_mut(&pc3).unwrap().session.as_mut().unwrap().elapsed_seconds = 3660;
    let checkout = server.stop_session(&pc3, StopReason::CashierStop).unwrap().unwrap();
    assert_eq!(checkout.amount_centavos, 1100);
    let change = server.settle_checkout(&checkout.session_id, 2000, None).unwrap();
    assert_eq!(change, 900);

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

    clients[4].send(net::protocol::WireMessage::MemberLoginRequest {
        username: "alice".into(),
        password: "pass1234".into(),
    });
    let mut member_ok = false;
    for _ in 0..60 {
        if stations_has_member(&server, &snaps[4].id).is_some() {
            member_ok = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(member_ok, "Member login must unlock PC-05");

    let csv_path = db.export_ledger_csv(&srv_paths.exports_dir).unwrap();
    assert!(csv_path.exists());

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
        cli_cfg,
        cli_paths,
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

    server1.start_prepaid(&tid, 1000, 3600, Some(1), None, 360, "Guest").unwrap();
    server1.adjust_session_time(&tid, 300, 100).unwrap();
    assert_eq!(server1.list_stations_snapshot()[0].session.as_ref().unwrap().allocated_seconds, 3900);
    server1.adjust_session_time(&tid, -600, -200).unwrap();
    assert_eq!(server1.list_stations_snapshot()[0].session.as_ref().unwrap().allocated_seconds, 3300);

    std::thread::sleep(Duration::from_millis(300));
    server1.stop();
    drop(server1);
    drop(db1);

    let elapsed_before = client.state.lock().elapsed_seconds;
    std::thread::sleep(Duration::from_millis(2200));
    let elapsed_after = client.state.lock().elapsed_seconds;
    assert!(client.state.lock().active);
    assert!(elapsed_after > elapsed_before);

    let db2 = Database::open(&srv_paths.db_file).unwrap();
    let server2 = LanServer::start(db2, srv_paths, "127.0.0.1", 0, fixed_tcp, "CafeReconcile".into()).unwrap();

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
    assert!(reconciled);
    assert_eq!(server2.list_stations_snapshot().len(), 1);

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
    let term = db1
        .upsert_terminal_tofu("t1", "PC-01", "AA:BB:CC:DD:EE:01", "pk1", "127.0.0.1", 22631, APP_VERSION, true)
        .unwrap();
    let sess = db1
        .create_session_with_ledger(&term.id, None, Some(1), None, "prepaid", 360, 3600, 1000, "Guest", Some("prepaid_start"), None, "test")
        .unwrap();
    db1.checkpoint_sessions_batch(&[(sess.id.clone(), 420, 1000, "active".into())]).unwrap();
    drop(db1);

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

    std::thread::sleep(Duration::from_millis(300));
    assert!(server.state.lock().live_frames.is_empty());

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
    assert!(got_frame);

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

    let cli_exe = cli_root.join(CLIENT_EXE_NAME);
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

    server.rename_station(&tid, "VIP-07").unwrap();
    let mut renamed = false;
    for _ in 0..60 {
        if cli_paths.load_config().station_name == "VIP-07" {
            renamed = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(renamed);

    server.start_prepaid(&tid, 1000, 3600, Some(1), None, 360, "Guest").unwrap();
    std::thread::sleep(Duration::from_millis(200));

    let fake_upd = scratch.join("new_client.exe");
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
    assert!(queued);
    assert_eq!(std::fs::read(&cli_exe).unwrap(), b"MZ-OLD-CLIENT");

    let _ = server.stop_session(&tid, StopReason::CashierStop).unwrap();
    let mut swapped = false;
    for _ in 0..80 {
        if std::fs::read(&cli_exe).ok().as_deref() == Some(upd_bytes.as_slice()) {
            swapped = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(swapped);
    assert_eq!(
        std::fs::read(cli_root.join(format!("{CLIENT_EXE_NAME}.old"))).unwrap(),
        b"MZ-OLD-CLIENT"
    );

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
    assert!(db.load_global_policies().allow_guest_self_end);
    assert!(db.load_global_policies().client_auto_open_hub);

    let alice = db.create_user("alice", "pass1234", "member", "Alice", 1000).unwrap();
    let shift_id = db.open_shift(None, "admin", 50_000).unwrap();

    let christmas = db
        .create_promo_code("christmas2026", "Holiday event", "minutes", 60, true, 2, 1, None, None)
        .unwrap();
    assert_eq!(christmas.code, "CHRISTMAS2026");

    db.create_promo_code("OPENEVENT", "Public demo", "minutes", 30, false, 10, 1, None, None).unwrap();
    let paused_p = db.create_promo_code("PAUSED99", "", "minutes", 15, false, 10, 1, None, None).unwrap();
    db.set_promo_code_active(paused_p.id, false).unwrap();
    db.create_promo_code("EXPIRED1", "", "minutes", 15, false, 10, 1, Some(config::now_utc_ms() - 10_000), None).unwrap();

    let server = LanServer::start(db.clone(), srv_paths.clone(), "127.0.0.1", 0, 0, "PromoCafe".into()).unwrap();
    let fixed_tcp = server.tcp_port;
    let cli_cfg = AppConfig {
        role: AppRole::Client,
        station_name: "PROMO-PC-01".into(),
        manual_server_addr: Some(format!("127.0.0.1:{fixed_tcp}")),
        ..AppConfig::default()
    };
    let client = LanClient::start_with_hw_salt(
        cli_cfg,
        cli_paths,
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
    assert!(saw_members_only);

    assert!(db.redeem_promo_code("PAUSED99", None, &tid, None, 360).is_err());
    assert!(db.redeem_promo_code("EXPIRED1", None, &tid, None, 360).is_err());

    client.send(net::protocol::WireMessage::MemberLoginRequest {
        username: "alice".into(),
        password: "pass1234".into(),
    });
    let mut alice_sid = None;
    for _ in 0..80 {
        alice_sid = stations_has_member(&server, &tid);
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
    assert!(added_ok);
    assert!(db.redeem_promo_code("CHRISTMAS2026", Some(alice), &tid, Some(&alice_sid), 360).is_err());

    let _ = server.stop_session(&tid, StopReason::MemberLogout).unwrap();
    let alice_after = db.list_users(Some("member")).unwrap().into_iter().find(|u| u.id == alice).unwrap();
    assert!(
        alice_after.balance_centavos >= 1900 && alice_after.balance_centavos <= 2000,
        "Expected Alice's wallet to retain ~PHP 20 (allowing 0-1s elapsed tick), got {} centavos",
        alice_after.balance_centavos
    );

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
    assert!(guest_unlocked);
    assert!(db.redeem_promo_code("OPENEVENT", None, &tid, None, 360).is_err());
    let _ = server.stop_session(&tid, StopReason::GuestEnd).unwrap();

    let z = db.compute_z_reading(Some(shift_id)).unwrap();
    assert_eq!(z.promo_redemptions_count, 2);
    assert_eq!(z.net_sales_centavos, 0);
    assert_eq!(z.expected_drawer_centavos, 50_000);

    let promo_csv = db.export_promo_redemptions_csv(&srv_paths.exports_dir).unwrap();
    assert!(promo_csv.exists());

    client.in_maint.store(true, std::sync::atomic::Ordering::Relaxed);
    client.state.lock().in_maintenance = true;
    client.send(net::protocol::WireMessage::ClientMaintenanceSync { in_maintenance: true });
    std::thread::sleep(Duration::from_millis(200));
    server.stop();
    drop(server);
    drop(db);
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
    assert!(maint_preserved);

    client.stop();
    server2.stop();
    drop(client);
    drop(server2);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn push_update_reconciles_on_reconnect_and_times_out_stalled_push() {
    let scratch = test_scratch_dir("upd_reconcile_v150");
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

    {
        let mut st = server.state.lock();
        let entry = st.stations.get_mut(&tid).unwrap();
        entry.update_status = Some("Restarting...".into());
        entry.update_target_version = Some(APP_VERSION.into());
        entry.update_target_build_id = Some("deadbeef00000000".into());
        entry.update_started_mono_ms = Some(config::monotonic_ms().saturating_sub(65_000));
        entry.update_failed = false;
    }
    let mut timed_out = false;
    for _ in 0..40 {
        let snap = server.list_stations_snapshot();
        if snap[0].update_failed && snap[0].update_status.as_deref() == Some("Failed: Timeout") {
            timed_out = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(timed_out);

    client1.stop();
    drop(client1);
    std::thread::sleep(Duration::from_millis(200));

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
    assert!(cleared);

    client2.stop();
    server.stop();
    drop(client2);
    drop(server);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn server_single_instance_and_startup_error_log_work_in_headless_mode() {
    let scratch = test_scratch_dir("srv_err_log");
    let paths = DataPaths::from_root(scratch.join("data"));

    // SimulatedHeadless single-instance guard succeeds cleanly without touching OS mutexes
    assert!(acquire_server_single_instance(LockExecutionMode::SimulatedHeadless).is_some());

    // Fatal startup error writes timestamped log to <data>\startup_error.log without popping UI in headless tests
    report_fatal_startup_error(
        Some(&paths),
        LockExecutionMode::SimulatedHeadless,
        "Test Startup Error",
        "Simulated TCP bind error on port 49871",
    );
    let log_txt = std::fs::read_to_string(paths.root.join("startup_error.log")).unwrap();
    assert!(log_txt.contains("Test Startup Error"));
    assert!(log_txt.contains("49871"));

    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn sqlite_opens_cleanly_after_two_step_icacls_heal_from_empty_dacl() {
    use std::process::Command;

    let scratch = test_scratch_dir("icacls_sqlite_heal");
    let data_dir = scratch.join("data");
    let db_path = data_dir.join("lancafe.db");

    // 1. Seed a real SQLite DB with a Member record
    {
        let db = Database::open(&db_path).unwrap();
        db.create_user("healed_user", "pass1234", "member", "Healed", 2500).unwrap();
    }

    let user = std::env::var("USERNAME").unwrap_or_default();
    if !user.is_empty() {
        let dir_s = data_dir.to_string_lossy().into_owned();
        let grant_arg = format!("{user}:(OI)(CI)F");

        // 2. Reproduce the EXACT v1.4.1/v1.5.0 bug (`icacls /inheritance:r ...:(OI)(CI)F /T /Q`)
        //    which strips lancafe.db to an empty DACL so SQLite fails with "unable to open database file"!
        let _ = Command::new("icacls")
            .args([&dir_s, "/inheritance:r", "/grant:r", &grant_arg, "/T", "/Q"])
            .output();
        assert!(
            Database::open(&db_path).is_err(),
            "Expected empty-DACL lancafe.db to reproduce SQLite open failure"
        );

        // 3. Apply the v1.5.1 two-step NTFS fix (directory ONLY without /T, then /reset /T on children)
        let _ = Command::new("icacls")
            .args([&dir_s, "/inheritance:r", "/grant:r", &grant_arg, "/Q"])
            .output();
        let wildcard_s = format!("{dir_s}\\*");
        let _ = Command::new("icacls")
            .args([&wildcard_s, "/reset", "/T", "/C", "/Q"])
            .output();

        // 4. Verify SQLite opens cleanly and preserved 100% of existing data!
        let db2 = Database::open(&db_path).expect("Two-step icacls heal must restore SQLite read/write access");
        let members = db2.list_users(Some("member")).unwrap();
        assert_eq!(members.len(), 1);
        assert_eq!(members[0].username, "healed_user");
        drop(db2);
    }

    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn rate_synced_prepaid_time_share_and_remote_network_config_loopback() {
    let scratch = test_scratch_dir("v160_share_net");
    let srv_paths = DataPaths::from_root(scratch.join("srv").join("data"));
    let cli1_paths = DataPaths::from_root(scratch.join("cli1").join("data"));
    let cli2_paths = DataPaths::from_root(scratch.join("cli2").join("data"));
    srv_paths.ensure_dirs().unwrap();
    cli1_paths.ensure_dirs().unwrap();
    cli2_paths.ensure_dirs().unwrap();

    let db = Database::open(&srv_paths.db_file).unwrap();
    let shift_id = db.open_shift(None, "admin", 50_000).unwrap();
    let server = LanServer::start(db.clone(), srv_paths, "127.0.0.1", 0, 0, "CafeV160".into()).unwrap();

    let c1 = LanClient::start_with_hw_salt(
        AppConfig {
            role: AppRole::Client,
            station_name: "PC-01".into(),
            manual_server_addr: Some(format!("127.0.0.1:{}", server.tcp_port)),
            ..AppConfig::default()
        },
        cli1_paths,
        LockExecutionMode::SimulatedHeadless,
        None,
        SecurityJournal::new(),
        Some("v160-pc01".into()),
    )
    .unwrap();
    let c2 = LanClient::start_with_hw_salt(
        AppConfig {
            role: AppRole::Client,
            station_name: "PC-02".into(),
            manual_server_addr: Some(format!("127.0.0.1:{}", server.tcp_port)),
            ..AppConfig::default()
        },
        cli2_paths,
        LockExecutionMode::SimulatedHeadless,
        None,
        SecurityJournal::new(),
        Some("v160-pc02".into()),
    )
    .unwrap();

    let mut both_up = false;
    for _ in 0..80 {
        let snaps = server.list_stations_snapshot();
        if snaps.len() == 2 && snaps.iter().all(|s| s.connected) {
            both_up = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(both_up, "Both clients must connect");

    let snaps = server.list_stations_snapshot();
    let pc1 = snaps.iter().find(|s| s.display_name == "PC-01").unwrap().id.clone();
    let pc2 = snaps.iter().find(|s| s.display_name == "PC-02").unwrap().id.clone();

    // 1. Rate-synced Prepaid Give Time: PC-01 has 17 min (1020s) left at PHP 1 = 6m (360s)
    //    -> Max whole-peso share is PHP 2 (12m = 720s); PHP 3 MUST be rejected!
    server.start_prepaid(&pc1, 300, 1020, Some(1), None, 360, "Guest").unwrap();
    assert!(
        server.share_prepaid_time(&pc1, &pc2, 3, false).is_err(),
        "Sharing PHP 3 (18m) out of 17m remaining MUST fail"
    );

    // Give PHP 2 (12m = 720s) from PC-01 -> Idle PC-02 (keep leftover 5m = 300s on PC-01)
    let (shared_s, left_s) = server.share_prepaid_time(&pc1, &pc2, 2, false).unwrap();
    assert_eq!(shared_s, 720);
    assert_eq!(left_s, 300);

    let after = server.list_stations_snapshot();
    let s1 = after.iter().find(|s| s.id == pc1).unwrap().session.as_ref().unwrap();
    let s2 = after.iter().find(|s| s.id == pc2).unwrap().session.as_ref().unwrap();
    assert_eq!(s1.remaining_seconds(), 300); // PC-01 kept leftover 5 min
    assert_eq!(s2.remaining_seconds(), 720); // PC-02 received exact 12 min

    // Give PHP 1 (6m = 360s) back from PC-02 -> Active Prepaid PC-01 with lock_source_after = true
    let (shared_back, left_back) = server.share_prepaid_time(&pc2, &pc1, 1, true).unwrap();
    assert_eq!(shared_back, 360);
    assert_eq!(left_back, 0);
    let after2 = server.list_stations_snapshot();
    assert!(after2.iter().find(|s| s.id == pc2).unwrap().session.is_none());
    assert_eq!(
        after2.iter().find(|s| s.id == pc1).unwrap().session.as_ref().unwrap().remaining_seconds(),
        660
    );

    // Shift Z-Reading MUST show ONLY the original PHP 3 (300 centavos) — zero phantom cash created!
    let z = db.compute_z_reading(Some(shift_id)).unwrap();
    assert_eq!(z.net_sales_centavos, 300);

    // Open Time MUST be rejected for Give Time
    server.start_open_time(&pc2, Some(1), 360, 1, "Guest").unwrap();
    assert!(server.share_prepaid_time(&pc2, &pc1, 1, false).is_err());

    // 2. Remote Client Network IP/DNS Request + Apply + Bulk DNS over encrypted TCP
    server.request_network_config(&pc1);
    let mut got_net = false;
    for _ in 0..60 {
        if server
            .list_stations_snapshot()
            .iter()
            .find(|s| s.id == pc1)
            .and_then(|s| s.net_config.as_ref())
            .is_some()
        {
            got_net = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(got_net, "Client must report its active LAN network config");

    let sent_dns = server
        .bulk_apply_client_dns(&[pc1.clone(), pc2.clone()], false, "1.1.1.1", "8.8.8.8")
        .unwrap();
    assert_eq!(sent_dns, 2);
    let mut dns_updated = false;
    for _ in 0..60 {
        if let Some(nc) = server
            .list_stations_snapshot()
            .iter()
            .find(|s| s.id == pc1)
            .and_then(|s| s.net_config.as_ref())
        {
            if !nc.dhcp_dns && nc.dns_primary == "1.1.1.1" && nc.dns_secondary == "8.8.8.8" {
                dns_updated = true;
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(dns_updated, "Client must acknowledge and update DNS config cleanly");

    c1.stop();
    c2.stop();
    server.stop();
    drop(c1);
    drop(c2);
    drop(server);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn open_time_starting_minimum_charge_and_live_owner_update() {
    let scratch = test_scratch_dir("open_time_min_v161");
    let srv_paths = DataPaths::from_root(scratch.join("server_data"));
    srv_paths.ensure_dirs().unwrap();
    let db = Database::open(&srv_paths.db_file).unwrap();

    // Fresh DB defaults to PHP 5 starting minimum charge for Open Time (PHP 1 = 6 min -> covers 0..=30 min)
    let def = db.default_tariff().unwrap();
    assert_eq!(def.seconds_per_peso, 360);
    assert_eq!(def.min_open_pesos, 5);

    let server = LanServer::start(db.clone(), srv_paths, "127.0.0.1", 0, 0, "MinOpenCafe".into()).unwrap();
    let cli_paths = DataPaths::from_root(scratch.join("pc01_data"));
    cli_paths.ensure_dirs().unwrap();
    let cfg = AppConfig {
        role: AppRole::Client,
        station_name: "PC-01".into(),
        udp_port: server.udp_port,
        tcp_port: server.tcp_port,
        manual_server_addr: Some(format!("127.0.0.1:{}", server.tcp_port)),
        ..AppConfig::default()
    };
    let client = LanClient::start_with_hw_salt(
        cfg,
        cli_paths,
        LockExecutionMode::SimulatedHeadless,
        Some(Ipv4Addr::LOCALHOST),
        SecurityJournal::new(),
        Some("open-time-min-pc01".into()),
    )
    .unwrap();

    let mut pc1_opt = None;
    for _ in 0..80 {
        if let Some(s) = server.list_stations_snapshot().into_iter().find(|s| s.connected) {
            pc1_opt = Some(s.id);
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let pc1 = pc1_opt.expect("PC-01 must connect");

    let set_elapsed = |secs: i64| {
        server
            .state
            .lock()
            .stations
            .get_mut(&pc1)
            .unwrap()
            .session
            .as_mut()
            .unwrap()
            .elapsed_seconds = secs;
    };

    // 1. Start Open Time with default Min PHP 5 -> starts immediately at PHP 5 (500 centavos)
    server.start_open_time(&pc1, Some(1), 360, 5, "Guest").unwrap();
    {
        let st = server.state.lock();
        let sess = st.stations.get(&pc1).unwrap().session.as_ref().unwrap();
        assert_eq!(sess.current_due_centavos(), 500, "At 0s, Open Time must start at PHP 5");
    }

    // Play 10 minutes (600s < 30m) -> still PHP 5
    set_elapsed(600);
    assert_eq!(
        server.state.lock().stations.get(&pc1).unwrap().session.as_ref().unwrap().current_due_centavos(),
        500
    );

    // Play 30 minutes exact (1800s) -> still PHP 5; 30m 01s (1801s) -> climbs to PHP 6
    set_elapsed(1800);
    assert_eq!(
        server.state.lock().stations.get(&pc1).unwrap().session.as_ref().unwrap().current_due_centavos(),
        500
    );
    set_elapsed(1801);
    assert_eq!(
        server.state.lock().stations.get(&pc1).unwrap().session.as_ref().unwrap().current_due_centavos(),
        600
    );

    // Stop at 10m (under PHP 5) -> Checkout total due MUST be PHP 5 (500 centavos)
    set_elapsed(600);
    let pc = server.stop_session(&pc1, StopReason::CashierStop).unwrap().unwrap();
    assert_eq!(pc.amount_centavos, 500);
    assert_eq!(pc.min_open_pesos, 5);
    let _ = server.settle_checkout(&pc.session_id, 1000, None).unwrap();

    // 2. Owner changes Open Time starting minimum to PHP 10 -> new session starts at PHP 10 and climbs at 60m 01s
    db.upsert_tariff(Some(1), "Standard Rate", 360, 10, true).unwrap();
    let updated = db.default_tariff().unwrap();
    assert_eq!(updated.min_open_pesos, 10);
    server.start_open_time(&pc1, Some(1), updated.seconds_per_peso, updated.min_open_pesos, "Guest").unwrap();
    set_elapsed(1200); // 20 min -> still PHP 10
    assert_eq!(
        server.state.lock().stations.get(&pc1).unwrap().session.as_ref().unwrap().current_due_centavos(),
        1000
    );
    set_elapsed(3601); // 60m 01s -> climbs to PHP 11
    assert_eq!(
        server.state.lock().stations.get(&pc1).unwrap().session.as_ref().unwrap().current_due_centavos(),
        1100
    );

    client.stop();
    server.stop();
    drop(client);
    drop(server);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn daily_reports_station_revenue_comp_time_and_rolling_backup() {
    let scratch = test_scratch_dir("reports_backup_v170");
    let srv_paths = DataPaths::from_root(scratch.join("server_data"));
    srv_paths.ensure_dirs().unwrap();
    let db = Database::open(&srv_paths.db_file).unwrap();

    // Pre-seed 9 fake older daily backups to verify pruning keeps strictly 7
    let backups_dir = srv_paths.root.join("backups");
    std::fs::create_dir_all(&backups_dir).unwrap();
    for d in 1..=9 {
        std::fs::write(backups_dir.join(format!("lancafe_2025-01-0{d}.db")), b"old").unwrap();
    }

    let server = LanServer::start(db.clone(), srv_paths.clone(), "127.0.0.1", 0, 0, "ReportCafe".into()).unwrap();

    // Rolling 7-day backup created today's file and pruned down to 7 total
    let kept: Vec<_> = std::fs::read_dir(&backups_dir)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".db"))
        .collect();
    assert_eq!(kept.len(), 7, "Rolling backup must keep at most 7 daily files");

    let cli_paths = DataPaths::from_root(scratch.join("pc01_data"));
    cli_paths.ensure_dirs().unwrap();
    let cfg = AppConfig {
        role: AppRole::Client,
        station_name: "PC-01".into(),
        udp_port: server.udp_port,
        tcp_port: server.tcp_port,
        manual_server_addr: Some(format!("127.0.0.1:{}", server.tcp_port)),
        ..AppConfig::default()
    };
    let client = LanClient::start_with_hw_salt(
        cfg,
        cli_paths,
        LockExecutionMode::SimulatedHeadless,
        Some(Ipv4Addr::LOCALHOST),
        SecurityJournal::new(),
        Some("reports-pc01".into()),
    )
    .unwrap();

    let mut pc1_opt = None;
    for _ in 0..80 {
        if let Some(s) = server.list_stations_snapshot().into_iter().find(|s| s.connected) {
            pc1_opt = Some(s.id);
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let pc1 = pc1_opt.expect("PC-01 must connect");

    // Start ₱20 Prepaid + add +10 min Free Comp (₱0) -> allocated grows by 600s, net sales stays ₱20!
    server.start_prepaid(&pc1, 2000, 7200, Some(1), None, 360, "Guest").unwrap();
    server.adjust_session_time(&pc1, 600, 0).unwrap();
    {
        let st = server.state.lock();
        let sess = st.stations.get(&pc1).unwrap().session.as_ref().unwrap();
        assert_eq!(sess.allocated_seconds, 7800);
        assert_eq!(sess.billed_centavos, 2000, "Free Comp (+10m, ₱0) must not inflate cash sales");
    }
    let _ = server.stop_session(&pc1, StopReason::CashierStop).unwrap();

    let end_ms = config::now_utc_ms() + 60_000;
    let daily = db.compute_daily_sales_breakdown(0, end_ms).unwrap();
    assert_eq!(daily.len(), 1);
    assert_eq!(daily[0].net_sales_centavos, 2000);
    assert_eq!(daily[0].prepaid_centavos, 2000);
    assert_eq!(daily[0].sessions_count, 1);

    let by_station = db.compute_station_revenue_breakdown(0, end_ms).unwrap();
    assert_eq!(by_station.len(), 1);
    assert_eq!(by_station[0].display_name, "PC-01");
    assert_eq!(by_station[0].total_centavos, 2000);

    let csv = db.export_daily_summary_csv(&srv_paths.exports_dir, 0, end_ms).unwrap();
    let csv_body = std::fs::read_to_string(&csv).unwrap();
    assert!(csv_body.contains("date,sessions,transactions,prepaid_php"));
    assert!(csv_body.contains("20.00"));

    client.stop();
    server.stop();
    drop(client);
    drop(server);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn atomic_session_swap_and_server_side_member_login() {
    let scratch = test_scratch_dir("v172_swap_member");
    let srv_paths = DataPaths::from_root(scratch.join("srv").join("data"));
    let cli1_paths = DataPaths::from_root(scratch.join("cli1").join("data"));
    let cli2_paths = DataPaths::from_root(scratch.join("cli2").join("data"));
    let cli3_paths = DataPaths::from_root(scratch.join("cli3").join("data"));
    srv_paths.ensure_dirs().unwrap();
    cli1_paths.ensure_dirs().unwrap();
    cli2_paths.ensure_dirs().unwrap();
    cli3_paths.ensure_dirs().unwrap();

    let db = Database::open(&srv_paths.db_file).unwrap();
    let rich_uid = db.create_user("marky_vip", "pass1234", "member", "Marky", 2500).unwrap();
    let broke_uid = db.create_user("empty_user", "pass1234", "member", "Broke", 50).unwrap();
    let server = LanServer::start(db.clone(), srv_paths, "127.0.0.1", 0, 0, "CafeV172".into()).unwrap();

    let mk_client = |name: &str, paths: DataPaths, salt: &str| {
        LanClient::start_with_hw_salt(
            AppConfig {
                role: AppRole::Client,
                station_name: name.into(),
                manual_server_addr: Some(format!("127.0.0.1:{}", server.tcp_port)),
                ..AppConfig::default()
            },
            paths,
            LockExecutionMode::SimulatedHeadless,
            Some(Ipv4Addr::LOCALHOST),
            SecurityJournal::new(),
            Some(salt.into()),
        )
        .unwrap()
    };

    let c1 = mk_client("PC-01", cli1_paths, "v172-pc01");
    let c2 = mk_client("PC-02", cli2_paths, "v172-pc02");
    let c3 = mk_client("PC-03", cli3_paths, "v172-pc03");

    let mut all_up = false;
    for _ in 0..100 {
        let snaps = server.list_stations_snapshot();
        if snaps.len() == 3 && snaps.iter().all(|s| s.connected) {
            all_up = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(all_up, "All 3 clients must connect");

    let snaps = server.list_stations_snapshot();
    let pc1 = snaps.iter().find(|s| s.display_name == "PC-01").unwrap().id.clone();
    let pc2 = snaps.iter().find(|s| s.display_name == "PC-02").unwrap().id.clone();
    let pc3 = snaps.iter().find(|s| s.display_name == "PC-03").unwrap().id.clone();

    // 1. Start Prepaid on PC-01 (allocated=3600s) and Open Time on PC-02
    let rec1 = server.start_prepaid(&pc1, 1000, 3600, Some(1), None, 360, "Guest").unwrap();
    let rec2 = server.start_open_time(&pc2, Some(1), 360, 5, "Guest").unwrap();

    // Pause both so exact timers stay frozen during swap assertion
    let _ = server.toggle_pause(&pc1).unwrap();
    let _ = server.toggle_pause(&pc2).unwrap();
    {
        let mut st = server.state.lock();
        st.stations.get_mut(&pc1).unwrap().session.as_mut().unwrap().elapsed_seconds = 1234;
        st.stations.get_mut(&pc2).unwrap().session.as_mut().unwrap().elapsed_seconds = 987;
    }

    // Swapping an active PC with an Idle PC MUST error (use transfer_session instead)
    assert!(server.swap_sessions(&pc1, &pc3).is_err());
    assert!(server.swap_sessions(&pc1, &pc1).is_err());

    // 2. Atomic 2-PC Seat Swap: PC-01 (Prepaid, 2366s left) <-> PC-02 (Open Time, 987s elapsed)
    server.swap_sessions(&pc1, &pc2).unwrap();

    let after = server.list_stations_snapshot();
    let s1 = after.iter().find(|s| s.id == pc1).unwrap().session.as_ref().unwrap();
    let s2 = after.iter().find(|s| s.id == pc2).unwrap().session.as_ref().unwrap();

    assert_eq!(s1.id, rec2.id);
    assert_eq!(s1.mode, "open_time");
    assert_eq!(s1.elapsed_seconds, 987, "Zero seconds altered on swapped Open Time session");

    assert_eq!(s2.id, rec1.id);
    assert_eq!(s2.mode, "prepaid");
    assert_eq!(s2.allocated_seconds, 3600);
    assert_eq!(s2.remaining_seconds(), 3600 - 1234, "Zero seconds reduced on swapped Prepaid session");

    // Verify SQLite persisted both swapped terminal assignments cleanly
    let unfinished = db.list_unfinished_sessions().unwrap();
    let db_s1 = unfinished.iter().find(|s| s.id == rec1.id).unwrap();
    let db_s2 = unfinished.iter().find(|s| s.id == rec2.id).unwrap();
    assert_eq!(db_s1.terminal_id, pc2);
    assert_eq!(db_s2.terminal_id, pc1);

    // Verify both Clients received the swapped SessionSync live without being locked out
    let mut synced = false;
    for _ in 0..60 {
        let cs1 = c1.state.lock().clone();
        let cs2 = c2.state.lock().clone();
        if cs1.session_id.as_deref() == Some(rec2.id.as_str())
            && cs2.session_id.as_deref() == Some(rec1.id.as_str())
        {
            synced = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(synced, "Both Clients must receive swapped SessionSync seamlessly");

    // 3. Server-Side Member Login (Feature C)
    // Member with < ₱1 balance must be rejected
    assert!(server.start_member_session_by_id(&pc3, broke_uid, Some(1), 360, 5).is_err());

    // Active Member with ₱25 balance starts cleanly on Idle PC-03 (25 * 360 = 9000s)
    let mem_rec = server.start_member_session_by_id(&pc3, rich_uid, Some(1), 360, 5).unwrap();
    assert_eq!(mem_rec.mode, "member");
    assert_eq!(mem_rec.allocated_seconds, 9000);
    assert_eq!(mem_rec.display_label, "marky_vip");

    // Duplicate login of the same Member on another PC must be blocked while active on PC-03
    let _ = server.stop_session(&pc2, StopReason::CashierStop).unwrap();
    assert!(
        server.start_member_session_by_id(&pc2, rich_uid, Some(1), 360, 5).is_err(),
        "Same member cannot be logged in on two PCs at once"
    );

    c1.stop();
    c2.stop();
    c3.stop();
    server.stop();
    drop(c1);
    drop(c2);
    drop(c3);
    drop(server);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn prepaid_refund_anti_cheat_and_offline_open_time_checkout_survival() {
    let scratch = test_scratch_dir("v173_refund_offline_ot");
    let srv_paths = DataPaths::from_root(scratch.join("srv").join("data"));
    let cli1_paths = DataPaths::from_root(scratch.join("cli1").join("data"));
    let cli2_paths = DataPaths::from_root(scratch.join("cli2").join("data"));
    srv_paths.ensure_dirs().unwrap();
    cli1_paths.ensure_dirs().unwrap();
    cli2_paths.ensure_dirs().unwrap();

    let db1 = Database::open(&srv_paths.db_file).unwrap();
    let shift_id = db1.open_shift(None, "admin", 50_000).unwrap();
    let server1 = LanServer::start(db1.clone(), srv_paths.clone(), "127.0.0.1", 0, 0, "CafeV173".into()).unwrap();
    let fixed_tcp = server1.tcp_port;

    let c1 = LanClient::start_with_hw_salt(
        AppConfig {
            role: AppRole::Client,
            station_name: "PC-01".into(),
            manual_server_addr: Some(format!("127.0.0.1:{fixed_tcp}")),
            ..AppConfig::default()
        },
        cli1_paths,
        LockExecutionMode::SimulatedHeadless,
        Some(Ipv4Addr::LOCALHOST),
        SecurityJournal::new(),
        Some("v173-pc01".into()),
    )
    .unwrap();
    let c2 = LanClient::start_with_hw_salt(
        AppConfig {
            role: AppRole::Client,
            station_name: "PC-02".into(),
            manual_server_addr: Some(format!("127.0.0.1:{fixed_tcp}")),
            ..AppConfig::default()
        },
        cli2_paths,
        LockExecutionMode::SimulatedHeadless,
        Some(Ipv4Addr::LOCALHOST),
        SecurityJournal::new(),
        Some("v173-pc02".into()),
    )
    .unwrap();

    let mut both_up = false;
    for _ in 0..80 {
        let snaps = server1.list_stations_snapshot();
        if snaps.len() == 2 && snaps.iter().all(|s| s.connected) {
            both_up = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(both_up, "Both clients must connect");

    let snaps = server1.list_stations_snapshot();
    let pc1 = snaps.iter().find(|s| s.display_name == "PC-01").unwrap().id.clone();
    let pc2 = snaps.iter().find(|s| s.display_name == "PC-02").unwrap().id.clone();

    // 1. Anti-cheat Prepaid Refund:
    // Start ₱10 (60m) Prepaid on PC-01, simulate 30m used (1800s left = ₱5 face value).
    // At default 50% policy -> max refund is ₱2 (₱3 MUST be rejected!).
    server1.start_prepaid(&pc1, 1000, 3600, Some(1), None, 360, "Guest").unwrap();
    let _ = server1.toggle_pause(&pc1).unwrap();
    {
        let mut st = server1.state.lock();
        st.stations.get_mut(&pc1).unwrap().session.as_mut().unwrap().elapsed_seconds = 1800;
    }
    assert!(
        server1.stop_and_refund_prepaid(&pc1, 3).is_err(),
        "Refunding ₱3 when 50% of 30m (₱5) is ₱2 MUST be rejected"
    );
    let refunded_c = server1.stop_and_refund_prepaid(&pc1, 2).unwrap();
    assert_eq!(refunded_c, 200);
    // Double-refund MUST fail cleanly
    assert!(server1.stop_and_refund_prepaid(&pc1, 1).is_err());

    // Verify Shift Z-Reading deducted exact ₱2 (₱10 paid - ₱2 refund = ₱8 net sales)
    let z = db1.compute_z_reading(Some(shift_id)).unwrap();
    assert_eq!(z.prepaid_centavos, 1000);
    assert_eq!(z.refund_void_centavos, -200);
    assert_eq!(z.net_sales_centavos, 800);

    // Anti-cheat: Free Comp ₱0 Prepaid MUST be rejected for any cash refund
    server1.start_prepaid(&pc1, 0, 3600, Some(1), None, 360, "Guest (Comp)").unwrap();
    assert!(
        server1.stop_and_refund_prepaid(&pc1, 1).is_err(),
        "Free Comp ₱0 session MUST NOT allow cash refund"
    );
    let _ = server1.stop_session(&pc1, StopReason::CashierStop).unwrap();

    // Anti-cheat: Paid ₱5 (30m) + free +60m comp bonus (= 90m / ₱15 remaining) -> capped at 50% of ₱5 = ₱2!
    server1.start_prepaid(&pc1, 500, 1800, Some(1), None, 360, "Guest").unwrap();
    server1.adjust_session_time(&pc1, 3600, 0).unwrap();
    assert!(
        server1.stop_and_refund_prepaid(&pc1, 3).is_err(),
        "Free bonus minutes must NEVER inflate refund above 50% of actual cash paid"
    );
    assert_eq!(server1.stop_and_refund_prepaid(&pc1, 2).unwrap(), 200);

    // 2. Open Time Offline Self-End + Server Crash/Restart Survival (ZERO unpaid escape!)
    let ot_rec = server1.start_open_time(&pc2, Some(1), 360, 5, "Guest").unwrap();
    // Wait for Client PC-02 to receive SessionStart
    let mut c2_active = false;
    for _ in 0..60 {
        if c2.state.lock().session_id.as_deref() == Some(ot_rec.id.as_str()) {
            c2_active = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(c2_active, "PC-02 must receive Open Time start");

    // Simulate Server crash/outage while PC-02 is playing Open Time
    server1.stop();
    drop(server1);
    drop(db1);

    // Wait for PC-02 to detect disconnect, then customer clicks "End & Pay Cashier" OFFLINE!
    for _ in 0..80 {
        if !c2.connected.load(std::sync::atomic::Ordering::Relaxed) {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    {
        // Give 40m elapsed (2400s -> ₱7 at ₱1/6m, > Min ₱5)
        c2.state.lock().elapsed_seconds = 2400;
    }
    c2.request_self_end_session(ot_rec.id.clone(), false);
    assert!(!c2.state.lock().active, "PC-02 must lock immediately on offline Open Time end");
    assert!(c2.state.lock().completed_offline, "PC-02 must mark completed_offline for reconciliation");

    // Bring Server back up on the same port -> PC-02 reconnects & reconciles into unpaid PendingCheckout!
    let db2 = Database::open(&srv_paths.db_file).unwrap();
    let server2 = LanServer::start(db2.clone(), srv_paths.clone(), "127.0.0.1", 0, fixed_tcp, "CafeV173".into()).unwrap();

    let mut checkout_arrived = false;
    for _ in 0..100 {
        let st = server2.state.lock();
        if let Some(pc) = st.pending_checkouts.iter().find(|p| p.session_id == ot_rec.id) {
            assert_eq!(pc.amount_centavos, 700, "Offline-ended 40m Open Time must bill exact ₱7");
            assert!(pc.from_client_self_end);
            assert!(st.unpaid_alert_seq >= 1, "Unpaid alert sequence must trigger Server checkout popup");
            checkout_arrived = true;
            break;
        }
        drop(st);
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(checkout_arrived, "Offline-ended Open Time MUST create an unpaid PendingCheckout on Server reconnect");

    // Simulate a SECOND Server restart BEFORE cashier collects payment -> unpaid ₱7 bill MUST survive in SQLite!
    server2.stop();
    drop(server2);
    drop(db2);
    let db3 = Database::open(&srv_paths.db_file).unwrap();
    let server3 = LanServer::start(db3, srv_paths, "127.0.0.1", 0, fixed_tcp, "CafeV173".into()).unwrap();
    {
        let st = server3.state.lock();
        let survived = st.pending_checkouts.iter().find(|p| p.session_id == ot_rec.id);
        assert!(survived.is_some(), "Unpaid checkout_pending MUST survive Server restart");
        assert_eq!(survived.unwrap().amount_centavos, 700);
    }

    c1.stop();
    c2.stop();
    server3.stop();
    drop(c1);
    drop(c2);
    drop(server3);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn remote_task_manager_pc_specs_tamper_alert_and_app_blacklist() {
    let scratch = test_scratch_dir("v180_sys_tm_bl");
    let srv_paths = DataPaths::from_root(scratch.join("srv").join("data"));
    let cli_paths = DataPaths::from_root(scratch.join("cli").join("data"));
    srv_paths.ensure_dirs().unwrap();
    cli_paths.ensure_dirs().unwrap();

    let db = Database::open(&srv_paths.db_file).unwrap();
    let server = LanServer::start(db.clone(), srv_paths, "127.0.0.1", 0, 0, "CafeV180".into()).unwrap();

    let client = LanClient::start_with_hw_salt(
        AppConfig {
            role: AppRole::Client,
            station_name: "PC-01".into(),
            manual_server_addr: Some(format!("127.0.0.1:{}", server.tcp_port)),
            ..AppConfig::default()
        },
        cli_paths,
        LockExecutionMode::SimulatedHeadless,
        Some(Ipv4Addr::LOCALHOST),
        SecurityJournal::new(),
        Some("v180-pc01".into()),
    )
    .unwrap();

    // 1. Wait for Client connect + automatic SystemSpecsReport on connect
    let mut pc1_opt = None;
    for _ in 0..80 {
        if let Some(s) = server
            .list_stations_snapshot()
            .into_iter()
            .find(|s| s.connected && s.system_specs.is_some())
        {
            pc1_opt = Some(s.id);
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let pc1 = pc1_opt.expect("Client must connect and report hardware specs");
    let snap = server
        .list_stations_snapshot()
        .into_iter()
        .find(|s| s.id == pc1)
        .unwrap();
    let specs = snap.system_specs.expect("Specs present");
    assert_eq!(specs.ram_total_mb, 16384);
    assert_eq!(specs.drives.len(), 2);
    assert!(snap.hardware_tamper_alert.is_none());
    assert!(db.load_hardware_baseline(&pc1).is_some());

    // 2. On-demand Remote Task Manager: request process list + kill PID
    server.request_process_list(&pc1);
    let mut got_procs = false;
    for _ in 0..60 {
        let procs = server
            .list_stations_snapshot()
            .into_iter()
            .find(|s| s.id == pc1)
            .map(|s| s.process_list)
            .unwrap_or_default();
        if procs.len() >= 2 && procs.iter().any(|p| p.name.contains("VALORANT")) {
            got_procs = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(got_procs, "On-demand ProcessListGet must populate Server process_list");

    server.kill_remote_process(&pc1, 4120, true);
    let mut kill_logged = false;
    for _ in 0..60 {
        if server
            .state
            .lock()
            .logs
            .iter()
            .any(|l| l.text.contains("Task Manager (PID 4120)"))
        {
            kill_logged = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(kill_logged, "KillProcessCmd must round-trip KillProcessResult");

    // 3. Cafe-Wide Blocked Apps Blacklist sync + protected OS process rejection
    assert!(db.add_blocked_app("csrss.exe").is_err(), "Protected OS process must not be blockable");
    assert!(db.add_blocked_app("LanCafeClient.exe").is_err(), "LanCafeClient.exe must not be blockable");
    let bl = db.add_blocked_app("cheatengine").unwrap();
    assert_eq!(bl, vec!["cheatengine.exe".to_string()]);
    server.broadcast_blacklist();

    let mut bl_synced = false;
    for _ in 0..60 {
        if client.blocked_apps.lock().iter().any(|x| x == "cheatengine.exe") {
            bl_synced = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(bl_synced, "Blocked apps blacklist must sync live to v1.8+ Client");

    // 4. Hardware Tamper Alert detection + Accept New Baseline
    let mut tampered = specs.clone();
    tampered.ram_total_mb = 8192;
    client.send(net::protocol::WireMessage::SystemSpecsReport(tampered));
    let mut tamper_fired = false;
    for _ in 0..60 {
        if server
            .list_stations_snapshot()
            .into_iter()
            .find(|s| s.id == pc1)
            .and_then(|s| s.hardware_tamper_alert)
            .map(|a| a.contains("RAM dropped"))
            .unwrap_or(false)
        {
            tamper_fired = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(tamper_fired, "RAM drop must trigger HARDWARE_TAMPER_ALERT on Server");
    server.accept_hardware_baseline(&pc1).unwrap();
    assert!(server
        .list_stations_snapshot()
        .into_iter()
        .find(|s| s.id == pc1)
        .unwrap()
        .hardware_tamper_alert
        .is_none());

    client.stop();
    server.stop();
    drop(client);
    drop(server);
    let _ = std::fs::remove_dir_all(&scratch);
}
