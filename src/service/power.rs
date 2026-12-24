use crate::error::{AppError, AppResult};
use crate::net::protocol::PowerAction;
use crate::security::cleanup::spawn_session_end_cleanup;
use crate::security::{LockExecutionMode, SecurityAction, SecurityJournal};
use std::net::UdpSocket;

/// Builds standard 102-byte Wake-on-LAN magic packet: 6x 0xFF followed by 16x MAC address.
pub fn build_wol_packet(mac_str: &str) -> AppResult<[u8; 102]> {
    let cleaned: String = mac_str
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .collect();
    if cleaned.len() != 12 {
        return Err(AppError::Net(format!("Invalid MAC address for WoL: '{mac_str}'")));
    }
    let bytes = hex::decode(cleaned).map_err(|e| AppError::Net(format!("MAC hex error: {e}")))?;
    let mut pkt = [0u8; 102];
    pkt[0..6].fill(0xFF);
    for i in 0..16 {
        let start = 6 + i * 6;
        pkt[start..start + 6].copy_from_slice(&bytes);
    }
    Ok(pkt)
}

pub fn send_wol_magic_packet(mac_str: &str) -> AppResult<()> {
    let pkt = build_wol_packet(mac_str)?;
    let sock = UdpSocket::bind("0.0.0.0:0")?;
    sock.set_broadcast(true)?;
    sock.send_to(&pkt, "255.255.255.255:9")?;
    Ok(())
}

/// Executes remote power command strictly in `LockExecutionMode::Live`.
/// `CloseAllApps` runs asynchronously using the active Server `app_allowlist_csv` so it never blocks TCP heartbeats.
pub fn execute_power_action(
    exec_mode: LockExecutionMode,
    action: PowerAction,
    allowlist_csv: &str,
    journal: &SecurityJournal,
) {
    journal.record(SecurityAction::PowerActionRequested {
        action: format!("{action:?}"),
    });
    if !exec_mode.is_live() {
        return;
    }
    match action {
        PowerAction::CloseAllApps => {
            spawn_session_end_cleanup(exec_mode, true, allowlist_csv.to_string(), journal.clone());
        }
        PowerAction::Reboot => {
            let _ = std::process::Command::new("shutdown")
                .args(["/r", "/t", "3", "/f"])
                .spawn();
        }
        PowerAction::Shutdown => {
            let _ = std::process::Command::new("shutdown")
                .args(["/s", "/t", "3", "/f"])
                .spawn();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wol_magic_packet_layout() {
        let pkt = build_wol_packet("AA:BB:CC:DD:EE:FF").unwrap();
        assert_eq!(&pkt[0..6], &[0xFF; 6]);
        for i in 0..16 {
            assert_eq!(&pkt[6 + i * 6..12 + i * 6], &[0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF]);
        }
        assert!(build_wol_packet("bad-mac").is_err());
    }
}
