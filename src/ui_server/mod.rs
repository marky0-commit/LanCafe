#[cfg(feature = "setup")]
pub mod setup_wizard;
pub mod theme;
#[cfg(feature = "server")]
pub mod views_grid;
#[cfg(feature = "server")]
pub mod views_inspector;
#[cfg(feature = "server")]
pub mod views_modals;

#[cfg(feature = "server")]
use crate::billing::session_sm::StationState;
#[cfg(feature = "server")]
use crate::config::{detect_local_ipv4, format_pesos, monotonic_ms, SERVER_WINDOW_TITLE, APP_VERSION};
use crate::config::{AppConfig, DataPaths};
#[cfg(feature = "server")]
use crate::db::repo::GlobalPolicies;
#[cfg(feature = "server")]
use crate::db::Database;
#[cfg(feature = "server")]
use crate::net::protocol::ClientNetworkConfig;
#[cfg(feature = "server")]
use crate::net::server::{LanServer, PendingCheckout, StreamTargetSpec};
#[cfg(feature = "setup")]
use crate::security::LockExecutionMode;
#[cfg(feature = "setup")]
use crate::ui_server::setup_wizard::{SetupWizardApp, UninstallDialogApp, WizardOutcome};
use crate::ui_server::theme::install_windows_system_fonts;
#[cfg(feature = "server")]
use crate::ui_server::theme::{apply_text_size, apply_theme, Palette, UiTextSize, UiTheme};
use egui::Context;
#[cfg(feature = "server")]
use egui::{Align, Key, Layout, Rect, RichText, ScrollArea, TextWrapMode, UiBuilder};
#[cfg(feature = "server")]
use std::collections::{HashMap, HashSet};
#[cfg(feature = "server")]
use std::time::Duration;

#[cfg(feature = "server")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerTab {
    Stations,
    Members,
    Vouchers,
    Rates,
    AppsCatalog,
    Shift,
    Reports,
    Settings,
}

#[cfg(feature = "server")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StationViewMode {
    Cards,
    Table,
    LiveScreens,
}

#[cfg(feature = "server")]
#[derive(Debug, Clone)]
pub struct PrepaidRefundPrompt {
    pub terminal_id: String,
    pub display_name: String,
    pub remaining_seconds: i64,
    pub unused_face_pesos: i64,
    pub paid_pesos: i64,
    pub policy_percent: i64,
    pub max_refund_pesos: i64,
    pub refund_pesos: i64,
}

#[cfg(feature = "server")]
pub fn play_server_alert_chime() {
    if std::env::var("LANCAFE_DEV_SAFE").map(|v| v == "1").unwrap_or(false) {
        return;
    }
    unsafe {
        use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
        const MB_ICONEXCLAMATION: u32 = 0x00000030;
        let _ = MessageBeep(MB_ICONEXCLAMATION);
    }
}

#[cfg(feature = "server")]
pub struct ServerConsoleApp {
    pub server: LanServer,
    pub theme: UiTheme,
    pub text_size: UiTextSize,
    pub active_tab: ServerTab,
    pub selected_terminal_id: Option<String>,
    pub selected_terminal_ids: HashSet<String>,
    pub multi_select_mode: bool,
    pub selected_tariff_id: Option<i64>,
    pub inspector_mode: u8, // 0 = Prepaid, 1 = Open Time, 2 = Member
    pub selected_member_id: Option<i64>,
    pub drag_source_terminal_id: Option<String>,
    pub drop_action_popup: Option<(String, String)>, // (from_tid, to_tid)
    pub prepaid_refund_modal: Option<PrepaidRefundPrompt>,
    pub log_panel_expanded: bool,
    pub last_seen_unpaid_alert_seq: u64,
    pub time_add_mode: bool, // true = + Add (green), false = - Subtract (red/amber)
    pub free_comp_mode: bool, // Feature C: Free bonus/comp time (₱0 cash, preserves Shift Z-Reading)
    pub quick_minutes: i64,
    pub quick_pesos: i64,
    pub view_mode: StationViewMode,
    pub focus_live_station_id: Option<String>,
    pub live_textures: HashMap<String, (u64, egui::TextureHandle)>,
    pub last_stream_renew_mono_ms: u64,
    pub station_filter: String,
    pub search_query: String,
    pub bottom_chat_tab: bool,
    pub chat_reply_text: String,
    pub active_checkout: Option<PendingCheckout>,
    pub tendered_pesos: i64,
    pub show_transfer_modal: bool,
    pub transfer_source_id: Option<String>,
    pub show_share_time_modal: bool,
    pub share_source_id: Option<String>,
    pub share_target_id: Option<String>,
    pub share_pesos: i64,
    pub share_lock_source: bool,
    pub show_net_cfg_modal: bool,
    pub net_cfg_terminal_id: Option<String>,
    pub net_cfg_draft: ClientNetworkConfig,
    pub net_cfg_loaded_from_client: bool,
    pub show_bulk_dns_modal: bool,
    pub bulk_dns_dhcp: bool,
    pub bulk_dns_primary: String,
    pub bulk_dns_secondary: String,
    pub toast_info: Option<String>,
    pub toast_error: Option<String>,
    pub local_ip: String,
    // Tab drafts
    pub new_member_user: String,
    pub new_member_pass: String,
    pub new_member_initial_pesos: i64,
    pub member_topup_pesos: i64,
    pub member_add_mode: bool,
    pub voucher_batch_count: i64,
    pub voucher_minutes: i64,
    pub voucher_price_pesos: i64,
    pub vouchers_subtab: u8,
    pub promo_code_input: String,
    pub promo_reward_is_pesos: bool,
    pub promo_reward_amount: i64,
    pub promo_members_only: bool,
    pub promo_max_total: i64,
    pub promo_max_per_member: i64,
    pub promo_expiry_days: i64,
    pub edit_rate_seconds: i64,
    pub edit_min_open_pesos: i64,
    pub new_promo_name: String,
    pub new_promo_minutes: i64,
    pub new_promo_pesos: i64,
    pub new_app_name: String,
    pub new_app_cat: String,
    pub new_app_path: String,
    pub apps_subtab: u8, // 0=Catalog & Web, 1=Installed Inventory, 2=Blocked Apps
    pub new_blocked_exe: String,
    pub apps_inventory_search: String,
    pub task_mgr_terminal_id: Option<String>,
    pub task_mgr_user_apps_only: bool,
    pub task_mgr_search: String,
    pub task_mgr_last_poll_mono_ms: u64,
    pub pc_specs_terminal_id: Option<String>,
    pub shift_float_pesos: i64,
    pub shift_counted_pesos: i64,
    pub settings_draft: GlobalPolicies,
    pub rename_station_for_id: Option<String>,
    pub rename_station_draft: String,
    pub show_rename_modal: bool,
    pub confirm_end_station: Option<(String, String, String)>, // (terminal_id, display_name, mode)
    pub report_period: u8, // 0=Today, 1=Yesterday, 2=7d, 3=30d, 4=ThisMonth, 5=AllTime
    pub report_subtab: u8, // 0=Daily, 1=Transactions, 2=ByStation, 3=ShiftHistory
    pub report_selected_day: Option<String>,
    pub report_tx_filter: String,
    pub report_search: String,
    pub settings_section: u8, // 0=General, 1=Restrictions, 2=HubTimer, 3=Power, 4=Updater
    pub last_header_left_rect: Rect,
    pub last_header_right_rect: Rect,
    pub show_close_confirm_modal: bool,
    pub allow_close_confirmed: bool,
}

#[cfg(feature = "server")]
impl ServerConsoleApp {
    pub fn new(server: LanServer) -> Self {
        let (theme_key, text_size_key, log_expanded, pol, def_tariff_id) = {
            let st = server.state.lock();
            (
                st.db.get_setting("ui_theme", "slate_dark"),
                st.db.get_setting("ui_text_size", "normal"),
                st.db.get_setting("ui_log_panel_expanded", "0") == "1",
                st.db.load_global_policies(),
                st.db.default_tariff().ok().map(|t| t.id),
            )
        };
        Self {
            server,
            theme: UiTheme::from_key(&theme_key),
            text_size: UiTextSize::from_key(&text_size_key),
            active_tab: ServerTab::Stations,
            selected_terminal_id: None,
            selected_terminal_ids: HashSet::new(),
            multi_select_mode: false,
            selected_tariff_id: def_tariff_id,
            inspector_mode: 0,
            selected_member_id: None,
            drag_source_terminal_id: None,
            drop_action_popup: None,
            prepaid_refund_modal: None,
            log_panel_expanded: log_expanded,
            last_seen_unpaid_alert_seq: 0,
            time_add_mode: true,
            free_comp_mode: false,
            quick_minutes: 60,
            quick_pesos: 10,
            view_mode: StationViewMode::Cards,
            focus_live_station_id: None,
            live_textures: HashMap::new(),
            last_stream_renew_mono_ms: 0,
            station_filter: "All".to_string(),
            search_query: String::new(),
            bottom_chat_tab: false,
            chat_reply_text: String::new(),
            active_checkout: None,
            tendered_pesos: 0,
            show_transfer_modal: false,
            transfer_source_id: None,
            show_share_time_modal: false,
            share_source_id: None,
            share_target_id: None,
            share_pesos: 1,
            share_lock_source: false,
            show_net_cfg_modal: false,
            net_cfg_terminal_id: None,
            net_cfg_draft: ClientNetworkConfig::default(),
            net_cfg_loaded_from_client: false,
            show_bulk_dns_modal: false,
            bulk_dns_dhcp: false,
            bulk_dns_primary: "1.1.1.1".to_string(),
            bulk_dns_secondary: "8.8.8.8".to_string(),
            toast_info: None,
            toast_error: None,
            local_ip: detect_local_ipv4(),
            new_member_user: String::new(),
            new_member_pass: String::new(),
            new_member_initial_pesos: 0,
            member_topup_pesos: 20,
            member_add_mode: true,
            voucher_batch_count: 5,
            voucher_minutes: 60,
            voucher_price_pesos: 10,
            vouchers_subtab: 0,
            promo_code_input: String::new(),
            promo_reward_is_pesos: false,
            promo_reward_amount: 60,
            promo_members_only: true,
            promo_max_total: 50,
            promo_max_per_member: 1,
            promo_expiry_days: 0,
            edit_rate_seconds: 0,
            edit_min_open_pesos: 1,
            new_promo_name: String::new(),
            new_promo_minutes: 180,
            new_promo_pesos: 25,
            new_app_name: String::new(),
            new_app_cat: "Game".to_string(),
            new_app_path: String::new(),
            apps_subtab: 0,
            new_blocked_exe: String::new(),
            apps_inventory_search: String::new(),
            task_mgr_terminal_id: None,
            task_mgr_user_apps_only: true,
            task_mgr_search: String::new(),
            task_mgr_last_poll_mono_ms: 0,
            pc_specs_terminal_id: None,
            shift_float_pesos: 500,
            shift_counted_pesos: 500,
            settings_draft: pol,
            rename_station_for_id: None,
            rename_station_draft: String::new(),
            show_rename_modal: false,
            confirm_end_station: None,
            report_period: 2, // Default: Last 7 Days for immediate daily trend visibility
            report_subtab: 0, // Default: Daily Breakdown
            report_selected_day: None,
            report_tx_filter: "All".to_string(),
            report_search: String::new(),
            settings_section: 0,
            last_header_left_rect: Rect::NOTHING,
            last_header_right_rect: Rect::NOTHING,
            show_close_confirm_modal: false,
            allow_close_confirmed: false,
        }
    }

    pub fn set_text_size(&mut self, ctx: &Context, size: UiTextSize) {
        self.text_size = size;
        apply_text_size(ctx, size);
        let _ = self
            .server
            .state
            .lock()
            .db
            .set_setting("ui_text_size", size.key());
    }

    pub fn set_log_panel_expanded(&mut self, expanded: bool) {
        self.log_panel_expanded = expanded;
        let _ = self
            .server
            .state
            .lock()
            .db
            .set_setting("ui_log_panel_expanded", if expanded { "1" } else { "0" });
    }

    /// Unified End Session entry point (used by Left Inspector button, Double-Click, & Right-Click):
    /// - Open Time -> stops immediately and opens Checkout modal.
    /// - Member -> opens 1-click confirmation modal (unused balance saves back to wallet).
    /// - Guest Prepaid -> if policy refund >= ₱1, opens the `End & Refund` modal; if ₱0 (e.g. < 12m left
    ///   or Free Comp / Voucher / Promo / 0% policy), ends immediately with zero popup!
    pub fn request_end_station_session(&mut self, st: &crate::billing::session_sm::StationRuntime) {
        let Some(ref sess) = st.session else {
            return;
        };
        self.selected_terminal_id = Some(st.id.clone());
        if sess.mode == "open_time" {
            match self
                .server
                .stop_session(&st.id, crate::net::protocol::StopReason::CashierStop)
            {
                Ok(Some(pc)) => {
                    self.tendered_pesos = pc.amount_centavos / 100;
                    self.active_checkout = Some(pc);
                }
                Ok(None) => {}
                Err(e) => self.toast_error = Some(e.to_string()),
            }
        } else if sess.mode == "member" {
            self.confirm_end_station = Some((
                st.id.clone(),
                st.display_name.clone(),
                sess.mode.clone(),
            ));
        } else {
            // Guest Prepaid: conditional fair refund check
            let refund_pct = self
                .server
                .state
                .lock()
                .db
                .load_global_policies()
                .prepaid_refund_percent;
            let rem_s = sess.remaining_seconds();
            let max_p = crate::billing::prepaid_max_refund_pesos(
                rem_s,
                sess.rate_seconds_per_peso,
                sess.billed_centavos,
                refund_pct,
            );
            if max_p >= 1 {
                let unused_face_p = if sess.rate_seconds_per_peso > 0 {
                    rem_s / sess.rate_seconds_per_peso
                } else {
                    0
                };
                self.prepaid_refund_modal = Some(PrepaidRefundPrompt {
                    terminal_id: st.id.clone(),
                    display_name: st.display_name.clone(),
                    remaining_seconds: rem_s,
                    unused_face_pesos: unused_face_p,
                    paid_pesos: sess.billed_centavos / 100,
                    policy_percent: refund_pct,
                    max_refund_pesos: max_p,
                    refund_pesos: max_p,
                });
            } else {
                match self
                    .server
                    .stop_session(&st.id, crate::net::protocol::StopReason::CashierStop)
                {
                    Ok(_) => {
                        self.toast_info = Some(format!(
                            "{}: Session ended (no refund).",
                            st.display_name
                        ));
                    }
                    Err(e) => self.toast_error = Some(e.to_string()),
                }
            }
        }
    }

    pub fn sync_live_stream_subscriptions(&mut self, ctx: &Context) {
        let mut desired: HashMap<String, StreamTargetSpec> = HashMap::new();
        let connected_ids: Vec<String> = {
            let st = self.server.state.lock();
            st.stations
                .values()
                .filter(|r| r.connected)
                .map(|r| r.id.clone())
                .collect()
        };

        if let Some(ref fid) = self.focus_live_station_id {
            if connected_ids.iter().any(|id| id == fid) {
                desired.insert(
                    fid.clone(),
                    StreamTargetSpec {
                        max_width: 1280,
                        max_height: 720,
                        fps_x10: 45, // 4.5 FPS sharp focus view
                        jpeg_quality: 62,
                    },
                );
            }
        } else if self.active_tab == ServerTab::Stations
            && self.view_mode == StationViewMode::LiveScreens
        {
            for id in &connected_ids {
                desired.insert(
                    id.clone(),
                    StreamTargetSpec {
                        max_width: 480,
                        max_height: 270,
                        fps_x10: 15, // 1.5 FPS multi-PC thumbnails
                        jpeg_quality: 58,
                    },
                );
            }
        }

        let now_m = monotonic_ms();
        let renew = now_m.saturating_sub(self.last_stream_renew_mono_ms) >= 1500;
        if renew && !desired.is_empty() {
            self.last_stream_renew_mono_ms = now_m;
        }
        self.server.update_live_streams(&desired, renew);

        if desired.is_empty() {
            if !self.live_textures.is_empty() {
                self.live_textures.clear();
            }
        } else {
            self.live_textures.retain(|k, _| desired.contains_key(k));
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }

    pub fn get_or_update_live_texture(
        &mut self,
        ctx: &Context,
        tid: &str,
    ) -> Option<(egui::TextureId, u16, u16, i64)> {
        let entry = {
            let st = self.server.state.lock();
            st.live_frames.get(tid).cloned()
        }?;

        let needs_decode = self
            .live_textures
            .get(tid)
            .map(|(seq, _)| *seq != entry.seq)
            .unwrap_or(true);

        if needs_decode {
            let img = image::load_from_memory_with_format(
                &entry.jpeg_bytes,
                image::ImageFormat::Jpeg,
            )
            .ok()?
            .to_rgba8();
            let size = [img.width() as usize, img.height() as usize];
            let color_img = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
            if let Some((seq, handle)) = self.live_textures.get_mut(tid) {
                handle.set(color_img, egui::TextureOptions::LINEAR);
                *seq = entry.seq;
            } else {
                let handle = ctx.load_texture(
                    format!("live_screen_{tid}"),
                    color_img,
                    egui::TextureOptions::LINEAR,
                );
                self.live_textures.insert(tid.to_string(), (entry.seq, handle));
            }
        }

        let handle = &self.live_textures.get(tid)?.1;
        Some((handle.id(), entry.width, entry.height, entry.captured_utc_ms))
    }

    fn render_right_controls(&mut self, right_ui: &mut egui::Ui, p: Palette) {
        right_ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
        right_ui.style_mut().wrap_mode = Some(TextWrapMode::Extend);

        // 1. Authoritative Digital Clock (atomic allocation so right_to_left never wraps)
        let now = chrono::Local::now();
        let (clk_rect, clk_resp) =
            right_ui.allocate_exact_size(egui::vec2(96.0, 32.0), egui::Sense::hover());
        let clk_painter = right_ui.painter().with_clip_rect(clk_rect);
        clk_painter.text(
            egui::pos2(clk_rect.max.x, clk_rect.min.y + 1.0),
            egui::Align2::RIGHT_TOP,
            now.format("%H:%M:%S").to_string(),
            egui::FontId::monospace(14.5),
            p.text_primary,
        );
        clk_painter.text(
            egui::pos2(clk_rect.max.x, clk_rect.max.y - 1.0),
            egui::Align2::RIGHT_BOTTOM,
            now.format("%a %d %b").to_string(),
            egui::FontId::proportional(10.5),
            p.text_muted,
        );
        clk_resp.on_hover_text("Authoritative Server clock synced to all Clients");

        right_ui.separator();

        // 2. Theme Selector Dropdown
        let prev_theme = self.theme;
        let combo = egui::ComboBox::from_id_salt("header_theme_selector")
            .selected_text(self.theme.label())
            .width(124.0)
            .show_ui(right_ui, |ui| {
                for t in [UiTheme::SlateDark, UiTheme::CleanLight, UiTheme::HighContrast] {
                    ui.selectable_value(&mut self.theme, t, t.label());
                }
            });
        combo
            .response
            .on_hover_text("Select color theme: Slate Dark, Clean Light, or High-Contrast (Text Size is in Settings)");
        if self.theme != prev_theme {
            let _ = self
                .server
                .state
                .lock()
                .db
                .set_setting("ui_theme", self.theme.key());
        }
    }

    pub fn render_ui(&mut self, ctx: &Context) {
        ctx.style_mut(|s| s.interaction.tooltip_delay = 0.12);

        apply_theme(ctx, self.theme);
        apply_text_size(ctx, self.text_size);
        self.sync_live_stream_subscriptions(ctx);
        // On-demand Remote Task Manager polling (2.5s interval ONLY while modal is open — 0% idle overhead!)
        if let Some(ref tm_tid) = self.task_mgr_terminal_id {
            let now_m = monotonic_ms();
            if now_m.saturating_sub(self.task_mgr_last_poll_mono_ms) >= 2500 {
                self.task_mgr_last_poll_mono_ms = now_m;
                self.server.request_process_list(tm_tid);
            }
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        let p = self.theme.palette();

        // Auto-pop Big Checkout Alert + chime whenever a Client ends Open Time (online or offline-reconciled!)
        {
            let (alert_seq, latest_pc) = {
                let st = self.server.state.lock();
                (st.unpaid_alert_seq, st.pending_checkouts.last().cloned())
            };
            if alert_seq != self.last_seen_unpaid_alert_seq {
                self.last_seen_unpaid_alert_seq = alert_seq;
                if let Some(pc) = latest_pc {
                    play_server_alert_chime();
                    if self.active_checkout.is_none() {
                        self.tendered_pesos = pc.amount_centavos / 100;
                        self.active_checkout = Some(pc);
                    }
                }
            }
        }

        // Zone 1: Partitioned Zero-Overlap Flex Top Navigation Bar
        egui::TopBottomPanel::top("top_ribbon")
            .frame(
                egui::Frame::none()
                    .fill(p.bg_panel)
                    .stroke(egui::Stroke::new(1.0_f32, p.border))
                    .inner_margin(egui::Margin::symmetric(12.0, 8.0)),
            )
            .show(ctx, |ui| {
                let tabs = [
                    (ServerTab::Stations, "Stations", "View and control all LAN client PCs"),
                    (ServerTab::Members, "Members", "Create member accounts and add/deduct wallet balance"),
                    (ServerTab::Vouchers, "Vouchers", "Generate and manage 6-character prepaid codes"),
                    (ServerTab::Rates, "Rates & Promos", "Configure pricing per peso and fixed promo bundles"),
                    (ServerTab::AppsCatalog, "Apps", "Manage games & apps pushed to the Client launcher"),
                    (ServerTab::Shift, "Shift", "Open/close cashier shifts and view live Z-Reading breakdown"),
                    (ServerTab::Reports, "Reports", "View ledger transactions and export CSV reports"),
                    (ServerTab::Settings, "Settings", "Live toggleable Client OS restrictions, Text Size, and cafe defaults"),
                ];

                let total_w = ui.available_width().max(320.0);
                let single_row = total_w >= 1020.0;

                if single_row {
                    let (row_rect, _) =
                        ui.allocate_exact_size(egui::vec2(total_w, 34.0), egui::Sense::hover());

                    let mut right_ui = ui.new_child(
                        UiBuilder::new()
                            .max_rect(row_rect)
                            .layout(Layout::right_to_left(Align::Center)),
                    );
                    self.render_right_controls(&mut right_ui, p);
                    let right_used = right_ui.min_rect();

                    let left_max_x = (right_used.min.x - 16.0).max(row_rect.min.x + 120.0);
                    let left_rect = Rect::from_min_max(
                        row_rect.min,
                        egui::pos2(left_max_x, row_rect.max.y),
                    );
                    let mut left_ui = ui.new_child(
                        UiBuilder::new()
                            .max_rect(left_rect)
                            .layout(Layout::left_to_right(Align::Center)),
                    );
                    left_ui.set_clip_rect(left_rect);
                    left_ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
                    left_ui.style_mut().wrap_mode = Some(TextWrapMode::Extend);

                    left_ui
                        .label(RichText::new("LanCafe").size(18.0).strong().color(p.accent))
                        .on_hover_text(format!("LanCafe v{APP_VERSION} Server Console"));
                    left_ui.separator();

                    ScrollArea::horizontal()
                        .id_salt("nav_tabs_scroll")
                        .scroll_bar_visibility(
                            egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                        )
                        .show(&mut left_ui, |ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
                            ui.style_mut().wrap_mode = Some(TextWrapMode::Extend);
                            for (tab, label, tip) in tabs {
                                if ui
                                    .selectable_label(self.active_tab == tab, label)
                                    .on_hover_text(tip)
                                    .clicked()
                                {
                                    self.active_tab = tab;
                                }
                            }
                        });

                    self.last_header_left_rect = left_ui.min_rect().intersect(left_rect);
                    self.last_header_right_rect = right_used;
                } else {
                    // Two-row responsive header for narrow windows
                    let (row_rect, _) =
                        ui.allocate_exact_size(egui::vec2(total_w, 32.0), egui::Sense::hover());

                    let mut right_ui = ui.new_child(
                        UiBuilder::new()
                            .max_rect(row_rect)
                            .layout(Layout::right_to_left(Align::Center)),
                    );
                    self.render_right_controls(&mut right_ui, p);
                    let right_used = right_ui.min_rect();

                    let left_max_x = (right_used.min.x - 12.0).max(row_rect.min.x + 80.0);
                    let left_rect = Rect::from_min_max(
                        row_rect.min,
                        egui::pos2(left_max_x, row_rect.max.y),
                    );
                    let mut left_ui = ui.new_child(
                        UiBuilder::new()
                            .max_rect(left_rect)
                            .layout(Layout::left_to_right(Align::Center)),
                    );
                    left_ui.set_clip_rect(left_rect);
                    left_ui.style_mut().wrap_mode = Some(TextWrapMode::Extend);
                    left_ui
                        .label(RichText::new("LanCafe").size(18.0).strong().color(p.accent))
                        .on_hover_text(format!("LanCafe v{APP_VERSION} Server Console"));

                    self.last_header_left_rect = left_ui.min_rect().intersect(left_rect);
                    self.last_header_right_rect = right_used;

                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                        ui.style_mut().wrap_mode = Some(TextWrapMode::Extend);
                        for (tab, label, tip) in tabs {
                            if ui
                                .selectable_label(self.active_tab == tab, label)
                                .on_hover_text(tip)
                                .clicked()
                            {
                                self.active_tab = tab;
                            }
                        }
                    });
                }
            });

        // Global Unpaid Open Time Alert Banner (visible across ALL 8 tabs so no checkout is ever missed!)
        let pending_list = self.server.state.lock().pending_checkouts.clone();
        if !pending_list.is_empty() {
            egui::TopBottomPanel::top("global_unpaid_banner")
                .resizable(false)
                .frame(
                    egui::Frame::none()
                        .fill(p.open_time.linear_multiply(0.24))
                        .stroke(egui::Stroke::new(1.5_f32, p.open_time))
                        .inner_margin(egui::Margin::symmetric(12.0, 6.0)),
                )
                .show(ctx, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let summary: String = pending_list
                            .iter()
                            .take(4)
                            .map(|pc| format!("{} ({})", pc.terminal_name, format_pesos(pc.amount_centavos)))
                            .collect::<Vec<_>>()
                            .join("  •  ");
                        let more = if pending_list.len() > 4 {
                            format!(" +{} more", pending_list.len() - 4)
                        } else {
                            String::new()
                        };
                        ui.label(
                            RichText::new(format!(
                                "▲ UNPAID OPEN TIME CHECKOUT ({}):  {summary}{more}",
                                pending_list.len()
                            ))
                            .strong()
                            .size(13.5)
                            .color(p.open_time),
                        );
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Collect Payment Now")
                                            .strong()
                                            .color(egui::Color32::BLACK),
                                    )
                                    .fill(p.open_time)
                                    .min_size(egui::vec2(150.0, 26.0)),
                                )
                                .on_hover_text("Open the payment & change calculator immediately")
                                .clicked()
                            {
                                if let Some(pc) = pending_list.first().cloned() {
                                    self.tendered_pesos = pc.amount_centavos / 100;
                                    self.active_checkout = Some(pc);
                                }
                            }
                        });
                    });
                });
        }

        // Zone 4b: Dynamic Auto-Wrapping Status Bar
        egui::TopBottomPanel::bottom("status_bar")
            .frame(
                egui::Frame::none()
                    .fill(p.bg_panel)
                    .stroke(egui::Stroke::new(1.0_f32, p.border))
                    .inner_margin(egui::Margin::symmetric(12.0, 5.0)),
            )
            .show(ctx, |ui| {
                let stations = self.server.list_stations_snapshot();
                let total = stations.len();
                let idle = stations.iter().filter(|s| s.state() == StationState::Idle).count();
                let active = stations.iter().filter(|s| s.state().is_active()).count();
                let offline = stations.iter().filter(|s| s.state() == StationState::Offline).count();
                let occ = if total == 0 { 0 } else { (active * 100) / total };
                let (cashier, today_sales) = {
                    let st = self.server.state.lock();
                    let z = st.db.compute_z_reading(None).unwrap_or_default();
                    (st.active_cashier_name.clone(), z.net_sales_centavos)
                };
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("Cashier: {cashier}")).on_hover_text("Active logged-in operator");
                    ui.separator();
                    ui.label(format!("Total: {total}  •  Idle: {idle}  •  Active: {active}  •  Offline: {offline}  •  {occ}%"))
                        .on_hover_text("Live station counts and current occupancy ratio");
                    ui.separator();
                    ui.label(RichText::new(format!("Today: {}", format_pesos(today_sales))).strong().color(p.prepaid))
                        .on_hover_text("Net collected revenue recorded today");
                    ui.separator();
                    ui.label(
                        RichText::new(format!("LAN {}:{} (UDP {})", self.local_ip, self.server.tcp_port, self.server.udp_port))
                            .color(p.text_muted),
                    )
                    .on_hover_text("Clients auto-discover this address over UDP or can enter IP:Port manually");
                    ui.separator();
                    ui.label(RichText::new(format!("v{APP_VERSION}")).monospace().strong().color(p.accent))
                        .on_hover_text("LanCafe Server version");
                });
            });

        // Zone 4a: Static Non-Resizable Collapsible Event Log & Client Chat (zero resize distortion!)
        let panel_h = if self.log_panel_expanded { 108.0 } else { 30.0 };
        egui::TopBottomPanel::bottom("log_panel")
            .resizable(false)
            .exact_height(panel_h)
            .frame(
                egui::Frame::none()
                    .fill(p.bg_panel)
                    .stroke(egui::Stroke::new(1.0_f32, p.border))
                    .inner_margin(egui::Margin::symmetric(10.0, 4.0)),
            )
            .show(ctx, |ui| {
                let unread = self.server.state.lock().db.unread_chat_count();
                ui.horizontal(|ui| {
                    let log_lbl = if self.log_panel_expanded { "▾ Event Log" } else { "▸ Event Log" };
                    if ui
                        .selectable_label(self.log_panel_expanded && !self.bottom_chat_tab, log_lbl)
                        .on_hover_text("Toggle live billing, connection, and security event log")
                        .clicked()
                    {
                        if !self.log_panel_expanded {
                            self.bottom_chat_tab = false;
                            self.set_log_panel_expanded(true);
                        } else if !self.bottom_chat_tab {
                            self.set_log_panel_expanded(false);
                        } else {
                            self.bottom_chat_tab = false;
                        }
                    }
                    let msg_lbl = if unread > 0 {
                        format!("Messages ({unread})")
                    } else {
                        "Messages".into()
                    };
                    let msg_text = if unread > 0 {
                        RichText::new(msg_lbl).strong().color(p.open_time)
                    } else {
                        RichText::new(msg_lbl)
                    };
                    if ui
                        .selectable_label(self.log_panel_expanded && self.bottom_chat_tab, msg_text)
                        .on_hover_text("Open two-way quick chat with the selected Client station")
                        .clicked()
                    {
                        if !self.log_panel_expanded {
                            self.bottom_chat_tab = true;
                            self.set_log_panel_expanded(true);
                            let _ = self.server.state.lock().db.mark_chat_read();
                        } else if self.bottom_chat_tab {
                            self.set_log_panel_expanded(false);
                        } else {
                            self.bottom_chat_tab = true;
                            let _ = self.server.state.lock().db.mark_chat_read();
                        }
                    }
                    if let Some(msg) = self.toast_info.clone() {
                        ui.separator();
                        ui.colored_label(p.prepaid, msg);
                        if ui.small_button("×").on_hover_text("Dismiss notification").clicked() {
                            self.toast_info = None;
                        }
                    }
                    if let Some(err) = self.toast_error.clone() {
                        ui.separator();
                        ui.colored_label(p.offline, err);
                        if ui.small_button("×").on_hover_text("Dismiss error").clicked() {
                            self.toast_error = None;
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let toggle_lbl = if self.log_panel_expanded { "▾ Hide" } else { "▸ Show" };
                        if ui
                            .small_button(toggle_lbl)
                            .on_hover_text(if self.log_panel_expanded {
                                "Collapse Event Log / Messages to a slim bar"
                            } else {
                                "Expand Event Log / Messages panel"
                            })
                            .clicked()
                        {
                            self.set_log_panel_expanded(!self.log_panel_expanded);
                        }
                    });
                });
                if self.log_panel_expanded {
                    ui.separator();
                    if !self.bottom_chat_tab {
                        let logs = self.server.state.lock().logs.clone();
                        ScrollArea::vertical().stick_to_bottom(true).show(ui, |ui| {
                            for entry in logs.iter().rev().take(60).rev() {
                                let ts = chrono::DateTime::from_timestamp_millis(entry.ts_utc_ms)
                                    .map(|d| d.with_timezone(&chrono::Local).format("%H:%M:%S").to_string())
                                    .unwrap_or_default();
                                let col = if entry.is_alert { p.open_time } else { p.text_muted };
                                ui.label(RichText::new(format!("{ts}  {}", entry.text)).monospace().size(11.5).color(col));
                            }
                        });
                    } else {
                        let chats = self
                            .server
                            .state
                            .lock()
                            .db
                            .list_recent_chat(self.selected_terminal_id.as_deref(), 40)
                            .unwrap_or_default();
                        ui.vertical(|ui| {
                            let chat_scroll_h = (ui.available_height() - 32.0).max(26.0);
                            ScrollArea::vertical().max_height(chat_scroll_h).stick_to_bottom(true).show(ui, |ui| {
                                for c in chats {
                                    let col = if c.sender_role == "client" { p.member } else { p.prepaid };
                                    ui.label(RichText::new(format!("{}: {}", c.sender_name, c.body)).color(col).size(12.0));
                                }
                            });
                            ui.horizontal(|ui| {
                                let target_label = self
                                    .selected_terminal_id
                                    .as_ref()
                                    .and_then(|id| self.server.state.lock().stations.get(id).map(|s| s.display_name.clone()))
                                    .unwrap_or_else(|| "Select PC".into());
                                ui.label(format!("To {target_label}:"));
                                let resp = ui.add(
                                    egui::TextEdit::singleline(&mut self.chat_reply_text)
                                        .hint_text("Type a message...")
                                        .desired_width((ui.available_width() - 80.0).max(80.0)),
                                );
                                let send = ui
                                    .button("Send")
                                    .on_hover_text("Send message to the selected station as a non-focus-stealing toast")
                                    .clicked()
                                    || (resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)));
                                if send {
                                    if let Some(tid) = self.selected_terminal_id.clone() {
                                        self.server.send_chat(&tid, &self.chat_reply_text);
                                        self.chat_reply_text.clear();
                                    }
                                }
                            });
                        });
                    }
                }
            });

        // Quick Server Hotkeys (only when no text input is focused)
        if !ctx.wants_keyboard_input() {
            if ctx.input(|i| i.key_pressed(Key::Escape)) {
                if self.drag_source_terminal_id.is_some() {
                    self.drag_source_terminal_id = None;
                } else if self.task_mgr_terminal_id.is_some() {
                    self.task_mgr_terminal_id = None;
                } else if self.pc_specs_terminal_id.is_some() {
                    self.pc_specs_terminal_id = None;
                } else if self.prepaid_refund_modal.is_some() {
                    self.prepaid_refund_modal = None;
                } else if self.drop_action_popup.is_some() {
                    self.drop_action_popup = None;
                } else if self.confirm_end_station.is_some() {
                    self.confirm_end_station = None;
                } else if self.show_rename_modal {
                    self.show_rename_modal = false;
                } else if self.focus_live_station_id.is_some() {
                    self.focus_live_station_id = None;
                } else if self.show_transfer_modal {
                    self.show_transfer_modal = false;
                } else if self.show_share_time_modal {
                    self.show_share_time_modal = false;
                } else if self.show_net_cfg_modal {
                    self.show_net_cfg_modal = false;
                } else if self.show_bulk_dns_modal {
                    self.show_bulk_dns_modal = false;
                } else if self.selected_terminal_ids.len() > 1 || self.multi_select_mode {
                    self.multi_select_mode = false;
                    self.selected_terminal_ids.clear();
                    if let Some(id) = self.selected_terminal_id.clone() {
                        self.selected_terminal_ids.insert(id);
                    }
                }
            } else if self.active_tab == ServerTab::Stations
                && self.active_checkout.is_none()
                && self.task_mgr_terminal_id.is_none()
                && self.pc_specs_terminal_id.is_none()
                && self.prepaid_refund_modal.is_none()
                && self.confirm_end_station.is_none()
                && self.drop_action_popup.is_none()
                && !self.show_rename_modal
                && !self.show_transfer_modal
                && !self.show_share_time_modal
                && !self.show_net_cfg_modal
                && !self.show_bulk_dns_modal
                && self.selected_terminal_ids.len() <= 1
                && ctx.input(|i| i.key_pressed(Key::Space))
            {
                if let Some(tid) = self.selected_terminal_id.clone() {
                    let _ = self.server.toggle_pause(&tid);
                }
            }
        }

        // Zone 2: Static Non-Resizable Zero-Scroll Left Station Inspector (no accidental drag distortion!)
        if self.active_tab == ServerTab::Stations {
            let screen_w = ctx.screen_rect().width().max(800.0);
            let static_w = (screen_w * 0.245).clamp(306.0, 352.0).round();
            egui::SidePanel::left("station_inspector")
                .resizable(false)
                .exact_width(static_w)
                .frame(
                    egui::Frame::none()
                        .fill(p.bg_panel)
                        .stroke(egui::Stroke::new(1.0_f32, p.border))
                        .inner_margin(egui::Margin::same(10.0)),
                )
                .show(ctx, |ui| {
                    views_inspector::render_left_inspector(self, ui);
                });
        }

        // Zone 3: Center Workspace (fills remaining flex space)
        egui::CentralPanel::default().show(ctx, |ui| match self.active_tab {
            ServerTab::Stations => views_grid::render_stations_workspace(self, ui),
            ServerTab::Members => views_modals::render_members_tab(self, ui),
            ServerTab::Vouchers => views_modals::render_vouchers_tab(self, ui),
            ServerTab::Rates => views_modals::render_rates_tab(self, ui),
            ServerTab::AppsCatalog => views_modals::render_apps_catalog_tab(self, ui),
            ServerTab::Shift => views_modals::render_shift_tab(self, ui),
            ServerTab::Reports => views_modals::render_reports_tab(self, ui),
            ServerTab::Settings => views_modals::render_settings_tab(self, ui),
        });

        views_modals::render_modals(self, ctx);
    }
}

#[cfg(feature = "server")]
impl eframe::App for ServerConsoleApp {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close_confirmed {
            let stations = self.server.list_stations_snapshot();
            let has_connected_or_active = stations
                .iter()
                .any(|s| s.connected || s.session.is_some());
            if has_connected_or_active {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.show_close_confirm_modal = true;
            }
        }
        ctx.request_repaint_after(Duration::from_secs(1));
        self.render_ui(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.server.stop();
    }
}

/// Launches the Windows Installer Wizard with Glow primary renderer and automatic Wgpu fallback.
#[cfg(feature = "setup")]
pub fn run_setup_wizard(
    paths: DataPaths,
    exec_mode: LockExecutionMode,
    existing_install: Option<crate::config::ExistingInstallInfo>,
) -> Result<WizardOutcome, String> {
    let outcome_cell = std::sync::Arc::new(parking_lot::Mutex::new(WizardOutcome::Running));
    let out_c = outcome_cell.clone();
    let paths_c = paths.clone();

    run_with_renderer_fallback("LanCafe Setup", [840.0, 580.0], move |cc| {
        install_windows_system_fonts(&cc.egui_ctx);
        Ok(Box::new(SetupWizardWrapper {
            inner: SetupWizardApp::new(paths_c.clone(), exec_mode, existing_install.clone()),
            outcome_out: out_c.clone(),
        }))
    })?;
    let out = outcome_cell.lock().clone();
    Ok(out)
}

#[cfg(feature = "setup")]
pub fn run_uninstall_dialog(
    paths: DataPaths,
    cfg: AppConfig,
    exec_mode: LockExecutionMode,
) -> Result<(), String> {
    run_with_renderer_fallback("Uninstall LanCafe", [520.0, 260.0], move |cc| {
        install_windows_system_fonts(&cc.egui_ctx);
        Ok(Box::new(UninstallDialogApp::new(paths.clone(), cfg.clone(), exec_mode)))
    })
}

/// Opens native Windows `IFileOpenDialog` filtered to `*.exe` for the 1-Click LAN Updater.
#[cfg(feature = "server")]
pub fn pick_custom_exe_file() -> Option<std::path::PathBuf> {
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH};

    unsafe {
        let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let need_uninit = hr.is_ok();
        let res = (|| -> Option<std::path::PathBuf> {
            let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
            let name_w: Vec<u16> = "LanCafe Executable (*.exe)\0".encode_utf16().collect();
            let spec_w: Vec<u16> = "*.exe\0".encode_utf16().collect();
            let filters = [COMDLG_FILTERSPEC {
                pszName: PCWSTR(name_w.as_ptr()),
                pszSpec: PCWSTR(spec_w.as_ptr()),
            }];
            let _ = dlg.SetFileTypes(&filters);
            dlg.Show(None).ok()?;
            let item = dlg.GetResult().ok()?;
            let pwstr: PWSTR = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            let s = pwstr.to_string().ok();
            CoTaskMemFree(Some(pwstr.0 as *const core::ffi::c_void));
            s.map(std::path::PathBuf::from)
        })();
        if need_uninit {
            CoUninitialize();
        }
        res
    }
}

#[cfg(feature = "setup")]
struct SetupWizardWrapper {
    inner: SetupWizardApp,
    outcome_out: std::sync::Arc<parking_lot::Mutex<WizardOutcome>>,
}

#[cfg(feature = "setup")]
impl eframe::App for SetupWizardWrapper {
    fn update(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        self.inner.update(ctx, frame);
        *self.outcome_out.lock() = self.inner.outcome();
    }
}

#[cfg(feature = "server")]
pub fn run_server_gui(cfg: AppConfig, paths: DataPaths) -> Result<(), String> {
    let db = match Database::open(&paths.db_file) {
        Ok(d) => d,
        Err(first_err) => {
            // Auto-heal empty-DACL data\ files left by v1.4.1/v1.5.0 and retry opening SQLite once
            crate::config::harden_and_heal_data_dir_acls(
                crate::security::LockExecutionMode::Live,
                &paths.root,
            );
            Database::open(&paths.db_file).map_err(|e| {
                format!(
                    "Failed to open SQLite database ({}): {e} (initial: {first_err})",
                    paths.db_file.display()
                )
            })?
        }
    };
    let server = LanServer::start(
        db,
        paths,
        "0.0.0.0",
        cfg.udp_port,
        cfg.tcp_port,
        cfg.cafe_name,
    )
    .map_err(|e| format!("Failed to start LAN Server on TCP {} / UDP {}: {e}", cfg.tcp_port, cfg.udp_port))?;

    run_with_renderer_fallback(SERVER_WINDOW_TITLE, [1280.0, 780.0], move |cc| {
        install_windows_system_fonts(&cc.egui_ctx);
        Ok(Box::new(ServerConsoleApp::new(server.clone())))
    })
}

#[cfg(all(test, feature = "server"))]
mod tests {
    use super::*;
    use crate::billing::session_sm::{ActiveSessionView, StationRuntime};
    use crate::config::{new_uuid_v4, now_utc_ms};

    #[test]
    fn server_ui_zero_overlap_across_resolutions_and_tabs() {
        let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(".build_tmp")
            .join(format!("ui_layout_{}", new_uuid_v4()));
        let paths = DataPaths::from_root(dir.clone());
        paths.ensure_dirs().unwrap();
        let db = Database::open(&paths.db_file).unwrap();
        let server = LanServer::start(db, paths, "127.0.0.1", 0, 0, "LayoutTestCafe".into()).unwrap();

        let tid = "hw-test-pc-01".to_string();
        {
            let mut st = server.state.lock();
            st.stations.insert(
                tid.clone(),
                StationRuntime {
                    id: tid.clone(),
                    display_name: "DESKTOP-WIN11-PC01".into(),
                    mac_address: "AA:BB:CC:DD:EE:01".into(),
                    last_ip: "192.168.1.50".into(),
                    os_build: 22631,
                    approved: true,
                    connected: true,
                    in_maintenance: false,
                    last_seen_utc_ms: now_utc_ms(),
                    idle_since_utc_ms: now_utc_ms(),
                    ram_mb: 16,
                    unread_chat: 2,
                    client_version: APP_VERSION.to_string(),
                    client_build_id: String::new(),
                    update_status: None,
                    update_target_version: None,
                    update_target_build_id: None,
                    update_started_mono_ms: None,
                    update_failed: false,
                    idle_shutdown_sent: false,
                    net_config: None,
                    discovered_apps: Vec::new(),
                    system_specs: None,
                    hardware_tamper_alert: None,
                    process_list: Vec::new(),
                    process_list_utc_ms: 0,
                    session: Some(ActiveSessionView {
                        id: "sess-1".into(),
                        mode: "prepaid".into(),
                        user_id: None,
                        tariff_id: Some(1),
                        rate_seconds_per_peso: 360,
                        min_open_pesos: 1,
                        allocated_seconds: 3600,
                        elapsed_seconds: 600,
                        billed_centavos: 1000,
                        display_label: "Guest".into(),
                        started_utc_ms: now_utc_ms() - 600_000,
                        paused: false,
                        warned_5m: false,
                        warned_1m: false,
                        recovered_from_crash: false,
                    }),
                },
            );
        }

        let mut app = ServerConsoleApp::new(server.clone());
        app.selected_terminal_id = Some(tid.clone());
        app.show_transfer_modal = true;
        app.active_checkout = Some(PendingCheckout {
            terminal_id: tid,
            terminal_name: "DESKTOP-WIN11-PC01".into(),
            session_id: "sess-1".into(),
            elapsed_seconds: 3660,
            rate_seconds_per_peso: 360,
            min_open_pesos: 1,
            amount_centavos: 1100,
            can_void_grace: true,
            from_client_self_end: true,
        });

        let ctx = Context::default();
        install_windows_system_fonts(&ctx);

        let viewports = [
            (1366.0_f32, 768.0_f32),
            (1600.0_f32, 900.0_f32),
            (1920.0_f32, 1080.0_f32),
            (960.0_f32, 640.0_f32),
        ];
        let text_sizes = [UiTextSize::Compact, UiTextSize::Normal, UiTextSize::Large];
        let all_tabs = [
            ServerTab::Stations,
            ServerTab::Members,
            ServerTab::Vouchers,
            ServerTab::Rates,
            ServerTab::AppsCatalog,
            ServerTab::Shift,
            ServerTab::Reports,
            ServerTab::Settings,
        ];

        for (w, h) in viewports {
            for ts in text_sizes {
                app.text_size = ts;
                for tab in all_tabs {
                    app.active_tab = tab;
                    let raw = egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(w, h))),
                        ..Default::default()
                    };
                    let _ = ctx.run(raw, |c| {
                        app.render_ui(c);
                    });
                    let left = app.last_header_left_rect;
                    let right = app.last_header_right_rect;
                    assert!(
                        left != Rect::NOTHING && right != Rect::NOTHING,
                        "Header rects missing at {w}x{h} text_size={ts:?} tab={tab:?}"
                    );
                    assert!(
                        !left.intersects(right) && left.max.x <= right.min.x + 0.01,
                        "Header overlap at {w}x{h} text_size={ts:?} tab={tab:?}: left={left:?}, right={right:?}"
                    );
                }
            }
        }

        // Verify all 3 Vouchers & Promos subtabs render cleanly with zero overlaps
        app.active_tab = ServerTab::Vouchers;
        for sub in 0u8..=2u8 {
            app.vouchers_subtab = sub;
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1366.0, 768.0))),
                ..Default::default()
            };
            let _ = ctx.run(raw, |c| app.render_ui(c));
            assert!(!app.last_header_left_rect.intersects(app.last_header_right_rect));
        }

        // Verify Live Screens grid + 720p Focus modal render cleanly with a real decoded JPEG frame
        if let Some((jw, jh, jpeg)) =
            crate::net::screen_capture::capture_screen_jpeg(LockExecutionMode::SimulatedHeadless, 480, 270, 58)
        {
            let tid_live = app.selected_terminal_id.clone().unwrap();
            {
                let mut st = server.state.lock();
                st.active_streams.insert(
                    tid_live.clone(),
                    StreamTargetSpec { max_width: 480, max_height: 270, fps_x10: 15, jpeg_quality: 58 },
                );
                st.next_frame_seq = 1;
                st.live_frames.insert(
                    tid_live.clone(),
                    crate::net::server::LiveFrameEntry {
                        width: jw,
                        height: jh,
                        jpeg_bytes: std::sync::Arc::new(jpeg),
                        captured_utc_ms: now_utc_ms(),
                        seq: 1,
                    },
                );
            }
            app.active_tab = ServerTab::Stations;
            app.view_mode = StationViewMode::LiveScreens;
            app.focus_live_station_id = Some(tid_live);
            app.active_checkout = None;
            app.show_transfer_modal = false;
            app.text_size = UiTextSize::Normal;
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1366.0, 768.0))),
                ..Default::default()
            };
            let _ = ctx.run(raw, |c| app.render_ui(c));
            assert!(!app.last_header_left_rect.intersects(app.last_header_right_rect));
            assert!(!app.live_textures.is_empty());

            // Switching away from Live Screens & closing Focus must stop streams & clear textures
            app.focus_live_station_id = None;
            app.active_tab = ServerTab::Members;
            let raw2 = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1366.0, 768.0))),
                ..Default::default()
            };
            let _ = ctx.run(raw2, |c| app.render_ui(c));
            assert!(server.state.lock().active_streams.is_empty());
            assert!(app.live_textures.is_empty());
        }

        drop(app);
        server.stop();
        drop(server);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Headless software rasterizer for `egui::FullOutput` (zero GPU/window needed!)
    /// Used when `LANCAFE_DUMP_SHOTS=1` to inspect pixel-accurate PNGs of every Server tab.
    fn rasterize_egui_to_png(
        ctx: &Context,
        full_output: egui::FullOutput,
        tex_store: &mut HashMap<egui::TextureId, (usize, usize, Vec<[u8; 4]>)>,
        width: u32,
        height: u32,
        out_path: &std::path::Path,
    ) {
        for (id, delta) in &full_output.textures_delta.set {
            let (iw, ih, pixels): (usize, usize, Vec<[u8; 4]>) = match &delta.image {
                egui::ImageData::Color(ci) => (
                    ci.size[0],
                    ci.size[1],
                    ci.pixels.iter().map(|c| c.to_array()).collect(),
                ),
                egui::ImageData::Font(fi) => (
                    fi.size[0],
                    fi.size[1],
                    fi.srgba_pixels(None).map(|c| c.to_array()).collect(),
                ),
            };
            if let Some(pos) = delta.pos {
                if let Some((tw, th, buf)) = tex_store.get_mut(id) {
                    for y in 0..ih {
                        let dy = pos[1] + y;
                        if dy >= *th {
                            continue;
                        }
                        for x in 0..iw {
                            let dx = pos[0] + x;
                            if dx < *tw {
                                buf[dy * *tw + dx] = pixels[y * iw + x];
                            }
                        }
                    }
                }
            } else {
                tex_store.insert(*id, (iw, ih, pixels));
            }
        }

        let mut img = image::RgbaImage::from_pixel(width, height, image::Rgba([0x0B, 0x0F, 0x15, 0xFF]));
        let prims = ctx.tessellate(full_output.shapes, 1.0);

        let edge = |ax: f32, ay: f32, bx: f32, by: f32, px: f32, py: f32| -> f32 {
            (px - ax) * (by - ay) - (py - ay) * (bx - ax)
        };

        for prim in prims {
            let clip = prim.clip_rect;
            let egui::epaint::Primitive::Mesh(mesh) = prim.primitive else {
                continue;
            };
            let tex = tex_store.get(&mesh.texture_id);
            let min_cx = (clip.min.x.floor() as i32).max(0);
            let min_cy = (clip.min.y.floor() as i32).max(0);
            let max_cx = (clip.max.x.ceil() as i32).min(width as i32 - 1);
            let max_cy = (clip.max.y.ceil() as i32).min(height as i32 - 1);

            for tri in mesh.indices.chunks_exact(3) {
                let v0 = mesh.vertices[tri[0] as usize];
                let v1 = mesh.vertices[tri[1] as usize];
                let v2 = mesh.vertices[tri[2] as usize];
                let area = edge(v0.pos.x, v0.pos.y, v1.pos.x, v1.pos.y, v2.pos.x, v2.pos.y);
                if area.abs() < 1e-4 {
                    continue;
                }
                let x0 = (v0.pos.x.min(v1.pos.x).min(v2.pos.x).floor() as i32).max(min_cx);
                let y0 = (v0.pos.y.min(v1.pos.y).min(v2.pos.y).floor() as i32).max(min_cy);
                let x1 = (v0.pos.x.max(v1.pos.x).max(v2.pos.x).ceil() as i32).min(max_cx);
                let y1 = (v0.pos.y.max(v1.pos.y).max(v2.pos.y).ceil() as i32).min(max_cy);
                if x0 > x1 || y0 > y1 {
                    continue;
                }
                let c0 = v0.color.to_array();
                let inv_area = 1.0 / area;

                for py in y0..=y1 {
                    let fy = py as f32 + 0.5;
                    for px in x0..=x1 {
                        let fx = px as f32 + 0.5;
                        let w0 = edge(v1.pos.x, v1.pos.y, v2.pos.x, v2.pos.y, fx, fy) * inv_area;
                        let w1 = edge(v2.pos.x, v2.pos.y, v0.pos.x, v0.pos.y, fx, fy) * inv_area;
                        let w2 = 1.0 - w0 - w1;
                        if w0 >= -1e-4 && w1 >= -1e-4 && w2 >= -1e-4 {
                            let (sr, sg, sb, sa) = if let Some((tw, th, tbuf)) = tex {
                                let u = (v0.uv.x * w0 + v1.uv.x * w1 + v2.uv.x * w2).clamp(0.0, 1.0);
                                let v = (v0.uv.y * w0 + v1.uv.y * w1 + v2.uv.y * w2).clamp(0.0, 1.0);
                                let tx = ((u * (*tw as f32 - 1.0)).round() as usize).min(*tw - 1);
                                let ty = ((v * (*th as f32 - 1.0)).round() as usize).min(*th - 1);
                                let tp = tbuf[ty * *tw + tx];
                                (
                                    (c0[0] as u32 * tp[0] as u32) / 255,
                                    (c0[1] as u32 * tp[1] as u32) / 255,
                                    (c0[2] as u32 * tp[2] as u32) / 255,
                                    (c0[3] as u32 * tp[3] as u32) / 255,
                                )
                            } else {
                                (c0[0] as u32, c0[1] as u32, c0[2] as u32, c0[3] as u32)
                            };
                            if sa == 0 {
                                continue;
                            }
                            let dst = img.get_pixel_mut(px as u32, py as u32);
                            if sa == 255 {
                                *dst = image::Rgba([sr as u8, sg as u8, sb as u8, 255]);
                            } else {
                                let inv_a = 255 - sa;
                                dst[0] = ((sr * sa + dst[0] as u32 * inv_a) / 255) as u8;
                                dst[1] = ((sg * sa + dst[1] as u32 * inv_a) / 255) as u8;
                                dst[2] = ((sb * sa + dst[2] as u32 * inv_a) / 255) as u8;
                                dst[3] = 255;
                            }
                        }
                    }
                }
            }
        }
        let _ = img.save(out_path);
    }

    #[test]
    fn verify_all_tabs_bounds_and_optional_visual_snapshots() {
        let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(".build_tmp")
            .join(format!("ui_verify_{}", crate::config::new_uuid_v4()));
        let paths = DataPaths::from_root(dir.join("data"));
        paths.ensure_dirs().unwrap();
        let db = Database::open(&paths.db_file).unwrap();
        let _ = db.create_user("marky", "pass1234", "member", "Marky", 2500);
        let _ = db.generate_voucher_batch(3, 1000, 3600, None, true);
        let _ = db.create_promo_code("CHRISTMAS2026", "Holiday Bonus", "minutes", 30, true, 50, 1, None, None);
        let _ = db.add_app_catalog_entry("VALORANT", "Game", r"C:\Riot Games\VALORANT\valorant.exe", "");
        let _ = db.add_app_catalog_entry("Microsoft Word", "Office", r"C:\Program Files\Microsoft Office\WINWORD.EXE", "");
        let server = LanServer::start(db.clone(), paths, "127.0.0.1", 0, 0, "LanCafe".into()).unwrap();

        let pc1 = "hw-pc-01".to_string();
        let pc2 = "hw-pc-02".to_string();
        let pc3 = "hw-pc-03".to_string();
        let pc4 = "hw-pc-04".to_string();
        {
            let mut st = server.state.lock();
            st.stations.insert(
                pc1.clone(),
                StationRuntime {
                    id: pc1.clone(),
                    display_name: "PC-01".into(),
                    mac_address: "AA:BB:CC:DD:EE:01".into(),
                    last_ip: "192.168.1.101".into(),
                    os_build: 22631,
                    approved: true,
                    connected: true,
                    in_maintenance: false,
                    last_seen_utc_ms: now_utc_ms(),
                    idle_since_utc_ms: now_utc_ms(),
                    ram_mb: 9,
                    unread_chat: 0,
                    client_version: APP_VERSION.to_string(),
                    client_build_id: String::new(),
                    update_status: None,
                    update_target_version: None,
                    update_target_build_id: None,
                    update_started_mono_ms: None,
                    update_failed: false,
                    idle_shutdown_sent: false,
                    net_config: None,
                    discovered_apps: Vec::new(),
                    system_specs: Some(crate::service::sys_inspect::collect_system_specs(
                        crate::security::LockExecutionMode::SimulatedHeadless,
                    )),
                    hardware_tamper_alert: None,
                    process_list: crate::service::sys_inspect::collect_running_processes(
                        crate::security::LockExecutionMode::SimulatedHeadless,
                    ),
                    process_list_utc_ms: now_utc_ms(),
                    session: None,
                },
            );
            st.stations.insert(
                pc2.clone(),
                StationRuntime {
                    id: pc2.clone(),
                    display_name: "PC-02".into(),
                    mac_address: "AA:BB:CC:DD:EE:02".into(),
                    last_ip: "192.168.1.102".into(),
                    os_build: 19045,
                    approved: true,
                    connected: true,
                    in_maintenance: false,
                    last_seen_utc_ms: now_utc_ms(),
                    idle_since_utc_ms: now_utc_ms(),
                    ram_mb: 11,
                    unread_chat: 1,
                    client_version: APP_VERSION.to_string(),
                    client_build_id: String::new(),
                    update_status: None,
                    update_target_version: None,
                    update_target_build_id: None,
                    update_started_mono_ms: None,
                    update_failed: false,
                    idle_shutdown_sent: false,
                    net_config: None,
                    discovered_apps: Vec::new(),
                    system_specs: None,
                    hardware_tamper_alert: None,
                    process_list: Vec::new(),
                    process_list_utc_ms: 0,
                    session: Some(ActiveSessionView {
                        id: "sess-pc2".into(),
                        mode: "prepaid".into(),
                        user_id: None,
                        tariff_id: Some(1),
                        rate_seconds_per_peso: 360,
                        min_open_pesos: 5,
                        allocated_seconds: 7200,
                        elapsed_seconds: 1200,
                        billed_centavos: 2000,
                        display_label: "Guest".into(),
                        started_utc_ms: now_utc_ms() - 1_200_000,
                        paused: false,
                        warned_5m: false,
                        warned_1m: false,
                        recovered_from_crash: false,
                    }),
                },
            );
            st.stations.insert(
                pc3.clone(),
                StationRuntime {
                    id: pc3.clone(),
                    display_name: "PC-03".into(),
                    mac_address: "AA:BB:CC:DD:EE:03".into(),
                    last_ip: "192.168.1.103".into(),
                    os_build: 22631,
                    approved: true,
                    connected: true,
                    in_maintenance: false,
                    last_seen_utc_ms: now_utc_ms(),
                    idle_since_utc_ms: now_utc_ms(),
                    ram_mb: 10,
                    unread_chat: 0,
                    client_version: APP_VERSION.to_string(),
                    client_build_id: String::new(),
                    update_status: None,
                    update_target_version: None,
                    update_target_build_id: None,
                    update_started_mono_ms: None,
                    update_failed: false,
                    idle_shutdown_sent: false,
                    net_config: None,
                    discovered_apps: Vec::new(),
                    system_specs: None,
                    hardware_tamper_alert: None,
                    process_list: Vec::new(),
                    process_list_utc_ms: 0,
                    session: Some(ActiveSessionView {
                        id: "sess-pc3".into(),
                        mode: "prepaid".into(),
                        user_id: None,
                        tariff_id: Some(1),
                        rate_seconds_per_peso: 360,
                        min_open_pesos: 5,
                        allocated_seconds: 3600,
                        elapsed_seconds: 3360, // 4m left -> Amber LOW highlight
                        billed_centavos: 1000,
                        display_label: "Guest".into(),
                        started_utc_ms: now_utc_ms() - 3_360_000,
                        paused: false,
                        warned_5m: true,
                        warned_1m: false,
                        recovered_from_crash: false,
                    }),
                },
            );
            st.stations.insert(
                pc4.clone(),
                StationRuntime {
                    id: pc4.clone(),
                    display_name: "PC-04".into(),
                    mac_address: "AA:BB:CC:DD:EE:04".into(),
                    last_ip: "192.168.1.104".into(),
                    os_build: 22631,
                    approved: true,
                    connected: true,
                    in_maintenance: false,
                    last_seen_utc_ms: now_utc_ms(),
                    idle_since_utc_ms: now_utc_ms(),
                    ram_mb: 10,
                    unread_chat: 0,
                    client_version: APP_VERSION.to_string(),
                    client_build_id: String::new(),
                    update_status: None,
                    update_target_version: None,
                    update_target_build_id: None,
                    update_started_mono_ms: None,
                    update_failed: false,
                    idle_shutdown_sent: false,
                    net_config: None,
                    discovered_apps: Vec::new(),
                    system_specs: None,
                    hardware_tamper_alert: None,
                    process_list: Vec::new(),
                    process_list_utc_ms: 0,
                    session: Some(ActiveSessionView {
                        id: "sess-pc4".into(),
                        mode: "prepaid".into(),
                        user_id: None,
                        tariff_id: Some(1),
                        rate_seconds_per_peso: 360,
                        min_open_pesos: 5,
                        allocated_seconds: 1800,
                        elapsed_seconds: 1755, // 45s left -> Red < 1m highlight
                        billed_centavos: 500,
                        display_label: "Guest".into(),
                        started_utc_ms: now_utc_ms() - 1_755_000,
                        paused: false,
                        warned_5m: true,
                        warned_1m: true,
                        recovered_from_crash: false,
                    }),
                },
            );
        }
        // Record sample ledger sale so Reports daily bar chart + station revenue show real data
        let _ = db.create_session_with_ledger(
            &pc2,
            None,
            Some(1),
            None,
            "prepaid",
            360,
            7200,
            2000,
            "Guest",
            Some("prepaid_start"),
            None,
            "Prepaid 2h",
        );

        let mut app = ServerConsoleApp::new(server.clone());
        let ctx = Context::default();
        install_windows_system_fonts(&ctx);
        let dump_shots = std::env::var("LANCAFE_DUMP_SHOTS").map(|v| v == "1").unwrap_or(false);
        let shots_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".build_tmp").join("ui_shots");
        if dump_shots {
            let _ = std::fs::create_dir_all(&shots_dir);
        }
        let mut tex_store: HashMap<egui::TextureId, (usize, usize, Vec<[u8; 4]>)> = HashMap::new();

        let scenarios: Vec<(&str, ServerTab, u8, u8, StationViewMode, Option<String>, Option<String>, Option<String>, bool, f32, f32)> = vec![
            ("01_stations_idle_1366x768", ServerTab::Stations, 0, 0, StationViewMode::Cards, Some(pc1.clone()), None, None, false, 1366.0, 768.0),
            ("02_stations_active_1366x768", ServerTab::Stations, 0, 0, StationViewMode::Cards, Some(pc2.clone()), None, None, false, 1366.0, 768.0),
            ("02d_live_screens_1366x768", ServerTab::Stations, 0, 0, StationViewMode::LiveScreens, Some(pc1.clone()), None, None, false, 1366.0, 768.0),
            ("04_settings_general_1366x768", ServerTab::Settings, 0, 0, StationViewMode::Cards, Some(pc1.clone()), None, None, false, 1366.0, 768.0),
            ("05_settings_restrictions_1366x768", ServerTab::Settings, 1, 0, StationViewMode::Cards, Some(pc1.clone()), None, None, false, 1366.0, 768.0),
            ("07_reports_daily_1366x768", ServerTab::Reports, 0, 0, StationViewMode::Cards, Some(pc1.clone()), None, None, false, 1366.0, 768.0),
            ("08_shift_1366x768", ServerTab::Shift, 0, 0, StationViewMode::Cards, Some(pc1.clone()), None, None, false, 1366.0, 768.0),
            ("12_apps_hub_1366x768", ServerTab::AppsCatalog, 0, 0, StationViewMode::Cards, Some(pc1.clone()), None, None, false, 1366.0, 768.0),
            ("13_task_mgr_modal_1366x768", ServerTab::Stations, 0, 0, StationViewMode::Cards, Some(pc1.clone()), Some(pc1.clone()), None, false, 1366.0, 768.0),
            ("14_pc_specs_modal_1366x768", ServerTab::Stations, 0, 0, StationViewMode::Cards, Some(pc1.clone()), None, Some(pc1.clone()), false, 1366.0, 768.0),
        ];

        for (name, tab, sub, insp_mode, vmode, sel_id, tm_id, sp_id, show_refund, w, h) in scenarios {
            app.active_tab = tab;
            app.settings_section = sub;
            app.inspector_mode = insp_mode;
            app.view_mode = vmode;
            app.drop_action_popup = None;
            app.task_mgr_terminal_id = tm_id;
            app.pc_specs_terminal_id = sp_id;
            app.prepaid_refund_modal = if show_refund {
                Some(PrepaidRefundPrompt {
                    terminal_id: pc2.clone(),
                    display_name: "PC-02".into(),
                    remaining_seconds: 1800,
                    unused_face_pesos: 5,
                    paid_pesos: 10,
                    policy_percent: 50,
                    max_refund_pesos: 2,
                    refund_pesos: 2,
                })
            } else {
                None
            };
            app.selected_terminal_id = sel_id;
            app.selected_terminal_ids.clear();
            if let Some(ref s) = app.selected_terminal_id {
                app.selected_terminal_ids.insert(s.clone());
            }
            // Run 2 layout passes so egui settles responsive measurements cleanly
            let mut last_out = None;
            for _ in 0..2 {
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(w, h))),
                    ..Default::default()
                };
                last_out = Some(ctx.run(raw, |c| app.render_ui(c)));
            }
            let out = last_out.unwrap();
            // Automated geometry check: verify nothing overflows far outside the right edge!
            let max_mesh_x = out
                .shapes
                .iter()
                .map(|cs| cs.shape.visual_bounding_rect().max.x)
                .fold(0.0_f32, f32::max);
            assert!(
                max_mesh_x <= w + 24.0,
                "Horizontal overflow detected in {name}: max_x={max_mesh_x:.1} > viewport_w={w:.1}"
            );
            if dump_shots {
                rasterize_egui_to_png(
                    &ctx,
                    out,
                    &mut tex_store,
                    w as u32,
                    h as u32,
                    &shots_dir.join(format!("{name}.png")),
                );
            }
        }

        drop(app);
        server.stop();
        drop(server);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

fn run_with_renderer_fallback(
    title: &str,
    size: [f32; 2],
    app_creator: impl FnOnce(&eframe::CreationContext<'_>) -> Result<Box<dyn eframe::App>, Box<dyn std::error::Error + Send + Sync>> + Clone + 'static,
) -> Result<(), String> {
    let glow_opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(size)
            .with_min_inner_size([720.0, 500.0])
            .with_title(title),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    match eframe::run_native(title, glow_opts, Box::new(app_creator.clone())) {
        Ok(()) => Ok(()),
        Err(_) => {
            let wgpu_opts = eframe::NativeOptions {
                viewport: egui::ViewportBuilder::default()
                    .with_inner_size(size)
                    .with_min_inner_size([720.0, 500.0])
                    .with_title(title),
                renderer: eframe::Renderer::Wgpu,
                ..Default::default()
            };
            eframe::run_native(title, wgpu_opts, Box::new(app_creator)).map_err(|e| e.to_string())
        }
    }
}
