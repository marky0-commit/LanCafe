use crate::billing::session_sm::{tick_station_one_second, ActiveSessionView, StationRuntime, StationState, TickEvent};
use crate::billing::{
    can_void_in_cancel_grace, member_accrued_deduction_centavos, member_max_playable_seconds,
    open_time_session_billable_centavos, prepaid_max_refund_pesos,
};
use crate::config::{monotonic_ms, now_utc_ms, DataPaths, DEFAULT_MIN_OPEN_PESOS};
use crate::db::repo::SessionRecord;
use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::net::crypto::{
    build_handshake_transcript, read_plain_frame, verify_ed25519, write_plain_frame, EphemeralDh,
    IdentityKey,
};
use crate::net::discovery::spawn_discovery_responder;
use crate::net::protocol::{
    ClientAuthProof, ClientHello, ClientNetworkConfig, ClientPolicyPayload, ClientSessionReport,
    PowerAction, ServerWelcome, StopReason, WireMessage,
};
use crate::net::PROTO_VERSION;
use crate::service::network_cfg::validate_network_config;
use crate::service::power::send_wol_magic_packet;
use crate::service::updater::{
    build_update_signing_transcript, sha256_hex, validate_pe_x64_binary, UPDATE_CHUNK_SIZE,
};
use std::path::PathBuf;

pub const UPDATE_TIMEOUT_MS: u64 = 60_000;
use crossbeam_channel::{unbounded, Sender};
use parking_lot::Mutex;
use std::collections::{HashMap, HashSet};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct ServerLogEntry {
    pub ts_utc_ms: i64,
    pub text: String,
    pub is_alert: bool,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct PendingCheckout {
    pub terminal_id: String,
    pub terminal_name: String,
    pub session_id: String,
    pub elapsed_seconds: i64,
    pub rate_seconds_per_peso: i64,
    pub min_open_pesos: i64,
    pub amount_centavos: i64,
    pub can_void_grace: bool,
    pub from_client_self_end: bool,
}

#[derive(Debug, Clone)]
pub struct LiveFrameEntry {
    pub width: u16,
    pub height: u16,
    pub jpeg_bytes: Arc<Vec<u8>>,
    pub captured_utc_ms: i64,
    pub seq: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamTargetSpec {
    pub max_width: u16,
    pub max_height: u16,
    pub fps_x10: u8,
    pub jpeg_quality: u8,
}

#[allow(dead_code)]
pub struct ServerState {
    pub db: Database,
    pub paths: DataPaths,
    pub stations: HashMap<String, StationRuntime>,
    pub tx_map: HashMap<String, Sender<WireMessage>>,
    pub conn_epochs: HashMap<String, u64>,
    pub v14_peers: HashSet<String>,
    pub v18_peers: HashSet<String>,
    pub live_frames: HashMap<String, LiveFrameEntry>,
    pub active_streams: HashMap<String, StreamTargetSpec>,
    pub next_frame_seq: u64,
    pub logs: Vec<ServerLogEntry>,
    pub pending_checkouts: Vec<PendingCheckout>,
    pub unpaid_alert_seq: u64,
    pub recovered_banner_count: usize,
    pub active_cashier_id: Option<i64>,
    pub active_cashier_name: String,
    pub active_cashier_role: String,
    pub last_push_exe_path: Option<PathBuf>,
}

impl ServerState {
    fn log(&mut self, text: impl Into<String>, is_alert: bool) {
        self.logs.push(ServerLogEntry {
            ts_utc_ms: now_utc_ms(),
            text: text.into(),
            is_alert,
        });
        if self.logs.len() > 300 {
            let drain = self.logs.len() - 300;
            self.logs.drain(0..drain);
        }
    }

    fn send_to(&self, terminal_id: &str, msg: WireMessage) {
        if let Some(tx) = self.tx_map.get(terminal_id) {
            let _ = tx.send(msg);
        }
    }

    fn build_policy_payload(&self) -> ClientPolicyPayload {
        let p = self.db.load_global_policies();
        let t = self.db.default_tariff().ok();
        // Include disabled entries so Client Hub hides matching auto-detected apps cleanly!
        let catalog = self.db.list_app_catalog(false).unwrap_or_default();
        ClientPolicyPayload {
            cafe_name: p.cafe_name,
            block_task_manager: p.block_task_manager,
            block_control_panel_settings: p.block_control_panel_settings,
            block_regedit_shells: p.block_regedit_shells,
            hide_game_drives_enabled: p.hide_game_drives_enabled,
            hidden_drives_mask: p.hidden_drives_mask,
            block_alt_tab_when_active: p.block_alt_tab_when_active,
            allow_guest_self_end: p.allow_guest_self_end,
            close_launchers_on_end: p.close_launchers_on_end,
            timer_time_only_mode: p.timer_time_only_mode,
            low_time_audio_chime: p.low_time_audio_chime,
            idle_shutdown_enabled: p.idle_shutdown_enabled,
            idle_shutdown_minutes: p.idle_shutdown_minutes,
            disconnect_grace_seconds: p.disconnect_grace_seconds,
            seconds_per_peso: t.as_ref().map(|x| x.seconds_per_peso).unwrap_or(360),
            min_open_pesos: t.as_ref().map(|x| x.min_open_pesos).unwrap_or(DEFAULT_MIN_OPEN_PESOS),
            app_allowlist_csv: p.app_allowlist_csv,
            app_catalog: catalog,
        }
    }

    fn build_policy_ext_v14(&self) -> WireMessage {
        let p = self.db.load_global_policies();
        WireMessage::PolicyExtV14 {
            client_desktop_widget_mode: p.client_desktop_widget_mode,
            client_auto_open_hub: p.client_auto_open_hub,
        }
    }

    fn build_session_sync(&self, st: &StationRuntime) -> WireMessage {
        let t = self.db.default_tariff().ok();
        let default_rate = t.as_ref().map(|x| x.seconds_per_peso).unwrap_or(360);
        let default_min = t.as_ref().map(|x| x.min_open_pesos).unwrap_or(DEFAULT_MIN_OPEN_PESOS);
        if let Some(s) = &st.session {
            WireMessage::SessionSync {
                session_id: Some(s.id.clone()),
                mode: s.mode.clone(),
                display_user: s.display_label.clone(),
                allocated_seconds: s.allocated_seconds,
                elapsed_seconds: s.elapsed_seconds,
                rate_seconds_per_peso: s.rate_seconds_per_peso,
                min_open_pesos: s.min_open_pesos,
                paused: s.paused,
                in_maintenance: st.in_maintenance,
                server_utc_ms: now_utc_ms(),
            }
        } else {
            WireMessage::SessionSync {
                session_id: None,
                mode: String::new(),
                display_user: String::new(),
                allocated_seconds: 0,
                elapsed_seconds: 0,
                rate_seconds_per_peso: default_rate,
                min_open_pesos: default_min,
                paused: false,
                in_maintenance: st.in_maintenance,
                server_utc_ms: now_utc_ms(),
            }
        }
    }
}

#[derive(Clone)]
#[allow(dead_code)]
pub struct LanServer {
    pub state: Arc<Mutex<ServerState>>,
    pub tcp_port: u16,
    pub udp_port: u16,
    pub pubkey_fp: String,
    server_identity: Arc<IdentityKey>,
    stop: Arc<AtomicBool>,
}

impl LanServer {
    pub fn start(
        db: Database,
        paths: DataPaths,
        bind_ip: &str,
        udp_port: u16,
        tcp_port: u16,
        server_name: String,
    ) -> AppResult<Self> {
        paths.ensure_dirs()?;
        let key_path = paths.keys_dir.join("server_ed25519.pkcs8");
        let identity = IdentityKey::load_or_generate(&key_path)?;
        let pubkey_fp = identity.fingerprint();

        let listener = TcpListener::bind(format!("{bind_ip}:{tcp_port}"))
            .map_err(|e| AppError::Net(format!("TCP bind {bind_ip}:{tcp_port} failed: {e}")))?;
        let actual_tcp_port = listener.local_addr()?.port();
        listener.set_nonblocking(true)?;

        // Load known terminals & recover any unfinished sessions from crash/brownout
        let _ = db.ensure_daily_auto_backup(&paths.db_file, &paths.root.join("backups"), 7);
        let terminals = db.list_terminals().unwrap_or_default();
        let recovered = db.recover_sessions_after_crash().unwrap_or_default();
        let default_min = db.default_tariff().map(|t| t.min_open_pesos).unwrap_or(1);

        let mut stations = HashMap::new();
        let now = now_utc_ms();
        for t in terminals {
            stations.insert(
                t.id.clone(),
                StationRuntime {
                    id: t.id,
                    display_name: t.display_name,
                    mac_address: t.mac_address,
                    last_ip: t.last_ip,
                    os_build: t.os_build,
                    approved: t.approved,
                    connected: false,
                    in_maintenance: false,
                    last_seen_utc_ms: t.last_seen_utc_ms,
                    idle_since_utc_ms: now,
                    ram_mb: 0,
                    unread_chat: 0,
                    client_version: t.client_version,
                    client_build_id: String::new(),
                    update_status: None,
                    update_target_version: None,
                    update_target_build_id: None,
                    update_started_mono_ms: None,
                    update_failed: false,
                    session: None,
                    idle_shutdown_sent: false,
                    net_config: None,
                    discovered_apps: Vec::new(),
                    system_specs: None,
                    hardware_tamper_alert: None,
                    process_list: Vec::new(),
                    process_list_utc_ms: 0,
                },
            );
        }

        let mut pending_checkouts = Vec::new();
        let mut recovered_count = 0usize;
        for rec in recovered {
            if let Some(st) = stations.get_mut(&rec.terminal_id) {
                if rec.state == "checkout_pending" {
                    let computed = open_time_session_billable_centavos(
                        rec.elapsed_seconds,
                        rec.rate_seconds_per_peso,
                        default_min,
                    );
                    // Preserve the exact saved unpaid bill even if tariff rates changed before restart
                    let amt = rec.billed_centavos.max(computed);
                    let policies = db.load_global_policies();
                    pending_checkouts.push(PendingCheckout {
                        terminal_id: st.id.clone(),
                        terminal_name: st.display_name.clone(),
                        session_id: rec.id,
                        elapsed_seconds: rec.elapsed_seconds,
                        rate_seconds_per_peso: rec.rate_seconds_per_peso,
                        min_open_pesos: default_min,
                        amount_centavos: amt,
                        can_void_grace: can_void_in_cancel_grace(
                            rec.elapsed_seconds,
                            policies.cancel_grace_seconds,
                        ),
                        from_client_self_end: false,
                    });
                } else {
                    recovered_count += 1;
                    st.session = Some(ActiveSessionView {
                        id: rec.id,
                        mode: rec.mode,
                        user_id: rec.user_id,
                        tariff_id: rec.tariff_id,
                        rate_seconds_per_peso: rec.rate_seconds_per_peso,
                        min_open_pesos: default_min,
                        allocated_seconds: rec.allocated_seconds,
                        elapsed_seconds: rec.elapsed_seconds,
                        billed_centavos: rec.billed_centavos,
                        display_label: rec.display_label,
                        started_utc_ms: rec.started_utc_ms,
                        paused: true,
                        warned_5m: false,
                        warned_1m: false,
                        recovered_from_crash: true,
                    });
                }
            }
        }

        let mut st_init = ServerState {
            db,
            paths,
            stations,
            tx_map: HashMap::new(),
            conn_epochs: HashMap::new(),
            v14_peers: HashSet::new(),
            v18_peers: HashSet::new(),
            live_frames: HashMap::new(),
            active_streams: HashMap::new(),
            next_frame_seq: 0,
            logs: Vec::new(),
            unpaid_alert_seq: if pending_checkouts.is_empty() { 0 } else { 1 },
            pending_checkouts,
            recovered_banner_count: recovered_count,
            active_cashier_id: None,
            active_cashier_name: "admin".to_string(),
            active_cashier_role: "admin".to_string(),
            last_push_exe_path: None,
        };
        st_init.log(
            format!("Server listening on TCP {actual_tcp_port} | UDP {udp_port} | Key {pubkey_fp}"),
            false,
        );
        if recovered_count > 0 {
            st_init.log(
                format!("Recovered {recovered_count} paused session(s) after previous shutdown."),
                true,
            );
        }
        let state = Arc::new(Mutex::new(st_init));
        let stop = Arc::new(AtomicBool::new(false));

        let actual_udp_port = spawn_discovery_responder(
            udp_port,
            actual_tcp_port,
            server_name,
            pubkey_fp.clone(),
            stop.clone(),
        )
        .unwrap_or(udp_port);

        // TCP Accept loop
        let state_accept = state.clone();
        let stop_accept = stop.clone();
        let id_arc = Arc::new(identity);
        let id_accept = id_arc.clone();
        thread::Builder::new()
            .name("lancafe-tcp-accept".into())
            .spawn(move || {
                while !stop_accept.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, addr)) => {
                            let st_c = state_accept.clone();
                            let stop_c = stop_accept.clone();
                            let id_c = id_accept.clone();
                            let _ = thread::Builder::new()
                                .name("lancafe-client-conn".into())
                                .spawn(move || {
                                    handle_client_connection(stream, addr.ip().to_string(), st_c, id_c, stop_c);
                                });
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(50));
                        }
                        Err(_) => {
                            thread::sleep(Duration::from_millis(100));
                        }
                    }
                }
            })
            .map_err(|e| AppError::Net(format!("Spawn accept thread: {e}")))?;

        // 1 Hz Billing (monotonic GetTickCount64 delta), Heartbeat timeout, 10s WAL checkpoint & Idle Auto-Shutdown ticker
        let state_tick = state.clone();
        let stop_tick = stop.clone();
        thread::Builder::new()
            .name("lancafe-billing-ticker".into())
            .spawn(move || {
                let mut tick_count: u64 = 0;
                let mut last_mono = monotonic_ms();
                let mut accum_ms: u64 = 0;
                while !stop_tick.load(Ordering::Relaxed) {
                    thread::sleep(Duration::from_millis(250));
                    if stop_tick.load(Ordering::Relaxed) {
                        break;
                    }
                    let now_mono = monotonic_ms();
                    accum_ms += now_mono.saturating_sub(last_mono);
                    last_mono = now_mono;
                    while accum_ms >= 1000 {
                        accum_ms -= 1000;
                        tick_count += 1;
                        run_server_tick(&state_tick, tick_count % 10 == 0);
                    }
                }
            })
            .map_err(|e| AppError::Net(format!("Spawn ticker thread: {e}")))?;

        Ok(Self {
            state,
            tcp_port: actual_tcp_port,
            udp_port: actual_udp_port,
            pubkey_fp,
            server_identity: id_arc,
            stop,
        })
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        // Final WAL checkpoint on clean shutdown
        let snapshots = self.collect_checkpoint_snapshots();
        let db = self.state.lock().db.clone();
        let _ = db.checkpoint_sessions_batch(&snapshots);
    }

    fn collect_checkpoint_snapshots(&self) -> Vec<(String, i64, i64, String)> {
        let st = self.state.lock();
        st.stations
            .values()
            .filter_map(|s| {
                s.session.as_ref().map(|sess| {
                    let st_name = if sess.paused { "paused" } else { "active" }.to_string();
                    (sess.id.clone(), sess.elapsed_seconds, sess.current_due_centavos(), st_name)
                })
            })
            .collect()
    }

    // --- Cashier Operations ---
    pub fn start_prepaid(
        &self,
        terminal_id: &str,
        paid_centavos: i64,
        allocated_seconds: i64,
        tariff_id: Option<i64>,
        promo_id: Option<i64>,
        rate_s: i64,
        label: &str,
    ) -> AppResult<SessionRecord> {
        let (db, cashier_id, tx_type) = {
            let st = self.state.lock();
            if let Some(s) = st.stations.get(terminal_id) {
                if s.session.is_some() {
                    return Err(AppError::Billing("Station already has an active session".into()));
                }
            } else {
                return Err(AppError::Billing("Station not found".into()));
            }
            (st.db.clone(), st.active_cashier_id, if promo_id.is_some() { "promo_start" } else { "prepaid_start" })
        };
        let min_open = db.default_tariff().map(|t| t.min_open_pesos).unwrap_or(1);
        let rec = db.create_session_with_ledger(
            terminal_id,
            None,
            tariff_id,
            promo_id,
            "prepaid",
            rate_s,
            allocated_seconds,
            paid_centavos,
            label,
            Some(tx_type),
            cashier_id,
            &format!("{} on station", if promo_id.is_some() { "Promo" } else { "Prepaid" }),
        )?;

        let mut st = self.state.lock();
        if let Some(rt) = st.stations.get_mut(terminal_id) {
            let name = rt.display_name.clone();
            rt.in_maintenance = false;
            rt.session = Some(ActiveSessionView {
                id: rec.id.clone(),
                mode: "prepaid".to_string(),
                user_id: None,
                tariff_id,
                rate_seconds_per_peso: rate_s,
                min_open_pesos: min_open,
                allocated_seconds,
                elapsed_seconds: 0,
                billed_centavos: paid_centavos,
                display_label: label.to_string(),
                started_utc_ms: rec.started_utc_ms,
                paused: false,
                warned_5m: false,
                warned_1m: false,
                recovered_from_crash: false,
            });
            st.send_to(
                terminal_id,
                WireMessage::SessionStart {
                    session_id: rec.id.clone(),
                    mode: "prepaid".to_string(),
                    display_user: label.to_string(),
                    allocated_seconds,
                    rate_seconds_per_peso: rate_s,
                    min_open_pesos: min_open,
                    server_utc_ms: now_utc_ms(),
                },
            );
            st.log(
                format!("{name}: Prepaid started ({} min, ₱{})", allocated_seconds / 60, paid_centavos / 100),
                false,
            );
        }
        Ok(rec)
    }

    /// Server-side Member Login (Feature C, v1.7.2): starts a registered Member's session directly
    /// on an Idle PC using their existing wallet balance without requiring their password.
    pub fn start_member_session_by_id(
        &self,
        terminal_id: &str,
        user_id: i64,
        tariff_id: Option<i64>,
        rate_s: i64,
        min_open_pesos: i64,
    ) -> AppResult<SessionRecord> {
        let (db, cashier_id) = {
            let st = self.state.lock();
            if let Some(s) = st.stations.get(terminal_id) {
                if s.session.is_some() {
                    return Err(AppError::Billing("Station already has an active session".into()));
                }
            } else {
                return Err(AppError::Billing("Station not found".into()));
            }
            if let Some(other) = st
                .stations
                .values()
                .find(|s| s.session.as_ref().and_then(|x| x.user_id) == Some(user_id))
            {
                return Err(AppError::Billing(format!(
                    "Member is already logged in on {}",
                    other.display_name
                )));
            }
            (st.db.clone(), st.active_cashier_id)
        };

        let user = db
            .get_user_by_id(user_id)?
            .ok_or_else(|| AppError::Billing("Member account not found".into()))?;
        if user.role != "member" || !user.is_active {
            return Err(AppError::Billing("Member account is inactive or not a member".into()));
        }
        let max_sec = member_max_playable_seconds(user.balance_centavos, rate_s);
        if max_sec < rate_s {
            return Err(AppError::Billing(format!(
                "Member '{}' has insufficient balance (₱{}, min ₱1 required)",
                user.username,
                user.balance_centavos / 100
            )));
        }

        let rec = db.create_session_with_ledger(
            terminal_id,
            Some(user.id),
            tariff_id,
            None,
            "member",
            rate_s,
            max_sec,
            0,
            &user.username,
            None,
            cashier_id,
            "Member started by cashier",
        )?;

        let mut st = self.state.lock();
        if let Some(rt) = st.stations.get_mut(terminal_id) {
            let name = rt.display_name.clone();
            rt.in_maintenance = false;
            rt.session = Some(ActiveSessionView {
                id: rec.id.clone(),
                mode: "member".to_string(),
                user_id: Some(user.id),
                tariff_id,
                rate_seconds_per_peso: rate_s,
                min_open_pesos,
                allocated_seconds: max_sec,
                elapsed_seconds: 0,
                billed_centavos: 0,
                display_label: user.username.clone(),
                started_utc_ms: rec.started_utc_ms,
                paused: false,
                warned_5m: false,
                warned_1m: false,
                recovered_from_crash: false,
            });
            st.send_to(
                terminal_id,
                WireMessage::SessionStart {
                    session_id: rec.id.clone(),
                    mode: "member".to_string(),
                    display_user: user.username.clone(),
                    allocated_seconds: max_sec,
                    rate_seconds_per_peso: rate_s,
                    min_open_pesos,
                    server_utc_ms: now_utc_ms(),
                },
            );
            st.log(
                format!(
                    "{name}: Member '{}' started by cashier (₱{})",
                    user.username,
                    user.balance_centavos / 100
                ),
                false,
            );
        }
        Ok(rec)
    }

    pub fn start_open_time(&self, terminal_id: &str, tariff_id: Option<i64>, rate_s: i64, min_open_pesos: i64, label: &str) -> AppResult<SessionRecord> {
        let (db, cashier_id) = {
            let st = self.state.lock();
            if let Some(s) = st.stations.get(terminal_id) {
                if s.session.is_some() {
                    return Err(AppError::Billing("Station already has an active session".into()));
                }
            } else {
                return Err(AppError::Billing("Station not found".into()));
            }
            (st.db.clone(), st.active_cashier_id)
        };
        let rec = db.create_session_with_ledger(
            terminal_id,
            None,
            tariff_id,
            None,
            "open_time",
            rate_s,
            0,
            0,
            label,
            None,
            cashier_id,
            "Open Time start",
        )?;
        let mut st = self.state.lock();
        if let Some(rt) = st.stations.get_mut(terminal_id) {
            let name = rt.display_name.clone();
            rt.in_maintenance = false;
            rt.session = Some(ActiveSessionView {
                id: rec.id.clone(),
                mode: "open_time".to_string(),
                user_id: None,
                tariff_id,
                rate_seconds_per_peso: rate_s,
                min_open_pesos,
                allocated_seconds: 0,
                elapsed_seconds: 0,
                billed_centavos: 0,
                display_label: label.to_string(),
                started_utc_ms: rec.started_utc_ms,
                paused: false,
                warned_5m: false,
                warned_1m: false,
                recovered_from_crash: false,
            });
            st.send_to(
                terminal_id,
                WireMessage::SessionStart {
                    session_id: rec.id.clone(),
                    mode: "open_time".to_string(),
                    display_user: label.to_string(),
                    allocated_seconds: 0,
                    rate_seconds_per_peso: rate_s,
                    min_open_pesos,
                    server_utc_ms: now_utc_ms(),
                },
            );
            st.log(format!("{name}: Open Time started"), false);
        }
        Ok(rec)
    }

    /// Instant 1-click `+ Add` or `− Subtract` adjustment for Prepaid, Open Time, or Member sessions.
    /// Remaining time and elapsed time are strictly clamped at `0` (never negative).
    pub fn adjust_session_time(&self, terminal_id: &str, delta_seconds: i64, delta_centavos: i64) -> AppResult<()> {
        if delta_seconds == 0 && delta_centavos == 0 {
            return Ok(());
        }
        enum Action {
            Update {
                sid: String,
                new_alloc: i64,
                new_elapsed: i64,
                actual_delta_c: i64,
                name: String,
                mode: String,
                user_id: Option<i64>,
            },
            Expire { name: String },
        }

        let (db, cashier_id, act) = {
            let mut st = self.state.lock();
            let db = st.db.clone();
            let cashier_id = st.active_cashier_id;
            let rt = st.stations.get_mut(terminal_id).ok_or_else(|| AppError::Billing("Station not found".into()))?;
            let name = rt.display_name.clone();
            let sess = rt.session.as_mut().ok_or_else(|| AppError::Billing("No active session".into()))?;
            let mode = sess.mode.clone();
            let user_id = sess.user_id;

            if mode == "open_time" {
                // In Open Time: + adds elapsed? Better: + adds bonus credit / subtracts billed elapsed;
                // Keep intuitive: `+ Add` shifts billable time forward? No — for Open Time allow adjusting elapsed directly clamped >= 0.
                let new_elapsed = (sess.elapsed_seconds + delta_seconds).max(0);
                sess.elapsed_seconds = new_elapsed;
                (db, cashier_id, Action::Update {
                    sid: sess.id.clone(),
                    new_alloc: sess.allocated_seconds,
                    new_elapsed,
                    actual_delta_c: 0,
                    name,
                    mode,
                    user_id,
                })
            } else {
                // Prepaid / Member: clamp remaining seconds >= 0
                let cur_rem = sess.remaining_seconds();
                let target_rem = (cur_rem + delta_seconds).max(0);
                if target_rem == 0 && delta_seconds < 0 {
                    (db, cashier_id, Action::Expire { name })
                } else {
                    let applied_delta_s = target_rem - cur_rem;
                    sess.allocated_seconds = (sess.allocated_seconds + applied_delta_s).max(sess.elapsed_seconds);
                    let actual_delta_c = if mode == "prepaid" {
                        let new_billed = (sess.billed_centavos + delta_centavos).max(0);
                        let d = new_billed - sess.billed_centavos;
                        sess.billed_centavos = new_billed;
                        d
                    } else {
                        delta_centavos
                    };
                    if sess.remaining_seconds() > 300 {
                        sess.warned_5m = false;
                    }
                    if sess.remaining_seconds() > 60 {
                        sess.warned_1m = false;
                    }
                    (db, cashier_id, Action::Update {
                        sid: sess.id.clone(),
                        new_alloc: sess.allocated_seconds,
                        new_elapsed: sess.elapsed_seconds,
                        actual_delta_c,
                        name,
                        mode,
                        user_id,
                    })
                }
            }
        };

        match act {
            Action::Expire { name } => {
                let _ = self.stop_session(terminal_id, StopReason::ZeroTime)?;
                self.state.lock().log(format!("{name}: Subtracted remaining time to 0 — session ended"), true);
            }
            Action::Update {
                sid,
                new_alloc,
                new_elapsed,
                actual_delta_c,
                name,
                mode,
                user_id,
            } => {
                if mode == "member" {
                    if let Some(uid) = user_id {
                        let _ = db.adjust_member_balance(
                            uid,
                            actual_delta_c,
                            cashier_id,
                            if actual_delta_c >= 0 { "Quick + member time" } else { "Quick - member deduction" },
                        )?;
                    }
                } else {
                    db.adjust_session_time_db(
                        &sid,
                        new_alloc,
                        new_elapsed,
                        actual_delta_c,
                        cashier_id,
                        if delta_seconds >= 0 { "Quick + time" } else { "Quick - time" },
                    )?;
                }
                let mut st = self.state.lock();
                st.send_to(
                    terminal_id,
                    WireMessage::SessionTimeAdjust {
                        session_id: sid,
                        new_allocated_seconds: new_alloc,
                        new_elapsed_seconds: new_elapsed,
                        server_utc_ms: now_utc_ms(),
                    },
                );
                let sign = if delta_seconds >= 0 { "+" } else { "−" };
                st.log(
                    format!("{name}: {sign}{} min (instant)", delta_seconds.abs() / 60),
                    delta_seconds < 0,
                );
            }
        }
        Ok(())
    }

    #[allow(dead_code)]
    pub fn topup_active_prepaid(&self, terminal_id: &str, added_seconds: i64, paid_centavos: i64) -> AppResult<()> {
        self.adjust_session_time(terminal_id, added_seconds, paid_centavos)
    }

    pub fn toggle_pause(&self, terminal_id: &str) -> AppResult<bool> {
        let (db, sid, elapsed, billed, paused, name) = {
            let mut st = self.state.lock();
            let db = st.db.clone();
            let rt = st.stations.get_mut(terminal_id).ok_or_else(|| AppError::Billing("Station not found".into()))?;
            let sess = rt.session.as_mut().ok_or_else(|| AppError::Billing("No active session".into()))?;
            sess.paused = !sess.paused;
            sess.recovered_from_crash = false;
            (
                db,
                sess.id.clone(),
                sess.elapsed_seconds,
                sess.current_due_centavos(),
                sess.paused,
                rt.display_name.clone(),
            )
        };
        db.set_session_state(&sid, if paused { "paused" } else { "active" }, elapsed, billed)?;
        let mut st = self.state.lock();
        st.send_to(
            terminal_id,
            WireMessage::SessionPause {
                session_id: sid,
                paused,
                server_utc_ms: now_utc_ms(),
            },
        );
        st.log(format!("{name}: Session {}", if paused { "paused" } else { "resumed" }), false);
        Ok(paused)
    }

    pub fn resume_all_recovered(&self) {
        let ids: Vec<String> = {
            let st = self.state.lock();
            st.stations
                .values()
                .filter(|r| r.session.as_ref().map(|s| s.recovered_from_crash).unwrap_or(false))
                .map(|r| r.id.clone())
                .collect()
        };
        for id in ids {
            let _ = self.toggle_pause(&id);
        }
        self.state.lock().recovered_banner_count = 0;
    }

    /// One-Click PC Transfer (#2): atomically moves session from source PC to idle target PC.
    pub fn transfer_session(&self, from_terminal_id: &str, to_terminal_id: &str) -> AppResult<()> {
        if from_terminal_id == to_terminal_id {
            return Err(AppError::Billing("Source and target PC must be different".into()));
        }
        let (db, sid, from_name, to_name, moved_sess) = {
            let st = self.state.lock();
            let src = st.stations.get(from_terminal_id).ok_or_else(|| AppError::Billing("Source station not found".into()))?;
            let dst = st.stations.get(to_terminal_id).ok_or_else(|| AppError::Billing("Target station not found".into()))?;
            if dst.session.is_some() {
                return Err(AppError::Billing("Target station is already occupied".into()));
            }
            let sess = src.session.clone().ok_or_else(|| AppError::Billing("Source station has no active session".into()))?;
            (st.db.clone(), sess.id.clone(), src.display_name.clone(), dst.display_name.clone(), sess)
        };

        db.transfer_session_terminal(&sid, from_terminal_id, to_terminal_id)?;

        let mut st = self.state.lock();
        if let Some(src) = st.stations.get_mut(from_terminal_id) {
            src.mark_idle_now();
        }
        st.send_to(
            from_terminal_id,
            WireMessage::SessionStop {
                session_id: sid.clone(),
                reason: StopReason::Transferred,
            },
        );
        if let Some(dst) = st.stations.get_mut(to_terminal_id) {
            dst.in_maintenance = false;
            dst.session = Some(moved_sess.clone());
        }
        let sync_opt = st.stations.get(to_terminal_id).map(|d| st.build_session_sync(d));
        if let Some(sync) = sync_opt {
            st.send_to(to_terminal_id, sync);
        }
        st.log(format!("Transferred session from {from_name} → {to_name}"), false);
        Ok(())
    }

    /// Atomic 2-PC Seat Swap (v1.7.2): swaps active/paused sessions between two occupied PCs.
    /// Exact elapsed/remaining time is 100% preserved on both PCs across all modes (Prepaid, Open Time, Member),
    /// and neither PC is locked or has open games/apps force-closed.
    pub fn swap_sessions(&self, tid_a: &str, tid_b: &str) -> AppResult<()> {
        if tid_a == tid_b {
            return Err(AppError::Billing("Source and target PC must be different".into()));
        }
        let (db, name_a, name_b, sess_a, sess_b) = {
            let st = self.state.lock();
            let a = st
                .stations
                .get(tid_a)
                .ok_or_else(|| AppError::Billing("Source station not found".into()))?;
            let b = st
                .stations
                .get(tid_b)
                .ok_or_else(|| AppError::Billing("Target station not found".into()))?;
            let sa = a
                .session
                .clone()
                .ok_or_else(|| AppError::Billing(format!("{} has no active session to swap", a.display_name)))?;
            let sb = b
                .session
                .clone()
                .ok_or_else(|| AppError::Billing(format!("{} has no active session to swap", b.display_name)))?;
            (st.db.clone(), a.display_name.clone(), b.display_name.clone(), sa, sb)
        };

        db.swap_sessions_terminals(&sess_a.id, tid_a, &sess_b.id, tid_b)?;

        let mut st = self.state.lock();
        if let Some(a) = st.stations.get_mut(tid_a) {
            a.in_maintenance = false;
            a.session = Some(sess_b);
        }
        if let Some(b) = st.stations.get_mut(tid_b) {
            b.in_maintenance = false;
            b.session = Some(sess_a);
        }
        let sync_a = st.stations.get(tid_a).map(|r| st.build_session_sync(r));
        let sync_b = st.stations.get(tid_b).map(|r| st.build_session_sync(r));
        if let Some(msg) = sync_a {
            st.send_to(tid_a, msg);
        }
        if let Some(msg) = sync_b {
            st.send_to(tid_b, msg);
        }
        st.log(format!("Swapped seats: {name_a} ⇄ {name_b} (exact timers preserved)"), false);
        Ok(())
    }

    /// Rate-Synced Partial Prepaid Time Share (Guest Prepaid only, v1.6.0):
    /// Moves `share_pesos * rate_seconds_per_peso` seconds from `from_terminal_id` (Prepaid only)
    /// to `to_terminal_id` (Idle OR active Prepaid).
    /// Returns `(shared_seconds, source_remaining_seconds)`.
    pub fn share_prepaid_time(
        &self,
        from_terminal_id: &str,
        to_terminal_id: &str,
        share_pesos: i64,
        lock_source_after: bool,
    ) -> AppResult<(i64, i64)> {
        if from_terminal_id == to_terminal_id {
            return Err(AppError::Billing("Source and target PC must be different".into()));
        }
        if share_pesos <= 0 {
            return Err(AppError::Billing("Share amount must be at least ₱1".into()));
        }

        let (db, from_name, to_name, src_sess, dst_sess_opt) = {
            let st = self.state.lock();
            let src = st
                .stations
                .get(from_terminal_id)
                .ok_or_else(|| AppError::Billing("Source station not found".into()))?;
            let dst = st
                .stations
                .get(to_terminal_id)
                .ok_or_else(|| AppError::Billing("Target station not found".into()))?;
            let src_sess = src
                .session
                .clone()
                .ok_or_else(|| AppError::Billing("Source station has no active session".into()))?;
            if src_sess.mode != "prepaid" {
                return Err(AppError::Billing(
                    "Give Time is only available for Guest Prepaid sessions (not Open Time or Members)".into(),
                ));
            }
            if let Some(ref ds) = dst.session {
                if ds.mode != "prepaid" {
                    return Err(AppError::Billing(
                        "Target PC must be Idle or running a Guest Prepaid session".into(),
                    ));
                }
            }
            (
                st.db.clone(),
                src.display_name.clone(),
                dst.display_name.clone(),
                src_sess,
                dst.session.clone(),
            )
        };

        let rate_s = src_sess.rate_seconds_per_peso.max(1);
        let src_rem = src_sess.remaining_seconds();
        let max_pesos = src_rem / rate_s;
        if max_pesos < 1 {
            return Err(AppError::Billing(format!(
                "{from_name} has less than 1 peso of time remaining ({}s < {rate_s}s)",
                src_rem
            )));
        }
        if share_pesos > max_pesos {
            return Err(AppError::Billing(format!(
                "Maximum rate-synced share from {from_name} is ₱{max_pesos} ({} min)",
                (max_pesos * rate_s) / 60
            )));
        }

        let share_secs = share_pesos * rate_s;
        let new_src_alloc = (src_sess.allocated_seconds - share_secs).max(src_sess.elapsed_seconds);
        let src_left_after = (new_src_alloc - src_sess.elapsed_seconds).max(0);
        let should_lock_src = lock_source_after || src_left_after == 0;

        // 1. Update Source PC DB & runtime (₱0 cash adjustment; cash already recorded on original purchase)
        if should_lock_src {
            db.set_session_state(
                &src_sess.id,
                "completed",
                src_sess.elapsed_seconds,
                src_sess.billed_centavos,
            )?;
        } else {
            db.topup_session_prepaid(
                &src_sess.id,
                -share_secs,
                0,
                None,
                &format!("Shared {}m (₱{share_pesos}) → {to_name}", share_secs / 60),
            )?;
        }

        // 2. Credit Target PC (either extend existing Prepaid or start new ₱0 Prepaid session)
        let new_dst_rec = if let Some(ref ds) = dst_sess_opt {
            db.topup_session_prepaid(
                &ds.id,
                share_secs,
                0,
                None,
                &format!("Received {}m (₱{share_pesos}) ← {from_name}", share_secs / 60),
            )?;
            None
        } else {
            let rec = db.create_session_with_ledger(
                to_terminal_id,
                None,
                src_sess.tariff_id,
                None,
                "prepaid",
                rate_s,
                share_secs,
                0,
                &format!("Guest (from {from_name})"),
                None,
                None,
                &format!("Shared {}m (₱{share_pesos}) from {from_name}", share_secs / 60),
            )?;
            Some(rec)
        };

        let _ = db.log_audit(
            None,
            Some(from_terminal_id),
            "TIME_SHARED",
            &serde_json::json!({
                "from": from_name,
                "to": to_name,
                "share_pesos": share_pesos,
                "share_seconds": share_secs,
                "lock_source_after": should_lock_src,
                "source_remaining_seconds": if should_lock_src { 0 } else { src_left_after },
            })
            .to_string(),
        );

        // 3. Apply live state & push wire updates to both Clients
        let now_ms = now_utc_ms();
        let mut st = self.state.lock();
        if should_lock_src {
            if let Some(src) = st.stations.get_mut(from_terminal_id) {
                src.mark_idle_now();
            }
            st.send_to(
                from_terminal_id,
                WireMessage::SessionStop {
                    session_id: src_sess.id.clone(),
                    reason: StopReason::Transferred,
                },
            );
        } else {
            if let Some(src) = st.stations.get_mut(from_terminal_id) {
                if let Some(s) = src.session.as_mut() {
                    s.allocated_seconds = new_src_alloc;
                }
            }
            st.send_to(
                from_terminal_id,
                WireMessage::SessionTimeAdjust {
                    session_id: src_sess.id.clone(),
                    new_allocated_seconds: new_src_alloc,
                    new_elapsed_seconds: src_sess.elapsed_seconds,
                    server_utc_ms: now_ms,
                },
            );
        }

        if let Some(rec) = new_dst_rec {
            if let Some(dst) = st.stations.get_mut(to_terminal_id) {
                dst.in_maintenance = false;
                dst.idle_shutdown_sent = false;
                dst.session = Some(ActiveSessionView {
                    id: rec.id.clone(),
                    mode: "prepaid".into(),
                    user_id: None,
                    tariff_id: src_sess.tariff_id,
                    rate_seconds_per_peso: rate_s,
                    min_open_pesos: src_sess.min_open_pesos,
                    allocated_seconds: share_secs,
                    elapsed_seconds: 0,
                    billed_centavos: 0,
                    display_label: rec.display_label.clone(),
                    started_utc_ms: rec.started_utc_ms,
                    paused: false,
                    warned_5m: false,
                    warned_1m: false,
                    recovered_from_crash: false,
                });
            }
            st.send_to(
                to_terminal_id,
                WireMessage::SessionStart {
                    session_id: rec.id,
                    mode: "prepaid".into(),
                    display_user: rec.display_label,
                    allocated_seconds: share_secs,
                    rate_seconds_per_peso: rate_s,
                    min_open_pesos: src_sess.min_open_pesos,
                    server_utc_ms: now_ms,
                },
            );
        } else if let Some(ds) = dst_sess_opt {
            let new_dst_alloc = ds.allocated_seconds + share_secs;
            let dst_elapsed = if let Some(dst) = st.stations.get_mut(to_terminal_id) {
                if let Some(s) = dst.session.as_mut() {
                    s.allocated_seconds = new_dst_alloc;
                    s.elapsed_seconds
                } else {
                    ds.elapsed_seconds
                }
            } else {
                ds.elapsed_seconds
            };
            st.send_to(
                to_terminal_id,
                WireMessage::SessionTimeAdjust {
                    session_id: ds.id,
                    new_allocated_seconds: new_dst_alloc,
                    new_elapsed_seconds: dst_elapsed,
                    server_utc_ms: now_ms,
                },
            );
        }

        let final_src_rem = if should_lock_src { 0 } else { src_left_after };
        st.log(
            format!(
                "Shared ₱{share_pesos} ({}m): {from_name} → {to_name} ({from_name} left: {}m)",
                share_secs / 60,
                final_src_rem / 60
            ),
            false,
        );
        Ok((share_secs, final_src_rem))
    }

    pub fn request_network_config(&self, terminal_id: &str) {
        let st = self.state.lock();
        st.send_to(terminal_id, WireMessage::NetworkConfigGet);
    }

    pub fn apply_client_network_config(
        &self,
        terminal_id: &str,
        config: ClientNetworkConfig,
        dns_only: bool,
        rollback_timeout_secs: u16,
    ) -> AppResult<()> {
        validate_network_config(&config)?;
        let mut st = self.state.lock();
        let name = st
            .stations
            .get(terminal_id)
            .map(|r| r.display_name.clone())
            .ok_or_else(|| AppError::Net("Station not found".into()))?;
        st.send_to(
            terminal_id,
            WireMessage::NetworkConfigApply {
                config,
                dns_only,
                rollback_timeout_secs,
            },
        );
        st.log(
            format!(
                "{name}: Sent remote {} configuration (30s rollback safety)",
                if dns_only { "DNS" } else { "IPv4/DNS" }
            ),
            false,
        );
        Ok(())
    }

    pub fn bulk_apply_client_dns(
        &self,
        terminal_ids: &[String],
        dhcp_dns: bool,
        dns_primary: &str,
        dns_secondary: &str,
    ) -> AppResult<usize> {
        let cfg = ClientNetworkConfig {
            adapter_name: String::new(),
            dhcp_ip: true,
            ip_address: String::new(),
            subnet_mask: String::new(),
            gateway: String::new(),
            dhcp_dns,
            dns_primary: dns_primary.trim().to_string(),
            dns_secondary: dns_secondary.trim().to_string(),
        };
        validate_network_config(&cfg)?;
        let mut st = self.state.lock();
        let mut sent = 0usize;
        for tid in terminal_ids {
            if st.stations.get(tid).map(|r| r.connected).unwrap_or(false) {
                st.send_to(
                    tid,
                    WireMessage::NetworkConfigApply {
                        config: cfg.clone(),
                        dns_only: true,
                        rollback_timeout_secs: 0,
                    },
                );
                sent += 1;
            }
        }
        st.log(
            format!(
                "Bulk DNS pushed to {sent} connected station(s) ({})",
                if dhcp_dns {
                    "DHCP".to_string()
                } else {
                    format!("{} / {}", cfg.dns_primary, cfg.dns_secondary)
                }
            ),
            false,
        );
        Ok(sent)
    }

    /// Ends a paid Guest Prepaid session early with a policy-capped cash refund.
    /// Enforces `prepaid_max_refund_pesos` strictly server-side (zero loopholes: Free Comp ₱0,
    /// Vouchers, Promo-boosted minutes, and double-refunds are rejected), locks the Client immediately,
    /// and writes a negative `refund` entry in `ledger_transactions` so Shift Z-Reading stays exact.
    pub fn stop_and_refund_prepaid(&self, terminal_id: &str, refund_pesos: i64) -> AppResult<i64> {
        if refund_pesos < 1 {
            return Err(AppError::Billing("Refund amount must be at least ₱1".into()));
        }
        let (db, cashier_id, rt_name, sess, refund_pct) = {
            let mut st = self.state.lock();
            let db = st.db.clone();
            let cashier_id = st.active_cashier_id;
            let refund_pct = db.load_global_policies().prepaid_refund_percent;
            let rt = st
                .stations
                .get_mut(terminal_id)
                .ok_or_else(|| AppError::Billing("Station not found".into()))?;
            let sess_ref = rt
                .session
                .as_ref()
                .ok_or_else(|| AppError::Billing("No active session".into()))?;
            if sess_ref.mode != "prepaid" {
                return Err(AppError::Billing(
                    "Early cash refund is only available for Guest Prepaid sessions".into(),
                ));
            }
            let max_p = prepaid_max_refund_pesos(
                sess_ref.remaining_seconds(),
                sess_ref.rate_seconds_per_peso,
                sess_ref.billed_centavos,
                refund_pct,
            );
            if max_p < 1 {
                return Err(AppError::Billing(
                    "Session is not eligible for cash refund (below minimum unused time, comp/promo, or 0% policy)".into(),
                ));
            }
            if refund_pesos > max_p {
                return Err(AppError::Billing(format!(
                    "Refund ₱{refund_pesos} exceeds policy cap of ₱{max_p} ({refund_pct}%)"
                )));
            }
            let name = rt.display_name.clone();
            let sess = rt.session.take().unwrap();
            rt.mark_idle_now();
            (db, cashier_id, name, sess, refund_pct)
        };

        let refund_c = refund_pesos.saturating_mul(100);
        let rem_mins = sess.remaining_seconds() / 60;
        let note = format!(
            "Prepaid early refund ({rt_name}, {rem_mins}m unused, {refund_pct}% policy)"
        );
        db.complete_prepaid_with_refund(
            &sess.id,
            terminal_id,
            sess.elapsed_seconds,
            refund_c,
            cashier_id,
            &note,
        )?;

        let mut st = self.state.lock();
        st.send_to(
            terminal_id,
            WireMessage::SessionStop {
                session_id: sess.id,
                reason: StopReason::CashierStop,
            },
        );
        st.log(
            format!("{rt_name}: Prepaid ended with ₱{refund_pesos} refund ({rem_mins}m unused, {refund_pct}% policy)"),
            true,
        );
        Ok(refund_c)
    }

    pub fn stop_session(&self, terminal_id: &str, reason: StopReason) -> AppResult<Option<PendingCheckout>> {
        let (db, rt_name, sess) = {
            let mut st = self.state.lock();
            let rt = st.stations.get_mut(terminal_id).ok_or_else(|| AppError::Billing("Station not found".into()))?;
            let name = rt.display_name.clone();
            let sess = rt.session.take().ok_or_else(|| AppError::Billing("No active session".into()))?;
            rt.mark_idle_now();
            (st.db.clone(), name, sess)
        };

        self.state.lock().send_to(
            terminal_id,
            WireMessage::SessionStop {
                session_id: sess.id.clone(),
                reason,
            },
        );

        match sess.mode.as_str() {
            "open_time" => {
                let amount = open_time_session_billable_centavos(
                    sess.elapsed_seconds,
                    sess.rate_seconds_per_peso,
                    sess.min_open_pesos,
                );
                db.set_session_state(&sess.id, "checkout_pending", sess.elapsed_seconds, amount)?;
                let policies = db.load_global_policies();
                let pc = PendingCheckout {
                    terminal_id: terminal_id.to_string(),
                    terminal_name: rt_name.clone(),
                    session_id: sess.id,
                    elapsed_seconds: sess.elapsed_seconds,
                    rate_seconds_per_peso: sess.rate_seconds_per_peso,
                    min_open_pesos: sess.min_open_pesos,
                    amount_centavos: amount,
                    can_void_grace: can_void_in_cancel_grace(sess.elapsed_seconds, policies.cancel_grace_seconds),
                    from_client_self_end: false,
                };
                let mut st = self.state.lock();
                st.pending_checkouts.push(pc.clone());
                st.log(format!("{rt_name}: Open Time stopped — checkout due ₱{}", amount / 100), true);
                Ok(Some(pc))
            }
            "member" => {
                if let Some(uid) = sess.user_id {
                    let deduct = member_accrued_deduction_centavos(sess.elapsed_seconds, sess.rate_seconds_per_peso);
                    let remaining = db.deduct_member_session(&sess.id, uid, sess.elapsed_seconds, deduct, "Member session end")?;
                    self.state.lock().log(
                        format!("{rt_name}: Member '{}' logged out (deducted ₱{}, remaining ₱{})", sess.display_label, deduct / 100, remaining / 100),
                        false,
                    );
                } else {
                    db.set_session_state(&sess.id, "completed", sess.elapsed_seconds, sess.billed_centavos)?;
                }
                Ok(None)
            }
            _ => {
                db.set_session_state(&sess.id, "completed", sess.elapsed_seconds, sess.billed_centavos)?;
                self.state.lock().log(format!("{rt_name}: Prepaid session ended"), false);
                Ok(None)
            }
        }
    }

    pub fn settle_checkout(&self, session_id: &str, tendered_centavos: i64, void_reason: Option<&str>) -> AppResult<i64> {
        let (db, cashier_id, pc) = {
            let mut st = self.state.lock();
            let pos = st.pending_checkouts.iter().position(|c| c.session_id == session_id)
                .ok_or_else(|| AppError::Billing("Pending checkout not found".into()))?;
            let pc = st.pending_checkouts.remove(pos);
            (st.db.clone(), st.active_cashier_id, pc)
        };
        if let Some(reason) = void_reason {
            db.void_session(&pc.session_id, reason, cashier_id)?;
            self.state.lock().log(format!("{}: Open Time voided ({reason})", pc.terminal_name), true);
            Ok(0)
        } else {
            let change = db.settle_open_time_session(
                &pc.session_id,
                pc.elapsed_seconds,
                pc.amount_centavos,
                tendered_centavos,
                cashier_id,
                &format!("Open Time {} ({}s)", pc.terminal_name, pc.elapsed_seconds),
            )?;
            self.state.lock().log(
                format!("{}: Checkout settled ₱{} (change ₱{})", pc.terminal_name, pc.amount_centavos / 100, change / 100),
                false,
            );
            Ok(change)
        }
    }

    pub fn rename_station(&self, terminal_id: &str, new_name: &str) -> AppResult<()> {
        let trimmed = new_name.trim();
        if trimmed.is_empty() {
            return Err(AppError::Billing("Station name cannot be empty".into()));
        }
        let db = self.state.lock().db.clone();
        db.rename_terminal(terminal_id, trimmed)?;
        let mut st = self.state.lock();
        let old_name = st
            .stations
            .get(terminal_id)
            .map(|r| r.display_name.clone())
            .unwrap_or_default();
        if let Some(rt) = st.stations.get_mut(terminal_id) {
            rt.display_name = trimmed.to_string();
        }
        st.send_to(
            terminal_id,
            WireMessage::RenameStation {
                new_display_name: trimmed.to_string(),
                sync_windows_hostname: true,
            },
        );
        st.log(format!("Renamed '{old_name}' → '{trimmed}' (Windows hostname sync queued)"), false);
        Ok(())
    }

    /// Streams a signed `lancafe.exe` update over encrypted TCP in `64 KiB` chunks.
    /// If `target_tid` is `None`, pushes to all currently connected stations.
    pub fn push_update_binary(&self, exe_path: &std::path::Path, target_tid: Option<String>) -> AppResult<usize> {
        let bytes = std::fs::read(exe_path)?;
        validate_pe_x64_binary(&bytes)?;
        if bytes.len() > crate::service::updater::MAX_UPDATE_BYTES {
            return Err(AppError::Net("Update executable exceeds 32 MiB limit".into()));
        }
        let total_size = bytes.len() as u32;
        let hash = sha256_hex(&bytes);
        let target_build_id = crate::config::build_id_from_bytes(&bytes);
        let version = crate::config::APP_VERSION.to_string();
        let transcript = build_update_signing_transcript(&version, total_size, &hash);
        let sig = self.server_identity.sign(&transcript).to_vec();
        let update_id = crate::config::new_uuid_v4();
        let started_mono = monotonic_ms();

        let targets: Vec<(String, Sender<WireMessage>)> = {
            let mut st = self.state.lock();
            st.last_push_exe_path = Some(exe_path.to_path_buf());
            let list: Vec<(String, Sender<WireMessage>)> = st
                .tx_map
                .iter()
                .filter(|(id, _)| target_tid.as_deref().map(|t| t == id.as_str()).unwrap_or(true))
                .map(|(id, tx)| (id.clone(), tx.clone()))
                .collect();
            for (id, _) in &list {
                if let Some(rt) = st.stations.get_mut(id) {
                    rt.update_status = Some("Sending 0%".into());
                    rt.update_target_version = Some(version.clone());
                    rt.update_target_build_id = Some(target_build_id.clone());
                    rt.update_started_mono_ms = Some(started_mono);
                    rt.update_failed = false;
                }
            }
            if !list.is_empty() {
                st.log(
                    format!(
                        "Pushing update v{version} [{}] ({:.2} MB) to {} client(s)...",
                        target_build_id,
                        bytes.len() as f64 / 1_048_576.0,
                        list.len()
                    ),
                    false,
                );
            }
            list
        };

        let count = targets.len();
        if count == 0 {
            return Ok(0);
        }

        let payload = Arc::new(bytes);
        for (tid, tx) in targets {
            let data = payload.clone();
            let uid = update_id.clone();
            let ver = version.clone();
            let h = hash.clone();
            let s = sig.clone();
            let st_arc = self.state.clone();
            let _ = thread::Builder::new()
                .name("lancafe-push-upd".into())
                .spawn(move || {
                    if tx
                        .send(WireMessage::UpdateOffer {
                            update_id: uid.clone(),
                            version: ver,
                            total_size,
                            sha256_hex: h,
                            server_sig: s,
                        })
                        .is_err()
                    {
                        return;
                    }
                    let mut offset: usize = 0;
                    for chunk in data.chunks(UPDATE_CHUNK_SIZE) {
                        if tx
                            .send(WireMessage::UpdateChunk {
                                update_id: uid.clone(),
                                offset: offset as u32,
                                data: chunk.to_vec(),
                            })
                            .is_err()
                        {
                            return;
                        }
                        offset += chunk.len();
                        let pct = ((offset as u64 * 100) / data.len() as u64).min(99) as u8;
                        if let Some(rt) = st_arc.lock().stations.get_mut(&tid) {
                            rt.update_status = Some(format!("Sending {pct}%"));
                        }
                    }
                    let _ = tx.send(WireMessage::UpdateComplete { update_id: uid });
                });
        }
        Ok(count)
    }

    pub fn set_maintenance(&self, terminal_id: &str, enabled: bool) {
        let mut st = self.state.lock();
        if let Some(rt) = st.stations.get_mut(terminal_id) {
            rt.in_maintenance = enabled;
            let name = rt.display_name.clone();
            st.send_to(terminal_id, WireMessage::MaintenanceSet { enabled });
            st.log(format!("{name}: Maintenance mode {}", if enabled { "ON" } else { "OFF (re-locked)" }), false);
        }
    }

    pub fn send_chat(&self, terminal_id: &str, body: &str) {
        let trimmed = body.trim();
        if trimmed.is_empty() {
            return;
        }
        let (db, sender) = {
            let st = self.state.lock();
            (st.db.clone(), st.active_cashier_name.clone())
        };
        let _ = db.insert_chat(terminal_id, "server", &sender, trimmed);
        let mut st = self.state.lock();
        st.send_to(
            terminal_id,
            WireMessage::ChatMsg {
                sender: format!("Cashier ({sender})"),
                body: trimmed.to_string(),
                sent_utc_ms: now_utc_ms(),
            },
        );
        let name = st.stations.get(terminal_id).map(|r| r.display_name.clone()).unwrap_or_default();
        st.log(format!("Chat → {name}: {trimmed}"), false);
    }

    pub fn send_power_cmd(&self, terminal_id: &str, action: PowerAction) {
        let mut st = self.state.lock();
        let name = st.stations.get(terminal_id).map(|r| r.display_name.clone()).unwrap_or_default();
        st.send_to(terminal_id, WireMessage::PowerCmd(action));
        st.log(format!("{name}: Sent power command {:?}", action), false);
    }

    pub fn wake_station(&self, terminal_id: &str) -> AppResult<()> {
        let mac = {
            let st = self.state.lock();
            st.stations
                .get(terminal_id)
                .map(|r| r.mac_address.clone())
                .ok_or_else(|| AppError::Net("Station not found".into()))?
        };
        send_wol_magic_packet(&mac)?;
        self.state.lock().log(format!("Sent Wake-on-LAN packet to {mac}"), false);
        Ok(())
    }

    pub fn bulk_shutdown_idle(&self) -> usize {
        let ids: Vec<String> = {
            let st = self.state.lock();
            st.stations
                .values()
                .filter(|r| r.state() == StationState::Idle && r.connected)
                .map(|r| r.id.clone())
                .collect()
        };
        let count = ids.len();
        for id in ids {
            self.send_power_cmd(&id, PowerAction::Shutdown);
        }
        count
    }

    pub fn broadcast_policies(&self) {
        let st = self.state.lock();
        let payload = st.build_policy_payload();
        let ext = st.build_policy_ext_v14();
        let bl = st.db.list_blocked_apps();
        for (tid, tx) in &st.tx_map {
            let _ = tx.send(WireMessage::PolicyUpdate(payload.clone()));
            if st.v14_peers.contains(tid) {
                let _ = tx.send(ext.clone());
            }
            if st.v18_peers.contains(tid) {
                let _ = tx.send(WireMessage::AppBlacklistSync {
                    blocked_exes: bl.clone(),
                });
            }
        }
    }

    pub fn broadcast_blacklist(&self) {
        let st = self.state.lock();
        let bl = st.db.list_blocked_apps();
        for (tid, tx) in &st.tx_map {
            if st.v18_peers.contains(tid) {
                let _ = tx.send(WireMessage::AppBlacklistSync {
                    blocked_exes: bl.clone(),
                });
            }
        }
    }

    pub fn request_process_list(&self, terminal_id: &str) {
        let st = self.state.lock();
        if st.v18_peers.contains(terminal_id) {
            st.send_to(terminal_id, WireMessage::ProcessListGet);
        }
    }

    pub fn kill_remote_process(&self, terminal_id: &str, pid: u32, force: bool) {
        let st = self.state.lock();
        if st.v18_peers.contains(terminal_id) {
            st.send_to(terminal_id, WireMessage::KillProcessCmd { pid, force });
        }
    }

    pub fn request_system_specs(&self, terminal_id: &str) {
        let st = self.state.lock();
        if st.v18_peers.contains(terminal_id) {
            st.send_to(terminal_id, WireMessage::SystemSpecsGet);
        }
    }

    pub fn accept_hardware_baseline(&self, terminal_id: &str) -> AppResult<()> {
        let (db, specs_opt, name) = {
            let mut st = self.state.lock();
            let db = st.db.clone();
            let (sp, name) = if let Some(rt) = st.stations.get_mut(terminal_id) {
                rt.hardware_tamper_alert = None;
                (rt.system_specs.clone(), rt.display_name.clone())
            } else {
                (None, terminal_id.to_string())
            };
            (db, sp, name)
        };
        if let Some(specs) = specs_opt {
            db.save_hardware_baseline(terminal_id, &specs)?;
            self.state
                .lock()
                .log(format!("{name}: Accepted new hardware baseline"), false);
        }
        Ok(())
    }

    pub fn launch_app_on_stations(
        &self,
        terminal_ids: &[String],
        exe_path: &str,
        args: &str,
    ) -> usize {
        let mut st = self.state.lock();
        let mut sent = 0usize;
        for tid in terminal_ids {
            if st.v18_peers.contains(tid) {
                st.send_to(
                    tid,
                    WireMessage::LaunchAppCmd {
                        exe_path: exe_path.trim().to_string(),
                        args: args.trim().to_string(),
                    },
                );
                sent += 1;
            }
        }
        if sent > 0 {
            st.log(
                format!("Remote launch sent to {sent} PC(s): {}", exe_path.trim()),
                false,
            );
        }
        sent
    }

    pub fn list_stations_snapshot(&self) -> Vec<StationRuntime> {
        let st = self.state.lock();
        let mut list: Vec<StationRuntime> = st.stations.values().cloned().collect();
        list.sort_by(|a, b| a.display_name.cmp(&b.display_name));
        list
    }

    /// Synchronizes on-demand Client screen capture subscriptions.
    /// Any station removed from `desired` immediately receives `enable: false` and has its cached frame dropped.
    pub fn update_live_streams(&self, desired: &HashMap<String, StreamTargetSpec>, renew_leases: bool) {
        let mut st = self.state.lock();
        let to_stop: Vec<String> = st
            .active_streams
            .keys()
            .filter(|id| !desired.contains_key(*id))
            .cloned()
            .collect();
        for tid in to_stop {
            st.active_streams.remove(&tid);
            st.live_frames.remove(&tid);
            st.send_to(
                &tid,
                WireMessage::ScreenStreamControl {
                    enable: false,
                    max_width: 0,
                    max_height: 0,
                    fps_x10: 0,
                    jpeg_quality: 0,
                    lease_ms: 0,
                },
            );
        }

        for (tid, spec) in desired {
            let prev = st.active_streams.get(tid).copied();
            if prev != Some(*spec) || renew_leases {
                st.active_streams.insert(tid.clone(), *spec);
                st.send_to(
                    tid,
                    WireMessage::ScreenStreamControl {
                        enable: true,
                        max_width: spec.max_width,
                        max_height: spec.max_height,
                        fps_x10: spec.fps_x10,
                        jpeg_quality: spec.jpeg_quality,
                        lease_ms: 4500,
                    },
                );
            }
        }
    }
}

fn run_server_tick(state: &Arc<Mutex<ServerState>>, do_checkpoint: bool) {
    let mut all_events = Vec::new();
    let mut offline_detected = Vec::new();
    let mut timed_out_updates = Vec::new();
    let now = now_utc_ms();
    let now_mono = monotonic_ms();

    let db = state.lock().db.clone();

    {
        let mut st = state.lock();
        for rt in st.stations.values_mut() {
            if rt.connected && now - rt.last_seen_utc_ms > 10_000 {
                rt.connected = false;
                offline_detected.push(rt.display_name.clone());
            }
            // Enforce 60s push-update timeout so stalled Sending/Restarting states never hang forever
            if let Some(started) = rt.update_started_mono_ms {
                let is_queued = rt
                    .update_status
                    .as_deref()
                    .map(|u| u.starts_with("Queued"))
                    .unwrap_or(false);
                if !is_queued && now_mono.saturating_sub(started) >= UPDATE_TIMEOUT_MS {
                    rt.update_started_mono_ms = None;
                    rt.update_failed = true;
                    rt.update_status = Some("Failed: Timeout".into());
                    timed_out_updates.push(rt.display_name.clone());
                }
            }
            all_events.extend(tick_station_one_second(rt));
        }
        for name in offline_detected {
            st.log(format!("{name}: Offline (heartbeat timeout)"), true);
        }
        for name in timed_out_updates {
            st.log(format!("{name}: Push update timed out after 60s — click Retry"), true);
        }
        for ev in &all_events {
            match ev {
                TickEvent::Warn5Min { terminal_id, .. } => {
                    st.send_to(terminal_id, WireMessage::LowTimeWarning { remaining_seconds: 300 });
                }
                TickEvent::Warn1Min { terminal_id, .. } => {
                    st.send_to(terminal_id, WireMessage::LowTimeWarning { remaining_seconds: 60 });
                }
                TickEvent::Expired { .. } => {}
            }
        }
    }

    // Handle expirations outside lock
    for ev in all_events {
        if let TickEvent::Expired {
            terminal_id,
            session_id,
            mode,
            user_id,
            elapsed_s,
            rate_s,
        } = ev
        {
            let name = {
                let mut st = state.lock();
                let name_opt = if let Some(rt) = st.stations.get_mut(&terminal_id) {
                    rt.mark_idle_now();
                    Some(rt.display_name.clone())
                } else {
                    None
                };
                if let Some(n) = name_opt {
                    st.send_to(
                        &terminal_id,
                        WireMessage::SessionStop {
                            session_id: session_id.clone(),
                            reason: StopReason::ZeroTime,
                        },
                    );
                    n
                } else {
                    terminal_id.clone()
                }
            };
            if mode == "member" {
                if let Some(uid) = user_id {
                    let deduct = member_accrued_deduction_centavos(elapsed_s, rate_s);
                    let _ = db.deduct_member_session(&session_id, uid, elapsed_s, deduct, "Member balance depleted");
                } else {
                    let _ = db.set_session_state(&session_id, "completed", elapsed_s, 0);
                }
            } else {
                let _ = db.set_session_state(&session_id, "completed", elapsed_s, 0);
            }
            state.lock().log(format!("{name}: Time expired — locked & cleaned up"), true);
        }
    }

    if do_checkpoint {
        let snapshots: Vec<(String, i64, i64, String)> = {
            let st = state.lock();
            st.stations
                .values()
                .filter_map(|rt| {
                    rt.session.as_ref().map(|s| {
                        let st_name = if s.paused { "paused" } else { "active" }.to_string();
                        (s.id.clone(), s.elapsed_seconds, s.current_due_centavos(), st_name)
                    })
                })
                .collect()
        };
        let _ = db.checkpoint_sessions_batch(&snapshots);
    }
}

fn handle_client_connection(
    mut stream: TcpStream,
    peer_ip: String,
    state: Arc<Mutex<ServerState>>,
    server_id: Arc<IdentityKey>,
    stop: Arc<AtomicBool>,
) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    // Enable low-latency TCP keepalive for rapid dead-socket cleanup on Sign-Out/Sign-In
    {
        let keepalive = socket2::TcpKeepalive::new()
            .with_time(Duration::from_secs(5))
            .with_interval(Duration::from_secs(2));
        let _ = socket2::SockRef::from(&stream).set_tcp_keepalive(&keepalive);
    }

    // 1. Read ClientHello
    let Ok(hello_bytes) = read_plain_frame(&mut stream) else { return };
    let Ok(hello) = bincode::deserialize::<ClientHello>(&hello_bytes) else { return };
    if hello.proto_ver != PROTO_VERSION {
        return;
    }

    // 2. X25519 + Ed25519 mutual authentication
    let Ok(dh) = EphemeralDh::new() else { return };
    let server_x_pub = dh.pub_bytes;
    let server_ed_pub = server_id.public_key_bytes();
    let transcript = build_handshake_transcript(&hello.client_ed_pub, &server_ed_pub, &hello.client_x_pub, &server_x_pub);
    let server_sig = server_id.sign(&transcript).to_vec();

    let (db, cafe_name, auto_approve) = {
        let st = state.lock();
        let p = st.db.load_global_policies();
        (st.db.clone(), p.cafe_name, p.auto_approve_clients)
    };
    let pubkey_hex = hex::encode(hello.client_ed_pub);
    let stable_id = if hello.hardware_id.trim().is_empty() {
        hello.terminal_id.as_str()
    } else {
        hello.hardware_id.as_str()
    };
    let Ok(term_rec) = db.upsert_terminal_tofu(
        stable_id,
        &hello.display_name,
        &hello.mac_address,
        &pubkey_hex,
        &peer_ip,
        hello.os_build as i64,
        &hello.client_version,
        auto_approve,
    ) else {
        let _ = db.log_audit(None, Some(stable_id), "TOFU_PUBKEY_MISMATCH", &serde_json::json!({ "ip": peer_ip }).to_string());
        return;
    };

    let welcome = ServerWelcome {
        proto_ver: PROTO_VERSION,
        server_ed_pub,
        server_x_pub,
        server_sig,
        terminal_id: term_rec.id.clone(),
        assigned_name: term_rec.display_name.clone(),
        approved: term_rec.approved,
        cafe_name,
        server_utc_ms: now_utc_ms(),
    };
    let Ok(w_bytes) = bincode::serialize(&welcome) else { return };
    if write_plain_frame(&mut stream, &w_bytes).is_err() {
        return;
    }

    let Ok(proof_bytes) = read_plain_frame(&mut stream) else { return };
    let Ok(proof) = bincode::deserialize::<ClientAuthProof>(&proof_bytes) else { return };
    if !verify_ed25519(&hello.client_ed_pub, &transcript, &proof.client_sig) {
        let _ = db.log_audit(None, Some(&term_rec.id), "HANDSHAKE_SIG_FAIL", "{}");
        return;
    }

    let Ok(mut rx_cipher) = dh.derive_keys(&hello.client_x_pub, true) else { return };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));

    let (tx, rx) = unbounded::<WireMessage>();
    let tid = term_rec.id.clone();

    let my_epoch = {
        let mut st = state.lock();
        let epoch = {
            let e = st.conn_epochs.entry(tid.clone()).or_insert(0);
            *e += 1;
            *e
        };
        let name = {
            let entry = st.stations.entry(tid.clone()).or_insert_with(|| StationRuntime {
                id: tid.clone(),
                display_name: term_rec.display_name.clone(),
                mac_address: term_rec.mac_address.clone(),
                last_ip: peer_ip.clone(),
                os_build: hello.os_build as i64,
                approved: term_rec.approved,
                connected: true,
                in_maintenance: false,
                last_seen_utc_ms: now_utc_ms(),
                idle_since_utc_ms: now_utc_ms(),
                ram_mb: 0,
                unread_chat: 0,
                client_version: hello.client_version.clone(),
                client_build_id: String::new(),
                update_status: None,
                update_target_version: None,
                update_target_build_id: None,
                update_started_mono_ms: None,
                update_failed: false,
                session: None,
                idle_shutdown_sent: false,
                net_config: None,
                discovered_apps: Vec::new(),
                system_specs: None,
                hardware_tamper_alert: None,
                process_list: Vec::new(),
                process_list_utc_ms: 0,
            });
            entry.display_name = term_rec.display_name.clone();
            entry.mac_address = term_rec.mac_address.clone();
            entry.connected = true;
            entry.last_ip = peer_ip.clone();
            entry.os_build = hello.os_build as i64;
            entry.client_version = hello.client_version.clone();
            entry.last_seen_utc_ms = now_utc_ms();
            entry.approved = term_rec.approved;
            // Reconcile pending update flags immediately on Client reconnect (auto OR manual restart!)
            if entry.update_status.is_some() {
                let target_ver_matches = entry
                    .update_target_version
                    .as_deref()
                    .map(|tv| tv == hello.client_version)
                    .unwrap_or(false)
                    || hello.client_version == crate::config::APP_VERSION;
                let was_restarting_or_sending = entry
                    .update_status
                    .as_deref()
                    .map(|u| {
                        u.starts_with("Restarting")
                            || u.starts_with("Sending")
                            || u.starts_with("Downloading")
                    })
                    .unwrap_or(false);
                if target_ver_matches || was_restarting_or_sending {
                    entry.update_status = None;
                    entry.update_target_version = None;
                    entry.update_target_build_id = None;
                    entry.update_started_mono_ms = None;
                    entry.update_failed = false;
                }
            }
            entry.display_name.clone()
        };
        let supports_v14 = !hello.client_version.is_empty()
            && !hello.client_version.starts_with("1.0")
            && !hello.client_version.starts_with("1.1")
            && !hello.client_version.starts_with("1.2")
            && !hello.client_version.starts_with("1.3");
        if supports_v14 {
            st.v14_peers.insert(tid.clone());
        } else {
            st.v14_peers.remove(&tid);
        }
        let supports_v18 = {
            let parts: Vec<u32> = hello
                .client_version
                .split('.')
                .take(2)
                .filter_map(|s| s.split('-').next()?.parse().ok())
                .collect();
            parts.len() >= 2 && (parts[0] > 1 || (parts[0] == 1 && parts[1] >= 8))
        };
        if supports_v18 {
            st.v18_peers.insert(tid.clone());
        } else {
            st.v18_peers.remove(&tid);
        }
        let policy = st.build_policy_payload();
        let ext_v14 = st.build_policy_ext_v14();
        let bl = st.db.list_blocked_apps();
        st.tx_map.insert(tid.clone(), tx.clone());
        let _ = tx.send(WireMessage::PolicyUpdate(policy));
        if supports_v14 {
            let _ = tx.send(ext_v14);
        }
        if supports_v18 {
            let _ = tx.send(WireMessage::AppBlacklistSync { blocked_exes: bl });
        }
        st.log(format!("{name}: Connected ({peer_ip}, epoch {epoch})"), false);
        epoch
    };

    while !stop.load(Ordering::Relaxed) {
        // Exit early if a newer connection epoch replaced this socket
        if state.lock().conn_epochs.get(&tid) != Some(&my_epoch) {
            return;
        }

        // Flush outgoing queue
        while let Ok(out_msg) = rx.try_recv() {
            if rx_cipher.send_msg(&mut stream, &out_msg).is_err() {
                break;
            }
        }

        // Read incoming encrypted frame (timeout every 200ms so outgoing queue stays responsive)
        match rx_cipher.recv_msg(&mut stream) {
            Ok(msg) => {
                process_client_message(&tid, msg, &state, &tx);
            }
            Err(AppError::Io(ref e))
                if e.kind() == std::io::ErrorKind::TimedOut
                    || e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(AppError::Auth(ref reason)) => {
                let _ = db.log_audit(None, Some(&tid), "SECURITY_FRAME_DROP", &serde_json::json!({ "reason": reason }).to_string());
                state.lock().log(format!("{tid}: Dropped spoofed/replayed frame ({reason})"), true);
                break;
            }
            Err(_) => break,
        }
    }

    let mut st = state.lock();
    // Only mark offline if no newer socket has already rebound this hardware ID
    if st.conn_epochs.get(&tid) == Some(&my_epoch) {
        st.tx_map.remove(&tid);
        st.v14_peers.remove(&tid);
        st.v18_peers.remove(&tid);
        st.active_streams.remove(&tid);
        st.live_frames.remove(&tid);
        if let Some(rt) = st.stations.get_mut(&tid) {
            rt.connected = false;
            let n = rt.display_name.clone();
            st.log(format!("{n}: Disconnected"), true);
        }
    }
}

fn process_client_message(
    tid: &str,
    msg: WireMessage,
    state: &Arc<Mutex<ServerState>>,
    tx: &Sender<WireMessage>,
) {
    match msg {
        WireMessage::ClientReconcile(report_opt) => {
            reconcile_client_session(tid, report_opt, state, tx);
        }
        WireMessage::Heartbeat { ram_mb, is_locked: _, in_maintenance } => {
            let mut st = state.lock();
            if let Some(rt) = st.stations.get_mut(tid) {
                rt.connected = true;
                rt.last_seen_utc_ms = now_utc_ms();
                rt.ram_mb = ram_mb;
                rt.in_maintenance = in_maintenance;
            }
            let _ = tx.send(WireMessage::Pong { server_utc_ms: now_utc_ms() });
        }
        WireMessage::MemberLoginRequest { username, password } => {
            let db = state.lock().db.clone();
            let result = db.verify_user_login(&username, &password, Some("member"));
            let tariff = db.default_tariff().ok();
            let rate = tariff.as_ref().map(|t| t.seconds_per_peso).unwrap_or(360);
            let min_open = tariff.as_ref().map(|t| t.min_open_pesos).unwrap_or(1);
            match result {
                Ok(Some(user)) => {
                    let max_sec = member_max_playable_seconds(user.balance_centavos, rate);
                    if max_sec < rate {
                        let _ = tx.send(WireMessage::MemberLoginResponse {
                            ok: false,
                            message: "Insufficient balance (min ₱1 required)".into(),
                            balance_centavos: user.balance_centavos,
                        });
                        return;
                    }
                    if let Ok(rec) = db.create_session_with_ledger(
                        tid,
                        Some(user.id),
                        tariff.as_ref().map(|t| t.id),
                        None,
                        "member",
                        rate,
                        max_sec,
                        0,
                        &user.username,
                        None,
                        None,
                        "Member self-login",
                    ) {
                        let mut st = state.lock();
                        if let Some(rt) = st.stations.get_mut(tid) {
                            let name = rt.display_name.clone();
                            rt.in_maintenance = false;
                            rt.session = Some(ActiveSessionView {
                                id: rec.id.clone(),
                                mode: "member".to_string(),
                                user_id: Some(user.id),
                                tariff_id: tariff.as_ref().map(|t| t.id),
                                rate_seconds_per_peso: rate,
                                min_open_pesos: min_open,
                                allocated_seconds: max_sec,
                                elapsed_seconds: 0,
                                billed_centavos: 0,
                                display_label: user.username.clone(),
                                started_utc_ms: rec.started_utc_ms,
                                paused: false,
                                warned_5m: false,
                                warned_1m: false,
                                recovered_from_crash: false,
                            });
                            st.log(format!("{name}: Member '{}' logged in (₱{})", user.username, user.balance_centavos / 100), false);
                        }
                        let _ = tx.send(WireMessage::MemberLoginResponse {
                            ok: true,
                            message: "Welcome!".into(),
                            balance_centavos: user.balance_centavos,
                        });
                        let _ = tx.send(WireMessage::SessionStart {
                            session_id: rec.id,
                            mode: "member".to_string(),
                            display_user: user.username,
                            allocated_seconds: max_sec,
                            rate_seconds_per_peso: rate,
                            min_open_pesos: min_open,
                            server_utc_ms: now_utc_ms(),
                        });
                    }
                }
                _ => {
                    let _ = tx.send(WireMessage::MemberLoginResponse {
                        ok: false,
                        message: "Invalid member username or password".into(),
                        balance_centavos: 0,
                    });
                }
            }
        }
        WireMessage::RedeemVoucherRequest { code } => {
            handle_code_redemption(tid, &code, None, state, tx, false);
        }
        WireMessage::RedeemCodeRequest { code, session_id } => {
            handle_code_redemption(tid, &code, session_id.as_deref(), state, tx, true);
        }
        WireMessage::ClientMaintenanceSync { in_maintenance } => {
            let mut st = state.lock();
            if let Some(rt) = st.stations.get_mut(tid) {
                if rt.in_maintenance != in_maintenance {
                    rt.in_maintenance = in_maintenance;
                    let n = rt.display_name.clone();
                    st.log(
                        format!(
                            "{n}: Local Maintenance Mode {}",
                            if in_maintenance { "ON" } else { "OFF (re-locked)" }
                        ),
                        true,
                    );
                }
            }
        }
        WireMessage::MemberLogoutRequest { session_id } => {
            let (db, info) = {
                let mut st = state.lock();
                let res = st.stations.get_mut(tid).and_then(|rt| {
                    if rt.session.as_ref().map(|s| s.id == session_id && s.mode == "member").unwrap_or(false) {
                        let s = rt.session.take()?;
                        let name = rt.display_name.clone();
                        rt.mark_idle_now();
                        Some((s, name))
                    } else {
                        None
                    }
                });
                (st.db.clone(), res)
            };
            if let Some((sess, name)) = info {
                if let Some(uid) = sess.user_id {
                    let deduct = member_accrued_deduction_centavos(sess.elapsed_seconds, sess.rate_seconds_per_peso);
                    let _ = db.deduct_member_session(&sess.id, uid, sess.elapsed_seconds, deduct, "Member self-logout");
                }
                let _ = tx.send(WireMessage::SessionStop {
                    session_id: sess.id,
                    reason: StopReason::MemberLogout,
                });
                state.lock().log(format!("{name}: Member '{}' logged out", sess.display_label), false);
            }
        }
        WireMessage::GuestEndRequest { session_id } => {
            let (db, allowed, info) = {
                let mut st = state.lock();
                let allowed = st.db.load_global_policies().allow_guest_self_end;
                let res = if allowed {
                    st.stations.get_mut(tid).and_then(|rt| {
                        if rt.session.as_ref().map(|s| s.id == session_id).unwrap_or(false) {
                            let s = rt.session.take()?;
                            let name = rt.display_name.clone();
                            rt.mark_idle_now();
                            Some((s, name))
                        } else {
                            None
                        }
                    })
                } else {
                    None
                };
                (st.db.clone(), allowed, res)
            };
            if allowed {
                if let Some((sess, name)) = info {
                    if sess.mode == "open_time" {
                        let min_open = sess.min_open_pesos;
                        let amt = open_time_session_billable_centavos(sess.elapsed_seconds, sess.rate_seconds_per_peso, min_open);
                        let _ = db.set_session_state(&sess.id, "checkout_pending", sess.elapsed_seconds, amt);
                        let grace = db.load_global_policies().cancel_grace_seconds;
                        let mut st = state.lock();
                        if !st.pending_checkouts.iter().any(|p| p.session_id == sess.id) {
                            st.pending_checkouts.push(PendingCheckout {
                                terminal_id: tid.to_string(),
                                terminal_name: name.clone(),
                                session_id: sess.id.clone(),
                                elapsed_seconds: sess.elapsed_seconds,
                                rate_seconds_per_peso: sess.rate_seconds_per_peso,
                                min_open_pesos: min_open,
                                amount_centavos: amt,
                                can_void_grace: can_void_in_cancel_grace(sess.elapsed_seconds, grace),
                                from_client_self_end: true,
                            });
                            st.unpaid_alert_seq = st.unpaid_alert_seq.wrapping_add(1);
                        }
                        st.log(
                            format!("{name}: Customer ended Open Time — UNPAID TOTAL DUE ₱{}", amt / 100),
                            true,
                        );
                    } else {
                        let _ = db.set_session_state(&sess.id, "completed", sess.elapsed_seconds, sess.billed_centavos);
                        state.lock().log(format!("{name}: Guest ended session"), true);
                    }
                    let _ = tx.send(WireMessage::SessionStop {
                        session_id: sess.id,
                        reason: StopReason::GuestEnd,
                    });
                }
            }
        }
        WireMessage::AdminUnlockRequest { password } => {
            let db = state.lock().db.clone();
            let ok = db.verify_any_admin_password(&password);
            if ok {
                let mut st = state.lock();
                if let Some(rt) = st.stations.get_mut(tid) {
                    rt.in_maintenance = true;
                    let n = rt.display_name.clone();
                    st.log(format!("{n}: Unlocked into Admin Maintenance Mode"), true);
                }
                let _ = db.log_audit(None, Some(tid), "MAINTENANCE_ENTER", "{}");
            }
            let _ = tx.send(WireMessage::AdminUnlockResponse {
                ok,
                message: if ok { "Maintenance Mode enabled".into() } else { "Invalid admin password".into() },
            });
        }
        WireMessage::ChatMsg { sender, body, .. } => {
            let db = state.lock().db.clone();
            let _ = db.insert_chat(tid, "client", &sender, &body);
            let mut st = state.lock();
            if let Some(rt) = st.stations.get_mut(tid) {
                rt.unread_chat += 1;
                let n = rt.display_name.clone();
                st.log(format!("Chat ← {n}: {body}"), true);
            }
        }
        WireMessage::UpdateStatus {
            version,
            state: upd_state,
            progress_pct,
            message,
        } => {
            let mut st = state.lock();
            if let Some(rt) = st.stations.get_mut(tid) {
                let name = rt.display_name.clone();
                if upd_state == "applied" || upd_state == "up_to_date" || upd_state == "succeeded" {
                    rt.client_version = version;
                    rt.update_status = None;
                    rt.update_target_version = None;
                    rt.update_target_build_id = None;
                    rt.update_started_mono_ms = None;
                    rt.update_failed = false;
                    st.log(format!("{name}: Update succeeded — {message}"), false);
                } else {
                    if upd_state == "queued" {
                        // Queued until paid session ends: suspend timeout clock until applying starts
                        rt.update_started_mono_ms = None;
                        rt.update_failed = false;
                    } else if upd_state == "applying" {
                        rt.update_started_mono_ms = Some(monotonic_ms());
                        rt.update_failed = false;
                    } else if upd_state == "error" || upd_state == "failed" {
                        rt.update_started_mono_ms = None;
                        rt.update_failed = true;
                    }
                    rt.update_status = Some(match upd_state.as_str() {
                        "queued" => "Queued (after session)".into(),
                        "applying" => "Restarting...".into(),
                        "downloading" => format!("Downloading {progress_pct}%"),
                        "error" | "failed" => format!("Failed: {message}"),
                        _ => message.clone(),
                    });
                    if upd_state == "queued" || upd_state == "applying" || upd_state == "error" || upd_state == "failed" {
                        st.log(
                            format!("{name}: Update [{upd_state}] — {message}"),
                            upd_state == "error" || upd_state == "failed",
                        );
                    }
                }
            }
        }
        WireMessage::ClientBuildReport {
            version,
            build_id,
            update_state,
            error_code,
        } => {
            let mut st = state.lock();
            if let Some(rt) = st.stations.get_mut(tid) {
                let name = rt.display_name.clone();
                rt.client_version = version.clone();
                rt.client_build_id = build_id.clone();
                match update_state.as_str() {
                    "succeeded" => {
                        rt.update_status = None;
                        rt.update_target_version = None;
                        rt.update_target_build_id = None;
                        rt.update_started_mono_ms = None;
                        rt.update_failed = false;
                        st.log(format!("{name}: Update succeeded (v{version} [{build_id}])"), false);
                    }
                    "failed" => {
                        let code = error_code.unwrap_or_else(|| "UNKNOWN".into());
                        rt.update_status = Some(format!("Failed: {code}"));
                        rt.update_started_mono_ms = None;
                        rt.update_failed = true;
                        st.log(format!("{name}: Update failed ({code}) — still v{version}"), true);
                    }
                    _ => {
                        let matched_target = rt
                            .update_target_build_id
                            .as_deref()
                            .map(|tb| tb.eq_ignore_ascii_case(&build_id))
                            .unwrap_or(false)
                            || rt
                                .update_target_version
                                .as_deref()
                                .map(|tv| tv == version)
                                .unwrap_or(false);
                        if matched_target || rt.update_status.as_deref() == Some("Restarting...") {
                            rt.update_status = None;
                            rt.update_target_version = None;
                            rt.update_target_build_id = None;
                            rt.update_started_mono_ms = None;
                            rt.update_failed = false;
                        }
                    }
                }
            }
        }
        WireMessage::NetworkConfigReport(net_cfg) => {
            let mut st = state.lock();
            if let Some(rt) = st.stations.get_mut(tid) {
                rt.net_config = Some(net_cfg);
            }
        }
        WireMessage::NetworkConfigResult {
            ok,
            message,
            active_config,
        } => {
            let mut st = state.lock();
            if let Some(rt) = st.stations.get_mut(tid) {
                let name = rt.display_name.clone();
                rt.net_config = Some(active_config);
                st.log(format!("{name}: Network config — {message}"), !ok);
            }
        }
        WireMessage::ClientAppsReport { apps } => {
            let mut st = state.lock();
            if let Some(rt) = st.stations.get_mut(tid) {
                rt.discovered_apps = apps;
            }
        }
        WireMessage::ProcessListReport(procs) => {
            let mut st = state.lock();
            if let Some(rt) = st.stations.get_mut(tid) {
                rt.process_list = procs;
                rt.process_list_utc_ms = now_utc_ms();
            }
        }
        WireMessage::KillProcessResult { ok, pid, message } => {
            let mut st = state.lock();
            let n = st
                .stations
                .get(tid)
                .map(|r| r.display_name.clone())
                .unwrap_or_else(|| tid.to_string());
            st.log(format!("{n}: Task Manager (PID {pid}) — {message}"), !ok);
        }
        WireMessage::SystemSpecsReport(specs) => {
            let db = state.lock().db.clone();
            let baseline = db.load_hardware_baseline(tid);
            let tamper = if let Some(ref base) = baseline {
                crate::service::sys_inspect::detect_hardware_tamper(base, &specs)
            } else {
                let _ = db.save_hardware_baseline(tid, &specs);
                None
            };
            let mut st = state.lock();
            let mut alert_log = None;
            if let Some(rt) = st.stations.get_mut(tid) {
                rt.system_specs = Some(specs);
                rt.hardware_tamper_alert = tamper.clone();
                if let Some(ref tmsg) = tamper {
                    alert_log = Some(format!("▲ HARDWARE CHANGED on {}: {tmsg}", rt.display_name));
                }
            }
            if let Some(msg) = alert_log {
                st.log(msg.clone(), true);
                drop(st);
                let _ = db.log_audit(
                    None,
                    Some(tid),
                    "HARDWARE_TAMPER_ALERT",
                    &serde_json::json!({ "alert": msg }).to_string(),
                );
            }
        }
        WireMessage::ScreenFrame {
            width,
            height,
            jpeg_bytes,
            captured_utc_ms,
        } => {
            let mut st = state.lock();
            if st.active_streams.contains_key(tid) && !jpeg_bytes.is_empty() && jpeg_bytes.len() <= 900_000 {
                st.next_frame_seq = st.next_frame_seq.wrapping_add(1).max(1);
                let seq = st.next_frame_seq;
                st.live_frames.insert(
                    tid.to_string(),
                    LiveFrameEntry {
                        width,
                        height,
                        jpeg_bytes: Arc::new(jpeg_bytes),
                        captured_utc_ms,
                        seq,
                    },
                );
            }
        }
        _ => {}
    }
}

fn reconcile_client_session(
    tid: &str,
    report_opt: Option<ClientSessionReport>,
    state: &Arc<Mutex<ServerState>>,
    tx: &Sender<WireMessage>,
) {
    let Some(report) = report_opt else {
        // Client has no active offline session — send authoritative Server state
        let st = state.lock();
        if let Some(rt) = st.stations.get(tid) {
            let sync = st.build_session_sync(rt);
            let _ = tx.send(sync);
        }
        return;
    };

    let (db, server_has_session) = {
        let st = state.lock();
        let has = st
            .stations
            .get(tid)
            .and_then(|r| r.session.as_ref())
            .map(|s| s.id == report.session_id)
            .unwrap_or(false);
        (st.db.clone(), has)
    };

    if report.completed_offline {
        // Client finished Prepaid/Member/Open Time while Server was offline -> finalize cleanly (ZERO unpaid escape!)
        let mut st = state.lock();
        let mut name_opt = None;
        let mut saved_elapsed = report.elapsed_seconds;
        if let Some(rt) = st.stations.get_mut(tid) {
            if let Some(existing) = rt.session.as_ref().filter(|s| s.id == report.session_id) {
                saved_elapsed = saved_elapsed.max(existing.elapsed_seconds);
            }
            if rt.session.as_ref().map(|s| s.id == report.session_id).unwrap_or(false) {
                rt.mark_idle_now();
            }
            name_opt = Some(rt.display_name.clone());
        }
        let pc_name = name_opt.clone().unwrap_or_else(|| tid.to_string());
        if report.mode == "open_time" {
            let amt = open_time_session_billable_centavos(
                saved_elapsed,
                report.rate_seconds_per_peso,
                report.min_open_pesos,
            );
            let grace = db.load_global_policies().cancel_grace_seconds;
            if !st.pending_checkouts.iter().any(|p| p.session_id == report.session_id) {
                st.pending_checkouts.push(PendingCheckout {
                    terminal_id: tid.to_string(),
                    terminal_name: pc_name.clone(),
                    session_id: report.session_id.clone(),
                    elapsed_seconds: saved_elapsed,
                    rate_seconds_per_peso: report.rate_seconds_per_peso,
                    min_open_pesos: report.min_open_pesos,
                    amount_centavos: amt,
                    can_void_grace: can_void_in_cancel_grace(saved_elapsed, grace),
                    from_client_self_end: true,
                });
                st.unpaid_alert_seq = st.unpaid_alert_seq.wrapping_add(1);
            }
            st.log(
                format!("{pc_name}: Reconciled offline-ended Open Time — UNPAID TOTAL DUE ₱{}", amt / 100),
                true,
            );
            if let Some(rt) = st.stations.get(tid) {
                let sync = st.build_session_sync(rt);
                let _ = tx.send(sync);
            }
            drop(st);
            let _ = db.set_session_state(&report.session_id, "checkout_pending", saved_elapsed, amt);
            return;
        }
        if let Some(name) = name_opt {
            let sync = st.stations.get(tid).map(|rt| st.build_session_sync(rt));
            st.log(
                format!("{name}: Reconciled offline-completed session ({}s)", saved_elapsed),
                true,
            );
            if let Some(sync) = sync {
                let _ = tx.send(sync);
            }
        }
        drop(st);
        if report.mode == "member" {
            if let Some(uid) = report.user_id {
                let deduct = member_accrued_deduction_centavos(saved_elapsed, report.rate_seconds_per_peso);
                let _ = db.deduct_member_session(
                    &report.session_id,
                    uid,
                    saved_elapsed,
                    deduct,
                    "Offline member session reconciled",
                );
            } else {
                let _ = db.set_session_state(&report.session_id, "completed", saved_elapsed, 0);
            }
        } else {
            let _ = db.set_session_state(&report.session_id, "completed", saved_elapsed, 0);
        }
        return;
    }

    // Active offline session: adopt the true live elapsed time (`max(server, client)`)
    let mut synced_elapsed = report.elapsed_seconds;
    let mut billed_c = 0i64;
    let mut sync_msg = None;
    let mut log_msg = None;
    {
        let mut st = state.lock();
        if let Some(rt) = st.stations.get_mut(tid) {
            if let Some(sess) = rt.session.as_mut().filter(|s| s.id == report.session_id) {
                synced_elapsed = sess.elapsed_seconds.max(report.elapsed_seconds);
                sess.elapsed_seconds = synced_elapsed;
                if sess.recovered_from_crash {
                    sess.paused = report.paused;
                    sess.recovered_from_crash = false;
                }
                billed_c = sess.current_due_centavos();
                log_msg = Some(format!(
                    "{}: Reconciled live session ({}s elapsed)",
                    rt.display_name, synced_elapsed
                ));
            } else if !server_has_session && (report.allocated_seconds > 0 || report.mode == "open_time") {
                // Rehydrate session view on Server if Server DB lost in-memory handle
                rt.session = Some(ActiveSessionView {
                    id: report.session_id.clone(),
                    mode: report.mode.clone(),
                    user_id: report.user_id,
                    tariff_id: None,
                    rate_seconds_per_peso: report.rate_seconds_per_peso,
                    min_open_pesos: report.min_open_pesos,
                    allocated_seconds: report.allocated_seconds,
                    elapsed_seconds: report.elapsed_seconds,
                    billed_centavos: 0,
                    display_label: report.display_user.clone(),
                    started_utc_ms: now_utc_ms() - report.elapsed_seconds * 1000,
                    paused: report.paused,
                    warned_5m: false,
                    warned_1m: false,
                    recovered_from_crash: false,
                });
                log_msg = Some(format!(
                    "{}: Restored active offline session ({}s elapsed)",
                    rt.display_name, report.elapsed_seconds
                ));
            }
        }
        if let Some(rt) = st.stations.get(tid) {
            sync_msg = Some(st.build_session_sync(rt));
        }
        if let Some(lm) = log_msg {
            st.log(lm, false);
        }
    }
    let _ = db.set_session_state(
        &report.session_id,
        if report.paused { "paused" } else { "active" },
        synced_elapsed,
        billed_c,
    );
    if let Some(sm) = sync_msg {
        let _ = tx.send(sm);
    }
}

fn send_redeem_reply(
    tx: &Sender<WireMessage>,
    send_v14_resp: bool,
    ok: bool,
    message: String,
    added_seconds: i64,
    new_balance_centavos: Option<i64>,
) {
    if send_v14_resp {
        let _ = tx.send(WireMessage::RedeemCodeResponse {
            ok,
            message,
            added_seconds,
            new_balance_centavos,
        });
    } else {
        let _ = tx.send(WireMessage::RedeemVoucherResponse {
            ok,
            message,
            allocated_seconds: added_seconds,
        });
    }
}

fn handle_code_redemption(
    tid: &str,
    raw_code: &str,
    _session_id_hint: Option<&str>,
    state: &Arc<Mutex<ServerState>>,
    tx: &Sender<WireMessage>,
    send_v14_resp: bool,
) {
    let code = raw_code.trim().to_ascii_uppercase();
    if code.is_empty() {
        send_redeem_reply(tx, send_v14_resp, false, "Please enter a voucher or promo code.".into(), 0, None);
        return;
    }

    let (db, active_opt) = {
        let st = state.lock();
        let active = st.stations.get(tid).and_then(|r| r.session.clone());
        (st.db.clone(), active)
    };
    let tariff = db.default_tariff().ok();
    let default_rate = tariff.as_ref().map(|t| t.seconds_per_peso).unwrap_or(360);
    let default_min_open = tariff.as_ref().map(|t| t.min_open_pesos).unwrap_or(1);

    // Check if code is a Custom Event Promo Code (otherwise fall back to single-use Voucher)
    let is_promo = db.promo_code_exists(&code);

    if let Some(active_sess) = active_opt {
        if active_sess.mode == "open_time" {
            send_redeem_reply(
                tx,
                send_v14_resp,
                false,
                "Codes cannot be applied to an Open Time session. Ask Cashier to settle first.".into(),
                0,
                None,
            );
            return;
        }

        if is_promo {
            match db.redeem_promo_code(
                &code,
                active_sess.user_id,
                tid,
                Some(&active_sess.id),
                active_sess.rate_seconds_per_peso,
            ) {
                Ok(outcome) => {
                    let _ = db.topup_session_prepaid(
                        &active_sess.id,
                        outcome.credited_seconds,
                        0,
                        None,
                        &outcome.summary_label,
                    );
                    let new_bal = active_sess.user_id.and_then(|uid| {
                        db.list_users(Some("member"))
                            .ok()
                            .and_then(|list| list.into_iter().find(|u| u.id == uid))
                            .map(|u| u.balance_centavos)
                    });
                    let adjust_msg = {
                        let mut st = state.lock();
                        let mut msg_opt = None;
                        if let Some(rt) = st.stations.get_mut(tid) {
                            let name = rt.display_name.clone();
                            if let Some(s) = rt.session.as_mut().filter(|x| x.id == active_sess.id) {
                                s.allocated_seconds += outcome.credited_seconds;
                                msg_opt = Some(WireMessage::SessionTimeAdjust {
                                    session_id: s.id.clone(),
                                    new_allocated_seconds: s.allocated_seconds,
                                    new_elapsed_seconds: s.elapsed_seconds,
                                    server_utc_ms: now_utc_ms(),
                                });
                            }
                            st.log(
                                format!("{name}: Redeemed {} ({} min added)", outcome.summary_label, outcome.credited_seconds / 60),
                                false,
                            );
                        }
                        msg_opt
                    };
                    if let Some(am) = adjust_msg {
                        let _ = tx.send(am);
                    }
                    send_redeem_reply(
                        tx,
                        send_v14_resp,
                        true,
                        format!("{} applied!", outcome.summary_label),
                        outcome.credited_seconds,
                        new_bal,
                    );
                }
                Err(e) => {
                    send_redeem_reply(tx, send_v14_resp, false, e.to_string(), 0, None);
                }
            }
        } else {
            // Single-use Voucher redeemed mid-session (extends active Prepaid/Member session live!)
            match db.redeem_voucher(&code, tid, &active_sess.id) {
                Ok((alloc_sec, price_c)) => {
                    let _ = db.topup_session_prepaid(
                        &active_sess.id,
                        alloc_sec,
                        0,
                        None,
                        &format!("Voucher {code} mid-session"),
                    );
                    let mut new_bal = None;
                    if let Some(uid) = active_sess.user_id {
                        if price_c > 0 {
                            new_bal = db
                                .adjust_member_balance(uid, price_c, None, &format!("Voucher {code} redeemed"))
                                .ok();
                        }
                    }
                    let adjust_msg = {
                        let mut st = state.lock();
                        let mut msg_opt = None;
                        if let Some(rt) = st.stations.get_mut(tid) {
                            let name = rt.display_name.clone();
                            if let Some(s) = rt.session.as_mut().filter(|x| x.id == active_sess.id) {
                                s.allocated_seconds += alloc_sec;
                                msg_opt = Some(WireMessage::SessionTimeAdjust {
                                    session_id: s.id.clone(),
                                    new_allocated_seconds: s.allocated_seconds,
                                    new_elapsed_seconds: s.elapsed_seconds,
                                    server_utc_ms: now_utc_ms(),
                                });
                            }
                            st.log(format!("{name}: Redeemed Voucher {code} (+{} min)", alloc_sec / 60), false);
                        }
                        msg_opt
                    };
                    if let Some(am) = adjust_msg {
                        let _ = tx.send(am);
                    }
                    send_redeem_reply(
                        tx,
                        send_v14_resp,
                        true,
                        format!("Voucher {code}: +{} min added!", alloc_sec / 60),
                        alloc_sec,
                        new_bal,
                    );
                }
                Err(e) => {
                    send_redeem_reply(tx, send_v14_resp, false, e.to_string(), 0, None);
                }
            }
        }
        return;
    }

    // Idle / Lock Screen redemption (unlocks PC if valid voucher or public promo code)
    let label = if is_promo {
        format!("Promo {code}")
    } else {
        format!("Voucher {code}")
    };
    let tmp_rec = match db.create_session_with_ledger(
        tid,
        None,
        tariff.as_ref().map(|t| t.id),
        None,
        "prepaid",
        default_rate,
        1,
        0,
        &label,
        None,
        None,
        "Code redeem",
    ) {
        Ok(r) => r,
        Err(e) => {
            send_redeem_reply(tx, send_v14_resp, false, e.to_string(), 0, None);
            return;
        }
    };

    if is_promo {
        match db.redeem_promo_code(&code, None, tid, Some(&tmp_rec.id), default_rate) {
            Ok(outcome) => {
                let _ = db.topup_session_prepaid(
                    &tmp_rec.id,
                    (outcome.credited_seconds - 1).max(0),
                    0,
                    None,
                    &outcome.summary_label,
                );
                let mut st = state.lock();
                if let Some(rt) = st.stations.get_mut(tid) {
                    let name = rt.display_name.clone();
                    rt.in_maintenance = false;
                    rt.session = Some(ActiveSessionView {
                        id: tmp_rec.id.clone(),
                        mode: "prepaid".to_string(),
                        user_id: None,
                        tariff_id: tariff.as_ref().map(|t| t.id),
                        rate_seconds_per_peso: default_rate,
                        min_open_pesos: default_min_open,
                        allocated_seconds: outcome.credited_seconds,
                        elapsed_seconds: 0,
                        billed_centavos: 0,
                        display_label: outcome.summary_label.clone(),
                        started_utc_ms: tmp_rec.started_utc_ms,
                        paused: false,
                        warned_5m: false,
                        warned_1m: false,
                        recovered_from_crash: false,
                    });
                    st.log(
                        format!("{name}: Unlocked with {} ({} min)", outcome.summary_label, outcome.credited_seconds / 60),
                        false,
                    );
                }
                send_redeem_reply(
                    tx,
                    send_v14_resp,
                    true,
                    format!("Unlocked {} min!", outcome.credited_seconds / 60),
                    outcome.credited_seconds,
                    None,
                );
                let _ = tx.send(WireMessage::SessionStart {
                    session_id: tmp_rec.id,
                    mode: "prepaid".to_string(),
                    display_user: outcome.summary_label,
                    allocated_seconds: outcome.credited_seconds,
                    rate_seconds_per_peso: default_rate,
                    min_open_pesos: default_min_open,
                    server_utc_ms: now_utc_ms(),
                });
            }
            Err(e) => {
                let _ = db.void_session(&tmp_rec.id, "Promo rejected", None);
                send_redeem_reply(tx, send_v14_resp, false, e.to_string(), 0, None);
            }
        }
    } else {
        match db.redeem_voucher(&code, tid, &tmp_rec.id) {
            Ok((alloc_sec, price_c)) => {
                let _ = db.topup_session_prepaid(&tmp_rec.id, alloc_sec - 1, price_c, None, &label);
                let mut st = state.lock();
                if let Some(rt) = st.stations.get_mut(tid) {
                    let name = rt.display_name.clone();
                    rt.in_maintenance = false;
                    rt.session = Some(ActiveSessionView {
                        id: tmp_rec.id.clone(),
                        mode: "prepaid".to_string(),
                        user_id: None,
                        tariff_id: tariff.as_ref().map(|t| t.id),
                        rate_seconds_per_peso: default_rate,
                        min_open_pesos: default_min_open,
                        allocated_seconds: alloc_sec,
                        elapsed_seconds: 0,
                        billed_centavos: price_c,
                        display_label: label.clone(),
                        started_utc_ms: tmp_rec.started_utc_ms,
                        paused: false,
                        warned_5m: false,
                        warned_1m: false,
                        recovered_from_crash: false,
                    });
                    st.log(format!("{name}: Redeemed {label} ({} min)", alloc_sec / 60), false);
                }
                send_redeem_reply(
                    tx,
                    send_v14_resp,
                    true,
                    format!("Unlocked {} min!", alloc_sec / 60),
                    alloc_sec,
                    None,
                );
                let _ = tx.send(WireMessage::SessionStart {
                    session_id: tmp_rec.id,
                    mode: "prepaid".to_string(),
                    display_user: label,
                    allocated_seconds: alloc_sec,
                    rate_seconds_per_peso: default_rate,
                    min_open_pesos: default_min_open,
                    server_utc_ms: now_utc_ms(),
                });
            }
            Err(e) => {
                let _ = db.void_session(&tmp_rec.id, "Invalid voucher attempt", None);
                send_redeem_reply(tx, send_v14_resp, false, e.to_string(), 0, None);
            }
        }
    }
}
