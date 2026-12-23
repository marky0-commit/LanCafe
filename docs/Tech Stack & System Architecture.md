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
status: phase-2-production
updated: 2026-12-23
---

# Tech Stack & System Architecture

Back to [[LanCafe Vault Home]].

LanCafe uses a **Hybrid Native Rust** stack targeting `x86_64-pc-windows-msvc` with static CRT linking (`+crt-static`). Everything — UI, Windows Service host, Win32 lockdown engine, cryptography, LAN discovery, and SQLite — compiles into **one standalone `lancafe.exe`**.

## Tech Stack Decision Matrix

| Criterion | Hybrid Rust (`windows-sys` + `eframe` + `libsqlite3-sys` + `ring`) | Go + GUI wrapper | C# (.NET Native AOT / Self-Contained) | WebView2 (Tauri / Electron / Blazor Hybrid) |
| :--- | :--- | :--- | :--- | :--- |
| **Single standalone `.exe`** | **Yes** (stripped LTO release binary) | Partial (CGO needed for SQLite / Win32 GUI awkward) | Partial (WPF/WinForms lack official `PublishAot`) | No / depends on Edge WebView2 runtime |
| **Zero external runtimes (Win10/11 LTSC)** | **Yes** (`+crt-static`, pure Win32/OpenGL/DX/WARP) | Yes (except CGO DLL pitfalls) | Self-contained ~60–100 MB payload | **Fails** on stripped Win10 LTSC images |
| **Client RAM usage** | **~8–16 MB** (pure Win32 GDI) | ~15–35 MB | ~45–95 MB (CoreCLR overhead) | **140–250+ MB** (fails budget) |
| **Server RAM usage** | **~30–75 MB** (`eframe` `Glow` / `Wgpu` reactive) | ~40–80 MB | ~80–140 MB (risks breaching 100 MB) | **180–300+ MB** (fails budget) |
| **Client GPU usage** | **0.00%** (GDI CPU blit, zero 3D context) | Varies | Low–moderate (DirectX composition) | High (GPU compositor process) |
| **Anti-cheat safety (Vanguard/EAC/BattlEye)** | **Highest** (no overlay hook injection, pure HWND) | Medium | Medium | Low–medium |
| **Win32 low-level hooks & Service API** | **First-class** (`windows-sys`, `windows-service`) | Verbose syscall wrappers | Good via P/Invoke | Requires native sidecar |
| **Bundled SQLite** | **Direct** (`libsqlite3-sys` `bundled` + safe wrapper) | Requires CGO or pure-Go port | Extra native `e_sqlite3.dll` | Extra native bindings |

> [!success] Production Crate Selections (Phase 2)
> - **Server GUI & Setup Wizard → `eframe 0.30.0` (`persistence` disabled):** Primary **`Renderer::Glow`** (~30–45 MB RAM) with automatic runtime fallback to **`Renderer::Wgpu`** (DX11/DX12/WARP) if OpenGL context creation fails. Disabling `persistence` guarantees zero writes to `%APPDATA%`.
> - **Client Lock Overlay & Session HUD → Pure Win32 GDI (`windows-sys 0.59.0`):** Zero 3D swapchain, zero VRAM allocation, **0.00% GPU**, ~8–16 MB RAM, and zero conflicts with fullscreen games or kernel anti-cheats.
> - **Database → `libsqlite3-sys 0.30.1` (`bundled`):** Wrapped inside our safe, typed `src/db/sqlite.rs` module using WAL pragmas. See [[Database Schema]].
> - **Cryptography → `ring 0.17.14` + `argon2 0.5.3`:** Hardware-accelerated `Ed25519`, `X25519`, `HKDF-SHA256`, `ChaCha20-Poly1305` AEAD, and `Argon2id` password hashing.

## Portable Containment Layout

By default, LanCafe stores **all** runtime state strictly relative to `lancafe.exe` (overridable via `--data-dir <path>`):

```text
<exe_dir>/
├── lancafe.exe
└── data/
    ├── config.json           # Role, ports, cafe/station name, drives mask, offline admin hash
    ├── last_server.json      # Cached verified Server IP/port & pinned Ed25519 pubkey
    ├── policy_backup.json    # Reversible Windows registry policy snapshot
    ├── lancafe.db            # Server SQLite WAL database (+ -wal / -shm sidecars)
    ├── keys/                 # Ed25519 identity keypair
    └── exports/              # Cashier Z-Reading & Ledger CSV exports
```

This ensures portable zero-footprint operation inside any folder without polluting `%TEMP%`, `%APPDATA%`, or `C:\ProgramData`.

## Single `.exe` Multi-Mode Entry Dispatch

```mermaid
flowchart TD
    Exe["lancafe.exe Startup"]
    Check{"CLI Flag / Config State"}
    Setup["--setup / First Run\nInteractive Setup Wizard"]
    Server["--server\nCashier Console + DB + LAN Server"]
    Client["--client\nDirect Portable Client UI"]
    Svc["--client-service\nSession 0 SYSTEM Service"]
    Agent["--client-agent\nInteractive Desktop Agent"]
    SelfTest["--self-test\nSimulatedHeadless Verification"]
    Uninstall["--uninstall\nRestore Policies & Remove"]

    Exe --> Check
    Check -->|"No config or --setup"| Setup
    Check -->|"mode=server or --server"| Server
    Check -->|"mode=client or --client"| Client
    Check -->|"--client-service"| Svc
    Check -->|"--client-agent"| Agent
    Check -->|"--self-test"| SelfTest
    Check -->|"--uninstall"| Uninstall

    Svc -->|"WTSQueryUserToken +\nCreateProcessAsUserW\n(<250 ms respawn)"| Agent
```

| Mode | Privilege Context | Core Responsibilities |
| :--- | :--- | :--- |
| `--setup` (default on first run) | Standard (portable) or Elevated Admin (optional system deploy) | Choose **Server** or **Client**, configure ports/drives/admin password, launch immediately. See [[Installer, Deployment & Operations]]. |
| `--server` | Standard or Elevated user session | SQLite WAL store, `UDP 49870` discovery beacon, `TCP 49871` AEAD server, 1 Hz billing/idle-shutdown ticker, 7-tab Cashier UI. See [[UI & UX Specification]]. |
| `--client` / `--client-agent` | Active console session (`WinSta0\Default`) | Auto-discovers Server, renders multi-monitor GDI Lock Overlay (`[Member Login | Redeem Voucher]`), Mini-HUD (`[Apps]`, `[Chat]`, optional Guest `[End]`), `WH_KEYBOARD_LL`, 500 ms watchdog, cleanup. |
| `--client-service` | Session 0 `NT AUTHORITY\SYSTEM` | Runs `LanCafeClientSvc`, spawns & respawns `--client-agent` within `250 ms` if killed, executes remote `Reboot`/`Shutdown`. |
| `--self-test` | Non-privileged dev/CI | Runs complete headless verification with `LockExecutionMode::SimulatedHeadless` + `InMemoryRegBackend` and asserts `< 100 MB RAM`. See [[Testing Strategy & Dev Safety]]. |
| `--uninstall` | Elevated Admin | Stops service, restores `policy_backup.json`, removes Firewall rules and Run key. |

## Planned Rust Module Tree (Phase 2)

```text
LanCafe/
├── Cargo.toml                  # Exact offline crate versions, LTO + strip + panic=abort
├── .cargo/config.toml          # target-feature=+crt-static
├── docs/                       # This Obsidian architecture vault
└── src/
    ├── main.rs                 # Multi-mode CLI dispatcher & AttachConsole helper
    ├── config.rs               # Portable ./data paths, AppConfig, LastServerCache
    ├── error.rs                # Unified AppError (thiserror)
    ├── db/
    │   ├── sqlite.rs           # Safe typed wrapper over libsqlite3-sys bundled
    │   ├── mod.rs              # V1 DDL migrations (12 tables) & default seeds
    │   └── repo.rs             # Typed CRUD for all tables, CSV export, Z-Reading
    ├── billing/
    │   ├── mod.rs              # Pure i64 centavo math, ceiling rounding, promos, vouchers
    │   └── session_sm.rs       # Authoritative station state machine & 10s WAL flushes
    ├── net/
    │   ├── mod.rs              # Shared framing constants & ports
    │   ├── crypto.rs           # ring Ed25519 + X25519 + HKDF-SHA256 + ChaCha20-Poly1305
    │   ├── protocol.rs         # WireMessage & DiscoveryPacket enums
    │   ├── discovery.rs        # UDP 49870 broadcast, multicast, active probe
    │   ├── server.rs           # TCP 49871 hub, TOFU pinning, 1 Hz ticker, WoL
    │   └── client.rs           # Auto-discovery, reconnect backoff, 60s disconnect grace
    ├── security/
    │   ├── mod.rs              # LockExecutionMode, SecurityJournal, RegistryBackend trait
    │   ├── os_detect.rs        # RtlGetVersion Win10 vs Win11 build classifier
    │   ├── backup.rs           # Reversible policy_backup.json snapshot & restore
    │   ├── policies.rs         # Registry lockdown & NoDrives/NoViewOnDrive bitmask
    │   ├── kbd_hook.rs         # Pure evaluate_key_event() + Live WH_KEYBOARD_LL hook
    │   ├── watchdog.rs         # 500ms user-SID CreateToolhelp32Snapshot enforcer
    │   └── cleanup.rs          # Two-stage WM_CLOSE -> TerminateProcess + EmptyClipboard
    ├── service/
    │   ├── mod.rs              # LanCafeClientSvc SCM host
    │   ├── launcher.rs         # WTSQueryUserToken + CreateProcessAsUserW bridge
    │   ├── installer.rs        # Optional Firewall rules, Service/Run-key, --uninstall
    │   └── power.rs            # Wake-on-LAN packet builder/sender + safe Reboot/Shutdown
    ├── ui_server/
    │   ├── mod.rs              # eframe Glow->Wgpu fallback, 4-zone shell, clock
    │   ├── theme.rs            # Slate Dark / Clean Light / High-Contrast + font scale
    │   ├── setup_wizard.rs     # 3-step Server/Client first-run wizard
    │   ├── views_grid.rs       # Terminal cards/table, toolbar, brownout recovery banner
    │   ├── views_inspector.rs  # Left synced [min]/[₱] inspector, presets, promo buttons
    │   └── views_modals.rs     # Checkout, Transfer, Members, Vouchers, Rates, Apps, Shifts, Settings
    └── ui_client/
        ├── mod.rs              # Pure Win32 GDI client orchestrator & tray icon
        ├── lock_overlay.rs     # Multi-monitor GDI Lock Overlay (Member Login + Voucher)
        └── session_hud.rs      # Mini-HUD, [Apps] catalog, [Chat], [End], 5m/1m toasts
```

## Related Notes

- [[Network Protocol & LAN Discovery]] — wire framing and crypto keys used by `src/net/`
- [[Billing & Session Engine]] — integer math and state machine implemented in `src/billing/`
- [[Windows 10 & 11 Lockdown & Security]] — OS enforcement implemented in `src/security/`
- [[Database Schema]] — SQLite schema managed by `src/db/`
- [[Testing Strategy & Dev Safety]] — how `SimulatedHeadless` protects dev sessions
