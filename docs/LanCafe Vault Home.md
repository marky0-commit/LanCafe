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
status: phase-2-production
updated: 2026-12-23
---

# LanCafe Vault Home

**LanCafe** is a lightweight, single-executable (`lancafe.exe`) Windows 10 & Windows 11 internet cafe management, billing, and kiosk lockdown system. It runs with **zero third-party runtimes**, automatic LAN discovery, encrypted LAN control, reversible Windows lockdown policies, and Deep-Freeze-free game drive hiding.

> [!important] Hard Resource Budget & Containment
> - **RAM:** `< 100 MB` strictly enforced — target **~8–16 MB** on Client, **~30–75 MB** on Server
> - **Idle CPU:** `< 1%` — target **0.00–0.2%** when idle or locked
> - **GPU:** **Near-zero** — **0.00% GPU** pure Win32 GDI on Client (zero 3D context, zero anti-cheat conflict); reactive event-driven Server UI (`Glow` primary with `Wgpu` fallback, **0% GPU** when minimized)
> - **Packaging:** **1 standalone `lancafe.exe`** with **portable `./data` default containment** (never touches `%TEMP%`, `%APPDATA%`, or `C:\ProgramData` unless explicitly deployed to a system path)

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
| **Architecture** | [[Tech Stack & System Architecture\|Tech Stack & System Architecture]] | Hybrid Rust (`eframe` `Glow`/`Wgpu` + Win32 GDI + `libsqlite3-sys` bundled + `ring`), portable `./data` |
| **Networking** | [[Network Protocol & LAN Discovery\|Network Protocol & LAN Discovery]] | Zero-config UDP discovery (`49870`), TOFU `Ed25519`/`X25519` + `ChaCha20-Poly1305` TCP (`49871`), Vouchers, App Catalog |
| **Billing** | [[Billing & Session Engine\|Billing & Session Engine]] | Roles, `i64` centavo math, Prepaid, Open Time ceiling rounding, Promo Bundles, Vouchers, Transfers, Shifts/Z-Reading |
| **Security** | [[Windows 10 & 11 Lockdown & Security\|Windows 10 & 11 Lockdown & Security]] | Win10/11 matrix, `WH_KEYBOARD_LL`, `RegistryBackend`, `NoDrives` (`D:+E:=24`), reversible backup |
| **Database** | [[Database Schema\|Database Schema]] | Bundled SQLite WAL pragmas, ER diagram, 12-table DDL (incl. `promo_bundles`, `vouchers`, `shifts`, `app_catalog`) |
| **Interface** | [[UI & UX Specification\|UI & UX Specification]] | Server 7-tab 4-zone console, font scaling, themes, Client GDI Lock Overlay, Mini-HUD `[Apps]`/`[Chat]`/`[End]` |
| **Deployment** | [[Installer, Deployment & Operations\|Installer, Deployment & Operations]] | Portable `./data` mode, optional elevated Service/Firewall deploy, WoL, Bulk/Idle Auto-Shutdown, `--uninstall` |
| **Verification** | [[Testing Strategy & Dev Safety\|Testing Strategy & Dev Safety]] | `SimulatedHeadless` + `InMemoryRegBackend` dev safety, workspace `.build_tmp`, `--self-test`, cleanup |

## Finalized Decisions & Included Cafe Extensions

All recommended Phase 1 defaults and **all 8 optional LAN cafe features** are finalized for Phase 2:

1. **`Alt+Tab` / `Alt+F4` Policy:** Configurable Server Settings toggle (`block_alt_tab_when_active`, default `false` — blocked when locked, allowed during active sessions while `Win`, `Win+X`, `Win+Z`, `Win+Tab` Virtual Desktops, Task Manager, shells, and Settings remain blocked).
2. **LAN Disconnect Policy:** `60s` configurable grace period before pausing/locking locally (stops cable-pulling exploits while tolerating brief switch blips).
3. **Open Time Minimum & Cancel Grace:** Default `₱1` minimum charge + `30s` accidental-start void window (configurable in Settings).
4. **Guest Self-End Button:** Configurable toggle (`allow_guest_self_end`, default `false` for Cashier-controlled Guests; Members can always self-logout).
5. **End-Session Cleanup & Privacy:** `close_launchers_on_end = true` closes games, browsers, and launchers (`Steam`, `Riot`, `Epic`, `Battle.net`) + wipes Clipboard while sparing core OS processes and Server-editable `app_allowlist`.
6. **Default Hidden Drives (`NoDrives`):** `D:` (`8`) + `E:` (`16`) = mask `24` by default, configurable via checkboxes in Setup Wizard and Settings.
7. **All 8 Integrated Extensions:**
   - **#1** Built-in Client Game/App Launcher Catalog (`app_catalog`)
   - **#2** One-Click PC Transfer (`PC-A → PC-B`)
   - **#3** Brownout / Power-Outage Auto-Recovery (10s WAL checkpoints)
   - **#4** Prepaid Time Vouchers / Ticket Codes (6-char codes redeemed directly on Lock Screen)
   - **#5** Cashier Shift Handover, Z-Reading & CSV Report Export (`shifts`)
   - **#6** Client ↔ Cashier Quick Chat & Non-Focus-Stealing Low-Time Toasts (`5m`, `1m`)
   - **#7** Remote Power Automation (Wake-on-LAN, Bulk Shutdown Idle PCs, Idle Auto-Shutdown Timer)
   - **#8** Promo Bundles / Fixed-Price Packages (`promo_bundles`, e.g. *3 Hours = ₱25*, *5 Hours = ₱40*)

## Phase Roadmap

- [x] **Phase 1:** Obsidian architecture vault (`docs/`) + clarifying questions + feature suggestions
- [x] **Phase 2 Docs Sync:** Updated vault notes with finalized decisions and all 8 extensions
- [ ] **Phase 2 Build & Verification:** Full production Rust implementation, `--self-test`, `<100 MB RAM` verification, final workspace cleanup — see [[Testing Strategy & Dev Safety]]
