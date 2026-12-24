use crate::billing::{format_rate_summary, open_time_billable_pesos};
use crate::config::{format_duration_hms, format_pesos, format_pesos_exact};
use crate::security::policies::{compute_drive_mask, decode_drive_mask, format_drive_mask_label};
use crate::ui_server::ServerConsoleApp;
use egui::{Color32, Context, RichText, ScrollArea, Stroke, Ui};

const CTRL_H: f32 = 32.0;

fn tab_card(p: crate::ui_server::theme::Palette) -> egui::Frame {
    egui::Frame::none()
        .fill(p.bg_card)
        .stroke(Stroke::new(p.border_width, p.border))
        .rounding(8.0)
        .inner_margin(12.0)
}

pub fn render_members_tab(app: &mut ServerConsoleApp, ui: &mut Ui) {
    let p = app.theme.palette();
    let db = app.server.state.lock().db.clone();
    ui.heading("Members");
    ui.add_space(6.0);

    tab_card(p).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
            ui.label("Username:");
            ui.add_sized([132.0, CTRL_H], egui::TextEdit::singleline(&mut app.new_member_user).vertical_align(egui::Align::Center))
                .on_hover_text("Unique login name for the member");
            ui.label("Password:");
            ui.add_sized([124.0, CTRL_H], egui::TextEdit::singleline(&mut app.new_member_pass).password(true).vertical_align(egui::Align::Center))
                .on_hover_text("Minimum 4 characters (hashed via Argon2id)");
            ui.label("Initial ₱:");
            ui.add_sized([84.0, CTRL_H], egui::DragValue::new(&mut app.new_member_initial_pesos).range(0..=50_000))
                .on_hover_text("Opening wallet credit in pesos");
            if ui
                .add(egui::Button::new(RichText::new("+ Create Member").strong()).min_size(egui::vec2(0.0, CTRL_H)))
                .on_hover_text("Register this member account immediately")
                .clicked()
            {
                match db.create_user(
                    &app.new_member_user,
                    &app.new_member_pass,
                    "member",
                    &app.new_member_user,
                    app.new_member_initial_pesos * 100,
                ) {
                    Ok(_) => {
                        app.toast_info = Some(format!("Created member '{}'.", app.new_member_user));
                        app.new_member_user.clear();
                        app.new_member_pass.clear();
                        app.new_member_initial_pesos = 0;
                    }
                    Err(e) => app.toast_error = Some(e.to_string()),
                }
            }
        });
        ui.add_space(8.0);
        ui.separator();
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
            ui.label("Wallet Adjust:");
            ui.add_sized([90.0, CTRL_H], egui::DragValue::new(&mut app.member_topup_pesos).range(1..=10_000).prefix("₱"))
                .on_hover_text("Amount added or deducted when clicking the quick button beside a member");
            let add_btn = egui::Button::new(RichText::new("+ Add").color(if app.member_add_mode { Color32::BLACK } else { p.prepaid }).strong())
                .fill(if app.member_add_mode { p.prepaid } else { p.bg_panel })
                .stroke(Stroke::new(1.0_f32, p.prepaid))
                .min_size(egui::vec2(86.0, CTRL_H));
            if ui.add(add_btn).on_hover_text("Top up member wallet balance").clicked() {
                app.member_add_mode = true;
            }
            let sub_btn = egui::Button::new(RichText::new("− Subtract").color(if !app.member_add_mode { Color32::WHITE } else { p.offline }).strong())
                .fill(if !app.member_add_mode { p.offline } else { p.bg_panel })
                .stroke(Stroke::new(1.0_f32, p.offline))
                .min_size(egui::vec2(102.0, CTRL_H));
            if ui.add(sub_btn).on_hover_text("Deduct balance from member wallet (clamped at ₱0)").clicked() {
                app.member_add_mode = false;
            }
        });
    });

    ui.add_space(10.0);
    let members = db.list_users(Some("member")).unwrap_or_default();
    tab_card(p).show(ui, |ui| {
        ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
            egui::Grid::new("members_tbl")
                .striped(true)
                .min_col_width(100.0)
                .spacing([24.0, 10.0])
                .show(ui, |ui| {
                    for h in ["Username", "Balance", "Status", "Actions"] {
                        ui.label(RichText::new(h).strong().color(p.text_muted));
                    }
                    ui.end_row();
                    for m in members {
                        ui.label(&m.username);
                        ui.label(RichText::new(format_pesos_exact(m.balance_centavos)).strong().color(p.prepaid));
                        ui.label(if m.is_active { "Active" } else { "Disabled" });
                        ui.horizontal(|ui| {
                            let sign = if app.member_add_mode { "+" } else { "−" };
                            let delta = if app.member_add_mode {
                                app.member_topup_pesos * 100
                            } else {
                                -(app.member_topup_pesos * 100)
                            };
                            if ui
                                .add(egui::Button::new(format!("{sign}₱{}", app.member_topup_pesos)).min_size(egui::vec2(72.0, 28.0)))
                                .on_hover_text("Immediately apply wallet adjustment")
                                .clicked()
                            {
                                let _ = db.adjust_member_balance(
                                    m.id,
                                    delta,
                                    app.server.state.lock().active_cashier_id,
                                    if app.member_add_mode { "Cashier top-up" } else { "Cashier deduction" },
                                );
                            }
                            if ui
                                .add(egui::Button::new(if m.is_active { "Disable" } else { "Enable" }).min_size(egui::vec2(72.0, 28.0)))
                                .on_hover_text("Allow or prevent this member from logging in")
                                .clicked()
                            {
                                let _ = db.set_user_active(m.id, !m.is_active);
                            }
                        });
                        ui.end_row();
                    }
                });
        });
    });
}

pub fn render_vouchers_tab(app: &mut ServerConsoleApp, ui: &mut Ui) {
    let p = app.theme.palette();
    let db = app.server.state.lock().db.clone();
    ui.heading("Prepaid Time Vouchers");
    ui.add_space(6.0);

    tab_card(p).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
            ui.label("Count:");
            ui.add_sized([74.0, CTRL_H], egui::DragValue::new(&mut app.voucher_batch_count).range(1..=100))
                .on_hover_text("How many unique 6-character codes to generate");
            ui.label("Minutes:");
            ui.add_sized([84.0, CTRL_H], egui::DragValue::new(&mut app.voucher_minutes).range(1..=1440))
                .on_hover_text("Play time unlocked when redeemed");
            ui.label("Price ₱:");
            ui.add_sized([84.0, CTRL_H], egui::DragValue::new(&mut app.voucher_price_pesos).range(0..=5000))
                .on_hover_text("Sale price recorded in the cashier ledger");
            if ui
                .add(egui::Button::new(RichText::new("Generate Voucher Batch").strong()).min_size(egui::vec2(0.0, CTRL_H)))
                .on_hover_text("Create single-use voucher codes customers can enter on any idle Lock Screen")
                .clicked()
            {
                match db.generate_voucher_batch(
                    app.voucher_batch_count as usize,
                    app.voucher_price_pesos * 100,
                    app.voucher_minutes * 60,
                    app.server.state.lock().active_cashier_id,
                    true,
                ) {
                    Ok(created) => {
                        app.toast_info = Some(format!("Generated {} voucher(s).", created.len()));
                    }
                    Err(e) => app.toast_error = Some(e.to_string()),
                }
            }
        });
    });
    ui.add_space(10.0);

    let list = db.list_vouchers(None).unwrap_or_default();
    tab_card(p).show(ui, |ui| {
        ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
            egui::Grid::new("vouchers_tbl")
                .striped(true)
                .min_col_width(96.0)
                .spacing([24.0, 10.0])
                .show(ui, |ui| {
                    for h in ["Code", "Duration", "Price", "Status", "Action"] {
                        ui.label(RichText::new(h).strong().color(p.text_muted));
                    }
                    ui.end_row();
                    for v in list {
                        ui.label(RichText::new(&v.code).monospace().strong().size(15.0));
                        ui.label(format!("{} min", v.allocated_seconds / 60));
                        ui.label(format_pesos(v.price_centavos));
                        let col = match v.status.as_str() {
                            "unused" => p.prepaid,
                            "redeemed" => p.member,
                            _ => p.offline,
                        };
                        ui.colored_label(col, &v.status);
                        if v.status == "unused" {
                            if ui
                                .add(egui::Button::new("Void").min_size(egui::vec2(68.0, 28.0)))
                                .on_hover_text("Invalidate this unused voucher code")
                                .clicked()
                            {
                                let _ = db.void_voucher(&v.code);
                            }
                        } else {
                            ui.label("-");
                        }
                        ui.end_row();
                    }
                });
        });
    });
}

pub fn render_rates_tab(app: &mut ServerConsoleApp, ui: &mut Ui) {
    let p = app.theme.palette();
    let db = app.server.state.lock().db.clone();
    ui.heading("Rates & Promo Bundles");
    ui.separator();

    let tariffs = db.list_tariffs().unwrap_or_default();
    if let Some(def) = tariffs.first() {
        if app.edit_rate_seconds == 0 {
            app.edit_rate_seconds = def.seconds_per_peso;
            app.edit_min_open_pesos = def.min_open_pesos;
        }
    }

    ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        egui::Frame::none()
            .fill(p.bg_card)
            .stroke(Stroke::new(p.border_width, p.border))
            .rounding(8.0)
            .inner_margin(14.0)
            .show(ui, |ui| {
                ui.label(RichText::new("Standard Rate Editor").strong().size(15.0));
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label("Seconds per ₱1:");
                    ui.add(egui::DragValue::new(&mut app.edit_rate_seconds).range(10..=3600))
                        .on_hover_text("Default is 360 seconds (₱1 = 6 minutes)");
                    ui.label("Min Open Time ₱:");
                    ui.add(egui::DragValue::new(&mut app.edit_min_open_pesos).range(0..=500))
                        .on_hover_text("Minimum peso charge for any Open Time session");
                    if ui
                        .button("Save Rate Live")
                        .on_hover_text("Apply new rate immediately for new sessions and push to Clients")
                        .clicked()
                    {
                        match db.upsert_tariff(Some(1), "Standard Rate", app.edit_rate_seconds, app.edit_min_open_pesos, true) {
                            Ok(_) => {
                                app.server.broadcast_policies();
                                app.toast_info = Some(format!("Updated rate: {}", format_rate_summary(app.edit_rate_seconds)));
                            }
                            Err(e) => app.toast_error = Some(e.to_string()),
                        }
                    }
                });
                let s = app.edit_rate_seconds.max(10);
                let p61 = open_time_billable_pesos(61 * 60, s, app.edit_min_open_pesos);
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!(
                        "Preview: {}  |  60 min = ₱{}  |  61 min Open Time = ₱{}",
                        format_rate_summary(s),
                        open_time_billable_pesos(60 * 60, s, app.edit_min_open_pesos),
                        p61
                    ))
                    .color(p.accent),
                );
            });

        ui.add_space(14.0);
        ui.label(RichText::new("Promo Bundles").strong().size(15.0));
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label("Name:");
            ui.add(egui::TextEdit::singleline(&mut app.new_promo_name).desired_width(150.0))
                .on_hover_text("Bundle label (e.g., 3-Hour Pack)");
            ui.label("Minutes:");
            ui.add(egui::DragValue::new(&mut app.new_promo_minutes).range(10..=1440))
                .on_hover_text("Total duration included in bundle");
            ui.label("Price ₱:");
            ui.add(egui::DragValue::new(&mut app.new_promo_pesos).range(1..=5000))
                .on_hover_text("Fixed promo price");
            if ui
                .button("+ Add Promo")
                .on_hover_text("Add this bundle to the Left Inspector quick buttons")
                .clicked()
            {
                match db.add_promo(&app.new_promo_name, app.new_promo_pesos * 100, app.new_promo_minutes * 60) {
                    Ok(_) => {
                        app.new_promo_name.clear();
                        app.toast_info = Some("Promo bundle added.".into());
                    }
                    Err(e) => app.toast_error = Some(e.to_string()),
                }
            }
        });
        ui.add_space(8.0);
        for promo in db.list_promos().unwrap_or_default() {
            ui.horizontal(|ui| {
                ui.label(format!("{} — {} ({} min)", promo.name, format_pesos(promo.price_centavos), promo.seconds / 60));
                if ui.button("Delete").on_hover_text("Remove this promo bundle").clicked() {
                    let _ = db.delete_promo(promo.id);
                }
            });
        }
    });
}

pub fn render_apps_catalog_tab(app: &mut ServerConsoleApp, ui: &mut Ui) {
    let p = app.theme.palette();
    let db = app.server.state.lock().db.clone();
    ui.heading("Client Allowed Apps & Game Launcher Catalog");
    ui.label(RichText::new("Synced strictly inside the Client's [≡] Allowed Apps menu (zero Desktop shortcuts on Client PCs).").color(p.text_muted));
    ui.add_space(6.0);

    tab_card(p).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
            ui.label("Name:");
            ui.add_sized([140.0, CTRL_H], egui::TextEdit::singleline(&mut app.new_app_name).vertical_align(egui::Align::Center))
                .on_hover_text("Display name shown inside the Client app launcher");
            ui.label("Category:");
            let prev_h = ui.spacing().interact_size.y;
            ui.spacing_mut().interact_size.y = CTRL_H;
            egui::ComboBox::from_id_salt("app_cat")
                .selected_text(&app.new_app_cat)
                .width(96.0)
                .show_ui(ui, |ui| {
                    for c in ["Game", "Browser", "Tool"] {
                        ui.selectable_value(&mut app.new_app_cat, c.to_string(), c);
                    }
                });
            ui.spacing_mut().interact_size.y = prev_h;
            ui.label("EXE Path:");
            let exe_w = (ui.available_width() - 120.0).clamp(160.0, 360.0);
            ui.add_sized([exe_w, CTRL_H], egui::TextEdit::singleline(&mut app.new_app_path).vertical_align(egui::Align::Center))
                .on_hover_text("Full path on the Client PC (works even on hidden D:/E: game drives)");
            if ui
                .add(egui::Button::new(RichText::new("+ Add App").strong()).min_size(egui::vec2(0.0, CTRL_H)))
                .on_hover_text("Save and push immediately to all connected Clients")
                .clicked()
            {
                match db.add_app_catalog_entry(&app.new_app_name, &app.new_app_cat, &app.new_app_path, "") {
                    Ok(_) => {
                        app.new_app_name.clear();
                        app.new_app_path.clear();
                        app.server.broadcast_policies();
                        app.toast_info = Some("App added & pushed to Clients.".into());
                    }
                    Err(e) => app.toast_error = Some(e.to_string()),
                }
            }
        });
    });
    ui.add_space(10.0);

    ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        for a in db.list_app_catalog(false).unwrap_or_default() {
            tab_card(p).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
                    ui.label(RichText::new(format!("[{}]", a.category)).color(p.accent).strong());
                    ui.label(RichText::new(&a.name).strong());
                    if ui
                        .add(egui::Button::new("Remove").min_size(egui::vec2(72.0, 26.0)))
                        .on_hover_text("Delete entry and sync updated catalog to Clients")
                        .clicked()
                    {
                        let _ = db.delete_app_catalog_entry(a.id);
                        app.server.broadcast_policies();
                    }
                });
                ui.label(RichText::new(&a.exe_path).size(11.5).color(p.text_muted));
            });
            ui.add_space(6.0);
        }
    });
}

pub fn render_shift_tab(app: &mut ServerConsoleApp, ui: &mut Ui) {
    let p = app.theme.palette();
    let (db, cashier_id, cashier_name) = {
        let st = app.server.state.lock();
        (st.db.clone(), st.active_cashier_id, st.active_cashier_name.clone())
    };
    ui.heading("Cashier Shift & Z-Reading");
    ui.separator();

    let open_shift = db.current_open_shift().ok().flatten();
    let z = db.compute_z_reading(open_shift.as_ref().map(|s| s.id)).unwrap_or_default();

    ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        egui::Frame::none()
            .fill(p.bg_card)
            .stroke(Stroke::new(p.border_width, p.border))
            .rounding(8.0)
            .inner_margin(14.0)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if let Some(sh) = &open_shift {
                        ui.label(RichText::new(format!("Shift #{} OPEN ({})", sh.id, sh.cashier_name)).strong().color(p.prepaid));
                        ui.separator();
                        ui.label("Counted Drawer ₱:");
                        ui.add(egui::DragValue::new(&mut app.shift_counted_pesos).range(0..=500_000))
                            .on_hover_text("Actual cash counted in drawer at shift handover");
                        if ui
                            .button("Close Shift (Z-Read)")
                            .on_hover_text("Finalize shift summary and compare counted vs expected drawer cash")
                            .clicked()
                        {
                            match db.close_shift(sh.id, app.shift_counted_pesos * 100, "End of shift") {
                                Ok(res) => {
                                    app.toast_info = Some(format!(
                                        "Shift closed. Expected: {} | Counted: ₱{}",
                                        format_pesos(res.expected_drawer_centavos),
                                        app.shift_counted_pesos
                                    ));
                                }
                                Err(e) => app.toast_error = Some(e.to_string()),
                            }
                        }
                    } else {
                        ui.label("Opening Float ₱:");
                        ui.add(egui::DragValue::new(&mut app.shift_float_pesos).range(0..=100_000))
                            .on_hover_text("Starting change cash placed in the drawer");
                        if ui
                            .button("Open Cashier Shift")
                            .on_hover_text("Begin tracking transactions under a new cashier shift")
                            .clicked()
                        {
                            let _ = db.open_shift(cashier_id, &cashier_name, app.shift_float_pesos * 100);
                            app.toast_info = Some("Cashier shift opened.".into());
                        }
                    }
                });
            });

        ui.add_space(12.0);
        ui.label(RichText::new("Live Z-Reading Breakdown").strong().size(15.0));
        ui.add_space(8.0);

        let metrics = [
            ("Opening Float", format_pesos(z.opening_float_centavos), p.text_primary),
            ("Prepaid Sales", format_pesos(z.prepaid_centavos), p.prepaid),
            ("Promo Bundles", format_pesos(z.promo_centavos), p.accent),
            ("Open Time", format_pesos(z.open_time_centavos), p.open_time),
            ("Member Top-Ups", format_pesos(z.member_topup_centavos), p.member),
            ("Vouchers Issued", format_pesos(z.voucher_issue_centavos), p.paused),
            ("Expected Drawer", format_pesos(z.expected_drawer_centavos), p.prepaid),
        ];

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(12.0, 12.0);
            for (label, value, color) in metrics {
                egui::Frame::none()
                    .fill(p.bg_card)
                    .stroke(Stroke::new(p.border_width, p.border))
                    .rounding(8.0)
                    .inner_margin(12.0)
                    .show(ui, |ui| {
                        ui.set_min_width(156.0);
                        ui.label(RichText::new(label).size(11.5).color(p.text_muted));
                        ui.add_space(2.0);
                        ui.label(RichText::new(value).size(19.0).strong().color(color));
                    });
            }
        });
    });
}

pub fn render_reports_tab(app: &mut ServerConsoleApp, ui: &mut Ui) {
    let p = app.theme.palette();
    let (db, exports_dir) = {
        let st = app.server.state.lock();
        (st.db.clone(), st.paths.exports_dir.clone())
    };
    ui.heading("Reports & Ledger");
    ui.separator();

    let open_shift = db.current_open_shift().ok().flatten();
    let z = db.compute_z_reading(open_shift.as_ref().map(|s| s.id)).unwrap_or_default();

    egui::Frame::none()
        .fill(p.bg_card)
        .stroke(Stroke::new(p.border_width, p.border))
        .rounding(8.0)
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!("Net Sales: {}", format_pesos(z.net_sales_centavos)))
                        .strong()
                        .size(16.0)
                        .color(p.prepaid),
                );
                ui.separator();
                ui.label(
                    RichText::new(format!("Expected Drawer: {}", format_pesos(z.expected_drawer_centavos)))
                        .color(p.text_muted),
                );
                ui.separator();
                if ui
                    .button("Export Ledger CSV")
                    .on_hover_text("Save recent transactions as CSV in the Server exports folder")
                    .clicked()
                {
                    match db.export_ledger_csv(&exports_dir) {
                        Ok(path) => app.toast_info = Some(format!("Exported CSV: {}", path.display())),
                        Err(e) => app.toast_error = Some(e.to_string()),
                    }
                }
            });
        });

    ui.add_space(8.0);
    let txs = db.list_recent_ledger(200).unwrap_or_default();
    ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
        egui::Grid::new("ledger_tbl").striped(true).spacing([18.0, 6.0]).show(ui, |ui| {
            for h in ["ID", "Type", "Amount", "Tendered", "Change", "Note"] {
                ui.label(RichText::new(h).strong().color(p.text_muted));
            }
            ui.end_row();
            for t in txs {
                ui.label(t.id.to_string());
                ui.label(&t.tx_type);
                ui.label(format_pesos_exact(t.amount_centavos));
                ui.label(format_pesos_exact(t.tendered_centavos));
                ui.label(format_pesos_exact(t.change_centavos));
                ui.label(&t.note);
                ui.end_row();
            }
        });
    });
}

pub fn render_settings_tab(app: &mut ServerConsoleApp, ui: &mut Ui) {
    let p = app.theme.palette();
    let db = app.server.state.lock().db.clone();
    ui.heading("Settings & Client OS Restrictions");
    ui.separator();

    let mut pol = app.settings_draft.clone();
    let prev_pol = pol.clone();

    let mut letters = decode_drive_mask(pol.hidden_drives_mask);
    let mut hc = letters.contains(&'C');
    let mut hd = letters.contains(&'D');
    let mut he = letters.contains(&'E');
    let mut hf = letters.contains(&'F');
    let mut hg = letters.contains(&'G');

    ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        // Granular Client Restrictions Card (Live-synced on toggle!)
        egui::Frame::none()
            .fill(p.bg_card)
            .stroke(Stroke::new(p.border_width, p.border))
            .rounding(8.0)
            .inner_margin(14.0)
            .show(ui, |ui| {
                ui.label(RichText::new("Client OS Restrictions (Live Sync)").strong().size(15.0));
                ui.label(RichText::new("Toggling any switch below pushes updates immediately to all connected Clients.").size(11.5).color(p.text_muted));
                ui.add_space(8.0);

                ui.checkbox(&mut pol.block_task_manager, "Block Task Manager")
                    .on_hover_text("Sets DisableTaskMgr=1 in HKLM+HKCU, blocks Ctrl+Shift+Esc, and stops Taskmgr.exe / Process Explorer");
                ui.checkbox(&mut pol.block_control_panel_settings, "Block Control Panel & Windows Settings")
                    .on_hover_text("Sets NoControlPanel=1 in HKLM+HKCU and blocks SystemSettings.exe (ms-settings:), control.exe, and msconfig.exe");
                ui.checkbox(&mut pol.block_regedit_shells, "Block Registry Editor & Command Prompt / PowerShell / Terminal")
                    .on_hover_text("Sets DisableRegistryTools=1 in HKLM+HKCU and blocks regedit.exe, cmd.exe, powershell.exe, pwsh.exe, and wt.exe / Windows Terminal");
                ui.checkbox(&mut pol.hide_game_drives_enabled, "Hide Game Drives (NoDrives + NoViewOnDrive)")
                    .on_hover_text("Applies both NoDrives and NoViewOnDrive to HKLM & HKCU and refreshes Explorer immediately without reboot. NTFS file permissions stay normal so games/launchers update freely.");

                ui.add_enabled_ui(pol.hide_game_drives_enabled, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.add_space(22.0);
                        ui.label("Hidden Drives:");
                        ui.checkbox(&mut hc, "C:").on_hover_text("Hide OS drive C: in File Explorer");
                        ui.checkbox(&mut hd, "D:").on_hover_text("Hide game drive D: in File Explorer");
                        ui.checkbox(&mut he, "E:").on_hover_text("Hide game drive E: in File Explorer");
                        ui.checkbox(&mut hf, "F:").on_hover_text("Hide drive F: in File Explorer");
                        ui.checkbox(&mut hg, "G:").on_hover_text("Hide drive G: in File Explorer");
                        letters.clear();
                        if hc { letters.push('C'); }
                        if hd { letters.push('D'); }
                        if he { letters.push('E'); }
                        if hf { letters.push('F'); }
                        if hg { letters.push('G'); }
                        pol.hidden_drives_mask = compute_drive_mask(&letters);
                        ui.label(RichText::new(format!("Mask {} ({})", pol.hidden_drives_mask, format_drive_mask_label(pol.hidden_drives_mask))).color(p.text_muted));
                    });
                });

                ui.add_space(4.0);
                ui.checkbox(&mut pol.block_alt_tab_when_active, "Block Alt+Tab & Alt+F4 even during active paid sessions")
                    .on_hover_text("OFF (default): blocked on Lock Screen, allowed while gaming so users can switch apps. ON: always blocked.");
            });

        ui.add_space(12.0);

        // 1-Click LAN Auto-Updater Card (zero uninstall needed!)
        egui::Frame::none()
            .fill(p.bg_card)
            .stroke(Stroke::new(p.border_width, p.border))
            .rounding(8.0)
            .inner_margin(14.0)
            .show(ui, |ui| {
                let stations = app.server.list_stations_snapshot();
                let connected_cnt = stations.iter().filter(|s| s.connected).count();
                let outdated_cnt = stations
                    .iter()
                    .filter(|s| s.connected && !s.client_version.is_empty() && s.client_version != crate::config::APP_VERSION)
                    .count();
                ui.label(RichText::new("1-Click LAN Client Auto-Updater").strong().size(15.0));
                ui.label(
                    RichText::new(format!(
                        "Server v{}  •  {connected_cnt} connected client(s)  •  {outdated_cnt} update(s) available. Active paid sessions automatically queue the update until the session ends.",
                        crate::config::APP_VERSION
                    ))
                    .size(11.5)
                    .color(p.text_muted),
                );
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(10.0, 6.0);
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Push This Server's lancafe.exe to All Clients")
                                    .strong()
                                    .color(Color32::WHITE),
                            )
                            .fill(p.accent)
                            .min_size(egui::vec2(0.0, CTRL_H)),
                        )
                        .on_hover_text("Stream this Server's own signed lancafe.exe to every connected Client over encrypted LAN")
                        .clicked()
                    {
                        match std::env::current_exe() {
                            Ok(exe) => match app.server.push_update_binary(&exe, None) {
                                Ok(n) => app.toast_info = Some(format!("Pushing v{} to {n} client(s)...", crate::config::APP_VERSION)),
                                Err(e) => app.toast_error = Some(e.to_string()),
                            },
                            Err(e) => app.toast_error = Some(e.to_string()),
                        }
                    }
                    if ui
                        .add(egui::Button::new("Select Custom lancafe.exe...").min_size(egui::vec2(0.0, CTRL_H)))
                        .on_hover_text("Choose a newer lancafe.exe file to verify (SHA-256 + Ed25519) and push to all Clients")
                        .clicked()
                    {
                        if let Some(custom_path) = crate::ui_server::pick_custom_exe_file() {
                            match app.server.push_update_binary(&custom_path, None) {
                                Ok(n) => app.toast_info = Some(format!("Pushing {} to {n} client(s)...", custom_path.display())),
                                Err(e) => app.toast_error = Some(e.to_string()),
                            }
                        }
                    }
                });
            });

        ui.add_space(12.0);

        // Customizable Idle Auto-Shutdown (Power Saver) Card
        egui::Frame::none()
            .fill(p.bg_card)
            .stroke(Stroke::new(p.border_width, p.border))
            .rounding(8.0)
            .inner_margin(14.0)
            .show(ui, |ui| {
                ui.label(RichText::new("Idle Auto-Shutdown (Power Saver)").strong().size(15.0));
                ui.label(
                    RichText::new("Shows a 20-second cancelable countdown on the Lock Screen before cleanly shutting down idle PCs (never affects active sessions or Maintenance Mode).")
                        .size(11.5)
                        .color(p.text_muted),
                );
                ui.add_space(8.0);
                ui.checkbox(&mut pol.idle_shutdown_enabled, "Enable Idle Auto-Shutdown")
                    .on_hover_text("Automatically shut down locked/idle Client PCs after the timeout below");
                ui.add_enabled_ui(pol.idle_shutdown_enabled, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                        ui.label("Timeout:");
                        for m in [5i64, 10, 15, 30] {
                            let active = pol.idle_shutdown_minutes == m;
                            let btn = egui::Button::new(format!("{m} min"))
                                .fill(if active { p.accent } else { p.bg_panel })
                                .min_size(egui::vec2(64.0, 28.0));
                            if ui
                                .add(btn)
                                .on_hover_text(format!("Set idle auto-shutdown timeout to {m} minutes"))
                                .clicked()
                            {
                                pol.idle_shutdown_minutes = m;
                            }
                        }
                        ui.label("Custom:");
                        ui.add_sized([82.0, 28.0], egui::DragValue::new(&mut pol.idle_shutdown_minutes).range(1..=240).suffix(" min"))
                            .on_hover_text("Custom timeout in minutes (1–240)");
                    });
                });
            });

        ui.add_space(12.0);

        egui::Frame::none()
            .fill(p.bg_card)
            .stroke(Stroke::new(p.border_width, p.border))
            .rounding(8.0)
            .inner_margin(14.0)
            .show(ui, |ui| {
                ui.label(RichText::new("General Cafe, Timer Pill & Session Settings").strong().size(15.0));
                ui.add_space(8.0);
                egui::Grid::new("settings_grid").num_columns(2).spacing([18.0, 10.0]).show(ui, |ui| {
                    let field_w = (ui.available_width() * 0.48).clamp(140.0, 320.0);
                    ui.label("Cafe Name:")
                        .on_hover_text("Displayed on Server console and Client Lock Screen");
                    ui.add(egui::TextEdit::singleline(&mut pol.cafe_name).desired_width(field_w));
                    ui.end_row();

                    ui.label("Minimal Timer Pill (Bottom-Right):")
                        .on_hover_text("ON (default): shows ONLY remaining time above taskbar (right-click pill or tray icon for Apps & Chat). OFF: shows menu & hide buttons.");
                    ui.checkbox(&mut pol.timer_time_only_mode, "Time-Only Minimal Mode");
                    ui.end_row();

                    ui.label("Low-Time Audio Chime:")
                        .on_hover_text("Play a soft Windows notification chime alongside the top-right auto-fading 5m / 1m warning toast");
                    ui.checkbox(&mut pol.low_time_audio_chime, "Play soft chime on 5m / 1m warning");
                    ui.end_row();

                    ui.label("Guest Self-End Option:")
                        .on_hover_text("Allow Walk-in Guest sessions to end their session from the Client timer pill menu");
                    ui.checkbox(&mut pol.allow_guest_self_end, "Enable Guest Self-End");
                    ui.end_row();

                    ui.label("Close Launchers on Session End:")
                        .on_hover_text("Closes Steam, Riot Client, Epic, and Battle.net + wipes Clipboard when a session finishes");
                    ui.checkbox(&mut pol.close_launchers_on_end, "Close game launchers & wipe Clipboard");
                    ui.end_row();

                    ui.label("Open Time Cancel Grace (sec):")
                        .on_hover_text("Allows voiding accidental Open Time starts at ₱0 within this window");
                    ui.add(egui::DragValue::new(&mut pol.cancel_grace_seconds).range(0..=300));
                    ui.end_row();

                    ui.label("TOFU Client Auto-Approve:")
                        .on_hover_text("Automatically approve newly discovered LAN client PCs");
                    ui.checkbox(&mut pol.auto_approve_clients, "Auto-approve new LAN PCs");
                    ui.end_row();

                    ui.label("Process Allowlist (CSV):")
                        .on_hover_text("Comma-separated executable names spared during watchdog & session-end cleanup");
                    let csv_w = (ui.available_width() - 24.0).clamp(160.0, 420.0);
                    ui.add(egui::TextEdit::singleline(&mut pol.app_allowlist_csv).desired_width(csv_w));
                    ui.end_row();
                });
            });

        // Instant live sync whenever any restriction, timer pill, chime, or idle-shutdown setting changes
        let restrictions_changed = pol.block_task_manager != prev_pol.block_task_manager
            || pol.block_control_panel_settings != prev_pol.block_control_panel_settings
            || pol.block_regedit_shells != prev_pol.block_regedit_shells
            || pol.hide_game_drives_enabled != prev_pol.hide_game_drives_enabled
            || pol.hidden_drives_mask != prev_pol.hidden_drives_mask
            || pol.block_alt_tab_when_active != prev_pol.block_alt_tab_when_active
            || pol.timer_time_only_mode != prev_pol.timer_time_only_mode
            || pol.low_time_audio_chime != prev_pol.low_time_audio_chime
            || pol.idle_shutdown_enabled != prev_pol.idle_shutdown_enabled
            || pol.idle_shutdown_minutes != prev_pol.idle_shutdown_minutes;

        app.settings_draft = pol.clone();
        if restrictions_changed {
            if db.save_global_policies(&pol).is_ok() {
                app.server.broadcast_policies();
                app.toast_info = Some("Setting updated and synced live to all Clients.".into());
            }
        }

        ui.add_space(12.0);
        if ui
            .add(egui::Button::new(RichText::new("Save & Sync All Settings").strong()))
            .on_hover_text("Persist all cafe settings and broadcast policies to every connected Client")
            .clicked()
        {
            match db.save_global_policies(&pol) {
                Ok(_) => {
                    app.server.broadcast_policies();
                    app.toast_info = Some("Settings saved and synced to all connected Clients.".into());
                }
                Err(e) => app.toast_error = Some(e.to_string()),
            }
        }
    });
}

pub fn render_modals(app: &mut ServerConsoleApp, ctx: &Context) {
    render_live_focus_modal(app, ctx);

    if let Some(pc) = app.active_checkout.clone() {
        egui::Window::new(format!("Checkout — {}", pc.terminal_name))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                let due_p = pc.amount_centavos / 100;
                ui.label(format!("Elapsed Time: {}", format_duration_hms(pc.elapsed_seconds)));
                ui.label(format!("Rate Snapshot: {}", format_rate_summary(pc.rate_seconds_per_peso)));
                ui.label(RichText::new(format!("Total Due: ₱{due_p}")).size(24.0).strong());
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("Cash Tendered ₱:");
                    ui.add(egui::DragValue::new(&mut app.tendered_pesos).range(0..=100_000))
                        .on_hover_text("Amount handed by customer to compute change");
                });
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button(format!("Exact (₱{due_p})"))
                        .on_hover_text("Set cash tendered to the exact amount due")
                        .clicked()
                    {
                        app.tendered_pesos = due_p;
                    }
                    for q in [20, 50, 100, 500].into_iter().filter(|&q| q != due_p) {
                        if ui
                            .button(format!("₱{q}"))
                            .on_hover_text("Set cash tendered quickly")
                            .clicked()
                        {
                            app.tendered_pesos = q;
                        }
                    }
                });
                let change = (app.tendered_pesos - due_p).max(0);
                ui.label(RichText::new(format!("Change: ₱{change}")).size(16.0).strong());
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui
                        .button("Confirm Paid")
                        .on_hover_text("Record payment in the cashier ledger and clear checkout")
                        .clicked()
                    {
                        let _ = app.server.settle_checkout(&pc.session_id, app.tendered_pesos * 100, None);
                        app.active_checkout = None;
                    }
                    if pc.can_void_grace
                        && ui
                            .button("Void (Grace Period)")
                            .on_hover_text("Cancel accidental start at ₱0 (logged to audit history)")
                            .clicked()
                    {
                        let _ = app.server.settle_checkout(&pc.session_id, 0, Some("Accidental start cancel grace"));
                        app.active_checkout = None;
                    }
                    if ui.button("Cancel").on_hover_text("Keep checkout pending and close this dialog").clicked() {
                        app.active_checkout = None;
                    }
                });
            });
    }

    if app.show_transfer_modal {
        let src_id = app.transfer_source_id.clone();
        let idle_targets: Vec<_> = app
            .server
            .list_stations_snapshot()
            .into_iter()
            .filter(|s| s.session.is_none() && Some(&s.id) != src_id.as_ref())
            .collect();
        egui::Window::new("Transfer Session to Another PC")
            .collapsible(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                if idle_targets.is_empty() {
                    ui.label("No idle target stations available.");
                } else {
                    ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                        for t in idle_targets {
                            if ui
                                .button(format!("Move to {} ({})", t.display_name, t.last_ip))
                                .on_hover_text("Atomically move the active session and lock the old PC")
                                .clicked()
                            {
                                if let Some(src) = &src_id {
                                    match app.server.transfer_session(src, &t.id) {
                                        Ok(_) => {
                                            app.selected_terminal_id = Some(t.id.clone());
                                            app.toast_info = Some(format!("Transferred to {}.", t.display_name));
                                        }
                                        Err(e) => app.toast_error = Some(e.to_string()),
                                    }
                                }
                                app.show_transfer_modal = false;
                            }
                        }
                    });
                }
                ui.add_space(6.0);
                if ui.button("Close").on_hover_text("Cancel transfer").clicked() {
                    app.show_transfer_modal = false;
                }
            });
    }
}

fn render_live_focus_modal(app: &mut ServerConsoleApp, ctx: &Context) {
    let Some(tid) = app.focus_live_station_id.clone() else {
        return;
    };
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        app.focus_live_station_id = None;
        return;
    }

    let p = app.theme.palette();
    let station = app
        .server
        .list_stations_snapshot()
        .into_iter()
        .find(|s| s.id == tid);

    let title = station
        .as_ref()
        .map(|s| format!("Live Screen — {}", s.display_name))
        .unwrap_or_else(|| "Live Screen View".into());

    let screen = ctx.screen_rect().size();
    let win_w = (screen.x * 0.88).clamp(560.0, 1180.0);
    let win_h = (screen.y * 0.86).clamp(380.0, 780.0);

    let mut close_clicked = false;
    egui::Window::new(title)
        .collapsible(false)
        .resizable(true)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .default_size([win_w, win_h])
        .show(ctx, |ui| {
            // Top 32px control bar
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                if let Some(ref st) = station {
                    let sstate = st.state();
                    let sc = p.status_color(sstate);
                    ui.colored_label(sc, format!("{} {}", sstate.glyph(), sstate.label()));
                    if let Some(ref sess) = st.session {
                        let t_txt = if sess.mode == "open_time" {
                            format_duration_hms(sess.elapsed_seconds)
                        } else {
                            format_duration_hms(sess.remaining_seconds())
                        };
                        ui.separator();
                        ui.label(RichText::new(format!("{} • {t_txt}", sess.display_label)).monospace());
                    }
                    ui.separator();
                    ui.label(RichText::new("1280×720 • 4–5 FPS").size(11.5).color(p.text_muted));
                    ui.separator();
                    if st.session.is_some()
                        && ui
                            .add(egui::Button::new("Pause / Resume").min_size(egui::vec2(0.0, 28.0)))
                            .on_hover_text("Pause or resume this customer's session")
                            .clicked()
                    {
                        let _ = app.server.toggle_pause(&st.id);
                    }
                    if ui
                        .add(egui::Button::new(if st.in_maintenance { "Re-Lock PC" } else { "Maint" }).min_size(egui::vec2(0.0, 28.0)))
                        .on_hover_text("Toggle Admin Maintenance Mode")
                        .clicked()
                    {
                        app.server.set_maintenance(&st.id, !st.in_maintenance);
                    }
                }
                if ui
                    .add(egui::Button::new(RichText::new("Close Live View").strong()).min_size(egui::vec2(0.0, 28.0)))
                    .on_hover_text("Close focus view and stop streaming immediately (Esc)")
                    .clicked()
                {
                    close_clicked = true;
                }
            });
            ui.add_space(6.0);
            ui.separator();
            ui.add_space(6.0);

            // Aspect-ratio-preserving 16:9 dark canvas
            let avail = ui.available_size();
            let canvas_w = avail.x.max(200.0);
            let canvas_h = avail.y.max(150.0);
            let (vp_rect, _) = ui.allocate_exact_size(egui::vec2(canvas_w, canvas_h), egui::Sense::hover());
            ui.painter().rect_filled(vp_rect, 6.0, Color32::from_rgb(0x0B, 0x0F, 0x15));

            let connected = station.as_ref().map(|s| s.connected).unwrap_or(false);
            if connected {
                if let Some((tex_id, fw, fh, _ts)) = app.get_or_update_live_texture(ctx, &tid) {
                    let fit = (vp_rect.width() / fw as f32).min(vp_rect.height() / fh as f32);
                    let draw_sz = egui::vec2(fw as f32 * fit, fh as f32 * fit);
                    let draw_rect = egui::Rect::from_center_size(vp_rect.center(), draw_sz);
                    ui.painter().image(
                        tex_id,
                        draw_rect,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                } else {
                    ui.painter().text(
                        vp_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "Requesting live 1280×720 stream from Client...",
                        egui::FontId::proportional(15.0),
                        p.text_muted,
                    );
                }
            } else {
                ui.painter().text(
                    vp_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "Station disconnected",
                    egui::FontId::proportional(15.0),
                    p.offline,
                );
            }
            ui.painter().rect_stroke(vp_rect, 6.0, Stroke::new(1.0_f32, p.border));
        });

    if close_clicked {
        app.focus_live_station_id = None;
    }
}
