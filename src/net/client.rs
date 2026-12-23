use crate::config::{detect_primary_mac, now_utc_ms, verify_password, AppConfig, DataPaths, LastServerCache};
use crate::error::{AppError, AppResult};
use crate::net::crypto::{
    build_handshake_transcript, read_plain_frame, verify_ed25519, write_plain_frame, EphemeralDh,
    IdentityKey,
};
use crate::net::discovery::discover_server;
use crate::net::protocol::{
    ClientAuthProof, ClientHello, ClientPolicyPayload, ServerWelcome, StopReason, WireMessage,
};
use crate::net::PROTO_VERSION;
use crate::security::cleanup::execute_session_end_cleanup;
use crate::security::os_detect::detect_windows_version;
use crate::security::{LockExecutionMode, SecurityAction, SecurityJournal};
use crossbeam_channel::{unbounded, Receiver, Sender};
use parking_lot::Mutex;
use std::net::{Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub enum ClientUiEvent {
    ConnectionChanged { connected: bool, server_label: String },
    PolicyUpdated(ClientPolicyPayload),
    SessionChanged(ClientSessionSnapshot),
    LowTimeToast { remaining_seconds: i64 },
    ChatReceived { sender: String, body: String },
    AuthFeedback { ok: bool, message: String },
    MaintenanceChanged(bool),
}

#[derive(Debug, Clone, Default)]
pub struct ClientSessionSnapshot {
    pub active: bool,
    pub session_id: Option<String>,
    pub mode: String,
    pub display_user: String,
    pub allocated_seconds: i64,
    pub elapsed_seconds: i64,
    pub rate_seconds_per_peso: i64,
    pub min_open_pesos: i64,
    pub paused: bool,
    pub in_maintenance: bool,
    pub disconnect_locked: bool,
    pub last_stop_reason: Option<StopReason>,
}

impl ClientSessionSnapshot {
    pub fn remaining_seconds(&self) -> i64 {
        (self.allocated_seconds - self.elapsed_seconds).max(0)
    }
}

#[derive(Clone)]
#[allow(dead_code)]
pub struct LanClient {
    pub tx_out: Sender<WireMessage>,
    pub rx_ui: Receiver<ClientUiEvent>,
    pub state: Arc<Mutex<ClientSessionSnapshot>>,
    pub policy: Arc<Mutex<Option<ClientPolicyPayload>>>,
    pub journal: SecurityJournal,
    pub stop: Arc<AtomicBool>,
    pub connected: Arc<AtomicBool>,
}

impl LanClient {
    pub fn start(
        cfg: AppConfig,
        paths: DataPaths,
        exec_mode: LockExecutionMode,
        direct_discovery_ip: Option<Ipv4Addr>,
        journal: SecurityJournal,
    ) -> AppResult<Self> {
        paths.ensure_dirs()?;
        let key_path = paths.keys_dir.join("client_ed25519.pkcs8");
        let identity = if matches!(exec_mode, LockExecutionMode::SimulatedHeadless) && paths.root.exists() {
            IdentityKey::load_or_generate(&key_path)?
        } else {
            IdentityKey::load_or_generate(&key_path)?
        };
        let (tx_out, rx_out) = unbounded::<WireMessage>();
        let (tx_ui, rx_ui) = unbounded::<ClientUiEvent>();
        let state = Arc::new(Mutex::new(ClientSessionSnapshot::default()));
        let policy = Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));
        let connected = Arc::new(AtomicBool::new(false));

        let st_c = state.clone();
        let pol_c = policy.clone();
        let stop_c = stop.clone();
        let conn_c = connected.clone();
        let j_c = journal.clone();

        thread::Builder::new()
            .name("lancafe-client-net".into())
            .spawn(move || {
                client_loop(
                    cfg,
                    paths,
                    identity,
                    exec_mode,
                    direct_discovery_ip,
                    rx_out,
                    tx_ui,
                    st_c,
                    pol_c,
                    j_c,
                    stop_c,
                    conn_c,
                );
            })
            .map_err(|e| AppError::Net(format!("Spawn client thread: {e}")))?;

        Ok(Self {
            tx_out,
            rx_ui,
            state,
            policy,
            journal,
            stop,
            connected,
        })
    }

    pub fn send(&self, msg: WireMessage) {
        let _ = self.tx_out.send(msg);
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
    exec_mode: LockExecutionMode,
    direct_discovery_ip: Option<Ipv4Addr>,
    rx_out: Receiver<WireMessage>,
    tx_ui: Sender<ClientUiEvent>,
    state: Arc<Mutex<ClientSessionSnapshot>>,
    policy: Arc<Mutex<Option<ClientPolicyPayload>>>,
    journal: SecurityJournal,
    stop: Arc<AtomicBool>,
    connected: Arc<AtomicBool>,
) {
    let mut disconnected_since: Option<Instant> = None;
    let mut backoff_ms: u64 = 300;
    let os_build = detect_windows_version().build;
    let mac = if exec_mode.is_live() {
        detect_primary_mac()
    } else {
        "02:00:00:00:00:01".to_string()
    };

    while !stop.load(Ordering::Relaxed) {
        // 1. Resolve target Server address (manual -> UDP discovery -> cached last_server.json)
        let target: Option<(SocketAddr, Option<String>)> = if let Some(ref manual) = cfg.manual_server_addr {
            manual
                .to_socket_addrs()
                .ok()
                .and_then(|mut it| it.next())
                .map(|a| (a, paths.load_last_server().map(|c| c.server_pubkey_hex)))
        } else if let Some(found) = discover_server(cfg.udp_port, direct_discovery_ip, Duration::from_millis(600)) {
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
            backoff_ms = (backoff_ms * 2).min(5000);
            continue;
        };

        match connect_and_run(
            addr,
            pinned_pub_hex,
            &cfg,
            &paths,
            &identity,
            &mac,
            os_build,
            exec_mode,
            &rx_out,
            &tx_ui,
            &state,
            &policy,
            &journal,
            &stop,
            &connected,
        ) {
            Ok(()) => {
                backoff_ms = 300;
                disconnected_since = None;
            }
            Err(_) => {
                connected.store(false, Ordering::Relaxed);
                let _ = tx_ui.send(ClientUiEvent::ConnectionChanged {
                    connected: false,
                    server_label: "Reconnecting...".into(),
                });
                let now_i = Instant::now();
                let since = *disconnected_since.get_or_insert(now_i);
                let grace = policy
                    .lock()
                    .as_ref()
                    .map(|p| p.disconnect_grace_seconds.max(10) as u64)
                    .unwrap_or(60);
                if now_i.duration_since(since).as_secs() >= grace {
                    let mut snap = state.lock();
                    if snap.active && !snap.in_maintenance {
                        snap.paused = true;
                        snap.disconnect_locked = true;
                        journal.record(SecurityAction::LockOverlayShown {
                            reason: "disconnect_grace_exceeded".into(),
                        });
                        let _ = tx_ui.send(ClientUiEvent::SessionChanged(snap.clone()));
                    }
                }
                thread::sleep(Duration::from_millis(backoff_ms));
                backoff_ms = (backoff_ms * 2).min(5000);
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
    os_build: u32,
    exec_mode: LockExecutionMode,
    rx_out: &Receiver<WireMessage>,
    tx_ui: &Sender<ClientUiEvent>,
    state: &Arc<Mutex<ClientSessionSnapshot>>,
    policy: &Arc<Mutex<Option<ClientPolicyPayload>>>,
    journal: &SecurityJournal,
    stop: &Arc<AtomicBool>,
    connected: &Arc<AtomicBool>,
) -> AppResult<()> {
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(3))?;
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));

    let dh = EphemeralDh::new()?;
    let client_x_pub = dh.pub_bytes;
    let client_ed_pub = identity.public_key_bytes();

    let hello = ClientHello {
        proto_ver: PROTO_VERSION,
        terminal_id: identity.terminal_id(),
        display_name: cfg.station_name.clone(),
        mac_address: mac.to_string(),
        os_build,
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

    let mut last_hb = Instant::now() - Duration::from_secs(10);
    let mut last_tick = Instant::now();

    while !stop.load(Ordering::Relaxed) {
        // Handle outgoing messages (with local offline fallback for AdminUnlock if needed later)
        while let Ok(msg) = rx_out.try_recv() {
            if let WireMessage::AdminUnlockRequest { ref password } = msg {
                if !cfg.offline_admin_hash.is_empty() && verify_password(password, &cfg.offline_admin_hash) {
                    // Also notify server if online so server stays synced
                    let _ = cipher.send_msg(&mut stream, &msg);
                    continue;
                }
            }
            cipher.send_msg(&mut stream, &msg)?;
        }

        // Send Heartbeat every 5s
        if last_hb.elapsed() >= Duration::from_secs(5) {
            last_hb = Instant::now();
            let (is_locked, in_maint) = {
                let s = state.lock();
                (!s.active || s.paused, s.in_maintenance)
            };
            cipher.send_msg(
                &mut stream,
                &WireMessage::Heartbeat {
                    ram_mb: current_process_ram_mb(),
                    is_locked,
                    in_maintenance: in_maint,
                },
            )?;
        }

        // Local monotonic 1 Hz display tick (immune to Windows system clock changes)
        if last_tick.elapsed() >= Duration::from_secs(1) {
            last_tick = Instant::now();
            let mut s = state.lock();
            if s.active && !s.paused && !s.in_maintenance {
                s.elapsed_seconds += 1;
                let _ = tx_ui.send(ClientUiEvent::SessionChanged(s.clone()));
            }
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
                    ..
                } => {
                    let mut s = state.lock();
                    s.active = session_id.is_some();
                    s.session_id = session_id;
                    s.mode = mode;
                    s.display_user = display_user;
                    s.allocated_seconds = allocated_seconds;
                    s.elapsed_seconds = elapsed_seconds;
                    s.rate_seconds_per_peso = rate_seconds_per_peso;
                    s.min_open_pesos = min_open_pesos;
                    s.paused = paused;
                    s.in_maintenance = in_maintenance;
                    s.disconnect_locked = false;
                    let _ = tx_ui.send(ClientUiEvent::SessionChanged(s.clone()));
                }
                WireMessage::SessionStart {
                    session_id,
                    mode,
                    display_user,
                    allocated_seconds,
                    rate_seconds_per_peso,
                    min_open_pesos,
                    ..
                } => {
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
                    s.disconnect_locked = false;
                    s.last_stop_reason = None;
                    journal.record(SecurityAction::LockOverlayHidden);
                    let _ = tx_ui.send(ClientUiEvent::SessionChanged(s.clone()));
                }
                WireMessage::SessionTopUp { new_allocated_seconds, .. } => {
                    let mut s = state.lock();
                    s.allocated_seconds = new_allocated_seconds;
                    let _ = tx_ui.send(ClientUiEvent::SessionChanged(s.clone()));
                }
                WireMessage::SessionPause { paused, .. } => {
                    let mut s = state.lock();
                    s.paused = paused;
                    let _ = tx_ui.send(ClientUiEvent::SessionChanged(s.clone()));
                }
                WireMessage::SessionStop { reason, .. } => {
                    let (close_launchers, allowlist) = {
                        let p = policy.lock();
                        (
                            p.as_ref().map(|x| x.close_launchers_on_end).unwrap_or(true),
                            p.as_ref().map(|x| x.app_allowlist_csv.clone()).unwrap_or_default(),
                        )
                    };
                    execute_session_end_cleanup(exec_mode, close_launchers, &allowlist, &journal);
                    journal.record(SecurityAction::LockOverlayShown {
                        reason: format!("{reason:?}"),
                    });
                    let mut s = state.lock();
                    s.active = false;
                    s.session_id = None;
                    s.paused = false;
                    s.elapsed_seconds = 0;
                    s.allocated_seconds = 0;
                    s.last_stop_reason = Some(reason);
                    let _ = tx_ui.send(ClientUiEvent::SessionChanged(s.clone()));
                }
                WireMessage::LowTimeWarning { remaining_seconds } => {
                    let _ = tx_ui.send(ClientUiEvent::LowTimeToast { remaining_seconds });
                }
                WireMessage::MemberLoginResponse { ok, message, .. } => {
                    let _ = tx_ui.send(ClientUiEvent::AuthFeedback { ok, message });
                }
                WireMessage::RedeemVoucherResponse { ok, message, .. } => {
                    let _ = tx_ui.send(ClientUiEvent::AuthFeedback { ok, message });
                }
                WireMessage::AdminUnlockResponse { ok, message } => {
                    if ok {
                        state.lock().in_maintenance = true;
                        let _ = tx_ui.send(ClientUiEvent::MaintenanceChanged(true));
                    }
                    let _ = tx_ui.send(ClientUiEvent::AuthFeedback { ok, message });
                }
                WireMessage::MaintenanceSet { enabled } => {
                    state.lock().in_maintenance = enabled;
                    let _ = tx_ui.send(ClientUiEvent::MaintenanceChanged(enabled));
                }
                WireMessage::ChatMsg { sender, body, .. } => {
                    let _ = tx_ui.send(ClientUiEvent::ChatReceived { sender, body });
                }
                WireMessage::PowerCmd(action) => {
                    crate::service::power::execute_power_action(exec_mode, action, &journal);
                }
                WireMessage::Pong { .. } => {
                    let _ = now_utc_ms();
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
