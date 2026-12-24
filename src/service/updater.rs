use crate::config::{atomic_write, build_id_from_bytes, now_utc_ms, release_active_client_guard};
use crate::error::{AppError, AppResult};
use crate::net::crypto::verify_ed25519;
use crate::security::LockExecutionMode;
use ring::digest::{digest, SHA256};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Component, Path, PathBuf};

pub const MAX_UPDATE_BYTES: usize = 32 * 1024 * 1024; // 32 MiB cap
pub const UPDATE_CHUNK_SIZE: usize = 65_536; // 64 KiB encrypted chunks
pub const PE_MACHINE_AMD64: u16 = 0x8664;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersistedUpdateResult {
    pub expected_version: String,
    pub expected_build_id: String,
    pub state: String, // "pending_verify" | "failed"
    pub error_code: Option<String>,
}

pub fn build_update_signing_transcript(version: &str, total_size: u32, sha256_hex: &str) -> Vec<u8> {
    let mut t = Vec::with_capacity(128);
    t.extend_from_slice(b"LANCAFE-UPD-V1|");
    t.extend_from_slice(version.as_bytes());
    t.push(b'|');
    t.extend_from_slice(&total_size.to_le_bytes());
    t.push(b'|');
    t.extend_from_slice(sha256_hex.as_bytes());
    t
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(digest(&SHA256, bytes).as_ref())
}

/// Validates that a binary payload is a genuine 64-bit Windows PE (`MZ` + `PE\0\0` + `IMAGE_FILE_MACHINE_AMD64`).
pub fn validate_pe_x64_binary(bytes: &[u8]) -> AppResult<()> {
    if bytes.len() < 128 || &bytes[0..2] != b"MZ" {
        return Err(AppError::Net("Update binary is not a valid Windows PE executable (missing MZ header)".into()));
    }
    let e_lfanew = u32::from_le_bytes([bytes[0x3C], bytes[0x3D], bytes[0x3E], bytes[0x3F]]) as usize;
    if e_lfanew < 0x40 || e_lfanew.saturating_add(6) > bytes.len() {
        return Err(AppError::Net("Update binary has invalid PE header offset".into()));
    }
    if &bytes[e_lfanew..e_lfanew + 4] != b"PE\0\0" {
        return Err(AppError::Net("Update binary is missing valid PE\\0\\0 signature".into()));
    }
    let machine = u16::from_le_bytes([bytes[e_lfanew + 4], bytes[e_lfanew + 5]]);
    if machine != PE_MACHINE_AMD64 {
        return Err(AppError::Net(format!(
            "Update binary architecture mismatch (expected x86_64 0x8664, got 0x{machine:04X})"
        )));
    }
    Ok(())
}

/// Prevents path traversal or arbitrary file overwrites when staging/swapping updates.
pub fn validate_update_target_exe(target_exe: &Path) -> AppResult<()> {
    for comp in target_exe.components() {
        if matches!(comp, Component::ParentDir) {
            return Err(AppError::Auth("Update target path contains illegal parent traversal ('..')".into()));
        }
    }
    let fname = target_exe
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    if !fname.eq_ignore_ascii_case(crate::config::CLIENT_EXE_NAME)
        && !fname.eq_ignore_ascii_case(crate::config::LEGACY_EXE_NAME)
    {
        return Err(AppError::Auth(format!(
            "Refusing to overwrite unexpected update target '{fname}' (must be {})",
            crate::config::CLIENT_EXE_NAME
        )));
    }
    Ok(())
}

/// Creates a minimal valid x86_64 PE payload for unit/integration tests and SimulatedHeadless staging.
#[cfg(any(test, feature = "setup"))]
pub fn make_mock_pe_x64_bytes(len: usize) -> Vec<u8> {
    let mut payload = vec![0u8; len.max(128)];
    payload[0] = b'M';
    payload[1] = b'Z';
    payload[0x3C..0x40].copy_from_slice(&0x40u32.to_le_bytes());
    payload[0x40..0x44].copy_from_slice(b"PE\0\0");
    payload[0x44..0x46].copy_from_slice(&PE_MACHINE_AMD64.to_le_bytes());
    for (i, b) in payload.iter_mut().enumerate().skip(0x48) {
        *b = (i % 251) as u8;
    }
    payload
}

#[derive(Debug, Default)]
pub struct ClientUpdateReceiver {
    pub update_id: String,
    pub version: String,
    pub total_size: usize,
    pub sha256_hex: String,
    pub expected_build_id: String,
    buf: Vec<u8>,
}

impl ClientUpdateReceiver {
    pub fn begin(
        &mut self,
        server_ed_pub: &[u8; 32],
        update_id: String,
        version: String,
        total_size: u32,
        expected_sha256_hex: String,
        server_sig: &[u8],
    ) -> AppResult<()> {
        let size = total_size as usize;
        if size < 128 || size > MAX_UPDATE_BYTES {
            return Err(AppError::Net(format!("Invalid update size: {size} bytes")));
        }
        let transcript = build_update_signing_transcript(&version, total_size, &expected_sha256_hex);
        if !verify_ed25519(server_ed_pub, &transcript, server_sig) {
            return Err(AppError::Auth("Update signature verification failed".into()));
        }
        self.update_id = update_id;
        self.version = version;
        self.total_size = size;
        self.sha256_hex = expected_sha256_hex.to_ascii_lowercase();
        self.expected_build_id = self.sha256_hex.chars().take(16).collect();
        self.buf = Vec::with_capacity(size);
        Ok(())
    }

    pub fn push_chunk(&mut self, update_id: &str, offset: u32, data: &[u8]) -> AppResult<u8> {
        if self.update_id != update_id || self.total_size == 0 {
            return Err(AppError::Net("Unexpected update chunk".into()));
        }
        let off = offset as usize;
        if off != self.buf.len() || off.saturating_add(data.len()) > self.total_size {
            return Err(AppError::Net("Update chunk offset/length mismatch".into()));
        }
        self.buf.extend_from_slice(data);
        let pct = ((self.buf.len() as u64 * 100) / self.total_size as u64).min(99) as u8;
        Ok(pct)
    }

    pub fn finalize_and_stage(&mut self, update_id: &str, target_exe: &Path) -> AppResult<(PathBuf, String)> {
        validate_update_target_exe(target_exe)?;
        if self.update_id != update_id || self.buf.len() != self.total_size {
            self.reset();
            return Err(AppError::Net("Incomplete update payload".into()));
        }
        let got_sha = sha256_hex(&self.buf);
        if got_sha != self.sha256_hex {
            self.reset();
            return Err(AppError::Auth("Update SHA-256 mismatch (corrupted or tampered)".into()));
        }
        if let Err(e) = validate_pe_x64_binary(&self.buf) {
            self.reset();
            return Err(e);
        }
        let bid = build_id_from_bytes(&self.buf);
        let staged = staged_new_path(target_exe);
        atomic_write(&staged, &self.buf)?;
        self.reset();
        Ok((staged, bid))
    }

    pub fn reset(&mut self) {
        self.update_id.clear();
        self.version.clear();
        self.total_size = 0;
        self.sha256_hex.clear();
        self.expected_build_id.clear();
        self.buf.clear();
    }
}

pub fn staged_new_path(target_exe: &Path) -> PathBuf {
    let fname = target_exe
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(crate::config::CLIENT_EXE_NAME);
    target_exe.with_file_name(format!("{fname}.new"))
}

pub fn staged_old_path(target_exe: &Path) -> PathBuf {
    let fname = target_exe
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(crate::config::CLIENT_EXE_NAME);
    target_exe.with_file_name(format!("{fname}.old"))
}

pub fn save_pending_update_result(result_file: &Path, expected_version: &str, expected_build_id: &str) {
    let rec = PersistedUpdateResult {
        expected_version: expected_version.to_string(),
        expected_build_id: expected_build_id.to_string(),
        state: "pending_verify".into(),
        error_code: None,
    };
    if let Ok(json) = serde_json::to_string(&rec) {
        let _ = atomic_write(result_file, json.as_bytes());
    }
}

/// Consumes `data\update_result.json` on startup and returns `(update_state, error_code)` for `ClientBuildReport`.
pub fn consume_startup_update_result(result_file: &Path, current_build_id: &str) -> (String, Option<String>) {
    let Ok(txt) = fs::read_to_string(result_file) else {
        return ("idle".into(), None);
    };
    let _ = fs::remove_file(result_file);
    let Ok(rec) = serde_json::from_str::<PersistedUpdateResult>(&txt) else {
        return ("idle".into(), None);
    };
    if !rec.expected_build_id.is_empty()
        && rec.expected_build_id.eq_ignore_ascii_case(current_build_id)
    {
        ("succeeded".into(), None)
    } else if rec.state == "failed" {
        ("failed".into(), rec.error_code.or_else(|| Some("UPDATE_SWAP_FAILED".into())))
    } else {
        (
            "failed".into(),
            Some(format!(
                "BUILD_MISMATCH(expected={},got={})",
                rec.expected_build_id, current_build_id
            )),
        )
    }
}

/// Atomically swaps `lancafe.exe` -> `lancafe.exe.old` (or `.old.<ts>` if locked by `LanCafeClientSvc`)
/// and moves `lancafe.exe.new` -> `lancafe.exe`.
/// Caller handles UI tray cleanup + mutex release + restart via `spawn_updated_client_and_exit` in `Live` mode.
pub fn swap_staged_update_files(target_exe: &Path) -> AppResult<()> {
    validate_update_target_exe(target_exe)?;
    let fname = target_exe
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(crate::config::CLIENT_EXE_NAME);
    let new_exe = staged_new_path(target_exe);
    if !new_exe.is_file() {
        return Err(AppError::Net(format!("Staged update file {fname}.new missing")));
    }
    let old_exe = staged_old_path(target_exe);
    let backup_dest = if old_exe.exists() {
        if fs::remove_file(&old_exe).is_ok() {
            old_exe
        } else {
            // Previous `.old` is still locked by a service handle -> rotate safely!
            target_exe.with_file_name(format!("{fname}.old.{}", now_utc_ms()))
        }
    } else {
        old_exe
    };

    if target_exe.exists() {
        fs::rename(target_exe, &backup_dest)?;
    }
    if let Err(e) = fs::rename(&new_exe, target_exe) {
        // Roll back rename if final move failed
        let _ = fs::rename(&backup_dest, target_exe);
        return Err(e.into());
    }
    Ok(())
}

/// Releases the single-instance mutex + PID lockfile and spawns the newly swapped `lancafe.exe --client-agent --wait-pid <self>`
/// so there is zero mutex race and zero ghost tray icon.
pub fn spawn_updated_client_and_exit(exec_mode: LockExecutionMode, target_exe: &Path) {
    if !exec_mode.is_live() {
        return;
    }
    release_active_client_guard();
    let self_pid = unsafe { windows_sys::Win32::System::Threading::GetCurrentProcessId() };
    let mut cmd = std::process::Command::new(target_exe);
    cmd.args(["--client-agent", "--wait-pid", &self_pid.to_string()]);
    if let Some(dir) = target_exe.parent() {
        cmd.current_dir(dir);
    }
    let _ = cmd.spawn();
    std::process::exit(0);
}

/// Test wrapper performing the atomic file swap (non-exiting in `SimulatedHeadless`).
#[cfg(test)]
pub fn apply_staged_update(exec_mode: LockExecutionMode, target_exe: &Path) -> AppResult<()> {
    swap_staged_update_files(target_exe)?;
    if exec_mode.is_live() {
        spawn_updated_client_and_exit(exec_mode, target_exe);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::crypto::IdentityKey;

    #[test]
    fn lan_updater_sha256_signature_pe_validation_and_atomic_swap() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(".build_tmp")
            .join(format!("updater_test_{}", crate::config::new_uuid_v4()));
        fs::create_dir_all(&dir).unwrap();
        let target_exe = dir.join(crate::config::CLIENT_EXE_NAME);
        fs::write(&target_exe, b"MZ-OLD-BINARY").unwrap();

        let id = IdentityKey::generate_ephemeral().unwrap();
        let pub_bytes = id.public_key_bytes();

        let payload = make_mock_pe_x64_bytes(150_000);
        let hash = sha256_hex(&payload);
        let sig = id.sign(&build_update_signing_transcript("1.4.1", payload.len() as u32, &hash));

        // 1. Path traversal & unexpected target filenames MUST be rejected
        assert!(validate_update_target_exe(Path::new(r"C:\Program Files\LanCafe\..\evil.exe")).is_err());
        assert!(validate_update_target_exe(Path::new(r"C:\Program Files\LanCafe\notepad.exe")).is_err());
        assert!(validate_update_target_exe(&target_exe).is_ok());

        // 2. Non-x64 PE binary (e.g., 32-bit 0x014C) MUST be rejected
        let mut x86_payload = payload.clone();
        x86_payload[0x44..0x46].copy_from_slice(&0x014Cu16.to_le_bytes());
        assert!(validate_pe_x64_binary(&x86_payload).is_err());

        // 3. Wrong signature MUST be rejected
        let mut bad_sig = sig;
        bad_sig[0] ^= 0xFF;
        let mut rx = ClientUpdateReceiver::default();
        assert!(rx.begin(&pub_bytes, "u1".into(), "1.4.1".into(), payload.len() as u32, hash.clone(), &bad_sig).is_err());

        // 4. Valid chunked transfer + atomic swap + persisted result verification
        rx.begin(&pub_bytes, "u2".into(), "1.4.1".into(), payload.len() as u32, hash.clone(), &sig).unwrap();
        for (idx, chunk) in payload.chunks(UPDATE_CHUNK_SIZE).enumerate() {
            let off = (idx * UPDATE_CHUNK_SIZE) as u32;
            let _ = rx.push_chunk("u2", off, chunk).unwrap();
        }
        let (staged, bid) = rx.finalize_and_stage("u2", &target_exe).unwrap();
        assert!(staged.exists());
        assert_eq!(bid, build_id_from_bytes(&payload));

        let res_file = dir.join("update_result.json");
        save_pending_update_result(&res_file, "1.4.1", &bid);
        apply_staged_update(LockExecutionMode::SimulatedHeadless, &target_exe).unwrap();
        assert_eq!(fs::read(&target_exe).unwrap(), payload);
        assert_eq!(fs::read(staged_old_path(&target_exe)).unwrap(), b"MZ-OLD-BINARY");
        assert!(!staged.exists());

        let (st, err) = consume_startup_update_result(&res_file, &bid);
        assert_eq!(st, "succeeded");
        assert!(err.is_none());

        // 5. Tampered byte MUST be rejected by SHA-256
        let mut tampered = payload.clone();
        tampered[0x60] ^= 0xAA;
        rx.begin(&pub_bytes, "u3".into(), "1.4.1".into(), tampered.len() as u32, hash, &sig).unwrap();
        rx.push_chunk("u3", 0, &tampered).unwrap();
        assert!(rx.finalize_and_stage("u3", &target_exe).is_err());

        let _ = fs::remove_dir_all(&dir);
    }
}
