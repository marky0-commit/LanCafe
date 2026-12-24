use crate::config::{
    detect_hostname, hash_password, AppConfig, AppRole, DataPaths, ExistingInstallInfo,
    APP_VERSION, DEFAULT_INSTALL_DIR, DEFAULT_MIN_OPEN_PESOS, DEFAULT_SECONDS_PER_PESO,
    DEFAULT_TCP_PORT, DEFAULT_UDP_PORT,
};
use crate::net::discovery::{discover_server, DiscoveredServer};
use crate::security::policies::{compute_drive_mask, format_drive_mask_label};
use crate::security::LockExecutionMode;
use crate::service::installer::{
    check_client_uninstall_authorized, is_elevated, perform_windows_install, run_uninstall,
    sanitize_windows_hostname, spawn_elevated_install_and_wait, validate_install_dir, InstallSpec,
    UninstallDataChoice,
};
use crate::ui_server::theme::{apply_theme, UiTheme};
use egui::{Align, Context, Layout, RichText, ScrollArea, Stroke, Vec2};
use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WizardOutcome {
    Running,
    LaunchServer(PathBuf),
    LaunchClient(PathBuf),
    Rebooting,
    OpenUninstall(PathBuf),
}

pub struct SetupWizardApp {
    exec_mode: LockExecutionMode,
    existing_install: Option<ExistingInstallInfo>,
    in_upgrade_choice: bool,
    step: u8,
    selected_role: AppRole,
    install_dir: String,
    cafe_name: String,
    admin_user: String,
    admin_pass: String,
    minutes_per_peso: i64,
    min_open_pesos: i64,
    station_name: String,
    udp_port: u16,
    tcp_port: u16,
    manual_ip_enabled: bool,
    manual_server_addr: String,
    hide_c: bool,
    hide_d: bool,
    hide_e: bool,
    hide_f: bool,
    hide_g: bool,
    discovered: Option<DiscoveredServer>,
    status_msg: Option<String>,
    rename_summary: Option<(String, String)>,
    outcome: WizardOutcome,
}

impl SetupWizardApp {
    pub fn new(
        paths: DataPaths,
        exec_mode: LockExecutionMode,
        existing_install: Option<ExistingInstallInfo>,
    ) -> Self {
        let cfg = paths.load_config();
        let in_upgrade_choice = existing_install.is_some();
        let default_install_dir = existing_install
            .as_ref()
            .map(|e| e.install_dir.to_string_lossy().into_owned())
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                if cfg.install_dir.trim().is_empty() {
                    None
                } else {
                    Some(cfg.install_dir.clone())
                }
            })
            .unwrap_or_else(|| DEFAULT_INSTALL_DIR.to_string());
        let initial_role = existing_install
            .as_ref()
            .map(|e| e.role)
            .filter(|r| *r != AppRole::Unconfigured)
            .unwrap_or_else(|| {
                if cfg.role == AppRole::Unconfigured {
                    AppRole::Server
                } else {
                    cfg.role
                }
            });
        Self {
            exec_mode,
            existing_install,
            in_upgrade_choice,
            step: 0,
            selected_role: initial_role,
            install_dir: default_install_dir,
            cafe_name: cfg.cafe_name,
            admin_user: "admin".to_string(),
            // v1.4.1 Security Gate: blank required password on fresh installs (no hardcoded default)
            admin_pass: String::new(),
            minutes_per_peso: DEFAULT_SECONDS_PER_PESO / 60,
            min_open_pesos: DEFAULT_MIN_OPEN_PESOS,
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
            hide_g: false,
            discovered: None,
            status_msg: None,
            rename_summary: None,
            outcome: WizardOutcome::Running,
        }
    }

    pub fn outcome(&self) -> WizardOutcome {
        self.outcome.clone()
    }

    fn current_drive_mask(&self) -> u32 {
        let mut letters = Vec::new();
        if self.hide_c { letters.push('C'); }
        if self.hide_d { letters.push('D'); }
        if self.hide_e { letters.push('E'); }
        if self.hide_f { letters.push('F'); }
        if self.hide_g { letters.push('G'); }
        compute_drive_mask(&letters)
    }

    fn execute_spec(&mut self, spec: &InstallSpec) -> bool {
        if !self.exec_mode.is_live() || is_elevated() {
            if let Err(e) = perform_windows_install(self.exec_mode, spec) {
                self.status_msg = Some(format!("Installation failed: {e}"));
                return false;
            }
            return true;
        }
        // Prepare spec inside OS temp only if non-elevated UAC elevation is required.
        // Never write plaintext passwords into the temp spec file (admin_pass is cleared; hash is precomputed).
        let spec_path = std::env::temp_dir()
            .join(format!("lancafe_install_{}.json", crate::config::new_uuid_v4()));
        let json = match serde_json::to_string_pretty(spec) {
            Ok(j) => j,
            Err(e) => {
                self.status_msg = Some(format!("Failed to serialize install spec: {e}"));
                return false;
            }
        };
        if let Err(e) = std::fs::write(&spec_path, json) {
            self.status_msg = Some(format!("Failed to prepare install spec: {e}"));
            return false;
        }
        if let Err(e) = spawn_elevated_install_and_wait(&spec_path) {
            let _ = std::fs::remove_file(&spec_path);
            self.status_msg = Some(format!("Elevation required to install: {e}"));
            return false;
        }
        let _ = std::fs::remove_file(&spec_path);
        true
    }

    fn run_upgrade_or_repair(&mut self) {
        let Some(existing) = self.existing_install.clone() else {
            return;
        };
        let target_dir = existing.install_dir.to_string_lossy().into_owned();
        if let Err(e) = validate_install_dir(&target_dir) {
            self.status_msg = Some(e.to_string());
            return;
        }
        let existing_paths = DataPaths::from_root(existing.install_dir.join("data"));
        let existing_cfg = existing_paths.load_config();
        let is_server = existing.role == AppRole::Server || existing_cfg.role == AppRole::Server;
        let spec = InstallSpec {
            install_dir: target_dir.clone(),
            cfg: existing_cfg,
            admin_user: "admin".into(),
            admin_pass: String::new(),
            admin_pass_hash: None,
            default_rate_sec: DEFAULT_SECONDS_PER_PESO,
            default_min_open_pesos: DEFAULT_MIN_OPEN_PESOS,
            is_server,
            preserve_existing_config: true,
        };
        if !self.execute_spec(&spec) {
            return;
        }
        let install_pb = PathBuf::from(&target_dir);
        self.outcome = if is_server {
            WizardOutcome::LaunchServer(install_pb)
        } else {
            WizardOutcome::LaunchClient(install_pb)
        };
    }

    fn run_install(&mut self) {
        if self.admin_pass.len() < 6 {
            self.status_msg = Some("Admin password must be at least 6 characters.".into());
            return;
        }
        let target_dir = self.install_dir.trim().to_string();
        if let Err(e) = validate_install_dir(&target_dir) {
            self.status_msg = Some(e.to_string());
            return;
        }
        let offline_hash = match hash_password(&self.admin_pass) {
            Ok(h) => h,
            Err(e) => {
                self.status_msg = Some(format!("Password hash error: {e}"));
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
            offline_admin_hash: offline_hash.clone(),
            install_dir: target_dir.clone(),
            installed: true,
        };

        let spec = InstallSpec {
            install_dir: target_dir.clone(),
            cfg: cfg.clone(),
            admin_user: self.admin_user.clone(),
            admin_pass: String::new(),
            admin_pass_hash: Some(offline_hash),
            default_rate_sec: (self.minutes_per_peso.max(1)) * 60,
            default_min_open_pesos: self.min_open_pesos.max(0),
            is_server: self.selected_role == AppRole::Server,
            preserve_existing_config: false,
        };

        if !self.execute_spec(&spec) {
            return;
        }

        // v1.6.0: Fresh Client setup / role switch to Client automatically restarts Windows
        // instead of showing a "Launch Client Now" choice (so the kiosk lock screen doesn't take over mid-setup).
        if self.exec_mode.is_live() && self.selected_role == AppRole::Client {
            let current_host = detect_hostname();
            if let Some(sanitized) = sanitize_windows_hostname(&cfg.station_name) {
                if !current_host.eq_ignore_ascii_case(&sanitized) {
                    self.rename_summary = Some((current_host, sanitized));
                }
            }
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            let _ = std::process::Command::new("shutdown")
                .args([
                    "/r",
                    "/t",
                    "4",
                    "/c",
                    "LanCafe Client setup complete. Restarting Windows...",
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
            self.step = 3;
            return;
        }

        let install_pb = PathBuf::from(&target_dir);
        self.outcome = match self.selected_role {
            AppRole::Server => WizardOutcome::LaunchServer(install_pb),
            _ => WizardOutcome::LaunchClient(install_pb),
        };
    }
}

impl eframe::App for SetupWizardApp {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        ctx.style_mut(|s| s.interaction.tooltip_delay = 0.12);
        apply_theme(ctx, UiTheme::SlateDark);
        let p = UiTheme::SlateDark.palette();

        egui::TopBottomPanel::bottom("wiz_footer").show(ctx, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if self.in_upgrade_choice {
                    ui.label(
                        RichText::new(format!("Installer Version: v{APP_VERSION}"))
                            .size(12.0)
                            .color(p.text_muted),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_sized(Vec2::new(100.0, 34.0), egui::Button::new("Cancel"))
                            .clicked()
                        {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    });
                } else {
                    if self.step == 0 && self.existing_install.is_some()
                        && ui
                            .add_sized(Vec2::new(146.0, 34.0), egui::Button::new("← Upgrade Menu"))
                            .on_hover_text("Return to Update / Repair options")
                            .clicked()
                    {
                        self.in_upgrade_choice = true;
                        self.status_msg = None;
                    } else if self.step > 0 && self.step < 3
                        && ui
                            .add_sized(Vec2::new(104.0, 34.0), egui::Button::new("← Back"))
                            .on_hover_text("Return to the previous installer step")
                            .clicked()
                    {
                        self.step -= 1;
                        self.status_msg = None;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if self.step < 2 {
                            if ui
                                .add_sized(Vec2::new(124.0, 34.0), egui::Button::new(RichText::new("Next →").strong()))
                                .on_hover_text("Continue to the next step")
                                .clicked()
                            {
                                self.step += 1;
                                self.status_msg = None;
                            }
                        } else if self.step == 2 {
                            let finish_lbl = if self.selected_role == AppRole::Client {
                                "Install & Restart PC"
                            } else {
                                "Install & Launch"
                            };
                            let finish_tip = if self.selected_role == AppRole::Client {
                                "Extract LanCafeClient.exe, configure Firewall & LanCafeClientSvc, and restart Windows cleanly"
                            } else {
                                "Extract LanCafeServer.exe, configure Firewall & auto-start, and launch Server Console immediately"
                            };
                            if ui
                                .add_sized(
                                    Vec2::new(184.0, 36.0),
                                    egui::Button::new(RichText::new(finish_lbl).strong().color(egui::Color32::WHITE))
                                        .fill(p.accent),
                                )
                                .on_hover_text(finish_tip)
                                .clicked()
                            {
                                self.run_install();
                            }
                        } else {
                            if ui
                                .add_sized(
                                    Vec2::new(192.0, 36.0),
                                    egui::Button::new(RichText::new("Restart Windows Now").strong().color(egui::Color32::BLACK))
                                        .fill(p.open_time),
                                )
                                .on_hover_text("Restart Windows immediately to activate LanCafe Client cleanly")
                                .clicked()
                            {
                                use std::os::windows::process::CommandExt;
                                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                                let _ = std::process::Command::new("shutdown")
                                    .args(["/r", "/t", "0"])
                                    .creation_flags(CREATE_NO_WINDOW)
                                    .spawn();
                                self.outcome = WizardOutcome::Rebooting;
                            }
                        }
                    });
                }
            });
            ui.add_space(6.0);
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("LanCafe v{APP_VERSION} Windows Installer")).size(22.0).strong().color(p.text_primary));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let badge_txt = if is_elevated() { "Admin Ready" } else { "UAC on Install" };
                    let badge_col = if is_elevated() { p.prepaid } else { p.open_time };
                    ui.label(RichText::new(badge_txt).size(12.0).color(badge_col))
                        .on_hover_text("Windows Firewall rules, Program Files copy, and Service registration require Administrator rights");
                });
            });
            ui.add_space(4.0);
            ui.label(RichText::new("Single-file installer for Windows 10 & Windows 11  •  Zero external runtimes").size(12.5).color(p.text_muted));
            ui.add_space(10.0);

            if self.in_upgrade_choice {
                if let Some(existing) = self.existing_install.clone() {
                    let same_ver = existing.installed_version.trim() == APP_VERSION;
                    let installed_ver_label = if existing.installed_version.trim().is_empty() {
                        "Unknown version".into()
                    } else {
                        format!("v{}", existing.installed_version.trim())
                    };
                    let role_label = match existing.role {
                        AppRole::Server => "Server (Cashier Console)",
                        AppRole::Client => "Client (Customer PC)",
                        AppRole::Unconfigured => "Unconfigured",
                    };
                    ui.separator();
                    ui.add_space(14.0);
                    egui::Frame::none()
                        .fill(p.bg_card)
                        .stroke(Stroke::new(1.5_f32, p.accent))
                        .rounding(10.0)
                        .inner_margin(18.0)
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new("Existing LanCafe Installation Detected")
                                    .size(17.5)
                                    .strong()
                                    .color(p.text_primary),
                            );
                            ui.add_space(8.0);
                            ui.label(format!("Installed Version:  {installed_ver_label}  →  Installer: v{APP_VERSION}"));
                            ui.label(format!("Current Role:       {role_label}"));
                            ui.label(format!("Install Directory:  {}", existing.install_dir.display()));
                            if existing.is_legacy_single_exe {
                                ui.add_space(6.0);
                                ui.label(
                                    RichText::new("Legacy v1.3/v1.4 single-exe detected — will migrate cleanly to dedicated LanCafeServer.exe / LanCafeClient.exe binaries while preserving 100% of your data.")
                                        .size(12.0)
                                        .strong()
                                        .color(p.open_time),
                                );
                            }
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new(
                                    "Updating/Repairing stops running LanCafe services cleanly, extracts the dedicated app binary (LanCafeServer.exe or LanCafeClient.exe), hardens data/ permissions, updates registry & shortcuts, and keeps your database, members, rates, and config intact.",
                                )
                                .size(12.0)
                                .color(p.text_muted),
                            );
                        });
                    ui.add_space(16.0);
                    let primary_lbl = if same_ver {
                        format!("Repair v{APP_VERSION} Installation (Keep Config & Data)")
                    } else {
                        format!("Update to v{APP_VERSION} (Keep Config & Data)")
                    };
                    if ui
                        .add_sized(
                            Vec2::new(ui.available_width(), 42.0),
                            egui::Button::new(RichText::new(primary_lbl).size(14.5).strong().color(egui::Color32::WHITE))
                                .fill(p.accent),
                        )
                        .on_hover_text("Stop running service/app processes, extract the dedicated v1.5.0 binary, refresh shortcuts & firewall, and preserve all config/DB files")
                        .clicked()
                    {
                        self.run_upgrade_or_repair();
                    }
                    ui.add_space(10.0);
                    ui.columns(2, |cols| {
                        if cols[0]
                            .add_sized(
                                Vec2::new(cols[0].available_width(), 38.0),
                                egui::Button::new("Change Role / Reconfigure (Server ↔ Client)"),
                            )
                            .on_hover_text("Open the 3-step setup wizard to switch between Server and Client or change settings")
                            .clicked()
                        {
                            self.in_upgrade_choice = false;
                            self.step = 0;
                            self.status_msg = None;
                        }
                        if cols[1]
                            .add_sized(
                                Vec2::new(cols[1].available_width(), 38.0),
                                egui::Button::new(RichText::new("Uninstall Existing LanCafe...").color(p.offline)),
                            )
                            .on_hover_text("Open the protected Uninstaller to remove LanCafe and restore Windows policies")
                            .clicked()
                        {
                            self.outcome = WizardOutcome::OpenUninstall(existing.install_dir.clone());
                        }
                    });
                    if let Some(msg) = &self.status_msg {
                        ui.add_space(12.0);
                        ui.label(RichText::new(msg).color(p.offline).strong());
                    }
                }
                if self.outcome != WizardOutcome::Running {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                return;
            }

            // Step indicator pills
            ui.horizontal(|ui| {
                for (idx, title) in [(0u8, "1. Select Role"), (1, "2. Configure"), (2, "3. Install")] {
                    let active = self.step == idx;
                    let done = self.step > idx;
                    let fg = if active { p.text_primary } else if done { p.prepaid } else { p.text_muted };
                    let stroke_col = if active { p.accent } else if done { p.prepaid } else { p.border };
                    egui::Frame::none()
                        .fill(if active { p.accent.linear_multiply(0.18) } else { p.bg_card })
                        .stroke(Stroke::new(1.0_f32, stroke_col))
                        .rounding(6.0)
                        .inner_margin(egui::Margin::symmetric(12.0, 6.0))
                        .show(ui, |ui| {
                            ui.label(RichText::new(title).strong().size(12.5).color(fg));
                        });
                }
            });

            ui.add_space(14.0);
            ui.separator();
            ui.add_space(12.0);

            ScrollArea::vertical().show(ui, |ui| {
                match self.step {
                    0 => {
                        ui.label(RichText::new("Choose this computer's role:").size(16.0).strong());
                        ui.add_space(12.0);
                        ui.columns(2, |cols| {
                            let srv_sel = self.selected_role == AppRole::Server;
                            let cli_sel = self.selected_role == AppRole::Client;

                            let r_srv = egui::Frame::none()
                                .stroke(Stroke::new(if srv_sel { 2.0_f32 } else { 1.0_f32 }, if srv_sel { p.accent } else { p.border }))
                                .fill(if srv_sel { p.accent.linear_multiply(0.08) } else { p.bg_card })
                                .rounding(10.0)
                                .inner_margin(18.0)
                                .show(&mut cols[0], |ui| {
                                    ui.set_min_height(210.0);
                                    ui.label(RichText::new("Server (Cashier Console)").size(16.5).strong().color(p.text_primary));
                                    ui.add_space(8.0);
                                    ui.label("• Manage all PC timers, billing & cash drawer");
                                    ui.label("• Prepaid, Open Time, Promos & Vouchers");
                                    ui.label("• Live restriction switches & app catalog");
                                    ui.label("• Creates Desktop & Start Menu shortcuts");
                                    ui.add_space(14.0);
                                    if ui
                                        .add_sized(
                                            Vec2::new(ui.available_width(), 36.0),
                                            egui::Button::new(if srv_sel { "● Selected: Server" } else { "Select Server" }),
                                        )
                                        .on_hover_text("Install on the cashier/owner PC to control stations, billing, and policies")
                                        .clicked()
                                    {
                                        self.selected_role = AppRole::Server;
                                    }
                                });
                            r_srv.response.on_hover_text("Server mode hosts the SQLite database, UDP discovery beacon, encrypted TCP hub, and Cashier dashboard. Creates Desktop & Start Menu shortcuts.");

                            let r_cli = egui::Frame::none()
                                .stroke(Stroke::new(if cli_sel { 2.0_f32 } else { 1.0_f32 }, if cli_sel { p.accent } else { p.border }))
                                .fill(if cli_sel { p.accent.linear_multiply(0.08) } else { p.bg_card })
                                .rounding(10.0)
                                .inner_margin(18.0)
                                .show(&mut cols[1], |ui| {
                                    ui.set_min_height(210.0);
                                    ui.label(RichText::new("Client (Customer PC)").size(16.5).strong().color(p.text_primary));
                                    ui.add_space(8.0);
                                    ui.label("• Ultra-light Win32 GDI (~8–18 MB, 0% GPU)");
                                    ui.label("• Offline-resilient monotonic session timer");
                                    ui.label("• Win10/11 lockdown & dual-hive NoDrives");
                                    ui.label("• Safe 'LanCafe Games' Desktop hub shortcut");
                                    ui.add_space(14.0);
                                    if ui
                                        .add_sized(
                                            Vec2::new(ui.available_width(), 36.0),
                                            egui::Button::new(if cli_sel { "● Selected: Client" } else { "Select Client" }),
                                        )
                                        .on_hover_text("Install on each customer gaming PC with stealth service auto-start and no visible shortcuts")
                                        .clicked()
                                    {
                                        self.selected_role = AppRole::Client;
                                    }
                                });
                            r_cli.response.on_hover_text("Client mode runs the kiosk lock screen, minimal fixed timer pill, and Windows restrictions. Never creates Desktop or Start Menu shortcuts.");
                        });
                    }
                    1 => {
                        egui::Grid::new("wizard_cfg")
                            .num_columns(2)
                            .spacing([18.0, 12.0])
                            .show(ui, |ui| {
                                ui.label("Install Folder:")
                                    .on_hover_text("Destination directory where the LanCafe app binary and its data folder will be installed");
                                ui.add(egui::TextEdit::singleline(&mut self.install_dir).desired_width(380.0))
                                    .on_hover_text("Default: C:\\Program Files\\LanCafe");
                                ui.end_row();

                                ui.label("Cafe Name:")
                                    .on_hover_text("Displayed on the Server header and Client lock screen");
                                ui.add(egui::TextEdit::singleline(&mut self.cafe_name).desired_width(280.0))
                                    .on_hover_text("Enter your internet cafe name");
                                ui.end_row();

                                if self.selected_role == AppRole::Server {
                                    ui.label("Admin Username:");
                                    ui.add(egui::TextEdit::singleline(&mut self.admin_user).desired_width(220.0))
                                        .on_hover_text("Owner administrator account username");
                                    ui.end_row();

                                    ui.label("Admin Password:");
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.admin_pass)
                                            .password(true)
                                            .hint_text("Required (min 6 characters)")
                                            .desired_width(220.0),
                                    )
                                    .on_hover_text("Minimum 6 characters; stored securely using Argon2id");
                                    ui.end_row();

                                    ui.label("Default Rate:");
                                    ui.horizontal(|ui| {
                                        ui.add(egui::DragValue::new(&mut self.minutes_per_peso).range(1..=60).suffix(" min / ₱1"))
                                            .on_hover_text("Default is 6 min per ₱1 (₱10 = 60 min). Can be changed live anytime.");
                                        ui.label(
                                            RichText::new(format!(
                                                "₱10 = {}m  |  61m Open = ₱{}",
                                                self.minutes_per_peso * 10,
                                                ((61 + self.minutes_per_peso - 1) / self.minutes_per_peso).max(self.min_open_pesos)
                                            ))
                                            .color(p.text_muted),
                                        );
                                    });
                                    ui.end_row();

                                    ui.label("Open Time Min Charge:");
                                    ui.horizontal(|ui| {
                                        ui.add(egui::DragValue::new(&mut self.min_open_pesos).range(0..=500).prefix("₱"))
                                            .on_hover_text("Minimum starting charge for Open Time (e.g. ₱5 covers first 30m, only climbs after)");
                                        let inc_m = self.min_open_pesos * self.minutes_per_peso;
                                        ui.label(
                                            RichText::new(if self.min_open_pesos > 0 {
                                                format!("Starts at ₱{} (covers first {inc_m}m, climbs after)", self.min_open_pesos)
                                            } else {
                                                "No minimum floor (per-peso from minute 1)".into()
                                            })
                                            .color(p.text_muted),
                                        );
                                    });
                                    ui.end_row();
                                } else {
                                    ui.label("PC Station Label:");
                                    ui.vertical(|ui| {
                                        ui.add(egui::TextEdit::singleline(&mut self.station_name).desired_width(240.0))
                                            .on_hover_text("Name displayed on the Server dashboard and Lock Screen (also synced to Windows Device Name)");
                                        let preview = sanitize_windows_hostname(&self.station_name)
                                            .unwrap_or_else(detect_hostname);
                                        ui.label(
                                            RichText::new(format!(
                                                "Windows Device Name: {preview} (max 15 chars, synced during install)"
                                            ))
                                            .size(11.5)
                                            .color(p.text_muted),
                                        );
                                    });
                                    ui.end_row();

                                    ui.label("Offline Admin Password:");
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.admin_pass)
                                            .password(true)
                                            .hint_text("Required (min 6 characters)")
                                            .desired_width(220.0),
                                    )
                                    .on_hover_text("Emergency password for Ctrl+Shift+Alt+U Maintenance Mode when Server is offline");
                                    ui.end_row();

                                    ui.label("Server Connection:");
                                    ui.vertical(|ui| {
                                        ui.checkbox(&mut self.manual_ip_enabled, "Specify Server IP:Port manually")
                                            .on_hover_text("Leave unchecked for automatic zero-config UDP LAN discovery");
                                        if self.manual_ip_enabled {
                                            ui.add(egui::TextEdit::singleline(&mut self.manual_server_addr).hint_text("192.168.1.10:49871").desired_width(240.0))
                                                .on_hover_text("Manual Server address for multi-VLAN networks");
                                        } else {
                                            ui.horizontal(|ui| {
                                                if ui
                                                    .button("Scan LAN Now")
                                                    .on_hover_text("Send an instant UDP 49870 probe to test Server discovery")
                                                    .clicked()
                                                {
                                                    self.discovered = discover_server(self.udp_port, None, Duration::from_millis(700));
                                                }
                                                if let Some(d) = &self.discovered {
                                                    ui.label(RichText::new(format!("Found: {} ({}:{})", d.server_name, d.ip, d.tcp_port)).color(p.prepaid));
                                                } else {
                                                    ui.label(RichText::new("Auto-discovery enabled (UDP 49870)").color(p.text_muted));
                                                }
                                            });
                                        }
                                    });
                                    ui.end_row();

                                    ui.label("Hide Game Drives:");
                                    ui.horizontal_wrapped(|ui| {
                                        ui.checkbox(&mut self.hide_c, "C:").on_hover_text("Hide OS drive C: in File Explorer");
                                        ui.checkbox(&mut self.hide_d, "D:").on_hover_text("Hide game drive D: in File Explorer (games still run & update)");
                                        ui.checkbox(&mut self.hide_e, "E:").on_hover_text("Hide game drive E: in File Explorer (games still run & update)");
                                        ui.checkbox(&mut self.hide_f, "F:").on_hover_text("Hide drive F:");
                                        ui.checkbox(&mut self.hide_g, "G:").on_hover_text("Hide drive G:");
                                        let mask = self.current_drive_mask();
                                        ui.label(RichText::new(format!("Mask {mask} ({})", format_drive_mask_label(mask))).color(p.text_muted));
                                    });
                                    ui.end_row();
                                }
                            });
                    }
                    2 => {
                        ui.label(RichText::new("Review Installation Summary").size(16.0).strong());
                        ui.add_space(10.0);
                        egui::Frame::none()
                            .fill(p.bg_card)
                            .stroke(Stroke::new(1.0_f32, p.border))
                            .rounding(8.0)
                            .inner_margin(16.0)
                            .show(ui, |ui| {
                                ui.label(format!("Role: {}", if self.selected_role == AppRole::Server { "Server (Cashier Console)" } else { "Client (Customer PC)" }));
                                ui.label(format!("Install Directory: {}", self.install_dir));
                                ui.label(format!("Cafe Name: {}", self.cafe_name));
                                ui.label(format!("Firewall Rules: Inbound UDP {} & TCP {} (Private/Domain LAN)", self.udp_port, self.tcp_port));
                                if self.selected_role == AppRole::Server {
                                    ui.label(format!("Default Rate: ₱1 = {} min (₱10 = {} min)", self.minutes_per_peso, self.minutes_per_peso * 10));
                                    ui.label("Auto-Start: Elevated Scheduled Task (\\LanCafe\\LanCafeServer)");
                                    ui.label(RichText::new("Shortcuts: Creates Desktop & Start Menu 'LanCafe Server' shortcuts").color(p.prepaid));
                                } else {
                                    let mask = self.current_drive_mask();
                                    let cur_host = detect_hostname();
                                    let sanitized = sanitize_windows_hostname(&self.station_name)
                                        .unwrap_or_else(|| cur_host.clone());
                                    ui.label(format!("Station Display Label: {}", self.station_name));
                                    ui.label(format!("Windows Device Name: {} (current: {})", sanitized, cur_host));
                                    ui.label(format!("Hidden Drives (HKLM + HKCU): {} (mask {mask})", format_drive_mask_label(mask)));
                                    ui.label("Auto-Start: LanCafeClientSvc Windows Service (sole supervisor + Single-Instance Mutex)");
                                    ui.label(RichText::new("Shortcuts: Safe 'LanCafe Games' Desktop hub shortcut only (no admin/uninstall icons)").color(p.member));
                                    if !cur_host.eq_ignore_ascii_case(&sanitized) {
                                        ui.add_space(10.0);
                                        egui::Frame::none()
                                            .fill(p.open_time.linear_multiply(0.14))
                                            .stroke(Stroke::new(1.0_f32, p.open_time))
                                            .rounding(6.0)
                                            .inner_margin(10.0)
                                            .show(ui, |ui| {
                                                ui.label(
                                                    RichText::new(format!(
                                                        "Reboot notice: Windows will rename this PC from '{cur_host}' to '{sanitized}'. A reboot is required for Windows Settings and LAN NetBIOS to show the new device name."
                                                    ))
                                                    .color(p.open_time),
                                                );
                                            });
                                    }
                                }
                            });
                    }
                    _ => {
                        ui.label(RichText::new("Client Installation Complete — Restarting Windows...").size(18.0).strong().color(p.prepaid));
                        ui.add_space(10.0);
                        egui::Frame::none()
                            .fill(p.bg_card)
                            .stroke(Stroke::new(1.0_f32, p.border))
                            .rounding(8.0)
                            .inner_margin(16.0)
                            .show(ui, |ui| {
                                ui.label("LanCafe Client has been installed into:");
                                ui.label(RichText::new(&self.install_dir).strong());
                                ui.add_space(8.0);
                                ui.label(
                                    RichText::new("Windows is restarting automatically in a few seconds so LanCafeClientSvc, firewall rules, and kiosk protection activate cleanly on boot.")
                                        .color(p.text_muted),
                                );
                                if let Some((old_h, new_h)) = &self.rename_summary {
                                    ui.add_space(10.0);
                                    ui.label(
                                        RichText::new(format!("Windows Device Name Updated: {old_h} → {new_h}"))
                                            .strong()
                                            .color(p.open_time),
                                    );
                                }
                            });
                    }
                }

                if let Some(msg) = &self.status_msg {
                    ui.add_space(10.0);
                    ui.label(RichText::new(msg).color(p.offline).strong());
                }
            });
        });

        if self.outcome != WizardOutcome::Running {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

pub struct UninstallDialogApp {
    paths: DataPaths,
    cfg: AppConfig,
    exec_mode: LockExecutionMode,
    admin_password: String,
    status_msg: Option<(bool, String)>,
    done: bool,
}

impl UninstallDialogApp {
    pub fn new(paths: DataPaths, cfg: AppConfig, exec_mode: LockExecutionMode) -> Self {
        Self {
            paths,
            cfg,
            exec_mode,
            admin_password: String::new(),
            status_msg: None,
            done: false,
        }
    }
}

impl eframe::App for UninstallDialogApp {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        apply_theme(ctx, UiTheme::SlateDark);
        let p = UiTheme::SlateDark.palette();

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(6.0);
            ui.label(RichText::new("Uninstall LanCafe").size(20.0).strong().color(p.text_primary));
            ui.add_space(6.0);
            let is_client_locked = self.cfg.role == AppRole::Client
                && self.cfg.installed
                && !self.paths.maintenance_flag_file().is_file();
            let authorized = check_client_uninstall_authorized(
                &self.paths,
                &self.cfg,
                if self.admin_password.is_empty() {
                    None
                } else {
                    Some(&self.admin_password)
                },
            );

            if is_client_locked && !authorized {
                egui::Frame::none()
                    .fill(p.offline.linear_multiply(0.14))
                    .stroke(Stroke::new(1.0_f32, p.offline))
                    .rounding(8.0)
                    .inner_margin(12.0)
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("Protected Client Install")
                                .strong()
                                .color(p.offline),
                        );
                        ui.label(
                            "Manual uninstallation of LanCafe Client is blocked outside Maintenance Mode. Turn ON Maintenance Mode from the Server, or enter the offline Admin password below:",
                        );
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.label("Admin Password:");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.admin_password)
                                    .password(true)
                                    .desired_width(220.0),
                            );
                        });
                    });
            } else {
                egui::Frame::none()
                    .fill(p.bg_card)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .rounding(8.0)
                    .inner_margin(12.0)
                    .show(ui, |ui| {
                        ui.label("Uninstall will stop services, delete Scheduled Tasks, remove Firewall rules & shortcuts, and restore all Windows restrictions & hidden drives.");
                        ui.add_space(8.0);
                        ui.label(RichText::new("Choose what to do with your data folder:").strong());
                    });
            }

            ui.add_space(14.0);
            ui.add_enabled_ui(authorized && !self.done, |ui| {
                ui.horizontal(|ui| {
                    if ui
                        .add_sized(
                            Vec2::new(220.0, 36.0),
                            egui::Button::new("Keep Database & Config"),
                        )
                        .on_hover_text("Remove program files and OS hooks, but keep data\\ for future reinstall")
                        .clicked()
                    {
                        match run_uninstall(
                            self.exec_mode,
                            &self.paths,
                            &self.cfg,
                            UninstallDataChoice::KeepData,
                            Some(&self.admin_password),
                        ) {
                            Ok(msg) => {
                                self.status_msg = Some((true, msg));
                                self.done = true;
                            }
                            Err(e) => self.status_msg = Some((false, e.to_string())),
                        }
                    }
                    if ui
                        .add_sized(
                            Vec2::new(240.0, 36.0),
                            egui::Button::new(RichText::new("Delete Everything Completely").strong().color(egui::Color32::WHITE))
                                .fill(p.offline),
                        )
                        .on_hover_text("Remove 100% of installed files, database, configs, keys, and logs")
                        .clicked()
                    {
                        match run_uninstall(
                            self.exec_mode,
                            &self.paths,
                            &self.cfg,
                            UninstallDataChoice::DeleteEverything,
                            Some(&self.admin_password),
                        ) {
                            Ok(msg) => {
                                self.status_msg = Some((true, msg));
                                self.done = true;
                            }
                            Err(e) => self.status_msg = Some((false, e.to_string())),
                        }
                    }
                });
            });

            if let Some((ok, msg)) = &self.status_msg {
                ui.add_space(12.0);
                ui.label(RichText::new(msg).color(if *ok { p.prepaid } else { p.offline }).strong());
            }

            ui.add_space(14.0);
            if ui
                .add_sized(Vec2::new(110.0, 32.0), egui::Button::new(if self.done { "Close" } else { "Cancel" }))
                .clicked()
            {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
    }
}
