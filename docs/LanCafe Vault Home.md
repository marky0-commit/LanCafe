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
status: phase-2-v1.1
updated: 2026-12-24
---

# LanCafe Vault Home

**LanCafe** is a lightweight, single-executable (`lancafe.exe`) Windows 10 & Windows 11 internet cafe management, billing, and kiosk lockdown system. It runs with **zero third-party runtimes**, automatic LAN discovery, encrypted LAN control, offline session resilience, tamper-proof monotonic timing, reversible Windows lockdown policies, and Deep-Freeze-free game drive hiding.

> [!important] Hard Resource Budget & Windows Installer Architecture
> - **RAM:** `< 100 MB` strictly enforced — target **~8–18 MB** on Client, **~30–75 MB** on Server
> - **Idle CPU:** `< 1%` — target **0.00–0.2%** when idle or locked
> - **GPU:** **Near-zero** — **0.00% GPU** pure Win32 GDI on Client (zero 3D context, zero anti-cheat conflict); reactive event-driven Server UI (`Glow` primary with `Wgpu` fallback, **0% GPU** when minimized)
> - **Single-File Windows Installer:** When run uninstalled, `lancafe.exe` acts as a real Windows Installer copying itself to `C:\Program Files\LanCafe\` (or chosen folder), configuring Firewall rules, auto-start / `LanCafeClientSvc`, Add/Remove Programs uninstall registration, and **role-based shortcuts** (Server = Desktop + Start Menu; Client = zero shortcuts).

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

## Phase Roadmap

- [x] **Phase 1:** Obsidian architecture vault (`docs/`)
- [x] **Phase 2 (v1.0):** Full production Rust implementation, tests, standalone `lancafe.exe`
- [x] **Phase 2 (v1.1):** Installer upgrade, offline/monotonic resilience, dual-hive drive fix, single-instance dedup, responsive UI polish & hover tooltips
- [x] **Phase 2 (v1.2):** Structured dashboard alignment, on-demand Live Screen View (`Cards` / `Table` / `Live Screens` + 720p focus), embedded `requireAdministrator` manifest & icon, Client tray/`Ctrl+Alt+T` pill recovery, and Windows Device Name sync — see [[Testing Strategy & Dev Safety]]
