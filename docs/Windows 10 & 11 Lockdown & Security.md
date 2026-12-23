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
status: phase-2-production
updated: 2026-12-23
---

# Windows 10 & 11 Lockdown & Security

Back to [[LanCafe Vault Home]]. Hosted by [[Tech Stack & System Architecture]] and strictly guarded by `LockExecutionMode` in [[Testing Strategy & Dev Safety]].

LanCafe enforces kiosk-grade customer restrictions across **Windows 10 (1903–22H2 / LTSC) and Windows 11 (21H2–24H2+)** without Deep Freeze or broken game updates. Every registry modification routes through a testable **`RegistryBackend` trait** (`WinRegBackend` in `Live` mode, `InMemoryRegBackend` in `SimulatedHeadless` / unit tests) with full backup and restore.

## Accurate OS Detection (`RtlGetVersion`)

Calls `ntdll.dll!RtlGetVersion` directly:
- `build < 22000` → **Windows 10** (`10.0.1904x`)
- `build >= 22000` → **Windows 11** (`10.0.22000`, `22621`, `22631`, `26100+`)

## Windows 10 vs Windows 11 Compatibility Matrix

| Vector | Windows 10 | Windows 11 Extra Surface | LanCafe Enforcement |
| :--- | :--- | :--- | :--- |
| **Task Manager** | `Taskmgr.exe` (Win32) | `Taskmgr.exe` (WinUI3 modern host) | `DisableTaskMgr=1` + 500 ms watchdog |
| **Settings / Control Panel** | `control.exe`, `SystemSettings.exe` | Modern `ms-settings:` & `control.exe` | `NoControlPanel=1` + `DisallowRun` + watchdog |
| **Registry Editor** | `regedit.exe` | `regedit.exe` | `DisableRegistryTools=1` + watchdog |
| **Command Shells** | `cmd.exe`, `powershell.exe`, `pwsh.exe` | `wt.exe`, `WindowsTerminal.exe`, `OpenConsole.exe` | `DisallowRun` + 500 ms watchdog |
| **Snap & Shell Shortcuts** | `Win+X`, `Win+R`, `Win+E`, `Win+D` | `Win+Z` (Snap Layouts), `Win+W` (Widgets), `Win+C` (Copilot), `Win+N` | `NoWinKeys=1` + `WH_KEYBOARD_LL` |
| **Virtual Desktops** | `Win+Tab`, `Ctrl+Win+D/←/→/F4` | Same (Lock Screen escape vector!) | Blocked in `WH_KEYBOARD_LL` |
| **Game Drive Browsing** | File Explorer (`explorer.exe`) | Tabbed XAML File Explorer | `NoDrives` + `NoViewOnDrive` (`D:+E:=24`) |

## Three-Layer Lockdown Architecture

### Layer 1 — Low-Level Keyboard Hook (`WH_KEYBOARD_LL`)

Pure deterministic decision engine (`evaluate_key_event()`) wrapped by a `Live`-only Win32 hook:

- **Always blocked (outside Maintenance):** `VK_LWIN`, `VK_RWIN` (blocks `Win`, `Win+X`, `Win+R`, `Win+E`, `Win+Z`, `Win+W`, `Win+C`, `Win+Tab`, `Ctrl+Win+D/Left/Right/F4`), `Ctrl+Shift+Esc`, `Ctrl+Esc`.
- **`Alt+Tab` / `Alt+Esc` / `Alt+F4` / `Alt+Space` (Finalized Default):** **Blocked when locked** and **allowed during active paid sessions** so gamers can switch between game/browser/Discord — controllable anytime via Server Settings toggle `block_alt_tab_when_active` (default `0`).
- **Admin Maintenance Chord:** `Ctrl+Shift+Alt+U` returns `KeyDecision::TriggerAdminModal` even over the lock overlay.

### Layer 2 — `Ctrl+Alt+Del` (SAS) Neutralization

Policy keys applied via `RegistryBackend` under `HKCU\Software\Microsoft\Windows\CurrentVersion\Policies\`:
- `System\`: `DisableTaskMgr=1`, `DisableLockWorkstation=1`, `DisableChangePassword=1`, `DisableRegistryTools=1`
- `Explorer\`: `NoLogoff=1`, `NoClose=1`, `NoControlPanel=1`, `NoWinKeys=1`, `NoDrives`, `NoViewOnDrive`, `DisallowRun=1` + `DisallowRun\` executable list (including `wt.exe`, `WindowsTerminal.exe`, `OpenConsole.exe`, `Taskmgr.exe`, `SystemSettings.exe`, `control.exe`, `regedit.exe`, `cmd.exe`, `powershell.exe`, `pwsh.exe`, `mmc.exe`, `msconfig.exe`, `procexp.exe`, `procexp64.exe`, `ProcessHacker.exe`, `SystemInformer.exe`).

### Layer 3 — 500 ms User-Session Process Watchdog

In `Live` mode outside Maintenance Mode, snapshots processes every `500 ms` via `CreateToolhelp32Snapshot`, filters strictly to the **current interactive user SID**, and terminates forbidden admin/shell tools while sparing `process_allowlist`.

## Game Drive Protection (`NoDrives` & `NoViewOnDrive`)

$$\text{DriveMask} = \sum_{d \in \text{Hidden}} 2^{(\text{ASCII}(d) - \text{ASCII}('A'))}$$

- **Default mask:** **`24`** (`D:` = `8` + `E:` = `16`), configurable via checkboxes during Client Setup and live from Server Settings (including optional `C:` = `4`).
- **No Deep Freeze Needed:** NTFS ACLs remain completely intact so Steam, Riot Client, Epic, Battle.net, Roblox, and all games read/write/patch/auto-update normally while File Explorer hides the drives and blocks direct address-bar access.

## Session-End Enforcement & Privacy Cleanup

1. **Multi-Monitor Lock Overlay:** Enumerates monitors via `EnumDisplayMonitors`, renders pure Win32 GDI `WS_POPUP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW` ignoring `WM_CLOSE` (`0.00% GPU`).
2. **Two-Stage Cleanup (`close_launchers_on_end = true` by default):**
   - **Stage 1 (`1.5s` grace):** Sends `WM_CLOSE` to user top-level windows.
   - **Stage 2 (Force):** Terminates remaining non-protected interactive-user-SID processes including games, browsers, and launchers (`steam.exe`, `RiotClientServices.exe`, `EpicGamesLauncher.exe`, `Battle.net.exe`), while **always** protecting Windows core shell processes (`explorer.exe`, `dwm.exe`, `csrss.exe`, `winlogon.exe`, `sihost.exe`, `ShellExperienceHost.exe`, `StartMenuExperienceHost.exe`, `TextInputHost.exe`, `ctfmon.exe`, `audiodg.exe`, `lancafe.exe`) and Server-configured `app_allowlist`.
3. **Clipboard Privacy Wipe:** Calls `OpenClipboard(0)` → `EmptyClipboard()` → `CloseClipboard()`.

## Reversible Policy Snapshot (`policy_backup.json`)

Saved inside `./data/policy_backup.json` before modifying any key. Entering **Admin Maintenance Mode** (`Ctrl+Shift+Alt+U` or remote Server `Maint`) suspends hooks/watchdog, hides the overlay, and restores the exact snapshot. Exiting Maintenance or running `--uninstall` cleanly restores or re-applies policies.

## Related Notes

- [[Tech Stack & System Architecture]]
- [[Installer, Deployment & Operations]]
- [[Testing Strategy & Dev Safety]]
