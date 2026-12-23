use crate::billing::session_sm::StationState;
use crate::billing::{format_rate_summary, pesos_for_minutes, prepaid_seconds_for_pesos};
use crate::config::{format_duration_hms, format_pesos};
use crate::ui_server::ServerConsoleApp;
use egui::{RichText, Ui, Vec2};

pub fn render_left_inspector(app: &mut ServerConsoleApp, ui: &mut Ui) {
    let p = app.theme.palette();
    let tariffs = app.server.state.lock().db.list_tariffs().unwrap_or_default();
    let promos = app.server.state.lock().db.list_promos().unwrap_or_default();
    let active_tariff = tariffs
        .iter()
        .find(|t| Some(t.id) == app.selected_tariff_id)
        .or_else(|| tariffs.first())
        .cloned();
    let rate_s = active_tariff.as_ref().map(|t| t.seconds_per_peso).unwrap_or(360);
    let min_open = active_tariff.as_ref().map(|t| t.min_open_pesos).unwrap_or(1);

    let stations = app.server.list_stations_snapshot();
    let selected = app
        .selected_terminal_id
        .as_ref()
        .and_then(|id| stations.iter().find(|s| &s.id == id))
        .cloned();

    let Some(st) = selected else {
        ui.vertical_centered(|ui| {
            ui.add_space(24.0);
            ui.label(RichText::new("No station selected").color(p.text_muted).strong());
            ui.label(RichText::new("Select a PC card on the right\nor wait for a Client to auto-discover.").size(12.0).color(p.text_muted));
        });
        return;
    };

    let state = st.state();
    let sc = p.status_color(state);

    egui::Frame::group(ui.style())
        .fill(p.bg_card)
        .inner_margin(10.0)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(&st.display_name).size(18.0).strong().color(p.text_primary));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.colored_label(sc, format!("{} {}", state.glyph(), state.label()));
                });
            });
            ui.label(RichText::new(format!("IP: {}  |  RAM: {} MB", st.last_ip, st.ram_mb)).size(11.0).color(p.text_muted));
            if let Some(sess) = &st.session {
                ui.add_space(4.0);
                let timer_txt = if sess.mode == "open_time" {
                    format!("Elapsed: {}", format_duration_hms(sess.elapsed_seconds))
                } else {
                    format!("Left: {}", format_duration_hms(sess.remaining_seconds()))
                };
                ui.label(RichText::new(timer_txt).size(16.0).strong().color(sc));
                ui.label(
                    RichText::new(format!(
                        "{}  •  {}",
                        sess.display_label,
                        format_pesos(sess.current_due_centavos())
                    ))
                    .color(p.text_muted),
                );
            }
        });

    ui.add_space(8.0);

    // Tariff selector
    ui.label(RichText::new("Tariff:").size(12.0).color(p.text_muted));
    let current_label = active_tariff
        .as_ref()
        .map(|t| format!("{} ({})", t.name, format_rate_summary(t.seconds_per_peso)))
        .unwrap_or_else(|| "Standard Rate".into());
    egui::ComboBox::from_id_salt("inspector_tariff")
        .selected_text(current_label)
        .width(ui.available_width())
        .show_ui(ui, |ui| {
            for t in &tariffs {
                if ui
                    .selectable_label(
                        Some(t.id) == app.selected_tariff_id,
                        format!("{} ({})", t.name, format_rate_summary(t.seconds_per_peso)),
                    )
                    .clicked()
                {
                    app.selected_tariff_id = Some(t.id);
                }
            }
        });

    ui.add_space(8.0);

    // Mode toggle (only when idle)
    if st.session.is_none() {
        ui.horizontal(|ui| {
            ui.radio_value(&mut app.inspector_prepaid, true, "Prepaid");
            ui.radio_value(&mut app.inspector_prepaid, false, "Open Time");
        });
        ui.add_space(4.0);
    }

    // Synced dual-column inputs [min] and [₱]
    let show_prepaid_controls = st.session.as_ref().map(|s| s.mode == "prepaid").unwrap_or(app.inspector_prepaid);
    if show_prepaid_controls {
        ui.columns(2, |cols| {
            cols[0].label(RichText::new("Minutes").size(11.0).color(p.text_muted));
            if cols[0]
                .add(egui::DragValue::new(&mut app.quick_minutes).range(0..=1440).suffix(" min"))
                .changed()
            {
                app.quick_pesos = pesos_for_minutes(app.quick_minutes, rate_s);
            }
            cols[1].label(RichText::new("Amount (₱)").size(11.0).color(p.text_muted));
            if cols[1]
                .add(egui::DragValue::new(&mut app.quick_pesos).range(0..=5000).prefix("₱"))
                .changed()
            {
                app.quick_minutes = prepaid_seconds_for_pesos(app.quick_pesos, rate_s) / 60;
            }
        });

        ui.add_space(6.0);
        // Paired preset grid dynamically mapped to current tariff rate
        let preset_mins = [15i64, 30, 45, 60, 90, 120, 180];
        let preset_pesos = [5i64, 10, 15, 20, 25, 30, 50];
        for i in 0..preset_mins.len() {
            ui.columns(2, |cols| {
                let m = preset_mins[i];
                let cost_m = pesos_for_minutes(m, rate_s);
                if cols[0]
                    .add_sized(
                        Vec2::new(cols[0].available_width(), 24.0),
                        egui::Button::new(format!("{m} min")),
                    )
                    .clicked()
                {
                    app.quick_minutes = m;
                    app.quick_pesos = cost_m;
                }
                let ps = preset_pesos[i];
                let secs = prepaid_seconds_for_pesos(ps, rate_s);
                if cols[1]
                    .add_sized(
                        Vec2::new(cols[1].available_width(), 24.0),
                        egui::Button::new(format!("₱{ps} ({}m)", secs / 60)),
                    )
                    .clicked()
                {
                    app.quick_pesos = ps;
                    app.quick_minutes = secs / 60;
                }
            });
        }

        // Promo Bundles (#8)
        if !promos.is_empty() && st.session.is_none() {
            ui.add_space(6.0);
            ui.label(RichText::new("PROMO BUNDLES").size(11.0).strong().color(p.text_muted));
            for promo in promos.iter().filter(|x| x.is_active) {
                let label = format!("{} — {} ({}h)", promo.name, format_pesos(promo.price_centavos), promo.seconds / 3600);
                if ui.add_sized(Vec2::new(ui.available_width(), 26.0), egui::Button::new(label)).clicked() {
                    if let Err(e) = app.server.start_prepaid(
                        &st.id,
                        promo.price_centavos,
                        promo.seconds,
                        active_tariff.as_ref().map(|t| t.id),
                        Some(promo.id),
                        rate_s,
                        &promo.name,
                    ) {
                        app.toast_error = Some(e.to_string());
                    }
                }
            }
        }
    }

    ui.add_space(8.0);
    // Primary action button(s)
    if let Some(sess) = &st.session {
        if sess.mode == "prepaid" {
            let add_sec = if app.quick_minutes > 0 {
                app.quick_minutes * 60
            } else {
                prepaid_seconds_for_pesos(app.quick_pesos, rate_s)
            };
            let add_c = app.quick_pesos * 100;
            if ui
                .add_sized(
                    Vec2::new(ui.available_width(), 34.0),
                    egui::Button::new(format!("+ Top-Up ({} min / ₱{})", add_sec / 60, app.quick_pesos)),
                )
                .clicked()
                && add_sec > 0
            {
                if let Err(e) = app.server.topup_active_prepaid(&st.id, add_sec, add_c) {
                    app.toast_error = Some(e.to_string());
                }
            }
        }
        ui.add_space(4.0);
        ui.columns(2, |cols| {
            let p_label = if sess.paused { "▶ Resume" } else { "❚❚ Pause" };
            if cols[0].add_sized(Vec2::new(cols[0].available_width(), 30.0), egui::Button::new(p_label)).clicked() {
                let _ = app.server.toggle_pause(&st.id);
            }
            if cols[1].add_sized(Vec2::new(cols[1].available_width(), 30.0), egui::Button::new("⇄ Transfer")).clicked() {
                app.transfer_source_id = Some(st.id.clone());
                app.show_transfer_modal = true;
            }
        });
        ui.add_space(4.0);
        let stop_lbl = if sess.mode == "open_time" { "Stop & Checkout" } else { "End Session" };
        if ui.add_sized(Vec2::new(ui.available_width(), 32.0), egui::Button::new(stop_lbl)).clicked() {
            match app.server.stop_session(&st.id, crate::net::protocol::StopReason::CashierStop) {
                Ok(Some(pc)) => {
                    app.tendered_pesos = pc.amount_centavos / 100;
                    app.active_checkout = Some(pc);
                }
                Ok(None) => {}
                Err(e) => app.toast_error = Some(e.to_string()),
            }
        }
    } else if state == StationState::PendingApproval {
        if ui.add_sized(Vec2::new(ui.available_width(), 34.0), egui::Button::new("Approve Station")).clicked() {
            let _ = app.server.state.lock().db.set_terminal_approved(&st.id, true);
            if let Some(rt) = app.server.state.lock().stations.get_mut(&st.id) {
                rt.approved = true;
            }
        }
    } else {
        let start_lbl = if app.inspector_prepaid {
            format!("Start Prepaid (₱{} / {}m)", app.quick_pesos, app.quick_minutes)
        } else {
            "Start Open Time".into()
        };
        if ui
            .add_sized(
                Vec2::new(ui.available_width(), 36.0),
                egui::Button::new(RichText::new(start_lbl).strong()),
            )
            .clicked()
        {
            let res = if app.inspector_prepaid {
                let sec = if app.quick_minutes > 0 {
                    app.quick_minutes * 60
                } else {
                    prepaid_seconds_for_pesos(app.quick_pesos, rate_s)
                };
                if sec <= 0 {
                    Err(crate::error::AppError::Billing("Enter minutes or pesos > 0".into()))
                } else {
                    app.server
                        .start_prepaid(
                            &st.id,
                            app.quick_pesos * 100,
                            sec,
                            active_tariff.as_ref().map(|t| t.id),
                            None,
                            rate_s,
                            "Guest",
                        )
                        .map(|_| ())
                }
            } else {
                app.server
                    .start_open_time(&st.id, active_tariff.as_ref().map(|t| t.id), rate_s, min_open, "Guest")
                    .map(|_| ())
            };
            if let Err(e) = res {
                app.toast_error = Some(e.to_string());
            }
        }
    }
}
