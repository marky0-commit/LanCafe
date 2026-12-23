---
title: Installer, Deployment & Operations
tags:
  - lancafe
  - deployment
  - installer
  - operations
  - windows-service
aliases:
  - Deployment
  - Installer
  - Operations
status: phase-2-production
updated: 2026-12-23
---

# Installer, Deployment & Operations

Back to [[LanCafe Vault Home]]. Implements the single-`.exe` lifecycle defined in [[Tech Stack & System Architecture]].

## Two Deployment Modes

| Mode | Where Files Live | Best For |
| :--- | :--- | :--- |
| **Portable Mode *(Default)*** | `<exe_dir>/data/` | Instant USB/LAN drop-in, zero writes to `AppData`/`ProgramData`/`TEMP`, safe local testing & dev workspaces |
| **Elevated System Mode *(Optional via Setup Wizard / CLI)*** | `C:\Program Files\LanCafe\` + explicit ACL-hardened service setup | Production locked-down cafe PCs requiring `LanCafeClientSvc` auto-start before login and Windows Firewall rule automation |

## Automated System Configuration (When Selected)

1. **Windows Firewall Rules** (scoped strictly to `Private,Domain` — never `Public`):
   - `LanCafe Discovery (UDP-In)` → `UDP 49870`
   - `LanCafe Control (TCP-In)` → `TCP 49871`
2. **Auto-Start:**
   - **Server:** `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Run\LanCafeServer` → `"<exe>" --server`
   - **Client:** Windows Service **`LanCafeClientSvc`** (`SERVICE_AUTO_START`) running `--client-service`, spawning `--client-agent` into the active console session via `WTSQueryUserToken` + `CreateProcessAsUserW` (`< 250 ms` respawn).

## Remote Power Automation (#7)

- **Wake-on-LAN:** Sends `UDP 9` magic packets (`6× 0xFF + 16× MAC`) to wake sleeping/powered-off Client PCs directly from the Server toolbar or terminal context menu.
- **Bulk Shutdown Idle PCs:** One toolbar click sends `PowerCmd(Shutdown)` exclusively to `Idle` stations (never interrupting active paying customers).
- **Idle Auto-Shutdown Timer:** Configurable `idle_shutdown_minutes` in Settings (`0` = off); automatically shuts down idle PCs that remain unused for the configured duration.

## Daily Operations & Game Patching Workflow

Because `D:` and `E:` are hidden via `NoDrives` / `NoViewOnDrive` instead of Deep Freeze (see [[Windows 10 & 11 Lockdown & Security]]):
- Games auto-update seamlessly with zero thaw/freeze reboots.
- For manual installs or Windows Updates, enter **Admin Maintenance Mode** locally (`Ctrl+Shift+Alt+U`) or remotely (`Maint` button on Server). `policy_backup.json` restores Explorer drives, Task Manager, Terminal, and Settings instantly; exiting Maintenance re-locks cleanly.

## Clean Uninstall (`--uninstall`)

1. Stops & removes `LanCafeClientSvc` (and stops `--client-agent`).
2. Restores every original Windows registry key from `policy_backup.json`.
3. Deletes `LanCafe Discovery (UDP-In)` / `LanCafe Control (TCP-In)` Firewall rules.
4. Removes `HKLM\...\Run\LanCafeServer`.

## Related Notes

- [[Tech Stack & System Architecture]]
- [[Network Protocol & LAN Discovery]]
- [[Windows 10 & 11 Lockdown & Security]]
- [[Database Schema]]
