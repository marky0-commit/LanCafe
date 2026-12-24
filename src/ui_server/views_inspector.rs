use crate::billing::session_sm::StationState;
use crate::billing::{
    format_rate_summary, open_time_included_minutes, pesos_for_minutes, prepaid_seconds_for_pesos,
};
use crate::config::{format_duration_hms, format_pesos, APP_VERSION};
use crate::ui_server::ServerConsoleApp;
use egui::{Color32, RichText, Stroke, TextWrapMode, Ui, Vec2};

const BTN_H: f32 = 34.0;
const SECTION_GAP: f32 = 10.0;
const CARD_PAD: f32 = 12.0;

fn section_card(p: crate::ui_server::theme::Palette) -> egui::Frame {
    egui::Frame::none()
        .fill(p.bg_card)
        .stroke(Stroke::new(p.border_width, p.border))
        .rounding(8.0)
        .inner_margin(CARD_PAD)
}

pub fn render_left_inspector(app: &mut ServerConsoleApp, ui: &mut Ui) {
    let p = app.theme.palette();
    let outer_w = ui.available_width().max(220.0);
    let inner_w = (outer_w - CARD_PAD * 2.0).max(180.0);
    let col_w = ((inner_w - 8.0) / 2.0).max(76.0);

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

    // Multi-Select Bulk Control Mode (when 2+ PCs are selected!)
    if app.selected_terminal_ids.len() > 1 {
        let multi_stations: Vec<_> = stations
            .iter()
            .filter(|s| app.selected_terminal_ids.contains(&s.id))
            .cloned()
            .collect();
        if multi_stations.len() > 1 {
            render_multi_select_inspector(
                app,
                ui,
                inner_w,
                col_w,
                &multi_stations,
                &tariffs,
                active_tariff.as_ref(),
                rate_s,
                min_open,
            );
            return;
        }
    }

    let selected = app
        .selected_terminal_id
        .as_ref()
        .and_then(|id| stations.iter().find(|s| &s.id == id))
        .cloned();

    let Some(st) = selected else {
        section_card(p).show(ui, |ui| {
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);
            ui.vertical_centered(|ui| {
                ui.add_space(20.0);
                ui.label(RichText::new("No station selected").color(p.text_muted).strong().size(15.0));
                ui.add_space(6.0);
                ui.label(
                    RichText::new("Click any PC card on the right\nto start, add, or subtract time.")
                        .size(12.0)
                        .color(p.text_muted),
                );
                ui.add_space(20.0);
            });
        });
        return;
    };

    let state = st.state();
    let sc = p.status_color(state);

    // 1. Station Info Card
    section_card(p).show(ui, |ui| {
        ui.set_min_width(inner_w);
        ui.set_max_width(inner_w);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 4.0);
            ui.label(RichText::new(&st.display_name).size(16.5).strong().color(p.text_primary));
            egui::Frame::none()
                .fill(sc.linear_multiply(0.18))
                .stroke(Stroke::new(1.0_f32, sc.linear_multiply(0.75)))
                .rounding(10.0)
                .inner_margin(egui::Margin::symmetric(8.0, 2.0))
                .show(ui, |ui| {
                    ui.label(RichText::new(format!("{} {}", state.glyph(), state.label())).size(10.5).strong().color(sc));
                });
        });
        ui.add_space(2.0);
        let ver_label = if st.client_version.is_empty() {
            "v?".to_string()
        } else {
            format!("v{}", st.client_version)
        };
        ui.label(
            RichText::new(format!("{}  •  {} MB RAM  •  {ver_label}", st.last_ip, st.ram_mb))
                .size(11.5)
                .color(p.text_muted),
        );

        if st.in_maintenance {
            ui.add_space(6.0);
            egui::Frame::none()
                .fill(p.maint.linear_multiply(0.18))
                .stroke(Stroke::new(1.0_f32, p.maint))
                .rounding(6.0)
                .inner_margin(egui::Margin::symmetric(8.0, 4.0))
                .show(ui, |ui| {
                    ui.label(RichText::new("▲ MAINTENANCE MODE (UNRESTRICTED)").size(10.5).strong().color(p.maint));
                });
        }

        if let Some(ref upd) = st.update_status {
            ui.add_space(4.0);
            if st.update_failed {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(format!("Update: {upd}")).size(11.0).strong().color(p.offline));
                    if st.connected
                        && ui
                            .small_button("Retry")
                            .on_hover_text("Retry pushing the update binary to this Client")
                            .clicked()
                    {
                        let path_opt = app
                            .server
                            .state
                            .lock()
                            .last_push_exe_path
                            .clone()
                            .or_else(crate::config::default_client_update_exe);
                        if let Some(exe) = path_opt {
                            match app.server.push_update_binary(&exe, Some(st.id.clone())) {
                                Ok(_) => app.toast_info = Some(format!("Retrying update on {}...", st.display_name)),
                                Err(e) => app.toast_error = Some(e.to_string()),
                            }
                        } else {
                            app.toast_error = Some("Bundled updates\\LanCafeClient.exe not found.".into());
                        }
                    }
                });
            } else {
                ui.label(RichText::new(format!("Update: {upd}")).size(11.0).color(p.open_time));
            }
        } else if st.connected && !st.client_version.is_empty() && st.client_version != APP_VERSION {
            ui.add_space(6.0);
            if ui
                .add_sized(
                    Vec2::new(inner_w, 28.0),
                    egui::Button::new(RichText::new(format!("Update Available → v{APP_VERSION}")).strong().color(Color32::BLACK))
                        .fill(p.open_time),
                )
                .on_hover_text("Push bundled LanCafeClient.exe to this Client (applies immediately if Idle, or after session ends)")
                .clicked()
            {
                if let Some(exe) = crate::config::default_client_update_exe() {
                    match app.server.push_update_binary(&exe, Some(st.id.clone())) {
                        Ok(_) => app.toast_info = Some(format!("Pushing LanCafeClient.exe v{APP_VERSION} to {}...", st.display_name)),
                        Err(e) => app.toast_error = Some(e.to_string()),
                    }
                } else {
                    app.toast_error = Some("Bundled updates\\LanCafeClient.exe not found.".into());
                }
            }
        }

        // Remote Rename Station (live LanCafe label + Windows Computer Name sync)
        if app.rename_station_for_id.as_deref() != Some(st.id.as_str()) {
            app.rename_station_for_id = Some(st.id.clone());
            app.rename_station_draft = st.display_name.clone();
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
            let input_w = (inner_w - 72.0).max(90.0);
            ui.add_sized(
                Vec2::new(input_w, 28.0),
                egui::TextEdit::singleline(&mut app.rename_station_draft)
                    .hint_text("Station name")
                    .vertical_align(egui::Align::Center),
            )
            .on_hover_text("New display name (also queues Windows Computer Name sync on the Client)");
            if ui
                .add_sized(Vec2::new(66.0, 28.0), egui::Button::new("Rename"))
                .on_hover_text("Rename this station live on Server & Client PC")
                .clicked()
            {
                let target_name = app.rename_station_draft.trim().to_string();
                match app.server.rename_station(&st.id, &target_name) {
                    Ok(_) => app.toast_info = Some(format!("Renamed station to '{target_name}'.")),
                    Err(e) => app.toast_error = Some(e.to_string()),
                }
            }
        });

        if let Some(sess) = &st.session {
            ui.add_space(8.0);
            let timer_txt = if sess.mode == "open_time" {
                format!("Elapsed: {}", format_duration_hms(sess.elapsed_seconds))
            } else {
                format!("Left: {}", format_duration_hms(sess.remaining_seconds()))
            };
            ui.label(RichText::new(timer_txt).monospace().size(18.0).strong().color(sc));
            let due_suffix = if sess.mode == "open_time" && sess.min_open_pesos > 1 {
                format!(" (Min ₱{})", sess.min_open_pesos)
            } else {
                String::new()
            };
            ui.label(
                RichText::new(format!(
                    "{}  •  {}{due_suffix}",
                    sess.display_label,
                    format_pesos(sess.current_due_centavos())
                ))
                .size(12.0)
                .color(p.text_muted),
            );
        }

        ui.add_space(10.0);
        ui.add_enabled_ui(st.connected, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                let live_btn = egui::Button::new(RichText::new("Live Screen").strong().size(12.0))
                    .stroke(Stroke::new(1.0_f32, if st.connected { p.accent } else { p.border }));
                if ui
                    .add_sized(Vec2::new(col_w, BTN_H), live_btn)
                    .on_hover_text(if st.connected {
                        "Open sharp 1280×720 live view (4–5 FPS) for this Client PC"
                    } else {
                        "Station must be connected to stream its screen"
                    })
                    .clicked()
                {
                    app.focus_live_station_id = Some(st.id.clone());
                }

                let net_btn = egui::Button::new(RichText::new("IP / DNS").strong().size(12.0))
                    .stroke(Stroke::new(1.0_f32, p.border));
                if ui
                    .add_sized(Vec2::new(col_w, BTN_H), net_btn)
                    .on_hover_text("Remotely view or change this Client PC's IPv4 (DHCP/Static) and DNS servers (with 30s safety rollback)")
                    .clicked()
                {
                    app.net_cfg_terminal_id = Some(st.id.clone());
                    app.net_cfg_loaded_from_client = false;
                    app.server.request_network_config(&st.id);
                    app.show_net_cfg_modal = true;
                }
            });
        });
    });

    ui.add_space(SECTION_GAP);

    // 2. Tariff & Billing Mode Card
    section_card(p).show(ui, |ui| {
        ui.set_min_width(inner_w);
        ui.set_max_width(inner_w);
        ui.label(RichText::new("Tariff").size(12.0).strong().color(p.text_muted));
        ui.add_space(4.0);
        let current_label = active_tariff
            .as_ref()
            .map(|t| format!("{} ({})", t.name, format_rate_summary(t.seconds_per_peso)))
            .unwrap_or_else(|| "Standard Rate".into());
        egui::ComboBox::from_id_salt("inspector_tariff")
            .selected_text(current_label)
            .width(inner_w)
            .height(220.0)
            .show_ui(ui, |ui| {
                for t in &tariffs {
                    if ui
                        .selectable_label(
                            Some(t.id) == app.selected_tariff_id,
                            format!("{} ({})", t.name, format_rate_summary(t.seconds_per_peso)),
                        )
                        .on_hover_text("Rate snapshot applied when starting new sessions")
                        .clicked()
                    {
                        app.selected_tariff_id = Some(t.id);
                    }
                }
            });

        if st.session.is_none() {
            ui.add_space(8.0);
            ui.label(RichText::new("Session Mode").size(12.0).strong().color(p.text_muted));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                let pre_btn = egui::Button::new(
                    RichText::new("Prepaid")
                        .strong()
                        .color(if app.inspector_prepaid { Color32::WHITE } else { p.text_primary }),
                )
                .fill(if app.inspector_prepaid { p.accent } else { p.bg_panel });
                if ui
                    .add_sized(Vec2::new(col_w, BTN_H), pre_btn)
                    .on_hover_text("Pay upfront; PC locks automatically when time reaches 00:00")
                    .clicked()
                {
                    app.inspector_prepaid = true;
                }
                let open_btn = egui::Button::new(
                    RichText::new("Open Time")
                        .strong()
                        .color(if !app.inspector_prepaid { Color32::BLACK } else { p.text_primary }),
                )
                .fill(if !app.inspector_prepaid { p.open_time } else { p.bg_panel });
                if ui
                    .add_sized(Vec2::new(col_w, BTN_H), open_btn)
                    .on_hover_text("Play first, pay after; rounds up to the next peso increment")
                    .clicked()
                {
                    app.inspector_prepaid = false;
                }
            });
        }
    });

    let is_occupied = st.session.is_some();
    let show_quick_grid = st
        .session
        .as_ref()
        .map(|s| s.mode == "prepaid" || s.mode == "member" || s.mode == "open_time")
        .unwrap_or(app.inspector_prepaid);

    // 3. Quick Time (1-Click) Card — exact pixel-aligned 2-column rhythm
    if show_quick_grid {
        ui.add_space(SECTION_GAP);
        section_card(p).show(ui, |ui| {
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);
            ui.style_mut().wrap_mode = Some(TextWrapMode::Extend);

            let add_color = p.prepaid;
            let sub_color = p.offline;
            ui.label(RichText::new("Quick Time (1-Click)").size(12.0).strong().color(p.text_muted));
            ui.add_space(6.0);

            // Segmented + Add / - Subtract toggle aligned identically to 2x3 preset grid
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                let add_btn = egui::Button::new(
                    RichText::new("+ Add")
                        .strong()
                        .size(12.5)
                        .color(if app.time_add_mode { Color32::BLACK } else { add_color }),
                )
                .fill(if app.time_add_mode { add_color } else { p.bg_panel })
                .stroke(Stroke::new(1.0_f32, add_color));
                if ui
                    .add_sized(Vec2::new(col_w, BTN_H), add_btn)
                    .on_hover_text("Add mode: clicking any preset immediately adds time (or starts a Prepaid session if Idle)")
                    .clicked()
                {
                    app.time_add_mode = true;
                }

                let sub_btn = egui::Button::new(
                    RichText::new("− Subtract")
                        .strong()
                        .size(12.5)
                        .color(if !app.time_add_mode { Color32::WHITE } else { sub_color }),
                )
                .fill(if !app.time_add_mode { sub_color } else { p.bg_panel })
                .stroke(Stroke::new(1.0_f32, sub_color));
                if ui
                    .add_sized(Vec2::new(col_w, BTN_H), sub_btn)
                    .on_hover_text("Subtract mode: clicking any preset immediately deducts that time/amount (clamped at 0)")
                    .clicked()
                {
                    app.time_add_mode = false;
                }
            });

            ui.add_space(8.0);
            let accent = if app.time_add_mode { add_color } else { sub_color };
            let sign = if app.time_add_mode { "+" } else { "−" };

            let apply_instant = |app: &mut ServerConsoleApp, secs: i64, centavos: i64| {
                if secs <= 0 {
                    return;
                }
                if is_occupied {
                    let signed_s = if app.time_add_mode { secs } else { -secs };
                    let signed_c = if app.time_add_mode { centavos } else { -centavos };
                    if let Err(e) = app.server.adjust_session_time(&st.id, signed_s, signed_c) {
                        app.toast_error = Some(e.to_string());
                    } else {
                        app.toast_info = Some(format!(
                            "{}: {sign}{} min applied",
                            st.display_name,
                            secs / 60
                        ));
                    }
                } else if app.time_add_mode {
                    if let Err(e) = app.server.start_prepaid(
                        &st.id,
                        centavos,
                        secs,
                        active_tariff.as_ref().map(|t| t.id),
                        None,
                        rate_s,
                        "Guest",
                    ) {
                        app.toast_error = Some(e.to_string());
                    }
                } else {
                    app.toast_error = Some("Switch to + Add mode to start a session on an idle PC.".into());
                }
            };

            let presets: &[i64] = &[5, 10, 15, 20, 30, 50];
            for row in presets.chunks(2) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                    for pesos in row {
                        let secs = prepaid_seconds_for_pesos(*pesos, rate_s);
                        let mins = secs / 60;
                        let text = format!("{sign}₱{pesos} / {mins}m");
                        let btn = egui::Button::new(RichText::new(text).strong().size(12.0).color(p.text_primary))
                            .fill(p.bg_panel)
                            .stroke(Stroke::new(1.0_f32, accent.linear_multiply(0.8)));
                        let tip = if is_occupied {
                            format!("Click to immediately {sign}{mins} min ({sign}₱{pesos}) on {}", st.display_name)
                        } else {
                            format!("Click to start Prepaid ({mins} min / ₱{pesos}) immediately on {}", st.display_name)
                        };
                        if ui.add_sized(Vec2::new(col_w, BTN_H), btn).on_hover_text(tip).clicked() {
                            apply_instant(app, secs, pesos * 100);
                        }
                    }
                });
                ui.add_space(6.0);
            }

            ui.add_space(2.0);
            ui.label(RichText::new("Custom Time / Amount").size(11.5).color(p.text_muted));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                if ui
                    .add_sized(
                        Vec2::new(col_w, BTN_H),
                        egui::DragValue::new(&mut app.quick_minutes).range(1..=1440).suffix(" min"),
                    )
                    .on_hover_text("Custom duration in minutes (syncs automatically with Peso amount)")
                    .changed()
                {
                    app.quick_pesos = pesos_for_minutes(app.quick_minutes, rate_s);
                }
                if ui
                    .add_sized(
                        Vec2::new(col_w, BTN_H),
                        egui::DragValue::new(&mut app.quick_pesos).range(1..=5000).prefix("₱"),
                    )
                    .on_hover_text("Custom amount in pesos (syncs automatically with minutes)")
                    .changed()
                {
                    app.quick_minutes = (prepaid_seconds_for_pesos(app.quick_pesos, rate_s) / 60).max(1);
                }
            });
            ui.add_space(6.0);
            let apply_label = if is_occupied {
                format!("{sign} Apply {} min (₱{})", app.quick_minutes, app.quick_pesos)
            } else {
                format!("Start Prepaid ({} min / ₱{})", app.quick_minutes, app.quick_pesos)
            };
            if ui
                .add_sized(
                    Vec2::new(inner_w, BTN_H),
                    egui::Button::new(
                        RichText::new(apply_label)
                            .strong()
                            .color(if app.time_add_mode { Color32::BLACK } else { Color32::WHITE }),
                    )
                    .fill(accent),
                )
                .on_hover_text("Immediately apply the custom duration/amount above without confirmation popup")
                .clicked()
            {
                apply_instant(app, app.quick_minutes * 60, app.quick_pesos * 100);
            }
        });

        // Promo Bundles card when idle in Add mode
        if !promos.is_empty() && st.session.is_none() && app.time_add_mode {
            ui.add_space(SECTION_GAP);
            section_card(p).show(ui, |ui| {
                ui.set_min_width(inner_w);
                ui.set_max_width(inner_w);
                ui.label(RichText::new("Promo Bundles").size(12.0).strong().color(p.text_muted));
                ui.add_space(6.0);
                for promo in promos.iter().filter(|x| x.is_active) {
                    let label = format!("{} — {} ({}m)", promo.name, format_pesos(promo.price_centavos), promo.seconds / 60);
                    if ui
                        .add_sized(Vec2::new(inner_w, BTN_H), egui::Button::new(label).fill(p.bg_panel))
                        .on_hover_text("Click to immediately start this fixed-price promo bundle")
                        .clicked()
                    {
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
                    ui.add_space(4.0);
                }
            });
        }
    }

    // 4. Session Actions Card
    if st.session.is_some() || state == StationState::PendingApproval || !app.inspector_prepaid {
        ui.add_space(SECTION_GAP);
        section_card(p).show(ui, |ui| {
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);
            ui.label(RichText::new("Session Actions").size(12.0).strong().color(p.text_muted));
            ui.add_space(6.0);

            if let Some(sess) = &st.session {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                    let p_label = if sess.paused { "▶ Resume" } else { "❚❚ Pause" };
                    if ui
                        .add_sized(Vec2::new(col_w, BTN_H), egui::Button::new(p_label).fill(p.bg_panel))
                        .on_hover_text("Freeze or resume the session timer and Client lock screen")
                        .clicked()
                    {
                        let _ = app.server.toggle_pause(&st.id);
                    }
                    if ui
                        .add_sized(Vec2::new(col_w, BTN_H), egui::Button::new("⇄ Transfer").fill(p.bg_panel))
                        .on_hover_text("Move this entire active session to another idle PC")
                        .clicked()
                    {
                        app.transfer_source_id = Some(st.id.clone());
                        app.show_transfer_modal = true;
                    }
                });
                if sess.mode == "prepaid" {
                    ui.add_space(6.0);
                    let max_p = sess.remaining_seconds() / sess.rate_seconds_per_peso.max(1);
                    ui.add_enabled_ui(max_p >= 1, |ui| {
                        if ui
                            .add_sized(
                                Vec2::new(inner_w, BTN_H),
                                egui::Button::new(
                                    RichText::new(format!(
                                        "⇄ Give Time (Rate-Synced • max ₱{max_p} / {}m)",
                                        (max_p * sess.rate_seconds_per_peso) / 60
                                    ))
                                    .strong()
                                    .size(12.0),
                                )
                                .fill(p.bg_panel)
                                .stroke(Stroke::new(1.0_f32, p.accent.linear_multiply(0.75))),
                            )
                            .on_hover_text("Share whole-peso increments of this Prepaid Guest's remaining time to another Idle or Prepaid PC")
                            .clicked()
                        {
                            app.share_source_id = Some(st.id.clone());
                            app.share_target_id = None;
                            app.share_pesos = 1;
                            app.share_lock_source = false;
                            app.show_share_time_modal = true;
                        }
                    });
                }
                ui.add_space(6.0);
                let stop_lbl = if sess.mode == "open_time" { "Stop & Checkout" } else { "End Session" };
                if ui
                    .add_sized(
                        Vec2::new(inner_w, BTN_H),
                        egui::Button::new(RichText::new(stop_lbl).strong().color(p.offline))
                            .fill(p.bg_panel)
                            .stroke(Stroke::new(1.0_f32, p.offline.linear_multiply(0.75))),
                    )
                    .on_hover_text("End this session, close customer apps, wipe clipboard, and lock the PC")
                    .clicked()
                {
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
                if ui
                    .add_sized(
                        Vec2::new(inner_w, BTN_H),
                        egui::Button::new(RichText::new("Approve Station").strong().color(Color32::WHITE))
                            .fill(p.accent),
                    )
                    .on_hover_text("Trust and approve this newly discovered Client PC")
                    .clicked()
                {
                    let _ = app.server.state.lock().db.set_terminal_approved(&st.id, true);
                    if let Some(rt) = app.server.state.lock().stations.get_mut(&st.id) {
                        rt.approved = true;
                    }
                }
            } else if !app.inspector_prepaid {
                let inc_m = open_time_included_minutes(rate_s, min_open);
                let start_open_lbl = if min_open > 0 {
                    format!("Start Open Time (Min ₱{min_open})")
                } else {
                    "Start Open Time".to_string()
                };
                let start_open_tip = if min_open > 0 {
                    format!("Start Open Time: starts at ₱{min_open} (covers first {inc_m} min), then climbs +₱1 per {}m after", rate_s / 60)
                } else {
                    "Start an Open Time session; customer pays upon stopping (rounded up per peso)".into()
                };
                if ui
                    .add_sized(
                        Vec2::new(inner_w, BTN_H),
                        egui::Button::new(RichText::new(start_open_lbl).strong().color(Color32::BLACK))
                            .fill(p.open_time),
                    )
                    .on_hover_text(start_open_tip)
                    .clicked()
                {
                    if let Err(e) = app.server.start_open_time(
                        &st.id,
                        active_tariff.as_ref().map(|t| t.id),
                        rate_s,
                        min_open,
                        "Guest",
                    ) {
                        app.toast_error = Some(e.to_string());
                    }
                }
            }
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn render_multi_select_inspector(
    app: &mut ServerConsoleApp,
    ui: &mut Ui,
    inner_w: f32,
    col_w: f32,
    selected: &[crate::billing::session_sm::StationRuntime],
    tariffs: &[crate::db::repo::TariffRecord],
    active_tariff: Option<&crate::db::repo::TariffRecord>,
    rate_s: i64,
    min_open: i64,
) {
    let p = app.theme.palette();
    let idle_count = selected.iter().filter(|s| s.state() == StationState::Idle).count();
    let active_prepaid_count = selected
        .iter()
        .filter(|s| {
            s.session
                .as_ref()
                .map(|x| x.mode == "prepaid" || x.mode == "member")
                .unwrap_or(false)
        })
        .count();

    section_card(p).show(ui, |ui| {
        ui.set_min_width(inner_w);
        ui.set_max_width(inner_w);
        ui.label(
            RichText::new(format!("{} Stations Selected", selected.len()))
                .size(16.0)
                .strong()
                .color(p.accent),
        );
        ui.add_space(4.0);
        let names: String = selected
            .iter()
            .take(6)
            .map(|s| s.display_name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let suffix = if selected.len() > 6 {
            format!(" +{} more", selected.len() - 6)
        } else {
            String::new()
        };
        ui.label(RichText::new(format!("{names}{suffix}")).size(11.5).color(p.text_muted));
        ui.label(
            RichText::new(format!("{idle_count} Idle  •  {active_prepaid_count} Active Prepaid/Member"))
                .size(11.5)
                .color(p.prepaid),
        );
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
            if ui
                .add_sized(Vec2::new(col_w, BTN_H), egui::Button::new("Bulk DNS"))
                .on_hover_text("Push DNS servers (DHCP or Primary/Secondary) to all selected connected PCs")
                .clicked()
            {
                app.show_bulk_dns_modal = true;
            }
            if ui
                .add_sized(Vec2::new(col_w, BTN_H), egui::Button::new("Clear Sel"))
                .on_hover_text("Return to single-station selection")
                .clicked()
            {
                app.selected_terminal_ids.clear();
                app.multi_select_mode = false;
                if let Some(first) = selected.first() {
                    app.selected_terminal_id = Some(first.id.clone());
                    app.selected_terminal_ids.insert(first.id.clone());
                }
            }
        });
    });

    ui.add_space(SECTION_GAP);

    // Tariff selector
    section_card(p).show(ui, |ui| {
        ui.set_min_width(inner_w);
        ui.set_max_width(inner_w);
        ui.label(RichText::new("Tariff for Bulk Start").size(12.0).strong().color(p.text_muted));
        ui.add_space(4.0);
        let current_label = active_tariff
            .map(|t| format!("{} ({})", t.name, format_rate_summary(t.seconds_per_peso)))
            .unwrap_or_else(|| "Standard Rate".into());
        egui::ComboBox::from_id_salt("multi_inspector_tariff")
            .selected_text(current_label)
            .width(inner_w)
            .show_ui(ui, |ui| {
                for t in tariffs {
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
    });

    ui.add_space(SECTION_GAP);

    // Bulk Quick Time (1-Click across ALL selected PCs!)
    section_card(p).show(ui, |ui| {
        ui.set_min_width(inner_w);
        ui.set_max_width(inner_w);
        ui.style_mut().wrap_mode = Some(TextWrapMode::Extend);

        let add_color = p.prepaid;
        let sub_color = p.offline;
        ui.label(
            RichText::new(format!("Bulk Quick Time ({} PCs)", selected.len()))
                .size(12.0)
                .strong()
                .color(p.text_muted),
        );
        ui.add_space(6.0);

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
            let add_btn = egui::Button::new(
                RichText::new("+ Add")
                    .strong()
                    .color(if app.time_add_mode { Color32::BLACK } else { add_color }),
            )
            .fill(if app.time_add_mode { add_color } else { p.bg_panel })
            .stroke(Stroke::new(1.0_f32, add_color));
            if ui.add_sized(Vec2::new(col_w, BTN_H), add_btn).clicked() {
                app.time_add_mode = true;
            }
            let sub_btn = egui::Button::new(
                RichText::new("− Subtract")
                    .strong()
                    .color(if !app.time_add_mode { Color32::WHITE } else { sub_color }),
            )
            .fill(if !app.time_add_mode { sub_color } else { p.bg_panel })
            .stroke(Stroke::new(1.0_f32, sub_color));
            if ui.add_sized(Vec2::new(col_w, BTN_H), sub_btn).clicked() {
                app.time_add_mode = false;
            }
        });

        ui.add_space(8.0);
        let accent = if app.time_add_mode { add_color } else { sub_color };
        let sign = if app.time_add_mode { "+" } else { "−" };

        let apply_bulk = |app: &mut ServerConsoleApp, secs: i64, centavos: i64| {
            if secs <= 0 {
                return;
            }
            let mut ok_count = 0usize;
            let mut skipped = 0usize;
            for st in selected {
                if let Some(ref sess) = st.session {
                    if sess.mode == "prepaid" || sess.mode == "member" {
                        let signed_s = if app.time_add_mode { secs } else { -secs };
                        let signed_c = if app.time_add_mode { centavos } else { -centavos };
                        if app.server.adjust_session_time(&st.id, signed_s, signed_c).is_ok() {
                            ok_count += 1;
                        } else {
                            skipped += 1;
                        }
                    } else {
                        skipped += 1;
                    }
                } else if app.time_add_mode && st.state() == StationState::Idle {
                    if app
                        .server
                        .start_prepaid(
                            &st.id,
                            centavos,
                            secs,
                            active_tariff.map(|t| t.id),
                            None,
                            rate_s,
                            "Guest",
                        )
                        .is_ok()
                    {
                        ok_count += 1;
                    } else {
                        skipped += 1;
                    }
                } else {
                    skipped += 1;
                }
            }
            app.toast_info = Some(if skipped > 0 {
                format!("Bulk {sign}{}m applied to {ok_count} PC(s) ({skipped} skipped).", secs / 60)
            } else {
                format!("Bulk {sign}{}m applied to all {ok_count} PC(s).", secs / 60)
            });
        };

        let presets: &[i64] = &[5, 10, 15, 20, 30, 50];
        for row in presets.chunks(2) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                for pesos in row {
                    let secs = prepaid_seconds_for_pesos(*pesos, rate_s);
                    let mins = secs / 60;
                    let text = format!("{sign}₱{pesos} / {mins}m");
                    let btn = egui::Button::new(RichText::new(text).strong().size(12.0).color(p.text_primary))
                        .fill(p.bg_panel)
                        .stroke(Stroke::new(1.0_f32, accent.linear_multiply(0.8)));
                    if ui
                        .add_sized(Vec2::new(col_w, BTN_H), btn)
                        .on_hover_text(format!("Apply {sign}{mins}m ({sign}₱{pesos}) to all selected Idle & Prepaid PCs"))
                        .clicked()
                    {
                        apply_bulk(app, secs, pesos * 100);
                    }
                }
            });
            ui.add_space(6.0);
        }

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
            if ui
                .add_sized(
                    Vec2::new(col_w, BTN_H),
                    egui::DragValue::new(&mut app.quick_minutes).range(1..=1440).suffix(" min"),
                )
                .changed()
            {
                app.quick_pesos = pesos_for_minutes(app.quick_minutes, rate_s);
            }
            if ui
                .add_sized(
                    Vec2::new(col_w, BTN_H),
                    egui::DragValue::new(&mut app.quick_pesos).range(1..=5000).prefix("₱"),
                )
                .changed()
            {
                app.quick_minutes = (prepaid_seconds_for_pesos(app.quick_pesos, rate_s) / 60).max(1);
            }
        });
        ui.add_space(6.0);
        if ui
            .add_sized(
                Vec2::new(inner_w, BTN_H),
                egui::Button::new(
                    RichText::new(format!(
                        "{sign} Apply {}m (₱{}) to {} PCs",
                        app.quick_minutes,
                        app.quick_pesos,
                        selected.len()
                    ))
                    .strong()
                    .color(if app.time_add_mode { Color32::BLACK } else { Color32::WHITE }),
                )
                .fill(accent),
            )
            .clicked()
        {
            apply_bulk(app, app.quick_minutes * 60, app.quick_pesos * 100);
        }

        if idle_count > 0 {
            ui.add_space(8.0);
            if ui
                .add_sized(
                    Vec2::new(inner_w, BTN_H),
                    egui::Button::new(
                        RichText::new(format!("Start Open Time on {idle_count} Idle PC(s)"))
                            .strong()
                            .color(Color32::BLACK),
                    )
                    .fill(p.open_time),
                )
                .on_hover_text("Start Open Time simultaneously on every selected Idle PC")
                .clicked()
            {
                let mut started = 0usize;
                for st in selected {
                    if st.state() == StationState::Idle
                        && app
                            .server
                            .start_open_time(&st.id, active_tariff.map(|t| t.id), rate_s, min_open, "Guest")
                            .is_ok()
                    {
                        started += 1;
                    }
                }
                app.toast_info = Some(format!("Started Open Time on {started} idle PC(s)."));
            }
        }
    });
}
