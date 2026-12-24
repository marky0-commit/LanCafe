use crate::config::atomic_write;
use crate::error::{AppError, AppResult};
use crate::net::crypto::verify_ed25519;
use crate::security::LockExecutionMode;
use ring::digest::{digest, SHA256};
use std::fs;
use std::path::{Path, PathBuf};

pub const MAX_UPDATE_BYTES: usize = 32 * 1024 * 1024; // 32 MiB cap
pub const UPDATE_CHUNK_SIZE: usize = 65_536; // 64 KiB encrypted chunks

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

#[derive(Debug, Default)]
pub struct ClientUpdateReceiver {
    pub update_id: String,
    pub version: String,
    pub total_size: usize,
    pub sha256_hex: String,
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
        if size < 64 || size > MAX_UPDATE_BYTES {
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

    pub fn finalize_and_stage(&mut self, update_id: &str, target_exe: &Path) -> AppResult<PathBuf> {
        if self.update_id != update_id || self.buf.len() != self.total_size {
            self.reset();
            return Err(AppError::Net("Incomplete update payload".into()));
        }
        let got_sha = sha256_hex(&self.buf);
        if got_sha != self.sha256_hex {
            self.reset();
            return Err(AppError::Auth("Update SHA-256 mismatch (corrupted or tampered)".into()));
        }
        if &self.buf[0..2] != b"MZ" {
            self.reset();
            return Err(AppError::Net("Update binary is not a valid Windows PE executable".into()));
        }
        let staged = staged_new_path(target_exe);
        atomic_write(&staged, &self.buf)?;
        self.reset();
        Ok(staged)
    }

    pub fn reset(&mut self) {
        self.update_id.clear();
        self.version.clear();
        self.total_size = 0;
        self.sha256_hex.clear();
        self.buf.clear();
    }
}

pub fn staged_new_path(target_exe: &Path) -> PathBuf {
    target_exe.with_file_name("lancafe.exe.new")
}

pub fn staged_old_path(target_exe: &Path) -> PathBuf {
    target_exe.with_file_name("lancafe.exe.old")
}

/// Atomically swaps `lancafe.exe` -> `lancafe.exe.old` and `lancafe.exe.new` -> `lancafe.exe`.
/// In `Live` mode, spawns the new elevated `--client-agent` and exits so the update takes effect immediately.
pub fn apply_staged_update(exec_mode: LockExecutionMode, target_exe: &Path) -> AppResult<()> {
    let new_exe = staged_new_path(target_exe);
    let old_exe = staged_old_path(target_exe);
    if !new_exe.is_file() {
        return Err(AppError::Net("Staged update file lancafe.exe.new missing".into()));
    }
    if old_exe.exists() {
        let _ = fs::remove_file(&old_exe);
    }
    if target_exe.exists() {
        fs::rename(target_exe, &old_exe)?;
    }
    fs::rename(&new_exe, target_exe)?;

    if exec_mode.is_live() {
        let mut cmd = std::process::Command::new(target_exe);
        cmd.arg("--client-agent");
        if let Some(dir) = target_exe.parent() {
            cmd.current_dir(dir);
        }
        let _ = cmd.spawn();
        std::process::exit(0);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::crypto::IdentityKey;

    #[test]
    fn lan_updater_sha256_signature_and_atomic_swap() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(".build_tmp")
            .join(format!("updater_test_{}", crate::config::new_uuid_v4()));
        fs::create_dir_all(&dir).unwrap();
        let target_exe = dir.join("lancafe.exe");
        fs::write(&target_exe, b"MZ-OLD-BINARY").unwrap();

        let id = IdentityKey::generate_ephemeral().unwrap();
        let pub_bytes = id.public_key_bytes();

        let mut payload = vec![0u8; 150_000];
        payload[0] = b'M';
        payload[1] = b'Z';
        for (i, b) in payload.iter_mut().enumerate().skip(2) {
            *b = (i % 251) as u8;
        }
        let hash = sha256_hex(&payload);
        let sig = id.sign(&build_update_signing_transcript("1.3.0", payload.len() as u32, &hash));

        // Wrong signature must be rejected
        let mut bad_sig = sig;
        bad_sig[0] ^= 0xFF;
        let mut rx = ClientUpdateReceiver::default();
        assert!(rx.begin(&pub_bytes, "u1".into(), "1.3.0".into(), payload.len() as u32, hash.clone(), &bad_sig).is_err());

        // Valid chunked transfer + atomic swap
        rx.begin(&pub_bytes, "u2".into(), "1.3.0".into(), payload.len() as u32, hash.clone(), &sig).unwrap();
        for (idx, chunk) in payload.chunks(UPDATE_CHUNK_SIZE).enumerate() {
            let off = (idx * UPDATE_CHUNK_SIZE) as u32;
            let _ = rx.push_chunk("u2", off, chunk).unwrap();
        }
        let staged = rx.finalize_and_stage("u2", &target_exe).unwrap();
        assert!(staged.exists());

        apply_staged_update(LockExecutionMode::SimulatedHeadless, &target_exe).unwrap();
        assert_eq!(fs::read(&target_exe).unwrap(), payload);
        assert_eq!(fs::read(staged_old_path(&target_exe)).unwrap(), b"MZ-OLD-BINARY");
        assert!(!staged.exists());

        // Tampered byte must be rejected by SHA-256
        let mut tampered = payload.clone();
        tampered[42] ^= 0xAA;
        rx.begin(&pub_bytes, "u3".into(), "1.3.0".into(), tampered.len() as u32, hash, &sig).unwrap();
        rx.push_chunk("u3", 0, &tampered).unwrap();
        assert!(rx.finalize_and_stage("u3", &target_exe).is_err());

        let _ = fs::remove_dir_all(&dir);
    }
}
