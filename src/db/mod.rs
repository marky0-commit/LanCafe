pub mod repo;
pub mod sqlite;

use crate::config::{
    hash_password, now_utc_ms, DEFAULT_ALLOWLIST_CSV, DEFAULT_HIDDEN_DRIVES_MASK,
    DEFAULT_MIN_OPEN_PESOS, DEFAULT_SECONDS_PER_PESO,
};
use crate::error::AppResult;
use parking_lot::Mutex;
use sqlite::{SqlParam, SqliteConn};
use std::path::Path;
use std::sync::Arc;

#[derive(Clone)]
pub struct Database {
    pub(crate) inner: Arc<Mutex<SqliteConn>>,
}

impl Database {
    pub fn open(path: &Path) -> AppResult<Self> {
        let conn = SqliteConn::open(path)?;
        let db = Self {
            inner: Arc::new(Mutex::new(conn)),
        };
        db.init_schema_and_seed()?;
        Ok(db)
    }

    #[allow(dead_code)]
    pub fn open_in_memory() -> AppResult<Self> {
        let conn = SqliteConn::open_in_memory()?;
        let db = Self {
            inner: Arc::new(Mutex::new(conn)),
        };
        db.init_schema_and_seed()?;
        Ok(db)
    }

    fn init_schema_and_seed(&self) -> AppResult<()> {
        let now = now_utc_ms();
        let conn = self.inner.lock();
        conn.execute_batch(SCHEMA_V1_DDL)?;

        // Seed schema version 1
        conn.execute(
            "INSERT OR IGNORE INTO schema_migrations (version, applied_utc_ms) VALUES (?1, ?2)",
            &[SqlParam::Int(1), SqlParam::Int(now)],
        )?;

        // Idempotent v1.3 column migrations on `terminals`
        let _ = conn.execute(
            "ALTER TABLE terminals ADD COLUMN client_version TEXT NOT NULL DEFAULT ''",
            &[],
        );
        let _ = conn.execute(
            "ALTER TABLE terminals ADD COLUMN name_locked_by_server INTEGER NOT NULL DEFAULT 0",
            &[],
        );

        // Seed default Standard Rate: PHP 1 = 6 minutes (360s), default Open Time min starting charge = PHP 5
        conn.execute(
            "INSERT OR IGNORE INTO tariffs (id, name, seconds_per_peso, min_open_pesos, is_default, updated_utc_ms) \
             VALUES (1, 'Standard Rate', ?1, ?2, 1, ?3)",
            &[
                SqlParam::Int(DEFAULT_SECONDS_PER_PESO),
                SqlParam::Int(DEFAULT_MIN_OPEN_PESOS),
                SqlParam::Int(now),
            ],
        )?;

        // Seed default Promo Bundles (#8)
        conn.execute(
            "INSERT OR IGNORE INTO promo_bundles (id, name, price_centavos, seconds, is_active, updated_utc_ms) \
             VALUES (1, '3-Hour Pack', 2500, 10800, 1, ?1)",
            &[SqlParam::Int(now)],
        )?;
        conn.execute(
            "INSERT OR IGNORE INTO promo_bundles (id, name, price_centavos, seconds, is_active, updated_utc_ms) \
             VALUES (2, '5-Hour Marathon', 4000, 18000, 1, ?1)",
            &[SqlParam::Int(now)],
        )?;

        // Idempotent v1.4 migration: enable Guest/Prepaid End Session by default (with 2-step confirmation)
        let has_v2 = conn
            .query_opt(
                "SELECT 1 FROM schema_migrations WHERE version = 2",
                &[],
                |_| 1,
            )?
            .is_some();
        if !has_v2 {
            let _ = conn.execute(
                "UPDATE settings SET value = '1', updated_utc_ms = ?1 WHERE key = 'allow_guest_self_end'",
                &[SqlParam::Int(now)],
            );
            conn.execute(
                "INSERT OR IGNORE INTO schema_migrations (version, applied_utc_ms) VALUES (2, ?1)",
                &[SqlParam::Int(now)],
            )?;
        }

        // Seed default settings
        let defaults = [
            ("cafe_name", "LanCafe".to_string()),
            ("ui_theme", "slate_dark".to_string()),
            ("ui_font_scale_pct", "100".to_string()),
            ("block_task_manager", "1".to_string()),
            ("block_control_panel_settings", "1".to_string()),
            ("block_regedit_shells", "1".to_string()),
            ("hide_game_drives_enabled", "1".to_string()),
            ("hidden_drives_mask", DEFAULT_HIDDEN_DRIVES_MASK.to_string()),
            ("block_alt_tab_when_active", "0".to_string()),
            ("disconnect_grace_seconds", "60".to_string()),
            ("cancel_grace_seconds", "30".to_string()),
            ("allow_guest_self_end", "1".to_string()),
            ("client_auto_open_hub", "1".to_string()),
            ("client_desktop_widget_mode", "0".to_string()),
            ("close_launchers_on_end", "1".to_string()),
            ("timer_time_only_mode", "1".to_string()),
            ("low_time_audio_chime", "1".to_string()),
            ("idle_shutdown_enabled", "0".to_string()),
            ("idle_shutdown_minutes", "15".to_string()),
            ("auto_approve_clients", "1".to_string()),
            ("app_allowlist_csv", DEFAULT_ALLOWLIST_CSV.to_string()),
        ];
        for (k, v) in defaults {
            conn.execute(
                "INSERT OR IGNORE INTO settings (key, value, updated_utc_ms) VALUES (?1, ?2, ?3)",
                &[SqlParam::from(k), SqlParam::from(v), SqlParam::Int(now)],
            )?;
        }

        // Seed sample Client App Catalog entries (#1) if empty
        let app_count = conn
            .query_opt("SELECT COUNT(*) FROM app_catalog", &[], |r| r.get_i64(0))?
            .unwrap_or(0);
        if app_count == 0 {
            let apps = [
                ("Microsoft Edge", "Browser", "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe", "", 1),
                ("Notepad", "Tool", "C:\\Windows\\System32\\notepad.exe", "", 2),
                ("Steam", "Game", "C:\\Program Files (x86)\\Steam\\steam.exe", "", 3),
            ];
            for (name, cat, exe, args, order) in apps {
                conn.execute(
                    "INSERT OR IGNORE INTO app_catalog (name, category, exe_path, args, sort_order, enabled) \
                     VALUES (?1, ?2, ?3, ?4, ?5, 1)",
                    &[
                        SqlParam::from(name),
                        SqlParam::from(cat),
                        SqlParam::from(exe),
                        SqlParam::from(args),
                        SqlParam::Int(order),
                    ],
                )?;
            }
        }

        // Ensure at least one Admin account exists (default admin/admin123 until changed in Setup Wizard)
        let admin_count = conn
            .query_opt("SELECT COUNT(*) FROM users WHERE role = 'admin'", &[], |r| r.get_i64(0))?
            .unwrap_or(0);
        if admin_count == 0 {
            let hash = hash_password("admin123")?;
            conn.execute(
                "INSERT INTO users (username, password_hash, role, balance_centavos, display_name, is_active, created_utc_ms) \
                 VALUES ('admin', ?1, 'admin', 0, 'Administrator', 1, ?2)",
                &[SqlParam::from(hash), SqlParam::Int(now)],
            )?;
        }

        Ok(())
    }
}

const SCHEMA_V1_DDL: &str = r#"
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
    code                  TEXT PRIMARY KEY,
    price_centavos        INTEGER NOT NULL CHECK (price_centavos >= 0),
    allocated_seconds     INTEGER NOT NULL CHECK (allocated_seconds > 0),
    status                TEXT NOT NULL CHECK (status IN ('unused', 'redeemed', 'voided')),
    created_by_user_id    INTEGER REFERENCES users(id) ON DELETE SET NULL,
    redeemed_terminal_id  TEXT REFERENCES terminals(id) ON DELETE SET NULL,
    redeemed_session_id   TEXT REFERENCES sessions(id) ON DELETE SET NULL,
    created_utc_ms        INTEGER NOT NULL,
    redeemed_utc_ms       INTEGER
);

CREATE TABLE IF NOT EXISTS promo_codes (
    id                   INTEGER PRIMARY KEY AUTOINCREMENT,
    code                 TEXT NOT NULL UNIQUE COLLATE NOCASE,
    description          TEXT NOT NULL DEFAULT '',
    reward_kind          TEXT NOT NULL CHECK (reward_kind IN ('minutes', 'pesos')),
    reward_value         INTEGER NOT NULL CHECK (reward_value > 0),
    members_only         INTEGER NOT NULL DEFAULT 1 CHECK (members_only IN (0, 1)),
    max_total_uses       INTEGER NOT NULL DEFAULT 0 CHECK (max_total_uses >= 0),
    total_uses           INTEGER NOT NULL DEFAULT 0 CHECK (total_uses >= 0),
    max_uses_per_member  INTEGER NOT NULL DEFAULT 1 CHECK (max_uses_per_member >= 1),
    expires_utc_ms       INTEGER,
    is_active            INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0, 1)),
    created_by_user_id   INTEGER REFERENCES users(id) ON DELETE SET NULL,
    created_utc_ms       INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS promo_code_redemptions (
    id                 INTEGER PRIMARY KEY AUTOINCREMENT,
    promo_code_id      INTEGER NOT NULL REFERENCES promo_codes(id) ON DELETE CASCADE,
    user_id            INTEGER REFERENCES users(id) ON DELETE SET NULL,
    terminal_id        TEXT REFERENCES terminals(id) ON DELETE SET NULL,
    session_id         TEXT REFERENCES sessions(id) ON DELETE SET NULL,
    reward_kind        TEXT NOT NULL,
    reward_value       INTEGER NOT NULL,
    credited_seconds   INTEGER NOT NULL DEFAULT 0,
    credited_centavos  INTEGER NOT NULL DEFAULT 0,
    redeemed_utc_ms    INTEGER NOT NULL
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
    category    TEXT NOT NULL DEFAULT 'Game',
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

CREATE INDEX IF NOT EXISTS idx_sessions_state ON sessions(state);
CREATE INDEX IF NOT EXISTS idx_sessions_terminal_active ON sessions(terminal_id, state);
CREATE INDEX IF NOT EXISTS idx_ledger_created ON ledger_transactions(created_utc_ms);
CREATE INDEX IF NOT EXISTS idx_chat_terminal_time ON chat_messages(terminal_id, created_utc_ms);
CREATE INDEX IF NOT EXISTS idx_audit_created ON audit_logs(created_utc_ms);
CREATE INDEX IF NOT EXISTS idx_vouchers_status ON vouchers(status);
CREATE INDEX IF NOT EXISTS idx_promo_codes_code ON promo_codes(code);
CREATE INDEX IF NOT EXISTS idx_promo_redemptions_code_user ON promo_code_redemptions(promo_code_id, user_id);
CREATE INDEX IF NOT EXISTS idx_promo_redemptions_term_time ON promo_code_redemptions(promo_code_id, terminal_id, redeemed_utc_ms);
"#;
