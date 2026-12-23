use crate::config::atomic_write;
use crate::error::{AppError, AppResult};
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, CHACHA20_POLY1305};
use ring::agreement::{agree_ephemeral, EphemeralPrivateKey, UnparsedPublicKey, X25519};
use ring::digest::{digest, SHA256};
use ring::hkdf::{KeyType, Salt, HKDF_SHA256};
use ring::rand::SystemRandom;
use ring::signature::{Ed25519KeyPair, KeyPair, UnparsedPublicKey as SigPubKey, ED25519};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;

#[allow(dead_code)]
pub struct IdentityKey {
    pkcs8_bytes: Vec<u8>,
    keypair: Ed25519KeyPair,
}

impl IdentityKey {
    pub fn load_or_generate(path: &Path) -> AppResult<Self> {
        if path.exists() {
            let pkcs8 = std::fs::read(path)?;
            if let Ok(kp) = Ed25519KeyPair::from_pkcs8(&pkcs8) {
                return Ok(Self {
                    pkcs8_bytes: pkcs8,
                    keypair: kp,
                });
            }
        }
        let rng = SystemRandom::new();
        let doc = Ed25519KeyPair::generate_pkcs8(&rng)
            .map_err(|_| AppError::Crypto("Ed25519 keygen failed".into()))?;
        let pkcs8 = doc.as_ref().to_vec();
        let kp = Ed25519KeyPair::from_pkcs8(&pkcs8)
            .map_err(|_| AppError::Crypto("Ed25519 reload failed".into()))?;
        atomic_write(path, &pkcs8)?;
        Ok(Self {
            pkcs8_bytes: pkcs8,
            keypair: kp,
        })
    }

    #[allow(dead_code)]
    pub fn generate_ephemeral() -> AppResult<Self> {
        let rng = SystemRandom::new();
        let doc = Ed25519KeyPair::generate_pkcs8(&rng)
            .map_err(|_| AppError::Crypto("Ed25519 ephemeral keygen failed".into()))?;
        let pkcs8 = doc.as_ref().to_vec();
        let kp = Ed25519KeyPair::from_pkcs8(&pkcs8)
            .map_err(|_| AppError::Crypto("Ed25519 ephemeral parse failed".into()))?;
        Ok(Self {
            pkcs8_bytes: pkcs8,
            keypair: kp,
        })
    }

    #[allow(dead_code)]
    pub fn clone_key(&self) -> AppResult<Self> {
        let kp = Ed25519KeyPair::from_pkcs8(&self.pkcs8_bytes)
            .map_err(|_| AppError::Crypto("Ed25519 clone failed".into()))?;
        Ok(Self {
            pkcs8_bytes: self.pkcs8_bytes.clone(),
            keypair: kp,
        })
    }

    pub fn public_key_bytes(&self) -> [u8; 32] {
        let mut out = [0u8; 32];
        out.copy_from_slice(self.keypair.public_key().as_ref());
        out
    }

    #[allow(dead_code)]
    pub fn public_key_hex(&self) -> String {
        hex::encode(self.public_key_bytes())
    }

    #[allow(dead_code)]
    pub fn terminal_id(&self) -> String {
        let d = digest(&SHA256, &self.public_key_bytes());
        hex::encode(&d.as_ref()[..16])
    }

    pub fn fingerprint(&self) -> String {
        let d = digest(&SHA256, &self.public_key_bytes());
        hex::encode(&d.as_ref()[..8])
    }

    pub fn sign(&self, message: &[u8]) -> [u8; 64] {
        let sig = self.keypair.sign(message);
        let mut out = [0u8; 64];
        out.copy_from_slice(sig.as_ref());
        out
    }
}

pub fn verify_ed25519(pubkey: &[u8], message: &[u8], signature: &[u8]) -> bool {
    if pubkey.len() != 32 || signature.len() != 64 {
        return false;
    }
    SigPubKey::new(&ED25519, pubkey)
        .verify(message, signature)
        .is_ok()
}

pub struct EphemeralDh {
    priv_key: EphemeralPrivateKey,
    pub pub_bytes: [u8; 32],
}

impl EphemeralDh {
    pub fn new() -> AppResult<Self> {
        let rng = SystemRandom::new();
        let priv_key = EphemeralPrivateKey::generate(&X25519, &rng)
            .map_err(|_| AppError::Crypto("X25519 keygen failed".into()))?;
        let pub_key = priv_key
            .compute_public_key()
            .map_err(|_| AppError::Crypto("X25519 pubkey failed".into()))?;
        let mut pub_bytes = [0u8; 32];
        pub_bytes.copy_from_slice(pub_key.as_ref());
        Ok(Self { priv_key, pub_bytes })
    }

    pub fn derive_keys(self, peer_x_pub: &[u8; 32], is_server: bool) -> AppResult<SessionCipher> {
        let peer = UnparsedPublicKey::new(&X25519, peer_x_pub);
        let (tx_raw, rx_raw) = agree_ephemeral(self.priv_key, &peer, |shared| {
            let salt = Salt::new(HKDF_SHA256, b"LanCafe-v1-AEAD-Keys");
            let prk = salt.extract(shared);
            let mut c2s = [0u8; 32];
            let mut s2c = [0u8; 32];
            let okm_c = prk
                .expand(&[b"c2s"], KeyLen32)
                .expect("hkdf expand c2s");
            okm_c.fill(&mut c2s).expect("hkdf fill c2s");
            let okm_s = prk
                .expand(&[b"s2c"], KeyLen32)
                .expect("hkdf expand s2c");
            okm_s.fill(&mut s2c).expect("hkdf fill s2c");
            if is_server {
                (s2c, c2s)
            } else {
                (c2s, s2c)
            }
        })
        .map_err(|_| AppError::Crypto("X25519 agreement failed".into()))?;

        let tx_key = LessSafeKey::new(
            UnboundKey::new(&CHACHA20_POLY1305, &tx_raw)
                .map_err(|_| AppError::Crypto("AEAD tx key failed".into()))?,
        );
        let rx_key = LessSafeKey::new(
            UnboundKey::new(&CHACHA20_POLY1305, &rx_raw)
                .map_err(|_| AppError::Crypto("AEAD rx key failed".into()))?,
        );
        Ok(SessionCipher {
            tx_key,
            rx_key,
            tx_seq: 0,
            last_rx_seq: 0,
        })
    }
}

struct KeyLen32;
impl KeyType for KeyLen32 {
    fn len(&self) -> usize {
        32
    }
}

pub fn build_handshake_transcript(
    client_ed_pub: &[u8; 32],
    server_ed_pub: &[u8; 32],
    client_x_pub: &[u8; 32],
    server_x_pub: &[u8; 32],
) -> Vec<u8> {
    let mut t = Vec::with_capacity(140);
    t.extend_from_slice(b"LANCAFE-HS-V1");
    t.extend_from_slice(client_ed_pub);
    t.extend_from_slice(server_ed_pub);
    t.extend_from_slice(client_x_pub);
    t.extend_from_slice(server_x_pub);
    t
}

/// Encrypted length-prefixed framing with strictly monotonic sequence numbers (replay protection).
/// Wire layout: [len: u32 LE][seq: u64 LE][ChaCha20-Poly1305(plaintext) + 16B tag]
pub struct SessionCipher {
    tx_key: LessSafeKey,
    rx_key: LessSafeKey,
    tx_seq: u64,
    last_rx_seq: u64,
}

impl SessionCipher {
    pub fn seal_frame(&mut self, plaintext: &[u8]) -> AppResult<Vec<u8>> {
        self.tx_seq = self.tx_seq.checked_add(1).ok_or_else(|| AppError::Crypto("seq overflow".into()))?;
        let seq = self.tx_seq;
        let mut nonce_bytes = [0u8; 12];
        nonce_bytes[4..12].copy_from_slice(&seq.to_le_bytes());
        let nonce = Nonce::assume_unique_for_key(nonce_bytes);

        let mut ct = plaintext.to_vec();
        let len = (ct.len() + 16) as u32;
        if len as usize > crate::net::MAX_FRAME_LEN {
            return Err(AppError::Net("Frame exceeds MAX_FRAME_LEN".into()));
        }
        let mut aad_bytes = [0u8; 12];
        aad_bytes[0..4].copy_from_slice(&len.to_le_bytes());
        aad_bytes[4..12].copy_from_slice(&seq.to_le_bytes());
        self.tx_key
            .seal_in_place_append_tag(nonce, Aad::from(&aad_bytes), &mut ct)
            .map_err(|_| AppError::Crypto("AEAD seal failed".into()))?;

        let mut frame = Vec::with_capacity(12 + ct.len());
        frame.extend_from_slice(&aad_bytes);
        frame.extend_from_slice(&ct);
        Ok(frame)
    }

    pub fn open_frame(&mut self, len: u32, seq: u64, ciphertext_and_tag: &mut [u8]) -> AppResult<Vec<u8>> {
        if len as usize > crate::net::MAX_FRAME_LEN || len < 16 {
            return Err(AppError::Net("Invalid encrypted frame length".into()));
        }
        if seq == 0 || seq <= self.last_rx_seq {
            return Err(AppError::Auth(format!(
                "Replay attack rejected (seq={seq}, last={})",
                self.last_rx_seq
            )));
        }
        let mut nonce_bytes = [0u8; 12];
        nonce_bytes[4..12].copy_from_slice(&seq.to_le_bytes());
        let nonce = Nonce::assume_unique_for_key(nonce_bytes);

        let mut aad_bytes = [0u8; 12];
        aad_bytes[0..4].copy_from_slice(&len.to_le_bytes());
        aad_bytes[4..12].copy_from_slice(&seq.to_le_bytes());
        let plain = self
            .rx_key
            .open_in_place(nonce, Aad::from(&aad_bytes), ciphertext_and_tag)
            .map_err(|_| AppError::Auth("AEAD authentication failed (tampered frame)".into()))?;
        self.last_rx_seq = seq;
        Ok(plain.to_vec())
    }

    pub fn send_msg(&mut self, stream: &mut TcpStream, msg: &crate::net::protocol::WireMessage) -> AppResult<()> {
        let plain = bincode::serialize(msg)
            .map_err(|e| AppError::Net(format!("Serialize wire msg: {e}")))?;
        let frame = self.seal_frame(&plain)?;
        stream.write_all(&frame)?;
        stream.flush()?;
        Ok(())
    }

    pub fn recv_msg(&mut self, stream: &mut TcpStream) -> AppResult<crate::net::protocol::WireMessage> {
        let mut hdr = [0u8; 12];
        stream.read_exact(&mut hdr)?;
        let len = u32::from_le_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
        let seq = u64::from_le_bytes([
            hdr[4], hdr[5], hdr[6], hdr[7], hdr[8], hdr[9], hdr[10], hdr[11],
        ]);
        if len as usize > crate::net::MAX_FRAME_LEN || len < 16 {
            return Err(AppError::Net("Frame length out of bounds".into()));
        }
        let mut buf = vec![0u8; len as usize];
        stream.read_exact(&mut buf)?;
        let plain = self.open_frame(len, seq, &mut buf)?;
        bincode::deserialize(&plain).map_err(|e| AppError::Net(format!("Deserialize wire msg: {e}")))
    }
}

/// Plaintext length-prefixed framing used ONLY for the initial signed Hello/Welcome handshake.
pub fn write_plain_frame(stream: &mut TcpStream, bytes: &[u8]) -> AppResult<()> {
    let len = bytes.len() as u32;
    if len as usize > crate::net::MAX_FRAME_LEN {
        return Err(AppError::Net("Handshake frame too large".into()));
    }
    stream.write_all(&len.to_le_bytes())?;
    stream.write_all(bytes)?;
    stream.flush()?;
    Ok(())
}

pub fn read_plain_frame(stream: &mut TcpStream) -> AppResult<Vec<u8>> {
    let mut len_buf = [0u8; 4];
    stream.read_exact(&mut len_buf)?;
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > crate::net::MAX_FRAME_LEN {
        return Err(AppError::Net("Invalid handshake frame length".into()));
    }
    let mut buf = vec![0u8; len];
    stream.read_exact(&mut buf)?;
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aead_roundtrip_replay_and_tamper_rejected() {
        let client_ed = IdentityKey::generate_ephemeral().unwrap();
        let server_ed = IdentityKey::generate_ephemeral().unwrap();
        let c_dh = EphemeralDh::new().unwrap();
        let s_dh = EphemeralDh::new().unwrap();
        let c_pub = c_dh.pub_bytes;
        let s_pub = s_dh.pub_bytes;

        let transcript = build_handshake_transcript(
            &client_ed.public_key_bytes(),
            &server_ed.public_key_bytes(),
            &c_pub,
            &s_pub,
        );
        let sig = server_ed.sign(&transcript);
        assert!(verify_ed25519(&server_ed.public_key_bytes(), &transcript, &sig));

        let mut c_cipher = c_dh.derive_keys(&s_pub, false).unwrap();
        let mut s_cipher = s_dh.derive_keys(&c_pub, true).unwrap();

        let frame = c_cipher.seal_frame(b"SessionStart:PC-01:3600").unwrap();
        let len = u32::from_le_bytes([frame[0], frame[1], frame[2], frame[3]]);
        let seq = u64::from_le_bytes([
            frame[4], frame[5], frame[6], frame[7], frame[8], frame[9], frame[10], frame[11],
        ]);
        let ct = frame[12..].to_vec();
        let opened = s_cipher.open_frame(len, seq, &mut ct.clone()).unwrap();
        assert_eq!(opened, b"SessionStart:PC-01:3600");

        // Replay must be rejected
        let mut ct_replay = frame[12..].to_vec();
        assert!(s_cipher.open_frame(len, seq, &mut ct_replay).is_err());

        // Tampered ciphertext must be rejected
        let frame2 = c_cipher.seal_frame(b"TopUp:100").unwrap();
        let len2 = u32::from_le_bytes([frame2[0], frame2[1], frame2[2], frame2[3]]);
        let seq2 = u64::from_le_bytes([
            frame2[4], frame2[5], frame2[6], frame2[7], frame2[8], frame2[9], frame2[10], frame2[11],
        ]);
        let mut ct_tamper = frame2[12..].to_vec();
        ct_tamper[0] ^= 0xFF;
        assert!(s_cipher.open_frame(len2, seq2, &mut ct_tamper).is_err());
    }
}
