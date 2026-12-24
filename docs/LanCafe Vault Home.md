---
title: LanCafe Vault Home
tags:
  - lancafe
  - moc
  - architecture
aliases:
  - Home
  - LanCafe MOC
  - Index
status: phase-2-v1.8.0-beta
updated: 2026-12-24
---

# LanCafe Vault Home

**LanCafe** is a lightweight Windows 10 & Windows 11 internet cafe management, billing, and kiosk lockdown system distributed as a **single self-extracting installer (`LanCafe-Setup.exe`)** that deploys dedicated, role-specific native binaries (`LanCafeServer.exe` on the Cashier PC; ultra-light `LanCafeClient.exe` on Customer PCs). It runs with **zero third-party runtimes**, automatic LAN discovery, encrypted LAN control, offline session resilience, tamper-proof monotonic timing, reversible Windows lockdown policies, and Deep-Freeze-free game drive hiding.

> [!important] Hard Resource Budget & Clean Separation (`v1.5.0`)
> - **RAM:** `< 100 MB` strictly enforced — target **~6–16 MB** on Client (`LanCafeClient.exe` links zero `egui`/`wgpu`/SQLite crates!), **~30–75 MB** on Server
> - **Idle CPU:** `< 1%` — target **0.00–0.2%** when idle or locked
> - **GPU:** **Near-zero** — **0.00% GPU** pure Win32 GDI on Client (zero 3D context, zero anti-cheat conflict); reactive event-driven Server UI (`Glow` primary with `Wgpu` fallback, **0% GPU** when minimized)
> - **Clean Installer vs. App Separation:** `LanCafe-Setup.exe` is **strictly** the Installer / Updater / Repair / Uninstaller. Installed PCs run dedicated pure-app binaries (`LanCafeServer.exe` or `LanCafeClient.exe`) that **never** trigger the setup wizard or fail silently.

## System Knowledge Graph

```mermaid
flowchart TD
    Home["LanCafe Vault Home"]
    Arch["Tech Stack & System Architecture"]
    Net["Network Protocol & LAN Discovery"]
    Bill["Billing & Session Engine"]
    Sec["Windows 10 & 11 Lockdown & Security"]
    DB["Database Schema"]
    UI["UI & UX Specification"]
    Ops["Installer, Deployment & Operations"]
    Test["Testing Strategy & Dev Safety"]

    Home --> Arch
    Home --> Net
    Home --> Bill
    Home --> Sec
    Home --> DB
    Home --> UI
    Home --> Ops
    Home --> Test

    Arch --> Net
    Arch --> DB
    Arch --> UI
    Arch --> Ops
    Net --> Bill
    Net --> Sec
    Bill --> DB
    Bill --> UI
    Sec --> Ops
    Sec --> Test
    Ops --> Test
```

## Vault Navigation (Map of Content)

| Subsystem | Note | Core Responsibility |
| :--- | :--- | :--- |
| **Architecture** | [[Tech Stack & System Architecture\|Tech Stack & System Architecture]] | Hybrid Rust (`eframe` `Glow`/`Wgpu` + Win32 GDI + `libsqlite3-sys` + `ring` + COM `windows`), installer layout, single-instance mutex |
| **Networking** | [[Network Protocol & LAN Discovery\|Network Protocol & LAN Discovery]] | UDP discovery (`49870`), AEAD TCP (`49871`), `MachineGuid`+MAC hardware ID, `conn_epoch` dedup, offline `ClientReconcile` |
| **Billing** | [[Billing & Session Engine\|Billing & Session Engine]] | `i64` centavo math, monotonic `GetTickCount64` clock, 1-click `+ Add`/`− Subtract` presets, offline continuity |
| **Security** | [[Windows 10 & 11 Lockdown & Security\|Windows 10 & 11 Lockdown & Security]] | Granular live toggles, dual-hive `HKLM`+`HKCU` `NoDrives`/`NoViewOnDrive`, Explorer shell refresh, reversible backup |
| **Database** | [[Database Schema\|Database Schema]] | Bundled SQLite WAL pragmas, ER diagram, 12-table DDL, granular restriction setting keys |
| **Interface** | [[UI & UX Specification\|UI & UX Specification]] | Responsive overlap-free Server UI, universal hover tooltips, minimal fixed hideable Client Timer Pill + System Tray |
| **Deployment** | [[Installer, Deployment & Operations\|Installer, Deployment & Operations]] | Single-file Windows Installer (`C:\Program Files\LanCafe\`), role-based `.lnk` shortcuts, WoL, clean `--uninstall` |
| **Verification** | [[Testing Strategy & Dev Safety\|Testing Strategy & Dev Safety]] | `SimulatedHeadless` + `InMemoryRegBackend`, offline/reconcile/rebind/dual-hive/installer tests |

## v1.1 Highlights

1. **Real Windows Installer (No Portable Option):** Installs into `C:\Program Files\LanCafe\` (customizable), writes Uninstall registry metadata, creates Desktop + Start Menu shortcuts on **Server** only, and leaves **zero** shortcuts on **Client**.
2. **Offline Session Continuity & Clock-Tamper Resilience:** Active Clients keep counting using `GetTickCount64()` monotonic ticks (immune to Windows clock edits), persist encrypted `active_session.bin` every `3s`, survive Server restarts without locking paying users out, and reconcile live elapsed time on reconnect via `ClientReconcile`.
3. **Dual-Hive Game Drive Hiding & Immediate Refresh:** Writes both `NoDrives` and `NoViewOnDrive` to **`HKLM` and `HKCU`**, then triggers `WM_SETTINGCHANGE("Policy")`, `SHChangeNotify`, and Explorer shell refresh immediately — zero reboot needed and NTFS permissions remain normal for Steam/Riot/Epic updates.
4. **Zero Duplicate Client Instances:** `Global\LanCafeClientInstance` named mutex blocks duplicate client processes on Sign-Out/Sign-In, while persistent `MachineGuid` + MAC hardware ID + `conn_epoch` socket tracking prevents duplicate PC cards on the Server.
5. **1-Click `+ Add` / `− Subtract` Presets & Granular Settings Toggles:** Instant preset buttons with green `+ Add` / red `− Subtract` toggle (clamped at `0`) plus individual live-synced restriction toggles in Server Settings.
6. **UI/UX Polish & Universal Hover Tooltips:** Responsive Server header/grid with zero clipping, native hover tooltips across every Server & Client control, minimal non-draggable hideable Client Timer Pill (`Ctrl+Shift+T` / System Tray), dark styled Lock Screen inputs with `Enter`-key submit, and polished Allowed Apps launcher.

## v1.3 Diagnostic & Planned Fixes

Based on real Windows VM testing, v1.3 targets six critical fixes and UX upgrades (documented before coding — awaiting `"GO"`):

1. **Frozen `"Restrictions"` Modal Fixed:** `cleanup.rs` Stage 1 (`enum_close_windows`) sent `WM_CLOSE` to `explorer.exe`'s visible shell windows (`Progman`, `Shell_TrayWnd`, `WorkerW`), colliding with `NoClose=1`. Planned fix filters shell windows/protected processes and runs cleanup asynchronously (`250ms` grace). See [[Windows 10 & 11 Lockdown & Security]].
2. **Maintenance Mode Lifts All Restrictions:** Unconditional dual-hive (`HKLM` + `HKCU`) `lift_all_lockdown_policies` fixes poisoned `policy_backup.json` snapshots and elevated `HKLM` precedence, refreshing Explorer immediately.
3. **Bottom-Right Timer Pill, Time-Only Mode & Top-Right Auto-Fading Toast:** Anchored via `SPI_GETWORKAREA` above the taskbar with optional ultra-minimal time-only view; top-right `WS_EX_LAYERED` low-time warning fades out automatically after ~5 seconds. See [[UI & UX Specification]].
4. **Auto-Start After Reboot & Computer/Local Name Sync:** Replaces UAC-blocked `CurrentVersion\Run` entries with a Scheduled Task (`ONLOGON`, `RunLevel Highest`) and fixes `LanCafeClientSvc` (`TokenSessionId` duplicated `SYSTEM` token) so elevated `lancafe.exe` launches reliably every boot, plus dual DNS + NetBIOS `SetComputerNameExW` rename. See [[Installer, Deployment & Operations]].
5. **Canonical Data Path, 1-Click LAN Updater & Protected Uninstaller:** Eliminates `Downloads\data` pollution via Uninstall registry `InstallLocation`, adds chunked SHA-256 + Ed25519 LAN self-update (`lancafe.exe.old` swap, active-session queue), and blocks Client uninstall outside Maintenance Mode with `Keep Data` vs `Delete Everything`. See [[Network Protocol & LAN Discovery]].
6. **Customizable Idle Auto-Shutdown:** ON/OFF toggle + `5 / 10 / 15 / 30 min` presets + custom timeout and a cancelable `20–30s` Lock Screen countdown (skipped during Maintenance Mode). See [[Database Schema]].

## v1.4 Fixes & Features

Based on real Windows VM testing of `v1.3.0`, `v1.4.0` ships one critical root-cause bug fix and two major UX/feature upgrades:

1. **Multi-Hive Maintenance Mode Unlock & Unified Atomic Guard (Critical Fix):** Clears restriction keys across `HKLM` (64-bit & 32-bit), `HKEY_CURRENT_USER`, the active console user's SID resolved via `WTSQueryUserToken`, and every loaded interactive `HKEY_USERS\S-1-5-21-*` hive; unifies `in_maintenance` into a single `Arc<AtomicBool>` synced in `ClientReconcile`; and spawns Explorer/catalog apps with the interactive user token instead of `SYSTEM`. See [[Windows 10 & 11 Lockdown & Security]].
2. **Polished `LanCafe Client Hub` + `LanCafe Games` Shortcut + `Desktop-Only Mode` Session Widget:** Pure Win32 GDI dark-themed Client Hub (`0.00% GPU`) matching the Server Console aesthetic (game grid with native `.exe` icons, account controls, promo/voucher redemption, Cashier chat, close-to-tray), single safe `LanCafe Games.lnk` Desktop shortcut (`--open-hub`), and non-topmost `HWND_BOTTOM` desktop-level session widget option. See [[UI & UX Specification]].
3. **Custom Promo & Event Redeemable Codes (e.g., `CHRISTMAS2026`, `WEEKEND50`):** Extends Vouchers with custom case-insensitive promo codes supporting bonus minutes or peso credits, `members_only` (default ON), total & per-member caps, optional expiration, and non-cash `₱0` promotional accounting so Shift Z-Reading cash-in-drawer stays exact. See [[Billing & Session Engine]] and [[Database Schema]].

## v1.4.1 Stability & Security Hardening

Based on real Windows 10/11 VM testing of `v1.4.0`, `v1.4.1` ships four critical runtime/installer bug fixes plus an 8-item pre-release security & reliability audit gate:

1. **Duplicate Client Instances & Dual Tray Icons Fixed (Bug #4):** Fixes `acquire_client_single_instance` ignoring `ERROR_ACCESS_DENIED (5)` on `Global\LanCafeClientInstance` (which caused fallback to `Local\...` when `LanCafeClientSvc` and `\LanCafe\LanCafeClient` raced at logon), adds explicit SDDL DACL + `<InstallDir>\data\client.pid` stale-PID lockfile, removes the redundant Client `ONLOGON` Scheduled Task (`LanCafeClientSvc` becomes sole Client launcher), and cleans up tray icons cleanly on exit. See [[Tech Stack & System Architecture]].
2. **Client Boot Hang / `"Not Responding"` Fixed (Bug #1):** Moves all policy writes and `refresh_explorer_shell` calls off the Win32 UI / `WH_KEYBOARD_LL` thread onto a dedicated background worker with bounded `300ms` timeouts (`SMTO_ABORTIFHUNG | SMTO_NOTIMEOUTIFNOTHUNG`), installs `WH_KEYBOARD_LL` immediately before `GetMessageW`, and skips killing `explorer.exe` on cold boot when `NoDrives`/`NoViewOnDrive` already matches. See [[Tech Stack & System Architecture]].
3. **Push-Update Handshake & State Reconciliation Fixed (Bug #2):** Clears/reconciles `StationRuntime.update_status` immediately when a restarted Client (automatic or manual) reconnects reporting its real `client_version`, `build_id` (binary SHA-256 prefix), and `update_state`; fixes mutex release / locked `.old.<ts>` rotation / tray `NIM_DELETE` before restart; and adds a `60s` timeout + `[Retry]` fallback on the Server. See [[Network Protocol & LAN Discovery]].
4. **Upgrade / Repair Installer Flow Fixed (Bug #3):** Detects existing `v1.3.0` / `v1.4.0` installations when launched from outside `InstallLocation` (e.g., `Downloads`), presents an explicit **Update / Repair / Change Role / Uninstall** flow, stops `LanCafeClientSvc` and running `lancafe.exe` processes cleanly before replacing files, preserves `data/` on Update/Repair, and refreshes role-based shortcuts (`LanCafe Server.lnk` / `LanCafe Games.lnk`). See [[Installer, Deployment & Operations]].
5. **Pre-Release Bug & Vulnerability Audit Gate:** Locks `<InstallDir>\data\` NTFS ACLs to `SYSTEM` + `Administrators` only (removing `BUILTIN\Users` Modify), scopes `Global\LanCafeShowHubEvent` SDDL, hardens quoted Windows Service `ImagePath` + `install_dir` shell-metacharacter validation, requires explicit Admin password on fresh installs (removing `"admin123"` pre-fill), validates PE `x86_64` headers + canonical path on LAN updates, and runs `CloseAllApps` asynchronously with the active allowlist. See [[Windows 10 & 11 Lockdown & Security]].

## Phase Roadmap

- [x] **Phase 1:** Obsidian architecture vault (`docs/`)
- [x] **Phase 2 (v1.0):** Full production Rust implementation, tests, standalone `lancafe.exe`
- [x] **Phase 2 (v1.1):** Installer upgrade, offline/monotonic resilience, dual-hive drive fix, single-instance dedup, responsive UI polish & hover tooltips
- [x] **Phase 2 (v1.2):** Structured dashboard alignment, on-demand Live Screen View (`Cards` / `Table` / `Live Screens` + 720p focus), embedded `requireAdministrator` manifest & icon, Client tray/`Ctrl+Alt+T` pill recovery, and Windows Device Name sync
- [x] **Phase 2 (v1.3):** Eliminated `"Restrictions"` modal, unconditional Maintenance Mode unlock, bottom-right time-only timer pill + auto-fading toast with optional audio chime, `RunLevel Highest` auto-start + fixed `SYSTEM` token supervisor, canonical `<InstallDir>\data`, 1-click LAN updater, protected uninstaller, Idle Auto-Shutdown 20s countdown, version badges, maintenance banners, and remote station rename — see [[Testing Strategy & Dev Safety]]
- [x] **Phase 2 (v1.4):** Multi-hive `HKEY_USERS\<User-SID>` Maintenance Mode fix + unified atomic guard + user-token launcher, `LanCafe Client Hub` + `LanCafe Games.lnk` (`--open-hub`) + `Desktop-Only Mode` session widget (`HWND_BOTTOM`), and Custom Promo & Event Redeemable Codes (`CHRISTMAS2026`)
- [x] **Phase 2 (v1.4.1):** Async non-blocking Client startup, single-instance SDDL mutex + PID lockfile + single `LanCafeClientSvc` launcher, push-update `build_id` reconciliation + 60s timeout/retry, Upgrade/Repair Installer wizard, and pre-release security hardening
- [x] **Phase 2 (v1.5–v1.7.1-beta):** Dedicated `LanCafe-Setup.exe` + `LanCafeServer.exe` + `LanCafeClient.exe` split, automatic Client game/Office discovery, rate-synced Give Time, remote Client IP/DNS, configurable Open Time starting charge (`₱5` default), Obsidian minimalist Server & DPI-scaled Win32 GDI Client redesign, zero-scroll adaptive Left Inspector, and Executive Daily Reports
- [x] **Phase 2 (v1.7.2-beta):** Drag-and-Drop PC Move / Atomic 2-PC Seat Swap / Rate-Synced Give Time on Station Cards, clean `Interface Text Size` (`Compact` / `Normal` / `Large`) replacing top-bar zoom, Low-Time visual card highlights (`≤ 5m` amber, `≤ 1m` red), upgraded right-click quick top-up context menu, and Server-side Member Login in Left Inspector
- [x] **Phase 2 (v1.7.3-beta):** Static non-resizable Left Inspector (decluttered of `Live Screen` / `IP / DNS` / `Bulk DNS`), collapsible non-resizable bottom Event Log bar, anti-cheat `50%` Prepaid Early Refund policy with smart conditional End Session modal, and Option A big auto-popup + chime + global unpaid Open Time checkout banner with offline-end & restart survival
- [x] **Phase 2 (v1.8.0-beta):** Fixed Live Screens vertical card grid layout, upgraded 3-subtab Apps Control Center (Web Shortcuts, Shop-Wide Installed Games Inventory, Cafe-Wide Blocked Apps Blacklist, Remote App Launch), On-Demand Remote Task Manager (End / Force Kill / Block & Kill), and Remote PC Hardware Specs + Storage Drive Health + Anti-Theft Hardware Tamper Baseline Alert
- [x] **Phase 2 (v1.5.0 / v1.5.1):** Self-extracting `LanCafe-Setup.exe` + dedicated `LanCafeServer.exe` & sub-1 MB `LanCafeClient.exe`, legacy `lancafe.exe` migration, and 3-step NTFS `data\` ACL self-heal
- [x] **Phase 2 (v1.6.0):** Client install auto-restart, automatic Game & Office discovery (`Office` tab + `[Scan]`), rate-synced partial Prepaid `Give Time`, remote Client IPv4/DNS with 30s safety rollback + `Bulk DNS`, double-click Idle → instant Open Time, and multi-select bulk time
- [x] **Phase 2 (v1.6.1):** Configurable Open Time starting minimum charge (default `₱5`, 1-click presets & custom value in **Rates & Promos**, **Settings**, and Setup Wizard) + root-cause fix for Client Hub failing to exit/hide (`LanCafeClientSvc` mutex check + silent duplicate `--client-agent` exit + `SC_CLOSE`/`SC_MINIMIZE`/`Esc` hide)
- [x] **Phase 2 (v1.7.1-beta — Visually Verified UI & DPI Pass):** Fixed Settings 2-pane vertical layout, Shift `4×2` responsive KPI grid, dynamic DPI/resolution-adaptive `2×3` zero-scroll Left Station Inspector (`27–42px` dynamic buttons), Client Win32 GDI DPI scaling (`GetDpiForSystem`) + borderless flat dark input frames, and headless visual screenshot & bounds verification across all Server tabs
