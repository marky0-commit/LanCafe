# LanCafe

Lightweight, single-executable (`lancafe.exe`) Windows 10 & Windows 11 internet cafe management, billing, and kiosk lockdown system built in Rust with **zero external runtime dependencies** (~7.58 MB release binary, `< 100 MB` RAM).

## Key Features
- **Single `.exe` Windows Installer & Multi-Mode Binary:** Installs cleanly to `C:\Program Files\LanCafe\` (customizable path) with Windows Firewall rules, auto-start / `LanCafeClientSvc`, `Add/Remove Programs` uninstall support, and **role-based shortcuts** (Desktop + Start Menu `LanCafe Server` for Server; **zero** shortcuts on Client PCs).
- **Zero-Config LAN Discovery & Encrypted Control:** Automatic UDP discovery (`49870`) with manual IP fallback + TOFU `Ed25519`/`X25519` + `ChaCha20-Poly1305` TCP (`49871`). Enforces single-instance Client locking (`Global\LanCafeClientInstance`) and persistent hardware-ID (`MachineGuid` + MAC) deduplication across sign-out/sign-in cycles.
- **Offline Continuity & Clock-Tamper Resilience:** Active Clients run an independent 1 Hz monotonic ticker (`GetTickCount64()`) with encrypted `active_session.bin` persistence every `3s`, keeping paying customers unlocked during Server outages/restarts and automatically reconciling live time on reconnect. Display clocks sync from the Server's authoritative clock.
- **Billing & Roles:** Admin, Cashier, Member, and Guest. Default rate **`₱1 = 6 minutes`** (`₱10 = 60 min`), **Prepaid**, **Open Time** (rounds up to next peso, e.g. `61 min → ₱11`), **1-click `+ Add` / `− Subtract` time presets**, Promo Bundles, 6-char Prepaid Vouchers, One-Click PC Transfer, Shifts/Z-Reading & CSV export, and 10s SQLite WAL brownout recovery.
- **Win10 & Win11 Lockdown:** Multi-monitor pure Win32 GDI Lock Overlay (`0% GPU`), `WH_KEYBOARD_LL` blocking, `DisallowRun` + 500ms watchdog (incl. `wt.exe`, Task Manager, Settings, Registry Editor, CMD/PowerShell), reversible `policy_backup.json`, **granular live-synced OS restriction toggles** from Server Settings, and dual-hive (`HKLM` + `HKCU`) `NoDrives` + `NoViewOnDrive` game drive hiding (`D:+E:` default) with immediate Explorer refresh.
- **Minimal Client Timer Pill:** Compact fixed-position (`166×32 px`) top-right pill collapsible via `[–]`, `Ctrl+Shift+T`, or System Tray (with no Exit option), plus dark `[Apps]` launcher, `[Chat]` drawer, low-time toasts (`5m` / `1m`), and optional Guest `[End]` button.
- **Responsive Server UI & Hover Tooltips:** Clean 4-zone, 7-tab `eframe` console (`Glow` primary with `Wgpu` fallback) with fluid sizing, `85%–175%` font scaling, **Slate Dark**, **Clean Light**, and **High-Contrast** themes, and instant hover tooltips on every control across Server and Client.
- **Remote Power Automation:** Wake-on-LAN, bulk shutdown idle PCs, and configurable idle auto-shutdown timer.

## CLI Flags
```text
lancafe.exe --setup            Run interactive Server/Client Windows Installer Wizard
lancafe.exe --server           Launch Cashier Server Console
lancafe.exe --client           Launch Customer Client (Win32 GDI)
lancafe.exe --client-service   Run Session 0 Windows Service host
lancafe.exe --client-agent     Run interactive desktop Client agent
lancafe.exe --self-test        Run headless SimulatedHeadless checks & RAM test
lancafe.exe --uninstall        Restore backed-up policies & remove service/firewall/shortcuts
lancafe.exe --data-dir <path>  Override default data directory
```

## Architecture Documentation
Full design documentation is organized as an Obsidian vault in `docs/`. Open [`docs/LanCafe Vault Home.md`](docs/LanCafe%20Vault%20Home.md) to browse the connected graph.

## License
[MIT License](LICENSE) — Copyright (c) 2026 Mark Harvey Dolera
