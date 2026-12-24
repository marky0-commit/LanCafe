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

pub const APP_VERSION: &str = "1.8.0-beta";
pub const SERVER_EXE_NAME: &str = "LanCafeServer.exe";
pub const CLIENT_EXE_NAME: &str = "LanCafeClient.exe";
pub const SETUP_EXE_NAME: &str = "LanCafe-Setup.exe";
pub const LEGACY_EXE_NAME: &str = "lancafe.exe";
pub const SERVER_WINDOW_TITLE: &str = "LanCafe Server Console";
pub const SERVER_MUTEX_GLOBAL: &str = "Global\\LanCafeServerInstance";
pub const OPEN_HUB_EVENT_GLOBAL: &str = "Global\\LanCafeShowHubEvent";
pub const OPEN_HUB_EVENT_LOCAL: &str = "Local\\LanCafeShowHubEvent";
pub const WM_APP_OPEN_HUB: u32 = 0x8000 + 78; // WM_APP + 78

/// Cached 16-hex-char SHA-256 build fingerprint of the currently running executable.
pub fn compute_self_build_id() -> String {
    static BUILD_ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    BUILD_ID
        .get_or_init(|| {
            if let Ok(exe) = std::env::current_exe() {
                if let Ok(bytes) = fs::read(&exe) {
                    let h = digest(&SHA256, &bytes);
                    return hex::encode(&h.as_ref()[..8]);
                }
            }
            format!("v{APP_VERSION}")
        })
        .clone()
}

/// Computes the 16-hex-char SHA-256 build fingerprint of any payload bytes (matches `compute_self_build_id`).
pub fn build_id_from_bytes(bytes: &[u8]) -> String {
    let h = digest(&SHA256, bytes);
    hex::encode(&h.as_ref()[..8])
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExistingInstallInfo {
    pub install_dir: PathBuf,
    pub installed_version: String,
    pub role: AppRole,
    pub is_legacy_single_exe: bool,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct HostnameSyncResult {
    pub previous_hostname: String,
    pub sanitized_hostname: String,
    pub changed: bool,
    pub reboot_required: bool,
}

/// Sanitizes a station label for Windows NetBIOS/DNS Computer Name rules:
/// ASCII alphanumeric and hyphens only, max 15 characters, no leading/trailing hyphen.
/// Prefixes `"PC-"` if all remaining characters are numeric.
pub fn sanitize_windows_hostname(raw: &str) -> Option<String> {
    let mut cleaned = String::with_capacity(raw.len());
    let mut last_dash = false;
    for ch in raw.trim().chars() {
        let mapped = if ch == ' ' || ch == '_' || ch == '-' {
            Some('-')
        } else if ch.is_ascii_alphanumeric() {
            Some(ch.to_ascii_uppercase())
        } else {
            None
        };
        if let Some(c) = mapped {
            if c == '-' {
                if !cleaned.is_empty() && !last_dash {
                    cleaned.push('-');
                    last_dash = true;
                }
            } else {
                cleaned.push(c);
                last_dash = false;
            }
        }
    }
    while cleaned.ends_with('-') {
        cleaned.pop();
    }
    if cleaned.is_empty() {
        return None;
    }
    if cleaned.chars().all(|c| c.is_ascii_digit()) {
        cleaned = format!("PC-{cleaned}");
    }
    if cleaned.len() > 15 {
        cleaned.truncate(15);
        while cleaned.ends_with('-') {
            cleaned.pop();
        }
    }
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

/// Updates Windows Computer/Device Name (`ComputerNamePhysicalDnsHostname` + NetBIOS) strictly in `Live` mode.
/// In `SimulatedHeadless`, computes the rename preview without modifying the host PC name.
pub fn sync_windows_computer_name(
    exec_mode: LockExecutionMode,
    raw_station_label: &str,
) -> AppResult<HostnameSyncResult> {
    let previous = detect_hostname();
    let Some(sanitized) = sanitize_windows_hostname(raw_station_label) else {
        return Ok(HostnameSyncResult {
            previous_hostname: previous.clone(),
            sanitized_hostname: previous,
            changed: false,
            reboot_required: false,
        });
    };
    let would_change = !previous.eq_ignore_ascii_case(&sanitized);
    if !exec_mode.is_live() || !would_change {
        return Ok(HostnameSyncResult {
            previous_hostname: previous,
            sanitized_hostname: sanitized,
            changed: would_change,
            reboot_required: would_change,
        });
    }

    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::SystemInformation::{
        ComputerNamePhysicalDnsHostname, ComputerNamePhysicalNetBIOS, SetComputerNameExW,
    };

    let wide: Vec<u16> = OsStr::new(&sanitized)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let ok_dns = SetComputerNameExW(ComputerNamePhysicalDnsHostname, wide.as_ptr());
        let ok_nb = SetComputerNameExW(ComputerNamePhysicalNetBIOS, wide.as_ptr());
        if ok_dns == 0 && ok_nb == 0 {
            return Err(AppError::Policy(format!(
                "Failed to rename Windows PC to '{sanitized}' (Administrator required)"
            )));
        }
    }

    Ok(HostnameSyncResult {
        previous_hostname: previous,
        sanitized_hostname: sanitized,
        changed: true,
        reboot_required: true,
    })
}

/// Resolves the Server's bundled `LanCafeClient.exe` path for 1-click LAN push updates:
/// checks `<exe_dir>\updates\LanCafeClient.exe` first, then `<exe_dir>\LanCafeClient.exe`.
pub fn default_client_update_exe() -> Option<PathBuf> {
    let cur = std::env::current_exe().ok()?;
    let dir = cur.parent()?;
    let bundled = dir.join("updates").join(CLIENT_EXE_NAME);
    if bundled.is_file() {
        return Some(bundled);
    }
    let sibling = dir.join(CLIENT_EXE_NAME);
    if sibling.is_file() {
        return Some(sibling);
    }
    None
}
pub const DEFAULT_UDP_PORT: u16 = 49870;
pub const DEFAULT_TCP_PORT: u16 = 49871;
pub const DEFAULT_HIDDEN_DRIVES_MASK: u32 = 24; // D: (8) + E: (16)
pub const DEFAULT_SECONDS_PER_PESO: i64 = 360; // PHP 1 = 6 minutes (PHP 10 = 60 min)
pub const DEFAULT_MIN_OPEN_PESOS: i64 = 5; // Default Open Time minimum starting charge (PHP 5; configurable 0..=500)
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

    pub fn client_pid_file(&self) -> PathBuf {
        self.root.join("client.pid")
    }

    pub fn update_result_file(&self) -> PathBuf {
        self.root.join("update_result.json")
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
    detect_existing_installation(exec_mode).map(|i| i.install_dir)
}

/// Properly hardens `<install_dir>\data` to `SYSTEM` + `Administrators` only AND heals any
/// existing files whose DACL was emptied by the v1.4.1/v1.5.0 `icacls /T` bug.
///
/// Crucially:
/// 1. `takeown /F <data> /A /R /D Y` ensures `Administrators` owns any broken files first.
/// 2. `icacls <data> /inheritance:r /grant:r ...:(OI)(CI)F /Q` applies `(OI)(CI)` to the **directory ONLY** (NO `/T`!).
/// 3. `icacls <data>\* /reset /T /C /Q` resets every child file & subfolder to cleanly inherit `(I)(F)` from `<data>`.
pub fn harden_and_heal_data_dir_acls(exec_mode: LockExecutionMode, data_dir: &Path) {
    if !exec_mode.is_live() || !data_dir.is_dir() {
        return;
    }
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let dir_s = data_dir.to_string_lossy().into_owned();
    let wildcard_s = format!("{dir_s}\\*");

    // 1. Ensure Administrators own existing files so icacls never hits Access Denied on empty-DACL files
    let _ = Command::new("takeown")
        .args(["/F", &dir_s, "/A", "/R", "/D", "Y"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();

    // 2. Lock directory itself (NO /T! Applying (OI)(CI) with /T on files empties file DACLs on Windows!)
    let _ = Command::new("icacls")
        .args([
            &dir_s,
            "/inheritance:r",
            "/grant:r",
            "*S-1-5-18:(OI)(CI)F",
            "/grant:r",
            "*S-1-5-32-544:(OI)(CI)F",
            "/Q",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output();

    // 3. Propagate inherited (I)(F) permissions cleanly to every existing file and subdirectory inside data\
    let _ = Command::new("icacls")
        .args([&wildcard_s, "/reset", "/T", "/C", "/Q"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
}

/// Inspects the Windows Uninstall registry + `<InstallLocation>\data\config.json` to detect
/// any existing LanCafe installation (`v1.3.0`, `v1.4.x`, `v1.5.x`, etc.).
/// Automatically heals corrupted empty-DACL `data\` files left by `v1.4.1`/`v1.5.0` before reading `config.json`.
pub fn detect_existing_installation(exec_mode: LockExecutionMode) -> Option<ExistingInstallInfo> {
    if !exec_mode.is_live() {
        return None;
    }
    use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY};
    use winreg::RegKey;
    let key = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\LanCafe",
            KEY_READ | KEY_WOW64_64KEY,
        )
        .ok()?;
    let loc: String = key.get_value("InstallLocation").ok()?;
    let trimmed = loc.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path = PathBuf::from(trimmed);
    let has_server_exe = path.join(SERVER_EXE_NAME).is_file();
    let has_client_exe = path.join(CLIENT_EXE_NAME).is_file();
    let has_legacy_exe = path.join(LEGACY_EXE_NAME).is_file();
    let data_dir = path.join("data");
    let cfg_path = data_dir.join("config.json");
    if !has_server_exe && !has_client_exe && !has_legacy_exe && !cfg_path.is_file() && !data_dir.is_dir() {
        return None;
    }

    // Self-heal empty-DACL data\ files from v1.4.1/v1.5.0 if reading config.json hits PermissionDenied
    if let Err(e) = fs::read_to_string(&cfg_path) {
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            harden_and_heal_data_dir_acls(exec_mode, &data_dir);
        }
    }

    let installed_version: String = key
        .get_value("DisplayVersion")
        .ok()
        .filter(|s: &String| !s.trim().is_empty())
        .unwrap_or_else(|| "unknown".into());
    let mut role = DataPaths::from_root(data_dir.clone()).load_config().role;
    if role == AppRole::Unconfigured {
        if has_server_exe || data_dir.join("lancafe.db").exists() {
            role = AppRole::Server;
        } else if has_client_exe {
            role = AppRole::Client;
        }
    }
    Some(ExistingInstallInfo {
        install_dir: path,
        installed_version,
        role,
        is_legacy_single_exe: has_legacy_exe && !has_server_exe && !has_client_exe,
    })
}

/// Best-effort cleanup of leftover updater staging files (`*.exe.old*`, `*.exe.part`).
pub fn cleanup_old_update_binary() {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if let Ok(entries) = fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                    let is_staging = matches!(
                        name.as_str(),
                        "lancafe.exe.old"
                            | "lancafe.exe.part"
                            | "lancafeclient.exe.old"
                            | "lancafeclient.exe.part"
                            | "lancafeserver.exe.old"
                            | "lancafeserver.exe.part"
                    ) || name.starts_with("lancafe.exe.old.")
                        || name.starts_with("lancafeclient.exe.old.")
                        || name.starts_with("lancafeserver.exe.old.");
                    if is_staging {
                        let _ = fs::remove_file(entry.path());
                    }
                }
            }
        }
    }
}

/// Waits up to `timeout_ms` for an exiting parent/previous process PID to terminate (used by `--wait-pid`).
pub fn wait_for_pid_exit(pid: u32, timeout_ms: u32) {
    if pid <= 4 {
        return;
    }
    unsafe {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject};
        const SYNCHRONIZE_ACCESS: u32 = 0x0010_0000;
        let h = OpenProcess(SYNCHRONIZE_ACCESS, 0, pid);
        if !h.is_null() {
            let _ = WaitForSingleObject(h, timeout_ms);
            let _ = CloseHandle(h);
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

/// Persistent single-instance guard backed by a Windows Named Mutex (`Global\LanCafeClientInstance`)
/// with explicit SDDL DACL + stale-PID lockfile (`data\client.pid`).
pub struct SingleInstanceGuard {
    handle: windows_sys::Win32::Foundation::HANDLE,
    pid_file: Option<PathBuf>,
}
unsafe impl Send for SingleInstanceGuard {}
unsafe impl Sync for SingleInstanceGuard {}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if let Some(ref pf) = self.pid_file {
            let _ = fs::remove_file(pf);
        }
        if !self.handle.is_null() {
            unsafe {
                let _ = windows_sys::Win32::System::Threading::ReleaseMutex(self.handle);
                let _ = windows_sys::Win32::Foundation::CloseHandle(self.handle);
            }
            self.handle = std::ptr::null_mut();
        }
    }
}

static ACTIVE_CLIENT_GUARD: std::sync::OnceLock<Mutex<Option<SingleInstanceGuard>>> =
    std::sync::OnceLock::new();

pub fn store_active_client_guard(guard: SingleInstanceGuard) {
    let lock = ACTIVE_CLIENT_GUARD.get_or_init(|| Mutex::new(None));
    *lock.lock() = Some(guard);
}

/// Explicitly releases the active single-instance mutex + PID file right before self-update restart.
pub fn release_active_client_guard() {
    if let Some(lock) = ACTIVE_CLIENT_GUARD.get() {
        *lock.lock() = None;
    }
}

/// Checks if `pid` corresponds to an alive `lancafe.exe` process (stale-PID safe).
pub fn is_lancafe_pid_alive(pid: u32) -> bool {
    if pid <= 4 {
        return false;
    }
    unsafe {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{
            GetExitCodeProcess, OpenProcess, QueryFullProcessImageNameW,
            PROCESS_QUERY_LIMITED_INFORMATION,
        };
        const STILL_ACTIVE: u32 = 259;

        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return false;
        }
        let mut exit_code: u32 = 0;
        let active = GetExitCodeProcess(h, &mut exit_code) != 0 && exit_code == STILL_ACTIVE;
        let mut is_lancafe = false;
        if active {
            let mut buf = [0u16; 512];
            let mut len = buf.len() as u32;
            if QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0 && len > 0 {
                let path_s = String::from_utf16_lossy(&buf[..len as usize]).to_ascii_lowercase();
                is_lancafe = path_s.ends_with("\\lancafeclient.exe")
                    || path_s == "lancafeclient.exe"
                    || path_s.ends_with("\\lancafe.exe")
                    || path_s == "lancafe.exe";
            } else {
                // Process exists and is active, even if path query was restricted
                is_lancafe = true;
            }
        }
        let _ = CloseHandle(h);
        active && is_lancafe
    }
}

/// Checks and claims a stale-PID-aware lockfile (`data\client.pid`).
/// Returns `Ok(true)` if claimed cleanly, `Ok(false)` if another live `lancafe.exe` owns it.
pub fn claim_pid_lockfile(pid_file: &Path, self_pid: u32) -> bool {
    if let Ok(raw) = fs::read_to_string(pid_file) {
        if let Ok(existing_pid) = raw.trim().parse::<u32>() {
            if existing_pid != self_pid && is_lancafe_pid_alive(existing_pid) {
                return false;
            }
        }
        // Stale PID file from previous crash/hard reboot -> clean it up
        let _ = fs::remove_file(pid_file);
    }
    let _ = atomic_write(pid_file, self_pid.to_string().as_bytes());
    true
}

/// Helper building a Win32 `SECURITY_DESCRIPTOR` from an SDDL string (caller must `LocalFree` non-null ptr).
unsafe fn sddl_to_security_descriptor(sddl: &str) -> *mut core::ffi::c_void {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    let w: Vec<u16> = OsStr::new(sddl).encode_wide().chain(std::iter::once(0)).collect();
    let mut sd_ptr: *mut core::ffi::c_void = std::ptr::null_mut();
    let mut sd_len: u32 = 0;
    if ConvertStringSecurityDescriptorToSecurityDescriptorW(
        w.as_ptr(),
        SDDL_REVISION_1,
        &mut sd_ptr,
        &mut sd_len,
    ) != 0
    {
        sd_ptr
    } else {
        std::ptr::null_mut()
    }
}

/// Checks whether an interactive `LanCafeClient.exe --client-agent` already holds the
/// single-instance mutex (`Global\LanCafeClientInstance`) without creating or taking ownership.
/// Used by `LanCafeClientSvc` so it NEVER spawns a duplicate `--client-agent` every 250ms
/// after an updater restart or logon race (which previously fired `signal_open_client_hub`
/// repeatedly and prevented the user from hiding/closing the Client Hub!).
pub fn is_client_single_instance_active(exec_mode: LockExecutionMode) -> bool {
    if !exec_mode.is_live() {
        return false;
    }
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ACCESS_DENIED};
    use windows_sys::Win32::System::Threading::OpenMutexW;
    const SYNCHRONIZE_ACCESS: u32 = 0x0010_0000;

    for name in [r"Global\LanCafeClientInstance", r"Local\LanCafeClientInstance"] {
        let w: Vec<u16> = OsStr::new(name).encode_wide().chain(std::iter::once(0)).collect();
        unsafe {
            let h = OpenMutexW(SYNCHRONIZE_ACCESS, 0, w.as_ptr());
            if !h.is_null() {
                let _ = CloseHandle(h);
                return true;
            }
            if GetLastError() == ERROR_ACCESS_DENIED {
                return true;
            }
        }
    }
    false
}

/// Acquires `Global\LanCafeClientInstance` with an explicit SDDL DACL + optional stale-PID lockfile.
/// CRITICAL (Bug #4 fix): Treats **`ERROR_ACCESS_DENIED` (5)** on `Global\LanCafeClientInstance` as
/// **already held by another elevated/SYSTEM instance** instead of falling through to `Local\...`!
/// Always succeeds in `SimulatedHeadless` so multi-client loopback tests can run in one process.
pub fn acquire_client_single_instance(
    exec_mode: LockExecutionMode,
    pid_file: Option<&Path>,
) -> Option<SingleInstanceGuard> {
    if !exec_mode.is_live() {
        return Some(SingleInstanceGuard {
            handle: std::ptr::null_mut(),
            pid_file: None,
        });
    }
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, LocalFree, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS,
    };
    use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
    use windows_sys::Win32::System::Threading::{CreateMutexW, GetCurrentProcessId};

    let self_pid = unsafe { GetCurrentProcessId() };
    // SY & BA: MUTEX_ALL_ACCESS (0x001F0001); IU (Interactive Users): SYNCHRONIZE (0x00100000)
    let sd_ptr = unsafe {
        sddl_to_security_descriptor("D:(A;;0x001F0001;;;SY)(A;;0x001F0001;;;BA)(A;;0x00100000;;;IU)")
    };
    let sa = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd_ptr,
        bInheritHandle: 0,
    };
    let sa_ptr = if sd_ptr.is_null() {
        std::ptr::null()
    } else {
        &sa as *const SECURITY_ATTRIBUTES
    };

    let mut acquired_handle: windows_sys::Win32::Foundation::HANDLE = std::ptr::null_mut();
    for (idx, name) in [r"Global\LanCafeClientInstance", r"Local\LanCafeClientInstance"]
        .iter()
        .enumerate()
    {
        let w: Vec<u16> = OsStr::new(name).encode_wide().chain(std::iter::once(0)).collect();
        unsafe {
            let h = CreateMutexW(sa_ptr, 1, w.as_ptr());
            let err = GetLastError();
            if !h.is_null() {
                if err == ERROR_ALREADY_EXISTS {
                    let _ = CloseHandle(h);
                    if !sd_ptr.is_null() {
                        let _ = LocalFree(sd_ptr);
                    }
                    return None;
                }
                acquired_handle = h;
                break;
            } else if err == ERROR_ACCESS_DENIED {
                // Global mutex ALREADY exists under SYSTEM/Admin — NEVER fall back to Local\!
                if !sd_ptr.is_null() {
                    let _ = LocalFree(sd_ptr);
                }
                return None;
            } else if idx == 1 {
                break;
            }
        }
    }
    if !sd_ptr.is_null() {
        unsafe {
            let _ = LocalFree(sd_ptr);
        }
    }
    if acquired_handle.is_null() {
        return None;
    }

    if let Some(pf) = pid_file {
        if !claim_pid_lockfile(pf, self_pid) {
            unsafe {
                let _ = windows_sys::Win32::System::Threading::ReleaseMutex(acquired_handle);
                let _ = CloseHandle(acquired_handle);
            }
            return None;
        }
    }

    Some(SingleInstanceGuard {
        handle: acquired_handle,
        pid_file: pid_file.map(|p| p.to_path_buf()),
    })
}

/// Enforces single-instance execution for `LanCafeServer.exe` (`Global\LanCafeServerInstance`).
/// Returns `None` if another Server Console is already running so the caller can focus it cleanly.
pub fn acquire_server_single_instance(exec_mode: LockExecutionMode) -> Option<SingleInstanceGuard> {
    if !exec_mode.is_live() {
        return Some(SingleInstanceGuard {
            handle: std::ptr::null_mut(),
            pid_file: None,
        });
    }
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, LocalFree, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS,
    };
    use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
    use windows_sys::Win32::System::Threading::CreateMutexW;

    let name_w: Vec<u16> = OsStr::new(SERVER_MUTEX_GLOBAL)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let sd_ptr = unsafe {
        sddl_to_security_descriptor("D:(A;;0x001F0001;;;SY)(A;;0x001F0001;;;BA)(A;;0x00100000;;;IU)")
    };
    let sa = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd_ptr,
        bInheritHandle: 0,
    };
    let sa_ptr = if sd_ptr.is_null() {
        std::ptr::null()
    } else {
        &sa as *const SECURITY_ATTRIBUTES
    };
    let h = unsafe { CreateMutexW(sa_ptr, 1, name_w.as_ptr()) };
    let err = unsafe { GetLastError() };
    if !sd_ptr.is_null() {
        unsafe {
            let _ = LocalFree(sd_ptr);
        }
    }
    if h.is_null() {
        if err == ERROR_ACCESS_DENIED {
            return None;
        }
        return Some(SingleInstanceGuard {
            handle: std::ptr::null_mut(),
            pid_file: None,
        });
    }
    if err == ERROR_ALREADY_EXISTS {
        unsafe {
            let _ = CloseHandle(h);
        }
        return None;
    }
    Some(SingleInstanceGuard {
        handle: h,
        pid_file: None,
    })
}

/// Finds an already-running `LanCafe Server Console` window and brings it to the foreground.
pub fn focus_existing_server_window(exec_mode: LockExecutionMode) -> bool {
    if !exec_mode.is_live() {
        return false;
    }
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE,
    };
    let title_w: Vec<u16> = OsStr::new(SERVER_WINDOW_TITLE)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), title_w.as_ptr());
        if !hwnd.is_null() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
            let _ = SetForegroundWindow(hwnd);
            return true;
        }
    }
    false
}

/// Logs a fatal startup error to `<data>\startup_error.log` and shows a native Win32 Error Dialog
/// in `Live` mode so `LanCafeServer.exe` / `LanCafe-Setup.exe` NEVER fail silently.
pub fn report_fatal_startup_error(
    paths: Option<&DataPaths>,
    exec_mode: LockExecutionMode,
    title: &str,
    details: &str,
) {
    let ts = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
    let log_line = format!("[{ts}] {title}: {details}\r\n");
    if let Some(p) = paths {
        let _ = fs::create_dir_all(&p.root);
        let log_path = p.root.join("startup_error.log");
        if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(&log_path) {
            use std::io::Write;
            let _ = f.write_all(log_line.as_bytes());
        }
    }
    if !exec_mode.is_live() {
        eprintln!("{title}: {details}");
        return;
    }
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    let body = if let Some(p) = paths {
        format!(
            "{details}\n\nDetails were also written to:\n{}",
            p.root.join("startup_error.log").display()
        )
    } else {
        details.to_string()
    };
    let title_w: Vec<u16> = OsStr::new(title).encode_wide().chain(std::iter::once(0)).collect();
    let body_w: Vec<u16> = OsStr::new(&body).encode_wide().chain(std::iter::once(0)).collect();
    unsafe {
        let _ = MessageBoxW(std::ptr::null_mut(), body_w.as_ptr(), title_w.as_ptr(), MB_OK | MB_ICONERROR);
    }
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
/// Uses a scoped SDDL DACL granting Interactive Users (`IU`) strictly `EVENT_MODIFY_STATE | SYNCHRONIZE`
/// (`0x00100002`) and Full Control to `SYSTEM` (`SY`) and `Administrators` (`BA`).
pub fn create_open_hub_listener_event(exec_mode: LockExecutionMode) -> Option<isize> {
    if !exec_mode.is_live() {
        return None;
    }
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    unsafe {
        use windows_sys::Win32::Foundation::LocalFree;
        use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
        use windows_sys::Win32::System::Threading::CreateEventW;

        let sd_ptr = sddl_to_security_descriptor(
            "D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;0x00100002;;;IU)",
        );
        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd_ptr,
            bInheritHandle: 0,
        };
        let sa_ptr = if sd_ptr.is_null() {
            std::ptr::null()
        } else {
            &sa as *const _
        };

        let mut out = None;
        for name in [OPEN_HUB_EVENT_GLOBAL, OPEN_HUB_EVENT_LOCAL] {
            let w: Vec<u16> = OsStr::new(name).encode_wide().chain(std::iter::once(0)).collect();
            let h = CreateEventW(sa_ptr, 0, 0, w.as_ptr());
            if !h.is_null() {
                out = Some(h as isize);
                break;
            }
        }
        if !sd_ptr.is_null() {
            let _ = LocalFree(sd_ptr);
        }
        out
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
    fn stale_pid_lockfile_cleaned_and_live_pid_detected() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(".build_tmp")
            .join(format!("pid_lock_{}", new_uuid_v4()));
        fs::create_dir_all(&dir).unwrap();
        let pid_file = dir.join("client.pid");

        // Stale non-existent PID must be cleaned up and claimed cleanly
        fs::write(&pid_file, "99999999").unwrap();
        assert!(claim_pid_lockfile(&pid_file, 12345));
        assert_eq!(fs::read_to_string(&pid_file).unwrap().trim(), "12345");

        // Re-claiming with same PID succeeds
        assert!(claim_pid_lockfile(&pid_file, 12345));

        // Self build ID is deterministic 16-hex-char fingerprint
        let b1 = build_id_from_bytes(b"MZ-test-payload");
        assert_eq!(b1.len(), 16);
        assert_eq!(b1, build_id_from_bytes(b"MZ-test-payload"));

        let _ = fs::remove_dir_all(&dir);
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
