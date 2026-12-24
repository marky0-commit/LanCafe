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
status: phase-2-v1.6.1
updated: 2026-12-24
---

# Installer, Deployment & Operations

Back to [[LanCafe Vault Home]]. Implements the self-extracting Windows Installer (`LanCafe-Setup.exe`) and dedicated `LanCafeServer.exe` / `LanCafeClient.exe` lifecycle defined in [[Tech Stack & System Architecture]].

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
| **Client Mode (`v1.4`)** | **`LanCafe Games.lnk`** (`Public Desktop` → `--open-hub`) | **None** *(explicitly removed if present)* | Safely reopens/focuses the running **Client Hub** without exposing `--setup`, `--uninstall`, or admin controls (removed cleanly on `--uninstall`) |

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

## Planned v1.3 Installer, Auto-Start, Updater & Uninstall Fixes

### 1. Reboot Auto-Start Fix (`requireAdministrator` + Scheduled Task & `SYSTEM` Token)
- **Root Cause:** `HKLM\...\Run` / `HKCU\...\Run` silently drop executables declaring `requireAdministrator` (`src/service/installer.rs:235–274`), and `LanCafeClientSvc` (`src/service/launcher.rs:58–99`) used `WTSQueryUserToken` (a UAC-filtered non-elevated token), failing `CreateProcessAsUserW` with `ERROR_ELEVATION_REQUIRED (740)`.
- **Planned Fix:** Register Windows Scheduled Task `\LanCafe\LanCafeClient` / `\LanCafe\LanCafeServer` with `ONLOGON` trigger and **`RunLevel Highest` (`/RL HIGHEST`)**, remove blocked `CurrentVersion\Run` entries, and update `launcher.rs` to duplicate its elevated `SYSTEM` token (`SecurityImpersonation`, `TokenPrimary`) with `SetTokenInformation(TokenSessionId, active_console_session_id)`.

### 2. Computer Name & Local/Display Name Sync
- Update **both** `ComputerNamePhysicalDnsHostname` **and** `ComputerNamePhysicalNetBIOS` via `SetComputerNameExW` during Client setup, and persist the display label inside the **canonical installed** `<InstallDir>\data\config.json` (never `Downloads\data`).

### 3. 1-Click LAN Auto-Updater (No Uninstall Needed)
- Server streams a new `lancafe.exe` over encrypted TCP `49871` in `64 KiB` chunks with SHA-256 hash + Server Ed25519 signature.
- Client verifies integrity, stages `lancafe.exe.new`, queues until session end if a paid session is active (or applies immediately if Idle/Maintenance), swaps `lancafe.exe` → `lancafe.exe.old`, restarts cleanly, and deletes `.old` on startup. All `<InstallDir>\data\` configs/keys stay intact.

### 4. Protected Client Uninstaller (`Keep Data` vs `Delete Everything`)
- Blocks manual Client uninstall unless **Maintenance Mode** is ON (or Admin password is verified offline if Server is unreachable).
- When authorized, removes Scheduled Tasks, `LanCafeClientSvc`, Firewall rules, Uninstall entry, shortcuts, and unconditionally lifts all `HKLM`+`HKCU` policies (`lift_all_lockdown_policies`), offering **Keep Database/Config** or **Delete Everything Completely** (self-deleting cleanup helper).

### 5. Customizable Idle Auto-Shutdown Countdown
- Server Settings ON/OFF switch (`idle_shutdown_enabled`), quick presets (`5`, `10`, `15`, `30 min`), and custom timeout. Idle/locked PCs (not in Maintenance Mode) show a `20–30s` cancelable Lock Screen countdown banner before shutting down cleanly.

## v1.4.1 Upgrade / Repair Installer Flow & Hardening

- **Root Cause (`src/main.rs:146–155, 258–269`, `src/config.rs:111–137`, `src/service/installer.rs:437–441`):**
  1. Launching a newly downloaded `lancafe.exe` (e.g., `v1.4.0` from `Downloads\`) on a PC with `v1.3.0` installed resolved `InstallLocation\data\config.json` (`role: Server` or `Client`) and ran the new binary directly from `Downloads\` instead of opening an Update/Repair flow, leaving `C:\Program Files\LanCafe\lancafe.exe` and Desktop/Start Menu shortcuts unchanged on `v1.3.0`.
  2. `perform_windows_install` attempted `fs::copy(&cur_exe, &target_exe)` without stopping `LanCafeClientSvc` or running `lancafe.exe` processes first (failing with `ERROR_SHARING_VIOLATION` on live upgrades).
- **Planned Fix:**
  - Detect existing installation (`HKLM\...\Uninstall\LanCafe\InstallLocation` + `DisplayVersion` + `data\config.json`) whenever `current_exe()` is outside `InstallLocation` and open an explicit **Update / Repair / Change Role / Uninstall** wizard screen (`Update to v1.4.1 (Keep Config & Data)` pre-selected when newer; `Repair v1.4.1` when same version).
  - Stop `LanCafeClientSvc` (polling up to 5s for `STOPPED`) and cleanly terminate running `lancafe.exe` processes before replacing `InstallLocation\lancafe.exe` (rotating locked target to `.old.<ts>` if needed), preserving existing `data\` on Update/Repair.
  - Update `Uninstall\LanCafe` `DisplayVersion`, Firewall rules, `LanCafeClientSvc` (removing redundant Client `ONLOGON` task), and role-based shortcuts (`LanCafe Server.lnk` for Server, `LanCafe Games.lnk` for Client).
  - Harden service registration with strictly quoted `ImagePath`, reject shell metacharacters in `install_dir`, and lock `<InstallDir>\data\` NTFS ACLs to `SYSTEM` + `Administrators` only.

## v1.5.0 Self-Extracting Installer & Dedicated App Separation

- **1 Download Only (`LanCafe-Setup.exe`):** Double-clicking `LanCafe-Setup.exe` **always** opens the Installer / Updater / Repair / Uninstaller wizard — never tries to guess whether to launch the Server or Client app.
- **Role-Specific Extraction:**
  - **Server Install / Update:** Extracts `LanCafeServer.exe`, extracts `updates\LanCafeClient.exe` (used by 1-click **Push `LanCafeClient.exe` to All Clients**), caches `LanCafe-Setup.exe` for Add/Remove Programs, creates `LanCafe Server.lnk` (Desktop & Start Menu) pointing directly to `LanCafeServer.exe`, and registers `\LanCafe\LanCafeServer` Scheduled Task (`ONLOGON`, `HIGHEST`).
  - **Client Install / Update:** Extracts only the ultra-light `LanCafeClient.exe` (~1.5 MB), caches `LanCafe-Setup.exe` for Add/Remove Programs (`--uninstall`), registers `LanCafeClientSvc` with strictly quoted `ImagePath` (`"<InstallDir>\LanCafeClient.exe" --client-service`), and creates safe `LanCafe Games.lnk` pointing to `LanCafeClient.exe --open-hub`.
- **Automatic Legacy `v1.3.0` / `v1.4.x` Migration:** Detects existing `lancafe.exe` installs, stops `LanCafeClientSvc` and all `lancafe.exe` / `LanCafeServer.exe` / `LanCafeClient.exe` processes, preserves 100% of `<InstallDir>\data\` (SQLite DB, members, tariffs, promos, config), extracts the new dedicated binaries, deletes obsolete `lancafe.exe`, refreshes shortcuts & registry metadata, and launches the installed `LanCafeServer.exe` or `LanCafeClient.exe` cleanly as a fresh process.
- **Server Launch Hardening (`LanCafeServer.exe`):**
  - Enforces `Global\LanCafeServerInstance` single-instance mutex — re-launching brings the existing `"LanCafe Server Console"` window to the foreground instead of failing silently on TCP `49871`.
  - Any fatal startup error displays a native Windows `MessageBoxW` error popup AND appends to `<InstallDir>\data\startup_error.log`.
  - Clicking `X` while stations are connected or active opens a confirmation prompt (`Keep Server Running` / `Close Server`) so cashiers never accidentally close the Server mid-shift.
- **`v1.5.1` NTFS ACL Fix & Automatic Self-Heal (`harden_and_heal_data_dir_acls`):**
  - Fixed a Windows `icacls` quirk where passing `/inheritance:r` + directory-only `(OI)(CI)` + `/T` left existing files (`lancafe.db`, `config.json`) with an empty DACL (`unable to open database file`).
  - Replaced with a proper 3-step hidden sequence: `takeown /F <data> /A /R /D Y` → `icacls <data> /inheritance:r /grant:r *S-1-5-18:(OI)(CI)F /grant:r *S-1-5-32-544:(OI)(CI)F /Q` (folder only, no `/T`) → `icacls <data>\* /reset /T /C /Q` (cleanly propagates `(I)(F)` to every child file).
  - Runs automatically in `detect_existing_installation`, before/after `perform_windows_install`, and as a retry fallback in `LanCafeServer.exe` startup so any VM previously hit by `v1.4.1`/`v1.5.0` self-heals on first launch or upgrade.

## v1.6.0 Operations Upgrades

- **Client Install Auto-Restart (Removed `"Launch Client Now"`):** Completing a fresh Client install or role-switch to Client in `LanCafe-Setup.exe` schedules an automatic Windows restart (`shutdown /r /t 4`, hidden `CREATE_NO_WINDOW`) with an immediate `[Restart Windows Now]` button instead of launching the lock overlay over Setup. Update/Repair restarts `LanCafeClientSvc` without forcing a reboot.
- **Remote Client IPv4 & DNS Configuration (`src/service/network_cfg.rs`):** Server can remotely view and edit a Client PC's LAN IPv4 (DHCP or Static IP / Subnet Mask / Gateway) and DNS servers (DHCP or Primary/Secondary DNS, plus Bulk DNS for multi-selected PCs) via hidden `netsh interface ipv4`, with an automatic **30-second safety rollback** if a bad static IP breaks Server connectivity.

## v1.6.1 Supervisor Mutex Check & Duplicate Launch Hardening

- **`LanCafeClientSvc` Single-Instance Awareness (`src/service/launcher.rs` + `src/config.rs`):** Before spawning `--client-agent`, `run_agent_supervisor` checks `is_client_single_instance_active()` (`OpenMutexW(SYNCHRONIZE, 0, "Global\\LanCafeClientInstance")`). When an interactive agent is already running (e.g., started by LAN Auto-Updater), the supervisor waits cleanly (`500ms`) instead of spawning duplicate processes every `250ms`.
- **Silent Duplicate `--client-agent` Exit (`src/bin/client.rs`):** Only explicit user launches (`--open-hub` via `LanCafe Games.lnk` or bare `LanCafeClient.exe`) signal `signal_open_client_hub`; background `--client-agent` launches exit silently without popping open a hidden Client Hub.

## Related Notes

- [[Tech Stack & System Architecture]]
- [[Network Protocol & LAN Discovery]]
- [[Windows 10 & 11 Lockdown & Security]]
- [[UI & UX Specification]]
- [[Database Schema]]
