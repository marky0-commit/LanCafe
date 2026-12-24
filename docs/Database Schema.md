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
status: phase-2-v1.6.0
updated: 2026-12-24
---

# Database Schema

Back to [[LanCafe Vault Home]]. Driven by [[Billing & Session Engine]] and bundled strictly into `LanCafeServer.exe` and `LanCafe-Setup.exe` via `libsqlite3-sys` (`bundled` SQLite 3, optional `db` feature — omitted from `LanCafeClient.exe`) wrapped safely in `src/db/sqlite.rs`. See [[Tech Stack & System Architecture]].

Installed database location: `C:\Program Files\LanCafe\data\lancafe.db` (protected by `SYSTEM` + `Administrators` NTFS ACLs via `harden_and_heal_data_dir_acls`, or `--data-dir <path>` during testing).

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
| `allow_guest_self_end` | `1` | `1` = Guest/Prepaid can end from Client Hub/widget/tray (with 2-step confirmation dialog); `0` = Cashier-only |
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

## v1.4 Schema & Settings Additions

### New Tables (`promo_codes` & `promo_code_redemptions`)

```sql
CREATE TABLE IF NOT EXISTS promo_codes (
    id                   INTEGER PRIMARY KEY AUTOINCREMENT,
    code                 TEXT NOT NULL UNIQUE COLLATE NOCASE,
    description          TEXT NOT NULL DEFAULT '',
    reward_kind          TEXT NOT NULL CHECK (reward_kind IN ('minutes', 'pesos')),
    reward_value         INTEGER NOT NULL CHECK (reward_value > 0), -- minutes OR centavos
    members_only         INTEGER NOT NULL DEFAULT 1 CHECK (members_only IN (0, 1)),
    max_total_uses       INTEGER NOT NULL DEFAULT 0 CHECK (max_total_uses >= 0), -- 0 = unlimited
    total_uses           INTEGER NOT NULL DEFAULT 0 CHECK (total_uses >= 0),
    max_uses_per_member  INTEGER NOT NULL DEFAULT 1 CHECK (max_uses_per_member >= 1),
    expires_utc_ms       INTEGER,
    is_active            INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0, 1)),
    created_by_user_id   INTEGER REFERENCES users(id) ON DELETE SET NULL,
    created_utc_ms       INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS promo_code_redemptions (
    id                    INTEGER PRIMARY KEY AUTOINCREMENT,
    promo_code_id         INTEGER NOT NULL REFERENCES promo_codes(id) ON DELETE CASCADE,
    user_id               INTEGER REFERENCES users(id) ON DELETE SET NULL,
    terminal_id           TEXT REFERENCES terminals(id) ON DELETE SET NULL,
    session_id            TEXT REFERENCES sessions(id) ON DELETE SET NULL,
    reward_kind           TEXT NOT NULL,
    reward_value          INTEGER NOT NULL,
    credited_seconds      INTEGER NOT NULL DEFAULT 0,
    credited_centavos     INTEGER NOT NULL DEFAULT 0,
    redeemed_utc_ms       INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_promo_codes_code ON promo_codes(code);
CREATE INDEX IF NOT EXISTS idx_promo_redemptions_code_user ON promo_code_redemptions(promo_code_id, user_id);
CREATE INDEX IF NOT EXISTS idx_promo_redemptions_term_time ON promo_code_redemptions(promo_code_id, terminal_id, redeemed_utc_ms);
```

### New `settings` Keys (`v1.4`)

| Key | Default | Description |
| :--- | :--- | :--- |
| `client_desktop_widget_mode` | `0` | Global default: `0` = Compact Bottom-Right Pill; `1` = Desktop-Only non-topmost widget (`HWND_BOTTOM`) |
| `client_auto_open_hub` | `1` | `1` = automatically open **LanCafe Client Hub** when a session starts |

### Rolling 7-Day Daily Auto-Backup & Reporting Queries

- **Daily Auto-Backup (`ensure_daily_auto_backup`):** On Server startup, runs a safe `PRAGMA wal_checkpoint(PASSIVE)` and writes a daily snapshot to `<InstallDir>\data\backups\lancafe_YYYY-MM-DD.db`, automatically pruning older backups beyond the 7 most recent days.
- **Read-Only Daily & Station Analytics (Zero Schema Changes):** `compute_daily_sales_breakdown`, `compute_station_revenue_breakdown`, `list_ledger_in_range`, and `export_daily_summary_csv` aggregate existing `ledger_transactions`, `sessions`, and `shifts` tables cleanly across arbitrary date ranges with 100% backward compatibility.

## Related Notes

- [[Billing & Session Engine]]
- [[Network Protocol & LAN Discovery]]
- [[Windows 10 & 11 Lockdown & Security]]
- [[UI & UX Specification]]
