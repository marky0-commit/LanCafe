---
title: Windows 10 & 11 Lockdown & Security
tags:
  - lancafe
  - security
  - windows-10
  - windows-11
  - lockdown
aliases:
  - Security & Lockdown
  - Lockdown
  - NoDrives
status: phase-2-v1.6.0
updated: 2026-12-24
---

# Windows 10 & 11 Lockdown & Security

Back to [[LanCafe Vault Home]]. Hosted by [[Tech Stack & System Architecture]] and strictly guarded by `LockExecutionMode` in [[Testing Strategy & Dev Safety]].

LanCafe enforces kiosk-grade, **individually toggleable** customer restrictions across **Windows 10 and Windows 11** without Deep Freeze or broken game updates. Every registry change goes through `RegistryBackend` (`WinRegBackend` in `Live` mode, `InMemoryRegBackend` in tests) with reversible `policy_backup.json` snapshots.

## Granular Live-Synced Restriction Toggles (`RestrictionConfig`)

All toggles live in Server **Settings**, default to **ON**, and push live to every connected Client via `PolicyUpdate`:

| Server Toggle | Registry Policies | Hook / Watchdog Behavior |
| :--- | :--- | :--- |
| **Block Task Manager** (`block_task_manager`) | `DisableTaskMgr=1` (`HKLM` + `HKCU`) + `DisallowRun` (`Taskmgr.exe`, `procexp*.exe`, `ProcessHacker.exe`, `SystemInformer.exe`) | Blocks `Ctrl+Shift+Esc` in `WH_KEYBOARD_LL` & kills listed processes |
| **Block Control Panel & Windows Settings** (`block_control_panel_settings`) | `NoControlPanel=1` (`HKLM` + `HKCU`) + `DisallowRun` (`SystemSettings.exe`, `control.exe`, `msconfig.exe`, `netplwiz.exe`) | Kills Settings / Control Panel if launched externally |
| **Block Registry Editor & Command Prompt / PowerShell / Terminal** (`block_regedit_shells`) | `DisableRegistryTools=1` (`HKLM` + `HKCU`) + `DisallowRun` (`regedit.exe`, `regedt32.exe`, `cmd.exe`, `powershell.exe`, `pwsh.exe`, `wt.exe`, `WindowsTerminal.exe`, `OpenConsole.exe`, `mmc.exe`) | Kills blocked shells/regedit every `500 ms` |
| **Hide Game Drives** (`hide_game_drives_enabled` + `hidden_drives_mask`) | Sets **both `NoDrives` AND `NoViewOnDrive`** in **both `HKLM` and `HKCU`** `Policies\Explorer` | Triggers immediate Explorer policy refresh (no reboot) |

Always enforced (outside Admin Maintenance Mode): `Win` / `Win+X` / `Win+Z` (Snap Layouts) / `Win+Tab` (Virtual Desktops) / `Ctrl+Win+D`, `DisableLockWorkstation=1`, `DisableChangePassword=1`, `NoLogoff=1`, `NoClose=1`, and `Alt+Tab`/`Alt+F4` when locked (configurable during active sessions via `block_alt_tab_when_active`).

## Reliable System Tray & Timer Pill Recovery

- **Custom Icon & Explorer-Restart Resilience:** `SessionHudWindow` loads embedded resource icon ID `1` via `LoadIconW`, registers `TaskbarCreated` (`RegisterWindowMessageW`), and periodically verifies `Shell_NotifyIconW` (`NIM_MODIFY` → fallback `NIM_ADD`) so the `LanCafe Client` tray icon stays visible even after Explorer restarts.
- **Deterministic Restore Paths (No Exit Option):**
  1. **Left-click or Double-click** the tray icon → immediately restores/unhides the timer pill.
  2. **Right-click** the tray icon → opens context menu with **`Show Timer`** / **`Hide Timer`**, `Allowed Apps...`, and `Message Cashier...` (no Exit/Quit item).
  3. **OS-Level Fullscreen-Safe Hotkey (`Ctrl+Alt+T`):** Registered via `RegisterHotKey` (`MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, VK_T`) so toggling works inside borderless/fullscreen games (plus `Ctrl+Shift+T` secondary in `WH_KEYBOARD_LL`).
  4. **Auto-Reappear at `< 5 Minutes` & Reset on Session End:** Automatically restores the hidden pill when remaining Prepaid/Member time drops below `5:00` (and resets `user_hidden` when locked/stopped).

## Dual-Hive Game Drive Hiding & Immediate Explorer Refresh

$$\text{DriveMask} = \sum_{d \in \text{Hidden}} 2^{(\text{ASCII}(d) - \text{ASCII}('A'))}$$

- Example: `D:` (`8`) + `E:` (`16`) = **`24`** (`C:` = `4`, `F:` = `32`, `G:` = `64`).
- **Dual Hive (`HKLM` + `HKCU`):** Policies are written to **both** `HKLM\Software\Microsoft\Windows\CurrentVersion\Policies\Explorer` (when elevated/Service) and `HKCU\Software\Microsoft\Windows\CurrentVersion\Policies\Explorer` (active user), removing stale values cleanly when toggled OFF.
- **Zero-Reboot Shell Refresh (`refresh_explorer_shell`):**
  1. Broadcasts `WM_SETTINGCHANGE` with `"Policy"` and `"ShellState"` via `SendMessageTimeoutW(HWND_BROADCAST, ..., SMTO_ABORTIFHUNG, 1000)`.
  2. Calls `SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, null, null)`.
  3. On drive-mask changes, closes open `CabinetWClass` / `ExploreWClass` Explorer windows and gracefully refreshes the user session's `explorer.exe` so hidden drives disappear or reappear **immediately** without reboot.
- **Normal NTFS Permissions Preserved:** Steam, Riot Client, Epic, Battle.net, Roblox, and game executables continue running and updating files on hidden drives with zero permission errors.

## Reversible Snapshot & Admin Maintenance Mode

- `policy_backup.json` records prior existence & values for **both `HKLM` and `HKCU`** before first modification.
- Pressing **`Ctrl+Shift+Alt+U`** (or clicking **`Maint`** on Server) verifies Admin password (online or offline cached Argon2id hash), suspends hooks/watchdog, restores original policies, and refreshes Explorer. Pressing `Ctrl+Shift+Alt+U` again re-applies restrictions and re-locks.

## Planned v1.3 Security & Maintenance Fixes

### 1. Frozen Explorer `"Restrictions"` Modal Root Cause & Fix
- **Root Cause (`src/security/cleanup.rs:105, 157–178` & `src/security/policies.rs:163, 166`):** Stage 2 skipped `PROTECTED_CORE_PROCESSES` (`explorer.exe`), **but Stage 1 (`enum_close_windows`) posted `WM_CLOSE` to every visible top-level window in the session without checking process name or window class**. Sending `WM_CLOSE` to `explorer.exe`'s `Progman` desktop / `Shell_TrayWnd` taskbar triggers Explorer's shutdown handler, which collides with `Policies\Explorer\NoClose=1` and pops up one modal `"Restrictions: This operation has been cancelled..."` dialog per shell window while blocking for `1200ms`. `Policies\Explorer\DisallowRun=1` can also trigger the same modal on shell-launched blocked filenames.
- **Planned Fix:** Filter `enum_close_windows` via `should_terminate_on_session_end` + explicit skip list (`Progman`, `Shell_TrayWnd`, `SecondaryTrayWnd`, `WorkerW`, `NotifyIconOverflowWindow`, `Windows.UI.Core.CoreWindow`, `XamlExplorerHostIslandWindow`), run cleanup asynchronously off the UI/network thread (`250ms` grace), and remove Explorer's modal-popping `DisallowRun` flag completely (enforced silently by a `300ms` process watchdog).

### 2. Unconditional Dual-Hive Lift for Maintenance Mode
- **Root Cause (`src/security/policies.rs:138`, `src/security/backup.rs`, `src/ui_client/lock_overlay.rs:401`):** A poisoned `policy_backup.json` (captured while policies were already active across `Downloads\data` vs installed `data` or after an unclean reboot) caused `restore_lockdown_policies` to write locked values (`DisableTaskMgr=1`, `NoDrives=24`, etc.) back during Maintenance Mode. Non-elevated runs also could not clear `HKLM` policies.
- **Planned Fix:** Add `lift_all_lockdown_policies(&backend, &journal)` that **unconditionally deletes/clears** every LanCafe policy key (`DisableTaskMgr`, `DisableRegistryTools`, `DisableLockWorkstation`, `DisableChangePassword`, `NoLogoff`, `NoClose`, `NoControlPanel`, `NoWinKeys`, `DisallowRun` + slots `1..30`, `NoDrives`, `NoViewOnDrive`) across **both `HKLM` and `HKCU`**, broadcasts `WM_SETTINGCHANGE("Policy"/"ShellState")` + `SHChangeNotify`, and refreshes Explorer immediately. Protect `policy_backup.json` so self-written locked values never overwrite clean pre-install baselines.

### 3. Maintenance-Mode-Gated Client Uninstall
- Running `--uninstall` (or Add/Remove Programs) on an installed **Client** refuses unless the Client is currently in **Maintenance Mode** (or the admin verifies the Admin password offline when Server is unreachable).

## v1.4 Maintenance Mode Fix (Root-Cause Audit)

Real Windows VM testing of `v1.3.0` showed Task Manager (`DisableTaskMgr`), Control Panel/Settings (`NoControlPanel`), Registry Editor (`DisableRegistryTools`), and hidden drives (`NoDrives`/`NoViewOnDrive`) staying restricted even with Maintenance Mode ON. Code audit confirmed **three interlocking root causes**:

1. **Primary Root Cause — `SYSTEM` (`S-1-5-18`) vs. Active Console User (`HKEY_USERS\<User-SID>`) `HKCU` Hive Mismatch:**
   - `LanCafeClientSvc` (`src/service/launcher.rs`) spawns `lancafe.exe --client-agent` with a duplicated **`NT AUTHORITY\SYSTEM` (`S-1-5-18`)** token retargeted to `TokenSessionId` (acquiring `Global\LanCafeClientInstance` first on boot).
   - `WinRegBackend` (`src/security/mod.rs`) maps `RegRoot::Hkcu` to `HKEY_CURRENT_USER`, which under `SYSTEM` resolves to **`HKEY_USERS\.DEFAULT` (`S-1-5-18`)** — **not** the active logged-in interactive user's hive **`HKEY_USERS\S-1-5-21-...`**.
   - Restriction keys previously written into the real interactive user's `HKCU` hive were never cleared when `lift_all_lockdown_policies` ran as `SYSTEM`. Because Windows enforces policies if **either** `HKLM` **or** the interactive user's `HKCU` contains them, restrictions remained active.
   - **Planned Fix:** Upgrade `WinRegBackend` / `policies.rs` to clear (and apply) restriction keys across **`HKEY_LOCAL_MACHINE` (`KEY_WOW64_64KEY` + `KEY_WOW64_32KEY`)**, **`HKEY_CURRENT_USER`**, the active console user's SID resolved via `WTSGetActiveConsoleSessionId` + `WTSQueryUserToken` + `GetTokenInformation(TokenUser)`, **and** every loaded interactive `HKEY_USERS\S-1-5-21-*` hive (excluding `_Classes`).
2. **Secondary Root Cause — Split `in_maintenance` Flags & Reconnect / Ticker Re-Lock Race:**
   - Maintenance state was split across three separate values: `OverlayShared.in_maint` (`src/ui_client/lock_overlay.rs`), `SharedHookState.in_maintenance` (`src/security/kbd_hook.rs`), and `ClientSessionSnapshot.in_maintenance` (`src/net/client.rs`).
   - Local unlock (`submit_admin_unlock`) did not update `ClientSessionSnapshot.in_maintenance`, so a queued 1 Hz `SessionChanged` event or reconnect `ClientReconcile` → `SessionSync` delivered `in_maintenance == false`, invoking `apply_maintenance_toggle(s, false)` and silently re-applying every restriction.
   - **Planned Fix:** Share a **single `Arc<AtomicBool>`** across `LanClient`, `OverlayShared`, `SharedHookState`, and `spawn_process_watchdog`; include `in_maintenance` inside `ClientSessionReport` (`ClientReconcile`); and guard every policy-apply and watchdog loop on that single atomic flag.
3. **Tertiary Root Cause — `SYSTEM`-Context Explorer/App Launch & Drive Change Notification:**
   - `restart_current_session_explorer` (`src/security/policies.rs`) fell back to `Command::new("explorer.exe").spawn()` after `500ms`, and `session_hud.rs` launched catalog apps with `Command::new(&app.exe_path).spawn()`. Under a `SYSTEM`-token agent, child shells and apps must be launched with the **interactive logged-in user's token** (`WTSQueryUserToken` → `DuplicateTokenEx` → `CreateEnvironmentBlock` → `CreateProcessAsUserW`).
   - Broadcast `WM_SETTINGCHANGE` (`"Policy"` + `"ShellState"`) via `SendMessageTimeoutW`, `SHChangeNotify(SHCNE_ASSOCCHANGED)`, and per-drive `SHChangeNotify(SHCNE_DRIVEADD` / `SHCNE_DRIVEREMOVED)` so Task Manager, Control Panel, Regedit, and Explorer drives unlock immediately without a reboot.

## v1.4.1 Pre-Release Bug & Vulnerability Audit

Comprehensive code audit prior to `v1.4.1` identified **8 High/Critical release-gate fixes** and **2 Low deferred items**:

| Severity | Finding & Location | Planned `v1.4.1` Resolution |
| :--- | :--- | :--- |
| **Critical / High** | Over-permissive `icacls *S-1-5-32-545:(OI)(CI)M` grants `BUILTIN\Users` Modify access to `<InstallDir>\data\` (`src/service/installer.rs:460–469`), allowing customers to forge `maintenance_active.flag` or tamper with `config.json` / `last_server.json` | Lock `<InstallDir>\data\` NTFS ACLs to `SYSTEM` + `BUILTIN\Administrators` Full Control only (`/inheritance:r`) |
| **High** | `Global\LanCafeClientInstance` created with `NULL` DACL & ignored `ERROR_ACCESS_DENIED` (`src/config.rs:413–423`), bypassing single-instance lock across `SYSTEM`/User boundary | Explicit SDDL DACL, treat `ERROR_ACCESS_DENIED` as already running, add `<InstallDir>\data\client.pid` stale-PID check |
| **High** | `Global\LanCafeShowHubEvent` created with wide-open `NULL` DACL (`src/config.rs:574`) | Scoped SDDL granting `IU` only `EVENT_MODIFY_STATE \| SYNCHRONIZE` and `SY`/`BA` Full Control |
| **High** | `sc create binPath=` quoting fragility (unquoted service path hijacking risk) & `cmd.exe /C` uninstall shell interpolation (`src/service/installer.rs:394, 584`) | Native SCM / verified quoted `ImagePath` + strict validation rejecting shell metacharacters (`&\|<>^%!"`) in `install_dir` |
| **High** | Hardcoded `"admin123"` pre-fill in Setup Wizard (`src/ui_server/setup_wizard.rs:64`) | Leave password blank and require deliberate entry (`≥ 6` chars) on fresh installs; preserve existing hash on Update/Repair |
| **High** | LAN updater path/PE validation & custom binary version reporting (`src/service/updater.rs`, `src/net/server.rs:880`) | Enforce canonical `lancafe.exe` filename (no traversal), verify PE `PE\0\0` + `x86_64` (`0x8664`) header, bind `build_id` SHA-256 prefix |
| **High** | `CloseAllApps` executes synchronously on network thread with empty allowlist (`src/service/power.rs:42`) | Dispatch asynchronously via `spawn_session_end_cleanup` using active `app_allowlist_csv` |
| **Medium** | Plaintext `admin_pass` written to temporary install spec when non-elevated (`src/ui_server/setup_wizard.rs:155`) & static Win32 teardown guards | Hash password before temp spec serialization + add null/re-entrancy guards on Client window teardown |
| **Low (Deferred)** | Commercial Authenticode EV/OV code signing (SmartScreen) & SQLCipher DB encryption at rest | Recommended deferral to future release (LAN updates already Ed25519 + SHA-256 authenticated; DB protected by `SYSTEM`+`Admins` ACL) |

## v1.5.0 / v1.5.1 Security & NTFS ACL Updates

- **Protected Core Process List (`src/security/cleanup.rs`):** Explicitly protects `LanCafeServer.exe`, `LanCafeClient.exe`, `LanCafe-Setup.exe`, and legacy `lancafe.exe` during session-end cleanup.
- **3-Step NTFS `data\` Hardening & Self-Heal (`harden_and_heal_data_dir_acls` in `src/config.rs`):**
  - Replaced `icacls <data> /inheritance:r ...:(OI)(CI)F /T` (which emptied existing file DACLs on Windows) with: (1) `takeown /F <data> /A /R /D Y`, (2) `icacls <data> /inheritance:r /grant:r *S-1-5-18:(OI)(CI)F /grant:r *S-1-5-32-544:(OI)(CI)F /Q` (folder only — no `/T`), and (3) `icacls <data>\* /reset /T /C /Q` (propagates inherited `(I)(F)` cleanly to all existing files/subfolders while blocking `BUILTIN\Users`).
  - Runs automatically in `detect_existing_installation`, before/after `perform_windows_install`, and on `LanCafeServer.exe` DB-open retry.
- **v1.8.0-beta Cafe App Blacklist, Process Kill Guard & Anti-Theft Hardware Baseline (`src/security/watchdog.rs`, `src/service/sys_inspect.rs`):**
  - Silent `300ms` watchdog terminates custom cafe-blacklisted `.exe` apps (e.g., cheats, torrent clients, remote desktop tools) without Explorer popups while automatically pausing in Maintenance Mode and refusing to block/kill critical Windows kernel/session or LanCafe core processes.
  - Per-terminal hardware baseline (`hw_baseline_<terminal_id>` in SQLite `settings`) compares RAM size, GPU model, and fixed drive letters on connect and fires an audited `HARDWARE_TAMPER_ALERT` + red `HW!` card pill if hardware disappears.

## Related Notes

- [[Tech Stack & System Architecture]]
- [[Installer, Deployment & Operations]]
- [[UI & UX Specification]]
- [[Testing Strategy & Dev Safety]]
