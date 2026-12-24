---
title: Tech Stack & System Architecture
tags:
  - lancafe
  - architecture
  - rust
  - win32
aliases:
  - Architecture
  - Tech Stack
status: phase-2-v1.6.0
updated: 2026-12-24
---

# Tech Stack & System Architecture

Back to [[LanCafe Vault Home]].

LanCafe uses a **Hybrid Native Rust** stack targeting `x86_64-pc-windows-msvc` with static CRT linking (`+crt-static`). Starting in **`v1.5.0`**, the single Cargo package compiles **three dedicated binaries** sharing one `lancafe` library, packaged into **one downloadable self-extracting installer (`LanCafe-Setup.exe`)**:

- **`LanCafeClient.exe` (`0.97 MB`):** Pure Win32 GDI Client kiosk, Client Hub, Session 0 `LanCafeClientSvc` service, security engine, and encrypted TCP client — compiled with `--no-default-features` (**zero `eframe`, zero `egui`, zero `wgpu`, zero `glow`, zero SQLite**, **`8 MB` RAM** working set).
- **`LanCafeServer.exe` (`7.84 MB`):** Pure Cashier Console (`eframe` Glow/Wgpu), bundled SQLite WAL database, UDP discovery responder, and encrypted LAN hub — **zero installer wizard or client kiosk code** (**`12 MB` RAM** working set). Includes single-instance window focus (`Global\LanCafeServerInstance`), native `MessageBoxW` + `startup_error.log` failure reporting, automatic `data\` NTFS ACL self-heal on DB open retry, and active-station close confirmation guard.
- **`LanCafe-Setup.exe` (`11.44 MB`, Single Download):** Self-extracting Windows Installer / Updater / Repair / Uninstaller embedding GZIP-compressed `LanCafeServer.exe` and `LanCafeClient.exe` payloads via `build.rs` + `include_bytes!`, with automatic 1-click migration from legacy `v1.3.0`/`v1.4.x` (`lancafe.exe`) installs and automatic 3-step NTFS ACL healing (`harden_and_heal_data_dir_acls`).

## Production Crate Selections

- **Server Console & Installer Wizard → `eframe 0.30.0` (`persistence` disabled):** Primary **`Renderer::Glow`** (~30–45 MB RAM) with automatic runtime fallback to **`Renderer::Wgpu`** (DX11/DX12/WARP).
- **Client Lock Overlay, Minimal Timer Pill & Tray → Pure Win32 GDI (`windows-sys 0.59.0`):** Zero 3D context, zero VRAM allocation, **0.00% GPU**, ~8–18 MB RAM, native `TOOLTIPS_CLASSW` tooltips, `RegisterHotKey` (`Ctrl+Alt+T`), `TaskbarCreated` tray recovery, and zero anti-cheat conflict.
- **On-Demand Screen Capture & JPEG → `StretchBlt(HALFTONE)` + `image 0.25.10` (`jpeg` only):** Zero idle overhead (lease-driven); ~`480×270` (`1.5 FPS`) multi-PC grid & ~`1280×720` (`4.5 FPS`) focus view over encrypted TCP (`MAX_FRAME_LEN = 1 MiB`).
- **Embedded UAC Manifest & Icon → `build.rs` + `assets/lancafe.manifest`:** Compiles `requireAdministrator` manifest + custom multi-size LanCafe icon (`32×32`, `16×16`) via Windows SDK `rc.exe` directly into `lancafe.exe` (`cargo:rustc-link-arg-bins=` only so test binaries stay un-elevated).
- **Native Windows Shortcuts → `windows 0.58.0` COM (`IShellLinkW`, `IPersistFile`):** Creates Desktop & Start Menu `.lnk` shortcuts cleanly for Server mode without spawning PowerShell.
- **Database → `libsqlite3-sys 0.30.1` (`bundled`):** Wrapped inside safe typed `src/db/sqlite.rs` with WAL pragmas. See [[Database Schema]].
- **Cryptography → `ring 0.17.14` + `argon2 0.5.3`:** `Ed25519`, `X25519`, `HKDF-SHA256`, `ChaCha20-Poly1305` AEAD (used for both TCP framing and offline `active_session.bin`), and `Argon2id`.

## Installed Directory Layout (`v1.5.0`)

On **Server PCs**, `LanCafe-Setup.exe` extracts:

```text
C:\Program Files\LanCafe\
├── LanCafeServer.exe         # Pure Cashier Console + SQLite + LAN hub
├── LanCafe-Setup.exe         # Cached installer/uninstaller for Add/Remove Programs
├── updates\
│   └── LanCafeClient.exe     # Ultra-light Client binary ready for 1-click LAN push
└── data\
    ├── config.json           # Role, installed flag, install_dir, ports, offline admin hash
    ├── lancafe.db            # Server SQLite WAL database (+ -wal / -shm sidecars)
    ├── startup_error.log     # Timestamped startup error log (written on any launch failure)
    ├── keys\                 # Ed25519 identity keypair
    └── exports\              # Cashier Z-Reading, Ledger & Promo CSV exports
```

On **Client PCs**, `LanCafe-Setup.exe` extracts:

```text
C:\Program Files\LanCafe\
├── LanCafeClient.exe         # Ultra-light Win32 GDI Client + LanCafeClientSvc (~1.5 MB)
├── LanCafe-Setup.exe         # Cached protected uninstaller for Add/Remove Programs
└── data\
    ├── config.json           # Client role, station_name, ports, drives mask, offline admin hash
    ├── last_server.json      # Cached verified Server IP/port & pinned Ed25519 pubkey
    ├── active_session.bin    # ChaCha20-Poly1305 encrypted offline session snapshot (saved every 3s)
    ├── client.pid            # Single-instance stale-PID guard
    ├── policy_backup.json    # Reversible HKLM + HKCU Windows registry policy snapshot
    └── keys\                 # Ed25519 client identity keypair
```

During development & automated tests (`--data-dir` / `LANCAFE_DEV_SAFE=1`), runtime files remain strictly inside the workspace folder with zero writes to `C:\Program Files`, `C:\ProgramData`, `%TEMP%`, or `%APPDATA%`. See [[Testing Strategy & Dev Safety]].

## Planned v1.3 Architecture Fixes

1. **Canonical `<InstallDir>\data` Resolution (Zero `Downloads\data` Pollution):**
   - Running an uninstalled binary from `C:\Users\...\Downloads\lancafe.exe` must **never** create `data\` in `Downloads`.
   - Resolution checks `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\LanCafe\InstallLocation` when `current_exe()` is outside an installed directory.
   - After installation writes `<InstallDir>\lancafe.exe` and `<InstallDir>\data\config.json`, the installer spawns `"<InstallDir>\lancafe.exe" --server` (or `--client-agent`) with `current_dir(<InstallDir>)` and exits immediately.
2. **Elevated Auto-Start After Reboot (`requireAdministrator` Compatible):**
   - Windows Explorer silently drops `HKLM\...\Run` and `HKCU\...\Run` entries pointing to executables with `requireAdministrator`, and `WTSQueryUserToken` returns a filtered non-elevated token (failing with `ERROR_ELEVATION_REQUIRED (740)`).
   - Planned architecture uses **both** a Windows Scheduled Task (`\LanCafe\LanCafeClient` / `\LanCafe\LanCafeServer` with `ONLOGON` trigger and `RunLevel Highest`) **and** a fixed `LanCafeClientSvc` supervisor duplicating its own elevated `SYSTEM` token (`SecurityImpersonation`, `TokenPrimary`) with `SetTokenInformation(TokenSessionId, active_console_session_id)` targeting `winsta0\default`.
3. **Atomic LAN Self-Updater Lifecycle:**
   - Verified binary is staged as `<InstallDir>\lancafe.exe.new` (SHA-256 + Server Ed25519 signature check).
   - Applied immediately when Idle/Maintenance or queued until session end if an active paid session is running: renames `lancafe.exe` → `lancafe.exe.old`, moves `lancafe.exe.new` → `lancafe.exe`, restarts cleanly, and removes `lancafe.exe.old` on boot while preserving `<InstallDir>\data\`.

## v1.4 Architecture Additions

1. **Multi-Hive `HKEY_USERS\<User-SID>` Registry Resolution:** `WinRegBackend` resolves `HKLM` (64-bit & 32-bit views), `HKEY_CURRENT_USER`, the active console user's SID via `WTSGetActiveConsoleSessionId` + `WTSQueryUserToken` + `GetTokenInformation(TokenUser)`, and every loaded interactive `HKEY_USERS\S-1-5-21-*` hive (excluding `_Classes`) so a `SYSTEM`-token agent never misses the logged-in user's `HKCU` restrictions.
2. **Interactive User-Token Process Launching:** Catalog game/app launches and Explorer restarts triggered by the `SYSTEM`-token `--client-agent` use `WTSQueryUserToken` → `DuplicateTokenEx` → `CreateEnvironmentBlock` → `CreateProcessAsUserW` so games, browsers, and Explorer always run as the logged-in desktop user (never `SYSTEM`).
3. **`--open-hub` Named Event IPC (`Global\LanCafeShowHubEvent`):** Launching the safe Client Desktop shortcut `LanCafe Games.lnk` (`"<InstallDir>\lancafe.exe" --open-hub`) signals a Win32 Named Event (`Global\LanCafeShowHubEvent` with `Local\` fallback) and exits `0` immediately — focusing the running Client Hub without duplicating the client process or requiring admin prompts.

## v1.4.1 Stability & Single-Instance Fixes

1. **Duplicate Client Instances & Dual Tray Icons Root Cause (`src/config.rs:407–424`, `src/service/installer.rs:384–413`):**
   - `LanCafeClientSvc` (`SYSTEM`) and `\LanCafe\LanCafeClient` (elevated interactive user) both launched `--client-agent` at logon.
   - `acquire_client_single_instance` called `CreateMutexW(NULL, 1, "Global\\LanCafeClientInstance")` without a shared DACL; the second instance received `NULL` + `ERROR_ACCESS_DENIED (5)` and silently fell through to `Local\LanCafeClientInstance`, spawning a second complete Client with a second tray icon, competing keyboard hooks, and competing lock overlays.
   - **Planned Fix:** Create `Global\LanCafeClientInstance` with an explicit SDDL DACL (`SY`/`BA`/`IU`), treat **both** `ERROR_ALREADY_EXISTS` and `ERROR_ACCESS_DENIED` as "already running" (signaling `--open-hub` to focus the existing instance and exiting `0`), add `<InstallDir>\data\client.pid` stale-PID verification (`OpenProcess` + `lancafe.exe` image check), remove the redundant Client `ONLOGON` Scheduled Task (`LanCafeClientSvc` becomes sole Client supervisor), and invoke `Shell_NotifyIconW(NIM_DELETE)` before any restart/exit.
2. **Client Boot Hang / `"Not Responding"` Root Cause (`src/ui_client/mod.rs:84–99`, `src/ui_client/lock_overlay.rs:384, 466`, `src/security/policies.rs:236–345`):**
   - `run_client_ui` synchronously executed `apply_lockdown_policies` and `refresh_explorer_shell(..., true)` (3× `SendMessageTimeoutW(HWND_BROADCAST, ..., 1000)` + killing `explorer.exe` + `1500ms` sleep) before any message loop existed, installed `WH_KEYBOARD_LL` before entering `GetMessageW`, and re-ran `refresh_explorer_shell` synchronously inside `WM_TIMER` on the UI thread (causing a classic cross-process `HWND_BROADCAST` deadlock when 2 instances ran on boot).
   - **Planned Fix:** Move all policy writes and `refresh_explorer_shell` calls onto a dedicated background worker thread with bounded `300ms` `SendMessageTimeoutW` timeouts (`SMTO_ABORTIFHUNG | SMTO_NOTIMEOUTIFNOTHUNG`), install `WH_KEYBOARD_LL` immediately before `GetMessageW`, and skip restarting `explorer.exe` on cold boot when `NoDrives`/`NoViewOnDrive` already matches the active policy.

## Single-Instance & Hardware Identity Architecture

- **Client Single-Instance Mutex:** On `--client` / `--client-agent` startup in `Live` mode, acquires `Global\LanCafeClientInstance` (falling back to `Local\LanCafeClientInstance` if non-elevated restricted session). If `ERROR_ALREADY_EXISTS`, exits `0` immediately — preventing duplicate client processes after `Ctrl+Alt+Del` → Sign Out → Sign In.
- **Persistent Hardware ID:** Derived from `SHA-256("LANCAFE-HWID-V2:" + MachineGuid + ":" + PrimaryMAC)` (`HKLM\SOFTWARE\Microsoft\Cryptography\MachineGuid`). Used as the primary terminal identity so reconnecting PCs always rebind their existing dashboard card. See [[Network Protocol & LAN Discovery]].
- **Tamper-Proof Monotonic Timing:** Uses `GetTickCount64()` monotonic milliseconds (`monotonic_ms()`) paired with `ServerClockSync` (`anchor_server_utc_ms + (mono_now - mono_anchor)`). Changing Windows date/time gives zero extra or lost minutes.

## Single `.exe` Multi-Mode Entry Dispatch

```mermaid
flowchart TD
    Exe["lancafe.exe Startup"]
    Check{"CLI Flag / Config State"}
    Setup["--setup / Uninstalled\nWindows Installer Wizard"]
    Apply["--apply-install <spec>\nElevated Install Worker"]
    Server["--server\nCashier Console + DB + LAN Server"]
    Client["--client / --client-agent\nMutex Guard + Win32 GDI Agent"]
    Svc["--client-service\nSession 0 SYSTEM Service"]
    SelfTest["--self-test\nSimulatedHeadless Checks"]
    Uninstall["--uninstall\nRestore Policies, Shortcuts & Remove"]

    Exe --> Check
    Check -->|"Uninstalled or --setup"| Setup
    Check -->|"--apply-install"| Apply
    Check -->|"mode=server or --server"| Server
    Check -->|"--client or --client-agent"| Client
    Check -->|"--client-service"| Svc
    Check -->|"--self-test"| SelfTest
    Check -->|"--uninstall"| Uninstall

    Setup -->|"UAC runas (if non-admin)"| Apply
    Svc -->|"WTSQueryUserToken +\nCreateProcessAsUserW\n(<250 ms respawn)"| Client
```

## Related Notes

- [[Installer, Deployment & Operations]]
- [[Network Protocol & LAN Discovery]]
- [[Billing & Session Engine]]
- [[Windows 10 & 11 Lockdown & Security]]
- [[Database Schema]]
- [[UI & UX Specification]]
- [[Testing Strategy & Dev Safety]]
