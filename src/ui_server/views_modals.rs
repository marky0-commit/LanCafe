use crate::billing::{
    format_rate_summary, open_time_included_minutes, open_time_session_billable_pesos,
};
use crate::config::{format_duration_hms, format_pesos, format_pesos_exact};
use crate::security::policies::{compute_drive_mask, decode_drive_mask, format_drive_mask_label};
use crate::ui_server::theme::toggle_switch;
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
    let (db, exports_dir, cashier_id) = {
        let st = app.server.state.lock();
        (st.db.clone(), st.paths.exports_dir.clone(), st.active_cashier_id)
    };
    ui.heading("Vouchers & Event Promo Codes");
    ui.add_space(6.0);

    // Sub-tab switcher
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
        for (idx, label, tip) in [
            (0u8, "Custom Event Promo Codes", "Reusable codes like CHRISTMAS2026 with Members-Only, caps, and expiration"),
            (1u8, "Single-Use Vouchers", "Generate batches of unique 6-character prepaid ticket codes"),
            (2u8, "Redemption History", "Audit trail and CSV export of all redeemed event promo codes"),
        ] {
            let active = app.vouchers_subtab == idx;
            let btn = egui::Button::new(
                RichText::new(label)
                    .strong()
                    .color(if active { Color32::WHITE } else { p.text_primary }),
            )
            .fill(if active { p.accent } else { p.bg_panel })
            .stroke(Stroke::new(1.0_f32, if active { p.accent } else { p.border }))
            .min_size(egui::vec2(0.0, CTRL_H));
            if ui.add(btn).on_hover_text(tip).clicked() {
                app.vouchers_subtab = idx;
            }
        }
    });
    ui.add_space(10.0);

    match app.vouchers_subtab {
        0 => {
            tab_card(p).show(ui, |ui| {
                ui.label(RichText::new("Create Custom Promo / Event Code").strong().size(14.5));
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                    ui.label("Code:");
                    ui.add_sized(
                        [168.0, CTRL_H],
                        egui::TextEdit::singleline(&mut app.promo_code_input)
                            .hint_text("e.g. CHRISTMAS2026")
                            .vertical_align(egui::Align::Center),
                    )
                    .on_hover_text("Case-insensitive custom code (3–32 letters, numbers, '-' or '_')");

                    ui.label("Reward:");
                    let min_btn = egui::Button::new(RichText::new("Minutes").color(if !app.promo_reward_is_pesos { Color32::WHITE } else { p.text_primary }))
                        .fill(if !app.promo_reward_is_pesos { p.accent } else { p.bg_panel })
                        .min_size(egui::vec2(72.0, CTRL_H));
                    if ui.add(min_btn).on_hover_text("Grant bonus minutes directly").clicked() {
                        app.promo_reward_is_pesos = false;
                    }
                    let peso_btn = egui::Button::new(RichText::new("Pesos ₱").color(if app.promo_reward_is_pesos { Color32::WHITE } else { p.text_primary }))
                        .fill(if app.promo_reward_is_pesos { p.accent } else { p.bg_panel })
                        .min_size(egui::vec2(72.0, CTRL_H));
                    if ui.add(peso_btn).on_hover_text("Grant peso wallet credit").clicked() {
                        app.promo_reward_is_pesos = true;
                    }
                    ui.add_sized(
                        [82.0, CTRL_H],
                        egui::DragValue::new(&mut app.promo_reward_amount)
                            .range(1..=1440)
                            .suffix(if app.promo_reward_is_pesos { " ₱" } else { " m" }),
                    )
                    .on_hover_text("Bonus minutes or peso credit amount granted per redemption");
                });
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(10.0, 6.0);
                    ui.checkbox(&mut app.promo_members_only, "Members Only")
                        .on_hover_text("ON (default): Guests must register/log in as a Member to redeem. OFF: Guests can redeem (1 per session + 24h PC cooldown).");
                    ui.label("Max Total (0=∞):");
                    ui.add_sized([74.0, CTRL_H], egui::DragValue::new(&mut app.promo_max_total).range(0..=100_000))
                        .on_hover_text("Total redemptions allowed cafe-wide (0 = unlimited)");
                    ui.label("Max / Member:");
                    ui.add_sized([62.0, CTRL_H], egui::DragValue::new(&mut app.promo_max_per_member).range(1..=100))
                        .on_hover_text("Maximum times each Member account may redeem this code");
                    ui.label("Expires (days, 0=Never):");
                    ui.add_sized([66.0, CTRL_H], egui::DragValue::new(&mut app.promo_expiry_days).range(0..=3650))
                        .on_hover_text("Optional expiration offset from now in days (0 = never expires)");
                    if ui
                        .add(
                            egui::Button::new(RichText::new("+ Create Promo Code").strong().color(Color32::WHITE))
                                .fill(p.prepaid)
                                .min_size(egui::vec2(0.0, CTRL_H)),
                        )
                        .on_hover_text("Save this event promo code immediately (recorded as ₱0 non-cash promo credit in Z-Reading)")
                        .clicked()
                    {
                        let kind = if app.promo_reward_is_pesos { "pesos" } else { "minutes" };
                        let val = if app.promo_reward_is_pesos {
                            app.promo_reward_amount * 100
                        } else {
                            app.promo_reward_amount
                        };
                        let exp = if app.promo_expiry_days > 0 {
                            Some(crate::config::now_utc_ms() + app.promo_expiry_days * 86_400_000)
                        } else {
                            None
                        };
                        match db.create_promo_code(
                            &app.promo_code_input,
                            "",
                            kind,
                            val,
                            app.promo_members_only,
                            app.promo_max_total,
                            app.promo_max_per_member,
                            exp,
                            cashier_id,
                        ) {
                            Ok(rec) => {
                                app.toast_info = Some(format!("Created promo code '{}'.", rec.code));
                                app.promo_code_input.clear();
                            }
                            Err(e) => app.toast_error = Some(e.to_string()),
                        }
                    }
                });
            });
            ui.add_space(10.0);

            let promos = db.list_promo_codes().unwrap_or_default();
            let now_ms = crate::config::now_utc_ms();
            tab_card(p).show(ui, |ui| {
                if promos.is_empty() {
                    ui.label(RichText::new("No custom promo codes yet. Try creating CHRISTMAS2026 above!").color(p.text_muted));
                } else {
                    ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                        egui::Grid::new("promo_codes_tbl")
                            .striped(true)
                            .min_col_width(88.0)
                            .spacing([18.0, 10.0])
                            .show(ui, |ui| {
                                for h in ["Code", "Reward", "Audience", "Used", "Expires", "Status", "Actions"] {
                                    ui.label(RichText::new(h).strong().color(p.text_muted));
                                }
                                ui.end_row();
                                for pc in promos {
                                    ui.label(RichText::new(&pc.code).monospace().strong().size(14.5));
                                    let reward_txt = if pc.reward_kind == "minutes" {
                                        format!("+{} min", pc.reward_value)
                                    } else {
                                        format!("+{}", format_pesos(pc.reward_value))
                                    };
                                    ui.colored_label(p.prepaid, reward_txt);
                                    ui.label(if pc.members_only { "Members Only" } else { "All (Guest 24h)" });
                                    let max_lbl = if pc.max_total_uses == 0 {
                                        format!("{} / ∞", pc.total_uses)
                                    } else {
                                        format!("{} / {}", pc.total_uses, pc.max_total_uses)
                                    };
                                    ui.label(max_lbl);
                                    let exp_lbl = match pc.expires_utc_ms {
                                        None => "Never".to_string(),
                                        Some(ms) => chrono::DateTime::from_timestamp_millis(ms)
                                            .map(|dt| dt.with_timezone(&chrono::Local).format("%Y-%m-%d").to_string())
                                            .unwrap_or_else(|| "-".into()),
                                    };
                                    ui.label(exp_lbl);
                                    let expired = pc.expires_utc_ms.map(|e| now_ms > e).unwrap_or(false);
                                    let (st_lbl, st_col) = if expired {
                                        ("Expired", p.offline)
                                    } else if pc.is_active {
                                        ("Active", p.prepaid)
                                    } else {
                                        ("Paused", p.open_time)
                                    };
                                    ui.colored_label(st_col, st_lbl);
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                                        if ui
                                            .add(egui::Button::new("Copy").min_size(egui::vec2(52.0, 26.0)))
                                            .on_hover_text("Copy promo code to clipboard")
                                            .clicked()
                                        {
                                            ui.ctx().copy_text(pc.code.clone());
                                            app.toast_info = Some(format!("Copied '{}' to clipboard.", pc.code));
                                        }
                                        if ui
                                            .add(egui::Button::new(if pc.is_active { "Pause" } else { "Resume" }).min_size(egui::vec2(62.0, 26.0)))
                                            .on_hover_text("Pause or resume redemptions without deleting history")
                                            .clicked()
                                        {
                                            let _ = db.set_promo_code_active(pc.id, !pc.is_active);
                                        }
                                        if ui
                                            .add(egui::Button::new("Delete").min_size(egui::vec2(58.0, 26.0)))
                                            .on_hover_text("Delete this promo code and its redemption log")
                                            .clicked()
                                        {
                                            let _ = db.delete_promo_code(pc.id);
                                        }
                                    });
                                    ui.end_row();
                                }
                            });
                    });
                }
            });
        }
        1 => {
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
                        .on_hover_text("Create single-use voucher codes customers can enter on any Lock Screen or Client Hub")
                        .clicked()
                    {
                        match db.generate_voucher_batch(
                            app.voucher_batch_count as usize,
                            app.voucher_price_pesos * 100,
                            app.voucher_minutes * 60,
                            cashier_id,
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
                        .spacing([22.0, 10.0])
                        .show(ui, |ui| {
                            for h in ["Code", "Duration", "Price", "Status", "Actions"] {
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
                                ui.horizontal(|ui| {
                                    if ui
                                        .add(egui::Button::new("Copy").min_size(egui::vec2(52.0, 26.0)))
                                        .on_hover_text("Copy voucher code")
                                        .clicked()
                                    {
                                        ui.ctx().copy_text(v.code.clone());
                                    }
                                    if v.status == "unused"
                                        && ui
                                            .add(egui::Button::new("Void").min_size(egui::vec2(56.0, 26.0)))
                                            .on_hover_text("Invalidate this unused voucher code")
                                            .clicked()
                                    {
                                        let _ = db.void_voucher(&v.code);
                                    }
                                });
                                ui.end_row();
                            }
                        });
                });
            });
        }
        _ => {
            tab_card(p).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let rows = db.list_promo_redemptions(300).unwrap_or_default();
                    ui.label(RichText::new(format!("{} recorded redemption(s)", rows.len())).strong());
                    ui.separator();
                    if ui
                        .add(egui::Button::new("Export Promo Redemptions CSV").min_size(egui::vec2(0.0, CTRL_H)))
                        .on_hover_text("Save promo redemption log as CSV inside the Server exports folder")
                        .clicked()
                    {
                        match db.export_promo_redemptions_csv(&exports_dir) {
                            Ok(path) => app.toast_info = Some(format!("Exported CSV: {}", path.display())),
                            Err(e) => app.toast_error = Some(e.to_string()),
                        }
                    }
                });
            });
            ui.add_space(10.0);
            let rows = db.list_promo_redemptions(300).unwrap_or_default();
            tab_card(p).show(ui, |ui| {
                if rows.is_empty() {
                    ui.label(RichText::new("No promo code redemptions recorded yet.").color(p.text_muted));
                } else {
                    ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                        egui::Grid::new("promo_redemptions_tbl")
                            .striped(true)
                            .min_col_width(96.0)
                            .spacing([20.0, 8.0])
                            .show(ui, |ui| {
                                for h in ["Code", "User", "Station", "Credit", "Time"] {
                                    ui.label(RichText::new(h).strong().color(p.text_muted));
                                }
                                ui.end_row();
                                for r in rows {
                                    ui.label(RichText::new(&r.code).monospace().strong());
                                    ui.label(&r.username);
                                    ui.label(&r.terminal_name);
                                    ui.label(format!("+{}m ({})", r.credited_seconds / 60, format_pesos(r.credited_centavos)));
                                    let ts = chrono::DateTime::from_timestamp_millis(r.redeemed_utc_ms)
                                        .map(|dt| dt.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M").to_string())
                                        .unwrap_or_default();
                                    ui.label(ts);
                                    ui.end_row();
                                }
                            });
                    });
                }
            });
        }
    }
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
                ui.label(RichText::new("Standard Rate & Open Time Starting Charge").strong().size(15.0));
                ui.label(
                    RichText::new("Set the per-peso time rate and the minimum starting charge for Open Time sessions (customers playing less than the minimum still pay the starting amount; bill climbs only after exceeding it).")
                        .size(11.5)
                        .color(p.text_muted),
                );
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                    ui.label("Seconds per ₱1:");
                    ui.add(egui::DragValue::new(&mut app.edit_rate_seconds).range(10..=3600).suffix(" s"))
                        .on_hover_text("Default is 360 seconds (₱1 = 6 minutes)");
                    ui.separator();
                    ui.label("Open Time Min Charge:");
                    for preset in [1i64, 5, 10, 15, 20] {
                        let active = app.edit_min_open_pesos == preset;
                        let btn = egui::Button::new(format!("₱{preset}"))
                            .fill(if active { p.accent } else { p.bg_panel })
                            .min_size(egui::vec2(44.0, 26.0));
                        if ui
                            .add(btn)
                            .on_hover_text(format!("Set Open Time starting minimum charge to ₱{preset}"))
                            .clicked()
                        {
                            app.edit_min_open_pesos = preset;
                        }
                    }
                    ui.add(egui::DragValue::new(&mut app.edit_min_open_pesos).range(0..=500).prefix("₱"))
                        .on_hover_text("Custom minimum peso charge for any Open Time session (₱0 = no minimum, ₱5 = starts at ₱5)");
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Save Rate Live").strong().color(Color32::WHITE))
                                .fill(p.accent),
                        )
                        .on_hover_text("Apply new rate & Open Time minimum charge immediately for new sessions and push to Clients")
                        .clicked()
                    {
                        match db.upsert_tariff(Some(1), "Standard Rate", app.edit_rate_seconds, app.edit_min_open_pesos, true) {
                            Ok(_) => {
                                app.server.broadcast_policies();
                                let inc_m = open_time_included_minutes(app.edit_rate_seconds, app.edit_min_open_pesos);
                                app.toast_info = Some(format!(
                                    "Saved live: {} • Open Time starts at ₱{} (covers first {inc_m}m).",
                                    format_rate_summary(app.edit_rate_seconds),
                                    app.edit_min_open_pesos
                                ));
                            }
                            Err(e) => app.toast_error = Some(e.to_string()),
                        }
                    }
                });
                let s = app.edit_rate_seconds.max(10);
                let min_p = app.edit_min_open_pesos.max(0);
                let inc_m = open_time_included_minutes(s, min_p);
                let climb_m = inc_m + 1;
                let p_climb = open_time_session_billable_pesos(climb_m * 60, s, min_p);
                let p60 = open_time_session_billable_pesos(60 * 60, s, min_p);
                let p61 = open_time_session_billable_pesos(61 * 60, s, min_p);
                ui.add_space(6.0);
                ui.label(
                    RichText::new(if min_p > 0 {
                        format!(
                            "Preview: {}  |  Open Time starts at ₱{min_p} (0–{inc_m}m = ₱{min_p})  |  {climb_m}m = ₱{p_climb}  |  60m = ₱{p60}  |  61m = ₱{p61}",
                            format_rate_summary(s),
                        )
                    } else {
                        format!(
                            "Preview: {}  |  Open Time: no minimum floor  |  60m = ₱{p60}  |  61m = ₱{p61}",
                            format_rate_summary(s),
                        )
                    })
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
    let stations = app.server.list_stations_snapshot();
    let connected_stations: Vec<_> = stations.iter().filter(|s| s.connected).collect();
    let target_ids: Vec<String> = if !app.selected_terminal_ids.is_empty() {
        app.selected_terminal_ids.iter().cloned().collect()
    } else if let Some(ref sel) = app.selected_terminal_id {
        vec![sel.clone()]
    } else {
        connected_stations.iter().map(|s| s.id.clone()).collect()
    };
    let target_label = if !app.selected_terminal_ids.is_empty() {
        format!("{} Selected PC(s)", app.selected_terminal_ids.len())
    } else if let Some(ref sel) = app.selected_terminal_id {
        stations
            .iter()
            .find(|s| &s.id == sel)
            .map(|s| s.display_name.clone())
            .unwrap_or_else(|| "Selected PC".into())
    } else {
        format!("All {} Online PC(s)", connected_stations.len())
    };

    ui.horizontal_wrapped(|ui| {
        ui.heading("Apps, Games & Blocking Control");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                RichText::new(format!("Remote Launch Target: {target_label}"))
                    .size(12.0)
                    .color(p.text_muted),
            );
        });
    });
    ui.add_space(6.0);

    // Subtab switcher: Hub Catalog & Web Shortcuts | Installed Games Inventory | Blocked Apps
    let blocked_list = db.list_blocked_apps();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
        for (idx, lbl, tip) in [
            (0u8, "Hub Catalog & Web Shortcuts", "Add custom apps, web tiles, pin/hide overrides, and remote-launch on PCs"),
            (1u8, "Installed Games Inventory", "Live overview of games & Office apps detected across your LAN PCs"),
            (2u8, &format!("Blocked Apps ({})", blocked_list.len()), "Cafe-wide app blacklist enforced silently by Client watchdog"),
        ] {
            let active = app.apps_subtab == idx;
            let btn = egui::Button::new(
                RichText::new(lbl)
                    .strong()
                    .color(if active { Color32::WHITE } else { p.text_primary }),
            )
            .fill(if active { p.accent } else { p.bg_card })
            .min_size(egui::vec2(0.0, 32.0));
            if ui.add(btn).on_hover_text(tip).clicked() {
                app.apps_subtab = idx;
            }
        }
    });
    ui.add_space(10.0);

    match app.apps_subtab {
        0 => {
            // Subtab 0: Hub Catalog, Custom Apps & Quick Web Shortcuts
            tab_card(p).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                    ui.label("Name:");
                    ui.add_sized([136.0, CTRL_H], egui::TextEdit::singleline(&mut app.new_app_name).hint_text("e.g. YouTube").vertical_align(egui::Align::Center));
                    ui.label("Category:");
                    let prev_h = ui.spacing().interact_size.y;
                    ui.spacing_mut().interact_size.y = CTRL_H;
                    egui::ComboBox::from_id_salt("app_cat")
                        .selected_text(&app.new_app_cat)
                        .width(92.0)
                        .show_ui(ui, |ui| {
                            for c in ["Game", "Office", "Browser", "Web", "Tool"] {
                                ui.selectable_value(&mut app.new_app_cat, c.to_string(), c);
                            }
                        });
                    ui.spacing_mut().interact_size.y = prev_h;
                    ui.label("EXE Path / URL:");
                    let exe_w = (ui.available_width() - 115.0).clamp(160.0, 360.0);
                    ui.add_sized(
                        [exe_w, CTRL_H],
                        egui::TextEdit::singleline(&mut app.new_app_path)
                            .hint_text(r"D:\Games\...exe or https://...")
                            .vertical_align(egui::Align::Center),
                    )
                    .on_hover_text("Executable path on Client PCs OR a web URL (https://...)");
                    if ui
                        .add(
                            egui::Button::new(RichText::new("+ Add").strong().color(Color32::WHITE))
                                .fill(p.accent)
                                .min_size(egui::vec2(76.0, CTRL_H)),
                        )
                        .clicked()
                    {
                        if app.new_app_name.trim().is_empty() || app.new_app_path.trim().is_empty() {
                            app.toast_error = Some("Enter both Name and EXE Path / URL.".into());
                        } else {
                            match db.add_app_catalog_entry(&app.new_app_name, &app.new_app_cat, &app.new_app_path, "") {
                                Ok(_) => {
                                    app.new_app_name.clear();
                                    app.new_app_path.clear();
                                    app.server.broadcast_policies();
                                    app.toast_info = Some("Added to Client Hub & synced to all PCs.".into());
                                }
                                Err(e) => app.toast_error = Some(e.to_string()),
                            }
                        }
                    }
                });
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Quick Web Tiles:").size(11.5).color(p.text_muted));
                    for (wname, wurl) in [
                        ("YouTube", "https://www.youtube.com"),
                        ("Facebook", "https://www.facebook.com"),
                        ("Canva", "https://www.canva.com"),
                        ("Google Docs", "https://docs.google.com"),
                    ] {
                        if ui
                            .small_button(format!("+ {wname}"))
                            .on_hover_text(format!("Add {wname} quick-launch web tile to every Client Hub"))
                            .clicked()
                        {
                            let _ = db.upsert_app_catalog_rule(wname, "Web", wurl, "", true, true);
                            app.server.broadcast_policies();
                            app.toast_info = Some(format!("Added '{wname}' web tile to Client Hub."));
                        }
                    }
                });
            });
            ui.add_space(10.0);

            let entries = db.list_app_catalog(false).unwrap_or_default();
            tab_card(p).show(ui, |ui| {
                ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    if entries.is_empty() {
                        ui.colored_label(p.text_muted, "No Server catalog entries yet — Clients still auto-detect local games & Office apps automatically.");
                    } else {
                        egui::Grid::new("apps_catalog_grid")
                            .striped(true)
                            .min_col_width(72.0)
                            .spacing([14.0, 8.0])
                            .show(ui, |ui| {
                                for h in ["Name", "Category", "Status", "Path / URL", "Actions"] {
                                    ui.label(RichText::new(h).strong().color(p.text_muted));
                                }
                                ui.end_row();
                                for a in entries {
                                    ui.label(RichText::new(&a.name).strong());
                                    ui.colored_label(p.accent, &a.category);
                                    if !a.enabled {
                                        ui.colored_label(p.offline, "Hidden");
                                    } else if a.sort_order <= 1 {
                                        ui.colored_label(p.prepaid, "Pinned");
                                    } else {
                                        ui.colored_label(p.text_muted, "Shown");
                                    }
                                    ui.label(RichText::new(&a.exe_path).size(11.5).color(p.text_muted));
                                    ui.horizontal(|ui| {
                                        let toggle_lbl = if a.enabled { "Hide" } else { "Show" };
                                        if ui
                                            .small_button(toggle_lbl)
                                            .on_hover_text("Show or hide this app across all Client Hubs (hiding also suppresses matching auto-detected apps)")
                                            .clicked()
                                        {
                                            let _ = db.set_app_catalog_enabled(a.id, !a.enabled);
                                            app.server.broadcast_policies();
                                        }
                                        if ui
                                            .small_button("Launch")
                                            .on_hover_text(format!("Remotely launch '{}' on {target_label} (great for updating Steam/Riot games!)", a.name))
                                            .clicked()
                                        {
                                            let n = app.server.launch_app_on_stations(&target_ids, &a.exe_path, &a.args);
                                            app.toast_info = Some(if n > 0 {
                                                format!("Sent remote launch '{}' to {n} PC(s).", a.name)
                                            } else {
                                                "No v1.8+ online PCs matched the launch target.".into()
                                            });
                                        }
                                        if ui.small_button("Remove").clicked() {
                                            let _ = db.delete_app_catalog_entry(a.id);
                                            app.server.broadcast_policies();
                                        }
                                    });
                                    ui.end_row();
                                }
                            });
                    }
                });
            });
        }
        1 => {
            // Subtab 1: Shop-Wide Live Discovered Games & Office Apps Inventory
            tab_card(p).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "Aggregated from {} online Client PC(s) — spot missing games, pin favorites, hide bloatware, or remote-launch updaters.",
                            connected_stations.len()
                        ))
                        .size(12.0)
                        .color(p.text_muted),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_sized(
                            [190.0, 28.0],
                            egui::TextEdit::singleline(&mut app.apps_inventory_search)
                                .hint_text("Filter installed apps..."),
                        );
                    });
                });
            });
            ui.add_space(10.0);

            use std::collections::BTreeMap;
            struct InvRow {
                name: String,
                category: String,
                sample_exe: String,
                sample_args: String,
                installed_on: Vec<String>,
            }
            let mut by_app: BTreeMap<String, InvRow> = BTreeMap::new();
            for st in &connected_stations {
                for a in &st.discovered_apps {
                    let key = a.name.to_ascii_lowercase();
                    let entry = by_app.entry(key).or_insert_with(|| InvRow {
                        name: a.name.clone(),
                        category: a.category.clone(),
                        sample_exe: a.exe_path.clone(),
                        sample_args: a.args.clone(),
                        installed_on: Vec::new(),
                    });
                    if !entry.installed_on.contains(&st.display_name) {
                        entry.installed_on.push(st.display_name.clone());
                    }
                }
            }
            let q = app.apps_inventory_search.trim().to_ascii_lowercase();
            let mut rows: Vec<InvRow> = by_app
                .into_values()
                .filter(|r| q.is_empty() || r.name.to_ascii_lowercase().contains(&q) || r.category.to_ascii_lowercase().contains(&q))
                .collect();
            rows.sort_by(|a, b| b.installed_on.len().cmp(&a.installed_on.len()).then_with(|| a.name.cmp(&b.name)));

            tab_card(p).show(ui, |ui| {
                ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    if rows.is_empty() {
                        ui.colored_label(
                            p.text_muted,
                            "No discovered apps reported yet. Connected v1.8+ Clients report installed games & Office apps automatically on connect.",
                        );
                    } else {
                        let total_online = connected_stations.len();
                        egui::Grid::new("apps_inventory_grid")
                            .striped(true)
                            .min_col_width(80.0)
                            .spacing([16.0, 8.0])
                            .show(ui, |ui| {
                                for h in ["Game / App", "Category", "Coverage", "Missing On", "Quick Actions"] {
                                    ui.label(RichText::new(h).strong().color(p.text_muted));
                                }
                                ui.end_row();
                                for r in rows {
                                    let missing: Vec<&str> = connected_stations
                                        .iter()
                                        .filter(|s| !r.installed_on.contains(&s.display_name))
                                        .map(|s| s.display_name.as_str())
                                        .collect();
                                    ui.label(RichText::new(&r.name).strong());
                                    ui.colored_label(p.accent, &r.category);
                                    let cov_col = if missing.is_empty() { p.prepaid } else { p.open_time };
                                    ui.colored_label(cov_col, format!("{} / {} PCs", r.installed_on.len(), total_online));
                                    if missing.is_empty() {
                                        ui.colored_label(p.text_muted, "All PCs ✓");
                                    } else {
                                        ui.colored_label(p.open_time, missing.join(", "));
                                    }
                                    ui.horizontal(|ui| {
                                        if ui
                                            .small_button("Pin Top")
                                            .on_hover_text("Pin this app to the top of every Client Hub")
                                            .clicked()
                                        {
                                            let _ = db.upsert_app_catalog_rule(&r.name, &r.category, &r.sample_exe, &r.sample_args, true, true);
                                            app.server.broadcast_policies();
                                            app.toast_info = Some(format!("Pinned '{}' to top of Client Hub.", r.name));
                                        }
                                        if ui
                                            .small_button("Hide")
                                            .on_hover_text("Hide this app from all customer Client Hubs")
                                            .clicked()
                                        {
                                            let _ = db.upsert_app_catalog_rule(&r.name, &r.category, &r.sample_exe, &r.sample_args, false, false);
                                            app.server.broadcast_policies();
                                            app.toast_info = Some(format!("Hidden '{}' on all Client Hubs.", r.name));
                                        }
                                        if ui
                                            .small_button("Launch")
                                            .on_hover_text(format!("Launch '{}' remotely on {target_label}", r.name))
                                            .clicked()
                                        {
                                            let n = app.server.launch_app_on_stations(&target_ids, &r.sample_exe, &r.sample_args);
                                            app.toast_info = Some(format!("Launched '{}' on {n} PC(s).", r.name));
                                        }
                                    });
                                    ui.end_row();
                                }
                            });
                    }
                });
            });
        }
        _ => {
            // Subtab 2: Cafe-Wide Blocked Apps Blacklist
            tab_card(p).show(ui, |ui| {
                ui.label(
                    RichText::new("Silently blocks unwanted apps (cheats, torrent downloaders, remote-control tools) across all connected Clients with zero popups (automatically paused in Maintenance Mode).")
                        .size(12.0)
                        .color(p.text_muted),
                );
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                    ui.label("Process .exe:");
                    ui.add_sized(
                        [220.0, CTRL_H],
                        egui::TextEdit::singleline(&mut app.new_blocked_exe)
                            .hint_text("e.g. cheatengine.exe")
                            .vertical_align(egui::Align::Center),
                    );
                    if ui
                        .add(
                            egui::Button::new(RichText::new("+ Block App").strong().color(Color32::WHITE))
                                .fill(p.offline)
                                .min_size(egui::vec2(104.0, CTRL_H)),
                        )
                        .clicked()
                    {
                        match db.add_blocked_app(&app.new_blocked_exe) {
                            Ok(_) => {
                                app.toast_info = Some(format!("Blocked '{}' across all Clients.", app.new_blocked_exe.trim()));
                                app.new_blocked_exe.clear();
                                app.server.broadcast_blacklist();
                            }
                            Err(e) => app.toast_error = Some(e.to_string()),
                        }
                    }
                });
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Quick Block Presets:").size(11.5).color(p.text_muted));
                    for (lbl, exe) in [
                        ("Cheat Engine", "cheatengine-x86_64.exe"),
                        ("uTorrent", "utorrent.exe"),
                        ("qBittorrent", "qbittorrent.exe"),
                        ("AnyDesk", "anydesk.exe"),
                        ("IDM", "idman.exe"),
                    ] {
                        if ui.small_button(format!("+ {lbl}")).clicked() {
                            if db.add_blocked_app(exe).is_ok() {
                                app.server.broadcast_blacklist();
                                app.toast_info = Some(format!("Blocked '{exe}' across all Clients."));
                            }
                        }
                    }
                });
            });
            ui.add_space(10.0);

            tab_card(p).show(ui, |ui| {
                ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    if blocked_list.is_empty() {
                        ui.colored_label(p.text_muted, "No custom blocked apps yet. Use the form or quick presets above (or click 'Block & Kill' inside Remote Task Manager).");
                    } else {
                        egui::Grid::new("blocked_apps_grid")
                            .striped(true)
                            .min_col_width(140.0)
                            .spacing([20.0, 8.0])
                            .show(ui, |ui| {
                                ui.label(RichText::new("Blocked Executable").strong().color(p.text_muted));
                                ui.label(RichText::new("Status").strong().color(p.text_muted));
                                ui.label(RichText::new("Action").strong().color(p.text_muted));
                                ui.end_row();
                                for exe in &blocked_list {
                                    ui.label(RichText::new(exe).monospace().strong());
                                    ui.colored_label(p.offline, "Silently Blocked");
                                    if ui.small_button("Unblock").clicked() {
                                        let _ = db.remove_blocked_app(exe);
                                        app.server.broadcast_blacklist();
                                        app.toast_info = Some(format!("Unblocked '{exe}'."));
                                    }
                                    ui.end_row();
                                }
                            });
                    }
                });
            });
        }
    }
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
            ("Promo Redemptions", format!("{} (₱0 cash)", z.promo_redemptions_count), p.accent),
            ("Expected Drawer", format_pesos(z.expected_drawer_centavos), p.prepaid),
        ];

        let avail_w = ui.available_width().max(360.0);
        let cols = if avail_w >= 760.0 { 4usize } else { 2usize };
        let gap = 12.0_f32;
        let card_w = ((avail_w - gap * (cols as f32 - 1.0)) / cols as f32).floor().max(150.0);

        egui::Grid::new("shift_metrics_grid")
            .spacing([gap, gap])
            .show(ui, |ui| {
                for (i, (label, value, color)) in metrics.iter().enumerate() {
                    egui::Frame::none()
                        .fill(p.bg_card)
                        .stroke(Stroke::new(p.border_width, p.border))
                        .rounding(8.0)
                        .inner_margin(12.0)
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                let inner_w = (card_w - 24.0).max(110.0);
                                ui.set_min_width(inner_w);
                                ui.set_max_width(inner_w);
                                ui.label(RichText::new(*label).size(11.5).color(p.text_muted));
                                ui.add_space(2.0);
                                ui.label(RichText::new(value).size(19.0).strong().color(*color));
                            });
                        });
                    if (i + 1) % cols == 0 {
                        ui.end_row();
                    }
                }
            });
    });
}

fn report_period_bounds_ms(period: u8) -> (i64, i64, &'static str) {
    use chrono::{Datelike, Duration, Local, TimeZone};
    let now_local = Local::now();
    let today_start = Local
        .with_ymd_and_hms(now_local.year(), now_local.month(), now_local.day(), 0, 0, 0)
        .single()
        .unwrap_or(now_local);
    let tomorrow_start = today_start + Duration::days(1);
    let end_ms = tomorrow_start.timestamp_millis();
    match period {
        0 => (today_start.timestamp_millis(), end_ms, "Today"),
        1 => (
            (today_start - Duration::days(1)).timestamp_millis(),
            today_start.timestamp_millis(),
            "Yesterday",
        ),
        2 => ((today_start - Duration::days(6)).timestamp_millis(), end_ms, "Last 7 Days"),
        3 => ((today_start - Duration::days(29)).timestamp_millis(), end_ms, "Last 30 Days"),
        4 => {
            let month_start = Local
                .with_ymd_and_hms(now_local.year(), now_local.month(), 1, 0, 0, 0)
                .single()
                .unwrap_or(today_start);
            (month_start.timestamp_millis(), end_ms, "This Month")
        }
        _ => (0, end_ms, "All Time"),
    }
}

fn day_label_bounds_ms(day_yyyy_mm_dd: &str) -> Option<(i64, i64)> {
    use chrono::{Datelike, Duration, Local, NaiveDate, TimeZone};
    let d = NaiveDate::parse_from_str(day_yyyy_mm_dd, "%Y-%m-%d").ok()?;
    let start = Local
        .with_ymd_and_hms(d.year(), d.month(), d.day(), 0, 0, 0)
        .single()?;
    let end = start + Duration::days(1);
    Some((start.timestamp_millis(), end.timestamp_millis()))
}

fn format_local_ts(utc_ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(utc_ms)
        .map(|dt| dt.with_timezone(&chrono::Local).format("%b %d, %H:%M").to_string())
        .unwrap_or_else(|| "—".into())
}

fn friendly_tx_type(raw: &str) -> (&'static str, bool) {
    match raw {
        "prepaid_start" => ("Prepaid Start", false),
        "prepaid_topup" => ("Prepaid Top-Up", false),
        "open_time_settle" => ("Open Time", false),
        "member_topup" => ("Member Top-Up", false),
        "promo_start" => ("Promo", false),
        "voucher_issue" => ("Voucher", false),
        "refund" => ("Refund", true),
        "void" => ("Void", true),
        _ => ("Other", false),
    }
}

pub fn render_reports_tab(app: &mut ServerConsoleApp, ui: &mut Ui) {
    let p = app.theme.palette();
    let (db, exports_dir) = {
        let st = app.server.state.lock();
        (st.db.clone(), st.paths.exports_dir.clone())
    };

    // Header + Period Selector + Exports
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
        ui.label(RichText::new("Reports & Analytics").size(18.0).strong().color(p.text_primary));
        ui.add_space(8.0);
        for (idx, lbl) in [
            (0u8, "Today"),
            (1, "Yesterday"),
            (2, "7 Days"),
            (3, "30 Days"),
            (4, "This Month"),
            (5, "All Time"),
        ] {
            let active = app.report_period == idx && app.report_selected_day.is_none();
            let btn = egui::Button::new(
                RichText::new(lbl)
                    .size(11.5)
                    .strong()
                    .color(if active { Color32::WHITE } else { p.text_primary }),
            )
            .fill(if active { p.accent } else { p.bg_card })
            .min_size(egui::vec2(0.0, 28.0));
            if ui.add(btn).clicked() {
                app.report_period = idx;
                app.report_selected_day = None;
            }
        }
        if let Some(ref day) = app.report_selected_day.clone() {
            ui.separator();
            ui.label(RichText::new(format!("Day: {day}")).strong().color(p.open_time));
            if ui.small_button("× Clear Day").clicked() {
                app.report_selected_day = None;
            }
        }
    });

    ui.add_space(8.0);

    let (start_ms, end_ms, period_name) = if let Some(ref day) = app.report_selected_day {
        if let Some((s, e)) = day_label_bounds_ms(day) {
            (s, e, "Selected Day")
        } else {
            report_period_bounds_ms(app.report_period)
        }
    } else {
        report_period_bounds_ms(app.report_period)
    };

    let daily_rows = db
        .compute_daily_sales_breakdown(start_ms, end_ms)
        .unwrap_or_default();
    let station_rows = db
        .compute_station_revenue_breakdown(start_ms, end_ms)
        .unwrap_or_default();

    let total_net: i64 = daily_rows.iter().map(|d| d.net_sales_centavos).sum();
    let total_sessions: i64 = daily_rows.iter().map(|d| d.sessions_count).sum();
    let total_prepaid: i64 = daily_rows.iter().map(|d| d.prepaid_centavos).sum();
    let total_open: i64 = daily_rows.iter().map(|d| d.open_time_centavos).sum();
    let total_member: i64 = daily_rows.iter().map(|d| d.member_topup_centavos).sum();
    let total_promo_v: i64 = daily_rows.iter().map(|d| d.promo_centavos + d.voucher_centavos).sum();
    let avg_ticket = if total_sessions > 0 {
        total_net / total_sessions
    } else {
        0
    };

    // Executive KPI Strip (4 balanced equal-width cards)
    let avail_w = ui.available_width().max(480.0);
    let kpi_w = ((avail_w - 30.0) / 4.0).max(116.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(10.0, 0.0);
        let kpis = [
            (
                format!("Net Revenue ({period_name})"),
                format_pesos(total_net),
                format!("{} active day(s)", daily_rows.len()),
                p.prepaid,
            ),
            (
                "Total Sessions".to_string(),
                total_sessions.to_string(),
                format!("Avg {} / session", format_pesos(avg_ticket)),
                p.accent,
            ),
            (
                "Prepaid & Open Time".to_string(),
                format!("{} / {}", format_pesos(total_prepaid), format_pesos(total_open)),
                "Prepaid vs Open Time".to_string(),
                p.open_time,
            ),
            (
                "Members & Promos".to_string(),
                format!("{} / {}", format_pesos(total_member), format_pesos(total_promo_v)),
                "Top-ups vs Bundles/Vouchers".to_string(),
                p.member,
            ),
        ];
        for (lbl, val, sub, col) in kpis {
            egui::Frame::none()
                .fill(p.bg_card)
                .stroke(Stroke::new(p.border_width, p.border))
                .rounding(8.0)
                .inner_margin(egui::Margin::symmetric(12.0, 9.0))
                .show(ui, |ui| {
                    ui.vertical(|ui| {
                        let cw = (kpi_w - 24.0).max(96.0);
                        ui.set_min_width(cw);
                        ui.set_max_width(cw);
                        ui.label(RichText::new(lbl).size(11.0).color(p.text_muted));
                        ui.label(RichText::new(val).size(18.0).strong().color(col));
                        ui.label(RichText::new(sub).size(10.5).color(p.text_muted));
                    });
                });
        }
    });

    ui.add_space(8.0);

    // Sub-view Tabs + CSV Export Row
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
        for (idx, lbl) in [
            (0u8, "Daily Summary"),
            (1, "Transactions"),
            (2, "By Station"),
            (3, "Shift History"),
        ] {
            let active = app.report_subtab == idx;
            let btn = egui::Button::new(
                RichText::new(lbl)
                    .size(12.0)
                    .strong()
                    .color(if active { Color32::WHITE } else { p.text_primary }),
            )
            .fill(if active { p.accent } else { p.bg_card })
            .min_size(egui::vec2(0.0, 28.0));
            if ui.add(btn).clicked() {
                app.report_subtab = idx;
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add(egui::Button::new("Promo CSV").min_size(egui::vec2(0.0, 28.0)))
                .on_hover_text("Export event promo code redemption audit log to CSV")
                .clicked()
            {
                match db.export_promo_redemptions_csv(&exports_dir) {
                    Ok(path) => app.toast_info = Some(format!("Exported Promo CSV: {}", path.display())),
                    Err(e) => app.toast_error = Some(e.to_string()),
                }
            }
            if ui
                .add(egui::Button::new("Ledger CSV").min_size(egui::vec2(0.0, 28.0)))
                .on_hover_text("Export detailed transaction ledger to CSV")
                .clicked()
            {
                match db.export_ledger_csv(&exports_dir) {
                    Ok(path) => app.toast_info = Some(format!("Exported Ledger CSV: {}", path.display())),
                    Err(e) => app.toast_error = Some(e.to_string()),
                }
            }
            if ui
                .add(egui::Button::new("Daily CSV").min_size(egui::vec2(0.0, 28.0)))
                .on_hover_text("Export day-by-day revenue summary for the selected date range to CSV")
                .clicked()
            {
                match db.export_daily_summary_csv(&exports_dir, start_ms, end_ms) {
                    Ok(path) => app.toast_info = Some(format!("Exported Daily CSV: {}", path.display())),
                    Err(e) => app.toast_error = Some(e.to_string()),
                }
            }
        });
    });

    ui.add_space(8.0);

    match app.report_subtab {
        0 => {
            // Daily Revenue Bar Chart (pure egui Painter, up to 14 most recent days in chronological order)
            if !daily_rows.is_empty() {
                tab_card(p).show(ui, |ui| {
                    let chart_days: Vec<_> = daily_rows.iter().take(14).rev().collect();
                    let max_val = chart_days
                        .iter()
                        .map(|d| d.net_sales_centavos.max(0))
                        .max()
                        .unwrap_or(100)
                        .max(100);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Daily Revenue Trend").size(12.0).strong().color(p.text_muted));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new("Click any day row below to inspect its transactions").size(10.5).color(p.text_muted));
                        });
                    });
                    ui.add_space(4.0);
                    let chart_w = ui.available_width().max(260.0);
                    let chart_h = 92.0;
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(chart_w, chart_h), egui::Sense::hover());
                    let painter = ui.painter().with_clip_rect(rect);
                    // Subtle baseline
                    let base_y = rect.max.y - 18.0;
                    painter.line_segment(
                        [egui::pos2(rect.min.x, base_y), egui::pos2(rect.max.x, base_y)],
                        Stroke::new(1.0_f32, p.border),
                    );
                    let n = chart_days.len().max(1);
                    let slot_w = rect.width() / n as f32;
                    let bar_w = (slot_w * 0.56).clamp(12.0, 44.0);
                    let usable_h = (base_y - rect.min.y - 16.0).max(16.0);
                    for (i, d) in chart_days.iter().enumerate() {
                        let frac = (d.net_sales_centavos.max(0) as f32 / max_val as f32).clamp(0.0, 1.0);
                        let bh = (usable_h * frac).max(if d.net_sales_centavos > 0 { 4.0 } else { 1.0 });
                        let cx = rect.min.x + slot_w * (i as f32 + 0.5);
                        let bar_rect = egui::Rect::from_min_max(
                            egui::pos2(cx - bar_w * 0.5, base_y - bh),
                            egui::pos2(cx + bar_w * 0.5, base_y),
                        );
                        painter.rect_filled(bar_rect, 4.0, p.accent);
                        if d.net_sales_centavos > 0 {
                            painter.text(
                                egui::pos2(cx, bar_rect.min.y - 2.0),
                                egui::Align2::CENTER_BOTTOM,
                                format_pesos(d.net_sales_centavos),
                                egui::FontId::proportional(10.0),
                                p.text_primary,
                            );
                        }
                        let short_date = if d.date_label.len() >= 10 {
                            &d.date_label[5..10]
                        } else {
                            &d.date_label
                        };
                        painter.text(
                            egui::pos2(cx, base_y + 3.0),
                            egui::Align2::CENTER_TOP,
                            short_date,
                            egui::FontId::proportional(10.0),
                            p.text_muted,
                        );
                    }
                });
                ui.add_space(8.0);
            }

            // Day-by-Day Table
            tab_card(p).show(ui, |ui| {
                if daily_rows.is_empty() {
                    ui.label(RichText::new("No sales recorded in this date range yet.").color(p.text_muted));
                } else {
                    ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                        egui::Grid::new("daily_summary_tbl")
                            .striped(true)
                            .min_col_width(72.0)
                            .spacing([16.0, 7.0])
                            .show(ui, |ui| {
                                for h in ["Date", "Sessions", "Prepaid", "Open Time", "Member", "Promos/Vouch", "Refunds", "Net Total"] {
                                    ui.label(RichText::new(h).strong().size(11.5).color(p.text_muted));
                                }
                                ui.end_row();
                                for d in &daily_rows {
                                    if ui
                                        .selectable_label(
                                            app.report_selected_day.as_deref() == Some(d.date_label.as_str()),
                                            RichText::new(&d.date_label).monospace().strong(),
                                        )
                                        .on_hover_text("Click to inspect all transactions for this calendar day")
                                        .clicked()
                                    {
                                        app.report_selected_day = Some(d.date_label.clone());
                                        app.report_subtab = 1;
                                    }
                                    ui.label(d.sessions_count.to_string());
                                    ui.label(format_pesos_exact(d.prepaid_centavos));
                                    ui.label(format_pesos_exact(d.open_time_centavos));
                                    ui.label(format_pesos_exact(d.member_topup_centavos));
                                    ui.label(format_pesos_exact(d.promo_centavos + d.voucher_centavos));
                                    ui.colored_label(
                                        if d.refund_void_centavos < 0 { p.offline } else { p.text_muted },
                                        format_pesos_exact(d.refund_void_centavos),
                                    );
                                    ui.label(
                                        RichText::new(format_pesos_exact(d.net_sales_centavos))
                                            .strong()
                                            .color(p.prepaid),
                                    );
                                    ui.end_row();
                                }
                            });
                    });
                }
            });
        }
        1 => {
            // Transactions Tab with Search + Type Filter
            tab_card(p).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
                    ui.label(RichText::new("Type:").size(11.5).color(p.text_muted));
                    egui::ComboBox::from_id_salt("report_tx_type_filter")
                        .selected_text(&app.report_tx_filter)
                        .width(120.0)
                        .show_ui(ui, |ui| {
                            for opt in ["All", "Prepaid", "Open Time", "Member", "Promo", "Voucher", "Refund/Void"] {
                                ui.selectable_value(&mut app.report_tx_filter, opt.to_string(), opt);
                            }
                        });
                    ui.add(
                        egui::TextEdit::singleline(&mut app.report_search)
                            .hint_text("Search note or ID...")
                            .desired_width(200.0),
                    );
                });
                ui.add_space(6.0);
                let txs = db
                    .list_ledger_in_range(start_ms, end_ms, Some(&app.report_tx_filter), &app.report_search, 300)
                    .unwrap_or_default();
                if txs.is_empty() {
                    ui.label(RichText::new("No matching transactions in this range.").color(p.text_muted));
                } else {
                    ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                        egui::Grid::new("ledger_tbl")
                            .striped(true)
                            .min_col_width(68.0)
                            .spacing([16.0, 6.0])
                            .show(ui, |ui| {
                                for h in ["Date & Time", "Type", "Amount", "Tendered", "Change", "Note"] {
                                    ui.label(RichText::new(h).strong().size(11.5).color(p.text_muted));
                                }
                                ui.end_row();
                                for t in txs {
                                    let (friendly, is_neg) = friendly_tx_type(&t.tx_type);
                                    ui.label(RichText::new(format_local_ts(t.created_utc_ms)).monospace().size(11.5).color(p.text_muted));
                                    ui.colored_label(if is_neg { p.offline } else { p.accent }, friendly);
                                    ui.label(
                                        RichText::new(format_pesos_exact(t.amount_centavos))
                                            .strong()
                                            .color(if t.amount_centavos < 0 { p.offline } else { p.text_primary }),
                                    );
                                    ui.label(format_pesos_exact(t.tendered_centavos));
                                    ui.label(format_pesos_exact(t.change_centavos));
                                    ui.label(&t.note);
                                    ui.end_row();
                                }
                            });
                    });
                }
            });
        }
        2 => {
            // Per-PC Revenue & Hours Breakdown (Feature B)
            tab_card(p).show(ui, |ui| {
                if station_rows.is_empty() {
                    ui.label(RichText::new("No station sessions recorded in this date range yet.").color(p.text_muted));
                } else {
                    let grand_c: i64 = station_rows.iter().map(|s| s.total_centavos.max(0)).sum::<i64>().max(1);
                    ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                        egui::Grid::new("station_rev_tbl")
                            .striped(true)
                            .min_col_width(88.0)
                            .spacing([18.0, 7.0])
                            .show(ui, |ui| {
                                for h in ["Station", "Sessions", "Total Usage", "Revenue", "Share"] {
                                    ui.label(RichText::new(h).strong().size(11.5).color(p.text_muted));
                                }
                                ui.end_row();
                                for s in &station_rows {
                                    let hrs = s.total_seconds / 3600;
                                    let mins = (s.total_seconds % 3600) / 60;
                                    let pct = (s.total_centavos.max(0) as f32 / grand_c as f32) * 100.0;
                                    ui.label(RichText::new(&s.display_name).strong());
                                    ui.label(s.session_count.to_string());
                                    ui.label(RichText::new(format!("{hrs}h {mins:02}m")).monospace());
                                    ui.label(RichText::new(format_pesos_exact(s.total_centavos)).strong().color(p.prepaid));
                                    ui.label(format!("{pct:.1}%"));
                                    ui.end_row();
                                }
                            });
                    });
                }
            });
        }
        _ => {
            // Shift History Tab
            let shifts = db.list_shifts(100).unwrap_or_default();
            tab_card(p).show(ui, |ui| {
                if shifts.is_empty() {
                    ui.label(RichText::new("No cashier shifts recorded yet. Open a shift from the Shift tab.").color(p.text_muted));
                } else {
                    ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                        egui::Grid::new("shift_hist_tbl")
                            .striped(true)
                            .min_col_width(72.0)
                            .spacing([14.0, 7.0])
                            .show(ui, |ui| {
                                for h in ["Shift", "Cashier", "Opened", "Closed", "Float", "Expected", "Counted", "Variance"] {
                                    ui.label(RichText::new(h).strong().size(11.5).color(p.text_muted));
                                }
                                ui.end_row();
                                for sh in shifts {
                                    ui.label(RichText::new(format!("#{}", sh.id)).monospace());
                                    ui.label(&sh.cashier_name);
                                    ui.label(RichText::new(format_local_ts(sh.opened_utc_ms)).size(11.5).color(p.text_muted));
                                    ui.label(
                                        RichText::new(
                                            sh.closed_utc_ms
                                                .map(format_local_ts)
                                                .unwrap_or_else(|| "OPEN".into()),
                                        )
                                        .size(11.5)
                                        .color(if sh.closed_utc_ms.is_none() { p.prepaid } else { p.text_muted }),
                                    );
                                    ui.label(format_pesos_exact(sh.opening_float_centavos));
                                    ui.label(format_pesos_exact(sh.expected_cash_centavos));
                                    if let Some(counted) = sh.counted_cash_centavos {
                                        let diff = counted - sh.expected_cash_centavos;
                                        ui.label(format_pesos_exact(counted));
                                        let col = if diff == 0 {
                                            p.prepaid
                                        } else if diff > 0 {
                                            p.accent
                                        } else {
                                            p.offline
                                        };
                                        let sign = if diff > 0 { "+" } else { "" };
                                        ui.colored_label(col, format!("{sign}{}", format_pesos_exact(diff)));
                                    } else {
                                        ui.label("—");
                                        ui.label("—");
                                    }
                                    ui.end_row();
                                }
                            });
                    });
                }
            });
        }
    }
}

fn setting_toggle_row(
    ui: &mut Ui,
    p: crate::ui_server::theme::Palette,
    title: &str,
    subtitle: &str,
    value: &mut bool,
    tooltip: &str,
) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_max_width((ui.available_width() - 56.0).max(160.0));
            ui.label(RichText::new(title).strong().size(13.0).color(p.text_primary));
            ui.label(RichText::new(subtitle).size(11.0).color(p.text_muted));
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            toggle_switch(ui, value, p).on_hover_text(tooltip);
        });
    });
}

pub fn render_settings_tab(app: &mut ServerConsoleApp, ui: &mut Ui) {
    let p = app.theme.palette();
    let db = app.server.state.lock().db.clone();

    let mut pol = app.settings_draft.clone();
    let prev_pol = pol.clone();

    let mut letters = decode_drive_mask(pol.hidden_drives_mask);
    let mut hc = letters.contains(&'C');
    let mut hd = letters.contains(&'D');
    let mut he = letters.contains(&'E');
    let mut hf = letters.contains(&'F');
    let mut hg = letters.contains(&'G');

    // Clean 2-Pane Professional Settings Layout (Zero Endless Vertical Scroll!)
    ui.horizontal(|ui| {
        ui.label(RichText::new("Settings").size(18.0).strong().color(p.text_primary));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add(
                    egui::Button::new(RichText::new("Save & Sync All").strong().color(Color32::WHITE))
                        .fill(p.accent)
                        .min_size(egui::vec2(132.0, 30.0)),
                )
                .on_hover_text("Persist all cafe settings and broadcast live to every connected Client")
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
            ui.label(RichText::new("Changes sync live to Clients").size(11.5).color(p.text_muted));
        });
    });
    ui.add_space(8.0);

    let total_w = ui.available_width().max(520.0);
    let nav_w = (total_w * 0.22).clamp(192.0, 232.0);
    let body_w = (total_w - nav_w - 14.0).max(300.0);

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(14.0, 0.0);

        // Left Category Rail (explicit ui.vertical so items stack vertically!)
        egui::Frame::none()
            .fill(p.bg_card)
            .stroke(Stroke::new(p.border_width, p.border))
            .rounding(8.0)
            .inner_margin(8.0)
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    let rail_inner = (nav_w - 16.0).max(160.0);
                    ui.set_min_width(rail_inner);
                    ui.set_max_width(rail_inner);
                    let sections = [
                        (0u8, "General & Billing", "Cafe name, Open Time min"),
                        (1, "Client Restrictions", "TaskMgr, Drives, Shells"),
                        (2, "Client Hub & Timer", "Pill, Widget, Chime"),
                        (3, "Power Saver", "Idle auto-shutdown"),
                        (4, "LAN Auto-Updater", "Push client updates"),
                    ];
                    for (idx, title, desc) in sections {
                        let active = app.settings_section == idx;
                        let fill = if active { p.accent.linear_multiply(0.18) } else { Color32::TRANSPARENT };
                        let stroke = if active { Stroke::new(1.0_f32, p.accent) } else { Stroke::NONE };
                        let resp = egui::Frame::none()
                            .fill(fill)
                            .stroke(stroke)
                            .rounding(6.0)
                            .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                            .show(ui, |ui| {
                                ui.vertical(|ui| {
                                    ui.set_min_width((rail_inner - 20.0).max(120.0));
                                    ui.label(
                                        RichText::new(title)
                                            .strong()
                                            .size(13.0)
                                            .color(if active { p.accent } else { p.text_primary }),
                                    );
                                    ui.label(RichText::new(desc).size(11.0).color(p.text_muted));
                                });
                            })
                            .response
                            .interact(egui::Sense::click());
                        if resp.clicked() {
                            app.settings_section = idx;
                        }
                        ui.add_space(4.0);
                    }
                });
            });

        // Right Direct Settings Pane (explicit ui.vertical so content stacks cleanly & fills pane!)
        egui::Frame::none()
            .fill(p.bg_card)
            .stroke(Stroke::new(p.border_width, p.border))
            .rounding(8.0)
            .inner_margin(16.0)
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    let pane_inner = (body_w - 32.0).max(260.0);
                    ui.set_min_width(pane_inner);
                    ui.set_max_width(pane_inner);

                    match app.settings_section {
                    0 => {
                        ui.label(RichText::new("General Cafe & Open Time Billing").strong().size(15.0));
                        ui.add_space(10.0);
                        egui::Grid::new("settings_general_grid")
                            .num_columns(2)
                            .spacing([20.0, 12.0])
                            .show(ui, |ui| {
                                ui.label(RichText::new("Cafe Name").strong())
                                    .on_hover_text("Displayed on Server console and Client Lock Screen");
                                ui.add(egui::TextEdit::singleline(&mut pol.cafe_name).desired_width(260.0));
                                ui.end_row();

                                ui.label(RichText::new("Open Time Starting Charge").strong())
                                    .on_hover_text("Minimum peso amount billed for Open Time sessions (e.g. ₱5 covers first 30m at ₱1/6m and only climbs above ₱5 after 30m). Synced with Rates & Promos.");
                                {
                                    let def_tariff = db.default_tariff().ok();
                                    let cur_rate_s = def_tariff.as_ref().map(|t| t.seconds_per_peso).unwrap_or(360);
                                    let cur_min_p = def_tariff.as_ref().map(|t| t.min_open_pesos).unwrap_or(5);
                                    let mut draft_min_p = cur_min_p;
                                    ui.vertical(|ui| {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                                            for preset in [1i64, 5, 10, 15, 20] {
                                                let active = draft_min_p == preset;
                                                let btn = egui::Button::new(format!("₱{preset}"))
                                                    .fill(if active { p.accent } else { p.bg_panel })
                                                    .min_size(egui::vec2(42.0, 26.0));
                                                if ui
                                                    .add(btn)
                                                    .on_hover_text(format!("Set Open Time starting minimum to ₱{preset}"))
                                                    .clicked()
                                                {
                                                    draft_min_p = preset;
                                                }
                                            }
                                            ui.add(egui::DragValue::new(&mut draft_min_p).range(0..=500).prefix("₱"))
                                                .on_hover_text("Custom minimum Open Time starting charge (₱0–₱500)");
                                        });
                                        let inc_m = open_time_included_minutes(cur_rate_s, draft_min_p);
                                        ui.label(
                                            RichText::new(if draft_min_p > 0 {
                                                format!("Starts at ₱{draft_min_p} (covers first {inc_m} min, climbs after)")
                                            } else {
                                                "No minimum floor (bills per-peso from minute 1)".into()
                                            })
                                            .size(11.0)
                                            .color(p.text_muted),
                                        );
                                    });
                                    if draft_min_p != cur_min_p {
                                        let t_name = def_tariff
                                            .as_ref()
                                            .map(|t| t.name.clone())
                                            .unwrap_or_else(|| "Standard Rate".into());
                                        if db.upsert_tariff(Some(1), &t_name, cur_rate_s, draft_min_p, true).is_ok() {
                                            app.edit_rate_seconds = cur_rate_s;
                                            app.edit_min_open_pesos = draft_min_p;
                                            app.server.broadcast_policies();
                                            let inc_m = open_time_included_minutes(cur_rate_s, draft_min_p);
                                            app.toast_info = Some(format!(
                                                "Open Time starting charge set to ₱{draft_min_p} (covers first {inc_m}m)."
                                            ));
                                        }
                                    }
                                }
                                ui.end_row();

                                ui.label(RichText::new("Open Time Cancel Grace").strong())
                                    .on_hover_text("Allows voiding accidental Open Time starts at ₱0 within this window");
                                ui.add(egui::DragValue::new(&mut pol.cancel_grace_seconds).range(0..=300).suffix(" sec"));
                                ui.end_row();

                                ui.label(RichText::new("Prepaid Early Refund").strong())
                                    .on_hover_text("Fair cafe refund policy when ending paid Guest Prepaid sessions early (rounded down to whole pesos; Comp/Voucher/Promo sessions are always ₱0)");
                                ui.vertical(|ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                                        for (pct, lbl) in [(0i64, "0% (None)"), (25, "25%"), (50, "50%"), (75, "75%")] {
                                            let active = pol.prepaid_refund_percent == pct;
                                            let btn = egui::Button::new(
                                                RichText::new(lbl)
                                                    .strong()
                                                    .color(if active { Color32::WHITE } else { p.text_primary }),
                                            )
                                            .fill(if active { p.accent } else { p.bg_panel })
                                            .min_size(egui::vec2(48.0, 26.0));
                                            if ui.add(btn).clicked() {
                                                pol.prepaid_refund_percent = pct;
                                            }
                                        }
                                        ui.add(
                                            egui::DragValue::new(&mut pol.prepaid_refund_percent)
                                                .range(0..=100)
                                                .suffix("%"),
                                        );
                                    });
                                    let ex_30m = crate::billing::prepaid_max_refund_pesos(1800, 360, 1000, pol.prepaid_refund_percent);
                                    ui.label(
                                        RichText::new(if pol.prepaid_refund_percent == 0 {
                                            "Disabled — ending Prepaid sessions never issues a cash refund.".into()
                                        } else {
                                            format!(
                                                "At {}%: 30m (₱5) left → max ₱{ex_30m} refund • Comp/Promo blocked",
                                                pol.prepaid_refund_percent
                                            )
                                        })
                                        .size(11.0)
                                        .color(p.text_muted),
                                    );
                                });
                                ui.end_row();

                                ui.label(RichText::new("Process Allowlist (CSV)").strong())
                                    .on_hover_text("Comma-separated executable names spared during watchdog & session-end cleanup");
                                ui.add(egui::TextEdit::singleline(&mut pol.app_allowlist_csv).desired_width((body_w - 220.0).clamp(180.0, 420.0)));
                                ui.end_row();

                                ui.label(RichText::new("Interface Text Size").strong())
                                    .on_hover_text("Cleanly adjusts Server UI font sizes while preserving native Windows DPI scaling and panel layouts");
                                ui.vertical(|ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                                        for ts in [
                                            crate::ui_server::theme::UiTextSize::Compact,
                                            crate::ui_server::theme::UiTextSize::Normal,
                                            crate::ui_server::theme::UiTextSize::Large,
                                        ] {
                                            let active = app.text_size == ts;
                                            let btn = egui::Button::new(
                                                RichText::new(ts.label())
                                                    .strong()
                                                    .color(if active { Color32::WHITE } else { p.text_primary }),
                                            )
                                            .fill(if active { p.accent } else { p.bg_panel })
                                            .min_size(egui::vec2(76.0, 28.0));
                                            if ui
                                                .add(btn)
                                                .on_hover_text(format!("Set Server UI text size to {}", ts.label()))
                                                .clicked()
                                            {
                                                app.set_text_size(ui.ctx(), ts);
                                                app.toast_info = Some(format!("Interface text size set to {}.", ts.label()));
                                            }
                                        }
                                    });
                                    ui.label(
                                        RichText::new("Uses native Windows DPI scaling — adjusts text legibility without shrinking panels.")
                                            .size(11.0)
                                            .color(p.text_muted),
                                    );
                                });
                                ui.end_row();
                            });

                        ui.add_space(12.0);
                        ui.separator();
                        ui.add_space(8.0);
                        setting_toggle_row(
                            ui,
                            p,
                            "Auto-Approve New LAN Clients (TOFU)",
                            "Automatically trust and pair newly discovered Client PCs on this LAN.",
                            &mut pol.auto_approve_clients,
                            "Automatically approve newly discovered LAN client PCs",
                        );
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new("Database Auto-Backup: Active (rolling 7-day daily snapshots saved in data\\backups\\).")
                                .size(11.0)
                                .color(p.prepaid),
                        );
                    }
                    1 => {
                        ui.label(RichText::new("Client OS Restrictions (Live Sync)").strong().size(15.0));
                        ui.add_space(10.0);

                        setting_toggle_row(
                            ui,
                            p,
                            "Block Task Manager",
                            "Sets DisableTaskMgr in HKLM+HKCU, blocks Ctrl+Shift+Esc, and stops Taskmgr / Process Explorer.",
                            &mut pol.block_task_manager,
                            "Block Task Manager on non-maintenance Client PCs",
                        );
                        ui.separator();
                        setting_toggle_row(
                            ui,
                            p,
                            "Block Control Panel & Windows Settings",
                            "Blocks SystemSettings.exe (ms-settings:), control.exe, and msconfig.exe.",
                            &mut pol.block_control_panel_settings,
                            "Block Control Panel & Windows Settings",
                        );
                        ui.separator();
                        setting_toggle_row(
                            ui,
                            p,
                            "Block Registry Editor, CMD, PowerShell & Terminal",
                            "Silently blocks regedit.exe, cmd.exe, powershell.exe, pwsh.exe, and wt.exe with zero popups.",
                            &mut pol.block_regedit_shells,
                            "Block Registry Editor & command shells",
                        );
                        ui.separator();
                        setting_toggle_row(
                            ui,
                            p,
                            "Hide Game Drives (NoDrives + NoViewOnDrive)",
                            "Hides selected drives in Explorer without restricting NTFS game update permissions.",
                            &mut pol.hide_game_drives_enabled,
                            "Hide game drives in both HKLM & HKCU immediately without reboot",
                        );
                        ui.add_enabled_ui(pol.hide_game_drives_enabled, |ui| {
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = egui::vec2(10.0, 4.0);
                                ui.label(RichText::new("Hidden Drives:").size(12.0).color(p.text_muted));
                                ui.checkbox(&mut hc, "C:");
                                ui.checkbox(&mut hd, "D:");
                                ui.checkbox(&mut he, "E:");
                                ui.checkbox(&mut hf, "F:");
                                ui.checkbox(&mut hg, "G:");
                                letters.clear();
                                if hc { letters.push('C'); }
                                if hd { letters.push('D'); }
                                if he { letters.push('E'); }
                                if hf { letters.push('F'); }
                                if hg { letters.push('G'); }
                                pol.hidden_drives_mask = compute_drive_mask(&letters);
                                ui.label(
                                    RichText::new(format!("({})", format_drive_mask_label(pol.hidden_drives_mask)))
                                        .size(11.5)
                                        .color(p.text_muted),
                                );
                            });
                        });
                        ui.separator();
                        setting_toggle_row(
                            ui,
                            p,
                            "Block Alt+Tab & Alt+F4 During Active Sessions",
                            "OFF (default): allowed while gaming; always blocked on the Lock Screen.",
                            &mut pol.block_alt_tab_when_active,
                            "Block Alt+Tab and Alt+F4 even during paid sessions",
                        );
                    }
                    2 => {
                        ui.label(RichText::new("Client Hub, Timer Pill & Session Controls").strong().size(15.0));
                        ui.add_space(10.0);

                        setting_toggle_row(
                            ui,
                            p,
                            "Auto-Open Client Hub on Session Start",
                            "Opens the LanCafe Games hub automatically when a customer logs in or starts.",
                            &mut pol.client_auto_open_hub,
                            "Auto-open Client Hub when a session starts",
                        );
                        ui.separator();
                        setting_toggle_row(
                            ui,
                            p,
                            "Desktop-Only Session Widget (Behind Games)",
                            "Places the session card at desktop level (HWND_BOTTOM) instead of a topmost pill.",
                            &mut pol.client_desktop_widget_mode,
                            "Switch between Compact Topmost Pill and Desktop-Only Session Widget",
                        );
                        ui.separator();
                        setting_toggle_row(
                            ui,
                            p,
                            "Minimal Time-Only Timer Pill",
                            "Shows only remaining time at bottom-right above taskbar (right-click or tray for menu).",
                            &mut pol.timer_time_only_mode,
                            "Toggle ultra-minimal time-only timer pill",
                        );
                        ui.separator();
                        setting_toggle_row(
                            ui,
                            p,
                            "Low-Time Warning Audio Chime",
                            "Plays a soft notification chime alongside the auto-fading 5m / 1m warning banner.",
                            &mut pol.low_time_audio_chime,
                            "Play soft chime on 5m / 1m warning",
                        );
                        ui.separator();
                        setting_toggle_row(
                            ui,
                            p,
                            "Guest / Prepaid Self End Session (2-Step Confirm)",
                            "Lets customers end their session from Client Hub/widget after a confirmation prompt.",
                            &mut pol.allow_guest_self_end,
                            "Allow Prepaid/Open Time customers to end sessions with confirmation",
                        );
                        ui.separator();
                        setting_toggle_row(
                            ui,
                            p,
                            "Close Launchers & Wipe Clipboard on Session End",
                            "Automatically closes Steam, Riot, Epic, Battle.net and clears Clipboard on lock.",
                            &mut pol.close_launchers_on_end,
                            "Close game launchers and wipe Clipboard when a session ends",
                        );
                    }
                    3 => {
                        ui.label(RichText::new("Idle Auto-Shutdown (Power Saver)").strong().size(15.0));
                        ui.add_space(10.0);
                        setting_toggle_row(
                            ui,
                            p,
                            "Enable Idle Auto-Shutdown",
                            "Shows a 20-second cancelable countdown on the Lock Screen before shutting down idle PCs (never affects active sessions or Maintenance Mode).",
                            &mut pol.idle_shutdown_enabled,
                            "Automatically shut down locked/idle Client PCs after timeout",
                        );
                        ui.add_space(12.0);
                        ui.add_enabled_ui(pol.idle_shutdown_enabled, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                                ui.label(RichText::new("Idle Timeout:").strong());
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
                                ui.add_sized(
                                    [86.0, 28.0],
                                    egui::DragValue::new(&mut pol.idle_shutdown_minutes)
                                        .range(1..=240)
                                        .suffix(" min"),
                                )
                                .on_hover_text("Custom timeout in minutes (1–240)");
                            });
                        });
                    }
                    _ => {
                        let stations = app.server.list_stations_snapshot();
                        let connected_cnt = stations.iter().filter(|s| s.connected).count();
                        let outdated_cnt = stations
                            .iter()
                            .filter(|s| s.connected && !s.client_version.is_empty() && s.client_version != crate::config::APP_VERSION)
                            .count();
                        ui.label(RichText::new("1-Click LAN Client Auto-Updater").strong().size(15.0));
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!(
                                "Server v{}  •  {connected_cnt} connected client(s)  •  {outdated_cnt} update(s) available.\nActive paid sessions automatically queue updates and apply cleanly the moment the session ends.",
                                crate::config::APP_VERSION
                            ))
                            .size(12.0)
                            .color(p.text_muted),
                        );
                        ui.add_space(14.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(10.0, 6.0);
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(format!("Push LanCafeClient.exe (v{}) to All Clients", crate::config::APP_VERSION))
                                            .strong()
                                            .color(Color32::WHITE),
                                    )
                                    .fill(p.accent)
                                    .min_size(egui::vec2(0.0, CTRL_H)),
                                )
                                .on_hover_text("Stream the Server's bundled signed LanCafeClient.exe (~1 MB) to every connected Client over encrypted LAN")
                                .clicked()
                            {
                                match crate::config::default_client_update_exe() {
                                    Some(exe) => match app.server.push_update_binary(&exe, None) {
                                        Ok(n) => app.toast_info = Some(format!("Pushing LanCafeClient.exe v{} to {n} client(s)...", crate::config::APP_VERSION)),
                                        Err(e) => app.toast_error = Some(e.to_string()),
                                    },
                                    None => app.toast_error = Some("Bundled updates\\LanCafeClient.exe not found. Run LanCafe-Setup.exe Update or use Select Custom LanCafeClient.exe...".into()),
                                }
                            }
                            if ui
                                .add(egui::Button::new("Select Custom LanCafeClient.exe...").min_size(egui::vec2(0.0, CTRL_H)))
                                .on_hover_text("Choose a newer LanCafeClient.exe file to verify (SHA-256 + Ed25519 + PE x64) and push to all Clients")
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
                    }
                }
                });
            });
    });

    // Instant live sync whenever any toggle or timeout changes
    let live_changed = pol.block_task_manager != prev_pol.block_task_manager
        || pol.block_control_panel_settings != prev_pol.block_control_panel_settings
        || pol.block_regedit_shells != prev_pol.block_regedit_shells
        || pol.hide_game_drives_enabled != prev_pol.hide_game_drives_enabled
        || pol.hidden_drives_mask != prev_pol.hidden_drives_mask
        || pol.block_alt_tab_when_active != prev_pol.block_alt_tab_when_active
        || pol.timer_time_only_mode != prev_pol.timer_time_only_mode
        || pol.client_auto_open_hub != prev_pol.client_auto_open_hub
        || pol.client_desktop_widget_mode != prev_pol.client_desktop_widget_mode
        || pol.allow_guest_self_end != prev_pol.allow_guest_self_end
        || pol.close_launchers_on_end != prev_pol.close_launchers_on_end
        || pol.auto_approve_clients != prev_pol.auto_approve_clients
        || pol.low_time_audio_chime != prev_pol.low_time_audio_chime
        || pol.idle_shutdown_enabled != prev_pol.idle_shutdown_enabled
        || pol.idle_shutdown_minutes != prev_pol.idle_shutdown_minutes
        || pol.prepaid_refund_percent != prev_pol.prepaid_refund_percent;

    app.settings_draft = pol.clone();
    if live_changed {
        if db.save_global_policies(&pol).is_ok() {
            app.server.broadcast_policies();
            app.toast_info = Some("Setting updated and synced live to all Clients.".into());
        }
    }
}

pub fn render_modals(app: &mut ServerConsoleApp, ctx: &Context) {
    render_live_focus_modal(app, ctx);
    render_task_manager_modal(app, ctx);
    render_pc_specs_modal(app, ctx);

    // Fair Cafe Prepaid Early-Refund Modal (only shown when policy refund >= ₱1; non-refundable ends instantly!)
    if let Some(mut prompt) = app.prepaid_refund_modal.clone() {
        let p = app.theme.palette();
        let mut keep_open = true;
        egui::Window::new(format!("End Prepaid — {}", prompt.display_name))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_min_width(390.0);
                egui::Frame::none()
                    .fill(p.bg_card)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .rounding(6.0)
                    .inner_margin(10.0)
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(format!(
                                "Remaining: {}  (Face value: ₱{}  •  Paid: ₱{})",
                                format_duration_hms(prompt.remaining_seconds),
                                prompt.unused_face_pesos,
                                prompt.paid_pesos
                            ))
                            .strong()
                            .size(12.5),
                        );
                        ui.add_space(3.0);
                        ui.label(
                            RichText::new(format!(
                                "Cafe Refund Policy ({}%): max refundable is ₱{} (deducts from Shift Z-Reading)",
                                prompt.policy_percent, prompt.max_refund_pesos
                            ))
                            .size(11.5)
                            .color(p.text_muted),
                        );
                    });

                ui.add_space(10.0);
                prompt.refund_pesos = prompt.refund_pesos.clamp(1, prompt.max_refund_pesos);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Cash Refund Amount:").strong());
                    ui.add(
                        egui::DragValue::new(&mut prompt.refund_pesos)
                            .range(1..=prompt.max_refund_pesos)
                            .prefix("₱"),
                    )
                    .on_hover_text("Adjust downward if needed (capped strictly at cafe policy maximum)");
                    ui.label(
                        RichText::new(format!("(max ₱{})", prompt.max_refund_pesos))
                            .size(11.5)
                            .color(p.text_muted),
                    );
                });

                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 0.0);
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(format!("Refund ₱{} & End", prompt.refund_pesos))
                                    .strong()
                                    .color(Color32::BLACK),
                            )
                            .fill(p.prepaid)
                            .min_size(egui::vec2(146.0, 34.0)),
                        )
                        .on_hover_text("End session, lock PC immediately, and record exact cash refund in Shift Z-Reading")
                        .clicked()
                    {
                        match app
                            .server
                            .stop_and_refund_prepaid(&prompt.terminal_id, prompt.refund_pesos)
                        {
                            Ok(_) => {
                                app.toast_info = Some(format!(
                                    "{}: Ended with ₱{} cash refund.",
                                    prompt.display_name, prompt.refund_pesos
                                ));
                                keep_open = false;
                            }
                            Err(e) => {
                                app.toast_error = Some(e.to_string());
                                keep_open = false;
                            }
                        }
                    }

                    if ui
                        .add(
                            egui::Button::new(RichText::new("End Without Refund").strong().color(p.offline))
                                .fill(p.bg_panel)
                                .stroke(Stroke::new(1.0_f32, p.offline.linear_multiply(0.85)))
                                .min_size(egui::vec2(146.0, 34.0)),
                        )
                        .on_hover_text("End session and lock PC immediately with ₱0 refund")
                        .clicked()
                    {
                        match app.server.stop_session(
                            &prompt.terminal_id,
                            crate::net::protocol::StopReason::CashierStop,
                        ) {
                            Ok(_) => {
                                app.toast_info = Some(format!(
                                    "{}: Session ended (no refund).",
                                    prompt.display_name
                                ));
                                keep_open = false;
                            }
                            Err(e) => {
                                app.toast_error = Some(e.to_string());
                                keep_open = false;
                            }
                        }
                    }

                    if ui
                        .add(egui::Button::new("Cancel").min_size(egui::vec2(76.0, 34.0)))
                        .clicked()
                    {
                        keep_open = false;
                    }
                });
            });
        app.prepaid_refund_modal = if keep_open { Some(prompt) } else { None };
    }

    // Drag-and-Drop Action Choice Modal (Move / Atomic 2-PC Swap / Rate-Synced Give Time)
    if let Some((src_id, dst_id)) = app.drop_action_popup.clone() {
        let p = app.theme.palette();
        let all_stations = app.server.list_stations_snapshot();
        let src_opt = all_stations.iter().find(|s| s.id == src_id).cloned();
        let dst_opt = all_stations.iter().find(|s| s.id == dst_id).cloned();

        let title = match (&src_opt, &dst_opt) {
            (Some(s), Some(d)) => format!("{}  →  {}", s.display_name, d.display_name),
            _ => "PC Action".into(),
        };

        egui::Window::new(title)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_min_width(400.0);
                let (Some(src), Some(dst)) = (src_opt, dst_opt) else {
                    ui.label("One of the selected stations is no longer available.");
                    if ui.button("Close").clicked() {
                        app.drop_action_popup = None;
                    }
                    return;
                };
                let Some(ref src_sess) = src.session else {
                    ui.label(format!("{} no longer has an active session.", src.display_name));
                    if ui.button("Close").clicked() {
                        app.drop_action_popup = None;
                    }
                    return;
                };

                let fmt_sess = |s: &crate::billing::session_sm::ActiveSessionView| -> String {
                    let t = if s.mode == "open_time" {
                        format_duration_hms(s.elapsed_seconds)
                    } else {
                        format_duration_hms(s.remaining_seconds())
                    };
                    format!("{} • {} ({t})", s.mode.to_uppercase().replace('_', " "), s.display_label)
                };

                egui::Frame::none()
                    .fill(p.bg_card)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .rounding(6.0)
                    .inner_margin(10.0)
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(format!("From {}:  {}", src.display_name, fmt_sess(src_sess)))
                                .strong()
                                .size(12.5),
                        );
                        ui.add_space(3.0);
                        if let Some(ref dst_sess) = dst.session {
                            ui.label(
                                RichText::new(format!("Target {}:  {}", dst.display_name, fmt_sess(dst_sess)))
                                    .size(12.5)
                                    .color(p.text_muted),
                            );
                        } else {
                            ui.label(
                                RichText::new(format!("Target {}:  IDLE (Ready)", dst.display_name))
                                    .size(12.5)
                                    .color(p.prepaid),
                            );
                        }
                    });

                ui.add_space(12.0);
                let both_prepaid = src_sess.mode == "prepaid"
                    && dst
                        .session
                        .as_ref()
                        .map(|d| d.mode == "prepaid")
                        .unwrap_or(true);
                let src_max_give_p = if src_sess.mode == "prepaid" {
                    src_sess.remaining_seconds() / src_sess.rate_seconds_per_peso.max(1)
                } else {
                    0
                };

                if dst.session.is_none() {
                    // Target is Idle → Full Move (exact time) OR Rate-Synced Give Time
                    if ui
                        .add_sized(
                            egui::vec2(384.0, 36.0),
                            egui::Button::new(
                                RichText::new(format!("⇄ Move / Change PC → {}", dst.display_name))
                                    .strong()
                                    .color(Color32::WHITE),
                            )
                            .fill(p.accent),
                        )
                        .on_hover_text("Moves the entire remaining session to the new PC and locks the old PC. Zero seconds lost.")
                        .clicked()
                    {
                        match app.server.transfer_session(&src.id, &dst.id) {
                            Ok(_) => {
                                app.selected_terminal_id = Some(dst.id.clone());
                                app.selected_terminal_ids.clear();
                                app.selected_terminal_ids.insert(dst.id.clone());
                                app.toast_info = Some(format!(
                                    "Moved {} → {} (exact time preserved).",
                                    src.display_name, dst.display_name
                                ));
                            }
                            Err(e) => app.toast_error = Some(e.to_string()),
                        }
                        app.drop_action_popup = None;
                    }
                    ui.label(
                        RichText::new(format!("Exact time moves to {} and {} locks cleanly.", dst.display_name, src.display_name))
                            .size(11.0)
                            .color(p.text_muted),
                    );
                } else {
                    // Target is Occupied → Atomic 2-PC Seat Swap (exact time preserved on BOTH PCs!)
                    if ui
                        .add_sized(
                            egui::vec2(384.0, 36.0),
                            egui::Button::new(
                                RichText::new(format!("⇄ Swap PCs ({} ⇄ {})", src.display_name, dst.display_name))
                                    .strong()
                                    .color(Color32::WHITE),
                            )
                            .fill(p.accent),
                        )
                        .on_hover_text("Atomically swaps both customers' timers/modes. Zero seconds reduced; open games stay running.")
                        .clicked()
                    {
                        match app.server.swap_sessions(&src.id, &dst.id) {
                            Ok(_) => {
                                app.selected_terminal_id = Some(dst.id.clone());
                                app.toast_info = Some(format!(
                                    "Swapped seats: {} ⇄ {} (exact times preserved).",
                                    src.display_name, dst.display_name
                                ));
                            }
                            Err(e) => app.toast_error = Some(e.to_string()),
                        }
                        app.drop_action_popup = None;
                    }
                    ui.label(
                        RichText::new("Exact times preserved on both PCs • Open games stay running.")
                            .size(11.0)
                            .color(p.text_muted),
                    );
                }

                if both_prepaid {
                    ui.add_space(10.0);
                    ui.add_enabled_ui(src_max_give_p >= 1, |ui| {
                        if ui
                            .add_sized(
                                egui::vec2(384.0, 34.0),
                                egui::Button::new(
                                    RichText::new(format!(
                                        "⇄ Give Time ({} → {}, Rate-Synced)",
                                        src.display_name, dst.display_name
                                    ))
                                    .strong(),
                                )
                                .fill(p.bg_card)
                                .stroke(Stroke::new(1.0_f32, p.prepaid.linear_multiply(0.85))),
                            )
                            .on_hover_text("Share whole-peso increments from source PC to target PC (source time reduces by the shared peso amount)")
                            .clicked()
                        {
                            app.share_source_id = Some(src.id.clone());
                            app.share_target_id = Some(dst.id.clone());
                            app.share_pesos = 1;
                            app.share_lock_source = false;
                            app.drop_action_popup = None;
                            app.show_share_time_modal = true;
                        }
                    });
                    if src_max_give_p < 1 {
                        ui.label(
                            RichText::new("Source PC has less than ₱1 remaining — Give Time unavailable.")
                                .size(11.0)
                                .color(p.open_time),
                        );
                    }
                }

                ui.add_space(10.0);
                if ui
                    .add_sized(egui::vec2(100.0, 30.0), egui::Button::new("Cancel"))
                    .clicked()
                {
                    app.drop_action_popup = None;
                }
            });
    }

    // 1-Click Confirmation Modal when Double-Clicking an Active Prepaid/Member PC
    if let Some((tid, name, mode)) = app.confirm_end_station.clone() {
        let p = app.theme.palette();
        egui::Window::new(format!("End Session — {name}?"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_min_width(330.0);
                let desc = if mode == "member" {
                    "Log out this Member session and lock the PC? Remaining balance will be saved safely to their wallet."
                } else {
                    "End this active Prepaid session and lock the PC? Any unused prepaid time remaining will be cleared."
                };
                ui.label(RichText::new(desc).size(12.5).color(p.text_muted));
                ui.add_space(12.0);
                let enter_confirm = ctx.input(|i| i.key_pressed(egui::Key::Enter));
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Yes, End Session").strong().color(Color32::WHITE))
                                .fill(p.offline)
                                .min_size(egui::vec2(148.0, 32.0)),
                        )
                        .clicked()
                        || enter_confirm
                    {
                        match app.server.stop_session(&tid, crate::net::protocol::StopReason::CashierStop) {
                            Ok(Some(pc)) => {
                                app.tendered_pesos = pc.amount_centavos / 100;
                                app.active_checkout = Some(pc);
                            }
                            Ok(None) => {
                                app.toast_info = Some(format!("{name}: Session ended (double-click)."));
                            }
                            Err(e) => app.toast_error = Some(e.to_string()),
                        }
                        app.confirm_end_station = None;
                    }
                    if ui
                        .add(egui::Button::new("Cancel").min_size(egui::vec2(96.0, 32.0)))
                        .clicked()
                    {
                        app.confirm_end_station = None;
                    }
                });
            });
    }

    // Compact Rename Station Modal (keeps Left Inspector zero-scroll!)
    if app.show_rename_modal {
        let p = app.theme.palette();
        let target_id = app.rename_station_for_id.clone();
        egui::Window::new("Rename Station")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_min_width(300.0);
                ui.label(
                    RichText::new("Updates the station label live on the Server and queues a Windows Device Name sync on the Client PC.")
                        .size(11.5)
                        .color(p.text_muted),
                );
                ui.add_space(8.0);
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut app.rename_station_draft)
                        .hint_text("e.g. PC-01 or VIP-02")
                        .desired_width(280.0),
                );
                let submitted = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Save Name").strong().color(Color32::WHITE))
                                .fill(p.accent)
                                .min_size(egui::vec2(116.0, 30.0)),
                        )
                        .clicked()
                        || submitted
                    {
                        if let Some(tid) = target_id {
                            let target_name = app.rename_station_draft.trim().to_string();
                            match app.server.rename_station(&tid, &target_name) {
                                Ok(_) => {
                                    app.toast_info = Some(format!("Renamed station to '{target_name}'."));
                                    app.show_rename_modal = false;
                                }
                                Err(e) => app.toast_error = Some(e.to_string()),
                            }
                        }
                    }
                    if ui
                        .add(egui::Button::new("Cancel").min_size(egui::vec2(88.0, 30.0)))
                        .clicked()
                    {
                        app.show_rename_modal = false;
                    }
                });
            });
    }

    if app.show_close_confirm_modal {
        let p = app.theme.palette();
        let stations = app.server.list_stations_snapshot();
        let active_n = stations.iter().filter(|s| s.session.is_some()).count();
        let conn_n = stations.iter().filter(|s| s.connected).count();
        egui::Window::new("Close LanCafe Server?")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_min_width(360.0);
                ui.label(
                    RichText::new(format!(
                        "{conn_n} station(s) are connected ({active_n} active paid session(s))."
                    ))
                    .strong(),
                );
                ui.add_space(6.0);
                ui.label(
                    RichText::new(
                        "Active Clients will continue running locally offline and reconcile when the Server starts again, but cashiers will not be able to manage PCs while the Server is closed.",
                    )
                    .size(12.0)
                    .color(p.text_muted),
                );
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Keep Server Running").strong().color(Color32::WHITE))
                                .fill(p.accent)
                                .min_size(egui::vec2(164.0, 34.0)),
                        )
                        .clicked()
                    {
                        app.show_close_confirm_modal = false;
                    }
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Close Server").strong().color(p.offline))
                                .min_size(egui::vec2(124.0, 34.0)),
                        )
                        .clicked()
                    {
                        app.show_close_confirm_modal = false;
                        app.allow_close_confirmed = true;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
            });
    }

    if let Some(pc) = app.active_checkout.clone() {
        let p = app.theme.palette();
        let win_title = if pc.from_client_self_end {
            format!("▲ OPEN TIME ENDED — {} (UNPAID)", pc.terminal_name)
        } else {
            format!("Checkout — {}", pc.terminal_name)
        };
        egui::Window::new(win_title)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_min_width(370.0);
                let due_p = pc.amount_centavos / 100;
                if pc.from_client_self_end {
                    egui::Frame::none()
                        .fill(p.open_time.linear_multiply(0.22))
                        .stroke(Stroke::new(1.5_f32, p.open_time))
                        .rounding(6.0)
                        .inner_margin(8.0)
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{} finished Open Time — PC is now LOCKED. Collect payment!",
                                    pc.terminal_name
                                ))
                                .strong()
                                .color(p.open_time),
                            );
                        });
                    ui.add_space(8.0);
                }
                ui.label(format!("Elapsed Time: {}", format_duration_hms(pc.elapsed_seconds)));
                ui.label(format!("Rate Snapshot: {}", format_rate_summary(pc.rate_seconds_per_peso)));
                if pc.min_open_pesos > 0 {
                    let inc_m = open_time_included_minutes(pc.rate_seconds_per_peso, pc.min_open_pesos);
                    ui.label(format!(
                        "Open Time Starting Min: ₱{} (covers first {inc_m} min)",
                        pc.min_open_pesos
                    ));
                }
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!("TOTAL DUE: ₱{due_p}"))
                        .size(28.0)
                        .strong()
                        .color(p.open_time),
                );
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
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("✓ Confirm Paid").strong().color(Color32::BLACK))
                                .fill(p.prepaid)
                                .min_size(egui::vec2(138.0, 36.0)),
                        )
                        .on_hover_text("Record payment in the cashier ledger and clear unpaid checkout")
                        .clicked()
                    {
                        let _ = app.server.settle_checkout(&pc.session_id, app.tendered_pesos * 100, None);
                        app.active_checkout = None;
                    }
                    if pc.can_void_grace
                        && ui
                            .add(egui::Button::new("Void (Grace)").min_size(egui::vec2(96.0, 36.0)))
                            .on_hover_text("Cancel accidental start at ₱0 (logged to audit history)")
                            .clicked()
                    {
                        let _ = app.server.settle_checkout(&pc.session_id, 0, Some("Accidental start cancel grace"));
                        app.active_checkout = None;
                    }
                    if ui
                        .add(egui::Button::new("Pay Later").min_size(egui::vec2(88.0, 36.0)))
                        .on_hover_text("Keep unpaid checkout pinned in the top orange banner across all tabs")
                        .clicked()
                    {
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

    // Rate-Synced Partial Prepaid Time Share Modal (v1.6.0)
    if app.show_share_time_modal {
        let p = app.theme.palette();
        let src_id = app.share_source_id.clone();
        let all_stations = app.server.list_stations_snapshot();
        let src_opt = src_id
            .as_ref()
            .and_then(|id| all_stations.iter().find(|s| &s.id == id))
            .cloned();

        egui::Window::new("Give Prepaid Time (Rate-Synced)")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_min_width(380.0);
                let Some(src) = src_opt else {
                    ui.label("Source station no longer found.");
                    if ui.button("Close").clicked() {
                        app.show_share_time_modal = false;
                    }
                    return;
                };
                let Some(sess) = src.session.as_ref().filter(|s| s.mode == "prepaid") else {
                    ui.label("Give Time is only available for active Guest Prepaid sessions.");
                    if ui.button("Close").clicked() {
                        app.show_share_time_modal = false;
                    }
                    return;
                };

                let rate_s = sess.rate_seconds_per_peso.max(1);
                let rem_s = sess.remaining_seconds();
                let max_pesos = rem_s / rate_s;
                let rate_mins = rate_s / 60;

                ui.label(
                    RichText::new(format!(
                        "From: {}  •  Remaining: {}",
                        src.display_name,
                        format_duration_hms(rem_s)
                    ))
                    .strong(),
                );
                ui.label(
                    RichText::new(format!(
                        "Rate: {}  •  Max whole-peso share: ₱{max_pesos} ({} min)",
                        format_rate_summary(rate_s),
                        (max_pesos * rate_s) / 60
                    ))
                    .size(12.0)
                    .color(p.text_muted),
                );
                ui.add_space(8.0);

                if max_pesos < 1 {
                    ui.colored_label(
                        p.offline,
                        "Less than 1 whole peso of time remaining — cannot share fractional minutes.",
                    );
                } else {
                    app.share_pesos = app.share_pesos.clamp(1, max_pesos);
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Share Amount:");
                        ui.add(
                            egui::DragValue::new(&mut app.share_pesos)
                                .range(1..=max_pesos)
                                .prefix("₱"),
                        );
                        ui.label(
                            RichText::new(format!(
                                "= {} min  ({} left: {} min)",
                                (app.share_pesos * rate_s) / 60,
                                src.display_name,
                                if app.share_lock_source {
                                    0
                                } else {
                                    (rem_s - app.share_pesos * rate_s).max(0) / 60
                                }
                            ))
                            .strong()
                            .color(p.prepaid),
                        );
                    });
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        for k in [1i64, 2, 5, 10, max_pesos] {
                            if k >= 1 && k <= max_pesos {
                                let lbl = if k == max_pesos {
                                    format!("Max ₱{k} ({}m)", k * rate_mins)
                                } else {
                                    format!("₱{k} ({}m)", k * rate_mins)
                                };
                                if ui.small_button(lbl).clicked() {
                                    app.share_pesos = k;
                                }
                            }
                        }
                    });
                    ui.add_space(6.0);
                    ui.checkbox(
                        &mut app.share_lock_source,
                        format!("Lock {} after sharing (forfeit loose <₱1 minutes)", src.display_name),
                    )
                    .on_hover_text("Unchecked (default): source PC keeps any leftover loose minutes. Checked: source PC locks immediately.");

                    ui.add_space(8.0);
                    let targets: Vec<_> = all_stations
                        .iter()
                        .filter(|t| {
                            t.id != src.id
                                && t.connected
                                && t.session
                                    .as_ref()
                                    .map(|x| x.mode == "prepaid")
                                    .unwrap_or(true)
                        })
                        .collect();

                    // If pre-targeted via Drag-and-Drop, show a 1-click direct primary button first!
                    if let Some(ref pre_tid) = app.share_target_id.clone() {
                        if let Some(pre_t) = targets.iter().find(|t| &t.id == pre_tid) {
                            let tag = if pre_t.session.is_some() { "[Active Prepaid]" } else { "[Idle]" };
                            let direct_lbl = format!(
                                "Give ₱{} ({}m) → {} Now {tag}",
                                app.share_pesos,
                                (app.share_pesos * rate_s) / 60,
                                pre_t.display_name
                            );
                            if ui
                                .add_sized(
                                    egui::vec2(360.0, 34.0),
                                    egui::Button::new(RichText::new(direct_lbl).strong().color(Color32::BLACK))
                                        .fill(p.prepaid),
                                )
                                .clicked()
                            {
                                match app.server.share_prepaid_time(
                                    &src.id,
                                    &pre_t.id,
                                    app.share_pesos,
                                    app.share_lock_source,
                                ) {
                                    Ok((shared_s, left_s)) => {
                                        app.toast_info = Some(format!(
                                            "Gave {}m (₱{}) from {} → {} ({} left: {}m).",
                                            shared_s / 60,
                                            app.share_pesos,
                                            src.display_name,
                                            pre_t.display_name,
                                            src.display_name,
                                            left_s / 60
                                        ));
                                        app.show_share_time_modal = false;
                                    }
                                    Err(e) => app.toast_error = Some(e.to_string()),
                                }
                            }
                            ui.add_space(6.0);
                        }
                    }

                    ui.label(RichText::new("Select Target PC (Idle or Active Prepaid):").strong());

                    if targets.is_empty() {
                        ui.colored_label(p.text_muted, "No connected Idle or Prepaid target PCs available.");
                    } else {
                        ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                            for t in targets {
                                let tag = if t.session.is_some() { "[Active Prepaid]" } else { "[Idle]" };
                                let btn_lbl = format!(
                                    "Give ₱{} ({}m) → {} {tag}",
                                    app.share_pesos,
                                    (app.share_pesos * rate_s) / 60,
                                    t.display_name
                                );
                                if ui.button(btn_lbl).clicked() {
                                    match app.server.share_prepaid_time(
                                        &src.id,
                                        &t.id,
                                        app.share_pesos,
                                        app.share_lock_source,
                                    ) {
                                        Ok((shared_s, left_s)) => {
                                            app.toast_info = Some(format!(
                                                "Gave {}m (₱{}) from {} → {} ({} left: {}m).",
                                                shared_s / 60,
                                                app.share_pesos,
                                                src.display_name,
                                                t.display_name,
                                                src.display_name,
                                                left_s / 60
                                            ));
                                            app.show_share_time_modal = false;
                                        }
                                        Err(e) => app.toast_error = Some(e.to_string()),
                                    }
                                }
                            }
                        });
                    }
                }

                ui.add_space(8.0);
                if ui.button("Cancel").clicked() {
                    app.show_share_time_modal = false;
                }
            });
    }

    // Remote Client IPv4 & DNS Configuration Modal (v1.6.0)
    if app.show_net_cfg_modal {
        let p = app.theme.palette();
        let tid_opt = app.net_cfg_terminal_id.clone();
        let st_opt = tid_opt.as_ref().and_then(|id| {
            app.server
                .list_stations_snapshot()
                .into_iter()
                .find(|s| &s.id == id)
        });
        if let Some(ref st) = st_opt {
            if !app.net_cfg_loaded_from_client {
                if let Some(ref reported) = st.net_config {
                    app.net_cfg_draft = reported.clone();
                    app.net_cfg_loaded_from_client = true;
                }
            }
        }

        let title = st_opt
            .as_ref()
            .map(|s| format!("Network IP / DNS — {}", s.display_name))
            .unwrap_or_else(|| "Network IP / DNS".into());

        egui::Window::new(title)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_min_width(400.0);
                let Some(st) = st_opt else {
                    ui.label("Station not found.");
                    if ui.button("Close").clicked() {
                        app.show_net_cfg_modal = false;
                    }
                    return;
                };

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "Adapter: {}  •  Current IP: {}",
                            if app.net_cfg_draft.adapter_name.is_empty() {
                                "Auto-detecting..."
                            } else {
                                &app.net_cfg_draft.adapter_name
                            },
                            st.last_ip
                        ))
                        .size(12.0)
                        .color(p.text_muted),
                    );
                    if ui.small_button("Refresh").clicked() {
                        app.net_cfg_loaded_from_client = false;
                        app.server.request_network_config(&st.id);
                    }
                });
                ui.add_space(6.0);

                ui.checkbox(&mut app.net_cfg_draft.dhcp_ip, "Obtain IPv4 address automatically (DHCP)");
                ui.add_enabled_ui(!app.net_cfg_draft.dhcp_ip, |ui| {
                    egui::Grid::new("net_ip_grid").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                        ui.label("Static IPv4:");
                        ui.add(egui::TextEdit::singleline(&mut app.net_cfg_draft.ip_address).hint_text("192.168.1.21").desired_width(210.0));
                        ui.end_row();
                        ui.label("Subnet Mask:");
                        ui.add(egui::TextEdit::singleline(&mut app.net_cfg_draft.subnet_mask).hint_text("255.255.255.0").desired_width(210.0));
                        ui.end_row();
                        ui.label("Default Gateway:");
                        ui.add(egui::TextEdit::singleline(&mut app.net_cfg_draft.gateway).hint_text("192.168.1.1").desired_width(210.0));
                        ui.end_row();
                    });
                });

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);

                ui.checkbox(&mut app.net_cfg_draft.dhcp_dns, "Obtain DNS servers automatically (DHCP)");
                ui.add_enabled_ui(!app.net_cfg_draft.dhcp_dns, |ui| {
                    egui::Grid::new("net_dns_grid").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                        ui.label("Primary DNS:");
                        ui.add(egui::TextEdit::singleline(&mut app.net_cfg_draft.dns_primary).hint_text("1.1.1.1").desired_width(210.0));
                        ui.end_row();
                        ui.label("Secondary DNS:");
                        ui.add(egui::TextEdit::singleline(&mut app.net_cfg_draft.dns_secondary).hint_text("8.8.8.8").desired_width(210.0));
                        ui.end_row();
                    });
                    ui.horizontal(|ui| {
                        if ui.small_button("Cloudflare (1.1.1.1 / 1.0.0.1)").clicked() {
                            app.net_cfg_draft.dns_primary = "1.1.1.1".into();
                            app.net_cfg_draft.dns_secondary = "1.0.0.1".into();
                        }
                        if ui.small_button("Google (8.8.8.8 / 8.8.4.4)").clicked() {
                            app.net_cfg_draft.dns_primary = "8.8.8.8".into();
                            app.net_cfg_draft.dns_secondary = "8.8.4.4".into();
                        }
                    });
                });

                ui.add_space(8.0);
                ui.label(
                    RichText::new("Safety Net: If a Static IP breaks Server connectivity, the Client automatically rolls back to its previous IP/DNS after 30 seconds.")
                        .size(11.5)
                        .color(p.open_time),
                );
                ui.add_space(10.0);

                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Apply IP & DNS").strong().color(Color32::WHITE))
                                .fill(p.accent),
                        )
                        .clicked()
                    {
                        match app.server.apply_client_network_config(
                            &st.id,
                            app.net_cfg_draft.clone(),
                            false,
                            30,
                        ) {
                            Ok(_) => {
                                app.toast_info = Some(format!(
                                    "Sent IPv4/DNS update to {} (30s auto-rollback active).",
                                    st.display_name
                                ));
                                app.show_net_cfg_modal = false;
                            }
                            Err(e) => app.toast_error = Some(e.to_string()),
                        }
                    }
                    if ui.button("Apply DNS Only").clicked() {
                        match app.server.apply_client_network_config(
                            &st.id,
                            app.net_cfg_draft.clone(),
                            true,
                            0,
                        ) {
                            Ok(_) => {
                                app.toast_info = Some(format!("Sent DNS update to {}.", st.display_name));
                                app.show_net_cfg_modal = false;
                            }
                            Err(e) => app.toast_error = Some(e.to_string()),
                        }
                    }
                    if ui.button("Cancel").clicked() {
                        app.show_net_cfg_modal = false;
                    }
                });
            });
    }

    // Bulk DNS Configuration Modal (Multi-Select, v1.6.0 — Static IP stays per-PC!)
    if app.show_bulk_dns_modal {
        let p = app.theme.palette();
        let target_ids: Vec<String> = app.selected_terminal_ids.iter().cloned().collect();
        egui::Window::new(format!("Bulk DNS Settings ({} PCs)", target_ids.len()))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_min_width(360.0);
                ui.label(
                    RichText::new("Updates DNS across all selected connected PCs without changing individual IPv4 addresses.")
                        .size(12.0)
                        .color(p.text_muted),
                );
                ui.add_space(8.0);
                ui.checkbox(&mut app.bulk_dns_dhcp, "Use DHCP DNS (Automatic)");
                ui.add_enabled_ui(!app.bulk_dns_dhcp, |ui| {
                    egui::Grid::new("bulk_dns_grid").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                        ui.label("Primary DNS:");
                        ui.add(egui::TextEdit::singleline(&mut app.bulk_dns_primary).desired_width(180.0));
                        ui.end_row();
                        ui.label("Secondary DNS:");
                        ui.add(egui::TextEdit::singleline(&mut app.bulk_dns_secondary).desired_width(180.0));
                        ui.end_row();
                    });
                    ui.horizontal(|ui| {
                        if ui.small_button("Cloudflare (1.1.1.1 / 1.0.0.1)").clicked() {
                            app.bulk_dns_primary = "1.1.1.1".into();
                            app.bulk_dns_secondary = "1.0.0.1".into();
                        }
                        if ui.small_button("Google (8.8.8.8 / 8.8.4.4)").clicked() {
                            app.bulk_dns_primary = "8.8.8.8".into();
                            app.bulk_dns_secondary = "8.8.4.4".into();
                        }
                    });
                });
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Push DNS to Selected PCs").strong().color(Color32::WHITE))
                                .fill(p.accent),
                        )
                        .clicked()
                    {
                        match app.server.bulk_apply_client_dns(
                            &target_ids,
                            app.bulk_dns_dhcp,
                            &app.bulk_dns_primary,
                            &app.bulk_dns_secondary,
                        ) {
                            Ok(n) => {
                                app.toast_info = Some(format!("Pushed DNS settings to {n} connected PC(s)."));
                                app.show_bulk_dns_modal = false;
                            }
                            Err(e) => app.toast_error = Some(e.to_string()),
                        }
                    }
                    if ui.button("Cancel").clicked() {
                        app.show_bulk_dns_modal = false;
                    }
                });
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

/// On-Demand Remote Task Manager Modal (v1.8.0 — zero idle overhead on Clients!)
fn render_task_manager_modal(app: &mut ServerConsoleApp, ctx: &Context) {
    let Some(tid) = app.task_mgr_terminal_id.clone() else {
        return;
    };
    let p = app.theme.palette();
    let st_opt = app
        .server
        .list_stations_snapshot()
        .into_iter()
        .find(|s| s.id == tid);
    let title = st_opt
        .as_ref()
        .map(|s| format!("Task Manager — {}", s.display_name))
        .unwrap_or_else(|| "Task Manager".into());

    let mut close_clicked = false;
    egui::Window::new(title)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .default_size([720.0, 460.0])
        .show(ctx, |ui| {
            ui.set_min_width(680.0);
            let Some(st) = st_opt else {
                ui.label("Station not found.");
                if ui.button("Close").clicked() {
                    close_clicked = true;
                }
                return;
            };

            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
                let user_btn = egui::Button::new(
                    RichText::new("User Apps Only")
                        .strong()
                        .color(if app.task_mgr_user_apps_only { Color32::WHITE } else { p.text_primary }),
                )
                .fill(if app.task_mgr_user_apps_only { p.accent } else { p.bg_card });
                if ui.add(user_btn).clicked() {
                    app.task_mgr_user_apps_only = true;
                }
                let all_btn = egui::Button::new(
                    RichText::new("All Processes")
                        .strong()
                        .color(if !app.task_mgr_user_apps_only { Color32::WHITE } else { p.text_primary }),
                )
                .fill(if !app.task_mgr_user_apps_only { p.accent } else { p.bg_card });
                if ui.add(all_btn).clicked() {
                    app.task_mgr_user_apps_only = false;
                }
                ui.add_sized(
                    [180.0, 26.0],
                    egui::TextEdit::singleline(&mut app.task_mgr_search).hint_text("Search process..."),
                );
                if ui.button("Refresh").clicked() {
                    app.server.request_process_list(&st.id);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Close").clicked() {
                        close_clicked = true;
                    }
                });
            });
            ui.add_space(6.0);
            ui.separator();
            ui.add_space(6.0);

            if !st.connected {
                ui.colored_label(p.offline, "Station is currently offline.");
                return;
            }

            let q = app.task_mgr_search.trim().to_ascii_lowercase();
            let filtered: Vec<_> = st
                .process_list
                .iter()
                .filter(|pr| {
                    if app.task_mgr_user_apps_only && !pr.is_user_app {
                        return false;
                    }
                    if !q.is_empty()
                        && !pr.name.to_ascii_lowercase().contains(&q)
                        && !pr.window_title.to_ascii_lowercase().contains(&q)
                    {
                        return false;
                    }
                    true
                })
                .collect();

            if filtered.is_empty() {
                ui.colored_label(
                    p.text_muted,
                    if st.process_list.is_empty() {
                        "Loading live processes from Client (requires Client v1.8+)..."
                    } else {
                        "No matching running apps. Switch to 'All Processes' to inspect background services."
                    },
                );
            } else {
                ScrollArea::vertical().max_height(350.0).show(ui, |ui| {
                    egui::Grid::new("remote_task_mgr_grid")
                        .striped(true)
                        .min_col_width(60.0)
                        .spacing([12.0, 6.0])
                        .show(ui, |ui| {
                            for h in ["Process", "Window Title", "PID", "RAM", "Actions"] {
                                ui.label(RichText::new(h).strong().color(p.text_muted));
                            }
                            ui.end_row();
                            for pr in filtered {
                                let protected = crate::service::sys_inspect::is_protected_system_exe(&pr.name);
                                ui.label(RichText::new(&pr.name).monospace().strong());
                                let wt = if pr.window_title.is_empty() {
                                    "—".to_string()
                                } else {
                                    pr.window_title.chars().take(34).collect()
                                };
                                ui.label(RichText::new(wt).size(11.5).color(p.text_muted));
                                ui.label(RichText::new(pr.pid.to_string()).monospace().size(11.5));
                                ui.label(RichText::new(format!("{} MB", pr.ram_mb)).monospace());
                                ui.horizontal(|ui| {
                                    ui.add_enabled_ui(!protected, |ui| {
                                        if ui
                                            .small_button("End")
                                            .on_hover_text("Send graceful close (WM_CLOSE) to this app")
                                            .clicked()
                                        {
                                            app.server.kill_remote_process(&st.id, pr.pid, false);
                                        }
                                        if ui
                                            .add(egui::Button::new(RichText::new("Kill").color(p.offline)).small())
                                            .on_hover_text("Force-terminate this process immediately")
                                            .clicked()
                                        {
                                            app.server.kill_remote_process(&st.id, pr.pid, true);
                                        }
                                        if ui
                                            .small_button("Block & Kill")
                                            .on_hover_text("Terminate now AND add to cafe-wide Blocked Apps blacklist")
                                            .clicked()
                                        {
                                            let db = app.server.state.lock().db.clone();
                                            let _ = db.add_blocked_app(&pr.name);
                                            app.server.broadcast_blacklist();
                                            app.server.kill_remote_process(&st.id, pr.pid, true);
                                            app.toast_info = Some(format!("Blocked & killed '{}'.", pr.name));
                                        }
                                    });
                                });
                                ui.end_row();
                            }
                        });
                });
            }
        });

    if close_clicked {
        app.task_mgr_terminal_id = None;
    }
}

/// Remote PC Hardware Specs, Storage Health & Anti-Theft Baseline Modal (v1.8.0)
fn render_pc_specs_modal(app: &mut ServerConsoleApp, ctx: &Context) {
    let Some(tid) = app.pc_specs_terminal_id.clone() else {
        return;
    };
    let p = app.theme.palette();
    let st_opt = app
        .server
        .list_stations_snapshot()
        .into_iter()
        .find(|s| s.id == tid);
    let title = st_opt
        .as_ref()
        .map(|s| format!("PC Specs & Health — {}", s.display_name))
        .unwrap_or_else(|| "PC Specs & Health".into());

    let mut close_clicked = false;
    egui::Window::new(title)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_min_width(500.0);
            let Some(st) = st_opt else {
                ui.label("Station not found.");
                if ui.button("Close").clicked() {
                    close_clicked = true;
                }
                return;
            };

            if let Some(ref alert) = st.hardware_tamper_alert {
                egui::Frame::none()
                    .fill(p.offline.linear_multiply(0.20))
                    .stroke(Stroke::new(1.5_f32, p.offline))
                    .rounding(6.0)
                    .inner_margin(10.0)
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(format!("▲ HARDWARE CHANGED ALERT: {alert}"))
                                .strong()
                                .color(p.offline),
                        );
                        ui.add_space(4.0);
                        if ui
                            .small_button("Accept New Hardware Baseline")
                            .on_hover_text("Clear alert after confirming a legitimate RAM/GPU/drive upgrade")
                            .clicked()
                        {
                            let _ = app.server.accept_hardware_baseline(&st.id);
                            app.toast_info = Some(format!("{}: Hardware baseline updated.", st.display_name));
                        }
                    });
                ui.add_space(8.0);
            }

            if let Some(ref sp) = st.system_specs {
                egui::Frame::none()
                    .fill(p.bg_card)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .rounding(8.0)
                    .inner_margin(12.0)
                    .show(ui, |ui| {
                        egui::Grid::new("pc_specs_kv_grid")
                            .num_columns(2)
                            .spacing([18.0, 6.0])
                            .show(ui, |ui| {
                                ui.label(RichText::new("Processor (CPU)").strong().color(p.text_muted));
                                ui.label(format!("{} ({} logical cores)", sp.cpu_name, sp.cpu_cores));
                                ui.end_row();

                                ui.label(RichText::new("Graphics (GPU)").strong().color(p.text_muted));
                                let vram = if sp.gpu_vram_mb >= 1024 {
                                    format!(" • {:.1} GB VRAM", sp.gpu_vram_mb as f32 / 1024.0)
                                } else if sp.gpu_vram_mb > 0 {
                                    format!(" • {} MB VRAM", sp.gpu_vram_mb)
                                } else {
                                    String::new()
                                };
                                ui.label(format!("{}{vram}", sp.gpu_name));
                                ui.end_row();

                                ui.label(RichText::new("Memory (RAM)").strong().color(p.text_muted));
                                let total_gb = sp.ram_total_mb as f32 / 1024.0;
                                let used_gb = sp.ram_used_mb as f32 / 1024.0;
                                ui.label(format!("{used_gb:.1} GB / {total_gb:.1} GB used"));
                                ui.end_row();

                                ui.label(RichText::new("Motherboard").strong().color(p.text_muted));
                                ui.label(&sp.motherboard);
                                ui.end_row();

                                ui.label(RichText::new("Operating System").strong().color(p.text_muted));
                                ui.label(&sp.os_label);
                                ui.end_row();

                                ui.label(RichText::new("Display").strong().color(p.text_muted));
                                ui.label(&sp.display_mode);
                                ui.end_row();

                                ui.label(RichText::new("Network & Uptime").strong().color(p.text_muted));
                                let up_h = sp.uptime_seconds / 3600;
                                let up_m = (sp.uptime_seconds % 3600) / 60;
                                ui.label(format!("{}  •  MAC {}  •  Up {up_h}h {up_m}m", st.last_ip, st.mac_address));
                                ui.end_row();
                            });
                    });

                ui.add_space(10.0);
                ui.label(RichText::new("Storage & Drive Space Health").strong());
                ui.add_space(4.0);
                egui::Frame::none()
                    .fill(p.bg_card)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .rounding(8.0)
                    .inner_margin(10.0)
                    .show(ui, |ui| {
                        if sp.drives.is_empty() {
                            ui.colored_label(p.text_muted, "No fixed drives reported.");
                        } else {
                            for d in &sp.drives {
                                let used = d.total_gb.saturating_sub(d.free_gb);
                                let frac = if d.total_gb > 0 {
                                    (used as f32 / d.total_gb as f32).clamp(0.0, 1.0)
                                } else {
                                    0.0
                                };
                                let free_pct = ((1.0 - frac) * 100.0).round() as u32;
                                let bar_col = if free_pct <= 10 {
                                    p.offline
                                } else if free_pct <= 20 {
                                    p.open_time
                                } else {
                                    p.prepaid
                                };
                                let lbl = if d.label.is_empty() {
                                    d.letter.clone()
                                } else {
                                    format!("{} ({})", d.letter, d.label)
                                };
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(lbl).strong());
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        ui.colored_label(
                                            bar_col,
                                            format!("{} GB free / {} GB ({free_pct}% free)", d.free_gb, d.total_gb),
                                        );
                                    });
                                });
                                let (bar_rect, _) = ui.allocate_exact_size(egui::vec2(468.0, 7.0), egui::Sense::hover());
                                ui.painter().rect_filled(bar_rect, 3.0, p.border);
                                ui.painter().rect_filled(
                                    egui::Rect::from_min_size(bar_rect.min, egui::vec2(bar_rect.width() * frac, bar_rect.height())),
                                    3.0,
                                    bar_col,
                                );
                                ui.add_space(6.0);
                            }
                        }
                    });
            } else {
                ui.colored_label(
                    p.text_muted,
                    "Waiting for hardware specs from Client (requires Client v1.8+ connected)...",
                );
            }

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if st.connected && ui.button("Refresh Specs").clicked() {
                    app.server.request_system_specs(&st.id);
                }
                if st.connected && ui.button("Open Task Manager...").clicked() {
                    app.pc_specs_terminal_id = None;
                    app.task_mgr_terminal_id = Some(st.id.clone());
                    app.task_mgr_last_poll_mono_ms = 0;
                    app.server.request_process_list(&st.id);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Close").clicked() {
                        close_clicked = true;
                    }
                });
            });
        });

    if close_clicked {
        app.pc_specs_terminal_id = None;
    }
}
