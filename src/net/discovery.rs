use crate::config::random_bytes;
use crate::net::protocol::{DiscoveryKind, DiscoveryPacket};
use crate::net::{DISCOVERY_MAGIC, DISCOVERY_MULTICAST_ADDR, PROTO_VERSION};
use socket2::{Domain, Protocol, Socket, Type};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct DiscoveredServer {
    pub ip: String,
    pub tcp_port: u16,
    pub server_name: String,
    pub server_pubkey_fp: String,
}

pub fn spawn_discovery_responder(
    udp_port: u16,
    tcp_port: u16,
    server_name: String,
    server_pubkey_fp: String,
    stop: Arc<AtomicBool>,
) -> Option<u16> {
    let sock = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)).ok()?;
    let _ = sock.set_reuse_address(true);
    let _ = sock.set_broadcast(true);
    let bind_addr = SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, udp_port);
    sock.bind(&bind_addr.into()).ok()?;
    let actual_port = sock.local_addr().ok()?.as_socket_ipv4()?.port();
    let std_sock: UdpSocket = sock.into();
    let _ = std_sock.set_read_timeout(Some(Duration::from_millis(300)));
    if let Ok(mcast) = DISCOVERY_MULTICAST_ADDR.parse::<Ipv4Addr>() {
        let _ = std_sock.join_multicast_v4(&mcast, &Ipv4Addr::UNSPECIFIED);
    }

    thread::Builder::new()
        .name("lancafe-udp-discovery".into())
        .spawn(move || {
            let mut buf = [0u8; 1024];
            let mut last_beacon = Instant::now() - Duration::from_secs(10);
            let mcast_target: Option<SocketAddr> = format!("{DISCOVERY_MULTICAST_ADDR}:{actual_port}")
                .parse()
                .ok();
            let bcast_target: SocketAddr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::BROADCAST, actual_port));

            while !stop.load(Ordering::Relaxed) {
                // Periodic 3s LAN beacon (only when bound to standard non-loopback ports)
                if actual_port != 0 && last_beacon.elapsed() >= Duration::from_secs(3) {
                    last_beacon = Instant::now();
                    let pkt = DiscoveryPacket {
                        magic: *DISCOVERY_MAGIC,
                        proto_ver: PROTO_VERSION,
                        kind: DiscoveryKind::ServerAnnounce {
                            nonce: [0u8; 8],
                            server_name: server_name.clone(),
                            tcp_port,
                            server_pubkey_fp: server_pubkey_fp.clone(),
                        },
                    };
                    if let Ok(bytes) = bincode::serialize(&pkt) {
                        let _ = std_sock.send_to(&bytes, bcast_target);
                        if let Some(mt) = mcast_target {
                            let _ = std_sock.send_to(&bytes, mt);
                        }
                    }
                }

                if let Ok((n, src)) = std_sock.recv_from(&mut buf) {
                    if let Ok(pkt) = bincode::deserialize::<DiscoveryPacket>(&buf[..n]) {
                        if pkt.magic == *DISCOVERY_MAGIC && pkt.proto_ver == PROTO_VERSION {
                            if let DiscoveryKind::ClientDiscover { nonce } = pkt.kind {
                                let reply = DiscoveryPacket {
                                    magic: *DISCOVERY_MAGIC,
                                    proto_ver: PROTO_VERSION,
                                    kind: DiscoveryKind::ServerAnnounce {
                                        nonce,
                                        server_name: server_name.clone(),
                                        tcp_port,
                                        server_pubkey_fp: server_pubkey_fp.clone(),
                                    },
                                };
                                if let Ok(bytes) = bincode::serialize(&reply) {
                                    let _ = std_sock.send_to(&bytes, src);
                                }
                            }
                        }
                    }
                }
            }
        })
        .ok()?;
    Some(actual_port)
}

/// Active UDP discovery probe supporting both LAN broadcast and direct unicast target (used in tests).
pub fn discover_server(udp_port: u16, direct_target: Option<Ipv4Addr>, timeout: Duration) -> Option<DiscoveredServer> {
    let sock = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)).ok()?;
    let _ = sock.set_broadcast(true);
    sock.bind(&SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0).into()).ok()?;
    let std_sock: UdpSocket = sock.into();
    let _ = std_sock.set_read_timeout(Some(Duration::from_millis(120)));

    let nonce = random_bytes::<8>().unwrap_or([1, 2, 3, 4, 5, 6, 7, 8]);
    let probe = DiscoveryPacket {
        magic: *DISCOVERY_MAGIC,
        proto_ver: PROTO_VERSION,
        kind: DiscoveryKind::ClientDiscover { nonce },
    };
    let bytes = bincode::serialize(&probe).ok()?;

    if let Some(ip) = direct_target {
        let _ = std_sock.send_to(&bytes, SocketAddrV4::new(ip, udp_port));
    } else {
        let _ = std_sock.send_to(&bytes, SocketAddrV4::new(Ipv4Addr::BROADCAST, udp_port));
        if let Ok(mcast) = DISCOVERY_MULTICAST_ADDR.parse::<Ipv4Addr>() {
            let _ = std_sock.send_to(&bytes, SocketAddrV4::new(mcast, udp_port));
        }
        let _ = std_sock.send_to(&bytes, SocketAddrV4::new(Ipv4Addr::LOCALHOST, udp_port));
    }

    let deadline = Instant::now() + timeout;
    let mut buf = [0u8; 1024];
    while Instant::now() < deadline {
        if let Ok((n, src)) = std_sock.recv_from(&mut buf) {
            if let Ok(pkt) = bincode::deserialize::<DiscoveryPacket>(&buf[..n]) {
                if pkt.magic == *DISCOVERY_MAGIC && pkt.proto_ver == PROTO_VERSION {
                    if let DiscoveryKind::ServerAnnounce {
                        server_name,
                        tcp_port,
                        server_pubkey_fp,
                        ..
                    } = pkt.kind
                    {
                        let reply_ip = if direct_target == Some(Ipv4Addr::LOCALHOST) {
                            Ipv4Addr::LOCALHOST.to_string()
                        } else {
                            src.ip().to_string()
                        };
                        return Some(DiscoveredServer {
                            ip: reply_ip,
                            tcp_port,
                            server_name,
                            server_pubkey_fp,
                        });
                    }
                }
            }
        }
    }
    None
}
