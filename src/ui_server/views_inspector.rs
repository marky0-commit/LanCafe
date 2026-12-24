use crate::billing::session_sm::StationState;
use crate::billing::{
    format_rate_summary, member_max_playable_seconds, open_time_included_minutes,
    pesos_for_minutes, prepaid_seconds_for_pesos,
};
use crate::config::{format_duration_hms, format_pesos, APP_VERSION};
use crate::ui_server::{ServerConsoleApp, ServerTab};
use egui::{Color32, RichText, Stroke, TextWrapMode, Ui, Vec2};

/// Dynamic vertical/typography metrics computed directly from `ui.available_height()`
/// so the Left Station Inspector automatically adapts to monitor resolution (`768p`–`4K`)
/// and Windows DPI scaling (`100%`–`150%`) — readable, comfortably sized buttons, zero dead void, zero scrolling!
#[derive(Clone, Copy)]
struct InspectorMetrics {
    btn_h: f32,
    cta_h: f32,
    card_pad: f32,
    section_gap: f32,
    row_gap: f32,
    font_btn: f32,
    font_title: f32,
    font_timer: f32,
    font_sub: f32,
}

impl InspectorMetrics {
    fn for_viewport(avail_h: f32, has_session: bool) -> Self {
        // Reserve exact non-button chrome (card borders/padding, titles, timer readout, tariff combo, gaps)
        // so BOTH Idle and Active inspectors fit 100% inside the viewport with ZERO bottom clipping & ZERO scroll!
        let chrome_h = if has_session { 270.0 } else { 188.0 };
        let rows = if has_session { 8.6_f32 } else { 8.5_f32 };
        let btn_h = ((avail_h - chrome_h) / rows).clamp(27.0, 42.0).floor();
        let cta_h = (btn_h + 2.0).clamp(29.0, 44.0);
        let card_pad = ((avail_h - 480.0) / 80.0 + 7.0).clamp(6.0, 12.0).floor();
        let section_gap = ((avail_h - 480.0) / 90.0 + 6.0).clamp(5.0, 11.0).floor();
        let row_gap = ((avail_h - 480.0) / 100.0 + 4.0).clamp(4.0, 8.0).floor();
        let font_btn = if btn_h >= 37.0 {
            13.5
        } else if btn_h >= 32.0 {
            12.8
        } else {
            12.0
        };
        let font_title = if btn_h >= 35.0 { 16.5 } else { 15.0 };
        let font_timer = if btn_h >= 35.0 { 20.0 } else { 17.5 };
        let font_sub = if btn_h >= 35.0 { 12.0 } else { 11.0 };
        Self {
            btn_h,
            cta_h,
            card_pad,
            section_gap,
            row_gap,
            font_btn,
            font_title,
            font_timer,
            font_sub,
        }
    }
}

fn section_card(p: crate::ui_server::theme::Palette, pad: f32) -> egui::Frame {
    egui::Frame::none()
        .fill(p.bg_card)
        .stroke(Stroke::new(p.border_width, p.border))
        .rounding(8.0)
        .inner_margin(pad)
}

pub fn render_left_inspector(app: &mut ServerConsoleApp, ui: &mut Ui) {
    let p = app.theme.palette();
    let avail_h = ui.available_height().max(420.0);
    let outer_w = ui.available_width().max(260.0);

    let tariffs = app.server.state.lock().db.list_tariffs().unwrap_or_default();
    let promos = app.server.state.lock().db.list_promos().unwrap_or_default();
    let active_tariff = tariffs
        .iter()
        .find(|t| Some(t.id) == app.selected_tariff_id)
        .or_else(|| tariffs.first())
        .cloned();
    let rate_s = active_tariff.as_ref().map(|t| t.seconds_per_peso).unwrap_or(360);
    let min_open = active_tariff.as_ref().map(|t| t.min_open_pesos).unwrap_or(5);

    let stations = app.server.list_stations_snapshot();

    // Multi-Select Bulk Control Mode (when 2+ PCs are selected!)
    if app.selected_terminal_ids.len() > 1 {
        let multi_stations: Vec<_> = stations
            .iter()
            .filter(|s| app.selected_terminal_ids.contains(&s.id))
            .cloned()
            .collect();
        if multi_stations.len() > 1 {
            let m = InspectorMetrics::for_viewport(avail_h, true);
            let inner_w = (outer_w - m.card_pad * 2.0).max(200.0);
            let col2_w = ((inner_w - 8.0) / 2.0).max(84.0);
            render_multi_select_inspector(
                app,
                ui,
                m,
                inner_w,
                col2_w,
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
        let m = InspectorMetrics::for_viewport(avail_h, false);
        let inner_w = (outer_w - m.card_pad * 2.0).max(200.0);
        section_card(p, m.card_pad).show(ui, |ui| {
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);
            ui.vertical_centered(|ui| {
                ui.add_space(32.0);
                ui.label(RichText::new("No station selected").color(p.text_primary).strong().size(15.5));
                ui.add_space(8.0);
                ui.label(
                    RichText::new(
                        "Click any PC card to manage time.\nDouble-click Idle to start Open Time,\nor double-click Active to end session.",
                    )
                    .size(12.0)
                    .color(p.text_muted),
                );
                ui.add_space(32.0);
            });
        });
        return;
    };

    let m = InspectorMetrics::for_viewport(avail_h, st.session.is_some());
    let inner_w = (outer_w - m.card_pad * 2.0).max(200.0);
    let col2_w = ((inner_w - 8.0) / 2.0).max(84.0);
    let col3_w = ((inner_w - 12.0) / 3.0).max(60.0);

    let state = st.state();
    let sc = p.status_color(state);

    // 1. Station Header Card (Adaptive height & crisp readability)
    section_card(p, m.card_pad).show(ui, |ui| {
        ui.set_min_width(inner_w);
        ui.set_max_width(inner_w);

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
            ui.label(RichText::new(&st.display_name).size(m.font_title).strong().color(p.text_primary));
            egui::Frame::none()
                .fill(sc.linear_multiply(0.16))
                .stroke(Stroke::new(1.0_f32, sc.linear_multiply(0.7)))
                .rounding(10.0)
                .inner_margin(egui::Margin::symmetric(8.0, 2.0))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(format!("{} {}", state.glyph(), state.label()))
                            .size(10.5)
                            .strong()
                            .color(sc),
                    );
                });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_sized(
                        Vec2::new(62.0, 24.0),
                        egui::Button::new(RichText::new("Rename").size(11.0)),
                    )
                    .on_hover_text("Rename this PC (updates Server label & syncs Windows Device Name)")
                    .clicked()
                {
                    app.rename_station_for_id = Some(st.id.clone());
                    app.rename_station_draft = st.display_name.clone();
                    app.show_rename_modal = true;
                }
            });
        });

        let ver_label = if st.client_version.is_empty() {
            "v?".to_string()
        } else {
            format!("v{}", st.client_version)
        };
        ui.label(
            RichText::new(format!("{}  •  {} MB  •  {ver_label}", st.last_ip, st.ram_mb))
                .size(m.font_sub)
                .color(p.text_muted),
        );

        if st.in_maintenance {
            ui.add_space(4.0);
            egui::Frame::none()
                .fill(p.maint.linear_multiply(0.16))
                .stroke(Stroke::new(1.0_f32, p.maint))
                .rounding(6.0)
                .inner_margin(egui::Margin::symmetric(8.0, 3.0))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new("▲ MAINTENANCE MODE (UNRESTRICTED)")
                            .size(10.5)
                            .strong()
                            .color(p.maint),
                    );
                });
        }

        if let Some(ref upd) = st.update_status {
            ui.add_space(3.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("Update: {upd}"))
                        .size(11.0)
                        .color(if st.update_failed { p.offline } else { p.open_time }),
                );
                if st.update_failed
                    && st.connected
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
        } else if st.connected && !st.client_version.is_empty() && st.client_version != APP_VERSION {
            ui.add_space(4.0);
            if ui
                .add_sized(
                    Vec2::new(inner_w, 26.0),
                    egui::Button::new(
                        RichText::new(format!("Update Available → v{APP_VERSION}"))
                            .size(11.5)
                            .strong()
                            .color(Color32::BLACK),
                    )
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

        if let Some(sess) = &st.session {
            ui.add_space(m.row_gap);
            ui.horizontal(|ui| {
                let timer_txt = if sess.mode == "open_time" {
                    format_duration_hms(sess.elapsed_seconds)
                } else {
                    format_duration_hms(sess.remaining_seconds())
                };
                ui.label(RichText::new(timer_txt).monospace().size(m.font_timer).strong().color(sc));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let due_suffix = if sess.mode == "open_time" && sess.min_open_pesos > 1 {
                        format!(" (Min ₱{})", sess.min_open_pesos)
                    } else {
                        String::new()
                    };
                    ui.label(
                        RichText::new(format!(
                            "{} • {}{due_suffix}",
                            sess.display_label,
                            format_pesos(sess.current_due_centavos())
                        ))
                        .size(m.font_sub)
                        .color(p.text_muted),
                    );
                });
            });
        }

        ui.add_space(m.row_gap);
        ui.add_enabled_ui(st.connected, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                let live_btn = egui::Button::new(RichText::new("Live Screen").strong().size(m.font_btn))
                    .stroke(Stroke::new(1.0_f32, if st.connected { p.accent.linear_multiply(0.85) } else { p.border }));
                if ui
                    .add_sized(Vec2::new(col2_w, m.btn_h), live_btn)
                    .on_hover_text(if st.connected {
                        "Open sharp 1280×720 live view (4–5 FPS) for this Client PC"
                    } else {
                        "Station must be connected to stream its screen"
                    })
                    .clicked()
                {
                    app.focus_live_station_id = Some(st.id.clone());
                }

                let net_btn = egui::Button::new(RichText::new("IP / DNS").strong().size(m.font_btn))
                    .stroke(Stroke::new(1.0_f32, p.border));
                if ui
                    .add_sized(Vec2::new(col2_w, m.btn_h), net_btn)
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

    ui.add_space(m.section_gap);

    // 2. Tariff & Session Mode Card
    section_card(p, m.card_pad).show(ui, |ui| {
        ui.set_min_width(inner_w);
        ui.set_max_width(inner_w);
        let current_label = active_tariff
            .as_ref()
            .map(|t| format!("{} ({})", t.name, format_rate_summary(t.seconds_per_peso)))
            .unwrap_or_else(|| "Standard Rate".into());
        egui::ComboBox::from_id_salt("inspector_tariff")
            .selected_text(RichText::new(current_label).size(m.font_sub))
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
            ui.add_space(m.row_gap);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                let pre_btn = egui::Button::new(
                    RichText::new("Prepaid")
                        .strong()
                        .size(m.font_btn)
                        .color(if app.inspector_mode == 0 { Color32::WHITE } else { p.text_primary }),
                )
                .fill(if app.inspector_mode == 0 { p.accent } else { p.bg_panel });
                if ui
                    .add_sized(Vec2::new(col3_w, m.btn_h), pre_btn)
                    .on_hover_text("Pay upfront; PC locks automatically when time reaches 00:00")
                    .clicked()
                {
                    app.inspector_mode = 0;
                }
                let open_btn = egui::Button::new(
                    RichText::new("Open Time")
                        .strong()
                        .size(m.font_btn)
                        .color(if app.inspector_mode == 1 { Color32::BLACK } else { p.text_primary }),
                )
                .fill(if app.inspector_mode == 1 { p.open_time } else { p.bg_panel });
                if ui
                    .add_sized(Vec2::new(col3_w, m.btn_h), open_btn)
                    .on_hover_text("Play first, pay after; starts at configured Open Time minimum")
                    .clicked()
                {
                    app.inspector_mode = 1;
                }
                let mem_btn = egui::Button::new(
                    RichText::new("Member")
                        .strong()
                        .size(m.font_btn)
                        .color(if app.inspector_mode == 2 { Color32::BLACK } else { p.text_primary }),
                )
                .fill(if app.inspector_mode == 2 { p.member } else { p.bg_panel });
                if ui
                    .add_sized(Vec2::new(col3_w, m.btn_h), mem_btn)
                    .on_hover_text("Log in a registered Member directly from the Server using their wallet balance")
                    .clicked()
                {
                    app.inspector_mode = 2;
                }
            });
        }
    });

    let is_occupied = st.session.is_some();
    let show_quick_grid = st
        .session
        .as_ref()
        .map(|s| s.mode == "prepaid" || s.mode == "member" || s.mode == "open_time")
        .unwrap_or(app.inspector_mode == 0);

    // 3. Direct Spacious 2×3 Quick Time Card (Dynamically scales with viewport height & DPI!)
    if show_quick_grid {
        ui.add_space(m.section_gap);
        section_card(p, m.card_pad).show(ui, |ui| {
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);
            ui.style_mut().wrap_mode = Some(TextWrapMode::Extend);

            let add_color = p.prepaid;
            let sub_color = p.offline;

            ui.horizontal(|ui| {
                ui.label(RichText::new("Quick Time (1-Click)").size(m.font_sub).strong().color(p.text_muted));
                if app.time_add_mode {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let comp_col = if app.free_comp_mode { p.open_time } else { p.text_muted };
                        ui.checkbox(&mut app.free_comp_mode, RichText::new("Free ₱0").size(m.font_sub).color(comp_col))
                            .on_hover_text("Comp / Bonus mode: adds time at ₱0 cash so Shift Z-Reading cash-in-drawer totals stay exact");
                    });
                }
            });
            ui.add_space(m.row_gap);

            // Segmented + Add / − Subtract
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                let add_btn = egui::Button::new(
                    RichText::new(if app.free_comp_mode && app.time_add_mode { "+ Add (Free)" } else { "+ Add" })
                        .strong()
                        .size(m.font_btn)
                        .color(if app.time_add_mode { Color32::BLACK } else { add_color }),
                )
                .fill(if app.time_add_mode {
                    if app.free_comp_mode { p.open_time } else { add_color }
                } else {
                    p.bg_panel
                })
                .stroke(Stroke::new(1.0_f32, if app.free_comp_mode && app.time_add_mode { p.open_time } else { add_color }));
                if ui
                    .add_sized(Vec2::new(col2_w, m.btn_h), add_btn)
                    .on_hover_text("Add mode: clicking any preset immediately adds time (or starts Prepaid if Idle)")
                    .clicked()
                {
                    app.time_add_mode = true;
                }

                let sub_btn = egui::Button::new(
                    RichText::new("− Subtract")
                        .strong()
                        .size(m.font_btn)
                        .color(if !app.time_add_mode { Color32::WHITE } else { sub_color }),
                )
                .fill(if !app.time_add_mode { sub_color } else { p.bg_panel })
                .stroke(Stroke::new(1.0_f32, sub_color));
                if ui
                    .add_sized(Vec2::new(col2_w, m.btn_h), sub_btn)
                    .on_hover_text("Subtract mode: clicking any preset deducts that time/amount (clamped at 0)")
                    .clicked()
                {
                    app.time_add_mode = false;
                }
            });

            ui.add_space(m.row_gap);
            let accent = if !app.time_add_mode {
                sub_color
            } else if app.free_comp_mode {
                p.open_time
            } else {
                add_color
            };
            let sign = if app.time_add_mode { "+" } else { "−" };

            let apply_instant = |app: &mut ServerConsoleApp, secs: i64, centavos: i64| {
                if secs <= 0 {
                    return;
                }
                let effective_c = if app.time_add_mode && app.free_comp_mode { 0 } else { centavos };
                if is_occupied {
                    let signed_s = if app.time_add_mode { secs } else { -secs };
                    let signed_c = if app.time_add_mode { effective_c } else { -centavos };
                    if let Err(e) = app.server.adjust_session_time(&st.id, signed_s, signed_c) {
                        app.toast_error = Some(e.to_string());
                    } else {
                        let comp_tag = if app.time_add_mode && app.free_comp_mode { " (Free Comp ₱0)" } else { "" };
                        app.toast_info = Some(format!(
                            "{}: {sign}{} min applied{comp_tag}",
                            st.display_name,
                            secs / 60
                        ));
                    }
                } else if app.time_add_mode {
                    let label = if app.free_comp_mode { "Guest (Comp)" } else { "Guest" };
                    if let Err(e) = app.server.start_prepaid(
                        &st.id,
                        effective_c,
                        secs,
                        active_tariff.as_ref().map(|t| t.id),
                        None,
                        rate_s,
                        label,
                    ) {
                        app.toast_error = Some(e.to_string());
                    }
                } else {
                    app.toast_error = Some("Switch to + Add mode to start a session on an idle PC.".into());
                }
            };

            // Spacious 2×3 Preset Grid (large, clear, easy to read at a glance!)
            let presets: &[i64] = &[5, 10, 15, 20, 30, 50];
            for row in presets.chunks(2) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                    for pesos in row {
                        let secs = prepaid_seconds_for_pesos(*pesos, rate_s);
                        let mins = secs / 60;
                        let text = if app.time_add_mode && app.free_comp_mode {
                            format!("+{mins}m  (Free ₱0)")
                        } else {
                            format!("{sign}₱{pesos}  /  {mins}m")
                        };
                        let btn = egui::Button::new(RichText::new(text).strong().size(m.font_btn).color(p.text_primary))
                            .fill(p.bg_panel)
                            .stroke(Stroke::new(1.0_f32, accent.linear_multiply(0.75)));
                        let tip = if is_occupied {
                            format!(
                                "Immediately {sign}{mins} min ({}) on {}",
                                if app.time_add_mode && app.free_comp_mode { "Free ₱0".into() } else { format!("{sign}₱{pesos}") },
                                st.display_name
                            )
                        } else {
                            format!(
                                "Start Prepaid ({mins} min / {}) immediately on {}",
                                if app.free_comp_mode { "Free ₱0".into() } else { format!("₱{pesos}") },
                                st.display_name
                            )
                        };
                        if ui.add_sized(Vec2::new(col2_w, m.btn_h), btn).on_hover_text(tip).clicked() {
                            apply_instant(app, secs, pesos * 100);
                        }
                    }
                });
                ui.add_space(m.row_gap);
            }

            // Single-Line Custom [min] [₱] [Apply / Start] row
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                let field_w = ((inner_w - 12.0) * 0.30).max(62.0);
                let apply_w = (inner_w - field_w * 2.0 - 12.0).max(78.0);
                if ui
                    .add_sized(
                        Vec2::new(field_w, m.btn_h),
                        egui::DragValue::new(&mut app.quick_minutes).range(1..=1440).suffix(" min"),
                    )
                    .on_hover_text("Custom minutes (auto-syncs with Peso amount)")
                    .changed()
                {
                    app.quick_pesos = pesos_for_minutes(app.quick_minutes, rate_s);
                }
                if ui
                    .add_sized(
                        Vec2::new(field_w, m.btn_h),
                        egui::DragValue::new(&mut app.quick_pesos).range(1..=5000).prefix("₱"),
                    )
                    .on_hover_text("Custom peso amount (auto-syncs with minutes)")
                    .changed()
                {
                    app.quick_minutes = (prepaid_seconds_for_pesos(app.quick_pesos, rate_s) / 60).max(1);
                }
                let apply_lbl = if is_occupied {
                    format!("{sign} Apply")
                } else {
                    "Start".into()
                };
                if ui
                    .add_sized(
                        Vec2::new(apply_w, m.btn_h),
                        egui::Button::new(
                            RichText::new(apply_lbl)
                                .strong()
                                .size(m.font_btn)
                                .color(if app.time_add_mode { Color32::BLACK } else { Color32::WHITE }),
                        )
                        .fill(accent),
                    )
                    .on_hover_text("Apply custom duration/amount immediately")
                    .clicked()
                {
                    apply_instant(app, app.quick_minutes * 60, app.quick_pesos * 100);
                }
            });

            // Clean 2-column Promo Bundles row when Idle in Add mode
            let active_promos: Vec<_> = promos.iter().filter(|x| x.is_active).collect();
            if !active_promos.is_empty() && st.session.is_none() && app.time_add_mode {
                ui.add_space(m.row_gap + 1.0);
                for pair in active_promos.chunks(2).take(2) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                        let pw = if pair.len() == 1 { inner_w } else { col2_w };
                        for promo in pair {
                            let lbl = format!("{} ({})", promo.name, format_pesos(promo.price_centavos));
                            if ui
                                .add_sized(
                                    Vec2::new(pw, (m.btn_h - 3.0).max(26.0)),
                                    egui::Button::new(RichText::new(lbl).size(m.font_sub)).fill(p.bg_panel),
                                )
                                .on_hover_text(format!("Start fixed-price promo bundle ({} min)", promo.seconds / 60))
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
                        }
                    });
                    ui.add_space(m.row_gap);
                }
            }
        });
    }

    // 4. Session Actions Card (Active Actions / Pending Approval / Open Time Start / Feature C Member Login)
    if st.session.is_some() || state == StationState::PendingApproval || app.inspector_mode != 0 {
        ui.add_space(m.section_gap);
        section_card(p, m.card_pad).show(ui, |ui| {
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);

            if let Some(sess) = &st.session {
                let is_prepaid = sess.mode == "prepaid";
                let max_p = if is_prepaid {
                    sess.remaining_seconds() / sess.rate_seconds_per_peso.max(1)
                } else {
                    0
                };
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(if is_prepaid { 6.0 } else { 8.0 }, 0.0);
                    let w = if is_prepaid { col3_w } else { col2_w };
                    let p_label = if sess.paused { "▶ Resume" } else { "❚❚ Pause" };
                    if ui
                        .add_sized(Vec2::new(w, m.btn_h), egui::Button::new(RichText::new(p_label).size(m.font_btn)).fill(p.bg_panel))
                        .on_hover_text("Freeze or resume session timer (Shortcut: Space)")
                        .clicked()
                    {
                        let _ = app.server.toggle_pause(&st.id);
                    }
                    if ui
                        .add_sized(Vec2::new(w, m.btn_h), egui::Button::new(RichText::new("⇄ Move").size(m.font_btn)).fill(p.bg_panel))
                        .on_hover_text("Transfer this entire active session to another idle PC")
                        .clicked()
                    {
                        app.transfer_source_id = Some(st.id.clone());
                        app.show_transfer_modal = true;
                    }
                    if is_prepaid {
                        ui.add_enabled_ui(max_p >= 1, |ui| {
                            if ui
                                .add_sized(
                                    Vec2::new(w, m.btn_h),
                                    egui::Button::new(RichText::new("⇄ Give").size(m.font_btn).strong())
                                        .fill(p.bg_panel)
                                        .stroke(Stroke::new(1.0_f32, p.accent.linear_multiply(0.75))),
                                )
                                .on_hover_text(format!(
                                    "Rate-synced partial Prepaid Give Time (max ₱{max_p} / {}m)",
                                    (max_p * sess.rate_seconds_per_peso) / 60
                                ))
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
                });
                ui.add_space(m.row_gap);
                let stop_lbl = if sess.mode == "open_time" { "Stop & Checkout" } else { "End Session" };
                if ui
                    .add_sized(
                        Vec2::new(inner_w, m.cta_h),
                        egui::Button::new(RichText::new(stop_lbl).strong().size(m.font_btn).color(p.offline))
                            .fill(p.bg_panel)
                            .stroke(Stroke::new(1.0_f32, p.offline.linear_multiply(0.8))),
                    )
                    .on_hover_text("End this session, close customer apps, wipe clipboard, and lock the PC (or double-click PC card)")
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
                        Vec2::new(inner_w, m.cta_h),
                        egui::Button::new(RichText::new("Approve Station").strong().size(m.font_btn).color(Color32::WHITE))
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
            } else if app.inspector_mode == 1 {
                let inc_m = open_time_included_minutes(rate_s, min_open);
                let start_open_lbl = if min_open > 0 {
                    format!("Start Open Time (Min ₱{min_open})")
                } else {
                    "Start Open Time".to_string()
                };
                let start_open_tip = if min_open > 0 {
                    format!("Starts at ₱{min_open} (covers first {inc_m}m), then +₱1 per {}m after", rate_s / 60)
                } else {
                    "Start an Open Time session; customer pays upon stopping".into()
                };
                if ui
                    .add_sized(
                        Vec2::new(inner_w, m.cta_h),
                        egui::Button::new(RichText::new(start_open_lbl).strong().size(m.font_btn).color(Color32::BLACK))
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
            } else if app.inspector_mode == 2 {
                // Feature C: Server-Side Member Login (no member password needed by cashier)
                let members: Vec<_> = app
                    .server
                    .state
                    .lock()
                    .db
                    .list_users(Some("member"))
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|u| u.is_active)
                    .collect();

                ui.label(
                    RichText::new("Member Login (Cashier Start)")
                        .size(m.font_sub)
                        .strong()
                        .color(p.text_muted),
                );
                ui.add_space(m.row_gap);

                if members.is_empty() {
                    ui.label(
                        RichText::new("No active Member accounts yet.")
                            .size(m.font_sub)
                            .color(p.text_muted),
                    );
                    ui.add_space(m.row_gap);
                    if ui
                        .add_sized(
                            Vec2::new(inner_w, m.btn_h),
                            egui::Button::new(RichText::new("Open Members Tab →").strong().size(m.font_btn)),
                        )
                        .clicked()
                    {
                        app.active_tab = ServerTab::Members;
                    }
                } else {
                    if app.selected_member_id.is_none()
                        || !members.iter().any(|u| Some(u.id) == app.selected_member_id)
                    {
                        app.selected_member_id = members.first().map(|u| u.id);
                    }
                    let sel_member = members
                        .iter()
                        .find(|u| Some(u.id) == app.selected_member_id)
                        .cloned();
                    let combo_lbl = sel_member
                        .as_ref()
                        .map(|u| format!("{}  —  {}", u.username, format_pesos(u.balance_centavos)))
                        .unwrap_or_else(|| "Select Member...".into());

                    egui::ComboBox::from_id_salt("inspector_member_picker")
                        .selected_text(RichText::new(combo_lbl).size(m.font_btn))
                        .width(inner_w)
                        .height(220.0)
                        .show_ui(ui, |ui| {
                            for u in &members {
                                let in_use_pc = stations
                                    .iter()
                                    .find(|s| s.session.as_ref().and_then(|x| x.user_id) == Some(u.id))
                                    .map(|s| format!(" [On {}]", s.display_name))
                                    .unwrap_or_default();
                                let play_m = member_max_playable_seconds(u.balance_centavos, rate_s) / 60;
                                let row_lbl = format!(
                                    "{} — {} ({play_m}m){in_use_pc}",
                                    u.username,
                                    format_pesos(u.balance_centavos)
                                );
                                if ui
                                    .selectable_label(Some(u.id) == app.selected_member_id, row_lbl)
                                    .clicked()
                                {
                                    app.selected_member_id = Some(u.id);
                                }
                            }
                        });

                    if let Some(u) = sel_member {
                        let play_s = member_max_playable_seconds(u.balance_centavos, rate_s);
                        let already_on = stations
                            .iter()
                            .find(|s| s.session.as_ref().and_then(|x| x.user_id) == Some(u.id))
                            .map(|s| s.display_name.clone());
                        ui.add_space(m.row_gap);
                        if let Some(ref pc_name) = already_on {
                            ui.label(
                                RichText::new(format!("Already active on {pc_name}"))
                                    .size(m.font_sub)
                                    .color(p.open_time),
                            );
                        } else if play_s < rate_s {
                            ui.label(
                                RichText::new(format!(
                                    "Wallet {} — top up at least ₱1 in Members tab",
                                    format_pesos(u.balance_centavos)
                                ))
                                .size(m.font_sub)
                                .color(p.offline),
                            );
                        } else {
                            ui.label(
                                RichText::new(format!(
                                    "Wallet: {}  •  Up to {} playable",
                                    format_pesos(u.balance_centavos),
                                    format_duration_hms(play_s)
                                ))
                                .size(m.font_sub)
                                .color(p.member),
                            );
                        }
                        ui.add_space(m.row_gap);
                        let can_start = already_on.is_none() && play_s >= rate_s;
                        ui.add_enabled_ui(can_start, |ui| {
                            if ui
                                .add_sized(
                                    Vec2::new(inner_w, m.cta_h),
                                    egui::Button::new(
                                        RichText::new(format!("▶ Start Member '{}'", u.username))
                                            .strong()
                                            .size(m.font_btn)
                                            .color(Color32::BLACK),
                                    )
                                    .fill(p.member),
                                )
                                .on_hover_text("Unlock this PC directly into the Member's session using their wallet balance")
                                .clicked()
                            {
                                match app.server.start_member_session_by_id(
                                    &st.id,
                                    u.id,
                                    active_tariff.as_ref().map(|t| t.id),
                                    rate_s,
                                    min_open,
                                ) {
                                    Ok(_) => {
                                        app.toast_info = Some(format!(
                                            "{}: Started Member '{}' ({}).",
                                            st.display_name,
                                            u.username,
                                            format_pesos(u.balance_centavos)
                                        ));
                                    }
                                    Err(e) => app.toast_error = Some(e.to_string()),
                                }
                            }
                        });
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
    m: InspectorMetrics,
    inner_w: f32,
    col2_w: f32,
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

    section_card(p, m.card_pad).show(ui, |ui| {
        ui.set_min_width(inner_w);
        ui.set_max_width(inner_w);
        ui.label(
            RichText::new(format!("{} Stations Selected", selected.len()))
                .size(m.font_title)
                .strong()
                .color(p.accent),
        );
        let names: String = selected
            .iter()
            .take(5)
            .map(|s| s.display_name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let suffix = if selected.len() > 5 {
            format!(" +{} more", selected.len() - 5)
        } else {
            String::new()
        };
        ui.label(RichText::new(format!("{names}{suffix}")).size(m.font_sub).color(p.text_muted));
        ui.label(
            RichText::new(format!("{idle_count} Idle  •  {active_prepaid_count} Active Prepaid/Member"))
                .size(m.font_sub)
                .color(p.prepaid),
        );
        ui.add_space(m.row_gap);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
            if ui
                .add_sized(Vec2::new(col2_w, m.btn_h), egui::Button::new(RichText::new("Bulk DNS").size(m.font_btn)))
                .on_hover_text("Push DNS servers (DHCP or Primary/Secondary) to all selected connected PCs")
                .clicked()
            {
                app.show_bulk_dns_modal = true;
            }
            if ui
                .add_sized(Vec2::new(col2_w, m.btn_h), egui::Button::new(RichText::new("Clear Sel").size(m.font_btn)))
                .on_hover_text("Return to single-station selection (Shortcut: Esc)")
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

    ui.add_space(m.section_gap);

    section_card(p, m.card_pad).show(ui, |ui| {
        ui.set_min_width(inner_w);
        ui.set_max_width(inner_w);
        let current_label = active_tariff
            .map(|t| format!("{} ({})", t.name, format_rate_summary(t.seconds_per_peso)))
            .unwrap_or_else(|| "Standard Rate".into());
        egui::ComboBox::from_id_salt("multi_inspector_tariff")
            .selected_text(RichText::new(current_label).size(m.font_sub))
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

    ui.add_space(m.section_gap);

    section_card(p, m.card_pad).show(ui, |ui| {
        ui.set_min_width(inner_w);
        ui.set_max_width(inner_w);
        ui.style_mut().wrap_mode = Some(TextWrapMode::Extend);

        let add_color = p.prepaid;
        let sub_color = p.offline;
        ui.label(
            RichText::new(format!("Bulk Quick Time ({} PCs)", selected.len()))
                .size(m.font_sub)
                .strong()
                .color(p.text_muted),
        );
        ui.add_space(m.row_gap);

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
            let add_btn = egui::Button::new(
                RichText::new("+ Add")
                    .strong()
                    .size(m.font_btn)
                    .color(if app.time_add_mode { Color32::BLACK } else { add_color }),
            )
            .fill(if app.time_add_mode { add_color } else { p.bg_panel })
            .stroke(Stroke::new(1.0_f32, add_color));
            if ui.add_sized(Vec2::new(col2_w, m.btn_h), add_btn).clicked() {
                app.time_add_mode = true;
            }
            let sub_btn = egui::Button::new(
                RichText::new("− Subtract")
                    .strong()
                    .size(m.font_btn)
                    .color(if !app.time_add_mode { Color32::WHITE } else { sub_color }),
            )
            .fill(if !app.time_add_mode { sub_color } else { p.bg_panel })
            .stroke(Stroke::new(1.0_f32, sub_color));
            if ui.add_sized(Vec2::new(col2_w, m.btn_h), sub_btn).clicked() {
                app.time_add_mode = false;
            }
        });

        ui.add_space(m.row_gap);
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
                    let text = format!("{sign}₱{pesos}  /  {mins}m");
                    let btn = egui::Button::new(RichText::new(text).strong().size(m.font_btn).color(p.text_primary))
                        .fill(p.bg_panel)
                        .stroke(Stroke::new(1.0_f32, accent.linear_multiply(0.75)));
                    if ui
                        .add_sized(Vec2::new(col2_w, m.btn_h), btn)
                        .on_hover_text(format!("Apply {sign}{mins}m ({sign}₱{pesos}) to all selected Idle & Prepaid PCs"))
                        .clicked()
                    {
                        apply_bulk(app, secs, pesos * 100);
                    }
                }
            });
            ui.add_space(m.row_gap);
        }

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
            let field_w = ((inner_w - 12.0) * 0.30).max(62.0);
            let apply_w = (inner_w - field_w * 2.0 - 12.0).max(78.0);
            if ui
                .add_sized(
                    Vec2::new(field_w, m.btn_h),
                    egui::DragValue::new(&mut app.quick_minutes).range(1..=1440).suffix(" min"),
                )
                .changed()
            {
                app.quick_pesos = pesos_for_minutes(app.quick_minutes, rate_s);
            }
            if ui
                .add_sized(
                    Vec2::new(field_w, m.btn_h),
                    egui::DragValue::new(&mut app.quick_pesos).range(1..=5000).prefix("₱"),
                )
                .changed()
            {
                app.quick_minutes = (prepaid_seconds_for_pesos(app.quick_pesos, rate_s) / 60).max(1);
            }
            if ui
                .add_sized(
                    Vec2::new(apply_w, m.btn_h),
                    egui::Button::new(
                        RichText::new(format!("{sign} Apply"))
                            .strong()
                            .size(m.font_btn)
                            .color(if app.time_add_mode { Color32::BLACK } else { Color32::WHITE }),
                    )
                    .fill(accent),
                )
                .clicked()
            {
                apply_bulk(app, app.quick_minutes * 60, app.quick_pesos * 100);
            }
        });

        if idle_count > 0 {
            ui.add_space(m.row_gap);
            if ui
                .add_sized(
                    Vec2::new(inner_w, m.cta_h),
                    egui::Button::new(
                        RichText::new(format!("Start Open Time on {idle_count} Idle PC(s)"))
                            .strong()
                            .size(m.font_btn)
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
