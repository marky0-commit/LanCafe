use crate::billing::{format_rate_summary, open_time_billable_pesos};
use crate::config::{format_duration_hms, format_pesos, format_pesos_exact};
use crate::security::policies::{compute_drive_mask, decode_drive_mask, format_drive_mask_label};
use crate::ui_server::ServerConsoleApp;
use egui::{Color32, Context, RichText, ScrollArea, Stroke, Ui};

pub fn render_members_tab(app: &mut ServerConsoleApp, ui: &mut Ui) {
    let p = app.theme.palette();
    let db = app.server.state.lock().db.clone();
    ui.heading("Members");
    ui.separator();

    ui.horizontal_wrapped(|ui| {
        ui.label("Username:");
        ui.add(egui::TextEdit::singleline(&mut app.new_member_user).desired_width(120.0))
            .on_hover_text("Unique login name for the member");
        ui.label("Password:");
        ui.add(egui::TextEdit::singleline(&mut app.new_member_pass).password(true).desired_width(110.0))
            .on_hover_text("Minimum 4 characters (hashed via Argon2id)");
        ui.label("Initial ₱:");
        ui.add(egui::DragValue::new(&mut app.new_member_initial_pesos).range(0..=50_000))
            .on_hover_text("Opening wallet credit in pesos");
        if ui
            .button("+ Create Member")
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
    ui.add_space(10.0);

    let members = db.list_users(Some("member")).unwrap_or_default();
    ui.horizontal_wrapped(|ui| {
        ui.label("Wallet Adjust:");
        ui.add(egui::DragValue::new(&mut app.member_topup_pesos).range(1..=10_000).prefix("₱"))
            .on_hover_text("Amount added or deducted when clicking the quick button beside a member");
        let add_btn = egui::Button::new(RichText::new("+ Add").color(if app.member_add_mode { Color32::BLACK } else { p.prepaid }).strong())
            .fill(if app.member_add_mode { p.prepaid } else { p.bg_card });
        if ui.add(add_btn).on_hover_text("Top up member wallet balance").clicked() {
            app.member_add_mode = true;
        }
        let sub_btn = egui::Button::new(RichText::new("− Subtract").color(if !app.member_add_mode { Color32::WHITE } else { p.offline }).strong())
            .fill(if !app.member_add_mode { p.offline } else { p.bg_card });
        if ui.add(sub_btn).on_hover_text("Deduct balance from member wallet (clamped at ₱0)").clicked() {
            app.member_add_mode = false;
        }
    });
    ui.add_space(8.0);

    ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
        egui::Grid::new("members_tbl").striped(true).spacing([20.0, 8.0]).show(ui, |ui| {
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
                        .button(format!("{sign}₱{}", app.member_topup_pesos))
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
                        .button(if m.is_active { "Disable" } else { "Enable" })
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
}

pub fn render_vouchers_tab(app: &mut ServerConsoleApp, ui: &mut Ui) {
    let p = app.theme.palette();
    let db = app.server.state.lock().db.clone();
    ui.heading("Prepaid Time Vouchers");
    ui.separator();

    ui.horizontal_wrapped(|ui| {
        ui.label("Count:");
        ui.add(egui::DragValue::new(&mut app.voucher_batch_count).range(1..=100))
            .on_hover_text("How many unique 6-character codes to generate");
        ui.label("Minutes:");
        ui.add(egui::DragValue::new(&mut app.voucher_minutes).range(1..=1440))
            .on_hover_text("Play time unlocked when redeemed");
        ui.label("Price ₱:");
        ui.add(egui::DragValue::new(&mut app.voucher_price_pesos).range(0..=5000))
            .on_hover_text("Sale price recorded in the cashier ledger");
        if ui
            .button("Generate Voucher Batch")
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
    ui.add_space(10.0);

    let list = db.list_vouchers(None).unwrap_or_default();
    ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
        egui::Grid::new("vouchers_tbl").striped(true).spacing([20.0, 8.0]).show(ui, |ui| {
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
                        .button("Void")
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
    ui.separator();

    ui.horizontal_wrapped(|ui| {
        ui.label("Name:");
        ui.add(egui::TextEdit::singleline(&mut app.new_app_name).desired_width(130.0))
            .on_hover_text("Display name shown inside the Client app launcher");
        ui.label("Category:");
        egui::ComboBox::from_id_salt("app_cat").selected_text(&app.new_app_cat).show_ui(ui, |ui| {
            for c in ["Game", "Browser", "Tool"] {
                ui.selectable_value(&mut app.new_app_cat, c.to_string(), c);
            }
        });
        ui.label("EXE Path:");
        let exe_w = (ui.available_width() - 120.0).clamp(140.0, 340.0);
        ui.add(egui::TextEdit::singleline(&mut app.new_app_path).desired_width(exe_w))
            .on_hover_text("Full path on the Client PC (works even on hidden D:/E: game drives)");
        if ui
            .button("+ Add App")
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
    ui.add_space(10.0);

    ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        for a in db.list_app_catalog(false).unwrap_or_default() {
            egui::Frame::none()
                .fill(p.bg_card)
                .stroke(Stroke::new(1.0_f32, p.border))
                .rounding(6.0)
                .inner_margin(8.0)
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
                        ui.label(RichText::new(format!("[{}]", a.category)).color(p.accent).strong());
                        ui.label(RichText::new(&a.name).strong());
                        if ui.button("Remove").on_hover_text("Delete entry and sync updated catalog to Clients").clicked() {
                            let _ = db.delete_app_catalog_entry(a.id);
                            app.server.broadcast_policies();
                        }
                    });
                    ui.label(RichText::new(&a.exe_path).size(11.5).color(p.text_muted));
                });
            ui.add_space(4.0);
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

        egui::Frame::none()
            .fill(p.bg_card)
            .stroke(Stroke::new(p.border_width, p.border))
            .rounding(8.0)
            .inner_margin(14.0)
            .show(ui, |ui| {
                ui.label(RichText::new("General Cafe & Session Settings").strong().size(15.0));
                ui.add_space(8.0);
                egui::Grid::new("settings_grid").num_columns(2).spacing([18.0, 10.0]).show(ui, |ui| {
                    let field_w = (ui.available_width() * 0.48).clamp(140.0, 320.0);
                    ui.label("Cafe Name:")
                        .on_hover_text("Displayed on Server console and Client Lock Screen");
                    ui.add(egui::TextEdit::singleline(&mut pol.cafe_name).desired_width(field_w));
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

                    ui.label("Idle Auto-Shutdown (min, 0=off):")
                        .on_hover_text("Automatically shut down PCs left idle for this many minutes (0 disables)");
                    ui.add(egui::DragValue::new(&mut pol.idle_shutdown_minutes).range(0..=240));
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

        // Instant live sync whenever any restriction toggle or drive checkbox changes
        let restrictions_changed = pol.block_task_manager != prev_pol.block_task_manager
            || pol.block_control_panel_settings != prev_pol.block_control_panel_settings
            || pol.block_regedit_shells != prev_pol.block_regedit_shells
            || pol.hide_game_drives_enabled != prev_pol.hide_game_drives_enabled
            || pol.hidden_drives_mask != prev_pol.hidden_drives_mask
            || pol.block_alt_tab_when_active != prev_pol.block_alt_tab_when_active;

        app.settings_draft = pol.clone();
        if restrictions_changed {
            if db.save_global_policies(&pol).is_ok() {
                app.server.broadcast_policies();
                app.toast_info = Some("Restriction updated and synced live to all Clients.".into());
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
