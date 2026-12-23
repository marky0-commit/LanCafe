pub mod setup_wizard;
pub mod theme;
pub mod views_grid;
pub mod views_inspector;
pub mod views_modals;

use crate::billing::session_sm::StationState;
use crate::config::{detect_local_ipv4, format_pesos, AppConfig, DataPaths};
use crate::db::repo::GlobalPolicies;
use crate::db::Database;
use crate::net::server::{LanServer, PendingCheckout};
use crate::security::LockExecutionMode;
use crate::ui_server::setup_wizard::{SetupWizardApp, WizardOutcome};
use crate::ui_server::theme::{apply_font_scale, apply_theme, UiTheme};
use egui::{Align, Context, Key, Layout, RichText, ScrollArea};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerTab {
    Stations,
    Members,
    Vouchers,
    Rates,
    AppsCatalog,
    ShiftsLedger,
    Settings,
}

pub struct ServerConsoleApp {
    pub server: LanServer,
    pub theme: UiTheme,
    pub font_scale_pct: u32,
    pub active_tab: ServerTab,
    pub selected_terminal_id: Option<String>,
    pub selected_tariff_id: Option<i64>,
    pub inspector_prepaid: bool,
    pub time_add_mode: bool, // true = + Add (green), false = - Subtract (red/amber)
    pub quick_minutes: i64,
    pub quick_pesos: i64,
    pub table_view: bool,
    pub station_filter: String,
    pub search_query: String,
    pub bottom_chat_tab: bool,
    pub chat_reply_text: String,
    pub active_checkout: Option<PendingCheckout>,
    pub tendered_pesos: i64,
    pub show_transfer_modal: bool,
    pub transfer_source_id: Option<String>,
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
    pub edit_rate_seconds: i64,
    pub edit_min_open_pesos: i64,
    pub new_promo_name: String,
    pub new_promo_minutes: i64,
    pub new_promo_pesos: i64,
    pub new_app_name: String,
    pub new_app_cat: String,
    pub new_app_path: String,
    pub shift_float_pesos: i64,
    pub shift_counted_pesos: i64,
    pub settings_draft: GlobalPolicies,
}

impl ServerConsoleApp {
    pub fn new(server: LanServer) -> Self {
        let (theme_key, scale_pct, pol, def_tariff_id) = {
            let st = server.state.lock();
            (
                st.db.get_setting("ui_theme", "slate_dark"),
                st.db.get_setting("ui_font_scale_pct", "100").parse().unwrap_or(100),
                st.db.load_global_policies(),
                st.db.default_tariff().ok().map(|t| t.id),
            )
        };
        Self {
            server,
            theme: UiTheme::from_key(&theme_key),
            font_scale_pct: scale_pct,
            active_tab: ServerTab::Stations,
            selected_terminal_id: None,
            selected_tariff_id: def_tariff_id,
            inspector_prepaid: true,
            time_add_mode: true,
            quick_minutes: 60,
            quick_pesos: 10,
            table_view: false,
            station_filter: "All".to_string(),
            search_query: String::new(),
            bottom_chat_tab: false,
            chat_reply_text: String::new(),
            active_checkout: None,
            tendered_pesos: 0,
            show_transfer_modal: false,
            transfer_source_id: None,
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
            edit_rate_seconds: 0,
            edit_min_open_pesos: 1,
            new_promo_name: String::new(),
            new_promo_minutes: 180,
            new_promo_pesos: 25,
            new_app_name: String::new(),
            new_app_cat: "Game".to_string(),
            new_app_path: String::new(),
            shift_float_pesos: 500,
            shift_counted_pesos: 500,
            settings_draft: pol,
        }
    }

    fn set_scale(&mut self, ctx: &Context, new_pct: u32) {
        self.font_scale_pct = new_pct.clamp(85, 175);
        apply_font_scale(ctx, self.font_scale_pct);
        let _ = self
            .server
            .state
            .lock()
            .db
            .set_setting("ui_font_scale_pct", &self.font_scale_pct.to_string());
    }
}

impl eframe::App for ServerConsoleApp {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        ctx.request_repaint_after(Duration::from_secs(1));
        ctx.style_mut(|s| s.interaction.tooltip_delay = 0.12);

        // Keyboard font scaling shortcuts (Ctrl+=, Ctrl+-, Ctrl+0)
        if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(Key::Equals)) {
            self.set_scale(ctx, self.font_scale_pct + 10);
        } else if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(Key::Minus)) {
            self.set_scale(ctx, self.font_scale_pct.saturating_sub(10));
        } else if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(Key::Num0)) {
            self.set_scale(ctx, 100);
        }

        apply_theme(ctx, self.theme);
        apply_font_scale(ctx, self.font_scale_pct);
        let p = self.theme.palette();
        let avail_w = ctx.screen_rect().width();
        let compact_header = avail_w < 1080.0;

        // Zone 1: Responsive Auto-Sizing Top Ribbon (zero overlap at any width/DPI/zoom)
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
                    (ServerTab::ShiftsLedger, "Shifts & Ledger", "Open/close cashier shifts, Z-Reading, and CSV export"),
                    (ServerTab::Settings, "Settings", "Live toggleable Client OS restrictions and cafe defaults"),
                ];

                let render_controls = |app: &mut ServerConsoleApp, ui: &mut egui::Ui| {
                    let now = chrono::Local::now();
                    ui.vertical(|ui| {
                        ui.label(RichText::new(now.format("%H:%M:%S").to_string()).monospace().size(16.0).strong())
                            .on_hover_text("Authoritative Server clock synced to all Clients");
                        ui.label(RichText::new(now.format("%a %d %b").to_string()).size(10.5).color(p.text_muted));
                    });
                    ui.separator();
                    if ui
                        .button(app.theme.label())
                        .on_hover_text("Switch theme: Slate Dark / Clean Light / High-Contrast")
                        .clicked()
                    {
                        app.theme = app.theme.cycle();
                        let _ = app.server.state.lock().db.set_setting("ui_theme", app.theme.key());
                    }
                    if ui.button("A+").on_hover_text("Increase interface zoom (Ctrl+=)").clicked() {
                        app.set_scale(ctx, app.font_scale_pct + 10);
                    }
                    ui.label(format!("{}%", app.font_scale_pct))
                        .on_hover_text("Current zoom scale (press Ctrl+0 to reset to 100%)");
                    if ui.button("A-").on_hover_text("Decrease interface zoom (Ctrl+-)").clicked() {
                        app.set_scale(ctx, app.font_scale_pct.saturating_sub(10));
                    }
                };

                if compact_header {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("LanCafe").size(18.0).strong().color(p.accent))
                            .on_hover_text("LanCafe v1.1 Server Console");
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            render_controls(self, ui);
                        });
                    });
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        for (tab, label, tip) in tabs {
                            if ui.selectable_label(self.active_tab == tab, label).on_hover_text(tip).clicked() {
                                self.active_tab = tab;
                            }
                        }
                    });
                } else {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("LanCafe").size(18.0).strong().color(p.accent))
                            .on_hover_text("LanCafe v1.1 Server Console");
                        ui.separator();
                        for (tab, label, tip) in tabs {
                            if ui.selectable_label(self.active_tab == tab, label).on_hover_text(tip).clicked() {
                                self.active_tab = tab;
                            }
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            render_controls(self, ui);
                        });
                    });
                }
            });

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
                });
            });

        // Zone 4a: Bottom Docked Event Log & Client Chat
        egui::TopBottomPanel::bottom("log_panel")
            .resizable(true)
            .default_height(132.0)
            .height_range(90.0..=260.0)
            .show(ctx, |ui| {
                let unread = self.server.state.lock().db.unread_chat_count();
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .selectable_label(!self.bottom_chat_tab, "Event Log")
                        .on_hover_text("Live billing, connection, reconciliation, and security events")
                        .clicked()
                    {
                        self.bottom_chat_tab = false;
                    }
                    let msg_lbl = if unread > 0 { format!("Messages ({unread})") } else { "Messages".into() };
                    if ui
                        .selectable_label(self.bottom_chat_tab, msg_lbl)
                        .on_hover_text("Two-way quick chat with the selected Client station")
                        .clicked()
                    {
                        self.bottom_chat_tab = true;
                        let _ = self.server.state.lock().db.mark_chat_read();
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
                });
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
                        ScrollArea::vertical().max_height(68.0).stick_to_bottom(true).show(ui, |ui| {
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
            });

        // Zone 2: Resizable, Scrollable Left Station Inspector
        if self.active_tab == ServerTab::Stations {
            egui::SidePanel::left("station_inspector")
                .resizable(true)
                .default_width(292.0)
                .width_range(268.0..=380.0)
                .show(ctx, |ui| {
                    ScrollArea::vertical().show(ui, |ui| {
                        views_inspector::render_left_inspector(self, ui);
                    });
                });
        }

        // Zone 3: Center Workspace
        egui::CentralPanel::default().show(ctx, |ui| match self.active_tab {
            ServerTab::Stations => views_grid::render_stations_workspace(self, ui),
            ServerTab::Members => views_modals::render_members_tab(self, ui),
            ServerTab::Vouchers => views_modals::render_vouchers_tab(self, ui),
            ServerTab::Rates => views_modals::render_rates_tab(self, ui),
            ServerTab::AppsCatalog => views_modals::render_apps_catalog_tab(self, ui),
            ServerTab::ShiftsLedger => views_modals::render_shifts_ledger_tab(self, ui),
            ServerTab::Settings => views_modals::render_settings_tab(self, ui),
        });

        views_modals::render_modals(self, ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.server.stop();
    }
}

/// Launches the Windows Installer Wizard with Glow primary renderer and automatic Wgpu fallback.
pub fn run_setup_wizard(paths: DataPaths, exec_mode: LockExecutionMode) -> WizardOutcome {
    let outcome_cell = std::sync::Arc::new(parking_lot::Mutex::new(WizardOutcome::Running));
    let out_c = outcome_cell.clone();
    let paths_c = paths.clone();

    let res = run_with_renderer_fallback("LanCafe Setup", [840.0, 580.0], move |_cc| {
        Ok(Box::new(SetupWizardWrapper {
            inner: SetupWizardApp::new(paths_c.clone(), exec_mode),
            outcome_out: out_c.clone(),
        }))
    });
    if res.is_err() {
        return WizardOutcome::Running;
    }
    let out = *outcome_cell.lock();
    out
}

struct SetupWizardWrapper {
    inner: SetupWizardApp,
    outcome_out: std::sync::Arc<parking_lot::Mutex<WizardOutcome>>,
}

impl eframe::App for SetupWizardWrapper {
    fn update(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        self.inner.update(ctx, frame);
        *self.outcome_out.lock() = self.inner.outcome();
    }
}

pub fn run_server_gui(cfg: AppConfig, paths: DataPaths) -> Result<(), String> {
    let db = Database::open(&paths.db_file).map_err(|e| e.to_string())?;
    let server = LanServer::start(
        db,
        paths,
        "0.0.0.0",
        cfg.udp_port,
        cfg.tcp_port,
        cfg.cafe_name,
    )
    .map_err(|e| e.to_string())?;

    run_with_renderer_fallback("LanCafe Server Console", [1280.0, 780.0], move |_cc| {
        Ok(Box::new(ServerConsoleApp::new(server.clone())))
    })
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
