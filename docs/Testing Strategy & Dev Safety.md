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
status: phase-2-v1.1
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

## Related Notes

- [[LanCafe Vault Home]]
- [[Tech Stack & System Architecture]]
- [[Windows 10 & 11 Lockdown & Security]]
- [[Billing & Session Engine]]
- [[Network Protocol & LAN Discovery]]
