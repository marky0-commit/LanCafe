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
status: phase-2-v1.6.0
updated: 2026-12-24
---

# Network Protocol & LAN Discovery

Back to [[LanCafe Vault Home]]. Connects [[Tech Stack & System Architecture]], [[Billing & Session Engine]], and [[Windows 10 & 11 Lockdown & Security]].

LanCafe provides **zero-configuration LAN discovery** (`UDP 49870`), **authenticated encrypted TCP framing** (`TCP 49871`), **hardware-ID terminal deduplication**, **offline session survival**, and **server-authoritative clock synchronization**.

## Ports & Transport Summary

| Channel | Protocol | Port / Group | Direction | Purpose |
| :--- | :--- | :--- | :--- | :--- |
| Discovery Beacon | UDP | `49870` | Server → LAN (`255.255.255.255`) | Periodic `3s` Server presence announcement |
| Discovery Multicast | UDP | `49870` / `239.255.76.67` | Server ↔ Client | Backup discovery on switches filtering broadcasts |
| Active Probe | UDP | `49870` | Client → LAN → Server unicast reply | `< 20 ms` instant Server lookup on boot/reconnect |
| Control Channel | TCP | `49871` | Client → Server (persistent) | Encrypted `ChaCha20-Poly1305` AEAD control, billing, policy, reconcile, chat, power |
| Wake-on-LAN | UDP | `9` (broadcast) | Server → LAN | Remote magic packet (`6× 0xFF + 16× MAC`) |

## Hardware-ID Terminal Deduplication & `conn_epoch`

To eliminate duplicate PC cards after Windows Sign-Out / Sign-In, network drops, or client restarts:

- **Persistent Hardware ID:** `ClientHello.hardware_id` carries `SHA-256("LANCAFE-HWID-V2:" + MachineGuid + ":" + PrimaryMAC)`.
- **Server Rebind:** `Database::upsert_terminal_tofu` matches existing terminals by `id`, `pubkey_hex`, OR non-empty `mac_address`, updating the **existing row** instead of inserting a duplicate card.
- **Epoch-Guarded Socket Cleanup:** `ServerState.conn_epochs[terminal_id]` increments monotonically on every accepted handshake. When an older socket thread finally closes, it removes `tx_map` / marks `Offline` **only if its epoch still matches the current active epoch**, guaranteeing rapid reconnects never flicker offline.
- **Fast Dead-Peer Detection:** Low-latency TCP keepalive (`5s` idle / `2s` interval) + `3s` Client heartbeat + `10s` Server offline timeout.

## Offline Session Continuity & Reconnect Reconciliation

> [!important] Zero Lock-Out During Server Restarts or Crashes
> If the Server stops, crashes, or restarts mid-session, active Clients **never freeze timers or lock out paying users**.

1. **Local Monotonic Counting:** A dedicated Client ticker thread advances `elapsed_seconds` using `GetTickCount64()` monotonic milliseconds independently of TCP connectivity (and independently of Windows wall-clock edits!).
2. **Encrypted Local State (`active_session.bin`):** Every **`3 seconds`** (and immediately on start/pause/expiry), the Client saves `PersistedClientSession` sealed with **`ChaCha20-Poly1305`** (key derived via `HKDF-SHA256` from client identity seed + `hardware_id`) so customers cannot edit remaining seconds on disk.
3. **Offline Warnings & Expiry:** Even while offline, Clients show `5:00` / `1:00` low-time toasts and, if Prepaid/Member hits `00:00`, clean apps, lock the screen, and flag `completed_offline = true`.
4. **Reconnect Reconciliation (`ClientReconcile`):** Immediately after completing the encrypted handshake, the Client sends `WireMessage::ClientReconcile(Option<ClientSessionReport>)`. The Server reconciles to `max(server_elapsed, client_elapsed)` (or finalizes `completed_offline` sessions and deducts Member wallets) so the Server reflects true elapsed time instead of stale pre-crash data.

## Authoritative Server Clock Sync

On `ServerWelcome`, `SessionSync`, `SessionStart`, `SessionPause`, `SessionTimeAdjust`, and every `3s` `Pong`, the Server sends `server_utc_ms`. The Client updates `ServerClockSync(anchor_server_utc_ms, GetTickCount64())` so displayed clocks and session timestamps always track the Server's clock even if Windows local time is altered.

## Key Message Catalog Additions (v1.1)

| Message | Direction | Purpose |
| :--- | :--- | :--- |
| `ClientHello` | C → S | Now includes `hardware_id` (`MachineGuid` + MAC hash) |
| `PolicyUpdate` | S → C | Now includes granular toggles: `block_task_manager`, `block_control_panel_settings`, `block_regedit_shells`, `hide_game_drives_enabled` |
| `ClientReconcile` | C → S | Reconciles offline-elapsed or offline-completed session state on reconnect |
| `SessionTimeAdjust` | S → C | Instant push for 1-click `+ Add` / `− Subtract` time changes |
| `ScreenStreamControl` | S → C | Lease-based (`4.5s`) on-demand screen streaming control (`enable`, `max_width`, `max_height`, `fps_x10`, `jpeg_quality`) |
| `ScreenFrame` | C → S | Scaled JPEG frame (`~480×270 @ 1.5 FPS` grid, `~1280×720 @ 4.5 FPS` focus); `MAX_FRAME_LEN = 1 MiB` |
| `Heartbeat` / `Pong` | C ↔ S | `3s` cadence, `10s` timeout, carries `server_utc_ms` clock anchor |

## On-Demand Live Client Screen View (Zero Idle Overhead)

- **Strictly Lease-Driven:** Clients never capture or transmit screenshots unless subscribed via `ScreenStreamControl { enable: true, lease_ms: 4500 }`. Closing the Focus modal, leaving `Live Screens`, or disconnecting stops streaming immediately (and expires automatically if the Server stops renewing leases).
- **Single-Frame Bounded Memory:** `ServerState.live_frames` holds at most one latest JPEG frame per subscribed PC (`Arc<Vec<u8>>`).
- **Lightweight GDI Capture (`src/net/screen_capture.rs`):** Uses `StretchBlt(HALFTONE)` into a top-down 32-bpp `CreateDIBSection`, releases all GDI handles immediately, and JPEG-encodes (`quality 55–65`) via `image::codecs::jpeg::JpegEncoder`. In `SimulatedHeadless`, synthesizes a gradient frame without touching `GetDC`.

See [[Tech Stack & System Architecture]] for framing layout (`[len: u32][seq: u64][AEAD ciphertext + 16B tag]`) and [[Billing & Session Engine]] for rounding rules.

## Planned v1.3 Protocol Extensions (LAN Updater & Policy Sync)

| Message | Direction | Purpose |
| :--- | :--- | :--- |
| `UpdateOffer` | S → C | Announces new `lancafe.exe` version, total byte size, SHA-256 digest, and Server Ed25519 signature |
| `UpdateChunk` | S → C | Transfers `64 KiB` encrypted binary chunk (`offset`, `bytes`) over TCP `49871` |
| `UpdateComplete` | S → C | Finalizes staged `lancafe.exe.new` after full chunk transfer |
| `UpdateStatus` | C → S | Reports progress/state (`downloading`, `queued_until_session_end`, `applying`, `verified`, `error`) |

Planned `ClientPolicyPayload` additions:
- `timer_time_only_mode: bool` — switches Client bottom-right timer pill to ultra-minimal time-only readout (ON by default).
- `low_time_audio_chime: bool` — plays soft `MessageBeep` chime alongside top-right auto-fading `5m`/`1m` toast (ON by default).
- `idle_shutdown_enabled: bool` — explicit ON/OFF power-saver switch.
- `idle_shutdown_minutes: i64` — idle timeout before `20s` cancelable countdown starts (`5`, `10`, `15`, `30`, or custom).
- `RenameStation` — live Server-to-Client station rename with Windows Computer Name sync.
- `ClientHello.client_version` — reports installed binary version for Server `"Update Available"` tracking.

## v1.4 Protocol Extensions

- **`ClientSessionReport.in_maintenance: bool`:** Reports active local Maintenance Mode state during `ClientReconcile` so Server reconnect syncs never accidentally flip Maintenance Mode OFF and re-lock the Client.
- **Unified Voucher & Custom Promo Redemption:** Extends `RedeemVoucherRequest` / adds `RedeemCodeRequest { code: String, session_id: Option<String> }` so both the **Lock Screen** (`session_id: None`) and the **Client Hub** (`session_id: Some(...)`) redeem single-use vouchers or custom event promo codes (`CHRISTMAS2026`) seamlessly, returning live `SessionTimeAdjust` / Member balance updates or clear `Members Only` / limit / expiry messages.
- **`ClientPolicyPayload` Additions:**
  - `client_desktop_widget_mode: bool` — default Desktop-Only non-topmost session widget preference (`HWND_BOTTOM`).
  - `client_auto_open_hub: bool` — auto-open **LanCafe Client Hub** when a session starts.

## v1.4.1 Push-Update Handshake & State Reconciliation

- **Root Cause (`src/net/server.rs:1305–1312`, `src/service/updater.rs:116–139`, `src/ui_server/views_grid.rs:338`):**
  1. `handle_client_connection` updated `entry.client_version` on reconnect but **never cleared `entry.update_status`**, leaving `"Restarting..."` or `"Update"` stuck indefinitely in the Server UI even after a manual restart updated the Client locally.
  2. `apply_staged_update` spawned the new binary **before** releasing `Global\LanCafeClientInstance` (causing the new process to exit immediately on mutex contention), failed silently if `lancafe.exe.old` was still locked by `LanCafeClientSvc`, skipped `NIM_DELETE` via `std::process::exit(0)` (leaving a ghost tray icon), and had zero Server-side timeout or retry fallback.
- **Planned Protocol & State Machine Fix (preserving `PROTO_VERSION = 2` compatibility):**
  - Append `ClientBuildReport { version: String, build_id: String, update_state: String, error_code: Option<String> }` (sent right after `ClientReconcile` on connect by `v1.4.1+` Clients; `build_id` = first 16 hex chars of the running executable's SHA-256).
  - Track structured per-station update state on Server (`Idle`, `Sending`, `Queued`, `Restarting`, `Succeeded`, `Failed(err)` + `target_version` + `target_build_id` + `started_mono_ms`).
  - Whenever any Client reconnects (automatic or manual restart), reconcile immediately against `client_version` + `build_id` + `update_state`, clearing pending update flags cleanly to `Succeeded` / `Idle` (or surfacing `Failed + error_code` with a `[Retry]` button).
  - Enforce a **`60s` Server timeout** on `Sending` / `Restarting` so stalled pushes never hang forever.
  - Rotate locked `lancafe.exe.old.<ts>` during swap, clean up all `lancafe.exe.old*` on startup, remove the tray icon + release the mutex cleanly before exiting, and support `--wait-pid <old_pid>` fallback when `LanCafeClientSvc` is not managing the respawn.

## v1.5.0+ Dedicated `LanCafeClient.exe` LAN Updates

- Starting in `v1.5.0`, the Server pushes the dedicated sub-1 MB **`<InstallDir>\updates\LanCafeClient.exe`** (`0.97 MB`) instead of the monolithic `8 MB` binary — **~8× faster** over LAN.
- `ClientUpdateReceiver` validates the canonical target filename (`LanCafeClient.exe` or legacy `lancafe.exe`, rejecting `..` traversal), PE `PE\0\0` + `x86_64` (`0x8664`) header, SHA-256 digest, and Server Ed25519 signature, staging `LanCafeClient.exe.new` and atomically rotating `LanCafeClient.exe.old*`.

## v1.6.0 Protocol Additions (Remote Network Config)

- **Remote Client Network Config (`NetworkConfigGet`, `NetworkConfigReport`, `NetworkConfigApply { config, dns_only, rollback_timeout_secs }`, `NetworkConfigResult`):** Appended at the end of `WireMessage` (`PROTO_VERSION = 2` preserved). Reports active LAN adapter name, IPv4 mode (DHCP/Static), IP, subnet mask, gateway, and DNS servers to Server, applies Server-requested IPv4/DNS changes via hidden `netsh interface ipv4`, and arms a 30-second automatic rollback timer in `lancafe-client-ticker` if a static IP change disconnects the Client from the Server.

## v1.8.0-beta Protocol Additions (Strict Append-Only & Version-Gated)

- **Appended Strictly at End of `WireMessage` (`PROTO_VERSION = 2` preserved, gated to `v18_peers` so older v1.5–v1.7 Clients still connect & receive 1-click LAN auto-updates cleanly):**
  - `AppBlacklistSync { blocked_exes }` (S → C): Syncs cafe-wide blocked `.exe` list to the silent Client watchdog.
  - `ClientAppsReport { apps }` (C → S): Reports locally discovered games & Office apps once on connect for the Server's Installed Games Inventory.
  - `LaunchAppCmd { exe_path, args }` (S → C): Remotely launches an app or `https://` web shortcut under the interactive user token (`spawn_as_interactive_user`).
  - `ProcessListGet` / `ProcessListReport(Vec<RemoteProcessInfo>)` / `KillProcessCmd { pid, force }` / `KillProcessResult`: On-demand Remote Task Manager (zero idle polling when closed).
  - `SystemSpecsGet` / `SystemSpecsReport(ClientSystemSpecs)`: Pure Win32 + Registry hardware specs, display Hz, uptime, and fixed-drive space health (reported once on connect + refreshed on demand).

## Related Notes

- [[Tech Stack & System Architecture]]
- [[Billing & Session Engine]]
- [[Database Schema]]
- [[Windows 10 & 11 Lockdown & Security]]
- [[Testing Strategy & Dev Safety]]
