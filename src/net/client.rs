use crate::config::{
    clear_encrypted_session_state, compute_hardware_id, compute_self_build_id, detect_primary_mac,
    load_encrypted_session_state, monotonic_ms, save_encrypted_session_state,
    sync_windows_computer_name, verify_password, AppConfig, DataPaths, LastServerCache,
    PersistedClientSession, ServerClockSync, CLIENT_EXE_NAME,
};
use crate::error::{AppError, AppResult};
use crate::net::crypto::{
    build_handshake_transcript, read_plain_frame, verify_ed25519, write_plain_frame, EphemeralDh,
    IdentityKey,
};
use crate::net::discovery::discover_server;
use crate::net::protocol::{
    ClientAuthProof, ClientHello, ClientNetworkConfig, ClientPolicyPayload, ClientSessionReport,
    ServerWelcome, StopReason, WireMessage,
};
use crate::net::screen_capture::capture_screen_jpeg;
use crate::net::PROTO_VERSION;
use crate::security::cleanup::spawn_session_end_cleanup;
use crate::security::os_detect::detect_windows_version;
use crate::security::{LockExecutionMode, SecurityAction, SecurityJournal};
use crate::service::network_cfg::{apply_lan_network_config, read_active_lan_network_config};
use crate::service::updater::{
    consume_startup_update_result, save_pending_update_result, spawn_updated_client_and_exit,
    swap_staged_update_files, ClientUpdateReceiver,
};
use crossbeam_channel::{unbounded, Receiver, Sender};
use parking_lot::Mutex;
use std::net::{Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone)]
pub enum ClientUiEvent {
    ConnectionChanged { connected: bool, server_label: String },
    PolicyUpdated(ClientPolicyPayload),
    PolicyExtUpdated { desktop_widget_mode: bool, auto_open_hub: bool },
    SessionChanged(ClientSessionSnapshot),
    LowTimeToast { remaining_seconds: i64 },
    ChatReceived { sender: String, body: String },
    AuthFeedback { ok: bool, message: String },
    MemberBalanceUpdated(i64),
    CodeRedeemFeedback { ok: bool, message: String, new_balance_centavos: Option<i64> },
    MaintenanceChanged(bool),
    StationRenamed(String),
    RestartForUpdate(PathBuf),
}

#[derive(Debug, Clone, Default)]
pub struct ClientSessionSnapshot {
    pub active: bool,
    pub session_id: Option<String>,
    pub mode: String,
    pub user_id: Option<i64>,
    pub display_user: String,
    pub allocated_seconds: i64,
    pub elapsed_seconds: i64,
    pub rate_seconds_per_peso: i64,
    pub min_open_pesos: i64,
    pub paused: bool,
    pub in_maintenance: bool,
    pub completed_offline: bool,
    pub warned_5m: bool,
    pub warned_1m: bool,
    pub last_stop_reason: Option<StopReason>,
}

impl ClientSessionSnapshot {
    pub fn remaining_seconds(&self) -> i64 {
        (self.allocated_seconds - self.elapsed_seconds).max(0)
    }

    pub fn to_report(&self) -> Option<ClientSessionReport> {
        let sid = self.session_id.clone()?;
        Some(ClientSessionReport {
            session_id: sid,
            mode: self.mode.clone(),
            user_id: self.user_id,
            display_user: self.display_user.clone(),
            allocated_seconds: self.allocated_seconds,
            elapsed_seconds: self.elapsed_seconds,
            rate_seconds_per_peso: self.rate_seconds_per_peso,
            min_open_pesos: self.min_open_pesos,
            paused: self.paused,
            completed_offline: self.completed_offline,
        })
    }

    fn to_persisted(&self, hw_id: &str, synced_utc_ms: i64) -> Option<PersistedClientSession> {
        let sid = self.session_id.clone()?;
        Some(PersistedClientSession {
            session_id: sid,
            hardware_id: hw_id.to_string(),
            mode: self.mode.clone(),
            user_id: self.user_id,
            display_user: self.display_user.clone(),
            allocated_seconds: self.allocated_seconds,
            elapsed_seconds: self.elapsed_seconds,
            rate_seconds_per_peso: self.rate_seconds_per_peso,
            min_open_pesos: self.min_open_pesos,
            paused: self.paused,
            completed_offline: self.completed_offline,
            saved_mono_ms: monotonic_ms(),
            synced_utc_ms,
        })
    }
}

#[derive(Debug, Clone, Copy)]
struct ScreenStreamConfig {
    enable: bool,
    max_width: u16,
    max_height: u16,
    fps_x10: u8,
    jpeg_quality: u8,
    expires_mono_ms: u64,
}

impl Default for ScreenStreamConfig {
    fn default() -> Self {
        Self {
            enable: false,
            max_width: 480,
            max_height: 270,
            fps_x10: 15,
            jpeg_quality: 58,
            expires_mono_ms: 0,
        }
    }
}

#[derive(Clone)]
#[allow(dead_code)]
pub struct LanClient {
    pub tx_out: Sender<WireMessage>,
    pub tx_ui: Sender<ClientUiEvent>,
    pub rx_ui: Receiver<ClientUiEvent>,
    pub state: Arc<Mutex<ClientSessionSnapshot>>,
    pub policy: Arc<Mutex<Option<ClientPolicyPayload>>>,
    pub blocked_apps: Arc<Mutex<Vec<String>>>,
    pub clock_sync: Arc<ServerClockSync>,
    pub journal: SecurityJournal,
    pub stop: Arc<AtomicBool>,
    pub connected: Arc<AtomicBool>,
    pub in_maint: Arc<AtomicBool>,
    pub hardware_id: String,
    active_session_file: PathBuf,
    key_seed: [u8; 32],
}

impl LanClient {
    pub fn start(
        cfg: AppConfig,
        paths: DataPaths,
        exec_mode: LockExecutionMode,
        direct_discovery_ip: Option<Ipv4Addr>,
        journal: SecurityJournal,
    ) -> AppResult<Self> {
        Self::start_with_hw_salt(cfg, paths, exec_mode, direct_discovery_ip, journal, None)
    }

    pub fn start_with_hw_salt(
        cfg: AppConfig,
        paths: DataPaths,
        exec_mode: LockExecutionMode,
        direct_discovery_ip: Option<Ipv4Addr>,
        journal: SecurityJournal,
        test_hw_salt: Option<String>,
    ) -> AppResult<Self> {
        paths.ensure_dirs()?;
        let key_path = paths.keys_dir.join("client_ed25519.pkcs8");
        let identity = IdentityKey::load_or_generate(&key_path)?;
        let key_seed = identity.public_key_bytes();
        let mac = if exec_mode.is_live() {
            detect_primary_mac()
        } else {
            let tag = test_hw_salt.as_deref().unwrap_or(cfg.station_name.as_str());
            let mut b = [0x02u8, 0, 0, 0, 0, 1];
            let sum = tag.bytes().fold(1u8, |acc, x| acc.wrapping_add(x));
            b[5] = sum;
            format!("{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}", b[0], b[1], b[2], b[3], b[4], b[5])
        };
        let hardware_id = compute_hardware_id(&mac, test_hw_salt.as_deref());

        let (tx_out, rx_out) = unbounded::<WireMessage>();
        let (tx_ui, rx_ui) = unbounded::<ClientUiEvent>();
        let clock_sync = Arc::new(ServerClockSync::new());

        // Restore encrypted active session file if present (survives sign-out / crash / server restart)
        let mut initial_snap = ClientSessionSnapshot::default();
        if let Ok(Some(saved)) =
            load_encrypted_session_state(&paths.active_session_file, &key_seed, &hardware_id)
        {
            let extra_elapsed = if !saved.paused && !saved.completed_offline {
                let now_m = monotonic_ms();
                if now_m >= saved.saved_mono_ms {
                    ((now_m - saved.saved_mono_ms) / 1000) as i64
                } else {
                    0
                }
            } else {
                0
            };
            let elapsed = saved.elapsed_seconds.saturating_add(extra_elapsed);
            let expired = !saved.completed_offline
                && (saved.mode == "prepaid" || saved.mode == "member")
                && saved.allocated_seconds > 0
                && elapsed >= saved.allocated_seconds;

            initial_snap = ClientSessionSnapshot {
                active: !saved.completed_offline && !expired,
                session_id: Some(saved.session_id),
                mode: saved.mode,
                user_id: saved.user_id,
                display_user: saved.display_user,
                allocated_seconds: saved.allocated_seconds,
                elapsed_seconds: if expired { saved.allocated_seconds } else { elapsed },
                rate_seconds_per_peso: saved.rate_seconds_per_peso,
                min_open_pesos: saved.min_open_pesos,
                paused: saved.paused,
                in_maintenance: false,
                completed_offline: saved.completed_offline || expired,
                warned_5m: false,
                warned_1m: false,
                last_stop_reason: if expired { Some(StopReason::ZeroTime) } else { None },
            };
            clock_sync.sync(saved.synced_utc_ms);
            let _ = tx_ui.send(ClientUiEvent::SessionChanged(initial_snap.clone()));
        }

        let state = Arc::new(Mutex::new(initial_snap));
        let policy: Arc<Mutex<Option<ClientPolicyPayload>>> = Arc::new(Mutex::new(None));
        let blocked_apps: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let stream_cfg = Arc::new(Mutex::new(ScreenStreamConfig::default()));
        // Pending queued update: (target_exe, expected_version, expected_build_id)
        let pending_update_exe: Arc<Mutex<Option<(PathBuf, String, String)>>> = Arc::new(Mutex::new(None));
        // Pending 30s safety rollback for remote static IPv4 changes: (previous_config, armed_mono_ms, deadline_mono_ms)
        let pending_net_rollback: Arc<Mutex<Option<(ClientNetworkConfig, u64, u64)>>> =
            Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));
        let connected = Arc::new(AtomicBool::new(false));
        let in_maint = Arc::new(AtomicBool::new(false));

        // Dedicated 1 Hz Monotonic Session Ticker (runs independently of Server TCP connection!)
        {
            let st_t = state.clone();
            let pol_t = policy.clone();
            let upd_t = pending_update_exe.clone();
            let net_rb_t = pending_net_rollback.clone();
            let conn_t = connected.clone();
            let clk_t = clock_sync.clone();
            let tx_t = tx_ui.clone();
            let stop_t = stop.clone();
            let maint_t = in_maint.clone();
            let j_t = journal.clone();
            let sess_file = paths.active_session_file.clone();
            let res_file_t = paths.update_result_file();
            let hw_t = hardware_id.clone();

            thread::Builder::new()
                .name("lancafe-client-ticker".into())
                .spawn(move || {
                    let mut last_mono = monotonic_ms();
                    let mut accum_ms: u64 = 0;
                    let mut save_counter: u32 = 0;

                    while !stop_t.load(Ordering::Relaxed) {
                        thread::sleep(Duration::from_millis(250));
                        if stop_t.load(Ordering::Relaxed) {
                            break;
                        }
                        let now_mono = monotonic_ms();
                        accum_ms += now_mono.saturating_sub(last_mono);
                        last_mono = now_mono;

                        while accum_ms >= 1000 {
                            accum_ms -= 1000;
                            save_counter += 1;

                            // Check 30s remote IPv4 safety rollback (auto-reverts bad static IP if disconnected!)
                            let rollback_to_apply = {
                                let mut rb = net_rb_t.lock();
                                if let Some((prev_cfg, armed_ms, deadline_ms)) = rb.as_ref() {
                                    if conn_t.load(Ordering::Relaxed)
                                        && now_mono.saturating_sub(*armed_ms) >= 3_000
                                    {
                                        // Connected stably after IP change -> commit new IP!
                                        *rb = None;
                                        None
                                    } else if !conn_t.load(Ordering::Relaxed) && now_mono >= *deadline_ms {
                                        let restore = prev_cfg.clone();
                                        *rb = None;
                                        Some(restore)
                                    } else {
                                        None
                                    }
                                } else {
                                    None
                                }
                            };
                            if let Some(prev_cfg) = rollback_to_apply {
                                let _ = apply_lan_network_config(exec_mode, &prev_cfg, false);
                            }

                            let mut expire_cleanup: Option<(bool, String)> = None;
                            let mut persist_snap: Option<PersistedClientSession> = None;

                            {
                                let mut s = st_t.lock();
                                // Keep snapshot synced to the single authoritative Maintenance atomic flag
                                s.in_maintenance = maint_t.load(Ordering::Relaxed);
                                if s.active && !s.paused && !s.in_maintenance && !s.completed_offline {
                                    s.elapsed_seconds += 1;
                                    if s.mode == "prepaid" || s.mode == "member" {
                                        let rem = s.remaining_seconds();
                                        if rem <= 300 && rem > 60 && !s.warned_5m {
                                            s.warned_5m = true;
                                            let _ = tx_t.send(ClientUiEvent::LowTimeToast { remaining_seconds: 300 });
                                        }
                                        if rem <= 60 && rem > 0 && !s.warned_1m {
                                            s.warned_1m = true;
                                            let _ = tx_t.send(ClientUiEvent::LowTimeToast { remaining_seconds: 60 });
                                        }
                                        if rem <= 0 {
                                            s.active = false;
                                            s.completed_offline = true;
                                            s.last_stop_reason = Some(StopReason::ZeroTime);
                                            let p = pol_t.lock();
                                            expire_cleanup = Some((
                                                p.as_ref().map(|x| x.close_launchers_on_end).unwrap_or(true),
                                                p.as_ref().map(|x| x.app_allowlist_csv.clone()).unwrap_or_default(),
                                            ));
                                            persist_snap = s.to_persisted(&hw_t, clk_t.now_utc_ms());
                                        }
                                    }
                                    let _ = tx_t.send(ClientUiEvent::SessionChanged(s.clone()));
                                    if save_counter % 3 == 0 && persist_snap.is_none() {
                                        persist_snap = s.to_persisted(&hw_t, clk_t.now_utc_ms());
                                    }
                                }
                            }

                            if let Some((close_launchers, allowlist)) = expire_cleanup {
                                spawn_session_end_cleanup(exec_mode, close_launchers, allowlist, j_t.clone());
                                j_t.record(SecurityAction::LockOverlayShown {
                                    reason: "ZeroTime".into(),
                                });
                                if let Some((staged_target, ver, bid)) = upd_t.lock().take() {
                                    save_pending_update_result(&res_file_t, &ver, &bid);
                                    if swap_staged_update_files(&staged_target).is_ok() && exec_mode.is_live() {
                                        let _ = tx_t.send(ClientUiEvent::RestartForUpdate(staged_target.clone()));
                                        let _ = thread::Builder::new().name("lancafe-upd-fallback".into()).spawn(move || {
                                            thread::sleep(Duration::from_secs(3));
                                            spawn_updated_client_and_exit(exec_mode, &staged_target);
                                        });
                                    }
                                }
                            }
                            if let Some(ps) = persist_snap {
                                let _ = save_encrypted_session_state(&sess_file, &key_seed, &hw_t, &ps);
                            }
                        }
                    }
                })
                .map_err(|e| AppError::Net(format!("Spawn client ticker: {e}")))?;
        }

        // Dedicated on-demand Screen Capture thread (0% CPU/GPU/network overhead when disabled)
        {
            let sc_cfg = stream_cfg.clone();
            let sc_tx = tx_out.clone();
            let sc_stop = stop.clone();
            let sc_conn = connected.clone();
            let sc_clk = clock_sync.clone();

            thread::Builder::new()
                .name("lancafe-client-screen".into())
                .spawn(move || {
                    while !sc_stop.load(Ordering::Relaxed) {
                        let cfg_snap = *sc_cfg.lock();
                        let now_m = monotonic_ms();
                        if !sc_conn.load(Ordering::Relaxed)
                            || !cfg_snap.enable
                            || now_m > cfg_snap.expires_mono_ms
                        {
                            thread::sleep(Duration::from_millis(150));
                            continue;
                        }
                        if sc_tx.len() < 3 {
                            if let Some((w, h, jpeg_bytes)) = capture_screen_jpeg(
                                exec_mode,
                                cfg_snap.max_width,
                                cfg_snap.max_height,
                                cfg_snap.jpeg_quality,
                            ) {
                                let _ = sc_tx.send(WireMessage::ScreenFrame {
                                    width: w,
                                    height: h,
                                    jpeg_bytes,
                                    captured_utc_ms: sc_clk.now_utc_ms(),
                                });
                            }
                        }
                        let interval_ms = (10_000u64 / cfg_snap.fps_x10.max(5) as u64).clamp(180, 2000);
                        let sleep_end = monotonic_ms() + interval_ms;
                        while !sc_stop.load(Ordering::Relaxed) && monotonic_ms() < sleep_end {
                            if !sc_cfg.lock().enable {
                                break;
                            }
                            thread::sleep(Duration::from_millis(40));
                        }
                    }
                })
                .map_err(|e| AppError::Net(format!("Spawn screen capture thread: {e}")))?;
        }

        // Network loop
        let st_c = state.clone();
        let pol_c = policy.clone();
        let bl_c = blocked_apps.clone();
        let sc_c = stream_cfg.clone();
        let upd_c = pending_update_exe.clone();
        let net_rb_c = pending_net_rollback.clone();
        let clk_c = clock_sync.clone();
        let stop_c = stop.clone();
        let conn_c = connected.clone();
        let maint_c = in_maint.clone();
        let j_c = journal.clone();
        let hw_c = hardware_id.clone();

        let active_session_file = paths.active_session_file.clone();
        let tx_ui_ret = tx_ui.clone();
        thread::Builder::new()
            .name("lancafe-client-net".into())
            .spawn(move || {
                client_loop(
                    cfg,
                    paths,
                    identity,
                    mac,
                    hw_c,
                    exec_mode,
                    direct_discovery_ip,
                    rx_out,
                    tx_ui,
                    st_c,
                    pol_c,
                    bl_c,
                    sc_c,
                    upd_c,
                    net_rb_c,
                    clk_c,
                    j_c,
                    stop_c,
                    conn_c,
                    maint_c,
                );
            })
            .map_err(|e| AppError::Net(format!("Spawn client thread: {e}")))?;

        Ok(Self {
            tx_out,
            tx_ui: tx_ui_ret,
            rx_ui,
            state,
            policy,
            blocked_apps,
            clock_sync,
            journal,
            stop,
            connected,
            in_maint,
            hardware_id,
            active_session_file,
            key_seed,
        })
    }

    pub fn send(&self, msg: WireMessage) {
        let _ = self.tx_out.send(msg);
    }

    /// Ends the active session when initiated by the customer (Member Logout or Guest / Open Time End).
    /// - When Server is online: sends the request over encrypted TCP so the Server locks the PC and
    ///   triggers the immediate Checkout Alert for Open Time.
    /// - When Server is offline: marks `completed_offline = true`, persists the encrypted local session
    ///   file immediately (so even a reboot preserves the exact elapsed bill!), locks the PC right away,
    ///   and reconciles cleanly into `checkout_pending` the moment the Server reconnects!
    pub fn request_self_end_session(&self, session_id: String, is_member: bool) {
        if self.connected.load(Ordering::Relaxed) {
            if is_member {
                self.send(WireMessage::MemberLogoutRequest { session_id });
            } else {
                self.send(WireMessage::GuestEndRequest { session_id });
            }
            return;
        }
        let reason = if is_member {
            StopReason::MemberLogout
        } else {
            StopReason::GuestEnd
        };
        let (snap_clone, persist_opt) = {
            let mut s = self.state.lock();
            if s.session_id.as_deref() != Some(session_id.as_str()) {
                return;
            }
            s.active = false;
            s.completed_offline = true;
            s.last_stop_reason = Some(reason);
            let ps = s.to_persisted(&self.hardware_id, self.clock_sync.now_utc_ms());
            (s.clone(), ps)
        };
        if let Some(ps) = persist_opt {
            let _ = save_encrypted_session_state(
                &self.active_session_file,
                &self.key_seed,
                &self.hardware_id,
                &ps,
            );
        }
        let _ = self.tx_ui.send(ClientUiEvent::SessionChanged(snap_clone));
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[allow(clippy::too_many_arguments)]
fn client_loop(
    cfg: AppConfig,
    paths: DataPaths,
    identity: IdentityKey,
    mac: String,
    hardware_id: String,
    exec_mode: LockExecutionMode,
    direct_discovery_ip: Option<Ipv4Addr>,
    rx_out: Receiver<WireMessage>,
    tx_ui: Sender<ClientUiEvent>,
    state: Arc<Mutex<ClientSessionSnapshot>>,
    policy: Arc<Mutex<Option<ClientPolicyPayload>>>,
    blocked_apps: Arc<Mutex<Vec<String>>>,
    stream_cfg: Arc<Mutex<ScreenStreamConfig>>,
    pending_update_exe: Arc<Mutex<Option<(PathBuf, String, String)>>>,
    pending_net_rollback: Arc<Mutex<Option<(ClientNetworkConfig, u64, u64)>>>,
    clock_sync: Arc<ServerClockSync>,
    journal: SecurityJournal,
    stop: Arc<AtomicBool>,
    connected: Arc<AtomicBool>,
    in_maint: Arc<AtomicBool>,
) {
    let mut backoff_ms: u64 = 250;
    let os_build = detect_windows_version().build;

    while !stop.load(Ordering::Relaxed) {
        let target: Option<(SocketAddr, Option<String>)> = if let Some(ref manual) = cfg.manual_server_addr {
            manual
                .to_socket_addrs()
                .ok()
                .and_then(|mut it| it.next())
                .map(|a| (a, paths.load_last_server().map(|c| c.server_pubkey_hex)))
        } else if let Some(found) = discover_server(cfg.udp_port, direct_discovery_ip, Duration::from_millis(500)) {
            format!("{}:{}", found.ip, found.tcp_port)
                .parse()
                .ok()
                .map(|a| (a, paths.load_last_server().map(|c| c.server_pubkey_hex)))
        } else {
            paths.load_last_server().and_then(|c| {
                format!("{}:{}", c.ip, c.tcp_port)
                    .parse()
                    .ok()
                    .map(|a| (a, Some(c.server_pubkey_hex)))
            })
        };

        let Some((addr, pinned_pub_hex)) = target else {
            thread::sleep(Duration::from_millis(backoff_ms));
            backoff_ms = (backoff_ms * 2).min(4000);
            continue;
        };

        match connect_and_run(
            addr,
            pinned_pub_hex,
            &cfg,
            &paths,
            &identity,
            &mac,
            &hardware_id,
            os_build,
            exec_mode,
            &rx_out,
            &tx_ui,
            &state,
            &policy,
            &blocked_apps,
            &stream_cfg,
            &pending_update_exe,
            &pending_net_rollback,
            &clock_sync,
            &journal,
            &stop,
            &connected,
            &in_maint,
        ) {
            Ok(()) => {
                backoff_ms = 250;
            }
            Err(_) => {
                // Offline continuity: DO NOT pause or lock active sessions when Server disconnects!
                connected.store(false, Ordering::Relaxed);
                stream_cfg.lock().enable = false;
                let _ = tx_ui.send(ClientUiEvent::ConnectionChanged {
                    connected: false,
                    server_label: "Offline (Session Active Locally)".into(),
                });
                thread::sleep(Duration::from_millis(backoff_ms));
                backoff_ms = (backoff_ms * 2).min(3000);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn connect_and_run(
    addr: SocketAddr,
    pinned_pub_hex: Option<String>,
    cfg: &AppConfig,
    paths: &DataPaths,
    identity: &IdentityKey,
    mac: &str,
    hardware_id: &str,
    os_build: u32,
    exec_mode: LockExecutionMode,
    rx_out: &Receiver<WireMessage>,
    tx_ui: &Sender<ClientUiEvent>,
    state: &Arc<Mutex<ClientSessionSnapshot>>,
    policy: &Arc<Mutex<Option<ClientPolicyPayload>>>,
    blocked_apps: &Arc<Mutex<Vec<String>>>,
    stream_cfg: &Arc<Mutex<ScreenStreamConfig>>,
    pending_update_exe: &Arc<Mutex<Option<(PathBuf, String, String)>>>,
    pending_net_rollback: &Arc<Mutex<Option<(ClientNetworkConfig, u64, u64)>>>,
    clock_sync: &Arc<ServerClockSync>,
    journal: &SecurityJournal,
    stop: &Arc<AtomicBool>,
    connected: &Arc<AtomicBool>,
    in_maint: &Arc<AtomicBool>,
) -> AppResult<()> {
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(3))?;
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let key_seed = identity.public_key_bytes();

    let dh = EphemeralDh::new()?;
    let client_x_pub = dh.pub_bytes;
    let client_ed_pub = identity.public_key_bytes();

    let hello = ClientHello {
        proto_ver: PROTO_VERSION,
        terminal_id: hardware_id.to_string(),
        hardware_id: hardware_id.to_string(),
        display_name: cfg.station_name.clone(),
        mac_address: mac.to_string(),
        os_build,
        client_version: crate::config::APP_VERSION.to_string(),
        client_ed_pub,
        client_x_pub,
    };
    write_plain_frame(&mut stream, &bincode::serialize(&hello).map_err(|e| AppError::Net(e.to_string()))?)?;

    let w_bytes = read_plain_frame(&mut stream)?;
    let welcome: ServerWelcome = bincode::deserialize(&w_bytes).map_err(|e| AppError::Net(e.to_string()))?;
    if welcome.proto_ver != PROTO_VERSION {
        return Err(AppError::Net("Protocol version mismatch".into()));
    }
    let transcript = build_handshake_transcript(&client_ed_pub, &welcome.server_ed_pub, &client_x_pub, &welcome.server_x_pub);
    if !verify_ed25519(&welcome.server_ed_pub, &transcript, &welcome.server_sig) {
        return Err(AppError::Auth("Server Ed25519 signature invalid".into()));
    }
    let server_hex = hex::encode(welcome.server_ed_pub);
    if let Some(ref pinned) = pinned_pub_hex {
        if pinned != &server_hex {
            return Err(AppError::Auth("Pinned Server key mismatch (rogue server blocked)".into()));
        }
    }
    let _ = paths.save_last_server(&LastServerCache {
        ip: addr.ip().to_string(),
        tcp_port: addr.port(),
        server_pubkey_hex: server_hex,
        server_name: welcome.cafe_name.clone(),
    });
    clock_sync.sync(welcome.server_utc_ms);

    // Sync Server-assigned display name + Windows Computer Name on connect
    if !welcome.assigned_name.trim().is_empty() && welcome.assigned_name != cfg.station_name {
        let mut updated_cfg = cfg.clone();
        updated_cfg.station_name = welcome.assigned_name.clone();
        if paths.config_file.exists() {
            let _ = paths.save_config(&updated_cfg);
        }
        let _ = sync_windows_computer_name(exec_mode, &welcome.assigned_name);
        let _ = tx_ui.send(ClientUiEvent::StationRenamed(welcome.assigned_name.clone()));
    }

    let mut update_rx = ClientUpdateReceiver::default();
    let target_exe_path = paths
        .root
        .parent()
        .map(|p| p.join(CLIENT_EXE_NAME))
        .unwrap_or_else(|| PathBuf::from(CLIENT_EXE_NAME));

    let proof = ClientAuthProof {
        client_sig: identity.sign(&transcript).to_vec(),
    };
    write_plain_frame(&mut stream, &bincode::serialize(&proof).map_err(|e| AppError::Net(e.to_string()))?)?;

    let mut cipher = dh.derive_keys(&welcome.server_x_pub, false)?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));

    connected.store(true, Ordering::Relaxed);
    let _ = tx_ui.send(ClientUiEvent::ConnectionChanged {
        connected: true,
        server_label: format!("{} ({})", welcome.cafe_name, addr.ip()),
    });

    // Report active local Maintenance Mode BEFORE ClientReconcile so Server never re-locks on reconnect!
    if in_maint.load(Ordering::Relaxed) {
        cipher.send_msg(
            &mut stream,
            &WireMessage::ClientMaintenanceSync { in_maintenance: true },
        )?;
    }
    // Immediately reconcile live local monotonic session state with Server!
    let reconcile_report = state.lock().to_report();
    cipher.send_msg(&mut stream, &WireMessage::ClientReconcile(reconcile_report))?;

    // Report true binary version, build_id, and post-restart update result so Server clears any stuck Restarting/Update state!
    let self_build_id = compute_self_build_id();
    let (upd_state, upd_err) = consume_startup_update_result(&paths.update_result_file(), &self_build_id);
    let _ = cipher.send_msg(
        &mut stream,
        &WireMessage::ClientBuildReport {
            version: crate::config::APP_VERSION.to_string(),
            build_id: self_build_id,
            update_state: upd_state,
            error_code: upd_err,
        },
    );

    // Report hardware specs + installed games/Office apps once on connect (zero idle polling!)
    {
        let specs = crate::service::sys_inspect::collect_system_specs(exec_mode);
        let _ = cipher.send_msg(&mut stream, &WireMessage::SystemSpecsReport(specs));
        let apps = crate::service::app_discovery::scan_local_installed_apps(exec_mode);
        if !apps.is_empty() {
            let _ = cipher.send_msg(&mut stream, &WireMessage::ClientAppsReport { apps });
        }
    }

    let mut last_hb = monotonic_ms().saturating_sub(5000);

    while !stop.load(Ordering::Relaxed) {
        while let Ok(msg) = rx_out.try_recv() {
            if let WireMessage::AdminUnlockRequest { ref password } = msg {
                if !cfg.offline_admin_hash.is_empty() && verify_password(password, &cfg.offline_admin_hash) {
                    let _ = cipher.send_msg(&mut stream, &msg);
                    continue;
                }
            }
            cipher.send_msg(&mut stream, &msg)?;
        }

        // Send Heartbeat every 3s for fast presence updates & clock sync
        let now_m = monotonic_ms();
        if now_m.saturating_sub(last_hb) >= 3000 {
            last_hb = now_m;
            let (is_locked, maint_now) = {
                let s = state.lock();
                (!s.active || s.paused, in_maint.load(Ordering::Relaxed))
            };
            cipher.send_msg(
                &mut stream,
                &WireMessage::Heartbeat {
                    ram_mb: current_process_ram_mb(),
                    is_locked,
                    in_maintenance: maint_now,
                },
            )?;
        }

        match cipher.recv_msg(&mut stream) {
            Ok(msg) => match msg {
                WireMessage::PolicyUpdate(p) => {
                    *policy.lock() = Some(p.clone());
                    let _ = tx_ui.send(ClientUiEvent::PolicyUpdated(p));
                }
                WireMessage::SessionSync {
                    session_id,
                    mode,
                    display_user,
                    allocated_seconds,
                    elapsed_seconds,
                    rate_seconds_per_peso,
                    min_open_pesos,
                    paused,
                    in_maintenance,
                    server_utc_ms,
                } => {
                    clock_sync.sync(server_utc_ms);
                    let mut persist_opt = None;
                    let snap_clone = {
                        let mut s = state.lock();
                        if session_id.is_some() {
                            s.active = true;
                            s.session_id = session_id;
                            s.mode = mode;
                            s.display_user = display_user;
                            s.allocated_seconds = allocated_seconds;
                            s.elapsed_seconds = elapsed_seconds;
                            s.rate_seconds_per_peso = rate_seconds_per_peso;
                            s.min_open_pesos = min_open_pesos;
                            s.paused = paused;
                            // Preserve active local Maintenance Mode across Server reconnects!
                            s.in_maintenance = in_maint.load(Ordering::Relaxed) || in_maintenance;
                            s.completed_offline = false;
                            persist_opt = s.to_persisted(hardware_id, server_utc_ms);
                        } else {
                            s.active = false;
                            s.session_id = None;
                            s.paused = false;
                            s.elapsed_seconds = 0;
                            s.allocated_seconds = 0;
                            s.completed_offline = false;
                            s.in_maintenance = in_maint.load(Ordering::Relaxed) || in_maintenance;
                        }
                        s.clone()
                    };
                    if let Some(ps) = persist_opt {
                        let _ = save_encrypted_session_state(&paths.active_session_file, &key_seed, hardware_id, &ps);
                    } else {
                        clear_encrypted_session_state(&paths.active_session_file);
                    }
                    let _ = tx_ui.send(ClientUiEvent::SessionChanged(snap_clone));
                }
                WireMessage::SessionStart {
                    session_id,
                    mode,
                    display_user,
                    allocated_seconds,
                    rate_seconds_per_peso,
                    min_open_pesos,
                    server_utc_ms,
                } => {
                    clock_sync.sync(server_utc_ms);
                    let (snap_clone, ps) = {
                        let mut s = state.lock();
                        s.active = true;
                        s.session_id = Some(session_id);
                        s.mode = mode;
                        s.display_user = display_user;
                        s.allocated_seconds = allocated_seconds;
                        s.elapsed_seconds = 0;
                        s.rate_seconds_per_peso = rate_seconds_per_peso;
                        s.min_open_pesos = min_open_pesos;
                        s.paused = false;
                        s.in_maintenance = false;
                        in_maint.store(false, Ordering::Relaxed);
                        s.completed_offline = false;
                        s.warned_5m = false;
                        s.warned_1m = false;
                        s.last_stop_reason = None;
                        (s.clone(), s.to_persisted(hardware_id, server_utc_ms))
                    };
                    if let Some(p) = ps {
                        let _ = save_encrypted_session_state(&paths.active_session_file, &key_seed, hardware_id, &p);
                    }
                    journal.record(SecurityAction::LockOverlayHidden);
                    let _ = tx_ui.send(ClientUiEvent::SessionChanged(snap_clone));
                }
                WireMessage::SessionTopUp { new_allocated_seconds, .. } => {
                    let (snap_clone, ps) = {
                        let mut s = state.lock();
                        s.allocated_seconds = new_allocated_seconds;
                        if s.remaining_seconds() > 300 {
                            s.warned_5m = false;
                        }
                        if s.remaining_seconds() > 60 {
                            s.warned_1m = false;
                        }
                        (s.clone(), s.to_persisted(hardware_id, clock_sync.now_utc_ms()))
                    };
                    if let Some(p) = ps {
                        let _ = save_encrypted_session_state(&paths.active_session_file, &key_seed, hardware_id, &p);
                    }
                    let _ = tx_ui.send(ClientUiEvent::SessionChanged(snap_clone));
                }
                WireMessage::SessionTimeAdjust {
                    new_allocated_seconds,
                    new_elapsed_seconds,
                    server_utc_ms,
                    ..
                } => {
                    clock_sync.sync(server_utc_ms);
                    let (snap_clone, ps) = {
                        let mut s = state.lock();
                        s.allocated_seconds = new_allocated_seconds;
                        s.elapsed_seconds = new_elapsed_seconds;
                        if s.remaining_seconds() > 300 {
                            s.warned_5m = false;
                        }
                        if s.remaining_seconds() > 60 {
                            s.warned_1m = false;
                        }
                        (s.clone(), s.to_persisted(hardware_id, server_utc_ms))
                    };
                    if let Some(p) = ps {
                        let _ = save_encrypted_session_state(&paths.active_session_file, &key_seed, hardware_id, &p);
                    }
                    let _ = tx_ui.send(ClientUiEvent::SessionChanged(snap_clone));
                }
                WireMessage::SessionPause { paused, server_utc_ms, .. } => {
                    clock_sync.sync(server_utc_ms);
                    let (snap_clone, ps) = {
                        let mut s = state.lock();
                        s.paused = paused;
                        (s.clone(), s.to_persisted(hardware_id, server_utc_ms))
                    };
                    if let Some(p) = ps {
                        let _ = save_encrypted_session_state(&paths.active_session_file, &key_seed, hardware_id, &p);
                    }
                    let _ = tx_ui.send(ClientUiEvent::SessionChanged(snap_clone));
                }
                WireMessage::SessionStop { reason, .. } => {
                    let (close_launchers, allowlist) = {
                        let p = policy.lock();
                        (
                            p.as_ref().map(|x| x.close_launchers_on_end).unwrap_or(true),
                            p.as_ref().map(|x| x.app_allowlist_csv.clone()).unwrap_or_default(),
                        )
                    };
                    spawn_session_end_cleanup(exec_mode, close_launchers, allowlist, journal.clone());
                    journal.record(SecurityAction::LockOverlayShown {
                        reason: format!("{reason:?}"),
                    });
                    clear_encrypted_session_state(&paths.active_session_file);
                    let mut s = state.lock();
                    s.active = false;
                    s.session_id = None;
                    s.paused = false;
                    s.completed_offline = false;
                    s.elapsed_seconds = 0;
                    s.allocated_seconds = 0;
                    s.last_stop_reason = Some(reason);
                    let _ = tx_ui.send(ClientUiEvent::SessionChanged(s.clone()));
                    drop(s);

                    if let Some((staged_target, ver, bid)) = pending_update_exe.lock().take() {
                        save_pending_update_result(&paths.update_result_file(), &ver, &bid);
                        match swap_staged_update_files(&staged_target) {
                            Ok(()) => {
                                let _ = cipher.send_msg(
                                    &mut stream,
                                    &WireMessage::UpdateStatus {
                                        version: ver,
                                        state: "applying".into(),
                                        progress_pct: 100,
                                        message: "Session ended — restarting into new version".into(),
                                    },
                                );
                                if exec_mode.is_live() {
                                    let _ = tx_ui.send(ClientUiEvent::RestartForUpdate(staged_target.clone()));
                                    let _ = thread::Builder::new().name("lancafe-upd-fallback".into()).spawn(move || {
                                        thread::sleep(Duration::from_secs(3));
                                        spawn_updated_client_and_exit(exec_mode, &staged_target);
                                    });
                                }
                            }
                            Err(e) => {
                                let _ = std::fs::remove_file(paths.update_result_file());
                                let _ = cipher.send_msg(
                                    &mut stream,
                                    &WireMessage::UpdateStatus {
                                        version: ver,
                                        state: "failed".into(),
                                        progress_pct: 0,
                                        message: e.to_string(),
                                    },
                                );
                            }
                        }
                    }
                }
                WireMessage::RenameStation {
                    new_display_name,
                    sync_windows_hostname,
                } => {
                    let trimmed = new_display_name.trim();
                    if !trimmed.is_empty() {
                        let mut updated_cfg = paths.load_config();
                        updated_cfg.station_name = trimmed.to_string();
                        if paths.config_file.exists() {
                            let _ = paths.save_config(&updated_cfg);
                        }
                        if sync_windows_hostname {
                            let _ = sync_windows_computer_name(exec_mode, trimmed);
                        }
                        let _ = tx_ui.send(ClientUiEvent::StationRenamed(trimmed.to_string()));
                    }
                }
                WireMessage::UpdateOffer {
                    update_id,
                    version,
                    total_size,
                    sha256_hex,
                    server_sig,
                } => {
                    match update_rx.begin(
                        &welcome.server_ed_pub,
                        update_id,
                        version.clone(),
                        total_size,
                        sha256_hex,
                        &server_sig,
                    ) {
                        Ok(()) => {
                            let _ = cipher.send_msg(
                                &mut stream,
                                &WireMessage::UpdateStatus {
                                    version,
                                    state: "downloading".into(),
                                    progress_pct: 0,
                                    message: "Downloading...".into(),
                                },
                            );
                        }
                        Err(e) => {
                            let _ = cipher.send_msg(
                                &mut stream,
                                &WireMessage::UpdateStatus {
                                    version,
                                    state: "error".into(),
                                    progress_pct: 0,
                                    message: e.to_string(),
                                },
                            );
                        }
                    }
                }
                WireMessage::UpdateChunk {
                    update_id,
                    offset,
                    data,
                } => {
                    if let Ok(pct) = update_rx.push_chunk(&update_id, offset, &data) {
                        if pct % 20 == 0 {
                            let _ = cipher.send_msg(
                                &mut stream,
                                &WireMessage::UpdateStatus {
                                    version: update_rx.version.clone(),
                                    state: "downloading".into(),
                                    progress_pct: pct,
                                    message: format!("{pct}%"),
                                },
                            );
                        }
                    }
                }
                WireMessage::UpdateComplete { update_id } => {
                    let ver = update_rx.version.clone();
                    match update_rx.finalize_and_stage(&update_id, &target_exe_path) {
                        Ok((_, bid)) => {
                            let in_active_session = {
                                let s = state.lock();
                                s.active && !s.in_maintenance
                            };
                            if in_active_session {
                                *pending_update_exe.lock() = Some((target_exe_path.clone(), ver.clone(), bid));
                                let _ = cipher.send_msg(
                                    &mut stream,
                                    &WireMessage::UpdateStatus {
                                        version: ver,
                                        state: "queued".into(),
                                        progress_pct: 100,
                                        message: "Queued until session ends".into(),
                                    },
                                );
                            } else {
                                save_pending_update_result(&paths.update_result_file(), &ver, &bid);
                                match swap_staged_update_files(&target_exe_path) {
                                    Ok(()) => {
                                        let _ = cipher.send_msg(
                                            &mut stream,
                                            &WireMessage::UpdateStatus {
                                                version: ver,
                                                state: "applying".into(),
                                                progress_pct: 100,
                                                message: "Applying update & restarting".into(),
                                            },
                                        );
                                        if exec_mode.is_live() {
                                            let tgt = target_exe_path.clone();
                                            let _ = tx_ui.send(ClientUiEvent::RestartForUpdate(tgt.clone()));
                                            let _ = thread::Builder::new().name("lancafe-upd-fallback".into()).spawn(move || {
                                                thread::sleep(Duration::from_secs(3));
                                                spawn_updated_client_and_exit(exec_mode, &tgt);
                                            });
                                        }
                                    }
                                    Err(e) => {
                                        let _ = std::fs::remove_file(paths.update_result_file());
                                        let _ = cipher.send_msg(
                                            &mut stream,
                                            &WireMessage::UpdateStatus {
                                                version: ver,
                                                state: "failed".into(),
                                                progress_pct: 0,
                                                message: e.to_string(),
                                            },
                                        );
                                    }
                                }
                            }
                        }
                        Err(e) => {
                            let _ = cipher.send_msg(
                                &mut stream,
                                &WireMessage::UpdateStatus {
                                    version: ver,
                                    state: "failed".into(),
                                    progress_pct: 0,
                                    message: e.to_string(),
                                },
                            );
                        }
                    }
                }
                WireMessage::LowTimeWarning { remaining_seconds } => {
                    let _ = tx_ui.send(ClientUiEvent::LowTimeToast { remaining_seconds });
                }
                WireMessage::MemberLoginResponse { ok, message, balance_centavos } => {
                    if ok {
                        let _ = tx_ui.send(ClientUiEvent::MemberBalanceUpdated(balance_centavos));
                    }
                    let _ = tx_ui.send(ClientUiEvent::AuthFeedback { ok, message });
                }
                WireMessage::RedeemVoucherResponse { ok, message, .. } => {
                    let _ = tx_ui.send(ClientUiEvent::CodeRedeemFeedback {
                        ok,
                        message: message.clone(),
                        new_balance_centavos: None,
                    });
                    let _ = tx_ui.send(ClientUiEvent::AuthFeedback { ok, message });
                }
                WireMessage::RedeemCodeResponse { ok, message, new_balance_centavos, .. } => {
                    if let Some(bal) = new_balance_centavos {
                        let _ = tx_ui.send(ClientUiEvent::MemberBalanceUpdated(bal));
                    }
                    let _ = tx_ui.send(ClientUiEvent::CodeRedeemFeedback {
                        ok,
                        message: message.clone(),
                        new_balance_centavos,
                    });
                    let _ = tx_ui.send(ClientUiEvent::AuthFeedback { ok, message });
                }
                WireMessage::PolicyExtV14 {
                    client_desktop_widget_mode,
                    client_auto_open_hub,
                } => {
                    let _ = tx_ui.send(ClientUiEvent::PolicyExtUpdated {
                        desktop_widget_mode: client_desktop_widget_mode,
                        auto_open_hub: client_auto_open_hub,
                    });
                }
                WireMessage::AdminUnlockResponse { ok, message } => {
                    if ok {
                        in_maint.store(true, Ordering::Relaxed);
                        state.lock().in_maintenance = true;
                        let _ = tx_ui.send(ClientUiEvent::MaintenanceChanged(true));
                    }
                    let _ = tx_ui.send(ClientUiEvent::AuthFeedback { ok, message });
                }
                WireMessage::NetworkConfigGet => {
                    let net_cfg = read_active_lan_network_config(exec_mode);
                    let _ = cipher.send_msg(&mut stream, &WireMessage::NetworkConfigReport(net_cfg));
                }
                WireMessage::NetworkConfigApply {
                    config: req_cfg,
                    dns_only,
                    rollback_timeout_secs,
                } => {
                    let prev_cfg = read_active_lan_network_config(exec_mode);
                    match apply_lan_network_config(exec_mode, &req_cfg, dns_only) {
                        Ok(active_cfg) => {
                            if !dns_only && rollback_timeout_secs > 0 && exec_mode.is_live() {
                                let now_m = monotonic_ms();
                                *pending_net_rollback.lock() = Some((
                                    prev_cfg,
                                    now_m,
                                    now_m + (rollback_timeout_secs as u64) * 1000,
                                ));
                            }
                            let _ = cipher.send_msg(
                                &mut stream,
                                &WireMessage::NetworkConfigResult {
                                    ok: true,
                                    message: if dns_only {
                                        "DNS updated cleanly.".into()
                                    } else {
                                        "IPv4 & DNS updated cleanly.".into()
                                    },
                                    active_config: active_cfg,
                                },
                            );
                        }
                        Err(e) => {
                            let _ = cipher.send_msg(
                                &mut stream,
                                &WireMessage::NetworkConfigResult {
                                    ok: false,
                                    message: e.to_string(),
                                    active_config: prev_cfg,
                                },
                            );
                        }
                    }
                }
                WireMessage::MaintenanceSet { enabled } => {
                    in_maint.store(enabled, Ordering::Relaxed);
                    state.lock().in_maintenance = enabled;
                    let _ = tx_ui.send(ClientUiEvent::MaintenanceChanged(enabled));
                }
                WireMessage::ChatMsg { sender, body, .. } => {
                    let _ = tx_ui.send(ClientUiEvent::ChatReceived { sender, body });
                }
                WireMessage::PowerCmd(action) => {
                    let allow = policy
                        .lock()
                        .as_ref()
                        .map(|p| p.app_allowlist_csv.clone())
                        .unwrap_or_default();
                    crate::service::power::execute_power_action(exec_mode, action, &allow, &journal);
                }
                WireMessage::ScreenStreamControl {
                    enable,
                    max_width,
                    max_height,
                    fps_x10,
                    jpeg_quality,
                    lease_ms,
                } => {
                    let mut sc = stream_cfg.lock();
                    sc.enable = enable;
                    if enable {
                        sc.max_width = max_width.clamp(160, 1920);
                        sc.max_height = max_height.clamp(90, 1080);
                        sc.fps_x10 = fps_x10.clamp(5, 80);
                        sc.jpeg_quality = jpeg_quality.clamp(35, 85);
                        sc.expires_mono_ms = monotonic_ms() + (lease_ms as u64).clamp(1000, 10_000);
                    } else {
                        sc.expires_mono_ms = 0;
                    }
                }
                WireMessage::Pong { server_utc_ms } => {
                    clock_sync.sync(server_utc_ms);
                }
                WireMessage::AppBlacklistSync { blocked_exes } => {
                    *blocked_apps.lock() = blocked_exes;
                }
                WireMessage::LaunchAppCmd { exe_path, args } => {
                    if exec_mode.is_live() && !exe_path.trim().is_empty() {
                        let p = PathBuf::from(exe_path.trim());
                        let _ = crate::service::launcher::spawn_as_interactive_user(&p, &args, None);
                    }
                }
                WireMessage::ProcessListGet => {
                    let procs = crate::service::sys_inspect::collect_running_processes(exec_mode);
                    let _ = cipher.send_msg(&mut stream, &WireMessage::ProcessListReport(procs));
                }
                WireMessage::KillProcessCmd { pid, force } => {
                    let (ok, message) = match crate::service::sys_inspect::kill_process_by_pid(exec_mode, pid, force) {
                        Ok(m) => (true, m),
                        Err(e) => (false, e),
                    };
                    let _ = cipher.send_msg(
                        &mut stream,
                        &WireMessage::KillProcessResult { ok, pid, message },
                    );
                    let fresh = crate::service::sys_inspect::collect_running_processes(exec_mode);
                    let _ = cipher.send_msg(&mut stream, &WireMessage::ProcessListReport(fresh));
                }
                WireMessage::SystemSpecsGet => {
                    let specs = crate::service::sys_inspect::collect_system_specs(exec_mode);
                    let _ = cipher.send_msg(&mut stream, &WireMessage::SystemSpecsReport(specs));
                }
                _ => {}
            },
            Err(AppError::Io(ref e))
                if e.kind() == std::io::ErrorKind::TimedOut
                    || e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

pub fn current_process_ram_mb() -> u32 {
    unsafe {
        use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
        use windows_sys::Win32::System::Threading::GetCurrentProcess;

        let mut pmc: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        pmc.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        if GetProcessMemoryInfo(GetCurrentProcess(), &mut pmc, pmc.cb) != 0 {
            (pmc.WorkingSetSize / (1024 * 1024)) as u32
        } else {
            0
        }
    }
}
