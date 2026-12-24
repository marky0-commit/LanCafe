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
status: phase-2-v1.1
updated: 2026-12-24
---

# Tech Stack & System Architecture

Back to [[LanCafe Vault Home]].

LanCafe uses a **Hybrid Native Rust** stack targeting `x86_64-pc-windows-msvc` with static CRT linking (`+crt-static`). Everything — UI, Windows Installer, COM `.lnk` shortcut creator, Windows Service host, Win32 lockdown engine, cryptography, LAN discovery, and SQLite — compiles into **one standalone `lancafe.exe`**.

## Production Crate Selections

- **Server Console & Installer Wizard → `eframe 0.30.0` (`persistence` disabled):** Primary **`Renderer::Glow`** (~30–45 MB RAM) with automatic runtime fallback to **`Renderer::Wgpu`** (DX11/DX12/WARP).
- **Client Lock Overlay, Minimal Timer Pill & Tray → Pure Win32 GDI (`windows-sys 0.59.0`):** Zero 3D context, zero VRAM allocation, **0.00% GPU**, ~8–18 MB RAM, native `TOOLTIPS_CLASSW` tooltips, `RegisterHotKey` (`Ctrl+Alt+T`), `TaskbarCreated` tray recovery, and zero anti-cheat conflict.
- **On-Demand Screen Capture & JPEG → `StretchBlt(HALFTONE)` + `image 0.25.10` (`jpeg` only):** Zero idle overhead (lease-driven); ~`480×270` (`1.5 FPS`) multi-PC grid & ~`1280×720` (`4.5 FPS`) focus view over encrypted TCP (`MAX_FRAME_LEN = 1 MiB`).
- **Embedded UAC Manifest & Icon → `build.rs` + `assets/lancafe.manifest`:** Compiles `requireAdministrator` manifest + custom multi-size LanCafe icon (`32×32`, `16×16`) via Windows SDK `rc.exe` directly into `lancafe.exe` (`cargo:rustc-link-arg-bins=` only so test binaries stay un-elevated).
- **Native Windows Shortcuts → `windows 0.58.0` COM (`IShellLinkW`, `IPersistFile`):** Creates Desktop & Start Menu `.lnk` shortcuts cleanly for Server mode without spawning PowerShell.
- **Database → `libsqlite3-sys 0.30.1` (`bundled`):** Wrapped inside safe typed `src/db/sqlite.rs` with WAL pragmas. See [[Database Schema]].
- **Cryptography → `ring 0.17.14` + `argon2 0.5.3`:** `Ed25519`, `X25519`, `HKDF-SHA256`, `ChaCha20-Poly1305` AEAD (used for both TCP framing and offline `active_session.bin`), and `Argon2id`.

## Installed Directory Layout

On end-user machines, the Windows Installer places all runtime files under `C:\Program Files\LanCafe\` (or the custom path picked in the wizard):

```text
C:\Program Files\LanCafe\
├── lancafe.exe
└── data\
    ├── config.json           # Role, installed flag, install_dir, ports, drives mask, offline admin hash
    ├── last_server.json      # Cached verified Server IP/port & pinned Ed25519 pubkey
    ├── active_session.bin    # Client ChaCha20-Poly1305 encrypted offline session snapshot (saved every 3s)
    ├── policy_backup.json    # Reversible HKLM + HKCU Windows registry policy snapshot
    ├── lancafe.db            # Server SQLite WAL database (+ -wal / -shm sidecars)
    ├── keys\                 # Ed25519 identity keypair
    └── exports\              # Cashier Z-Reading & Ledger CSV exports
```

During development & automated tests (`--data-dir` / `LANCAFE_DEV_SAFE=1`), runtime files remain strictly inside the workspace folder with zero writes to `C:\Program Files`, `C:\ProgramData`, `%TEMP%`, or `%APPDATA%`. See [[Testing Strategy & Dev Safety]].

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
