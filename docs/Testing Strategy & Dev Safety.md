---
title: Testing Strategy & Dev Safety
tags:
  - lancafe
  - testing
  - safety
  - verification
aliases:
  - Testing
  - Dev Safety
  - Verification
status: phase-2-v1.6.0
updated: 2026-12-24
---

# Testing Strategy & Dev Safety

Back to [[LanCafe Vault Home]]. Verifies [[Billing & Session Engine]], [[Network Protocol & LAN Discovery]], [[Windows 10 & 11 Lockdown & Security]], [[Installer, Deployment & Operations]], and [[Database Schema]] silently inside the project workspace without touching the developer's desktop or `C:\Program Files`.

> [!danger] Non-Negotiable Dev-Session Safety & Workspace Rules
> 1. Automated builds, tests, and `--self-test` runs **NEVER** trigger lock overlays, `WH_KEYBOARD_LL`, real `HKLM`/`HKCU` edits, real `explorer.exe` restarts, real `C:\Program Files` copies, real shortcuts, or real Firewall/Service changes.
> 2. All temp build artifacts (`TEMP`, `TMP`, `CARGO_TARGET_DIR`) remain strictly inside `<workspace>\.build_tmp\` and `<workspace>\target\`, and are deleted after verification.

## Verification Suites (v1.1)

1. **Billing, Clamping & Monotonic Clock Tests:**
   - Default `₱1 = 6 min` Open Time ceiling rounding (`60m → ₱10`, `61m → ₱11`), custom rates, promo bundles, cancel grace.
   - `ServerClockSync` monotonic progression verifying wall-clock jumps have zero effect on elapsed/remaining seconds.
   - 1-click `+ Add` & `− Subtract` clamping cleanly at `0` (never negative).
2. **Encrypted Offline Session File Tests:**
   - `PersistedClientSession` `ChaCha20-Poly1305` AEAD save/load round-trip and bit-flip tamper rejection.
3. **Offline Continuity & Reconnect Reconciliation Integration Test:**
   - Start Server + Client → start Prepaid session → **stop Server completely** → verify Client stays active & keeps counting monotonically without locking out → restart Server on same DB → verify Client reconnects and **reconciles true elapsed seconds** to Server.
4. **Hardware-ID Deduplication & `conn_epoch` Test:**
   - Reconnecting same `hardware_id` / MAC replaces the previous socket cleanly with `stations.len() == 1` (zero duplicate cards) and old socket cleanup never clobbers the newer connection.
5. **Granular Restrictions & Dual-Hive `HKLM` + `HKCU` Tests:**
   - Verifies `apply_lockdown_policies` sets both `NoDrives` and `NoViewOnDrive` in **both `HKLM` and `HKCU`** on `InMemoryRegBackend`, honors each individual toggle (`block_task_manager`, `block_control_panel_settings`, `block_regedit_shells`, `hide_game_drives_enabled`), clears stale keys when toggled OFF, and records `SecurityAction::ExplorerShellRefreshed`.
6. **Simulated Windows Installer Test:**
   - Runs `perform_windows_install` under `SimulatedHeadless` into `.build_tmp/mock_install` confirming binary copy, `data/config.json` (`installed: true`), and zero writes to `C:\Program Files`.
7. **Live Screen Capture, Hostname Sync & UI Layout Tests:**
   - `screen_capture_jpeg_roundtrip_and_aspect_scaling` checks aspect-preserving dimensions and `SimulatedHeadless` JPEG encode/decode without touching `GetDC`.
   - `on_demand_live_screen_stream_starts_and_stops_cleanly` verifies 0 idle frames → live JPEG delivery when subscribed → immediate stop and cache clear on unsubscribe.
   - `windows_hostname_sanitization_and_simulated_sync` checks 15-char NetBIOS/DNS sanitization and confirms `SimulatedHeadless` never modifies the dev PC's hostname.
   - `server_ui_zero_overlap_across_resolutions_and_tabs` verifies disjoint header rects across `1366×768`, `1600×900`, `1920×1080`, `960×640` at `100%`/`135%` zoom across all 8 tabs + `Live Screens` + Focus/Checkout/Transfer modals.
8. **Release Build, Self-Test & Footprint Audit:**
   - `0` placeholders (`TODO`/`FIXME`/`todo!(`/`unimplemented!(`), `0` compiler warnings, embedded `requireAdministrator` manifest verified, `.\lancafe.exe --self-test` (with `__COMPAT_LAYER=RunAsInvoker`) exit code `0`, RAM `< 100 MB`, zero leftover `data/` or temp folders, and `BROKEN_LINKS: 0`.

## Planned v1.3 Test Suite Additions

- **Session-End Cleanup Shell Exclusion:** Asserts `enum_close_windows` filter skips `explorer.exe`, `Progman`, `Shell_TrayWnd`, `SecondaryTrayWnd`, `WorkerW`, and allowlisted apps so `NoClose=1` can never trigger a `"Restrictions"` popup.
- **Poisoned-Backup-Immune Maintenance Lift:** Populates `InMemoryRegBackend` with locked values in both `HKLM` and `HKCU` **without** a clean `policy_backup.json`, invokes `lift_all_lockdown_policies`, and asserts every restriction & drive-hide key is unconditionally cleared in both hives.
- **Canonical Path Resolution:** Verifies an uninstalled binary path resolves to `InstallLocation\data` (never creating `Downloads\data`).
- **Chunked LAN Updater Verification & Queueing:** Transfers a mock binary over loopback in `64 KiB` encrypted chunks, verifies SHA-256 + Ed25519 signature rejection on tampering, and confirms active paid sessions queue the swap until session end.
- **Protected Uninstaller Gate:** Verifies `--uninstall` refuses on a locked Client outside Maintenance Mode without valid Admin password, and succeeds when authorized (testing both `Keep Data` and `Delete Everything`).
- **Idle Auto-Shutdown Countdown:** Verifies timeout triggers countdown only when Idle (never in Maintenance Mode or active session), and canceling resets the idle timer cleanly.

## v1.4 Verification Suite Additions

- **Multi-Hive Maintenance Mode Lift & Re-Lock:** Simulates `SYSTEM` (`S-1-5-18`) + interactive user SID (`S-1-5-21-*`) + `HKLM` hives in `InMemoryRegBackend` and asserts `lift_all_lockdown_policies` clears every restriction & drive-hide key across **all** hives, including after reconnect `ClientReconcile`.
- **Unified Maintenance Atomic State:** Verifies local unlock updates the single shared `Arc<AtomicBool>` so 1 Hz ticker events and `SessionSync` reconnects never silently re-lock Maintenance Mode.
- **Custom Promo & Event Codes:** Tests case-insensitive matching (`christmas2026` / `CHRISTMAS2026`), `members_only` rejection for Guests, `max_total_uses`, `max_uses_per_member`, `expires_utc_ms`, 24-hour Guest PC cooldown, mid-session live time credit, Member bonus persistence on logout, and `₱0` non-cash Shift Z-Reading accuracy.
- **Client Hub, Desktop-Only Widget & `--open-hub` IPC:** Verifies Hub category/search filtering, `Desktop-Only Mode` toggle state, and `Global\LanCafeShowHubEvent` signaling safely inside `SimulatedHeadless`.

## v1.4.1 Regression & Security Audit Tests

- **Single-Instance & Stale-PID Lockfile:** Verifies duplicate acquisition fails across simulated process boundaries, stale PID files are cleaned up automatically, and valid live PIDs prevent double launch.
- **Push-Update Reconciliation & Timeout:** Verifies `StationRuntime` clears `"Restarting..."` immediately upon Client reconnect (both automatic and manual restart) when `client_version` + `build_id` match, and transitions stalled pushes to `Failed (Timeout)` after the timeout window.
- **Upgrade / Repair Installer Detection:** Verifies running from a separate path over an existing simulated install triggers Upgrade/Repair mode, preserves `data/config.json` & `lancafe.db`, replaces `lancafe.exe`, and rejects `install_dir` paths containing shell metacharacters.
- **Update Payload Security:** Verifies non-`x86_64` PE headers, truncated binaries, path-traversal target names, and invalid signatures/checksums are all rejected cleanly before staging.
- **Async Non-Blocking Startup:** Verifies background policy/shell worker executes off the UI thread and cold boot skips redundant Explorer restarts when `NoDrives` already matches.

## v1.5.0 Separation & Self-Extracting Installer Tests

- **Embedded Payload Compression & Decompression:** Verifies GZIP round-trip extraction and PE x64 validation for extracted `LanCafeServer.exe` and `LanCafeClient.exe`.
- **Legacy `v1.4.x` (`lancafe.exe`) → `v1.5.0` Migration Test:** Seeds a simulated legacy `lancafe.exe` + `data\config.json` + `data\lancafe.db` install in `.build_tmp`, runs `perform_windows_install` with `preserve_existing_config: true`, and asserts `LanCafeServer.exe` + `updates\LanCafeClient.exe` are extracted, legacy `lancafe.exe` is removed, and `config.json` + DB remain 100% intact.
- **Zero-GUI Client Binary Build Gate:** Verifies `cargo build --release --offline --no-default-features --bin LanCafeClient` succeeds with zero `eframe`/`egui`/`wgpu`/SQLite crates, plus `--version` & `--self-test` on `LanCafeClient.exe`, `LanCafeServer.exe`, and `LanCafe-Setup.exe` under `LANCAFE_DEV_SAFE=1` + `RunAsInvoker`.
- **Server Single-Instance & Startup Error Log:** Verifies `Global\LanCafeServerInstance` dedup and `startup_error.log` writer safely inside `.build_tmp`.
- **v1.5.1 Empty-DACL SQLite Heal Regression Test (`sqlite_opens_cleanly_after_two_step_icacls_heal_from_empty_dacl`):** Reproduces the exact `icacls /inheritance:r ...:(OI)(CI)F /T` empty-DACL corruption on a real SQLite DB in `.build_tmp`, confirms `Database::open` fails, runs the 2-step folder-only + `/reset /T` heal, and proves `Database::open` recovers 100% of existing rows cleanly.
- **v1.6.0 Unit & Loopback Tests:**
  - `steam_vdf_and_manifest_parsing_and_catalog_merge`: verifies Steam VDF/ACF parsing, redistributable filtering, and Server-override / hide-on-disabled merge rules.
  - `netsh_parser_and_ipv4_dns_validation_work_safely`: verifies `netsh` IPv4/DNS parser, shell-metacharacter rejection, IPv4 validation, and `SimulatedHeadless` no-op safety.
  - `rate_synced_prepaid_time_share_and_remote_network_config_loopback`: verifies `17m → max ₱2 (12m)` whole-peso floor enforcement, Idle & Active Prepaid targets, `lock_source_after`, exact Z-Reading cash preservation, Open Time rejection, and encrypted loopback `NetworkConfigGet` + `bulk_apply_client_dns`.

## Related Notes

- [[LanCafe Vault Home]]
- [[Tech Stack & System Architecture]]
- [[Windows 10 & 11 Lockdown & Security]]
- [[Billing & Session Engine]]
- [[Network Protocol & LAN Discovery]]
