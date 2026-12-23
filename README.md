# LanCafe

Lightweight, single-executable (`lancafe.exe`) Windows 10 & Windows 11 internet cafe management, billing, and kiosk lockdown system built in Rust with **zero external runtime dependencies** (~7.49 MB release binary, `< 100 MB` RAM).

## Key Features
- **Single `.exe` Multi-Mode Binary:** Run as Setup Wizard, Cashier **Server**, Customer **Client**, or Windows Service (`LanCafeClientSvc`).
- **Zero-Config LAN Discovery & Encrypted Control:** Automatic UDP discovery (`49870`) with manual IP fallback + TOFU `Ed25519`/`X25519` + `ChaCha20-Poly1305` TCP (`49871`).
- **Billing & Roles:** Admin, Cashier, Member, and Guest. Default rate **`₱1 = 6 minutes`** (`₱10 = 60 min`), **Prepaid**, **Open Time** (rounds up to next peso, e.g. `61 min → ₱11`), Promo Bundles, 6-char Prepaid Vouchers, One-Click PC Transfer, Shifts/Z-Reading & CSV export, and 10s SQLite WAL brownout recovery.
- **Win10 & Win11 Lockdown:** Multi-monitor pure Win32 GDI Lock Overlay (`0% GPU`), `WH_KEYBOARD_LL` blocking (`Win`, `Win+X`, `Win+Z`, `Win+Tab`, `Alt+Tab` when locked/toggleable), `DisallowRun` + 500ms watchdog (incl. `wt.exe`, Task Manager, Settings, Registry Editor, CMD/PowerShell), reversible `policy_backup.json`, and Deep-Freeze-free `NoDrives` / `NoViewOnDrive` game drive hiding (`D:+E:` default).
- **Client Mini-HUD:** Built-in `[Apps]` launcher catalog, two-way `[Chat]` quick drawer, non-focus-stealing low-time toasts (`5m` / `1m`), and optional Guest `[End]` button.
- **Server UI:** Clean 4-zone, 7-tab `eframe` console (`Glow` primary with `Wgpu` fallback) with `85%–175%` font scaling and **Slate Dark**, **Clean Light**, and **High-Contrast** themes.
- **Remote Power Automation:** Wake-on-LAN, bulk shutdown idle PCs, and configurable idle auto-shutdown timer.

## CLI Flags
```text
lancafe.exe --setup            Run interactive Server/Client Setup Wizard
lancafe.exe --server           Launch Cashier Server Console
lancafe.exe --client           Launch Customer Client (Win32 GDI)
lancafe.exe --client-service   Run Session 0 Windows Service host
lancafe.exe --client-agent     Run interactive desktop Client agent
lancafe.exe --self-test        Run headless SimulatedHeadless checks & RAM test
lancafe.exe --uninstall        Restore backed-up policies & remove service/firewall
lancafe.exe --data-dir <path>  Override portable ./data directory
```

## Architecture Documentation
Full design documentation is organized as an Obsidian vault in `docs/`. Open [`docs/LanCafe Vault Home.md`](docs/LanCafe%20Vault%20Home.md) to browse the connected graph.

## License
[MIT License](LICENSE) — Copyright (c) 2026 Mark Harvey Dolera
