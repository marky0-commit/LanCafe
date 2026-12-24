use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientNetworkConfig {
    pub adapter_name: String,
    pub dhcp_ip: bool,
    pub ip_address: String,
    pub subnet_mask: String,
    pub gateway: String,
    pub dhcp_dns: bool,
    pub dns_primary: String,
    pub dns_secondary: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteProcessInfo {
    pub pid: u32,
    pub name: String,
    pub window_title: String,
    pub ram_mb: u32,
    pub is_user_app: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriveHealthInfo {
    pub letter: String, // e.g. "C:"
    pub label: String,
    pub total_gb: u32,
    pub free_gb: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientSystemSpecs {
    pub cpu_name: String,
    pub cpu_cores: u32,
    pub gpu_name: String,
    pub gpu_vram_mb: u32,
    pub ram_total_mb: u32,
    pub ram_used_mb: u32,
    pub motherboard: String,
    pub os_label: String,
    pub display_mode: String,
    pub uptime_seconds: u64,
    pub drives: Vec<DriveHealthInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppCatalogEntry {
    pub id: i64,
    pub name: String,
    pub category: String,
    pub exe_path: String,
    pub args: String,
    pub sort_order: i64,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveryPacket {
    pub magic: [u8; 4],
    pub proto_ver: u16,
    pub kind: DiscoveryKind,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum DiscoveryKind {
    ClientDiscover { nonce: [u8; 8] },
    ServerAnnounce {
        nonce: [u8; 8],
        server_name: String,
        tcp_port: u16,
        server_pubkey_fp: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClientHello {
    pub proto_ver: u16,
    pub terminal_id: String,
    pub hardware_id: String,
    pub display_name: String,
    pub mac_address: String,
    pub os_build: u32,
    pub client_version: String,
    pub client_ed_pub: [u8; 32],
    pub client_x_pub: [u8; 32],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerWelcome {
    pub proto_ver: u16,
    pub server_ed_pub: [u8; 32],
    pub server_x_pub: [u8; 32],
    pub server_sig: Vec<u8>,
    pub terminal_id: String,
    pub assigned_name: String,
    pub approved: bool,
    pub cafe_name: String,
    pub server_utc_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClientAuthProof {
    pub client_sig: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StopReason {
    ZeroTime,
    CashierStop,
    MemberLogout,
    GuestEnd,
    Transferred,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PowerAction {
    Reboot,
    Shutdown,
    CloseAllApps,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClientPolicyPayload {
    pub cafe_name: String,
    pub block_task_manager: bool,
    pub block_control_panel_settings: bool,
    pub block_regedit_shells: bool,
    pub hide_game_drives_enabled: bool,
    pub hidden_drives_mask: u32,
    pub block_alt_tab_when_active: bool,
    pub allow_guest_self_end: bool,
    pub close_launchers_on_end: bool,
    pub timer_time_only_mode: bool,
    pub low_time_audio_chime: bool,
    pub idle_shutdown_enabled: bool,
    pub idle_shutdown_minutes: i64,
    pub disconnect_grace_seconds: i64,
    pub seconds_per_peso: i64,
    pub min_open_pesos: i64,
    pub app_allowlist_csv: String,
    pub app_catalog: Vec<AppCatalogEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClientSessionReport {
    pub session_id: String,
    pub mode: String,
    pub user_id: Option<i64>,
    pub display_user: String,
    pub allocated_seconds: i64,
    pub elapsed_seconds: i64,
    pub rate_seconds_per_peso: i64,
    pub min_open_pesos: i64,
    pub paused: bool,
    pub completed_offline: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum WireMessage {
    PolicyUpdate(ClientPolicyPayload),
    ClientReconcile(Option<ClientSessionReport>),
    SessionSync {
        session_id: Option<String>,
        mode: String,
        display_user: String,
        allocated_seconds: i64,
        elapsed_seconds: i64,
        rate_seconds_per_peso: i64,
        min_open_pesos: i64,
        paused: bool,
        in_maintenance: bool,
        server_utc_ms: i64,
    },
    SessionStart {
        session_id: String,
        mode: String,
        display_user: String,
        allocated_seconds: i64,
        rate_seconds_per_peso: i64,
        min_open_pesos: i64,
        server_utc_ms: i64,
    },
    SessionTopUp {
        session_id: String,
        added_seconds: i64,
        new_allocated_seconds: i64,
    },
    SessionTimeAdjust {
        session_id: String,
        new_allocated_seconds: i64,
        new_elapsed_seconds: i64,
        server_utc_ms: i64,
    },
    SessionPause {
        session_id: String,
        paused: bool,
        server_utc_ms: i64,
    },
    SessionStop {
        session_id: String,
        reason: StopReason,
    },
    LowTimeWarning {
        remaining_seconds: i64,
    },
    MemberLoginRequest {
        username: String,
        password: String,
    },
    MemberLoginResponse {
        ok: bool,
        message: String,
        balance_centavos: i64,
    },
    MemberLogoutRequest {
        session_id: String,
    },
    RedeemVoucherRequest {
        code: String,
    },
    RedeemVoucherResponse {
        ok: bool,
        message: String,
        allocated_seconds: i64,
    },
    GuestEndRequest {
        session_id: String,
    },
    AdminUnlockRequest {
        password: String,
    },
    AdminUnlockResponse {
        ok: bool,
        message: String,
    },
    MaintenanceSet {
        enabled: bool,
    },
    ChatMsg {
        sender: String,
        body: String,
        sent_utc_ms: i64,
    },
    PowerCmd(PowerAction),
    ScreenStreamControl {
        enable: bool,
        max_width: u16,
        max_height: u16,
        fps_x10: u8,
        jpeg_quality: u8,
        lease_ms: u32,
    },
    ScreenFrame {
        width: u16,
        height: u16,
        jpeg_bytes: Vec<u8>,
        captured_utc_ms: i64,
    },
    RenameStation {
        new_display_name: String,
        sync_windows_hostname: bool,
    },
    UpdateOffer {
        update_id: String,
        version: String,
        total_size: u32,
        sha256_hex: String,
        server_sig: Vec<u8>,
    },
    UpdateChunk {
        update_id: String,
        offset: u32,
        data: Vec<u8>,
    },
    UpdateComplete {
        update_id: String,
    },
    UpdateStatus {
        version: String,
        state: String,
        progress_pct: u8,
        message: String,
    },
    Heartbeat {
        ram_mb: u32,
        is_locked: bool,
        in_maintenance: bool,
    },
    Pong {
        server_utc_ms: i64,
    },
    // --- v1.4 extensions (appended strictly at end for v1.3.0 wire compatibility) ---
    PolicyExtV14 {
        client_desktop_widget_mode: bool,
        client_auto_open_hub: bool,
    },
    ClientMaintenanceSync {
        in_maintenance: bool,
    },
    RedeemCodeRequest {
        code: String,
        session_id: Option<String>,
    },
    RedeemCodeResponse {
        ok: bool,
        message: String,
        added_seconds: i64,
        new_balance_centavos: Option<i64>,
    },
    // --- v1.4.1 extension (appended strictly at end for v1.3/v1.4.0 wire compatibility) ---
    ClientBuildReport {
        version: String,
        build_id: String,
        update_state: String, // "idle" | "succeeded" | "failed"
        error_code: Option<String>,
    },
    // --- v1.6.0 extensions (appended strictly at end for v1.4/v1.5 wire compatibility) ---
    NetworkConfigGet,
    NetworkConfigReport(ClientNetworkConfig),
    NetworkConfigApply {
        config: ClientNetworkConfig,
        dns_only: bool,
        rollback_timeout_secs: u16,
    },
    NetworkConfigResult {
        ok: bool,
        message: String,
        active_config: ClientNetworkConfig,
    },
    // --- v1.8.0 extensions (appended strictly at end for v1.5/v1.6/v1.7 wire compatibility) ---
    AppBlacklistSync {
        blocked_exes: Vec<String>,
    },
    ClientAppsReport {
        apps: Vec<AppCatalogEntry>,
    },
    LaunchAppCmd {
        exe_path: String,
        args: String,
    },
    ProcessListGet,
    ProcessListReport(Vec<RemoteProcessInfo>),
    KillProcessCmd {
        pid: u32,
        force: bool,
    },
    KillProcessResult {
        ok: bool,
        pid: u32,
        message: String,
    },
    SystemSpecsGet,
    SystemSpecsReport(ClientSystemSpecs),
}
