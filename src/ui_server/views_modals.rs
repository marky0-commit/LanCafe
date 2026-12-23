use crate::billing::{format_rate_summary, open_time_billable_pesos};
use crate::config::{format_duration_hms, format_pesos, format_pesos_exact};
use crate::security::policies::{compute_drive_mask, decode_drive_mask, format_drive_mask_label};
use crate::ui_server::ServerConsoleApp;
use egui::{Context, RichText, ScrollArea, Ui};

pub fn render_members_tab(app: &mut ServerConsoleApp, ui: &mut Ui) {
    let p = app.theme.palette();
    let db = app.server.state.lock().db.clone();
    ui.heading("Members");
    ui.separator();

    ui.horizontal_wrapped(|ui| {
        ui.label("Username:");
        ui.add(egui::TextEdit::singleline(&mut app.new_member_user).desired_width(120.0));
        ui.label("Password:");
        ui.add(egui::TextEdit::singleline(&mut app.new_member_pass).password(true).desired_width(110.0));
        ui.label("Initial ₱:");
        ui.add(egui::DragValue::new(&mut app.new_member_initial_pesos).range(0..=50_000));
        if ui.button("+ Create Member").clicked() {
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

    let members = db.list_users(Some("member")).unwrap_or_default();
    ui.horizontal(|ui| {
        ui.label("Quick Top-Up Amount:");
        ui.add(egui::DragValue::new(&mut app.member_topup_pesos).range(1..=10_000).prefix("₱"));
    });
    ui.add_space(6.0);

    ScrollArea::vertical().show(ui, |ui| {
        egui::Grid::new("members_tbl").striped(true).spacing([18.0, 6.0]).show(ui, |ui| {
            for h in ["Username", "Balance", "Status", "Actions"] {
                ui.label(RichText::new(h).strong().color(p.text_muted));
            }
            ui.end_row();
            for m in members {
                ui.label(&m.username);
                ui.label(RichText::new(format_pesos_exact(m.balance_centavos)).strong().color(p.prepaid));
                ui.label(if m.is_active { "Active" } else { "Disabled" });
                ui.horizontal(|ui| {
                    if ui.button(format!("+₱{}", app.member_topup_pesos)).clicked() {
                        let _ = db.topup_member(m.id, app.member_topup_pesos * 100, app.server.state.lock().active_cashier_id, "Cashier top-up");
                    }
                    if ui.button(if m.is_active { "Disable" } else { "Enable" }).clicked() {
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
        ui.add(egui::DragValue::new(&mut app.voucher_batch_count).range(1..=100));
        ui.label("Minutes:");
        ui.add(egui::DragValue::new(&mut app.voucher_minutes).range(1..=1440));
        ui.label("Price ₱:");
        ui.add(egui::DragValue::new(&mut app.voucher_price_pesos).range(0..=5000));
        if ui.button("Generate Voucher Batch").clicked() {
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
    ui.add_space(8.0);

    let list = db.list_vouchers(None).unwrap_or_default();
    ScrollArea::vertical().show(ui, |ui| {
        egui::Grid::new("vouchers_tbl").striped(true).spacing([18.0, 6.0]).show(ui, |ui| {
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
                    if ui.button("Void").clicked() {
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

    egui::Frame::group(ui.style()).fill(p.bg_card).inner_margin(12.0).show(ui, |ui| {
        ui.label(RichText::new("Standard Rate Editor").strong().size(15.0));
        ui.horizontal_wrapped(|ui| {
            ui.label("Seconds per ₱1:");
            ui.add(egui::DragValue::new(&mut app.edit_rate_seconds).range(10..=3600));
            ui.label("Min Open Time ₱:");
            ui.add(egui::DragValue::new(&mut app.edit_min_open_pesos).range(0..=500));
            if ui.button("Save Rate Live").clicked() {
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

    ui.add_space(12.0);
    ui.label(RichText::new("Promo Bundles (#8)").strong().size(15.0));
    ui.horizontal_wrapped(|ui| {
        ui.label("Name:");
        ui.add(egui::TextEdit::singleline(&mut app.new_promo_name).desired_width(140.0));
        ui.label("Minutes:");
        ui.add(egui::DragValue::new(&mut app.new_promo_minutes).range(10..=1440));
        ui.label("Price ₱:");
        ui.add(egui::DragValue::new(&mut app.new_promo_pesos).range(1..=5000));
        if ui.button("+ Add Promo").clicked() {
            match db.add_promo(&app.new_promo_name, app.new_promo_pesos * 100, app.new_promo_minutes * 60) {
                Ok(_) => {
                    app.new_promo_name.clear();
                    app.toast_info = Some("Promo bundle added.".into());
                }
                Err(e) => app.toast_error = Some(e.to_string()),
            }
        }
    });
    ui.add_space(6.0);
    for promo in db.list_promos().unwrap_or_default() {
        ui.horizontal(|ui| {
            ui.label(format!("{} — {} ({} min)", promo.name, format_pesos(promo.price_centavos), promo.seconds / 60));
            if ui.button("Delete").clicked() {
                let _ = db.delete_promo(promo.id);
            }
        });
    }
}

pub fn render_apps_catalog_tab(app: &mut ServerConsoleApp, ui: &mut Ui) {
    let p = app.theme.palette();
    let db = app.server.state.lock().db.clone();
    ui.heading("Client Game & App Launcher Catalog (#1)");
    ui.label(RichText::new("Pushed to every Client's Mini-HUD [Apps] drawer so customers never need Explorer.").color(p.text_muted));
    ui.separator();

    ui.horizontal_wrapped(|ui| {
        ui.label("Name:");
        ui.add(egui::TextEdit::singleline(&mut app.new_app_name).desired_width(130.0));
        ui.label("Category:");
        egui::ComboBox::from_id_salt("app_cat").selected_text(&app.new_app_cat).show_ui(ui, |ui| {
            for c in ["Game", "Browser", "Tool"] {
                ui.selectable_value(&mut app.new_app_cat, c.to_string(), c);
            }
        });
        ui.label("EXE Path:");
        ui.add(egui::TextEdit::singleline(&mut app.new_app_path).desired_width(240.0));
        if ui.button("+ Add App").clicked() {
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
    ui.add_space(8.0);

    for a in db.list_app_catalog(false).unwrap_or_default() {
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("[{}]", a.category)).color(p.accent));
            ui.label(RichText::new(&a.name).strong());
            ui.label(RichText::new(&a.exe_path).color(p.text_muted));
            if ui.button("Remove").clicked() {
                let _ = db.delete_app_catalog_entry(a.id);
                app.server.broadcast_policies();
            }
        });
    }
}

pub fn render_shifts_ledger_tab(app: &mut ServerConsoleApp, ui: &mut Ui) {
    let p = app.theme.palette();
    let (db, exports_dir, cashier_id, cashier_name) = {
        let st = app.server.state.lock();
        (
            st.db.clone(),
            st.paths.exports_dir.clone(),
            st.active_cashier_id,
            st.active_cashier_name.clone(),
        )
    };
    ui.heading("Cashier Shifts, Z-Reading & Ledger (#5)");
    ui.separator();

    let open_shift = db.current_open_shift().ok().flatten();
    let z = db.compute_z_reading(open_shift.as_ref().map(|s| s.id)).unwrap_or_default();

    egui::Frame::group(ui.style()).fill(p.bg_card).inner_margin(12.0).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            if let Some(sh) = &open_shift {
                ui.label(RichText::new(format!("Shift #{} OPEN ({})", sh.id, sh.cashier_name)).strong().color(p.prepaid));
                ui.separator();
                ui.label("Counted Drawer ₱:");
                ui.add(egui::DragValue::new(&mut app.shift_counted_pesos).range(0..=500_000));
                if ui.button("Close Shift (Z-Read)").clicked() {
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
                ui.add(egui::DragValue::new(&mut app.shift_float_pesos).range(0..=100_000));
                if ui.button("Open Cashier Shift").clicked() {
                    let _ = db.open_shift(cashier_id, &cashier_name, app.shift_float_pesos * 100);
                    app.toast_info = Some("Cashier shift opened.".into());
                }
            }
            ui.separator();
            if ui.button("Export Ledger CSV").clicked() {
                match db.export_ledger_csv(&exports_dir) {
                    Ok(path) => app.toast_info = Some(format!("Exported CSV: {}", path.display())),
                    Err(e) => app.toast_error = Some(e.to_string()),
                }
            }
        });
        ui.add_space(6.0);
        ui.label(format!(
            "Float: {}  |  Prepaid: {}  |  Promos: {}  |  Open Time: {}  |  Members: {}  |  Vouchers: {}  |  Expected Drawer: {}",
            format_pesos(z.opening_float_centavos),
            format_pesos(z.prepaid_centavos),
            format_pesos(z.promo_centavos),
            format_pesos(z.open_time_centavos),
            format_pesos(z.member_topup_centavos),
            format_pesos(z.voucher_issue_centavos),
            format_pesos(z.expected_drawer_centavos)
        ));
    });

    ui.add_space(8.0);
    let txs = db.list_recent_ledger(200).unwrap_or_default();
    ScrollArea::vertical().show(ui, |ui| {
        egui::Grid::new("ledger_tbl").striped(true).spacing([16.0, 4.0]).show(ui, |ui| {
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
    ui.heading("Settings & Win10/11 Security Policies");
    ui.separator();

    let mut pol = app.settings_draft.clone();
    let mut letters = decode_drive_mask(pol.hidden_drives_mask);
    let mut hc = letters.contains(&'C');
    let mut hd = letters.contains(&'D');
    let mut he = letters.contains(&'E');
    let mut hf = letters.contains(&'F');

    egui::Grid::new("settings_grid").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
        ui.label("Cafe Name:");
        ui.text_edit_singleline(&mut pol.cafe_name);
        ui.end_row();

        ui.label("Hidden Game Drives (NoDrives):");
        ui.horizontal(|ui| {
            ui.checkbox(&mut hc, "C:");
            ui.checkbox(&mut hd, "D:");
            ui.checkbox(&mut he, "E:");
            ui.checkbox(&mut hf, "F:");
            letters.clear();
            if hc { letters.push('C'); }
            if hd { letters.push('D'); }
            if he { letters.push('E'); }
            if hf { letters.push('F'); }
            pol.hidden_drives_mask = compute_drive_mask(&letters);
            ui.label(RichText::new(format!("Mask {} ({})", pol.hidden_drives_mask, format_drive_mask_label(pol.hidden_drives_mask))).color(p.text_muted));
        });
        ui.end_row();

        ui.label("Alt+Tab / Alt+F4 during active session:");
        ui.checkbox(&mut pol.block_alt_tab_when_active, "Block even while playing (default: OFF — blocked when locked only)");
        ui.end_row();

        ui.label("Guest Self-End Button:");
        ui.checkbox(&mut pol.allow_guest_self_end, "Show [End] button to Guest sessions on Client Mini-HUD");
        ui.end_row();

        ui.label("End-Session Launcher Cleanup:");
        ui.checkbox(&mut pol.close_launchers_on_end, "Close Steam/Riot/Epic/Battle.net + wipe Clipboard on session end");
        ui.end_row();

        ui.label("LAN Disconnect Grace (sec):");
        ui.add(egui::DragValue::new(&mut pol.disconnect_grace_seconds).range(10..=600));
        ui.end_row();

        ui.label("Open Time Cancel Grace (sec):");
        ui.add(egui::DragValue::new(&mut pol.cancel_grace_seconds).range(0..=300));
        ui.end_row();

        ui.label("Idle Auto-Shutdown (min, 0=off):");
        ui.add(egui::DragValue::new(&mut pol.idle_shutdown_minutes).range(0..=240));
        ui.end_row();

        ui.label("TOFU Client Auto-Approve:");
        ui.checkbox(&mut pol.auto_approve_clients, "Auto-approve newly discovered LAN PCs");
        ui.end_row();

        ui.label("Process Allowlist (CSV):");
        ui.add(egui::TextEdit::singleline(&mut pol.app_allowlist_csv).desired_width(360.0));
        ui.end_row();
    });

    app.settings_draft = pol.clone();
    ui.add_space(10.0);
    if ui.button("Save & Push Policies to All Clients").clicked() {
        match db.save_global_policies(&pol) {
            Ok(_) => {
                app.server.broadcast_policies();
                app.toast_info = Some("Policies saved and broadcast to all connected Clients.".into());
            }
            Err(e) => app.toast_error = Some(e.to_string()),
        }
    }
}

pub fn render_modals(app: &mut ServerConsoleApp, ctx: &Context) {
    // Open Time Checkout Modal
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
                    ui.add(egui::DragValue::new(&mut app.tendered_pesos).range(0..=100_000));
                });
                ui.horizontal(|ui| {
                    for q in [due_p, 20, 50, 100, 500] {
                        if ui.button(if q == due_p { "Exact".into() } else { format!("₱{q}") }).clicked() {
                            app.tendered_pesos = q;
                        }
                    }
                });
                let change = (app.tendered_pesos - due_p).max(0);
                ui.label(RichText::new(format!("Change: ₱{change}")).size(16.0).strong());
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Confirm Paid").clicked() {
                        let _ = app.server.settle_checkout(&pc.session_id, app.tendered_pesos * 100, None);
                        app.active_checkout = None;
                    }
                    if pc.can_void_grace && ui.button("Void (Grace Period)").clicked() {
                        let _ = app.server.settle_checkout(&pc.session_id, 0, Some("Accidental start cancel grace"));
                        app.active_checkout = None;
                    }
                    if ui.button("Cancel").clicked() {
                        app.active_checkout = None;
                    }
                });
            });
    }

    // One-Click PC Transfer Modal (#2)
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
                    for t in idle_targets {
                        if ui.button(format!("Move to {} ({})", t.display_name, t.last_ip)).clicked() {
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
                }
                ui.add_space(6.0);
                if ui.button("Close").clicked() {
                    app.show_transfer_modal = false;
                }
            });
    }
}
