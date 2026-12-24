---
title: Database Schema
tags:
  - lancafe
  - database
  - sqlite
aliases:
  - Database
  - Schema
  - SQLite
status: phase-2-v1.3
updated: 2026-12-24
---

# Database Schema

Back to [[LanCafe Vault Home]]. Driven by [[Billing & Session Engine]] and bundled directly into `lancafe.exe` via `libsqlite3-sys` (`bundled` SQLite 3) wrapped safely in `src/db/sqlite.rs`. See [[Tech Stack & System Architecture]].

Installed database location: `C:\Program Files\LanCafe\data\lancafe.db` (or `--data-dir <path>` during testing).

## SQLite Pragmas

```sql
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA foreign_keys = ON;
PRAGMA busy_timeout = 5000;
PRAGMA temp_store = MEMORY;
PRAGMA cache_size = -8000; -- ~8 MB cap to stay well under 100 MB RAM
```

## Tables (12 Core Tables)

`schema_migrations`, `settings`, `tariffs`, `promo_bundles`, `users`, `terminals`, `sessions`, `vouchers`, `shifts`, `ledger_transactions`, `app_catalog`, `chat_messages`, and `audit_logs`.

### Terminal Rebinding Guarantee
`Database::upsert_terminal_tofu` matches returning PCs by `id` (hardware ID `MachineGuid` + MAC hash), `pubkey_hex`, OR non-placeholder `mac_address`, updating the existing row so Windows Sign-Out/Sign-In or client reinstalls never create duplicate dashboard cards.

## Default `settings` Keys (Updated v1.1)

| Key | Default | Description |
| :--- | :--- | :--- |
| `cafe_name` | `LanCafe` | Header & Client Lock Overlay branding |
| `ui_theme` | `slate_dark` | `slate_dark`, `clean_light`, or `high_contrast` |
| `ui_font_scale_pct` | `100` | `85` to `175` |
| `block_task_manager` | `1` | Granular toggle: `DisableTaskMgr` + watchdog |
| `block_control_panel_settings` | `1` | Granular toggle: `NoControlPanel` + Settings/Control Panel |
| `block_regedit_shells` | `1` | Granular toggle: `DisableRegistryTools` + CMD/PowerShell/Terminal |
| `hide_game_drives_enabled` | `1` | Granular toggle: master switch for `NoDrives` + `NoViewOnDrive` |
| `hidden_drives_mask` | `24` | `D:` (`8`) + `E:` (`16`) default Explorer hide mask |
| `block_alt_tab_when_active` | `0` | `0` = block when locked only; `1` = always block |
| `disconnect_grace_seconds` | `60` | Legacy/reporting field (active sessions now run offline continuously) |
| `cancel_grace_seconds` | `30` | Accidental-start void window for Open Time |
| `allow_guest_self_end` | `0` | `0` = Cashier-controlled Guest; `1` = Guest can end from Mini-HUD menu |
| `close_launchers_on_end` | `1` | Closes Steam/Riot/Epic/Battle.net on session end |
| `idle_shutdown_minutes` | `15` | Timeout before `20s` cancelable shutdown countdown when enabled |
| `idle_shutdown_enabled` | `0` | Explicit ON/OFF switch for Idle Auto-Shutdown power saver |
| `timer_time_only_mode` | `1` | `1` = ultra-minimal bottom-right time-only pill; `0` = show `[≡]`/`[–]` buttons |
| `low_time_audio_chime` | `1` | `1` = play soft `MessageBeep` chime on `5m`/`1m` low-time warning toast |
| `auto_approve_clients` | `1` | TOFU auto-registration (`0` = require Cashier click) |
| `app_allowlist_csv` | `nvcontainer.exe,rtkauduservice64.exe,...` | User-session processes spared during cleanup |

### v1.3 Column Additions (`terminals`)
- `terminals.client_version` (`TEXT`, default `""`): tracks each connected PC's reported `lancafe.exe` version so the Server can highlight stations needing a 1-click LAN update.
- `terminals.name_locked_by_server` (`INTEGER`, default `0`): preserves Server-assigned names across Client reconnects after remote rename.

## Related Notes

- [[Billing & Session Engine]]
- [[Network Protocol & LAN Discovery]]
- [[Windows 10 & 11 Lockdown & Security]]
- [[UI & UX Specification]]
