use crate::config::{hash_password, new_uuid_v4, now_utc_ms, random_bytes, verify_password};
use crate::db::sqlite::SqlParam;
use crate::db::Database;
use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GlobalPolicies {
    pub cafe_name: String,
    pub block_task_manager: bool,
    pub block_control_panel_settings: bool,
    pub block_regedit_shells: bool,
    pub hide_game_drives_enabled: bool,
    pub hidden_drives_mask: u32,
    pub block_alt_tab_when_active: bool,
    pub disconnect_grace_seconds: i64,
    pub cancel_grace_seconds: i64,
    pub prepaid_refund_percent: i64,
    pub allow_guest_self_end: bool,
    pub client_auto_open_hub: bool,
    pub client_desktop_widget_mode: bool,
    pub close_launchers_on_end: bool,
    pub timer_time_only_mode: bool,
    pub low_time_audio_chime: bool,
    pub idle_shutdown_enabled: bool,
    pub idle_shutdown_minutes: i64,
    pub auto_approve_clients: bool,
    pub app_allowlist_csv: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TariffRecord {
    pub id: i64,
    pub name: String,
    pub seconds_per_peso: i64,
    pub min_open_pesos: i64,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromoBundle {
    pub id: i64,
    pub name: String,
    pub price_centavos: i64,
    pub seconds: i64,
    pub is_active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserRecord {
    pub id: i64,
    pub username: String,
    pub role: String,
    pub balance_centavos: i64,
    pub display_name: String,
    pub is_active: bool,
    pub created_utc_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TerminalRecord {
    pub id: String,
    pub display_name: String,
    pub mac_address: String,
    pub pubkey_hex: String,
    pub last_ip: String,
    pub os_build: i64,
    pub approved: bool,
    pub last_state: String,
    pub last_seen_utc_ms: i64,
    pub client_version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionRecord {
    pub id: String,
    pub terminal_id: String,
    pub user_id: Option<i64>,
    pub tariff_id: Option<i64>,
    pub promo_id: Option<i64>,
    pub mode: String,  // prepaid | open_time | member
    pub state: String, // active | paused | checkout_pending | completed | voided
    pub rate_seconds_per_peso: i64,
    pub allocated_seconds: i64,
    pub elapsed_seconds: i64,
    pub billed_centavos: i64,
    pub display_label: String,
    pub started_utc_ms: i64,
    pub paused_utc_ms: Option<i64>,
    pub ended_utc_ms: Option<i64>,
    pub last_tick_utc_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoucherRecord {
    pub code: String,
    pub price_centavos: i64,
    pub allocated_seconds: i64,
    pub status: String, // unused | redeemed | voided
    pub redeemed_terminal_id: Option<String>,
    pub created_utc_ms: i64,
    pub redeemed_utc_ms: Option<i64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DailySalesSummary {
    pub date_label: String, // Local calendar date YYYY-MM-DD
    pub tx_count: i64,
    pub sessions_count: i64,
    pub prepaid_centavos: i64,
    pub open_time_centavos: i64,
    pub member_topup_centavos: i64,
    pub promo_centavos: i64,
    pub voucher_centavos: i64,
    pub refund_void_centavos: i64,
    pub net_sales_centavos: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StationRevenueSummary {
    pub terminal_id: String,
    pub display_name: String,
    pub session_count: i64,
    pub total_seconds: i64,
    pub total_centavos: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShiftRecord {
    pub id: i64,
    pub cashier_user_id: Option<i64>,
    pub cashier_name: String,
    pub opening_float_centavos: i64,
    pub expected_cash_centavos: i64,
    pub counted_cash_centavos: Option<i64>,
    pub status: String,
    pub note: String,
    pub opened_utc_ms: i64,
    pub closed_utc_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromoCodeRecord {
    pub id: i64,
    pub code: String,
    pub description: String,
    pub reward_kind: String, // "minutes" | "pesos"
    pub reward_value: i64,   // minutes OR centavos
    pub members_only: bool,
    pub max_total_uses: i64, // 0 = unlimited
    pub total_uses: i64,
    pub max_uses_per_member: i64,
    pub expires_utc_ms: Option<i64>,
    pub is_active: bool,
    pub created_utc_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromoRedemptionRecord {
    pub id: i64,
    pub code: String,
    pub username: String,
    pub terminal_name: String,
    pub reward_kind: String,
    pub reward_value: i64,
    pub credited_seconds: i64,
    pub credited_centavos: i64,
    pub redeemed_utc_ms: i64,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct PromoRedeemOutcome {
    pub code: String,
    pub reward_kind: String,
    pub reward_value: i64,
    pub credited_seconds: i64,
    pub credited_centavos: i64,
    pub summary_label: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ZReadingSummary {
    pub shift_id: Option<i64>,
    pub opening_float_centavos: i64,
    pub prepaid_centavos: i64,
    pub promo_centavos: i64,
    pub promo_redemptions_count: i64,
    pub open_time_centavos: i64,
    pub member_topup_centavos: i64,
    pub voucher_issue_centavos: i64,
    pub refund_void_centavos: i64,
    pub net_sales_centavos: i64,
    pub expected_drawer_centavos: i64,
    pub tx_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LedgerRecord {
    pub id: i64,
    pub session_id: Option<String>,
    pub shift_id: Option<i64>,
    pub user_id: Option<i64>,
    pub tx_type: String,
    pub amount_centavos: i64,
    pub tendered_centavos: i64,
    pub change_centavos: i64,
    pub note: String,
    pub created_utc_ms: i64,
}

pub use crate::net::protocol::AppCatalogEntry;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatRecord {
    pub id: i64,
    pub terminal_id: String,
    pub sender_role: String,
    pub sender_name: String,
    pub body: String,
    pub read_by_server: bool,
    pub created_utc_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[allow(dead_code)]
pub struct AuditRecord {
    pub id: i64,
    pub terminal_id: Option<String>,
    pub event_type: String,
    pub details_json: String,
    pub created_utc_ms: i64,
}

impl Database {
    // --- Settings ---
    pub fn get_setting(&self, key: &str, default: &str) -> String {
        let conn = self.inner.lock();
        conn.query_opt(
            "SELECT value FROM settings WHERE key = ?1",
            &[SqlParam::from(key)],
            |r| r.get_string(0),
        )
        .ok()
        .flatten()
        .unwrap_or_else(|| default.to_string())
    }

    pub fn set_setting(&self, key: &str, value: &str) -> AppResult<()> {
        let conn = self.inner.lock();
        conn.execute(
            "INSERT INTO settings (key, value, updated_utc_ms) VALUES (?1, ?2, ?3) \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_utc_ms = excluded.updated_utc_ms",
            &[SqlParam::from(key), SqlParam::from(value), SqlParam::Int(now_utc_ms())],
        )?;
        Ok(())
    }

    pub fn load_global_policies(&self) -> GlobalPolicies {
        GlobalPolicies {
            cafe_name: self.get_setting("cafe_name", "LanCafe"),
            block_task_manager: self.get_setting("block_task_manager", "1") == "1",
            block_control_panel_settings: self.get_setting("block_control_panel_settings", "1") == "1",
            block_regedit_shells: self.get_setting("block_regedit_shells", "1") == "1",
            hide_game_drives_enabled: self.get_setting("hide_game_drives_enabled", "1") == "1",
            hidden_drives_mask: self.get_setting("hidden_drives_mask", "24").parse().unwrap_or(24),
            block_alt_tab_when_active: self.get_setting("block_alt_tab_when_active", "0") == "1",
            disconnect_grace_seconds: self.get_setting("disconnect_grace_seconds", "60").parse().unwrap_or(60),
            cancel_grace_seconds: self.get_setting("cancel_grace_seconds", "30").parse().unwrap_or(30),
            prepaid_refund_percent: self
                .get_setting("prepaid_refund_percent", "50")
                .parse::<i64>()
                .unwrap_or(50)
                .clamp(0, 100),
            allow_guest_self_end: self.get_setting("allow_guest_self_end", "1") == "1",
            client_auto_open_hub: self.get_setting("client_auto_open_hub", "1") == "1",
            client_desktop_widget_mode: self.get_setting("client_desktop_widget_mode", "0") == "1",
            close_launchers_on_end: self.get_setting("close_launchers_on_end", "1") == "1",
            timer_time_only_mode: self.get_setting("timer_time_only_mode", "1") == "1",
            low_time_audio_chime: self.get_setting("low_time_audio_chime", "1") == "1",
            idle_shutdown_enabled: self.get_setting("idle_shutdown_enabled", "0") == "1",
            idle_shutdown_minutes: self.get_setting("idle_shutdown_minutes", "15").parse().unwrap_or(15),
            auto_approve_clients: self.get_setting("auto_approve_clients", "1") == "1",
            app_allowlist_csv: self.get_setting("app_allowlist_csv", ""),
        }
    }

    pub fn save_global_policies(&self, p: &GlobalPolicies) -> AppResult<()> {
        self.set_setting("cafe_name", &p.cafe_name)?;
        self.set_setting("block_task_manager", if p.block_task_manager { "1" } else { "0" })?;
        self.set_setting("block_control_panel_settings", if p.block_control_panel_settings { "1" } else { "0" })?;
        self.set_setting("block_regedit_shells", if p.block_regedit_shells { "1" } else { "0" })?;
        self.set_setting("hide_game_drives_enabled", if p.hide_game_drives_enabled { "1" } else { "0" })?;
        self.set_setting("hidden_drives_mask", &p.hidden_drives_mask.to_string())?;
        self.set_setting("block_alt_tab_when_active", if p.block_alt_tab_when_active { "1" } else { "0" })?;
        self.set_setting("disconnect_grace_seconds", &p.disconnect_grace_seconds.max(10).to_string())?;
        self.set_setting("cancel_grace_seconds", &p.cancel_grace_seconds.max(0).to_string())?;
        self.set_setting("prepaid_refund_percent", &p.prepaid_refund_percent.clamp(0, 100).to_string())?;
        self.set_setting("allow_guest_self_end", if p.allow_guest_self_end { "1" } else { "0" })?;
        self.set_setting("client_auto_open_hub", if p.client_auto_open_hub { "1" } else { "0" })?;
        self.set_setting("client_desktop_widget_mode", if p.client_desktop_widget_mode { "1" } else { "0" })?;
        self.set_setting("close_launchers_on_end", if p.close_launchers_on_end { "1" } else { "0" })?;
        self.set_setting("timer_time_only_mode", if p.timer_time_only_mode { "1" } else { "0" })?;
        self.set_setting("low_time_audio_chime", if p.low_time_audio_chime { "1" } else { "0" })?;
        self.set_setting("idle_shutdown_enabled", if p.idle_shutdown_enabled { "1" } else { "0" })?;
        self.set_setting("idle_shutdown_minutes", &p.idle_shutdown_minutes.max(1).to_string())?;
        self.set_setting("auto_approve_clients", if p.auto_approve_clients { "1" } else { "0" })?;
        self.set_setting("app_allowlist_csv", &p.app_allowlist_csv)?;
        self.log_audit(None, None, "POLICY_UPDATED", &serde_json::json!({
            "hidden_drives_mask": p.hidden_drives_mask,
            "hide_game_drives_enabled": p.hide_game_drives_enabled,
            "block_task_manager": p.block_task_manager,
            "block_control_panel_settings": p.block_control_panel_settings,
            "block_regedit_shells": p.block_regedit_shells,
            "block_alt_tab_when_active": p.block_alt_tab_when_active
        }).to_string())
    }

    // --- Tariffs ---
    pub fn list_tariffs(&self) -> AppResult<Vec<TariffRecord>> {
        let conn = self.inner.lock();
        conn.query_all(
            "SELECT id, name, seconds_per_peso, min_open_pesos, is_default FROM tariffs ORDER BY is_default DESC, id ASC",
            &[],
            |r| TariffRecord {
                id: r.get_i64(0),
                name: r.get_string(1),
                seconds_per_peso: r.get_i64(2),
                min_open_pesos: r.get_i64(3),
                is_default: r.get_bool(4),
            },
        )
    }

    pub fn default_tariff(&self) -> AppResult<TariffRecord> {
        let conn = self.inner.lock();
        conn.query_opt(
            "SELECT id, name, seconds_per_peso, min_open_pesos, is_default FROM tariffs \
             ORDER BY is_default DESC, id ASC LIMIT 1",
            &[],
            |r| TariffRecord {
                id: r.get_i64(0),
                name: r.get_string(1),
                seconds_per_peso: r.get_i64(2),
                min_open_pesos: r.get_i64(3),
                is_default: r.get_bool(4),
            },
        )?
        .ok_or_else(|| AppError::Db("No tariff configured".into()))
    }

    pub fn upsert_tariff(&self, id: Option<i64>, name: &str, seconds_per_peso: i64, min_open_pesos: i64, set_default: bool) -> AppResult<i64> {
        if seconds_per_peso < 10 {
            return Err(AppError::Billing("Rate must be at least 10 seconds per peso".into()));
        }
        let now = now_utc_ms();
        let conn = self.inner.lock();
        let tid = conn.with_tx(|c| {
            if set_default {
                c.execute("UPDATE tariffs SET is_default = 0", &[])?;
            }
            if let Some(existing_id) = id {
                c.execute(
                    "UPDATE tariffs SET name = ?1, seconds_per_peso = ?2, min_open_pesos = ?3, \
                     is_default = CASE WHEN ?4 = 1 THEN 1 ELSE is_default END, updated_utc_ms = ?5 WHERE id = ?6",
                    &[
                        SqlParam::from(name),
                        SqlParam::Int(seconds_per_peso),
                        SqlParam::Int(min_open_pesos.max(0)),
                        SqlParam::from(set_default),
                        SqlParam::Int(now),
                        SqlParam::Int(existing_id),
                    ],
                )?;
                Ok(existing_id)
            } else {
                c.execute(
                    "INSERT INTO tariffs (name, seconds_per_peso, min_open_pesos, is_default, updated_utc_ms) \
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    &[
                        SqlParam::from(name),
                        SqlParam::Int(seconds_per_peso),
                        SqlParam::Int(min_open_pesos.max(0)),
                        SqlParam::from(set_default),
                        SqlParam::Int(now),
                    ],
                )?;
                Ok(c.last_insert_rowid())
            }
        })?;
        drop(conn);
        let _ = self.log_audit(None, None, "RATE_CHANGED", &serde_json::json!({
            "tariff_id": tid, "name": name, "seconds_per_peso": seconds_per_peso
        }).to_string());
        Ok(tid)
    }

    // --- Promo Bundles (#8) ---
    pub fn list_promos(&self) -> AppResult<Vec<PromoBundle>> {
        let conn = self.inner.lock();
        conn.query_all(
            "SELECT id, name, price_centavos, seconds, is_active FROM promo_bundles ORDER BY is_active DESC, price_centavos ASC",
            &[],
            |r| PromoBundle {
                id: r.get_i64(0),
                name: r.get_string(1),
                price_centavos: r.get_i64(2),
                seconds: r.get_i64(3),
                is_active: r.get_bool(4),
            },
        )
    }

    pub fn add_promo(&self, name: &str, price_centavos: i64, seconds: i64) -> AppResult<i64> {
        if price_centavos <= 0 || seconds <= 0 {
            return Err(AppError::Billing("Promo price and duration must be positive".into()));
        }
        let conn = self.inner.lock();
        conn.execute(
            "INSERT INTO promo_bundles (name, price_centavos, seconds, is_active, updated_utc_ms) VALUES (?1, ?2, ?3, 1, ?4)",
            &[SqlParam::from(name), SqlParam::Int(price_centavos), SqlParam::Int(seconds), SqlParam::Int(now_utc_ms())],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn delete_promo(&self, id: i64) -> AppResult<()> {
        let conn = self.inner.lock();
        conn.execute("DELETE FROM promo_bundles WHERE id = ?1", &[SqlParam::Int(id)])?;
        Ok(())
    }

    // --- Users (Admin, Cashier, Member) ---
    pub fn list_users(&self, role_filter: Option<&str>) -> AppResult<Vec<UserRecord>> {
        let conn = self.inner.lock();
        let (sql, params): (&str, Vec<SqlParam>) = if let Some(role) = role_filter {
            (
                "SELECT id, username, role, balance_centavos, display_name, is_active, created_utc_ms \
                 FROM users WHERE role = ?1 ORDER BY username ASC",
                vec![SqlParam::from(role)],
            )
        } else {
            (
                "SELECT id, username, role, balance_centavos, display_name, is_active, created_utc_ms \
                 FROM users ORDER BY role ASC, username ASC",
                vec![],
            )
        };
        conn.query_all(sql, &params, |r| UserRecord {
            id: r.get_i64(0),
            username: r.get_string(1),
            role: r.get_string(2),
            balance_centavos: r.get_i64(3),
            display_name: r.get_string(4),
            is_active: r.get_bool(5),
            created_utc_ms: r.get_i64(6),
        })
    }

    pub fn get_user_by_id(&self, user_id: i64) -> AppResult<Option<UserRecord>> {
        let conn = self.inner.lock();
        conn.query_opt(
            "SELECT id, username, role, balance_centavos, display_name, is_active, created_utc_ms \
             FROM users WHERE id = ?1",
            &[SqlParam::Int(user_id)],
            |r| UserRecord {
                id: r.get_i64(0),
                username: r.get_string(1),
                role: r.get_string(2),
                balance_centavos: r.get_i64(3),
                display_name: r.get_string(4),
                is_active: r.get_bool(5),
                created_utc_ms: r.get_i64(6),
            },
        )
    }

    pub fn create_user(&self, username: &str, password: &str, role: &str, display_name: &str, initial_centavos: i64) -> AppResult<i64> {
        let u = username.trim();
        if u.is_empty() || password.len() < 4 {
            return Err(AppError::Auth("Username required and password must be at least 4 characters".into()));
        }
        let hash = hash_password(password)?;
        let now = now_utc_ms();
        let conn = self.inner.lock();
        let uid = conn.with_tx(|c| {
            c.execute(
                "INSERT INTO users (username, password_hash, role, balance_centavos, display_name, is_active, created_utc_ms) \
                 VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6)",
                &[
                    SqlParam::from(u),
                    SqlParam::from(hash),
                    SqlParam::from(role),
                    SqlParam::Int(initial_centavos.max(0)),
                    SqlParam::from(if display_name.trim().is_empty() { u } else { display_name.trim() }),
                    SqlParam::Int(now),
                ],
            )?;
            let uid = c.last_insert_rowid();
            if initial_centavos > 0 && role == "member" {
                let shift_id = get_open_shift_id_locked(c);
                c.execute(
                    "INSERT INTO ledger_transactions (shift_id, user_id, tx_type, amount_centavos, tendered_centavos, change_centavos, note, created_utc_ms) \
                     VALUES (?1, ?2, 'member_topup', ?3, ?3, 0, ?4, ?5)",
                    &[
                        SqlParam::from(shift_id),
                        SqlParam::Int(uid),
                        SqlParam::Int(initial_centavos),
                        SqlParam::from(format!("Initial balance for {u}")),
                        SqlParam::Int(now),
                    ],
                )?;
            }
            Ok(uid)
        })?;
        Ok(uid)
    }

    #[allow(dead_code)]
    pub fn set_user_password(&self, username: &str, new_password: &str) -> AppResult<()> {
        if new_password.len() < 4 {
            return Err(AppError::Auth("Password must be at least 4 characters".into()));
        }
        let hash = hash_password(new_password)?;
        let conn = self.inner.lock();
        let n = conn.execute(
            "UPDATE users SET password_hash = ?1 WHERE username = ?2",
            &[SqlParam::from(hash), SqlParam::from(username.trim())],
        )?;
        if n == 0 {
            return Err(AppError::Auth(format!("User '{username}' not found")));
        }
        Ok(())
    }

    pub fn ensure_admin_password(&self, username: &str, password: &str) -> AppResult<String> {
        let hash = hash_password(password)?;
        self.ensure_admin_password_hash(username, &hash)
    }

    pub fn ensure_admin_password_hash(&self, username: &str, hash: &str) -> AppResult<String> {
        let now = now_utc_ms();
        let conn = self.inner.lock();
        let existing = conn.query_opt(
            "SELECT id FROM users WHERE username = ?1",
            &[SqlParam::from(username.trim())],
            |r| r.get_i64(0),
        )?;
        if let Some(id) = existing {
            conn.execute(
                "UPDATE users SET password_hash = ?1, role = 'admin', is_active = 1 WHERE id = ?2",
                &[SqlParam::from(hash.to_string()), SqlParam::Int(id)],
            )?;
        } else {
            conn.execute(
                "INSERT INTO users (username, password_hash, role, balance_centavos, display_name, is_active, created_utc_ms) \
                 VALUES (?1, ?2, 'admin', 0, 'Administrator', 1, ?3)",
                &[SqlParam::from(username.trim()), SqlParam::from(hash.to_string()), SqlParam::Int(now)],
            )?;
        }
        Ok(hash.to_string())
    }

    pub fn verify_user_login(&self, username: &str, password: &str, required_role: Option<&str>) -> AppResult<Option<UserRecord>> {
        let conn = self.inner.lock();
        let row = conn.query_opt(
            "SELECT id, username, password_hash, role, balance_centavos, display_name, is_active, created_utc_ms \
             FROM users WHERE username = ?1 AND is_active = 1",
            &[SqlParam::from(username.trim())],
            |r| {
                (
                    UserRecord {
                        id: r.get_i64(0),
                        username: r.get_string(1),
                        role: r.get_string(3),
                        balance_centavos: r.get_i64(4),
                        display_name: r.get_string(5),
                        is_active: r.get_bool(6),
                        created_utc_ms: r.get_i64(7),
                    },
                    r.get_string(2),
                )
            },
        )?;
        drop(conn);
        let Some((user, hash)) = row else {
            return Ok(None);
        };
        if let Some(req) = required_role {
            if user.role != req {
                return Ok(None);
            }
        }
        if verify_password(password, &hash) {
            Ok(Some(user))
        } else {
            Ok(None)
        }
    }

    pub fn verify_any_admin_password(&self, password: &str) -> bool {
        let conn = self.inner.lock();
        let hashes = conn
            .query_all(
                "SELECT password_hash FROM users WHERE role = 'admin' AND is_active = 1",
                &[],
                |r| r.get_string(0),
            )
            .unwrap_or_default();
        drop(conn);
        hashes.iter().any(|h| verify_password(password, h))
    }

    #[allow(dead_code)]
    pub fn topup_member(&self, user_id: i64, amount_centavos: i64, cashier_id: Option<i64>, note: &str) -> AppResult<i64> {
        if amount_centavos <= 0 {
            return Err(AppError::Billing("Top-up amount must be positive".into()));
        }
        let now = now_utc_ms();
        let conn = self.inner.lock();
        conn.with_tx(|c| {
            let n = c.execute(
                "UPDATE users SET balance_centavos = balance_centavos + ?1 WHERE id = ?2 AND role = 'member'",
                &[SqlParam::Int(amount_centavos), SqlParam::Int(user_id)],
            )?;
            if n == 0 {
                return Err(AppError::Db("Member not found".into()));
            }
            let shift_id = get_open_shift_id_locked(c);
            c.execute(
                "INSERT INTO ledger_transactions (shift_id, user_id, cashier_id, tx_type, amount_centavos, tendered_centavos, change_centavos, note, created_utc_ms) \
                 VALUES (?1, ?2, ?3, 'member_topup', ?4, ?4, 0, ?5, ?6)",
                &[
                    SqlParam::from(shift_id),
                    SqlParam::Int(user_id),
                    SqlParam::from(cashier_id),
                    SqlParam::Int(amount_centavos),
                    SqlParam::from(note),
                    SqlParam::Int(now),
                ],
            )?;
            let new_bal = c
                .query_opt("SELECT balance_centavos FROM users WHERE id = ?1", &[SqlParam::Int(user_id)], |r| r.get_i64(0))?
                .unwrap_or(0);
            Ok(new_bal)
        })
    }

    pub fn set_user_active(&self, user_id: i64, active: bool) -> AppResult<()> {
        let conn = self.inner.lock();
        conn.execute(
            "UPDATE users SET is_active = ?1 WHERE id = ?2",
            &[SqlParam::from(active), SqlParam::Int(user_id)],
        )?;
        Ok(())
    }

    // --- Terminals ---
    pub fn list_terminals(&self) -> AppResult<Vec<TerminalRecord>> {
        let conn = self.inner.lock();
        conn.query_all(
            "SELECT id, display_name, mac_address, pubkey_hex, last_ip, os_build, approved, last_state, last_seen_utc_ms, client_version \
             FROM terminals ORDER BY display_name ASC",
            &[],
            |r| TerminalRecord {
                id: r.get_string(0),
                display_name: r.get_string(1),
                mac_address: r.get_string(2),
                pubkey_hex: r.get_string(3),
                last_ip: r.get_string(4),
                os_build: r.get_i64(5),
                approved: r.get_bool(6),
                last_state: r.get_string(7),
                last_seen_utc_ms: r.get_i64(8),
                client_version: r.get_string(9),
            },
        )
    }

    pub fn adjust_member_balance(&self, user_id: i64, delta_centavos: i64, cashier_id: Option<i64>, note: &str) -> AppResult<i64> {
        if delta_centavos == 0 {
            let conn = self.inner.lock();
            return Ok(conn
                .query_opt("SELECT balance_centavos FROM users WHERE id = ?1", &[SqlParam::Int(user_id)], |r| r.get_i64(0))?
                .unwrap_or(0));
        }
        let now = now_utc_ms();
        let conn = self.inner.lock();
        conn.with_tx(|c| {
            let cur = c
                .query_opt("SELECT balance_centavos FROM users WHERE id = ?1 AND role = 'member'", &[SqlParam::Int(user_id)], |r| r.get_i64(0))?
                .ok_or_else(|| AppError::Db("Member not found".into()))?;
            let new_bal = (cur + delta_centavos).max(0);
            let actual_delta = new_bal - cur;
            c.execute(
                "UPDATE users SET balance_centavos = ?1 WHERE id = ?2",
                &[SqlParam::Int(new_bal), SqlParam::Int(user_id)],
            )?;
            if actual_delta != 0 {
                let shift_id = get_open_shift_id_locked(c);
                let tx_type = if actual_delta > 0 { "member_topup" } else { "refund" };
                c.execute(
                    "INSERT INTO ledger_transactions (shift_id, user_id, cashier_id, tx_type, amount_centavos, tendered_centavos, change_centavos, note, created_utc_ms) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7, ?8)",
                    &[
                        SqlParam::from(shift_id),
                        SqlParam::Int(user_id),
                        SqlParam::from(cashier_id),
                        SqlParam::from(tx_type),
                        SqlParam::Int(actual_delta),
                        SqlParam::Int(actual_delta.max(0)),
                        SqlParam::from(note),
                        SqlParam::Int(now),
                    ],
                )?;
            }
            Ok(new_bal)
        })
    }

    pub fn upsert_terminal_tofu(
        &self,
        id: &str,
        display_name: &str,
        mac: &str,
        pubkey_hex: &str,
        ip: &str,
        os_build: i64,
        client_version: &str,
        auto_approve: bool,
    ) -> AppResult<TerminalRecord> {
        let now = now_utc_ms();
        let conn = self.inner.lock();
        let mac_valid = !mac.trim().is_empty() && mac != "00:00:00:00:00:00";
        conn.with_tx(|c| {
            // Rebind existing PC by hardware ID, pubkey, or real MAC (prevents duplicate cards after Sign-Out/Sign-In or reinstall)
            let existing = if mac_valid {
                c.query_opt(
                    "SELECT id, display_name, name_locked_by_server FROM terminals WHERE id = ?1 OR pubkey_hex = ?2 OR mac_address = ?3 LIMIT 1",
                    &[SqlParam::from(id), SqlParam::from(pubkey_hex), SqlParam::from(mac)],
                    |r| (r.get_string(0), r.get_string(1), r.get_bool(2)),
                )?
            } else {
                c.query_opt(
                    "SELECT id, display_name, name_locked_by_server FROM terminals WHERE id = ?1 OR pubkey_hex = ?2 LIMIT 1",
                    &[SqlParam::from(id), SqlParam::from(pubkey_hex)],
                    |r| (r.get_string(0), r.get_string(1), r.get_bool(2)),
                )?
            };
            let target_id = if let Some((eid, old_name, locked)) = existing {
                let effective_name = if locked && !old_name.trim().is_empty() {
                    old_name
                } else {
                    display_name.to_string()
                };
                c.execute(
                    "UPDATE terminals SET pubkey_hex = ?1, display_name = ?2, mac_address = ?3, last_ip = ?4, os_build = ?5, last_seen_utc_ms = ?6, client_version = ?7 WHERE id = ?8",
                    &[
                        SqlParam::from(pubkey_hex),
                        SqlParam::from(effective_name.as_str()),
                        SqlParam::from(mac),
                        SqlParam::from(ip),
                        SqlParam::Int(os_build),
                        SqlParam::Int(now),
                        SqlParam::from(client_version),
                        SqlParam::from(eid.as_str()),
                    ],
                )?;
                eid
            } else {
                c.execute(
                    "INSERT INTO terminals (id, display_name, mac_address, pubkey_hex, last_ip, os_build, approved, last_state, last_seen_utc_ms, client_version, name_locked_by_server) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'Idle', ?8, ?9, 0)",
                    &[
                        SqlParam::from(id),
                        SqlParam::from(display_name),
                        SqlParam::from(mac),
                        SqlParam::from(pubkey_hex),
                        SqlParam::from(ip),
                        SqlParam::Int(os_build),
                        SqlParam::from(auto_approve),
                        SqlParam::Int(now),
                        SqlParam::from(client_version),
                    ],
                )?;
                id.to_string()
            };
            c.query_opt(
                "SELECT id, display_name, mac_address, pubkey_hex, last_ip, os_build, approved, last_state, last_seen_utc_ms, client_version \
                 FROM terminals WHERE id = ?1",
                &[SqlParam::from(target_id.as_str())],
                |r| TerminalRecord {
                    id: r.get_string(0),
                    display_name: r.get_string(1),
                    mac_address: r.get_string(2),
                    pubkey_hex: r.get_string(3),
                    last_ip: r.get_string(4),
                    os_build: r.get_i64(5),
                    approved: r.get_bool(6),
                    last_state: r.get_string(7),
                    last_seen_utc_ms: r.get_i64(8),
                    client_version: r.get_string(9),
                },
            )?
            .ok_or_else(|| AppError::Db("Failed to load upserted terminal".into()))
        })
    }

    pub fn set_terminal_approved(&self, id: &str, approved: bool) -> AppResult<()> {
        let conn = self.inner.lock();
        conn.execute(
            "UPDATE terminals SET approved = ?1 WHERE id = ?2",
            &[SqlParam::from(approved), SqlParam::from(id)],
        )?;
        Ok(())
    }

    pub fn rename_terminal(&self, id: &str, name: &str) -> AppResult<()> {
        let conn = self.inner.lock();
        conn.execute(
            "UPDATE terminals SET display_name = ?1, name_locked_by_server = 1 WHERE id = ?2",
            &[SqlParam::from(name.trim()), SqlParam::from(id)],
        )?;
        Ok(())
    }

    #[allow(dead_code)]
    pub fn update_terminal_seen(&self, id: &str, state: &str) -> AppResult<()> {
        let conn = self.inner.lock();
        conn.execute(
            "UPDATE terminals SET last_state = ?1, last_seen_utc_ms = ?2 WHERE id = ?3",
            &[SqlParam::from(state), SqlParam::Int(now_utc_ms()), SqlParam::from(id)],
        )?;
        Ok(())
    }

    // --- Sessions ---
    #[allow(dead_code)]
    pub fn list_unfinished_sessions(&self) -> AppResult<Vec<SessionRecord>> {
        let conn = self.inner.lock();
        conn.query_all(
            "SELECT id, terminal_id, user_id, tariff_id, promo_id, mode, state, rate_seconds_per_peso, \
                    allocated_seconds, elapsed_seconds, billed_centavos, display_label, started_utc_ms, \
                    paused_utc_ms, ended_utc_ms, last_tick_utc_ms \
             FROM sessions WHERE state IN ('active', 'paused', 'checkout_pending') ORDER BY started_utc_ms ASC",
            &[],
            map_session,
        )
    }

    /// Brownout / crash recovery: pauses any `active` sessions so customers don't lose time during outage.
    pub fn recover_sessions_after_crash(&self) -> AppResult<Vec<SessionRecord>> {
        let now = now_utc_ms();
        let conn = self.inner.lock();
        let affected = conn.execute(
            "UPDATE sessions SET state = 'paused', paused_utc_ms = ?1 WHERE state = 'active'",
            &[SqlParam::Int(now)],
        )?;
        let rows = conn.query_all(
            "SELECT id, terminal_id, user_id, tariff_id, promo_id, mode, state, rate_seconds_per_peso, \
                    allocated_seconds, elapsed_seconds, billed_centavos, display_label, started_utc_ms, \
                    paused_utc_ms, ended_utc_ms, last_tick_utc_ms \
             FROM sessions WHERE state IN ('paused', 'checkout_pending') ORDER BY started_utc_ms ASC",
            &[],
            map_session,
        )?;
        drop(conn);
        if affected > 0 {
            let _ = self.log_audit(None, None, "BROWNOUT_RECOVERY", &serde_json::json!({ "recovered": affected }).to_string());
        }
        Ok(rows)
    }

    pub fn create_session_with_ledger(
        &self,
        terminal_id: &str,
        user_id: Option<i64>,
        tariff_id: Option<i64>,
        promo_id: Option<i64>,
        mode: &str,
        rate_seconds_per_peso: i64,
        allocated_seconds: i64,
        paid_centavos: i64,
        display_label: &str,
        tx_type: Option<&str>,
        cashier_id: Option<i64>,
        note: &str,
    ) -> AppResult<SessionRecord> {
        let sid = new_uuid_v4();
        let now = now_utc_ms();
        let conn = self.inner.lock();
        conn.with_tx(|c| {
            c.execute(
                "INSERT INTO sessions (id, terminal_id, user_id, tariff_id, promo_id, mode, state, \
                 rate_seconds_per_peso, allocated_seconds, elapsed_seconds, billed_centavos, display_label, \
                 started_utc_ms, last_tick_utc_ms) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'active', ?7, ?8, 0, ?9, ?10, ?11, ?11)",
                &[
                    SqlParam::from(sid.as_str()),
                    SqlParam::from(terminal_id),
                    SqlParam::from(user_id),
                    SqlParam::from(tariff_id),
                    SqlParam::from(promo_id),
                    SqlParam::from(mode),
                    SqlParam::Int(rate_seconds_per_peso),
                    SqlParam::Int(allocated_seconds),
                    SqlParam::Int(paid_centavos),
                    SqlParam::from(display_label),
                    SqlParam::Int(now),
                ],
            )?;
            if let Some(tt) = tx_type {
                if paid_centavos > 0 {
                    let shift_id = get_open_shift_id_locked(c);
                    c.execute(
                        "INSERT INTO ledger_transactions (session_id, shift_id, user_id, cashier_id, tx_type, \
                         amount_centavos, tendered_centavos, change_centavos, note, created_utc_ms) \
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, 0, ?7, ?8)",
                        &[
                            SqlParam::from(sid.as_str()),
                            SqlParam::from(shift_id),
                            SqlParam::from(user_id),
                            SqlParam::from(cashier_id),
                            SqlParam::from(tt),
                            SqlParam::Int(paid_centavos),
                            SqlParam::from(note),
                            SqlParam::Int(now),
                        ],
                    )?;
                }
            }
            Ok(())
        })?;
        Ok(SessionRecord {
            id: sid,
            terminal_id: terminal_id.to_string(),
            user_id,
            tariff_id,
            promo_id,
            mode: mode.to_string(),
            state: "active".to_string(),
            rate_seconds_per_peso,
            allocated_seconds,
            elapsed_seconds: 0,
            billed_centavos: paid_centavos,
            display_label: display_label.to_string(),
            started_utc_ms: now,
            paused_utc_ms: None,
            ended_utc_ms: None,
            last_tick_utc_ms: now,
        })
    }

    pub fn adjust_session_time_db(
        &self,
        session_id: &str,
        new_allocated_seconds: i64,
        new_elapsed_seconds: i64,
        delta_centavos: i64,
        cashier_id: Option<i64>,
        note: &str,
    ) -> AppResult<()> {
        let now = now_utc_ms();
        let conn = self.inner.lock();
        conn.with_tx(|c| {
            c.execute(
                "UPDATE sessions SET allocated_seconds = ?1, elapsed_seconds = ?2, \
                 billed_centavos = MAX(0, billed_centavos + ?3), last_tick_utc_ms = ?4 WHERE id = ?5",
                &[
                    SqlParam::Int(new_allocated_seconds.max(0)),
                    SqlParam::Int(new_elapsed_seconds.max(0)),
                    SqlParam::Int(delta_centavos),
                    SqlParam::Int(now),
                    SqlParam::from(session_id),
                ],
            )?;
            if delta_centavos != 0 {
                let shift_id = get_open_shift_id_locked(c);
                let tx_type = if delta_centavos > 0 { "prepaid_topup" } else { "refund" };
                c.execute(
                    "INSERT INTO ledger_transactions (session_id, shift_id, cashier_id, tx_type, amount_centavos, \
                     tendered_centavos, change_centavos, note, created_utc_ms) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7, ?8)",
                    &[
                        SqlParam::from(session_id),
                        SqlParam::from(shift_id),
                        SqlParam::from(cashier_id),
                        SqlParam::from(tx_type),
                        SqlParam::Int(delta_centavos),
                        SqlParam::Int(delta_centavos.max(0)),
                        SqlParam::from(note),
                        SqlParam::Int(now),
                    ],
                )?;
            }
            Ok(())
        })
    }

    pub fn topup_session_prepaid(
        &self,
        session_id: &str,
        added_seconds: i64,
        paid_centavos: i64,
        cashier_id: Option<i64>,
        note: &str,
    ) -> AppResult<()> {
        let now = now_utc_ms();
        let conn = self.inner.lock();
        conn.with_tx(|c| {
            c.execute(
                "UPDATE sessions SET allocated_seconds = allocated_seconds + ?1, \
                 billed_centavos = billed_centavos + ?2, last_tick_utc_ms = ?3 WHERE id = ?4",
                &[SqlParam::Int(added_seconds), SqlParam::Int(paid_centavos), SqlParam::Int(now), SqlParam::from(session_id)],
            )?;
            if paid_centavos > 0 {
                let shift_id = get_open_shift_id_locked(c);
                c.execute(
                    "INSERT INTO ledger_transactions (session_id, shift_id, cashier_id, tx_type, amount_centavos, \
                     tendered_centavos, change_centavos, note, created_utc_ms) \
                     VALUES (?1, ?2, ?3, 'prepaid_topup', ?4, ?4, 0, ?5, ?6)",
                    &[
                        SqlParam::from(session_id),
                        SqlParam::from(shift_id),
                        SqlParam::from(cashier_id),
                        SqlParam::Int(paid_centavos),
                        SqlParam::from(note),
                        SqlParam::Int(now),
                    ],
                )?;
            }
            Ok(())
        })
    }

    /// Batched 10-second WAL checkpoint for brownout recovery.
    pub fn checkpoint_sessions_batch(&self, snapshots: &[(String, i64, i64, String)]) -> AppResult<()> {
        if snapshots.is_empty() {
            return Ok(());
        }
        let now = now_utc_ms();
        let conn = self.inner.lock();
        conn.with_tx(|c| {
            for (sid, elapsed_s, billed_c, state) in snapshots {
                c.execute(
                    "UPDATE sessions SET elapsed_seconds = ?1, billed_centavos = ?2, state = ?3, last_tick_utc_ms = ?4 \
                     WHERE id = ?5",
                    &[
                        SqlParam::Int(*elapsed_s),
                        SqlParam::Int(*billed_c),
                        SqlParam::from(state.as_str()),
                        SqlParam::Int(now),
                        SqlParam::from(sid.as_str()),
                    ],
                )?;
            }
            Ok(())
        })
    }

    pub fn set_session_state(&self, session_id: &str, state: &str, elapsed_s: i64, billed_c: i64) -> AppResult<()> {
        let now = now_utc_ms();
        let paused_at = if state == "paused" { Some(now) } else { None };
        let ended_at = if state == "completed" || state == "voided" { Some(now) } else { None };
        let conn = self.inner.lock();
        conn.execute(
            "UPDATE sessions SET state = ?1, elapsed_seconds = ?2, billed_centavos = ?3, \
             paused_utc_ms = COALESCE(?4, paused_utc_ms), ended_utc_ms = COALESCE(?5, ended_utc_ms), \
             last_tick_utc_ms = ?6 WHERE id = ?7",
            &[
                SqlParam::from(state),
                SqlParam::Int(elapsed_s),
                SqlParam::Int(billed_c),
                SqlParam::from(paused_at),
                SqlParam::from(ended_at),
                SqlParam::Int(now),
                SqlParam::from(session_id),
            ],
        )?;
        Ok(())
    }

    pub fn transfer_session_terminal(&self, session_id: &str, from_terminal: &str, to_terminal: &str) -> AppResult<()> {
        let now = now_utc_ms();
        let conn = self.inner.lock();
        conn.with_tx(|c| {
            let n = c.execute(
                "UPDATE sessions SET terminal_id = ?1, last_tick_utc_ms = ?2 WHERE id = ?3 AND terminal_id = ?4",
                &[
                    SqlParam::from(to_terminal),
                    SqlParam::Int(now),
                    SqlParam::from(session_id),
                    SqlParam::from(from_terminal),
                ],
            )?;
            if n == 0 {
                return Err(AppError::Billing("Session transfer failed: source session not found".into()));
            }
            Ok(())
        })?;
        drop(conn);
        let _ = self.log_audit(None, Some(to_terminal), "SESSION_TRANSFER", &serde_json::json!({
            "session_id": session_id, "from": from_terminal, "to": to_terminal
        }).to_string());
        Ok(())
    }

    /// Atomically swaps the terminal assignments of two active/paused sessions in a single SQLite transaction.
    /// Zero seconds or centavos are reduced on either session.
    pub fn swap_sessions_terminals(
        &self,
        sid_a: &str,
        tid_a: &str,
        sid_b: &str,
        tid_b: &str,
    ) -> AppResult<()> {
        let now = now_utc_ms();
        let conn = self.inner.lock();
        conn.with_tx(|c| {
            let na = c.execute(
                "UPDATE sessions SET terminal_id = ?1, last_tick_utc_ms = ?2 WHERE id = ?3 AND terminal_id = ?4",
                &[
                    SqlParam::from(tid_b),
                    SqlParam::Int(now),
                    SqlParam::from(sid_a),
                    SqlParam::from(tid_a),
                ],
            )?;
            let nb = c.execute(
                "UPDATE sessions SET terminal_id = ?1, last_tick_utc_ms = ?2 WHERE id = ?3 AND terminal_id = ?4",
                &[
                    SqlParam::from(tid_a),
                    SqlParam::Int(now),
                    SqlParam::from(sid_b),
                    SqlParam::from(tid_b),
                ],
            )?;
            if na != 1 || nb != 1 {
                return Err(AppError::Billing("Atomic seat swap failed: one or both sessions changed state".into()));
            }
            Ok(())
        })?;
        drop(conn);
        let _ = self.log_audit(
            None,
            None,
            "SESSIONS_SWAPPED",
            &serde_json::json!({
                "session_a": sid_a,
                "terminal_a": tid_a,
                "session_b": sid_b,
                "terminal_b": tid_b,
            })
            .to_string(),
        );
        Ok(())
    }

    pub fn settle_open_time_session(
        &self,
        session_id: &str,
        elapsed_s: i64,
        amount_centavos: i64,
        tendered_centavos: i64,
        cashier_id: Option<i64>,
        note: &str,
    ) -> AppResult<i64> {
        let now = now_utc_ms();
        let change = (tendered_centavos - amount_centavos).max(0);
        let conn = self.inner.lock();
        conn.with_tx(|c| {
            c.execute(
                "UPDATE sessions SET state = 'completed', elapsed_seconds = ?1, billed_centavos = ?2, \
                 ended_utc_ms = ?3, last_tick_utc_ms = ?3 WHERE id = ?4",
                &[SqlParam::Int(elapsed_s), SqlParam::Int(amount_centavos), SqlParam::Int(now), SqlParam::from(session_id)],
            )?;
            let shift_id = get_open_shift_id_locked(c);
            c.execute(
                "INSERT INTO ledger_transactions (session_id, shift_id, cashier_id, tx_type, amount_centavos, \
                 tendered_centavos, change_centavos, note, created_utc_ms) \
                 VALUES (?1, ?2, ?3, 'open_time_settle', ?4, ?5, ?6, ?7, ?8)",
                &[
                    SqlParam::from(session_id),
                    SqlParam::from(shift_id),
                    SqlParam::from(cashier_id),
                    SqlParam::Int(amount_centavos),
                    SqlParam::Int(tendered_centavos),
                    SqlParam::Int(change),
                    SqlParam::from(note),
                    SqlParam::Int(now),
                ],
            )?;
            Ok(change)
        })
    }

    pub fn deduct_member_session(
        &self,
        session_id: &str,
        user_id: i64,
        elapsed_s: i64,
        deduct_centavos: i64,
        note: &str,
    ) -> AppResult<i64> {
        let now = now_utc_ms();
        let conn = self.inner.lock();
        conn.with_tx(|c| {
            let bal = c
                .query_opt("SELECT balance_centavos FROM users WHERE id = ?1", &[SqlParam::Int(user_id)], |r| r.get_i64(0))?
                .unwrap_or(0);
            let actual = deduct_centavos.min(bal).max(0);
            let new_bal = bal - actual;
            c.execute(
                "UPDATE users SET balance_centavos = ?1 WHERE id = ?2",
                &[SqlParam::Int(new_bal), SqlParam::Int(user_id)],
            )?;
            c.execute(
                "UPDATE sessions SET state = 'completed', elapsed_seconds = ?1, billed_centavos = ?2, \
                 ended_utc_ms = ?3, last_tick_utc_ms = ?3 WHERE id = ?4",
                &[SqlParam::Int(elapsed_s), SqlParam::Int(actual), SqlParam::Int(now), SqlParam::from(session_id)],
            )?;
            if actual > 0 {
                let shift_id = get_open_shift_id_locked(c);
                c.execute(
                    "INSERT INTO ledger_transactions (session_id, shift_id, user_id, tx_type, amount_centavos, \
                     tendered_centavos, change_centavos, note, created_utc_ms) \
                     VALUES (?1, ?2, ?3, 'member_deduct', 0, 0, 0, ?4, ?5)",
                    &[
                        SqlParam::from(session_id),
                        SqlParam::from(shift_id),
                        SqlParam::Int(user_id),
                        SqlParam::from(format!("{note} (wallet deducted ₱{})", actual / 100)),
                        SqlParam::Int(now),
                    ],
                )?;
            }
            Ok(new_bal)
        })
    }

    pub fn void_session(&self, session_id: &str, reason: &str, cashier_id: Option<i64>) -> AppResult<()> {
        let now = now_utc_ms();
        let conn = self.inner.lock();
        conn.with_tx(|c| {
            c.execute(
                "UPDATE sessions SET state = 'voided', billed_centavos = 0, ended_utc_ms = ?1, last_tick_utc_ms = ?1 WHERE id = ?2",
                &[SqlParam::Int(now), SqlParam::from(session_id)],
            )?;
            let shift_id = get_open_shift_id_locked(c);
            c.execute(
                "INSERT INTO ledger_transactions (session_id, shift_id, cashier_id, tx_type, amount_centavos, note, created_utc_ms) \
                 VALUES (?1, ?2, ?3, 'void', 0, ?4, ?5)",
                &[SqlParam::from(session_id), SqlParam::from(shift_id), SqlParam::from(cashier_id), SqlParam::from(reason), SqlParam::Int(now)],
            )?;
            Ok(())
        })?;
        drop(conn);
        let _ = self.log_audit(cashier_id, None, "SESSION_VOID", &serde_json::json!({ "session_id": session_id, "reason": reason }).to_string());
        Ok(())
    }

    /// Atomically completes a Guest Prepaid session with a policy-capped early refund.
    /// Records a negative `refund` entry in `ledger_transactions` so Shift Z-Reading cash-in-drawer
    /// and Daily Reports deduct the exact cash handed back to the customer.
    pub fn complete_prepaid_with_refund(
        &self,
        session_id: &str,
        terminal_id: &str,
        elapsed_s: i64,
        refund_centavos: i64,
        cashier_id: Option<i64>,
        note: &str,
    ) -> AppResult<()> {
        let now = now_utc_ms();
        let refund_c = refund_centavos.max(0);
        let conn = self.inner.lock();
        conn.with_tx(|c| {
            let n = c.execute(
                "UPDATE sessions SET state = 'completed', elapsed_seconds = ?1, \
                 billed_centavos = MAX(0, billed_centavos - ?2), ended_utc_ms = ?3, last_tick_utc_ms = ?3 \
                 WHERE id = ?4 AND state IN ('active', 'paused')",
                &[
                    SqlParam::Int(elapsed_s.max(0)),
                    SqlParam::Int(refund_c),
                    SqlParam::Int(now),
                    SqlParam::from(session_id),
                ],
            )?;
            if n == 0 {
                return Err(AppError::Billing("Prepaid session already ended (cannot refund twice)".into()));
            }
            if refund_c > 0 {
                let shift_id = get_open_shift_id_locked(c);
                c.execute(
                    "INSERT INTO ledger_transactions (session_id, shift_id, cashier_id, tx_type, amount_centavos, \
                     tendered_centavos, change_centavos, note, created_utc_ms) \
                     VALUES (?1, ?2, ?3, 'refund', ?4, 0, 0, ?5, ?6)",
                    &[
                        SqlParam::from(session_id),
                        SqlParam::from(shift_id),
                        SqlParam::from(cashier_id),
                        SqlParam::Int(-refund_c),
                        SqlParam::from(note),
                        SqlParam::Int(now),
                    ],
                )?;
            }
            Ok(())
        })?;
        drop(conn);
        let _ = self.log_audit(
            cashier_id,
            Some(terminal_id),
            "PREPAID_REFUND",
            &serde_json::json!({
                "session_id": session_id,
                "refund_centavos": refund_c,
                "note": note
            })
            .to_string(),
        );
        Ok(())
    }

    // --- Vouchers (#4) ---
    pub fn generate_voucher_batch(
        &self,
        count: usize,
        price_centavos: i64,
        allocated_seconds: i64,
        created_by: Option<i64>,
        record_sale_immediately: bool,
    ) -> AppResult<Vec<VoucherRecord>> {
        if count == 0 || count > 200 || allocated_seconds <= 0 {
            return Err(AppError::Billing("Voucher count must be 1..200 and duration > 0".into()));
        }
        const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
        let now = now_utc_ms();
        let conn = self.inner.lock();
        let mut created = Vec::with_capacity(count);
        conn.with_tx(|c| {
            let shift_id = get_open_shift_id_locked(c);
            for _ in 0..count {
                let mut code = String::with_capacity(6);
                for _attempt in 0..16 {
                    let rb = random_bytes::<6>()?;
                    code.clear();
                    for byte in rb {
                        code.push(ALPHABET[(byte as usize) % ALPHABET.len()] as char);
                    }
                    let exists = c.query_opt(
                        "SELECT 1 FROM vouchers WHERE code = ?1",
                        &[SqlParam::from(code.as_str())],
                        |_| 1,
                    )?;
                    let exists_promo = c.query_opt(
                        "SELECT 1 FROM promo_codes WHERE code = ?1 COLLATE NOCASE",
                        &[SqlParam::from(code.as_str())],
                        |_| 1,
                    )?;
                    if exists.is_none() && exists_promo.is_none() {
                        break;
                    }
                }
                c.execute(
                    "INSERT INTO vouchers (code, price_centavos, allocated_seconds, status, created_by_user_id, created_utc_ms) \
                     VALUES (?1, ?2, ?3, 'unused', ?4, ?5)",
                    &[
                        SqlParam::from(code.as_str()),
                        SqlParam::Int(price_centavos.max(0)),
                        SqlParam::Int(allocated_seconds),
                        SqlParam::from(created_by),
                        SqlParam::Int(now),
                    ],
                )?;
                if record_sale_immediately && price_centavos > 0 {
                    c.execute(
                        "INSERT INTO ledger_transactions (shift_id, cashier_id, tx_type, amount_centavos, tendered_centavos, change_centavos, note, created_utc_ms) \
                         VALUES (?1, ?2, 'voucher_issue', ?3, ?3, 0, ?4, ?5)",
                        &[
                            SqlParam::from(shift_id),
                            SqlParam::from(created_by),
                            SqlParam::Int(price_centavos),
                            SqlParam::from(format!("Voucher {code}")),
                            SqlParam::Int(now),
                        ],
                    )?;
                }
                created.push(VoucherRecord {
                    code,
                    price_centavos: price_centavos.max(0),
                    allocated_seconds,
                    status: "unused".to_string(),
                    redeemed_terminal_id: None,
                    created_utc_ms: now,
                    redeemed_utc_ms: None,
                });
            }
            Ok(())
        })?;
        Ok(created)
    }

    pub fn list_vouchers(&self, status_filter: Option<&str>) -> AppResult<Vec<VoucherRecord>> {
        let conn = self.inner.lock();
        let (sql, params): (&str, Vec<SqlParam>) = if let Some(st) = status_filter {
            (
                "SELECT code, price_centavos, allocated_seconds, status, redeemed_terminal_id, created_utc_ms, redeemed_utc_ms \
                 FROM vouchers WHERE status = ?1 ORDER BY created_utc_ms DESC LIMIT 500",
                vec![SqlParam::from(st)],
            )
        } else {
            (
                "SELECT code, price_centavos, allocated_seconds, status, redeemed_terminal_id, created_utc_ms, redeemed_utc_ms \
                 FROM vouchers ORDER BY created_utc_ms DESC LIMIT 500",
                vec![],
            )
        };
        conn.query_all(sql, &params, |r| VoucherRecord {
            code: r.get_string(0),
            price_centavos: r.get_i64(1),
            allocated_seconds: r.get_i64(2),
            status: r.get_string(3),
            redeemed_terminal_id: r.get_opt_string(4),
            created_utc_ms: r.get_i64(5),
            redeemed_utc_ms: r.get_opt_i64(6),
        })
    }

    pub fn void_voucher(&self, code: &str) -> AppResult<()> {
        let norm = code.trim().to_ascii_uppercase();
        let conn = self.inner.lock();
        conn.execute(
            "UPDATE vouchers SET status = 'voided' WHERE code = ?1 AND status = 'unused'",
            &[SqlParam::from(norm.as_str())],
        )?;
        Ok(())
    }

    /// Atomic single-use redemption returning (allocated_seconds, price_centavos).
    pub fn redeem_voucher(&self, code: &str, terminal_id: &str, session_id: &str) -> AppResult<(i64, i64)> {
        let norm = code.trim().to_ascii_uppercase();
        let now = now_utc_ms();
        let conn = self.inner.lock();
        conn.with_tx(|c| {
            let row = c.query_opt(
                "SELECT allocated_seconds, price_centavos, status FROM vouchers WHERE code = ?1",
                &[SqlParam::from(norm.as_str())],
                |r| (r.get_i64(0), r.get_i64(1), r.get_string(2)),
            )?;
            let Some((sec, price, status)) = row else {
                return Err(AppError::Billing("Voucher code not found".into()));
            };
            if status != "unused" {
                return Err(AppError::Billing(format!("Voucher already {status}")));
            }
            let updated = c.execute(
                "UPDATE vouchers SET status = 'redeemed', redeemed_terminal_id = ?1, \
                 redeemed_session_id = ?2, redeemed_utc_ms = ?3 WHERE code = ?4 AND status = 'unused'",
                &[SqlParam::from(terminal_id), SqlParam::from(session_id), SqlParam::Int(now), SqlParam::from(norm.as_str())],
            )?;
            if updated != 1 {
                return Err(AppError::Billing("Voucher redemption race detected".into()));
            }
            Ok((sec, price))
        })
    }

    // --- Custom Event Promo Codes (v1.4) ---
    pub fn normalize_promo_code(raw: &str) -> AppResult<String> {
        let norm = raw.trim().to_ascii_uppercase();
        if norm.len() < 3 || norm.len() > 32 {
            return Err(AppError::Billing("Promo code must be 3 to 32 characters".into()));
        }
        if !norm.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
            return Err(AppError::Billing(
                "Promo code may contain only letters, numbers, '-' or '_'".into(),
            ));
        }
        Ok(norm)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_promo_code(
        &self,
        raw_code: &str,
        description: &str,
        reward_kind: &str,
        reward_value: i64,
        members_only: bool,
        max_total_uses: i64,
        max_uses_per_member: i64,
        expires_utc_ms: Option<i64>,
        created_by: Option<i64>,
    ) -> AppResult<PromoCodeRecord> {
        let code = Self::normalize_promo_code(raw_code)?;
        if reward_kind != "minutes" && reward_kind != "pesos" {
            return Err(AppError::Billing("Reward type must be 'minutes' or 'pesos'".into()));
        }
        if reward_value <= 0 {
            return Err(AppError::Billing("Reward value must be greater than zero".into()));
        }
        let max_tot = max_total_uses.max(0);
        let max_per = max_uses_per_member.max(1);
        let now = now_utc_ms();

        let conn = self.inner.lock();
        let id = conn.with_tx(|c| {
            if c.query_opt(
                "SELECT 1 FROM vouchers WHERE code = ?1",
                &[SqlParam::from(code.as_str())],
                |_| 1,
            )?
            .is_some()
            {
                return Err(AppError::Billing(format!(
                    "Code '{code}' already exists as a single-use voucher"
                )));
            }
            if c.query_opt(
                "SELECT 1 FROM promo_codes WHERE code = ?1 COLLATE NOCASE",
                &[SqlParam::from(code.as_str())],
                |_| 1,
            )?
            .is_some()
            {
                return Err(AppError::Billing(format!("Promo code '{code}' already exists")));
            }
            c.execute(
                "INSERT INTO promo_codes (code, description, reward_kind, reward_value, members_only, \
                 max_total_uses, total_uses, max_uses_per_member, expires_utc_ms, is_active, created_by_user_id, created_utc_ms) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7, ?8, 1, ?9, ?10)",
                &[
                    SqlParam::from(code.as_str()),
                    SqlParam::from(description.trim()),
                    SqlParam::from(reward_kind),
                    SqlParam::Int(reward_value),
                    SqlParam::from(members_only),
                    SqlParam::Int(max_tot),
                    SqlParam::Int(max_per),
                    SqlParam::from(expires_utc_ms),
                    SqlParam::from(created_by),
                    SqlParam::Int(now),
                ],
            )?;
            Ok(c.last_insert_rowid())
        })?;
        drop(conn);
        let _ = self.log_audit(
            created_by,
            None,
            "PROMO_CREATED",
            &serde_json::json!({ "code": code, "reward_kind": reward_kind, "reward_value": reward_value, "members_only": members_only }).to_string(),
        );
        Ok(PromoCodeRecord {
            id,
            code,
            description: description.trim().to_string(),
            reward_kind: reward_kind.to_string(),
            reward_value,
            members_only,
            max_total_uses: max_tot,
            total_uses: 0,
            max_uses_per_member: max_per,
            expires_utc_ms,
            is_active: true,
            created_utc_ms: now,
        })
    }

    pub fn set_promo_code_active(&self, id: i64, is_active: bool) -> AppResult<()> {
        let conn = self.inner.lock();
        conn.execute(
            "UPDATE promo_codes SET is_active = ?1 WHERE id = ?2",
            &[SqlParam::from(is_active), SqlParam::Int(id)],
        )?;
        Ok(())
    }

    pub fn delete_promo_code(&self, id: i64) -> AppResult<()> {
        let conn = self.inner.lock();
        conn.execute("DELETE FROM promo_codes WHERE id = ?1", &[SqlParam::Int(id)])?;
        Ok(())
    }

    pub fn list_promo_codes(&self) -> AppResult<Vec<PromoCodeRecord>> {
        let conn = self.inner.lock();
        conn.query_all(
            "SELECT id, code, description, reward_kind, reward_value, members_only, max_total_uses, \
                    total_uses, max_uses_per_member, expires_utc_ms, is_active, created_utc_ms \
             FROM promo_codes ORDER BY created_utc_ms DESC, id DESC",
            &[],
            |r| PromoCodeRecord {
                id: r.get_i64(0),
                code: r.get_string(1),
                description: r.get_string(2),
                reward_kind: r.get_string(3),
                reward_value: r.get_i64(4),
                members_only: r.get_bool(5),
                max_total_uses: r.get_i64(6),
                total_uses: r.get_i64(7),
                max_uses_per_member: r.get_i64(8),
                expires_utc_ms: r.get_opt_i64(9),
                is_active: r.get_bool(10),
                created_utc_ms: r.get_i64(11),
            },
        )
    }

    pub fn promo_code_exists(&self, raw_code: &str) -> bool {
        let norm = raw_code.trim().to_ascii_uppercase();
        if norm.is_empty() {
            return false;
        }
        let conn = self.inner.lock();
        conn.query_opt(
            "SELECT 1 FROM promo_codes WHERE code = ?1 COLLATE NOCASE",
            &[SqlParam::from(norm.as_str())],
            |_| 1,
        )
        .ok()
        .flatten()
        .is_some()
    }

    pub fn list_promo_redemptions(&self, limit: usize) -> AppResult<Vec<PromoRedemptionRecord>> {
        let conn = self.inner.lock();
        conn.query_all(
            "SELECT r.id, p.code, COALESCE(u.username, 'Guest'), COALESCE(t.display_name, COALESCE(r.terminal_id, '-')), \
                    r.reward_kind, r.reward_value, r.credited_seconds, r.credited_centavos, r.redeemed_utc_ms \
             FROM promo_code_redemptions r \
             JOIN promo_codes p ON p.id = r.promo_code_id \
             LEFT JOIN users u ON u.id = r.user_id \
             LEFT JOIN terminals t ON t.id = r.terminal_id \
             ORDER BY r.redeemed_utc_ms DESC, r.id DESC LIMIT ?1",
            &[SqlParam::Int(limit as i64)],
            |r| PromoRedemptionRecord {
                id: r.get_i64(0),
                code: r.get_string(1),
                username: r.get_string(2),
                terminal_name: r.get_string(3),
                reward_kind: r.get_string(4),
                reward_value: r.get_i64(5),
                credited_seconds: r.get_i64(6),
                credited_centavos: r.get_i64(7),
                redeemed_utc_ms: r.get_i64(8),
            },
        )
    }

    pub fn export_promo_redemptions_csv(&self, exports_dir: &Path) -> AppResult<PathBuf> {
        std::fs::create_dir_all(exports_dir)?;
        let rows = self.list_promo_redemptions(5000)?;
        let ts = chrono::Local::now().format("%Y%m%d_%H%M%S");
        let path = exports_dir.join(format!("lancafe_promo_redemptions_{ts}.csv"));
        let mut out = String::from("id,redeemed_utc_ms,code,user,station,reward_kind,reward_value,credited_minutes,credited_php\n");
        for r in rows {
            out.push_str(&format!(
                "{},{},{},\"{}\",\"{}\",{},{},{},{:.2}\n",
                r.id,
                r.redeemed_utc_ms,
                r.code,
                r.username.replace('"', "\"\""),
                r.terminal_name.replace('"', "\"\""),
                r.reward_kind,
                r.reward_value,
                r.credited_seconds / 60,
                r.credited_centavos as f64 / 100.0
            ));
        }
        std::fs::write(&path, out)?;
        Ok(path)
    }

    /// Atomic redemption of a custom event promo code (e.g., `CHRISTMAS2026`).
    /// - Records **`₱0` cash tendered** in `ledger_transactions` so Shift Z-Reading physical cash totals stay exact.
    /// - For Members: credits wallet balance immediately so unused bonus minutes/pesos persist on early logout!
    /// - For public Guest codes (`members_only = false`): enforces 1 use per session + per-PC 24-hour cooldown.
    pub fn redeem_promo_code(
        &self,
        raw_code: &str,
        user_id: Option<i64>,
        terminal_id: &str,
        session_id: Option<&str>,
        rate_seconds_per_peso: i64,
    ) -> AppResult<PromoRedeemOutcome> {
        let code = raw_code.trim().to_ascii_uppercase();
        if code.is_empty() {
            return Err(AppError::Billing("Please enter a voucher or promo code".into()));
        }
        let rate = rate_seconds_per_peso.max(10);
        let now = now_utc_ms();

        let conn = self.inner.lock();
        let outcome = conn.with_tx(|c| {
            let row = c.query_opt(
                "SELECT id, code, reward_kind, reward_value, members_only, max_total_uses, \
                        total_uses, max_uses_per_member, expires_utc_ms, is_active \
                 FROM promo_codes WHERE code = ?1 COLLATE NOCASE",
                &[SqlParam::from(code.as_str())],
                |r| {
                    (
                        r.get_i64(0),
                        r.get_string(1),
                        r.get_string(2),
                        r.get_i64(3),
                        r.get_bool(4),
                        r.get_i64(5),
                        r.get_i64(6),
                        r.get_i64(7),
                        r.get_opt_i64(8),
                        r.get_bool(9),
                    )
                },
            )?;
            let Some((pid, canon_code, rkind, rval, members_only, max_tot, total_uses, max_per, expires_opt, is_active)) = row else {
                return Err(AppError::Billing("Promo or voucher code not found".into()));
            };
            if !is_active {
                return Err(AppError::Billing(format!("Promo code '{canon_code}' is currently paused")));
            }
            if let Some(exp) = expires_opt {
                if now > exp {
                    return Err(AppError::Billing(format!("Promo code '{canon_code}' has expired")));
                }
            }
            if max_tot > 0 && total_uses >= max_tot {
                return Err(AppError::Billing(format!(
                    "Promo code '{canon_code}' has reached its redemption limit"
                )));
            }
            if members_only && user_id.is_none() {
                return Err(AppError::Billing(format!(
                    "'{canon_code}' is for Members only — please log in with a Member account first!"
                )));
            }

            if let Some(uid) = user_id {
                let used_by_user = c
                    .query_opt(
                        "SELECT COUNT(*) FROM promo_code_redemptions WHERE promo_code_id = ?1 AND user_id = ?2",
                        &[SqlParam::Int(pid), SqlParam::Int(uid)],
                        |r| r.get_i64(0),
                    )?
                    .unwrap_or(0);
                if used_by_user >= max_per {
                    return Err(AppError::Billing(format!(
                        "You already reached the limit ({max_per}×) for '{canon_code}'"
                    )));
                }
            } else {
                // Public Guest event code: 1 per session + 24h per-PC (`hardware_id`) cooldown
                if let Some(sid) = session_id {
                    let used_in_sess = c
                        .query_opt(
                            "SELECT COUNT(*) FROM promo_code_redemptions WHERE promo_code_id = ?1 AND session_id = ?2",
                            &[SqlParam::Int(pid), SqlParam::from(sid)],
                            |r| r.get_i64(0),
                        )?
                        .unwrap_or(0);
                    if used_in_sess > 0 {
                        return Err(AppError::Billing(format!(
                            "'{canon_code}' was already redeemed during this session"
                        )));
                    }
                }
                let day_ago = now.saturating_sub(86_400_000);
                let used_on_pc_24h = c
                    .query_opt(
                        "SELECT COUNT(*) FROM promo_code_redemptions \
                         WHERE promo_code_id = ?1 AND user_id IS NULL AND terminal_id = ?2 AND redeemed_utc_ms >= ?3",
                        &[SqlParam::Int(pid), SqlParam::from(terminal_id), SqlParam::Int(day_ago)],
                        |r| r.get_i64(0),
                    )?
                    .unwrap_or(0);
                if used_on_pc_24h >= 1 {
                    return Err(AppError::Billing(format!(
                        "Guest cooldown active: '{canon_code}' was already used on this PC in the last 24 hours"
                    )));
                }
            }

            let (credited_seconds, credited_centavos, summary_label) = if rkind == "minutes" {
                let sec = rval.saturating_mul(60);
                let cent = ((sec.saturating_mul(100)) + rate - 1) / rate;
                (sec, cent, format!("Promo {canon_code} (+{rval} min)"))
            } else {
                // "pesos" stored in centavos
                let sec = (rval.saturating_mul(rate)) / 100;
                (sec, rval, format!("Promo {canon_code} (+₱{:.2})", rval as f64 / 100.0))
            };

            let upd = if max_tot > 0 {
                c.execute(
                    "UPDATE promo_codes SET total_uses = total_uses + 1 WHERE id = ?1 AND is_active = 1 AND total_uses < max_total_uses",
                    &[SqlParam::Int(pid)],
                )?
            } else {
                c.execute(
                    "UPDATE promo_codes SET total_uses = total_uses + 1 WHERE id = ?1 AND is_active = 1",
                    &[SqlParam::Int(pid)],
                )?
            };
            if upd != 1 {
                return Err(AppError::Billing("Promo redemption race detected".into()));
            }

            if let Some(uid) = user_id {
                if credited_centavos > 0 {
                    c.execute(
                        "UPDATE users SET balance_centavos = balance_centavos + ?1 WHERE id = ?2",
                        &[SqlParam::Int(credited_centavos), SqlParam::Int(uid)],
                    )?;
                }
            }

            c.execute(
                "INSERT INTO promo_code_redemptions (promo_code_id, user_id, terminal_id, session_id, \
                 reward_kind, reward_value, credited_seconds, credited_centavos, redeemed_utc_ms) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                &[
                    SqlParam::Int(pid),
                    SqlParam::from(user_id),
                    SqlParam::from(terminal_id),
                    SqlParam::from(session_id),
                    SqlParam::from(rkind.as_str()),
                    SqlParam::Int(rval),
                    SqlParam::Int(credited_seconds),
                    SqlParam::Int(credited_centavos),
                    SqlParam::Int(now),
                ],
            )?;

            // Non-cash promotional audit entry (amount = ₱0 so physical cash-in-drawer Z-Reading stays exact!)
            let shift_id = get_open_shift_id_locked(c);
            c.execute(
                "INSERT INTO ledger_transactions (session_id, shift_id, user_id, tx_type, amount_centavos, \
                 tendered_centavos, change_centavos, note, created_utc_ms) \
                 VALUES (?1, ?2, ?3, 'promo_start', 0, 0, 0, ?4, ?5)",
                &[
                    SqlParam::from(session_id),
                    SqlParam::from(shift_id),
                    SqlParam::from(user_id),
                    SqlParam::from(format!("{summary_label} (non-cash promo credit)")),
                    SqlParam::Int(now),
                ],
            )?;

            Ok(PromoRedeemOutcome {
                code: canon_code,
                reward_kind: rkind,
                reward_value: rval,
                credited_seconds,
                credited_centavos,
                summary_label,
            })
        })?;
        drop(conn);
        let _ = self.log_audit(
            user_id,
            Some(terminal_id),
            "PROMO_REDEEMED",
            &serde_json::json!({ "code": outcome.code, "credited_seconds": outcome.credited_seconds, "credited_centavos": outcome.credited_centavos }).to_string(),
        );
        Ok(outcome)
    }

    // --- Shifts & Z-Reading (#5) ---
    pub fn current_open_shift(&self) -> AppResult<Option<ShiftRecord>> {
        let conn = self.inner.lock();
        conn.query_opt(
            "SELECT id, cashier_user_id, cashier_name, opening_float_centavos, expected_cash_centavos, \
                    counted_cash_centavos, status, note, opened_utc_ms, closed_utc_ms \
             FROM shifts WHERE status = 'open' ORDER BY opened_utc_ms DESC LIMIT 1",
            &[],
            map_shift,
        )
    }

    pub fn open_shift(&self, cashier_user_id: Option<i64>, cashier_name: &str, opening_float_centavos: i64) -> AppResult<i64> {
        let now = now_utc_ms();
        let conn = self.inner.lock();
        conn.execute(
            "INSERT INTO shifts (cashier_user_id, cashier_name, opening_float_centavos, expected_cash_centavos, status, opened_utc_ms) \
             VALUES (?1, ?2, ?3, ?3, 'open', ?4)",
            &[
                SqlParam::from(cashier_user_id),
                SqlParam::from(cashier_name),
                SqlParam::Int(opening_float_centavos.max(0)),
                SqlParam::Int(now),
            ],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn compute_z_reading(&self, shift_id: Option<i64>) -> AppResult<ZReadingSummary> {
        let conn = self.inner.lock();
        let mut summary = ZReadingSummary::default();
        if let Some(sid) = shift_id {
            if let Some(s) = conn.query_opt(
                "SELECT id, opening_float_centavos FROM shifts WHERE id = ?1",
                &[SqlParam::Int(sid)],
                |r| (r.get_i64(0), r.get_i64(1)),
            )? {
                summary.shift_id = Some(s.0);
                summary.opening_float_centavos = s.1;
            }
        }
        let (sql, params): (&str, Vec<SqlParam>) = if let Some(sid) = shift_id {
            (
                "SELECT tx_type, amount_centavos FROM ledger_transactions WHERE shift_id = ?1",
                vec![SqlParam::Int(sid)],
            )
        } else {
            let start_of_day = chrono::Local::now()
                .date_naive()
                .and_hms_opt(0, 0, 0)
                .map(|dt| dt.and_utc().timestamp_millis())
                .unwrap_or(0);
            (
                "SELECT tx_type, amount_centavos FROM ledger_transactions WHERE created_utc_ms >= ?1",
                vec![SqlParam::Int(start_of_day)],
            )
        };
        let rows = conn.query_all(sql, &params, |r| (r.get_string(0), r.get_i64(1)))?;
        summary.tx_count = rows.len() as i64;
        for (ty, amt) in rows {
            match ty.as_str() {
                "prepaid_start" | "prepaid_topup" => summary.prepaid_centavos += amt,
                "promo_start" => {
                    if amt == 0 {
                        summary.promo_redemptions_count += 1;
                    } else {
                        summary.promo_centavos += amt;
                    }
                }
                "open_time_settle" => summary.open_time_centavos += amt,
                "member_topup" => summary.member_topup_centavos += amt,
                "voucher_issue" => summary.voucher_issue_centavos += amt,
                "refund" | "void" => summary.refund_void_centavos += amt,
                _ => {}
            }
        }
        summary.net_sales_centavos = summary.prepaid_centavos
            + summary.promo_centavos
            + summary.open_time_centavos
            + summary.member_topup_centavos
            + summary.voucher_issue_centavos
            + summary.refund_void_centavos;
        summary.expected_drawer_centavos = summary.opening_float_centavos + summary.net_sales_centavos;
        Ok(summary)
    }

    pub fn close_shift(&self, shift_id: i64, counted_cash_centavos: i64, note: &str) -> AppResult<ZReadingSummary> {
        let z = self.compute_z_reading(Some(shift_id))?;
        let conn = self.inner.lock();
        conn.execute(
            "UPDATE shifts SET expected_cash_centavos = ?1, counted_cash_centavos = ?2, \
             status = 'closed', note = ?3, closed_utc_ms = ?4 WHERE id = ?5",
            &[
                SqlParam::Int(z.expected_drawer_centavos),
                SqlParam::Int(counted_cash_centavos),
                SqlParam::from(note),
                SqlParam::Int(now_utc_ms()),
                SqlParam::Int(shift_id),
            ],
        )?;
        Ok(z)
    }

    pub fn list_recent_ledger(&self, limit: usize) -> AppResult<Vec<LedgerRecord>> {
        let conn = self.inner.lock();
        conn.query_all(
            "SELECT id, session_id, shift_id, user_id, tx_type, amount_centavos, tendered_centavos, change_centavos, note, created_utc_ms \
             FROM ledger_transactions ORDER BY created_utc_ms DESC LIMIT ?1",
            &[SqlParam::Int(limit as i64)],
            |r| LedgerRecord {
                id: r.get_i64(0),
                session_id: r.get_opt_string(1),
                shift_id: r.get_opt_i64(2),
                user_id: r.get_opt_i64(3),
                tx_type: r.get_string(4),
                amount_centavos: r.get_i64(5),
                tendered_centavos: r.get_i64(6),
                change_centavos: r.get_i64(7),
                note: r.get_string(8),
                created_utc_ms: r.get_i64(9),
            },
        )
    }

    pub fn list_shifts(&self, limit: usize) -> AppResult<Vec<ShiftRecord>> {
        let conn = self.inner.lock();
        conn.query_all(
            "SELECT id, cashier_user_id, cashier_name, opening_float_centavos, expected_cash_centavos, \
                    counted_cash_centavos, status, note, opened_utc_ms, closed_utc_ms \
             FROM shifts ORDER BY opened_utc_ms DESC LIMIT ?1",
            &[SqlParam::Int(limit as i64)],
            map_shift,
        )
    }

    pub fn list_ledger_in_range(
        &self,
        start_utc_ms: i64,
        end_utc_ms: i64,
        tx_type_filter: Option<&str>,
        search: &str,
        limit: usize,
    ) -> AppResult<Vec<LedgerRecord>> {
        let conn = self.inner.lock();
        let rows = conn.query_all(
            "SELECT id, session_id, shift_id, user_id, tx_type, amount_centavos, tendered_centavos, change_centavos, note, created_utc_ms \
             FROM ledger_transactions WHERE created_utc_ms >= ?1 AND created_utc_ms < ?2 \
             ORDER BY created_utc_ms DESC, id DESC LIMIT ?3",
            &[
                SqlParam::Int(start_utc_ms),
                SqlParam::Int(end_utc_ms),
                SqlParam::Int((limit.max(1) * 4) as i64),
            ],
            |r| LedgerRecord {
                id: r.get_i64(0),
                session_id: r.get_opt_string(1),
                shift_id: r.get_opt_i64(2),
                user_id: r.get_opt_i64(3),
                tx_type: r.get_string(4),
                amount_centavos: r.get_i64(5),
                tendered_centavos: r.get_i64(6),
                change_centavos: r.get_i64(7),
                note: r.get_string(8),
                created_utc_ms: r.get_i64(9),
            },
        )?;
        let q = search.trim().to_ascii_lowercase();
        let tf = tx_type_filter.filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("All"));
        Ok(rows
            .into_iter()
            .filter(|r| {
                if let Some(f) = tf {
                    let ok = match f {
                        "Prepaid" => matches!(r.tx_type.as_str(), "prepaid_start" | "prepaid_topup"),
                        "Open Time" => r.tx_type == "open_time_settle",
                        "Member" => r.tx_type == "member_topup",
                        "Promo" => r.tx_type == "promo_start",
                        "Voucher" => r.tx_type == "voucher_issue",
                        "Refund/Void" => matches!(r.tx_type.as_str(), "refund" | "void"),
                        other => r.tx_type == other,
                    };
                    if !ok {
                        return false;
                    }
                }
                if !q.is_empty() {
                    let hay = format!("{} {} {}", r.id, r.tx_type, r.note).to_ascii_lowercase();
                    if !hay.contains(&q) {
                        return false;
                    }
                }
                true
            })
            .take(limit)
            .collect())
    }

    /// Groups all transactions and completed/active sessions by local calendar day (`YYYY-MM-DD`)
    /// inside `[start_utc_ms, end_utc_ms)` so the owner gets accurate day-by-day sales tracking.
    pub fn compute_daily_sales_breakdown(
        &self,
        start_utc_ms: i64,
        end_utc_ms: i64,
    ) -> AppResult<Vec<DailySalesSummary>> {
        use std::collections::BTreeMap;
        let conn = self.inner.lock();
        let tx_rows = conn.query_all(
            "SELECT tx_type, amount_centavos, created_utc_ms FROM ledger_transactions \
             WHERE created_utc_ms >= ?1 AND created_utc_ms < ?2 ORDER BY created_utc_ms ASC",
            &[SqlParam::Int(start_utc_ms), SqlParam::Int(end_utc_ms)],
            |r| (r.get_string(0), r.get_i64(1), r.get_i64(2)),
        )?;
        let sess_rows = conn.query_all(
            "SELECT started_utc_ms FROM sessions WHERE started_utc_ms >= ?1 AND started_utc_ms < ?2",
            &[SqlParam::Int(start_utc_ms), SqlParam::Int(end_utc_ms)],
            |r| r.get_i64(0),
        )?;
        drop(conn);

        let mut by_day: BTreeMap<String, DailySalesSummary> = BTreeMap::new();
        let local_day = |utc_ms: i64| -> String {
            chrono::DateTime::from_timestamp_millis(utc_ms)
                .map(|dt| dt.with_timezone(&chrono::Local).format("%Y-%m-%d").to_string())
                .unwrap_or_else(|| "unknown".into())
        };

        for (ty, amt, ts) in tx_rows {
            let day = local_day(ts);
            let entry = by_day.entry(day.clone()).or_insert_with(|| DailySalesSummary {
                date_label: day,
                ..DailySalesSummary::default()
            });
            entry.tx_count += 1;
            match ty.as_str() {
                "prepaid_start" | "prepaid_topup" => entry.prepaid_centavos += amt,
                "open_time_settle" => entry.open_time_centavos += amt,
                "member_topup" => entry.member_topup_centavos += amt,
                "promo_start" => entry.promo_centavos += amt,
                "voucher_issue" => entry.voucher_centavos += amt,
                "refund" | "void" => entry.refund_void_centavos += amt,
                _ => {}
            }
            entry.net_sales_centavos = entry.prepaid_centavos
                + entry.open_time_centavos
                + entry.member_topup_centavos
                + entry.promo_centavos
                + entry.voucher_centavos
                + entry.refund_void_centavos;
        }

        for ts in sess_rows {
            let day = local_day(ts);
            let entry = by_day.entry(day.clone()).or_insert_with(|| DailySalesSummary {
                date_label: day,
                ..DailySalesSummary::default()
            });
            entry.sessions_count += 1;
        }

        let mut list: Vec<DailySalesSummary> = by_day.into_values().collect();
        list.reverse(); // Newest date first
        Ok(list)
    }

    /// Per-station revenue and hours summary inside `[start_utc_ms, end_utc_ms)` sorted by revenue descending.
    pub fn compute_station_revenue_breakdown(
        &self,
        start_utc_ms: i64,
        end_utc_ms: i64,
    ) -> AppResult<Vec<StationRevenueSummary>> {
        let conn = self.inner.lock();
        let mut rows = conn.query_all(
            "SELECT s.terminal_id, COALESCE(t.display_name, s.terminal_id), \
                    COUNT(s.id), COALESCE(SUM(s.elapsed_seconds), 0), COALESCE(SUM(s.billed_centavos), 0) \
             FROM sessions s \
             LEFT JOIN terminals t ON t.id = s.terminal_id \
             WHERE s.started_utc_ms >= ?1 AND s.started_utc_ms < ?2 AND s.state != 'voided' \
             GROUP BY s.terminal_id",
            &[SqlParam::Int(start_utc_ms), SqlParam::Int(end_utc_ms)],
            |r| StationRevenueSummary {
                terminal_id: r.get_string(0),
                display_name: r.get_string(1),
                session_count: r.get_i64(2),
                total_seconds: r.get_i64(3),
                total_centavos: r.get_i64(4),
            },
        )?;
        rows.sort_by(|a, b| {
            b.total_centavos
                .cmp(&a.total_centavos)
                .then_with(|| b.total_seconds.cmp(&a.total_seconds))
                .then_with(|| a.display_name.cmp(&b.display_name))
        });
        Ok(rows)
    }

    pub fn export_daily_summary_csv(
        &self,
        exports_dir: &Path,
        start_utc_ms: i64,
        end_utc_ms: i64,
    ) -> AppResult<PathBuf> {
        std::fs::create_dir_all(exports_dir)?;
        let days = self.compute_daily_sales_breakdown(start_utc_ms, end_utc_ms)?;
        let ts = chrono::Local::now().format("%Y%m%d_%H%M%S");
        let path = exports_dir.join(format!("lancafe_daily_report_{ts}.csv"));
        let mut out = String::from("date,sessions,transactions,prepaid_php,open_time_php,member_topup_php,promo_php,voucher_php,refund_void_php,net_sales_php\n");
        for d in days {
            out.push_str(&format!(
                "{},{},{},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2}\n",
                d.date_label,
                d.sessions_count,
                d.tx_count,
                d.prepaid_centavos as f64 / 100.0,
                d.open_time_centavos as f64 / 100.0,
                d.member_topup_centavos as f64 / 100.0,
                d.promo_centavos as f64 / 100.0,
                d.voucher_centavos as f64 / 100.0,
                d.refund_void_centavos as f64 / 100.0,
                d.net_sales_centavos as f64 / 100.0,
            ));
        }
        std::fs::write(&path, out)?;
        Ok(path)
    }

    /// Creates a rolling daily SQLite backup inside `<data>\backups\lancafe_YYYY-MM-DD.db`,
    /// pruning older backups beyond `keep_days` (default 7). Safe, non-blocking, strictly workspace/data-contained.
    pub fn ensure_daily_auto_backup(
        &self,
        db_file: &Path,
        backups_dir: &Path,
        keep_days: usize,
    ) -> AppResult<Option<PathBuf>> {
        if !db_file.is_file() {
            return Ok(None);
        }
        std::fs::create_dir_all(backups_dir)?;
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let target = backups_dir.join(format!("lancafe_{today}.db"));
        let created = if !target.exists() {
            {
                let conn = self.inner.lock();
                let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
            }
            let tmp = backups_dir.join(format!("lancafe_{today}.db.tmp"));
            std::fs::copy(db_file, &tmp)?;
            let _ = std::fs::rename(&tmp, &target);
            Some(target)
        } else {
            None
        };

        // Prune backups older than `keep_days`
        let mut files: Vec<PathBuf> = std::fs::read_dir(backups_dir)?
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.starts_with("lancafe_") && n.ends_with(".db"))
                    .unwrap_or(false)
            })
            .collect();
        files.sort();
        if files.len() > keep_days.max(1) {
            let remove_n = files.len() - keep_days.max(1);
            for old in files.into_iter().take(remove_n) {
                let _ = std::fs::remove_file(old);
            }
        }
        Ok(created)
    }

    pub fn export_ledger_csv(&self, exports_dir: &Path) -> AppResult<PathBuf> {
        std::fs::create_dir_all(exports_dir)?;
        let rows = self.list_recent_ledger(5000)?;
        let ts = chrono::Local::now().format("%Y%m%d_%H%M%S");
        let path = exports_dir.join(format!("lancafe_ledger_{ts}.csv"));
        let mut out = String::from("id,timestamp_utc_ms,tx_type,amount_php,tendered_php,change_php,shift_id,session_id,note\n");
        for r in rows {
            let note = r.note.replace('"', "\"\"");
            out.push_str(&format!(
                "{},{},{},{:.2},{:.2},{:.2},{},{},\"{}\"\n",
                r.id,
                r.created_utc_ms,
                r.tx_type,
                r.amount_centavos as f64 / 100.0,
                r.tendered_centavos as f64 / 100.0,
                r.change_centavos as f64 / 100.0,
                r.shift_id.map(|v| v.to_string()).unwrap_or_default(),
                r.session_id.unwrap_or_default(),
                note
            ));
        }
        std::fs::write(&path, out)?;
        Ok(path)
    }

    // --- App Catalog (#1) ---
    pub fn list_app_catalog(&self, only_enabled: bool) -> AppResult<Vec<AppCatalogEntry>> {
        let conn = self.inner.lock();
        let sql = if only_enabled {
            "SELECT id, name, category, exe_path, args, sort_order, enabled FROM app_catalog WHERE enabled = 1 ORDER BY sort_order ASC, name ASC"
        } else {
            "SELECT id, name, category, exe_path, args, sort_order, enabled FROM app_catalog ORDER BY sort_order ASC, name ASC"
        };
        conn.query_all(sql, &[], |r| AppCatalogEntry {
            id: r.get_i64(0),
            name: r.get_string(1),
            category: r.get_string(2),
            exe_path: r.get_string(3),
            args: r.get_string(4),
            sort_order: r.get_i64(5),
            enabled: r.get_bool(6),
        })
    }

    pub fn add_app_catalog_entry(&self, name: &str, category: &str, exe_path: &str, args: &str) -> AppResult<i64> {
        let conn = self.inner.lock();
        conn.execute(
            "INSERT INTO app_catalog (name, category, exe_path, args, sort_order, enabled) VALUES (?1, ?2, ?3, ?4, 10, 1)",
            &[SqlParam::from(name.trim()), SqlParam::from(category), SqlParam::from(exe_path.trim()), SqlParam::from(args.trim())],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn set_app_catalog_enabled(&self, id: i64, enabled: bool) -> AppResult<()> {
        let conn = self.inner.lock();
        conn.execute(
            "UPDATE app_catalog SET enabled = ?1 WHERE id = ?2",
            &[SqlParam::from(enabled), SqlParam::Int(id)],
        )?;
        Ok(())
    }

    /// Pins (sort_order=1, enabled=true) or Hides (enabled=false) an app by name in `app_catalog`.
    pub fn upsert_app_catalog_rule(
        &self,
        name: &str,
        category: &str,
        exe_path: &str,
        args: &str,
        enabled: bool,
        pinned: bool,
    ) -> AppResult<()> {
        let clean = name.trim();
        if clean.is_empty() {
            return Ok(());
        }
        let sort_order = if pinned { 1 } else { 10 };
        let conn = self.inner.lock();
        let existing = conn.query_opt(
            "SELECT id FROM app_catalog WHERE LOWER(name) = LOWER(?1)",
            &[SqlParam::from(clean)],
            |r| r.get_i64(0),
        )?;
        if let Some(id) = existing {
            conn.execute(
                "UPDATE app_catalog SET enabled = ?1, sort_order = ?2 WHERE id = ?3",
                &[SqlParam::from(enabled), SqlParam::Int(sort_order), SqlParam::Int(id)],
            )?;
        } else {
            conn.execute(
                "INSERT INTO app_catalog (name, category, exe_path, args, sort_order, enabled) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                &[
                    SqlParam::from(clean),
                    SqlParam::from(category),
                    SqlParam::from(exe_path.trim()),
                    SqlParam::from(args.trim()),
                    SqlParam::Int(sort_order),
                    SqlParam::from(enabled),
                ],
            )?;
        }
        Ok(())
    }

    pub fn delete_app_catalog_entry(&self, id: i64) -> AppResult<()> {
        let conn = self.inner.lock();
        conn.execute("DELETE FROM app_catalog WHERE id = ?1", &[SqlParam::Int(id)])?;
        Ok(())
    }

    // --- Cafe-Wide Blocked Apps Blacklist (v1.8.0, stored in `settings` with zero schema migration) ---
    pub fn list_blocked_apps(&self) -> Vec<String> {
        let csv = self.get_setting("blocked_apps_csv", "");
        crate::security::watchdog::parse_blocked_apps_csv(&csv)
    }

    pub fn save_blocked_apps(&self, list: &[String]) -> AppResult<()> {
        let csv = list.join(",");
        self.set_setting("blocked_apps_csv", &csv)
    }

    pub fn add_blocked_app(&self, raw_exe: &str) -> AppResult<Vec<String>> {
        let norm = crate::security::watchdog::normalize_blocked_exe_name(raw_exe)
            .ok_or_else(|| AppError::Billing("Invalid or protected system executable name".into()))?;
        let mut list = self.list_blocked_apps();
        if !list.iter().any(|x| x.eq_ignore_ascii_case(&norm)) {
            list.push(norm.clone());
            self.save_blocked_apps(&list)?;
            let _ = self.log_audit(
                None,
                None,
                "APP_BLOCKED",
                &serde_json::json!({ "exe": norm }).to_string(),
            );
        }
        Ok(list)
    }

    pub fn remove_blocked_app(&self, exe: &str) -> AppResult<Vec<String>> {
        let mut list = self.list_blocked_apps();
        list.retain(|x| !x.eq_ignore_ascii_case(exe.trim()));
        self.save_blocked_apps(&list)?;
        Ok(list)
    }

    // --- Hardware Baseline (Anti-Theft Specs Snapshot per Terminal, stored in `settings`) ---
    pub fn load_hardware_baseline(&self, terminal_id: &str) -> Option<crate::net::protocol::ClientSystemSpecs> {
        let key = format!("hw_baseline_{terminal_id}");
        let raw = self.get_setting(&key, "");
        if raw.is_empty() {
            return None;
        }
        serde_json::from_str(&raw).ok()
    }

    pub fn save_hardware_baseline(
        &self,
        terminal_id: &str,
        specs: &crate::net::protocol::ClientSystemSpecs,
    ) -> AppResult<()> {
        let key = format!("hw_baseline_{terminal_id}");
        let json = serde_json::to_string(specs).map_err(|e| AppError::Db(e.to_string()))?;
        self.set_setting(&key, &json)
    }

    // --- Chat (#6) ---
    pub fn insert_chat(&self, terminal_id: &str, sender_role: &str, sender_name: &str, body: &str) -> AppResult<i64> {
        let conn = self.inner.lock();
        let read = if sender_role == "server" { 1 } else { 0 };
        conn.execute(
            "INSERT INTO chat_messages (terminal_id, sender_role, sender_name, body, read_by_server, created_utc_ms) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            &[
                SqlParam::from(terminal_id),
                SqlParam::from(sender_role),
                SqlParam::from(sender_name),
                SqlParam::from(body),
                SqlParam::Int(read),
                SqlParam::Int(now_utc_ms()),
            ],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn list_recent_chat(&self, terminal_id: Option<&str>, limit: usize) -> AppResult<Vec<ChatRecord>> {
        let conn = self.inner.lock();
        let (sql, params): (&str, Vec<SqlParam>) = if let Some(tid) = terminal_id {
            (
                "SELECT id, terminal_id, sender_role, sender_name, body, read_by_server, created_utc_ms \
                 FROM chat_messages WHERE terminal_id = ?1 ORDER BY created_utc_ms DESC LIMIT ?2",
                vec![SqlParam::from(tid), SqlParam::Int(limit as i64)],
            )
        } else {
            (
                "SELECT id, terminal_id, sender_role, sender_name, body, read_by_server, created_utc_ms \
                 FROM chat_messages ORDER BY created_utc_ms DESC LIMIT ?1",
                vec![SqlParam::Int(limit as i64)],
            )
        };
        let mut rows = conn.query_all(sql, &params, |r| ChatRecord {
            id: r.get_i64(0),
            terminal_id: r.get_string(1),
            sender_role: r.get_string(2),
            sender_name: r.get_string(3),
            body: r.get_string(4),
            read_by_server: r.get_bool(5),
            created_utc_ms: r.get_i64(6),
        })?;
        rows.reverse();
        Ok(rows)
    }

    pub fn unread_chat_count(&self) -> i64 {
        let conn = self.inner.lock();
        conn.query_opt("SELECT COUNT(*) FROM chat_messages WHERE read_by_server = 0", &[], |r| r.get_i64(0))
            .ok()
            .flatten()
            .unwrap_or(0)
    }

    pub fn mark_chat_read(&self) -> AppResult<()> {
        let conn = self.inner.lock();
        conn.execute("UPDATE chat_messages SET read_by_server = 1 WHERE read_by_server = 0", &[])?;
        Ok(())
    }

    // --- Audit Logs ---
    pub fn log_audit(&self, actor_user_id: Option<i64>, terminal_id: Option<&str>, event_type: &str, details_json: &str) -> AppResult<()> {
        let conn = self.inner.lock();
        conn.execute(
            "INSERT INTO audit_logs (actor_user_id, terminal_id, event_type, details_json, created_utc_ms) \
             VALUES (?1, ?2, ?3, ?4, ?5)",
            &[
                SqlParam::from(actor_user_id),
                SqlParam::from(terminal_id),
                SqlParam::from(event_type),
                SqlParam::from(details_json),
                SqlParam::Int(now_utc_ms()),
            ],
        )?;
        Ok(())
    }

    #[allow(dead_code)]
    pub fn list_audit_logs(&self, limit: usize) -> AppResult<Vec<AuditRecord>> {
        let conn = self.inner.lock();
        conn.query_all(
            "SELECT id, terminal_id, event_type, details_json, created_utc_ms FROM audit_logs ORDER BY created_utc_ms DESC LIMIT ?1",
            &[SqlParam::Int(limit as i64)],
            |r| AuditRecord {
                id: r.get_i64(0),
                terminal_id: r.get_opt_string(1),
                event_type: r.get_string(2),
                details_json: r.get_string(3),
                created_utc_ms: r.get_i64(4),
            },
        )
    }
}

fn get_open_shift_id_locked(c: &crate::db::sqlite::SqliteConn) -> Option<i64> {
    c.query_opt(
        "SELECT id FROM shifts WHERE status = 'open' ORDER BY opened_utc_ms DESC LIMIT 1",
        &[],
        |r| r.get_i64(0),
    )
    .ok()
    .flatten()
}

fn map_session(r: &crate::db::sqlite::RowData) -> SessionRecord {
    SessionRecord {
        id: r.get_string(0),
        terminal_id: r.get_string(1),
        user_id: r.get_opt_i64(2),
        tariff_id: r.get_opt_i64(3),
        promo_id: r.get_opt_i64(4),
        mode: r.get_string(5),
        state: r.get_string(6),
        rate_seconds_per_peso: r.get_i64(7),
        allocated_seconds: r.get_i64(8),
        elapsed_seconds: r.get_i64(9),
        billed_centavos: r.get_i64(10),
        display_label: r.get_string(11),
        started_utc_ms: r.get_i64(12),
        paused_utc_ms: r.get_opt_i64(13),
        ended_utc_ms: r.get_opt_i64(14),
        last_tick_utc_ms: r.get_i64(15),
    }
}

fn map_shift(r: &crate::db::sqlite::RowData) -> ShiftRecord {
    ShiftRecord {
        id: r.get_i64(0),
        cashier_user_id: r.get_opt_i64(1),
        cashier_name: r.get_string(2),
        opening_float_centavos: r.get_i64(3),
        expected_cash_centavos: r.get_i64(4),
        counted_cash_centavos: r.get_opt_i64(5),
        status: r.get_string(6),
        note: r.get_string(7),
        opened_utc_ms: r.get_i64(8),
        closed_utc_ms: r.get_opt_i64(9),
    }
}
