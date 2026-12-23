pub mod client;
pub mod crypto;
pub mod discovery;
pub mod protocol;
pub mod server;

pub const DISCOVERY_MAGIC: &[u8; 4] = b"LCFD";
pub const DISCOVERY_MULTICAST_ADDR: &str = "239.255.76.67";
pub const PROTO_VERSION: u16 = 1;
pub const MAX_FRAME_LEN: usize = 262_144; // 256 KiB cap
