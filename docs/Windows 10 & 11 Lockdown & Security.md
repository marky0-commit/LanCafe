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
status: phase-2-v1.1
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

## Related Notes

- [[Tech Stack & System Architecture]]
- [[Installer, Deployment & Operations]]
- [[UI & UX Specification]]
- [[Testing Strategy & Dev Safety]]
