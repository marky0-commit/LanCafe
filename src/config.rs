use crate::error::{AppError, AppResult};
use crate::security::LockExecutionMode;
use parking_lot::Mutex;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, CHACHA20_POLY1305};
use ring::digest::{digest, SHA256};
use ring::hkdf::{KeyType, Salt, HKDF_SHA256};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const APP_VERSION: &str = "1.4.0";
pub const OPEN_HUB_EVENT_GLOBAL: &str = "Global\\LanCafeShowHubEvent";
pub const OPEN_HUB_EVENT_LOCAL: &str = "Local\\LanCafeShowHubEvent";
pub const WM_APP_OPEN_HUB: u32 = 0x8000 + 78; // WM_APP + 78
pub const DEFAULT_UDP_PORT: u16 = 49870;
pub const DEFAULT_TCP_PORT: u16 = 49871;
pub const DEFAULT_HIDDEN_DRIVES_MASK: u32 = 24; // D: (8) + E: (16)
pub const DEFAULT_SECONDS_PER_PESO: i64 = 360; // PHP 1 = 6 minutes (PHP 10 = 60 min)
pub const DEFAULT_ALLOWLIST_CSV: &str =
    "nvcontainer.exe,rtkauduservice64.exe,lghub_agent.exe,vgtray.exe,igfxtray.exe,razercentralservice.exe";
pub const DEFAULT_INSTALL_DIR: &str = r"C:\Program Files\LanCafe";

fn default_install_dir() -> String {
    DEFAULT_INSTALL_DIR.to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppRole {
    Unconfigured,
    Server,
    Client,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub role: AppRole,
    pub cafe_name: String,
    pub station_name: String,
    pub udp_port: u16,
    pub tcp_port: u16,
    pub manual_server_addr: Option<String>,
    pub hidden_drives_mask: u32,
    pub offline_admin_hash: String,
    #[serde(default = "default_install_dir")]
    pub install_dir: String,
    #[serde(default)]
    pub installed: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            role: AppRole::Unconfigured,
            cafe_name: "LanCafe".to_string(),
            station_name: detect_hostname(),
            udp_port: DEFAULT_UDP_PORT,
            tcp_port: DEFAULT_TCP_PORT,
            manual_server_addr: None,
            hidden_drives_mask: DEFAULT_HIDDEN_DRIVES_MASK,
            offline_admin_hash: String::new(),
            install_dir: default_install_dir(),
            installed: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LastServerCache {
    pub ip: String,
    pub tcp_port: u16,
    pub server_pubkey_hex: String,
    pub server_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersistedClientSession {
    pub session_id: String,
    pub hardware_id: String,
    pub mode: String,
    pub user_id: Option<i64>,
    pub display_user: String,
    pub allocated_seconds: i64,
    pub elapsed_seconds: i64,
    pub rate_seconds_per_peso: i64,
    pub min_open_pesos: i64,
    pub paused: bool,
    pub completed_offline: bool,
    pub saved_mono_ms: u64,
    pub synced_utc_ms: i64,
}

#[derive(Debug, Clone)]
pub struct DataPaths {
    pub root: PathBuf,
    pub config_file: PathBuf,
    pub last_server_file: PathBuf,
    pub active_session_file: PathBuf,
    pub policy_backup_file: PathBuf,
    pub db_file: PathBuf,
    pub keys_dir: PathBuf,
    pub exports_dir: PathBuf,
}

impl DataPaths {
    /// Resolves data directory canonically without creating `Downloads\data` for installed systems:
    /// 1. Explicit `--data-dir <path>` override.
    /// 2. `<exe_dir>\data` if `<exe_dir>\data\config.json` already exists.
    /// 3. In `Live` mode (outside `--setup`), checks `HKLM\...\Uninstall\LanCafe\InstallLocation`.
    /// 4. Falls back to `<exe_dir>\data` without creating directories on disk.
    pub fn resolve_for_mode(
        override_dir: Option<&Path>,
        exec_mode: LockExecutionMode,
        force_local_for_setup: bool,
    ) -> AppResult<Self> {
        let root = if let Some(dir) = override_dir {
            dir.to_path_buf()
        } else {
            let exe = std::env::current_exe().map_err(AppError::Io)?;
            let parent = exe
                .parent()
                .ok_or_else(|| AppError::Config("Could not determine executable directory".into()))?;
            let local_data = parent.join("data");
            if local_data.join("config.json").is_file() {
                local_data
            } else if !force_local_for_setup {
                if let Some(inst_dir) = detect_installed_dir_from_registry(exec_mode) {
                    inst_dir.join("data")
                } else {
                    local_data
                }
            } else {
                local_data
            }
        };
        Ok(Self::from_root(root))
    }

    pub fn maintenance_flag_file(&self) -> PathBuf {
        self.root.join("maintenance_active.flag")
    }

    pub fn from_root(root: PathBuf) -> Self {
        Self {
            config_file: root.join("config.json"),
            last_server_file: root.join("last_server.json"),
            active_session_file: root.join("active_session.bin"),
            policy_backup_file: root.join("policy_backup.json"),
            db_file: root.join("lancafe.db"),
            keys_dir: root.join("keys"),
            exports_dir: root.join("exports"),
            root,
        }
    }

    pub fn ensure_dirs(&self) -> AppResult<()> {
        fs::create_dir_all(&self.root)?;
        fs::create_dir_all(&self.keys_dir)?;
        fs::create_dir_all(&self.exports_dir)?;
        Ok(())
    }

    pub fn load_config(&self) -> AppConfig {
        match fs::read_to_string(&self.config_file) {
            Ok(txt) => serde_json::from_str(&txt).unwrap_or_default(),
            Err(_) => AppConfig::default(),
        }
    }

    pub fn save_config(&self, cfg: &AppConfig) -> AppResult<()> {
        self.ensure_dirs()?;
        let json = serde_json::to_string_pretty(cfg)
            .map_err(|e| AppError::Config(format!("Serialize config: {e}")))?;
        atomic_write(&self.config_file, json.as_bytes())
    }

    pub fn load_last_server(&self) -> Option<LastServerCache> {
        let txt = fs::read_to_string(&self.last_server_file).ok()?;
        serde_json::from_str(&txt).ok()
    }

    pub fn save_last_server(&self, cache: &LastServerCache) -> AppResult<()> {
        self.ensure_dirs()?;
        let json = serde_json::to_string_pretty(cache)
            .map_err(|e| AppError::Config(format!("Serialize last_server: {e}")))?;
        atomic_write(&self.last_server_file, json.as_bytes())
    }
}

pub fn detect_installed_dir_from_registry(exec_mode: LockExecutionMode) -> Option<PathBuf> {
    if !exec_mode.is_live() {
        return None;
    }
    use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ};
    use winreg::RegKey;
    let key = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\LanCafe", KEY_READ)
        .ok()?;
    let loc: String = key.get_value("InstallLocation").ok()?;
    let trimmed = loc.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path = PathBuf::from(trimmed);
    if path.join("lancafe.exe").is_file() || path.join("data").join("config.json").is_file() {
        Some(path)
    } else {
        None
    }
}

/// Best-effort cleanup of leftover LAN updater staging files (`lancafe.exe.old`, `lancafe.exe.new`).
pub fn cleanup_old_update_binary() {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let old = dir.join("lancafe.exe.old");
            if old.exists() {
                let _ = fs::remove_file(old);
            }
            let part = dir.join("lancafe.exe.part");
            if part.exists() {
                let _ = fs::remove_file(part);
            }
        }
    }
}

pub fn atomic_write(path: &Path, bytes: &[u8]) -> AppResult<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes)?;
    if path.exists() {
        let _ = fs::remove_file(path);
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

pub fn random_bytes<const N: usize>() -> AppResult<[u8; N]> {
    let rng = SystemRandom::new();
    let mut out = [0u8; N];
    rng.fill(&mut out)
        .map_err(|_| AppError::Crypto("OS CSPRNG failed".into()))?;
    Ok(out)
}

pub fn new_uuid_v4() -> String {
    let mut b = random_bytes::<16>().unwrap_or_else(|_| {
        let now = now_utc_ms() as u128;
        now.to_le_bytes()
    });
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
    )
}

pub fn now_utc_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Tamper-proof Windows monotonic uptime counter (`GetTickCount64`).
/// Immune to changing the Windows system date/time or CMOS clock drift.
pub fn monotonic_ms() -> u64 {
    unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() }
}

/// Anchors the Client's displayed clock and timestamps to the Server's authoritative clock
/// using monotonic elapsed ticks so local clock edits cannot alter displayed or billed time.
#[derive(Debug, Default)]
pub struct ServerClockSync {
    anchor: Mutex<Option<(i64, u64)>>,
}

impl ServerClockSync {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn sync(&self, server_utc_ms: i64) {
        if server_utc_ms > 0 {
            *self.anchor.lock() = Some((server_utc_ms, monotonic_ms()));
        }
    }

    pub fn now_utc_ms(&self) -> i64 {
        self.now_utc_ms_at(monotonic_ms())
    }

    pub fn now_utc_ms_at(&self, mono_now_ms: u64) -> i64 {
        if let Some((srv_ms, mono_anchor)) = *self.anchor.lock() {
            let delta = mono_now_ms.saturating_sub(mono_anchor) as i64;
            srv_ms.saturating_add(delta)
        } else {
            now_utc_ms()
        }
    }

    #[cfg(test)]
    pub fn sync_at(&self, server_utc_ms: i64, mono_ms: u64) {
        *self.anchor.lock() = Some((server_utc_ms, mono_ms));
    }
}

struct OfflineKeyLen32;
impl KeyType for OfflineKeyLen32 {
    fn len(&self) -> usize {
        32
    }
}

const OFFLINE_SESSION_AAD: &[u8] = b"LCF-OFFLINE-V2";

fn derive_offline_session_key(key_seed: &[u8], hw_id: &str) -> AppResult<LessSafeKey> {
    let mut ikm = Vec::with_capacity(key_seed.len() + hw_id.len());
    ikm.extend_from_slice(key_seed);
    ikm.extend_from_slice(hw_id.as_bytes());
    let salt = Salt::new(HKDF_SHA256, b"LanCafe-OfflineSession-AEAD-v2");
    let prk = salt.extract(&ikm);
    let mut key_bytes = [0u8; 32];
    prk.expand(&[b"offline-session"], OfflineKeyLen32)
        .map_err(|_| AppError::Crypto("HKDF expand failed".into()))?
        .fill(&mut key_bytes)
        .map_err(|_| AppError::Crypto("HKDF fill failed".into()))?;
    let unbound = UnboundKey::new(&CHACHA20_POLY1305, &key_bytes)
        .map_err(|_| AppError::Crypto("Offline AEAD key failed".into()))?;
    Ok(LessSafeKey::new(unbound))
}

pub fn save_encrypted_session_state(
    path: &Path,
    key_seed: &[u8],
    hw_id: &str,
    sess: &PersistedClientSession,
) -> AppResult<()> {
    let key = derive_offline_session_key(key_seed, hw_id)?;
    let nonce_bytes = random_bytes::<12>()?;
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);
    let mut buf = bincode::serialize(sess)
        .map_err(|e| AppError::Crypto(format!("Serialize offline session: {e}")))?;
    key.seal_in_place_append_tag(nonce, Aad::from(OFFLINE_SESSION_AAD), &mut buf)
        .map_err(|_| AppError::Crypto("Offline session seal failed".into()))?;
    let mut out = Vec::with_capacity(12 + buf.len());
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&buf);
    atomic_write(path, &out)
}

pub fn load_encrypted_session_state(
    path: &Path,
    key_seed: &[u8],
    hw_id: &str,
) -> AppResult<Option<PersistedClientSession>> {
    if !path.exists() {
        return Ok(None);
    }
    let raw = fs::read(path)?;
    if raw.len() < 12 + 16 {
        return Ok(None);
    }
    let key = derive_offline_session_key(key_seed, hw_id)?;
    let mut nonce_bytes = [0u8; 12];
    nonce_bytes.copy_from_slice(&raw[..12]);
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);
    let mut ct = raw[12..].to_vec();
    let plain = key
        .open_in_place(nonce, Aad::from(OFFLINE_SESSION_AAD), &mut ct)
        .map_err(|_| AppError::Auth("Offline session file tampered or key mismatch".into()))?;
    let parsed: PersistedClientSession = bincode::deserialize(plain)
        .map_err(|e| AppError::Crypto(format!("Deserialize offline session: {e}")))?;
    if parsed.hardware_id != hw_id {
        return Err(AppError::Auth("Offline session hardware ID mismatch".into()));
    }
    Ok(Some(parsed))
}

pub fn clear_encrypted_session_state(path: &Path) {
    if path.exists() {
        let _ = fs::remove_file(path);
    }
}

/// Persistent single-instance guard backed by a Windows Named Mutex (`Global\LanCafeClientInstance`).
pub struct SingleInstanceGuard(windows_sys::Win32::Foundation::HANDLE);
unsafe impl Send for SingleInstanceGuard {}
unsafe impl Sync for SingleInstanceGuard {}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = windows_sys::Win32::Foundation::CloseHandle(self.0);
            }
            self.0 = std::ptr::null_mut();
        }
    }
}

/// Acquires `Global\LanCafeClientInstance` (falling back to `Local\...` if Global is restricted).
/// Always succeeds in `SimulatedHeadless` so multi-client loopback tests can run in one process.
pub fn acquire_client_single_instance(exec_mode: LockExecutionMode) -> Option<SingleInstanceGuard> {
    if !exec_mode.is_live() {
        return Some(SingleInstanceGuard(std::ptr::null_mut()));
    }
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;

    for name in [r"Global\LanCafeClientInstance", r"Local\LanCafeClientInstance"] {
        let w: Vec<u16> = OsStr::new(name).encode_wide().chain(std::iter::once(0)).collect();
        unsafe {
            let h = CreateMutexW(std::ptr::null(), 1, w.as_ptr());
            if !h.is_null() {
                if GetLastError() == ERROR_ALREADY_EXISTS {
                    let _ = CloseHandle(h);
                    return None;
                }
                return Some(SingleInstanceGuard(h));
            }
        }
    }
    None
}

pub fn detect_machine_guid() -> String {
    use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY};
    use winreg::RegKey;
    if let Ok(key) = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(r"SOFTWARE\Microsoft\Cryptography", KEY_READ | KEY_WOW64_64KEY)
    {
        if let Ok(guid) = key.get_value::<String, _>("MachineGuid") {
            let trimmed = guid.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }
    detect_hostname()
}

/// Persistent machine identity combining Windows `MachineGuid` + primary MAC address.
pub fn compute_hardware_id(mac: &str, test_instance_salt: Option<&str>) -> String {
    let guid = detect_machine_guid().to_ascii_lowercase();
    let mac_norm = mac.trim().to_ascii_uppercase();
    let salt = test_instance_salt.unwrap_or("");
    let raw = format!("LANCAFE-HWID-V2:{guid}:{mac_norm}:{salt}");
    let d = digest(&SHA256, raw.as_bytes());
    hex::encode(&d.as_ref()[..16])
}

pub fn hash_password(password: &str) -> AppResult<String> {
    use argon2::{Argon2, Params};
    use password_hash::{PasswordHasher, SaltString};

    let salt_raw = random_bytes::<16>()?;
    let salt = SaltString::encode_b64(&salt_raw)
        .map_err(|e| AppError::Crypto(format!("Salt encode error: {e}")))?;
    // Lightweight Argon2id parameters tuned for <100MB RAM budget while staying strong
    let params = Params::new(19_456, 2, 1, None)
        .map_err(|e| AppError::Crypto(format!("Argon2 params error: {e}")))?;
    let argon2 = Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params);
    let hash = argon2
        .hash_password(password.as_bytes(), &salt)
        .map_err(|e| AppError::Crypto(format!("Password hash error: {e}")))?;
    Ok(hash.to_string())
}

pub fn verify_password(password: &str, phc_hash: &str) -> bool {
    use argon2::Argon2;
    use password_hash::{PasswordHash, PasswordVerifier};

    let Ok(parsed) = PasswordHash::new(phc_hash) else {
        return false;
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

pub fn detect_hostname() -> String {
    std::env::var("COMPUTERNAME")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "PC-01".to_string())
}

pub fn detect_primary_mac() -> String {
    unsafe {
        use windows_sys::Win32::NetworkManagement::IpHelper::{
            GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH,
        };
        use windows_sys::Win32::Networking::WinSock::AF_INET;

        let mut buf_len: u32 = 16384;
        let mut buf = vec![0u8; buf_len as usize];
        let ret = GetAdaptersAddresses(
            AF_INET as u32,
            0,
            std::ptr::null_mut(),
            buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH,
            &mut buf_len,
        );
        if ret == 0 {
            let mut ptr = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
            while !ptr.is_null() {
                let adapter = &*ptr;
                if adapter.PhysicalAddressLength == 6 {
                    let m = &adapter.PhysicalAddress;
                    let candidate = format!(
                        "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
                        m[0], m[1], m[2], m[3], m[4], m[5]
                    );
                    if candidate != "00:00:00:00:00:00" && adapter.IfType != 24 {
                        return candidate;
                    }
                }
                ptr = adapter.Next;
            }
        }
    }
    "00:00:00:00:00:00".to_string()
}

pub fn detect_local_ipv4() -> String {
    std::net::UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| {
            let _ = s.connect("192.0.2.1:80");
            s.local_addr()
        })
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| "127.0.0.1".to_string())
}

pub fn format_duration_hms(seconds: i64) -> String {
    let s = seconds.max(0);
    let h = s / 3600;
    let m = (s % 3600) / 60;
    let sec = s % 60;
    format!("{h:02}:{m:02}:{sec:02}")
}

pub fn format_pesos(centavos: i64) -> String {
    let sign = if centavos < 0 { "-" } else { "" };
    let abs = centavos.unsigned_abs();
    let pesos = abs / 100;
    let cents = abs % 100;
    if cents == 0 {
        format!("{sign}₱{pesos}")
    } else {
        format!("{sign}₱{pesos}.{cents:02}")
    }
}

pub fn format_pesos_exact(centavos: i64) -> String {
    let sign = if centavos < 0 { "-" } else { "" };
    let abs = centavos.unsigned_abs();
    format!("{sign}₱{}.{:02}", abs / 100, abs % 100)
}

/// Creates the auto-reset named event listened to by the running Client agent for `LanCafe Games.lnk --open-hub`.
/// Uses a permissive NULL DACL in `Live` mode so even an un-elevated interactive desktop process can signal
/// an event created by a `SYSTEM`-token agent.
pub fn create_open_hub_listener_event(exec_mode: LockExecutionMode) -> Option<isize> {
    if !exec_mode.is_live() {
        return None;
    }
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    unsafe {
        use windows_sys::Win32::Security::{
            InitializeSecurityDescriptor, SetSecurityDescriptorDacl, SECURITY_ATTRIBUTES,
            SECURITY_DESCRIPTOR,
        };
        use windows_sys::Win32::System::Threading::CreateEventW;
        const SD_REVISION: u32 = 1;

        let mut sd: SECURITY_DESCRIPTOR = std::mem::zeroed();
        let mut sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: std::ptr::null_mut(),
            bInheritHandle: 0,
        };
        if InitializeSecurityDescriptor(&mut sd as *mut _ as *mut _, SD_REVISION) != 0
            && SetSecurityDescriptorDacl(&mut sd as *mut _ as *mut _, 1, std::ptr::null(), 0) != 0
        {
            sa.lpSecurityDescriptor = &mut sd as *mut _ as *mut _;
        }
        let sa_ptr = if sa.lpSecurityDescriptor.is_null() {
            std::ptr::null()
        } else {
            &sa as *const _
        };

        for name in [OPEN_HUB_EVENT_GLOBAL, OPEN_HUB_EVENT_LOCAL] {
            let w: Vec<u16> = OsStr::new(name).encode_wide().chain(std::iter::once(0)).collect();
            let h = CreateEventW(sa_ptr, 0, 0, w.as_ptr());
            if !h.is_null() {
                return Some(h as isize);
            }
        }
        None
    }
}

/// Non-blocking poll for `--open-hub` IPC signal.
pub fn poll_open_hub_event(handle: Option<isize>) -> bool {
    let Some(h) = handle else {
        return false;
    };
    if h == 0 {
        return false;
    }
    unsafe {
        use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
        use windows_sys::Win32::System::Threading::WaitForSingleObject;
        WaitForSingleObject(h as _, 0) == WAIT_OBJECT_0
    }
}

/// Releases the `--open-hub` listener event handle cleanly on shutdown.
pub fn close_open_hub_event(handle: Option<isize>) {
    if let Some(h) = handle {
        if h != 0 {
            unsafe {
                let _ = windows_sys::Win32::Foundation::CloseHandle(h as _);
            }
        }
    }
}

/// Signals the running LanCafe Client agent to show and focus the **Client Hub** window.
/// Used by the safe Desktop shortcut `LanCafe Games.lnk` (`lancafe.exe --open-hub`).
pub fn signal_open_client_hub(exec_mode: LockExecutionMode) -> bool {
    if !exec_mode.is_live() {
        return true;
    }
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    let mut signaled = false;
    unsafe {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{OpenEventW, SetEvent, EVENT_MODIFY_STATE};
        use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW};

        for name in [OPEN_HUB_EVENT_GLOBAL, OPEN_HUB_EVENT_LOCAL] {
            let w: Vec<u16> = OsStr::new(name).encode_wide().chain(std::iter::once(0)).collect();
            let h = OpenEventW(EVENT_MODIFY_STATE, 0, w.as_ptr());
            if !h.is_null() {
                if SetEvent(h) != 0 {
                    signaled = true;
                }
                let _ = CloseHandle(h);
                if signaled {
                    break;
                }
            }
        }

        let cls: Vec<u16> = OsStr::new("LanCafeMinimalPill")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let hwnd = FindWindowW(cls.as_ptr(), std::ptr::null());
        if !hwnd.is_null() {
            if PostMessageW(hwnd, WM_APP_OPEN_HUB, 0, 0) != 0 {
                signaled = true;
            }
        }
    }
    signaled
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_clock_sync_uses_monotonic_deltas() {
        let sync = ServerClockSync::new();
        sync.sync_at(1_700_000_000_000, 10_000);
        assert_eq!(sync.now_utc_ms_at(10_000), 1_700_000_000_000);
        assert_eq!(sync.now_utc_ms_at(70_000), 1_700_000_060_000);
        // Backwards monotonic jump clamps safely at 0 delta
        assert_eq!(sync.now_utc_ms_at(5_000), 1_700_000_000_000);
    }

    #[test]
    fn encrypted_offline_session_roundtrip_and_tamper_rejected() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(".build_tmp")
            .join(format!("offline_sess_{}", new_uuid_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("active_session.bin");
        let seed = [42u8; 32];
        let hw = "hwid_test_pc01";
        let sess = PersistedClientSession {
            session_id: "sess-123".into(),
            hardware_id: hw.into(),
            mode: "prepaid".into(),
            user_id: None,
            display_user: "Guest".into(),
            allocated_seconds: 3600,
            elapsed_seconds: 125,
            rate_seconds_per_peso: 360,
            min_open_pesos: 1,
            paused: false,
            completed_offline: false,
            saved_mono_ms: 50_000,
            synced_utc_ms: 1_700_000_000_000,
        };
        save_encrypted_session_state(&path, &seed, hw, &sess).unwrap();
        let loaded = load_encrypted_session_state(&path, &seed, hw).unwrap().unwrap();
        assert_eq!(loaded.elapsed_seconds, 125);
        assert_eq!(loaded.allocated_seconds, 3600);
        assert!(load_encrypted_session_state(&path, &seed, "wrong_hwid").is_err());

        // Flip 1 byte -> must fail AEAD auth
        let mut bytes = fs::read(&path).unwrap();
        bytes[15] ^= 0x55;
        fs::write(&path, bytes).unwrap();
        assert!(load_encrypted_session_state(&path, &seed, hw).is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn open_hub_ipc_is_safe_noop_in_headless_mode() {
        assert!(create_open_hub_listener_event(LockExecutionMode::SimulatedHeadless).is_none());
        assert!(!poll_open_hub_event(None));
        assert!(signal_open_client_hub(LockExecutionMode::SimulatedHeadless));
    }

    #[test]
    fn canonical_data_paths_do_not_create_uninstalled_dirs() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(".build_tmp")
            .join(format!("uninstalled_resolve_{}", new_uuid_v4()));
        let override_data = dir.join("data");
        assert!(!override_data.exists());
        let p = DataPaths::resolve_for_mode(
            Some(&override_data),
            LockExecutionMode::SimulatedHeadless,
            false,
        )
        .unwrap();
        let cfg = p.load_config();
        assert!(!cfg.installed);
        assert!(!override_data.exists(), "Resolving or loading default config must NOT create data/");
        assert!(!dir.exists());
    }
}
