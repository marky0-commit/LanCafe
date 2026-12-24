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
status: phase-2-v1.1
updated: 2026-12-24
---

# Installer, Deployment & Operations

Back to [[LanCafe Vault Home]]. Implements the single-file Windows Installer lifecycle defined in [[Tech Stack & System Architecture]].

## Embedded UAC Elevation (`requireAdministrator`) & App Icon

`build.rs` compiles a native Windows resource script (`lancafe.rc`) via Windows SDK `rc.exe` directly into `lancafe.exe` (`cargo:rustc-link-arg-bins=` only so `cargo test` binaries remain un-elevated):
- **Manifest (`assets/lancafe.manifest`):** `<requestedExecutionLevel level="requireAdministrator" uiAccess="false" />`, ComCtl32 v6 visual styles, and Windows 10/11 `<supportedOS>` GUID. Double-clicking `lancafe.exe` triggers UAC automatically without right-click → Run as administrator.
- **Custom Multi-Size Icon (Resource ID `1`):** Programmatically generated `32×32` + `16×16` 32-bpp LanCafe monitor icon used in Explorer and the Client `Shell_NotifyIconW` System Tray.

## Client Windows Device Name Sync (`SetComputerNameExW`)

During **Client** setup, the admin's `PC Station Label` (e.g., `PC-01`, `VIP-02`) is sanitized to Windows NetBIOS/DNS rules (`sanitize_windows_hostname`: ASCII alphanumeric + hyphens only, max `15` chars, no leading/trailing hyphen, `"PC-"` prefix for numeric-only names) and applied via `SetComputerNameExW(ComputerNamePhysicalDnsHostname, ...)` strictly in `Live` mode (`SimulatedHeadless` never renames the host PC).
- LanCafe preserves the full display label in `data\config.json`.
- If the name changed, the installer displays a clear **reboot notice** on both the Review screen and a post-install completion screen (`Reboot Windows Now` / `Launch Client Now (Reboot Later)`).

## Real Single-File Windows Installer (No Portable Option)

When `lancafe.exe` is launched on a fresh Windows 10 or Windows 11 PC (where `data/config.json` has `installed: false`), it opens the **LanCafe Windows Installer Wizard**:

1. **Choose Role:** **Server (Cashier Console)** or **Client (Customer PC)**.
2. **Configure Path & Settings:**
   - Default install directory: **`C:\Program Files\LanCafe\`** (editable in wizard).
   - Server settings: Cafe Name, Admin credentials, default rate (`₱1 = 6 min`).
   - Client settings: PC label, Auto-Discover vs Manual Server IP, hidden drives (`D:`, `E:` default checked), Offline Admin Password.
3. **Automated Installation (`--apply-install <spec>` via UAC `runas` if not elevated):**
   - Copies `lancafe.exe` into `<install_dir>\lancafe.exe`.
   - Creates `<install_dir>\data\` with `Users:(OI)(CI)M` ACL (`icacls`) so the interactive desktop Client agent can persist encrypted `active_session.bin`.
   - Writes `data\config.json` (`installed: true`) and initializes Server SQLite DB (`lancafe.db`) for Server mode.
   - Adds Windows Firewall inbound rules scoped to `Private,Domain`:
     - `LanCafe Discovery (UDP-In)` → `UDP 49870`
     - `LanCafe Control (TCP-In)` → `TCP 49871`
   - Registers **Auto-Start**:
     - **Server:** `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Run\LanCafeServer` → `"<install_dir>\lancafe.exe" --server`
     - **Client:** Windows Service **`LanCafeClientSvc`** (`SERVICE_AUTO_START`, auto-restart recovery) + `HKLM\...\Run\LanCafeClientAgent` (safely deduplicated by `Global\LanCafeClientInstance` named mutex so Sign-Out/Sign-In never launches two instances).
   - Registers **Add/Remove Programs** uninstall metadata under `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\LanCafe`.
   - Applies **Role-Based Shortcuts** (COM `IShellLinkW` / `IPersistFile`).

## Role-Based Shortcuts Policy

| Role | Desktop Shortcut | Start Menu Shortcut | Rationale |
| :--- | :--- | :--- | :--- |
| **Server Mode** | **`LanCafe Server.lnk`** (`Public Desktop`) | **`LanCafe\LanCafe Server.lnk`** (`ProgramData Start Menu`) | Easy one-click access for Owner / Cashiers |
| **Client Mode** | **None** *(explicitly removed if present)* | **None** *(explicitly removed if present)* | Prevents customers from seeing or tampering with shortcuts; app launcher lives solely inside the Client's `[≡] → Allowed Apps` catalog |

## Remote Power Automation

- **Wake-on-LAN:** Sends `UDP 9` magic packets (`6× 0xFF + 16× MAC`) to wake sleeping/powered-off PCs.
- **Bulk Shutdown Idle PCs:** Targets only `Idle` stations (never interrupts active paying customers).
- **Idle Auto-Shutdown Timer:** Configurable `idle_shutdown_minutes` (`0` = disabled).

## Daily Operations & Game Patching

Because `D:` and `E:` are hidden in both `HKLM` and `HKCU` via `NoDrives` / `NoViewOnDrive` instead of Deep Freeze (see [[Windows 10 & 11 Lockdown & Security]]):
- Games and launchers (Steam, Riot Client, Epic, Battle.net, Roblox) update normally with zero permission errors.
- Toggle **Hide Game Drives** or individual restriction switches anytime live from Server **Settings**, or enter **Admin Maintenance Mode** (`Ctrl+Shift+Alt+U` locally / `Maint` button remotely).

## Clean Uninstall (`--uninstall`)

1. Stops & deletes `LanCafeClientSvc`.
2. Restores every original `HKLM` and `HKCU` registry key from `policy_backup.json` and refreshes Explorer shell.
3. Removes `LanCafe Discovery (UDP-In)` and `LanCafe Control (TCP-In)` Firewall rules.
4. Removes `HKLM\...\Run\LanCafeServer`, `HKLM\...\Run\LanCafeClientAgent`, and `HKLM\...\Uninstall\LanCafe`.
5. Deletes `LanCafe Server.lnk` Desktop & Start Menu shortcuts.

## Related Notes

- [[Tech Stack & System Architecture]]
- [[Network Protocol & LAN Discovery]]
- [[Windows 10 & 11 Lockdown & Security]]
- [[UI & UX Specification]]
- [[Database Schema]]
