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
status: phase-2-production
updated: 2026-12-23
---

# Database Schema

Back to [[LanCafe Vault Home]]. Driven by [[Billing & Session Engine]] and bundled directly into `lancafe.exe` via `libsqlite3-sys` (`bundled` SQLite 3) wrapped safely in `src/db/sqlite.rs`. See [[Tech Stack & System Architecture]].

Default database location: `./data/lancafe.db` (portable relative to `lancafe.exe`, or `--data-dir <path>`).

## SQLite Pragmas

```sql
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA foreign_keys = ON;
PRAGMA busy_timeout = 5000;
PRAGMA temp_store = MEMORY;
PRAGMA cache_size = -8000; -- ~8 MB cap to stay well under 100 MB RAM
```

## Entity-Relationship Diagram (12 Core Tables)

```mermaid
erDiagram
    TARIFFS ||--o{ SESSIONS : "snapshot_for"
    PROMO_BUNDLES ||--o{ SESSIONS : "optional_promo"
    USERS ||--o{ SESSIONS : "plays"
    TERMINALS ||--o{ SESSIONS : "hosts"
    USERS ||--o{ LEDGER_TRANSACTIONS : "member_wallet"
    SESSIONS ||--o{ LEDGER_TRANSACTIONS : "billed_by"
    SHIFTS ||--o{ LEDGER_TRANSACTIONS : "recorded_in"
    TERMINALS ||--o{ CHAT_MESSAGES : "exchanges"
    USERS ||--o{ AUDIT_LOGS : "actor"
    USERS ||--o{ VOUCHERS : "created_by"

    SETTINGS { TEXT key PK }
    TARIFFS { INTEGER id PK }
    PROMO_BUNDLES { INTEGER id PK }
    USERS { INTEGER id PK }
    TERMINALS { TEXT id PK }
    SESSIONS { TEXT id PK }
    VOUCHERS { TEXT code PK }
    SHIFTS { INTEGER id PK }
    LEDGER_TRANSACTIONS { INTEGER id PK }
    APP_CATALOG { INTEGER id PK }
    CHAT_MESSAGES { INTEGER id PK }
    AUDIT_LOGS { INTEGER id PK }
```

## Complete SQL DDL (Version 1 Migration)

```sql
CREATE TABLE IF NOT EXISTS schema_migrations (
    version         INTEGER PRIMARY KEY,
    applied_utc_ms  INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS settings (
    key             TEXT PRIMARY KEY,
    value           TEXT NOT NULL,
    updated_utc_ms  INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS tariffs (
    id                INTEGER PRIMARY KEY AUTOINCREMENT,
    name              TEXT NOT NULL UNIQUE,
    seconds_per_peso  INTEGER NOT NULL CHECK (seconds_per_peso >= 10),
    min_open_pesos    INTEGER NOT NULL DEFAULT 1 CHECK (min_open_pesos >= 0),
    is_default        INTEGER NOT NULL DEFAULT 0 CHECK (is_default IN (0, 1)),
    updated_utc_ms    INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS promo_bundles (
    id                INTEGER PRIMARY KEY AUTOINCREMENT,
    name              TEXT NOT NULL UNIQUE,
    price_centavos    INTEGER NOT NULL CHECK (price_centavos > 0),
    seconds           INTEGER NOT NULL CHECK (seconds > 0),
    is_active         INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0, 1)),
    updated_utc_ms    INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS users (
    id                INTEGER PRIMARY KEY AUTOINCREMENT,
    username          TEXT NOT NULL UNIQUE COLLATE NOCASE,
    password_hash     TEXT NOT NULL,
    role              TEXT NOT NULL CHECK (role IN ('admin', 'cashier', 'member')),
    balance_centavos  INTEGER NOT NULL DEFAULT 0 CHECK (balance_centavos >= 0),
    display_name      TEXT NOT NULL DEFAULT '',
    is_active         INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0, 1)),
    created_utc_ms    INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS terminals (
    id                TEXT PRIMARY KEY,
    display_name      TEXT NOT NULL,
    mac_address       TEXT NOT NULL DEFAULT '',
    pubkey_hex        TEXT NOT NULL UNIQUE,
    last_ip           TEXT NOT NULL DEFAULT '',
    os_build          INTEGER NOT NULL DEFAULT 0,
    approved          INTEGER NOT NULL DEFAULT 1 CHECK (approved IN (0, 1)),
    last_state        TEXT NOT NULL DEFAULT 'Offline',
    last_seen_utc_ms  INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS sessions (
    id                     TEXT PRIMARY KEY,
    terminal_id            TEXT NOT NULL REFERENCES terminals(id) ON DELETE RESTRICT,
    user_id                INTEGER REFERENCES users(id) ON DELETE SET NULL,
    tariff_id              INTEGER REFERENCES tariffs(id) ON DELETE SET NULL,
    promo_id               INTEGER REFERENCES promo_bundles(id) ON DELETE SET NULL,
    mode                   TEXT NOT NULL CHECK (mode IN ('prepaid', 'open_time', 'member')),
    state                  TEXT NOT NULL CHECK (state IN ('active', 'paused', 'checkout_pending', 'completed', 'voided')),
    rate_seconds_per_peso  INTEGER NOT NULL,
    allocated_seconds      INTEGER NOT NULL DEFAULT 0,
    elapsed_seconds        INTEGER NOT NULL DEFAULT 0,
    billed_centavos        INTEGER NOT NULL DEFAULT 0,
    display_label          TEXT NOT NULL DEFAULT 'Guest',
    started_utc_ms         INTEGER NOT NULL,
    paused_utc_ms          INTEGER,
    ended_utc_ms           INTEGER,
    last_tick_utc_ms       INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS vouchers (
    code                  TEXT PRIMARY KEY, -- 6-char unambiguous uppercase code
    price_centavos        INTEGER NOT NULL CHECK (price_centavos >= 0),
    allocated_seconds     INTEGER NOT NULL CHECK (allocated_seconds > 0),
    status                TEXT NOT NULL CHECK (status IN ('unused', 'redeemed', 'voided')),
    created_by_user_id    INTEGER REFERENCES users(id) ON DELETE SET NULL,
    redeemed_terminal_id  TEXT REFERENCES terminals(id) ON DELETE SET NULL,
    redeemed_session_id   TEXT REFERENCES sessions(id) ON DELETE SET NULL,
    created_utc_ms        INTEGER NOT NULL,
    redeemed_utc_ms       INTEGER
);

CREATE TABLE IF NOT EXISTS shifts (
    id                      INTEGER PRIMARY KEY AUTOINCREMENT,
    cashier_user_id         INTEGER REFERENCES users(id) ON DELETE SET NULL,
    cashier_name            TEXT NOT NULL,
    opening_float_centavos  INTEGER NOT NULL DEFAULT 0,
    expected_cash_centavos  INTEGER NOT NULL DEFAULT 0,
    counted_cash_centavos   INTEGER,
    status                  TEXT NOT NULL CHECK (status IN ('open', 'closed')),
    note                    TEXT NOT NULL DEFAULT '',
    opened_utc_ms           INTEGER NOT NULL,
    closed_utc_ms           INTEGER
);

CREATE TABLE IF NOT EXISTS ledger_transactions (
    id                 INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id         TEXT REFERENCES sessions(id) ON DELETE SET NULL,
    shift_id           INTEGER REFERENCES shifts(id) ON DELETE SET NULL,
    user_id            INTEGER REFERENCES users(id) ON DELETE SET NULL,
    cashier_id         INTEGER REFERENCES users(id) ON DELETE SET NULL,
    tx_type            TEXT NOT NULL CHECK (tx_type IN (
                           'prepaid_start', 'prepaid_topup', 'open_time_settle',
                           'member_topup', 'member_deduct', 'voucher_issue',
                           'promo_start', 'refund', 'void'
                       )),
    amount_centavos    INTEGER NOT NULL,
    tendered_centavos  INTEGER NOT NULL DEFAULT 0,
    change_centavos    INTEGER NOT NULL DEFAULT 0,
    note               TEXT NOT NULL DEFAULT '',
    created_utc_ms     INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS app_catalog (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    name        TEXT NOT NULL UNIQUE,
    category    TEXT NOT NULL DEFAULT 'Game', -- Game, Browser, Tool
    exe_path    TEXT NOT NULL,
    args        TEXT NOT NULL DEFAULT '',
    sort_order  INTEGER NOT NULL DEFAULT 0,
    enabled     INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1))
);

CREATE TABLE IF NOT EXISTS chat_messages (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    terminal_id     TEXT NOT NULL REFERENCES terminals(id) ON DELETE CASCADE,
    sender_role     TEXT NOT NULL CHECK (sender_role IN ('server', 'client')),
    sender_name     TEXT NOT NULL,
    body            TEXT NOT NULL,
    read_by_server  INTEGER NOT NULL DEFAULT 0 CHECK (read_by_server IN (0, 1)),
    created_utc_ms  INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS audit_logs (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    actor_user_id   INTEGER REFERENCES users(id) ON DELETE SET NULL,
    terminal_id     TEXT,
    event_type      TEXT NOT NULL,
    details_json    TEXT NOT NULL DEFAULT '{}',
    created_utc_ms  INTEGER NOT NULL
);
```

## Seeded Defaults & Key `settings`

| Key | Default | Description |
| :--- | :--- | :--- |
| `cafe_name` | `LanCafe` | Header & Client Lock Overlay branding |
| `ui_theme` | `slate_dark` | `slate_dark`, `clean_light`, or `high_contrast` |
| `ui_font_scale_pct` | `100` | `85` to `175` |
| `hidden_drives_mask` | `24` | `D:` (`8`) + `E:` (`16`) default Explorer hide mask |
| `block_alt_tab_when_active` | `0` | `0` = block when locked only; `1` = always block |
| `disconnect_grace_seconds` | `60` | Offline grace period before pausing/locking Client |
| `cancel_grace_seconds` | `30` | Accidental-start void window for Open Time |
| `allow_guest_self_end` | `0` | `0` = Cashier-controlled Guest; `1` = Guest Mini-HUD `[End]` |
| `close_launchers_on_end` | `1` | Closes Steam/Riot/Epic/Battle.net on session end |
| `idle_shutdown_minutes` | `0` | `0` = disabled; `> 0` = auto-shutdown idle PCs after N minutes |
| `auto_approve_clients` | `1` | TOFU auto-registration (`0` = require Cashier click) |
| `app_allowlist_csv` | `nvcontainer.exe,rtkauduservice64.exe,lghub_agent.exe,vgtray.exe` | User-session processes spared during cleanup |

Seeded tariff: `Standard Rate` (`360s` = `₱1 / 6 min`, `min_open_pesos = 1`). Seeded promo bundles: **3-Hour Pack (`₱25` / `10,800s`)**, **5-Hour Marathon (`₱40` / `18,000s`)**.

## Related Notes

- [[Billing & Session Engine]]
- [[Network Protocol & LAN Discovery]]
- [[UI & UX Specification]]
- [[Testing Strategy & Dev Safety]]
