---
title: Network Protocol & LAN Discovery
tags:
  - lancafe
  - networking
  - security
  - protocol
aliases:
  - Networking
  - LAN Discovery
  - Wire Protocol
status: phase-2-production
updated: 2026-12-23
---

# Network Protocol & LAN Discovery

Back to [[LanCafe Vault Home]]. Connects [[Tech Stack & System Architecture]], [[Billing & Session Engine]], and [[Windows 10 & 11 Lockdown & Security]].

LanCafe provides **zero-configuration LAN discovery** so newly launched Client PCs locate the Server automatically with zero IP typing, paired with **authenticated encrypted TCP framing** using `ring` (`Ed25519` + `X25519` + `HKDF-SHA256` + `ChaCha20-Poly1305`) so customers on the same LAN cannot spoof unlock or time-extension packets.

## Ports & Transport Summary

| Channel | Protocol | Port / Group | Direction | Purpose |
| :--- | :--- | :--- | :--- | :--- |
| Discovery Beacon | UDP | `49870` | Server → LAN (`255.255.255.255`) | Periodic `3s` Server presence announcement |
| Discovery Multicast | UDP | `49870` / `239.255.76.67` | Server ↔ Client | Backup discovery on switches filtering directed broadcasts |
| Active Probe | UDP | `49870` | Client → LAN → Server unicast reply | `< 20 ms` instant Server lookup on boot/reconnect |
| Control Channel | TCP | `49871` | Client → Server (persistent) | Encrypted AEAD session, billing, policy, app catalog, vouchers, chat, power |
| Wake-on-LAN | UDP | `9` (broadcast) | Server → LAN | Remote magic packet (`6× 0xFF + 16× MAC`) |

Windows Firewall rules are created for `UDP 49870` and `TCP 49871` on `Private` and `Domain` profiles when system deployment is selected. See [[Installer, Deployment & Operations]].

## Zero-Config Dual UDP Discovery (`UDP 49870`)

1. **Server Beacon (`3s` interval):** Broadcasts a compact announcement containing `magic = "LCFD"`, `proto_ver`, `server_name`, `tcp_port` (`49871`), and the Server's `Ed25519` public key fingerprint to `255.255.255.255:49870` and multicast `239.255.76.67:49870`.
2. **Client Active Probe:** On startup or reconnect, sends `ClientDiscover` (`nonce: [u8; 8]`). The Server responds directly via unicast within `< 20 ms`.
3. **Cache & Manual Override:** Verified endpoint and pinned `server_pubkey_hex` are saved to `./data/last_server.json`. Multi-VLAN routed setups can enter a manual `host:port` during setup.

## LAN Threat Model & TOFU Cryptographic Authentication (`TCP 49871`)

> [!warning] Why Plaintext TCP Is Unacceptable in an Internet Cafe
> Customers share the same Layer-2 LAN as the Server and Client PCs. Plaintext commands can be forged with a 5-line script or replayed from packet captures.

### Defense Design
- **Identity Keypairs:** Server and each Client generate persistent `Ed25519` keypairs (`ring::signature::Ed25519KeyPair`) saved under `./data/keys/`.
- **TOFU Pairing (Trust On First Use):**
  - Client pins the Server's `Ed25519` public key fingerprint on first verified connection.
  - Server auto-registers unknown Clients in `terminals` (or holds them in `PendingApproval` when `auto_approve_clients = 0`).
- **Ephemeral Session Keys & AEAD Framing:**
  - `X25519` Diffie-Hellman key exchange authenticated by both peers' `Ed25519` signatures over the transcript `(client_ed_pub || server_ed_pub || client_x_pub || server_x_pub)`.
  - `HKDF-SHA256` derives directional 256-bit `ChaCha20-Poly1305` keys (`c2s_key`, `s2c_key`).
  - Frame layout:

```text
+----------------+--------------------+-----------------------------------+
| len: u32 (LE)  | seq: u64 (LE)      | ChaCha20-Poly1305(payload + 16B)  |
+----------------+--------------------+-----------------------------------+
  max 256 KiB      strictly monotonic   96-bit nonce = [0u8; 4] || seq
                   (replay protection)  AAD = len || seq
```

- Any frame with `seq <= last_seen_seq`, `len > 262144`, or invalid Poly1305 tag drops the connection immediately and writes `REPLAY_DROP` / `AUTH_FAIL` to `audit_logs` (see [[Database Schema]]).

## Handshake & Session Sequence

```mermaid
sequenceDiagram
    participant C as "Client (Win10/11)"
    participant S as "LanCafe Server"

    C->>S: "UDP 49870 ClientDiscover (nonce)"
    S-->>C: "UDP 49870 ServerAnnounce (tcp_port, server_pubkey_fp)"
    C->>S: "TCP 49871 ClientHello (proto_ver, hostname, mac, os_build, ed_pub, x_eph, sig)"
    S-->>C: "TCP 49871 ServerWelcome (terminal_id, display_name, ed_pub, x_eph, sig, approved)"
    Note over C,S: "Both derive c2s_key & s2c_key (ChaCha20-Poly1305)"
    S-->>C: "PolicyUpdate (NoDrives, lockdown flags, app_catalog, allowlist, active rate)"
    C->>S: "RedeemVoucherRequest (code) OR MemberLoginRequest (user, pass)"
    S-->>C: "SessionStart (mode, allocated_sec, username_opt)"
    Note over C: "Hide Lock Overlay, show Mini-HUD [Apps | Chat | End]"
```

## Message Catalog

| Message | Direction | Key Fields | Notes |
| :--- | :--- | :--- | :--- |
| `ClientHello` | C → S | `proto_ver`, `hostname`, `mac`, `os_build`, `client_pubkey`, `eph_pubkey`, `sig` | Initiates authenticated handshake |
| `ServerWelcome` | S → C | `terminal_id`, `display_name`, `server_pubkey`, `eph_pubkey`, `sig`, `approved` | Establishes pinned identity |
| `PolicyUpdate` | S → C | `cafe_name`, `hidden_drives_mask`, `block_alt_tab_when_active`, `allow_guest_self_end`, `close_launchers_on_end`, `disconnect_grace_seconds`, `seconds_per_peso`, `app_allowlist`, `app_catalog` | Live policy + Game/App Launcher Catalog push |
| `SessionSync` | S → C | `session_id`, `state`, `mode`, `role`, `allocated_sec`, `elapsed_sec`, `billable_centavos`, `paused`, `display_user`, `server_utc_ms` | Authoritative state reconciliation |
| `SessionStart` | S → C | `session_id`, `mode`, `allocated_sec`, `display_user` | Unlocks workstation & shows Mini-HUD |
| `SessionTopUp` | S → C | `session_id`, `added_sec`, `new_allocated_sec` | Extends Prepaid timer smoothly |
| `SessionPause` | S → C | `session_id`, `paused`, `server_utc_ms` | Freezes timer & displays paused banner |
| `SessionStop` | S → C | `session_id`, `reason` (`ZeroTime`, `CashierStop`, `MemberLogout`, `GuestEnd`, `Transferred`) | Triggers two-stage cleanup & Lock Overlay |
| `LowTimeWarning` | S → C | `remaining_sec` (`300` or `60`) | Non-focus-stealing top-right toast |
| `MemberLoginRequest` / `Response` | C ↔ S | `username`, `password` → `ok`, `msg`, `balance_centavos` | Server verifies Argon2id hash |
| `MemberLogoutRequest` | C → S | `session_id` | Saves unused Member balance cleanly |
| `RedeemVoucherRequest` / `Response` | C ↔ S | `code` → `ok`, `msg`, `allocated_sec` | Atomic 6-char Prepaid voucher redemption |
| `GuestEndRequest` | C → S | `session_id` | Allowed only when `allow_guest_self_end = 1` |
| `AdminUnlockRequest` / `Response` | C ↔ S | `password` → `ok`, `msg` | Online check (fallback: cached offline Argon2id hash) |
| `MaintenanceSet` | S → C | `enabled` | Enters/exits Admin Maintenance Mode remotely |
| `ChatMsg` | C ↔ S | `sender`, `body`, `sent_utc_ms` | Quick Chat + non-focus-stealing toast |
| `PowerCmd` | S → C | `action` (`Reboot`, `Shutdown`, `CloseAllApps`) | Guarded by `LockExecutionMode::Live` |
| `Heartbeat` / `Pong` | C ↔ S | `ram_mb`, `lock_state`, `uptime_s` / `server_utc_ms` | `5s` cadence, `15s` offline detection |

## Heartbeat, Clock Drift & 60s Offline Disconnect Policy

- **Heartbeat Cadence:** Client sends `Heartbeat` every **5 seconds**; Server marks a station `Offline` after **15 seconds** without traffic (preserving active sessions for brownout recovery).
- **Clock Drift Immunity:** Client countdowns use `std::time::Instant` reconciled against `server_utc_ms` deltas, defeating Windows clock tampering.
- **Disconnect Grace (`60s` default):** If TCP drops mid-session, the Client retries discovery/reconnect with backoff (`1s → 2s → 5s`). After `disconnect_grace_seconds` (`60s` default, configurable in Settings), the Client pauses/locks locally until reconnected, preventing Ethernet cable-pulling exploits.

## Related Notes

- [[Tech Stack & System Architecture]]
- [[Billing & Session Engine]]
- [[Database Schema]]
- [[Windows 10 & 11 Lockdown & Security]]
- [[Testing Strategy & Dev Safety]]
