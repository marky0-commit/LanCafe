use crate::config::{
    detect_hostname, hash_password, AppConfig, AppRole, DataPaths, DEFAULT_SECONDS_PER_PESO,
    DEFAULT_TCP_PORT, DEFAULT_UDP_PORT,
};
use crate::db::Database;
use crate::net::discovery::{discover_server, DiscoveredServer};
use crate::security::policies::{compute_drive_mask, format_drive_mask_label};
use crate::security::LockExecutionMode;
use crate::service::installer::{install_system_mode, is_elevated};
use crate::ui_server::theme::{apply_theme, UiTheme};
use egui::{Align, Context, Layout, RichText, Vec2};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WizardOutcome {
    Running,
    LaunchServer,
    LaunchClient,
}

pub struct SetupWizardApp {
    paths: DataPaths,
    exec_mode: LockExecutionMode,
    step: u8,
    selected_role: AppRole,
    cafe_name: String,
    admin_user: String,
    admin_pass: String,
    minutes_per_peso: i64,
    station_name: String,
    udp_port: u16,
    tcp_port: u16,
    manual_ip_enabled: bool,
    manual_server_addr: String,
    hide_c: bool,
    hide_d: bool,
    hide_e: bool,
    hide_f: bool,
    system_install: bool,
    discovered: Option<DiscoveredServer>,
    status_msg: Option<String>,
    outcome: WizardOutcome,
}

impl SetupWizardApp {
    pub fn new(paths: DataPaths, exec_mode: LockExecutionMode) -> Self {
        let cfg = paths.load_config();
        Self {
            paths,
            exec_mode,
            step: 0,
            selected_role: if cfg.role == AppRole::Unconfigured {
                AppRole::Server
            } else {
                cfg.role
            },
            cafe_name: cfg.cafe_name,
            admin_user: "admin".to_string(),
            admin_pass: "admin123".to_string(),
            minutes_per_peso: DEFAULT_SECONDS_PER_PESO / 60,
            station_name: if cfg.station_name.is_empty() {
                detect_hostname()
            } else {
                cfg.station_name
            },
            udp_port: DEFAULT_UDP_PORT,
            tcp_port: DEFAULT_TCP_PORT,
            manual_ip_enabled: cfg.manual_server_addr.is_some(),
            manual_server_addr: cfg.manual_server_addr.unwrap_or_default(),
            hide_c: false,
            hide_d: true,
            hide_e: true,
            hide_f: false,
            system_install: false,
            discovered: None,
            status_msg: None,
            outcome: WizardOutcome::Running,
        }
    }

    pub fn outcome(&self) -> WizardOutcome {
        self.outcome
    }

    fn current_drive_mask(&self) -> u32 {
        let mut letters = Vec::new();
        if self.hide_c {
            letters.push('C');
        }
        if self.hide_d {
            letters.push('D');
        }
        if self.hide_e {
            letters.push('E');
        }
        if self.hide_f {
            letters.push('F');
        }
        compute_drive_mask(&letters)
    }

    fn finish_setup(&mut self) {
        if self.admin_pass.len() < 4 {
            self.status_msg = Some("Admin password must be at least 4 characters.".into());
            return;
        }
        let offline_hash = match hash_password(&self.admin_pass) {
            Ok(h) => h,
            Err(e) => {
                self.status_msg = Some(format!("Crypto error: {e}"));
                return;
            }
        };
        let mask = self.current_drive_mask();
        let cfg = AppConfig {
            role: self.selected_role,
            cafe_name: if self.cafe_name.trim().is_empty() {
                "LanCafe".into()
            } else {
                self.cafe_name.trim().into()
            },
            station_name: if self.station_name.trim().is_empty() {
                detect_hostname()
            } else {
                self.station_name.trim().into()
            },
            udp_port: self.udp_port,
            tcp_port: self.tcp_port,
            manual_server_addr: if self.manual_ip_enabled && !self.manual_server_addr.trim().is_empty() {
                Some(self.manual_server_addr.trim().to_string())
            } else {
                None
            },
            hidden_drives_mask: mask,
            offline_admin_hash: offline_hash,
            portable_mode: !self.system_install,
        };
        if let Err(e) = self.paths.save_config(&cfg) {
            self.status_msg = Some(format!("Failed to save config: {e}"));
            return;
        }

        if self.selected_role == AppRole::Server {
            if let Ok(db) = Database::open(&self.paths.db_file) {
                let _ = db.set_setting("cafe_name", &cfg.cafe_name);
                let _ = db.set_setting("hidden_drives_mask", &mask.to_string());
                let sec_per_peso = (self.minutes_per_peso.max(1)) * 60;
                let _ = db.upsert_tariff(Some(1), "Standard Rate", sec_per_peso, 1, true);
                let _ = db.ensure_admin_password(&self.admin_user, &self.admin_pass);
            }
        }

        if self.system_install && self.exec_mode.is_live() {
            if let Err(e) = install_system_mode(
                self.exec_mode,
                self.selected_role == AppRole::Server,
                self.udp_port,
                self.tcp_port,
            ) {
                self.status_msg = Some(format!("Saved config, but system install needs Admin: {e}"));
                return;
            }
        }

        self.outcome = match self.selected_role {
            AppRole::Server => WizardOutcome::LaunchServer,
            _ => WizardOutcome::LaunchClient,
        };
    }
}

impl eframe::App for SetupWizardApp {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        apply_theme(ctx, UiTheme::SlateDark);
        let p = UiTheme::SlateDark.palette();

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("LanCafe Setup Wizard").size(22.0).strong().color(p.text_primary));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(format!("Step {} of 3", self.step + 1)).color(p.text_muted));
                });
            });
            ui.label(RichText::new("Single-EXE Windows 10 & 11 Internet Cafe System  •  Portable ./data mode").color(p.text_muted).size(12.5));
            ui.separator();
            ui.add_space(10.0);

            match self.step {
                0 => {
                    ui.label(RichText::new("Choose this computer's role:").size(16.0).strong());
                    ui.add_space(12.0);
                    ui.columns(2, |cols| {
                        let srv_sel = self.selected_role == AppRole::Server;
                        let cli_sel = self.selected_role == AppRole::Client;

                        egui::Frame::group(cols[0].style())
                            .stroke(egui::Stroke::new(if srv_sel { 2.0_f32 } else { 1.0_f32 }, if srv_sel { p.accent } else { p.border }))
                            .fill(p.bg_card)
                            .inner_margin(16.0)
                            .show(&mut cols[0], |ui| {
                                ui.set_min_height(170.0);
                                ui.label(RichText::new("SERVER (Cashier Console)").size(16.0).strong().color(p.text_primary));
                                ui.add_space(6.0);
                                ui.label("• Control all stations & billing timers");
                                ui.label("• Prepaid, Open Time, Promos & Vouchers");
                                ui.label("• Member accounts, Shifts & Z-Reading CSV");
                                ui.label("• Bundled SQLite WAL + UDP auto-discovery");
                                ui.add_space(12.0);
                                if ui.add_sized(Vec2::new(ui.available_width(), 34.0), egui::Button::new(if srv_sel { "● Selected" } else { "Select Server" })).clicked() {
                                    self.selected_role = AppRole::Server;
                                }
                            });

                        egui::Frame::group(cols[1].style())
                            .stroke(egui::Stroke::new(if cli_sel { 2.0_f32 } else { 1.0_f32 }, if cli_sel { p.accent } else { p.border }))
                            .fill(p.bg_card)
                            .inner_margin(16.0)
                            .show(&mut cols[1], |ui| {
                                ui.set_min_height(170.0);
                                ui.label(RichText::new("CLIENT (Customer PC)").size(16.0).strong().color(p.text_primary));
                                ui.add_space(6.0);
                                ui.label("• Ultra-light Win32 GDI (~8–16 MB, 0% GPU)");
                                ui.label("• Auto-discovers Server over LAN (<20 ms)");
                                ui.label("• Win10/11 lockdown & NoDrives protection");
                                ui.label("• Member Login, Voucher redeem & App dock");
                                ui.add_space(12.0);
                                if ui.add_sized(Vec2::new(ui.available_width(), 34.0), egui::Button::new(if cli_sel { "● Selected" } else { "Select Client" })).clicked() {
                                    self.selected_role = AppRole::Client;
                                }
                            });
                    });
                }
                1 => {
                    egui::Grid::new("wizard_cfg").num_columns(2).spacing([14.0, 10.0]).show(ui, |ui| {
                        ui.label("Cafe Name:");
                        ui.text_edit_singleline(&mut self.cafe_name);
                        ui.end_row();

                        if self.selected_role == AppRole::Server {
                            ui.label("Admin Username:");
                            ui.text_edit_singleline(&mut self.admin_user);
                            ui.end_row();
                            ui.label("Admin Password:");
                            ui.add(egui::TextEdit::singleline(&mut self.admin_pass).password(true));
                            ui.end_row();
                            ui.label("Default Rate (min per ₱1):");
                            ui.horizontal(|ui| {
                                ui.add(egui::DragValue::new(&mut self.minutes_per_peso).range(1..=60));
                                ui.label(format!("→ ₱10 = {} min | 61m Open = ₱{}", self.minutes_per_peso * 10, (61 + self.minutes_per_peso - 1) / self.minutes_per_peso));
                            });
                            ui.end_row();
                        } else {
                            ui.label("PC Label / Station Name:");
                            ui.text_edit_singleline(&mut self.station_name);
                            ui.end_row();
                            ui.label("Offline Admin Password:");
                            ui.add(egui::TextEdit::singleline(&mut self.admin_pass).password(true));
                            ui.end_row();
                            ui.label("Server Discovery:");
                            ui.vertical(|ui| {
                                ui.checkbox(&mut self.manual_ip_enabled, "Use manual Server IP:Port instead of auto-discovery");
                                if self.manual_ip_enabled {
                                    ui.add(egui::TextEdit::singleline(&mut self.manual_server_addr).hint_text("192.168.1.10:49871"));
                                } else {
                                    ui.horizontal(|ui| {
                                        if ui.button("Scan LAN Now").clicked() {
                                            self.discovered = discover_server(self.udp_port, None, Duration::from_millis(700));
                                        }
                                        if let Some(d) = &self.discovered {
                                            ui.label(RichText::new(format!("Found: {} ({}:{})", d.server_name, d.ip, d.tcp_port)).color(p.prepaid));
                                        } else {
                                            ui.label(RichText::new("Auto-discovery ready (UDP 49870)").color(p.text_muted));
                                        }
                                    });
                                }
                            });
                            ui.end_row();

                            ui.label("Hide Game Drives (NoDrives):");
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut self.hide_c, "C:");
                                ui.checkbox(&mut self.hide_d, "D:");
                                ui.checkbox(&mut self.hide_e, "E:");
                                ui.checkbox(&mut self.hide_f, "F:");
                                let mask = self.current_drive_mask();
                                ui.label(RichText::new(format!("Mask={mask} ({})", format_drive_mask_label(mask))).color(p.text_muted));
                            });
                            ui.end_row();
                        }

                        ui.label("Deployment Mode:");
                        ui.vertical(|ui| {
                            ui.checkbox(
                                &mut self.system_install,
                                "Configure Windows Firewall (49870/49871) & Auto-Start Service (requires Admin)",
                            );
                            let note = if !self.system_install {
                                "Portable mode: stores all data cleanly in ./data beside lancafe.exe"
                            } else if is_elevated() {
                                "Running elevated — ready to register service/firewall rules."
                            } else {
                                "Not elevated — uncheck for portable mode or restart lancafe.exe as Administrator."
                            };
                            ui.label(RichText::new(note).size(11.5).color(p.text_muted));
                        });
                        ui.end_row();
                    });
                }
                _ => {
                    ui.label(RichText::new("Ready to Launch").size(16.0).strong());
                    ui.add_space(8.0);
                    egui::Frame::group(ui.style()).fill(p.bg_card).inner_margin(14.0).show(ui, |ui| {
                        ui.label(format!("Role: {:?}", self.selected_role));
                        ui.label(format!("Cafe Name: {}", self.cafe_name));
                        ui.label(format!("Data Folder: {}", self.paths.root.display()));
                        ui.label(format!("Ports: UDP {} (Discovery) / TCP {} (Encrypted Control)", self.udp_port, self.tcp_port));
                        if self.selected_role == AppRole::Server {
                            ui.label(format!("Default Rate: ₱1 = {} min (₱10 = {} min)", self.minutes_per_peso, self.minutes_per_peso * 10));
                        } else {
                            let mask = self.current_drive_mask();
                            ui.label(format!("Station Label: {}", self.station_name));
                            ui.label(format!("Hidden Drives: {} (mask {mask})", format_drive_mask_label(mask)));
                        }
                        ui.label(format!("Mode: {}", if self.system_install { "System Service + Firewall" } else { "Portable ./data" }));
                    });
                }
            }

            if let Some(msg) = &self.status_msg {
                ui.add_space(8.0);
                ui.label(RichText::new(msg).color(p.offline));
            }

            ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if self.step > 0 && ui.button("← Back").clicked() {
                        self.step -= 1;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if self.step < 2 {
                            if ui.add_sized(Vec2::new(110.0, 32.0), egui::Button::new("Next →")).clicked() {
                                self.step += 1;
                            }
                        } else if ui.add_sized(Vec2::new(150.0, 34.0), egui::Button::new("Save & Launch")).clicked() {
                            self.finish_setup();
                        }
                    });
                });
                ui.separator();
            });
        });

        if self.outcome != WizardOutcome::Running {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}
