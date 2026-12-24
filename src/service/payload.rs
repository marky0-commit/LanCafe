use crate::config::now_utc_ms;
use crate::error::{AppError, AppResult};
use crate::service::updater::validate_pe_x64_binary;
use flate2::read::GzDecoder;
use std::fs;
use std::io::Read;
use std::path::Path;

const EMBEDDED_SERVER_GZ: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/LanCafeServer.exe.gz"));
const EMBEDDED_CLIENT_GZ: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/LanCafeClient.exe.gz"));

/// Returns `true` when `LanCafe-Setup.exe` was built with real embedded Server + Client payloads.
pub fn has_embedded_payloads() -> bool {
    !EMBEDDED_SERVER_GZ.is_empty() && !EMBEDDED_CLIENT_GZ.is_empty()
}

/// Decompresses a GZIP-compressed payload into raw bytes.
pub fn decompress_gz_bytes(gz: &[u8]) -> AppResult<Vec<u8>> {
    if gz.is_empty() {
        return Err(AppError::Policy(
            "Embedded installer payload is missing (build LanCafe-Setup with embedded payloads)".into(),
        ));
    }
    let mut decoder = GzDecoder::new(gz);
    let mut out = Vec::new();
    decoder
        .read_to_end(&mut out)
        .map_err(|e| AppError::Policy(format!("Failed to decompress embedded binary: {e}")))?;
    Ok(out)
}

/// Writes an executable payload safely into `dest`, validating its `x86_64` PE header
/// and rotating any temporarily locked existing binary aside cleanly.
pub fn write_pe_binary_safely(raw_pe: &[u8], dest: &Path) -> AppResult<()> {
    validate_pe_x64_binary(raw_pe)?;
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = dest.with_extension("exe.part");
    fs::write(&tmp, raw_pe)?;
    if dest.exists() {
        if fs::remove_file(dest).is_err() {
            let fname = dest
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("lancafe.exe");
            let rotated = dest.with_file_name(format!("{fname}.old.{}", now_utc_ms()));
            let _ = fs::rename(dest, &rotated);
        }
    }
    fs::rename(&tmp, dest)?;
    Ok(())
}

pub fn extract_server_binary(dest: &Path) -> AppResult<()> {
    let raw = decompress_gz_bytes(EMBEDDED_SERVER_GZ)?;
    write_pe_binary_safely(&raw, dest)
}

pub fn extract_client_binary(dest: &Path) -> AppResult<()> {
    let raw = decompress_gz_bytes(EMBEDDED_CLIENT_GZ)?;
    write_pe_binary_safely(&raw, dest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::updater::make_mock_pe_x64_bytes;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use std::io::Write;
    use std::path::PathBuf;

    #[test]
    fn gzip_payload_roundtrip_and_pe_validation() {
        let raw = make_mock_pe_x64_bytes(96_000);
        let mut enc = GzEncoder::new(Vec::new(), Compression::best());
        enc.write_all(&raw).unwrap();
        let gz = enc.finish().unwrap();
        assert!(gz.len() < raw.len());

        let decoded = decompress_gz_bytes(&gz).unwrap();
        assert_eq!(decoded, raw);

        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(".build_tmp")
            .join(format!("payload_test_{}", crate::config::new_uuid_v4()));
        let out_exe = dir.join("LanCafeClient.exe");
        write_pe_binary_safely(&decoded, &out_exe).unwrap();
        assert_eq!(fs::read(&out_exe).unwrap(), raw);

        // Non-PE payload MUST be rejected
        assert!(write_pe_binary_safely(b"not a windows executable", &out_exe).is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
