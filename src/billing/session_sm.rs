use crate::billing::{
    member_accrued_deduction_centavos, open_time_session_billable_centavos,
};
use crate::config::now_utc_ms;
use crate::net::protocol::{
    AppCatalogEntry, ClientNetworkConfig, ClientSystemSpecs, RemoteProcessInfo,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StationState {
    Offline,
    PendingApproval,
    Idle,
    ActivePrepaid,
    ActiveOpenTime,
    ActiveMember,
    Paused,
    CheckoutPending,
    Maintenance,
}

impl StationState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Offline => "OFFLINE",
            Self::PendingApproval => "PENDING",
            Self::Idle => "IDLE",
            Self::ActivePrepaid => "PREPAID",
            Self::ActiveOpenTime => "OPEN TIME",
            Self::ActiveMember => "MEMBER",
            Self::Paused => "PAUSED",
            Self::CheckoutPending => "CHECKOUT",
            Self::Maintenance => "MAINT",
        }
    }

    pub fn glyph(self) -> &'static str {
        match self {
            Self::Offline => "×",
            Self::PendingApproval => "?",
            Self::Idle => "●",
            Self::ActivePrepaid => "▶",
            Self::ActiveOpenTime => "◆",
            Self::ActiveMember => "★",
            Self::Paused => "❚❚",
            Self::CheckoutPending => "₱",
            Self::Maintenance => "▲",
        }
    }

    pub fn is_active(self) -> bool {
        matches!(self, Self::ActivePrepaid | Self::ActiveOpenTime | Self::ActiveMember)
    }

    #[allow(dead_code)]
    pub fn is_occupied(self) -> bool {
        matches!(
            self,
            Self::ActivePrepaid
                | Self::ActiveOpenTime
                | Self::ActiveMember
                | Self::Paused
                | Self::CheckoutPending
        )
    }
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct ActiveSessionView {
    pub id: String,
    pub mode: String, // prepaid | open_time | member
    pub user_id: Option<i64>,
    pub tariff_id: Option<i64>,
    pub rate_seconds_per_peso: i64,
    pub min_open_pesos: i64,
    pub allocated_seconds: i64,
    pub elapsed_seconds: i64,
    pub billed_centavos: i64,
    pub display_label: String,
    pub started_utc_ms: i64,
    pub paused: bool,
    pub warned_5m: bool,
    pub warned_1m: bool,
    pub recovered_from_crash: bool,
}

impl ActiveSessionView {
    pub fn remaining_seconds(&self) -> i64 {
        (self.allocated_seconds - self.elapsed_seconds).max(0)
    }

    pub fn current_due_centavos(&self) -> i64 {
        match self.mode.as_str() {
            "open_time" => open_time_session_billable_centavos(
                self.elapsed_seconds,
                self.rate_seconds_per_peso,
                self.min_open_pesos,
            ),
            "member" => member_accrued_deduction_centavos(
                self.elapsed_seconds,
                self.rate_seconds_per_peso,
            ),
            _ => self.billed_centavos,
        }
    }
}

#[derive(Debug, Clone)]
pub struct StationRuntime {
    pub id: String,
    pub display_name: String,
    pub mac_address: String,
    pub last_ip: String,
    pub os_build: i64,
    pub approved: bool,
    pub connected: bool,
    pub in_maintenance: bool,
    pub last_seen_utc_ms: i64,
    pub idle_since_utc_ms: i64,
    pub ram_mb: u32,
    pub unread_chat: i64,
    pub client_version: String,
    pub client_build_id: String,
    pub update_status: Option<String>,
    pub update_target_version: Option<String>,
    pub update_target_build_id: Option<String>,
    pub update_started_mono_ms: Option<u64>,
    pub update_failed: bool,
    pub session: Option<ActiveSessionView>,
    pub idle_shutdown_sent: bool,
    pub net_config: Option<ClientNetworkConfig>,
    pub discovered_apps: Vec<AppCatalogEntry>,
    pub system_specs: Option<ClientSystemSpecs>,
    pub hardware_tamper_alert: Option<String>,
    pub process_list: Vec<RemoteProcessInfo>,
    pub process_list_utc_ms: i64,
}

impl StationRuntime {
    pub fn state(&self) -> StationState {
        if !self.approved {
            return StationState::PendingApproval;
        }
        if self.in_maintenance && self.connected {
            return StationState::Maintenance;
        }
        if let Some(s) = &self.session {
            if s.paused {
                return StationState::Paused;
            }
            if !self.connected {
                return StationState::Offline;
            }
            return match s.mode.as_str() {
                "open_time" => StationState::ActiveOpenTime,
                "member" => StationState::ActiveMember,
                _ => StationState::ActivePrepaid,
            };
        }
        if !self.connected {
            return StationState::Offline;
        }
        StationState::Idle
    }

    pub fn mark_idle_now(&mut self) {
        self.session = None;
        self.idle_since_utc_ms = now_utc_ms();
        self.idle_shutdown_sent = false;
    }
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum TickEvent {
    Warn5Min { terminal_id: String, session_id: String },
    Warn1Min { terminal_id: String, session_id: String },
    Expired { terminal_id: String, session_id: String, mode: String, user_id: Option<i64>, elapsed_s: i64, rate_s: i64 },
}

/// Advances one station by 1 second, returning any warning or expiry events.
pub fn tick_station_one_second(st: &mut StationRuntime) -> Vec<TickEvent> {
    let mut events = Vec::new();
    let Some(s) = st.session.as_mut() else {
        return events;
    };
    if s.paused || !st.connected {
        return events;
    }
    s.elapsed_seconds += 1;

    if s.mode == "prepaid" || s.mode == "member" {
        let rem = s.remaining_seconds();
        if rem <= 300 && rem > 60 && !s.warned_5m {
            s.warned_5m = true;
            events.push(TickEvent::Warn5Min {
                terminal_id: st.id.clone(),
                session_id: s.id.clone(),
            });
        }
        if rem <= 60 && rem > 0 && !s.warned_1m {
            s.warned_1m = true;
            events.push(TickEvent::Warn1Min {
                terminal_id: st.id.clone(),
                session_id: s.id.clone(),
            });
        }
        if rem <= 0 {
            events.push(TickEvent::Expired {
                terminal_id: st.id.clone(),
                session_id: s.id.clone(),
                mode: s.mode.clone(),
                user_id: s.user_id,
                elapsed_s: s.elapsed_seconds,
                rate_s: s.rate_seconds_per_peso,
            });
        }
    }
    events
}
