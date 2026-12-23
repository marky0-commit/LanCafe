use crate::error::{AppError, AppResult};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const DEFAULT_UDP_PORT: u16 = 49870;
pub const DEFAULT_TCP_PORT: u16 = 49871;
pub const DEFAULT_HIDDEN_DRIVES_MASK: u32 = 24; // D: (8) + E: (16)
pub const DEFAULT_SECONDS_PER_PESO: i64 = 360; // PHP 1 = 6 minutes (PHP 10 = 60 min)
pub const DEFAULT_ALLOWLIST_CSV: &str =
    "nvcontainer.exe,rtkauduservice64.exe,lghub_agent.exe,vgtray.exe,igfxtray.exe,razercentralservice.exe";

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
    pub portable_mode: bool,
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
            portable_mode: true,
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

#[derive(Debug, Clone)]
pub struct DataPaths {
    pub root: PathBuf,
    pub config_file: PathBuf,
    pub last_server_file: PathBuf,
    pub policy_backup_file: PathBuf,
    pub db_file: PathBuf,
    pub keys_dir: PathBuf,
    pub exports_dir: PathBuf,
}

impl DataPaths {
    /// Resolves data strictly relative to the executable directory (portable ./data)
    /// unless overridden with `--data-dir`. Never defaults to AppData, TEMP, or ProgramData.
    pub fn resolve(override_dir: Option<&Path>) -> AppResult<Self> {
        let root = if let Some(dir) = override_dir {
            dir.to_path_buf()
        } else {
            let exe = std::env::current_exe().map_err(AppError::Io)?;
            let parent = exe
                .parent()
                .ok_or_else(|| AppError::Config("Could not determine executable directory".into()))?;
            parent.join("data")
        };
        Ok(Self::from_root(root))
    }

    pub fn from_root(root: PathBuf) -> Self {
        Self {
            config_file: root.join("config.json"),
            last_server_file: root.join("last_server.json"),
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
    // Returns formatted MAC address using Windows GetAdaptersAddresses (IpHelper), fallback "00:00:00:00:00:00"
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
