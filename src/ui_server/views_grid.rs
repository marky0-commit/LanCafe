use crate::billing::prepaid_seconds_for_pesos;
use crate::billing::session_sm::StationState;
use crate::config::{format_duration_hms, format_pesos, APP_VERSION};
use crate::net::protocol::PowerAction;
use crate::security::os_detect::os_tier_label;
use crate::ui_server::{ServerConsoleApp, StationViewMode};
use egui::{Color32, RichText, ScrollArea, Stroke, TextWrapMode, Ui, Vec2};

const TOOLBAR_H: f32 = 32.0;

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn draw_toolbar_divider(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(9.0, TOOLBAR_H), egui::Sense::hover());
    let x = rect.center().x;
    ui.painter().line_segment(
        [egui::pos2(x, rect.min.y + 6.0), egui::pos2(x, rect.max.y - 6.0)],
        Stroke::new(1.0_f32, color),
    );
}

pub fn render_stations_workspace(app: &mut ServerConsoleApp, ui: &mut Ui) {
    let p = app.theme.palette();

    // Visible Maintenance Mode alert banner when any Client is currently unrestricted
    let maint_ids: Vec<String> = app
        .server
        .list_stations_snapshot()
        .into_iter()
        .filter(|s| s.in_maintenance && s.connected)
        .map(|s| s.id)
        .collect();
    if !maint_ids.is_empty() {
        egui::Frame::none()
            .fill(p.maint.linear_multiply(0.18))
            .stroke(Stroke::new(1.5_f32, p.maint))
            .rounding(8.0)
            .inner_margin(10.0)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "▲ {} station(s) in MAINTENANCE MODE (UNRESTRICTED — OS restrictions & hidden drives lifted)",
                            maint_ids.len()
                        ))
                        .strong()
                        .color(p.maint),
                    );
                    if ui
                        .button("Re-Lock All")
                        .on_hover_text("Turn Maintenance Mode OFF and immediately re-apply lockdown policies on these PCs")
                        .clicked()
                    {
                        for id in &maint_ids {
                            app.server.set_maintenance(id, false);
                        }
                    }
                });
            });
        ui.add_space(8.0);
    }

    // Brownout recovery banner
    let recovered_count = app.server.state.lock().recovered_banner_count;
    if recovered_count > 0 {
        egui::Frame::none()
            .fill(p.paused.linear_multiply(0.18))
            .stroke(Stroke::new(1.5_f32, p.paused))
            .rounding(8.0)
            .inner_margin(10.0)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "Recovered {recovered_count} paused session(s) from previous shutdown/brownout."
                        ))
                        .strong(),
                    );
                    if ui
                        .button("Resume All")
                        .on_hover_text("Resume all recovered sessions at their exact preserved timers")
                        .clicked()
                    {
                        app.server.resume_all_recovered();
                    }
                    if ui
                        .button("Dismiss")
                        .on_hover_text("Hide this banner without resuming paused sessions")
                        .clicked()
                    {
                        app.server.state.lock().recovered_banner_count = 0;
                    }
                });
            });
        ui.add_space(8.0);
    }

    // Structured 32px Action Toolbar with clearly separated groups & vertical dividers
    egui::Frame::none()
        .fill(p.bg_panel)
        .stroke(Stroke::new(1.0_f32, p.border))
        .rounding(8.0)
        .inner_margin(egui::Margin::symmetric(10.0, 6.0))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                ui.style_mut().wrap_mode = Some(TextWrapMode::Extend);

                // Group 1: Selected Station Actions (always rendered at consistent positions)
                let sel_opt = app.selected_terminal_id.clone();
                ui.add_enabled_ui(sel_opt.is_some(), |ui| {
                    if ui
                        .add(egui::Button::new("Maint").min_size(Vec2::new(0.0, TOOLBAR_H)))
                        .on_hover_text("Toggle Admin Maintenance Mode (unlocks PC & restores drives temporarily)")
                        .clicked()
                    {
                        if let Some(sel_id) = &sel_opt {
                            let cur = app
                                .server
                                .state
                                .lock()
                                .stations
                                .get(sel_id)
                                .map(|r| r.in_maintenance)
                                .unwrap_or(false);
                            app.server.set_maintenance(sel_id, !cur);
                        }
                    }
                    if ui
                        .add(egui::Button::new("Clean Apps").min_size(Vec2::new(0.0, TOOLBAR_H)))
                        .on_hover_text("Force-close open customer apps & games and wipe clipboard on this PC")
                        .clicked()
                    {
                        if let Some(sel_id) = &sel_opt {
                            app.server.send_power_cmd(sel_id, PowerAction::CloseAllApps);
                        }
                    }
                    if ui
                        .add(egui::Button::new("WoL").min_size(Vec2::new(0.0, TOOLBAR_H)))
                        .on_hover_text("Send Wake-on-LAN magic packet to power on this PC")
                        .clicked()
                    {
                        if let Some(sel_id) = &sel_opt {
                            if let Err(e) = app.server.wake_station(sel_id) {
                                app.toast_error = Some(e.to_string());
                            }
                        }
                    }
                    if ui
                        .add(egui::Button::new("Reboot").min_size(Vec2::new(0.0, TOOLBAR_H)))
                        .on_hover_text("Remotely reboot the selected Client PC")
                        .clicked()
                    {
                        if let Some(sel_id) = &sel_opt {
                            app.server.send_power_cmd(sel_id, PowerAction::Reboot);
                        }
                    }
                    if ui
                        .add(egui::Button::new("Shutdown").min_size(Vec2::new(0.0, TOOLBAR_H)))
                        .on_hover_text("Remotely shut down the selected Client PC")
                        .clicked()
                    {
                        if let Some(sel_id) = &sel_opt {
                            app.server.send_power_cmd(sel_id, PowerAction::Shutdown);
                        }
                    }
                });

                draw_toolbar_divider(ui, p.border);

                // Group 2: Multi-Select & Bulk Power Actions
                let ms_active = app.multi_select_mode;
                let ms_btn = egui::Button::new(
                    RichText::new(if app.selected_terminal_ids.len() > 1 {
                        format!("Multi ({})", app.selected_terminal_ids.len())
                    } else {
                        "Multi".into()
                    })
                    .strong()
                    .color(if ms_active || app.selected_terminal_ids.len() > 1 {
                        Color32::WHITE
                    } else {
                        p.text_primary
                    }),
                )
                .fill(if ms_active || app.selected_terminal_ids.len() > 1 {
                    p.accent
                } else {
                    p.bg_card
                })
                .min_size(Vec2::new(0.0, TOOLBAR_H));
                if ui
                    .add(ms_btn)
                    .on_hover_text("Toggle Multi-Select mode (or hold Ctrl+Click on PC cards/rows) to add time or set DNS on multiple PCs at once")
                    .clicked()
                {
                    app.multi_select_mode = !app.multi_select_mode;
                    if !app.multi_select_mode && app.selected_terminal_ids.len() > 1 {
                        let keep = app.selected_terminal_id.clone();
                        app.selected_terminal_ids.clear();
                        if let Some(k) = keep {
                            app.selected_terminal_ids.insert(k);
                        }
                    }
                }
                if ui
                    .add(egui::Button::new("Sel Idle").min_size(Vec2::new(0.0, TOOLBAR_H)))
                    .on_hover_text("Select all connected Idle PCs for bulk time add or bulk Open Time")
                    .clicked()
                {
                    app.selected_terminal_ids.clear();
                    for s in app.server.list_stations_snapshot() {
                        if s.state() == StationState::Idle {
                            app.selected_terminal_ids.insert(s.id.clone());
                            if app.selected_terminal_id.is_none() {
                                app.selected_terminal_id = Some(s.id);
                            }
                        }
                    }
                    if app.selected_terminal_ids.len() > 1 {
                        app.multi_select_mode = true;
                    }
                }
                if app.selected_terminal_ids.len() > 1 {
                    if ui
                        .add(egui::Button::new("Clear").min_size(Vec2::new(0.0, TOOLBAR_H)))
                        .on_hover_text("Clear multi-PC selection")
                        .clicked()
                    {
                        app.selected_terminal_ids.clear();
                        app.multi_select_mode = false;
                        if let Some(sel) = app.selected_terminal_id.clone() {
                            app.selected_terminal_ids.insert(sel);
                        }
                    }
                    if ui
                        .add(egui::Button::new("Bulk DNS").min_size(Vec2::new(0.0, TOOLBAR_H)))
                        .on_hover_text("Apply DNS servers (DHCP or Custom) to all selected connected PCs")
                        .clicked()
                    {
                        app.show_bulk_dns_modal = true;
                    }
                }
                if ui
                    .add(egui::Button::new("Shutdown All Idle").min_size(Vec2::new(0.0, TOOLBAR_H)))
                    .on_hover_text("Shut down every currently idle PC (active customers are never interrupted)")
                    .clicked()
                {
                    let n = app.server.bulk_shutdown_idle();
                    app.toast_info = Some(format!("Sent shutdown to {n} idle station(s)."));
                }

                draw_toolbar_divider(ui, p.border);

                // Group 3: Segmented View Switcher (Cards | Table | Live Screens)
                for (mode, label, tip) in [
                    (StationViewMode::Cards, "Cards", "Balanced station card grid"),
                    (StationViewMode::Table, "Table", "Compact sortable data table"),
                    (
                        StationViewMode::LiveScreens,
                        "Live Screens",
                        "On-demand live thumbnail grid (~480×270 @ 1.5 FPS). Stops automatically when you leave this view.",
                    ),
                ] {
                    let active = app.view_mode == mode;
                    let btn = egui::Button::new(
                        RichText::new(label)
                            .strong()
                            .color(if active { Color32::WHITE } else { p.text_primary }),
                    )
                    .fill(if active { p.accent } else { p.bg_card })
                    .stroke(Stroke::new(1.0_f32, if active { p.accent } else { p.border }))
                    .min_size(Vec2::new(0.0, TOOLBAR_H));
                    if ui.add(btn).on_hover_text(tip).clicked() {
                        app.view_mode = mode;
                    }
                }

                draw_toolbar_divider(ui, p.border);

                // Group 4: Status Filter & Search
                let prev_spacing = ui.spacing().interact_size.y;
                ui.spacing_mut().interact_size.y = TOOLBAR_H;
                egui::ComboBox::from_id_salt("station_filter")
                    .selected_text(&app.station_filter)
                    .width(96.0)
                    .show_ui(ui, |ui| {
                        for f in ["All", "Idle", "Active", "Paused", "Offline"] {
                            ui.selectable_value(&mut app.station_filter, f.to_string(), f);
                        }
                    });
                ui.spacing_mut().interact_size.y = prev_spacing;

                ui.add_sized(
                    Vec2::new(156.0, TOOLBAR_H),
                    egui::TextEdit::singleline(&mut app.search_query)
                        .hint_text("Search PC...")
                        .vertical_align(egui::Align::Center),
                )
                .on_hover_text("Filter stations by name, IP address, or active user");
            });
        });

    ui.add_space(10.0);

    let stations: Vec<_> = app
        .server
        .list_stations_snapshot()
        .into_iter()
        .filter(|s| {
            if !app.search_query.trim().is_empty() {
                let q = app.search_query.to_ascii_lowercase();
                if !s.display_name.to_ascii_lowercase().contains(&q)
                    && !s.last_ip.contains(&q)
                    && !s
                        .session
                        .as_ref()
                        .map(|x| x.display_label.to_ascii_lowercase().contains(&q))
                        .unwrap_or(false)
                {
                    return false;
                }
            }
            match app.station_filter.as_str() {
                "Idle" => s.state() == StationState::Idle,
                "Active" => s.state().is_active(),
                "Paused" => s.state() == StationState::Paused,
                "Offline" => s.state() == StationState::Offline,
                _ => true,
            }
        })
        .collect();

    if stations.is_empty() {
        ui.vertical_centered(|ui| {
            ui.add_space(64.0);
            ui.label(RichText::new("Waiting for Client PCs...").size(19.0).strong().color(p.text_muted));
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!(
                    "UDP discovery active on port {}  •  Encrypted TCP on port {}",
                    app.server.udp_port, app.server.tcp_port
                ))
                .color(p.text_muted),
            );
            ui.add_space(8.0);
            ui.label(
                RichText::new("Install LanCafe in Client mode on any PC in this LAN to auto-pair.")
                    .size(12.5)
                    .color(p.text_muted),
            );
        });
        return;
    }

    match app.view_mode {
        StationViewMode::Table => render_table_view(app, ui, &stations),
        StationViewMode::Cards => render_cards_view(app, ui, &stations),
        StationViewMode::LiveScreens => render_live_screens_view(app, ui, &stations),
    }
}

fn render_table_view(
    app: &mut ServerConsoleApp,
    ui: &mut Ui,
    stations: &[crate::billing::session_sm::StationRuntime],
) {
    let p = app.theme.palette();
    egui::Frame::none()
        .fill(p.bg_card)
        .stroke(Stroke::new(p.border_width, p.border))
        .rounding(8.0)
        .inner_margin(12.0)
        .show(ui, |ui| {
            ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                egui::Grid::new("stations_tbl")
                    .striped(true)
                    .min_col_width(72.0)
                    .spacing([18.0, 10.0])
                    .show(ui, |ui| {
                        for h in ["Station", "Status", "Version", "User / Label", "Timer", "Charge", "IP / OS", "RAM", "Live"] {
                            ui.label(RichText::new(h).strong().color(p.text_muted));
                        }
                        ui.end_row();
                        for st in stations {
                            let sstate = st.state();
                            let sc = p.status_color(sstate);
                            let sel = app.selected_terminal_id.as_deref() == Some(st.id.as_str())
                                || app.selected_terminal_ids.contains(&st.id);
                            let lbl = if app.selected_terminal_ids.contains(&st.id)
                                && app.selected_terminal_ids.len() > 1
                            {
                                format!("✓ {}", st.display_name)
                            } else {
                                st.display_name.clone()
                            };
                            let row_resp = ui
                                .selectable_label(sel, lbl)
                                .on_hover_text(if sstate == StationState::Idle {
                                    "Click to select • Ctrl+Click multi-select • Double-click Idle PC to start Open Time"
                                } else if st.session.is_some() {
                                    "Click to select • Ctrl+Click multi-select • Double-click active PC to End Session / Checkout"
                                } else {
                                    "Click to select • Ctrl+Click to multi-select"
                                });
                            if row_resp.double_clicked() {
                                handle_station_double_click(app, st);
                            } else if row_resp.clicked() {
                                let ctrl = ui.input(|i| i.modifiers.ctrl || i.modifiers.command);
                                handle_station_select_click(app, &st.id, ctrl);
                            }
                            row_resp.context_menu(|ui| {
                                render_station_context_menu(app, ui, st);
                            });
                            ui.colored_label(sc, format!("{} {}", sstate.glyph(), sstate.label()));
                            if let Some(ref upd) = st.update_status {
                                if st.update_failed {
                                    ui.horizontal(|ui| {
                                        ui.colored_label(p.offline, upd);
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
                                    ui.colored_label(p.open_time, upd);
                                }
                            } else if !st.client_version.is_empty() {
                                let outdated = st.connected && st.client_version != APP_VERSION;
                                if outdated {
                                    ui.horizontal(|ui| {
                                        ui.colored_label(p.open_time, format!("v{} • Update", st.client_version));
                                        if ui.small_button("Push").on_hover_text("Push bundled LanCafeClient.exe to this Client").clicked() {
                                            if let Some(exe) = crate::config::default_client_update_exe() {
                                                let _ = app.server.push_update_binary(&exe, Some(st.id.clone()));
                                            } else {
                                                app.toast_error = Some("Bundled updates\\LanCafeClient.exe not found.".into());
                                            }
                                        }
                                    });
                                } else {
                                    ui.colored_label(p.prepaid, format!("v{}", st.client_version));
                                }
                            } else {
                                ui.label("—");
                            }
                            ui.label(st.session.as_ref().map(|x| x.display_label.as_str()).unwrap_or("-"));
                            let t_txt = st
                                .session
                                .as_ref()
                                .map(|x| {
                                    if x.mode == "open_time" {
                                        format_duration_hms(x.elapsed_seconds)
                                    } else {
                                        format_duration_hms(x.remaining_seconds())
                                    }
                                })
                                .unwrap_or_else(|| "--:--:--".into());
                            ui.label(RichText::new(t_txt).monospace());
                            let due = st
                                .session
                                .as_ref()
                                .map(|x| format_pesos(x.current_due_centavos()))
                                .unwrap_or_else(|| "—".into());
                            ui.label(due);
                            ui.label(format!("{} ({})", st.last_ip, os_tier_label(st.os_build)));
                            ui.label(format!("{} MB", st.ram_mb));
                            ui.add_enabled_ui(st.connected, |ui| {
                                if ui
                                    .button("Live")
                                    .on_hover_text("Open 720p Live Screen View (4–5 FPS)")
                                    .clicked()
                                {
                                    app.focus_live_station_id = Some(st.id.clone());
                                }
                            });
                            ui.end_row();
                        }
                    });
            });
        });
}

fn render_cards_view(
    app: &mut ServerConsoleApp,
    ui: &mut Ui,
    stations: &[crate::billing::session_sm::StationRuntime],
) {
    let p = app.theme.palette();
    let pointer_pos = ui.ctx().pointer_hover_pos();
    let pointer_released = ui.ctx().input(|i| i.pointer.any_released());
    let mut drop_pair: Option<(String, String)> = None;

    ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        let gap = 12.0;
        let avail = ui.available_width().max(220.0);
        let cols = (((avail + gap) / (236.0 + gap)).floor() as usize).max(1);
        let card_w = ((avail - gap * (cols.saturating_sub(1) as f32)) / cols as f32).floor().max(216.0);
        let card_h = 144.0;

        egui::Grid::new("stations_cards").spacing([gap, gap]).show(ui, |ui| {
            for (idx, st) in stations.iter().enumerate() {
                let sstate = st.state();
                let sc = p.status_color(sstate);
                let is_multi_sel = app.selected_terminal_ids.contains(&st.id);
                let is_sel = app.selected_terminal_id.as_deref() == Some(st.id.as_str()) || is_multi_sel;

                // Feature A: Low-Time Visual Highlight (≤ 5m amber, ≤ 1m bright red) for Prepaid/Member
                let low_time_col: Option<(Color32, &'static str)> = st.session.as_ref().and_then(|sess| {
                    if (sess.mode == "prepaid" || sess.mode == "member") && !sess.paused {
                        let rem = sess.remaining_seconds();
                        if rem <= 60 {
                            Some((p.offline, "< 1m"))
                        } else if rem <= 300 {
                            Some((p.open_time, "LOW"))
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                });

                let (rect, resp) =
                    ui.allocate_exact_size(Vec2::new(card_w, card_h), egui::Sense::click_and_drag());
                let live_rect = egui::Rect::from_min_size(
                    egui::pos2(rect.max.x - 64.0, rect.max.y - 31.0),
                    Vec2::new(52.0, 22.0),
                );
                let live_resp = ui
                    .interact(
                        live_rect,
                        ui.id().with(("card_live_btn", &st.id)),
                        egui::Sense::click(),
                    )
                    .on_hover_text(if st.connected {
                        "Open sharp 1280×720 Live Screen View (4–5 FPS)"
                    } else {
                        "Station is offline"
                    });

                // Drag-and-Drop initiation: only active/paused connected stations can be dragged
                if resp.drag_started() && st.session.is_some() && st.connected && !live_resp.hovered() {
                    app.drag_source_terminal_id = Some(st.id.clone());
                }

                let active_drag_src = app.drag_source_terminal_id.clone();
                let is_drag_src = active_drag_src.as_deref() == Some(st.id.as_str());
                let is_valid_drop_target = active_drag_src.is_some()
                    && !is_drag_src
                    && st.connected
                    && st.approved
                    && !st.in_maintenance;
                let is_drop_hovered = is_valid_drop_target
                    && pointer_pos.map(|pos| rect.contains(pos)).unwrap_or(false);

                if is_drop_hovered && pointer_released {
                    if let Some(ref src_id) = active_drag_src {
                        drop_pair = Some((src_id.clone(), st.id.clone()));
                    }
                }

                let painter = ui.painter().with_clip_rect(rect);
                let drop_accent = if st.session.is_none() { p.prepaid } else { p.accent };
                let card_bg = if is_drop_hovered {
                    drop_accent.linear_multiply(0.16)
                } else if let Some((lcol, _)) = low_time_col {
                    Color32::from_rgb(
                        ((p.bg_card.r() as f32 * 0.88) + (lcol.r() as f32 * 0.12)) as u8,
                        ((p.bg_card.g() as f32 * 0.88) + (lcol.g() as f32 * 0.12)) as u8,
                        ((p.bg_card.b() as f32 * 0.88) + (lcol.b() as f32 * 0.12)) as u8,
                    )
                } else if resp.hovered() && !is_sel {
                    p.bg_card.linear_multiply(1.12)
                } else {
                    p.bg_card
                };
                let (border_w, border_col) = if is_drop_hovered {
                    (2.5_f32, drop_accent)
                } else if is_drag_src {
                    (2.0_f32, p.accent.linear_multiply(0.85))
                } else if is_sel {
                    (1.75_f32, p.accent)
                } else if let Some((lcol, _)) = low_time_col {
                    (1.75_f32, lcol)
                } else if resp.hovered() {
                    (p.border_width, p.border.linear_multiply(1.45))
                } else {
                    (p.border_width, p.border)
                };
                painter.rect_filled(rect, 10.0, card_bg);
                painter.rect_stroke(rect, 10.0, Stroke::new(border_w, border_col));

                // Header row: Name (left) + Status Badge Pill, optional LOW pill & MSG pill (right)
                let badge_txt = format!("{} {}", sstate.glyph(), sstate.label());
                let badge_w = (badge_txt.chars().count() as f32 * 6.4 + 14.0).clamp(54.0, 92.0);
                let badge_rect = egui::Rect::from_min_size(
                    egui::pos2(rect.max.x - 12.0 - badge_w, rect.min.y + 12.0),
                    Vec2::new(badge_w, 20.0),
                );
                painter.rect_filled(badge_rect, 10.0, sc.linear_multiply(0.16));
                painter.rect_stroke(badge_rect, 10.0, Stroke::new(1.0_f32, sc.linear_multiply(0.65)));
                painter.text(
                    badge_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    badge_txt,
                    egui::FontId::proportional(10.0),
                    sc,
                );

                let mut name_right = badge_rect.min.x - 6.0;
                if let Some((lcol, ltxt)) = low_time_col {
                    let lw = 38.0;
                    let lrect = egui::Rect::from_min_size(
                        egui::pos2(name_right - lw, rect.min.y + 13.0),
                        Vec2::new(lw, 20.0),
                    );
                    painter.rect_filled(lrect, 10.0, lcol.linear_multiply(0.24));
                    painter.rect_stroke(lrect, 10.0, Stroke::new(1.0_f32, lcol));
                    painter.text(
                        lrect.center(),
                        egui::Align2::CENTER_CENTER,
                        ltxt,
                        egui::FontId::proportional(9.5),
                        lcol,
                    );
                    name_right = lrect.min.x - 6.0;
                }
                if st.hardware_tamper_alert.is_some() {
                    let hw_w = 34.0;
                    let hw_rect = egui::Rect::from_min_size(
                        egui::pos2(name_right - hw_w, rect.min.y + 13.0),
                        Vec2::new(hw_w, 20.0),
                    );
                    painter.rect_filled(hw_rect, 10.0, p.offline.linear_multiply(0.28));
                    painter.rect_stroke(hw_rect, 10.0, Stroke::new(1.0_f32, p.offline));
                    painter.text(
                        hw_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "HW!",
                        egui::FontId::proportional(9.5),
                        p.offline,
                    );
                    name_right = hw_rect.min.x - 6.0;
                }
                if st.unread_chat > 0 {
                    let msg_txt = format!("MSG {}", st.unread_chat);
                    let msg_w = (msg_txt.len() as f32 * 6.0 + 10.0).clamp(38.0, 58.0);
                    let msg_rect = egui::Rect::from_min_size(
                        egui::pos2(name_right - msg_w, rect.min.y + 13.0),
                        Vec2::new(msg_w, 20.0),
                    );
                    painter.rect_filled(msg_rect, 10.0, p.open_time.linear_multiply(0.22));
                    painter.rect_stroke(msg_rect, 10.0, Stroke::new(1.0_f32, p.open_time.linear_multiply(0.8)));
                    painter.text(
                        msg_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        msg_txt,
                        egui::FontId::proportional(9.5),
                        p.open_time,
                    );
                    name_right = msg_rect.min.x - 6.0;
                }

                let is_outdated = st.connected && !st.client_version.is_empty() && st.client_version != APP_VERSION;
                if is_outdated || st.update_status.is_some() {
                    let upd_txt = if let Some(ref u) = st.update_status {
                        truncate_chars(u, 12)
                    } else {
                        "UPD".into()
                    };
                    let upd_col = if st.update_failed { p.offline } else { p.open_time };
                    let upd_w = (upd_txt.len() as f32 * 6.0 + 10.0).clamp(36.0, 84.0);
                    let upd_rect = egui::Rect::from_min_size(
                        egui::pos2(name_right - upd_w, rect.min.y + 13.0),
                        Vec2::new(upd_w, 20.0),
                    );
                    painter.rect_filled(upd_rect, 10.0, upd_col.linear_multiply(0.22));
                    painter.rect_stroke(upd_rect, 10.0, Stroke::new(1.0_f32, upd_col.linear_multiply(0.8)));
                    painter.text(
                        upd_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        upd_txt,
                        egui::FontId::proportional(9.5),
                        upd_col,
                    );
                    name_right = upd_rect.min.x - 6.0;
                }

                let name_max_chars = ((name_right - (rect.min.x + 12.0)) / 8.0).floor().max(6.0) as usize;
                let title_disp = if is_multi_sel && app.selected_terminal_ids.len() > 1 {
                    format!("✓ {}", st.display_name)
                } else {
                    st.display_name.clone()
                };
                painter.text(
                    egui::pos2(rect.min.x + 12.0, rect.min.y + 14.0),
                    egui::Align2::LEFT_TOP,
                    truncate_chars(&title_disp, name_max_chars),
                    egui::FontId::proportional(14.5),
                    if is_multi_sel && app.selected_terminal_ids.len() > 1 {
                        p.accent
                    } else {
                        p.text_primary
                    },
                );

                // Prominent centered timer / status readout
                if let Some(sess) = &st.session {
                    let t_txt = if sess.mode == "open_time" {
                        format_duration_hms(sess.elapsed_seconds)
                    } else {
                        format_duration_hms(sess.remaining_seconds())
                    };
                    let timer_col = low_time_col.map(|(c, _)| c).unwrap_or(p.text_primary);
                    painter.text(
                        egui::pos2(rect.center().x, rect.min.y + 62.0),
                        egui::Align2::CENTER_CENTER,
                        t_txt,
                        egui::FontId::monospace(22.0),
                        timer_col,
                    );

                    // Sleek 4px progress bar for Prepaid / Member
                    if (sess.mode == "prepaid" || sess.mode == "member") && sess.allocated_seconds > 0 {
                        let frac = (sess.remaining_seconds() as f32 / sess.allocated_seconds as f32).clamp(0.0, 1.0);
                        let track = egui::Rect::from_min_max(
                            egui::pos2(rect.min.x + 14.0, rect.min.y + 88.0),
                            egui::pos2(rect.max.x - 14.0, rect.min.y + 92.0),
                        );
                        painter.rect_filled(track, 2.0, p.border);
                        let bar_col = low_time_col.map(|(c, _)| c).unwrap_or(sc);
                        let fill = egui::Rect::from_min_size(track.min, Vec2::new(track.width() * frac, track.height()));
                        painter.rect_filled(fill, 2.0, bar_col);
                    } else {
                        painter.text(
                            egui::pos2(rect.center().x, rect.min.y + 88.0),
                            egui::Align2::CENTER_CENTER,
                            format!("Running  •  {}", format_pesos(sess.current_due_centavos())),
                            egui::FontId::proportional(11.0),
                            p.text_muted,
                        );
                    }
                } else {
                    painter.text(
                        egui::pos2(rect.center().x, rect.min.y + 62.0),
                        egui::Align2::CENTER_CENTER,
                        if st.connected { "READY" } else { "OFFLINE" },
                        egui::FontId::proportional(18.0),
                        if st.connected { p.text_muted } else { p.offline },
                    );
                    painter.text(
                        egui::pos2(rect.center().x, rect.min.y + 86.0),
                        egui::Align2::CENTER_CENTER,
                        format!("{}  •  {}", os_tier_label(st.os_build), st.last_ip),
                        egui::FontId::proportional(11.0),
                        p.text_muted,
                    );
                }

                // Subtle 1px footer divider
                painter.line_segment(
                    [
                        egui::pos2(rect.min.x + 12.0, rect.max.y - 40.0),
                        egui::pos2(rect.max.x - 12.0, rect.max.y - 40.0),
                    ],
                    Stroke::new(1.0_f32, p.border.linear_multiply(0.7)),
                );

                // Footer row: User/Amount + version (left) + [Live] button (right)
                let ver_tag = if st.client_version.is_empty() {
                    String::new()
                } else {
                    format!("  •  v{}", st.client_version)
                };
                let footer_left = if let Some(sess) = &st.session {
                    format!("{}  •  {}{}", sess.display_label, format_pesos(sess.current_due_centavos()), ver_tag)
                } else {
                    format!("Idle  •  {} MB{}", st.ram_mb, ver_tag)
                };
                let footer_max_chars = ((live_rect.min.x - rect.min.x - 20.0) / 6.6).floor().max(8.0) as usize;
                painter.text(
                    egui::pos2(rect.min.x + 12.0, rect.max.y - 20.0),
                    egui::Align2::LEFT_CENTER,
                    truncate_chars(&footer_left, footer_max_chars),
                    egui::FontId::proportional(11.5),
                    p.text_muted,
                );

                let live_fill = if st.connected && live_resp.hovered() {
                    p.accent
                } else if st.connected {
                    p.bg_panel
                } else {
                    p.bg_canvas
                };
                let live_fg = if st.connected && live_resp.hovered() {
                    Color32::WHITE
                } else if st.connected {
                    p.text_primary
                } else {
                    p.text_muted.linear_multiply(0.55)
                };
                painter.rect_filled(live_rect, 5.0, live_fill);
                painter.rect_stroke(
                    live_rect,
                    5.0,
                    Stroke::new(1.0_f32, if st.connected { p.accent.linear_multiply(0.8) } else { p.border }),
                );
                painter.text(
                    live_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "Live",
                    egui::FontId::proportional(11.0),
                    live_fg,
                );

                if is_drop_hovered {
                    let banner_rect = egui::Rect::from_min_max(
                        egui::pos2(rect.min.x + 10.0, rect.max.y - 36.0),
                        egui::pos2(rect.max.x - 10.0, rect.max.y - 10.0),
                    );
                    painter.rect_filled(banner_rect, 6.0, drop_accent);
                    let drop_lbl = if st.session.is_none() {
                        "⬇ Drop: Move PC / Give Time"
                    } else {
                        "⇄ Drop: Swap PCs / Give Time"
                    };
                    painter.text(
                        banner_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        drop_lbl,
                        egui::FontId::proportional(11.5),
                        Color32::WHITE,
                    );
                }

                if live_resp.clicked() && st.connected {
                    app.selected_terminal_id = Some(st.id.clone());
                    app.focus_live_station_id = Some(st.id.clone());
                } else {
                    let hint = if sstate == StationState::Idle {
                        "Click to select • Ctrl+Click multi-select • Double-click to start Open Time • Right-click quick top-up"
                    } else if st.session.is_some() {
                        "Drag onto another PC to Move, Swap, or Give Time • Double-click to End • Right-click quick top-up"
                    } else {
                        "Click to select • Ctrl+Click multi-select • Right-click for quick actions"
                    };
                    let tip = format!(
                        "{} ({}) — {} | IP: {} | RAM: {} MB\n{hint}",
                        st.display_name,
                        os_tier_label(st.os_build),
                        sstate.label(),
                        st.last_ip,
                        st.ram_mb
                    );
                    let resp = if app.drag_source_terminal_id.is_none() {
                        resp.on_hover_text(tip)
                    } else {
                        resp
                    };
                    if resp.double_clicked() {
                        handle_station_double_click(app, st);
                    } else if resp.clicked() {
                        let ctrl = ui.input(|i| i.modifiers.ctrl || i.modifiers.command);
                        handle_station_select_click(app, &st.id, ctrl);
                    }
                    resp.context_menu(|ui| {
                        render_station_context_menu(app, ui, st);
                    });
                }

                if (idx + 1) % cols == 0 {
                    ui.end_row();
                }
            }
        });
    });

    // Floating Drag Pill following cursor while dragging an active station card
    if let Some(ref src_id) = app.drag_source_terminal_id {
        if !pointer_released {
            if let (Some(pos), Some(src)) = (pointer_pos, stations.iter().find(|s| &s.id == src_id)) {
                let timer_s = src
                    .session
                    .as_ref()
                    .map(|x| {
                        if x.mode == "open_time" {
                            format_duration_hms(x.elapsed_seconds)
                        } else {
                            format_duration_hms(x.remaining_seconds())
                        }
                    })
                    .unwrap_or_default();
                let label = format!("⇄ {} ({timer_s}) — drop on target PC", src.display_name);
                let pill_w = (label.chars().count() as f32 * 6.8 + 20.0).clamp(180.0, 320.0);
                let pill_rect = egui::Rect::from_min_size(
                    pos + Vec2::new(14.0, 14.0),
                    Vec2::new(pill_w, 28.0),
                );
                let layer_painter = ui.ctx().layer_painter(egui::LayerId::new(
                    egui::Order::Tooltip,
                    egui::Id::new("drag_pc_floating_pill"),
                ));
                layer_painter.rect_filled(pill_rect, 7.0, p.bg_panel);
                layer_painter.rect_stroke(pill_rect, 7.0, Stroke::new(1.5_f32, p.accent));
                layer_painter.text(
                    pill_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    label,
                    egui::FontId::proportional(12.0),
                    p.text_primary,
                );
            }
        }
    }

    // Handle Drop completion or drag release
    if let Some((src_id, dst_id)) = drop_pair {
        app.drag_source_terminal_id = None;
        let src_opt = stations.iter().find(|s| s.id == src_id);
        let dst_opt = stations.iter().find(|s| s.id == dst_id);
        if let (Some(src), Some(dst)) = (src_opt, dst_opt) {
            if let Some(ref src_sess) = src.session {
                if dst.session.is_none() && src_sess.mode != "prepaid" {
                    // Open Time or Member → Idle PC: immediate full Move / Change PC (zero time reduced)
                    match app.server.transfer_session(&src_id, &dst_id) {
                        Ok(_) => {
                            app.selected_terminal_id = Some(dst_id.clone());
                            app.selected_terminal_ids.clear();
                            app.selected_terminal_ids.insert(dst_id);
                            app.toast_info = Some(format!(
                                "Moved {} → {} (exact time preserved).",
                                src.display_name, dst.display_name
                            ));
                        }
                        Err(e) => app.toast_error = Some(e.to_string()),
                    }
                } else {
                    // Guest Prepaid → Idle PC (Move vs Give Time), OR Occupied → Occupied (Swap vs Give Time)
                    app.drop_action_popup = Some((src_id, dst_id));
                }
            }
        }
    } else if pointer_released && app.drag_source_terminal_id.is_some() {
        app.drag_source_terminal_id = None;
    }
}

/// Feature B: Upgraded Right-Click Context Menu with 1-Click Quick Top-Up presets (+₱5, +₱10, +₱20)
/// shared between Station Cards and Station Table rows.
fn render_station_context_menu(
    app: &mut ServerConsoleApp,
    ui: &mut Ui,
    st: &crate::billing::session_sm::StationRuntime,
) {
    let sstate = st.state();
    let tariffs = app.server.state.lock().db.list_tariffs().unwrap_or_default();
    let active_tariff = tariffs
        .iter()
        .find(|t| Some(t.id) == app.selected_tariff_id)
        .or_else(|| tariffs.first())
        .cloned();
    let rate_s = active_tariff.as_ref().map(|t| t.seconds_per_peso).unwrap_or(360);

    let can_quick_topup = sstate == StationState::Idle
        || st
            .session
            .as_ref()
            .map(|s| s.mode == "prepaid" || s.mode == "member")
            .unwrap_or(false);

    if can_quick_topup {
        for pesos in [5i64, 10, 20] {
            let secs = prepaid_seconds_for_pesos(pesos, rate_s);
            let mins = secs / 60;
            let verb = if st.session.is_some() { "Add" } else { "Start" };
            if ui
                .button(format!("{verb} +₱{pesos} ({mins}m)"))
                .clicked()
            {
                if st.session.is_some() {
                    match app.server.adjust_session_time(&st.id, secs, pesos * 100) {
                        Ok(_) => {
                            app.selected_terminal_id = Some(st.id.clone());
                            app.toast_info = Some(format!("{}: +₱{pesos} (+{mins}m) added.", st.display_name));
                        }
                        Err(e) => app.toast_error = Some(e.to_string()),
                    }
                } else {
                    match app.server.start_prepaid(
                        &st.id,
                        pesos * 100,
                        secs,
                        active_tariff.as_ref().map(|t| t.id),
                        None,
                        rate_s,
                        "Guest",
                    ) {
                        Ok(_) => {
                            app.selected_terminal_id = Some(st.id.clone());
                            app.toast_info = Some(format!("{}: Started Prepaid ₱{pesos} ({mins}m).", st.display_name));
                        }
                        Err(e) => app.toast_error = Some(e.to_string()),
                    }
                }
                ui.close_menu();
            }
        }
        ui.separator();
    }

    if sstate == StationState::Idle && ui.button("Start Open Time Now").clicked() {
        quick_start_open_time_for_idle(app, &st.id, &st.display_name);
        ui.close_menu();
    }
    if let Some(ref sess) = st.session {
        if ui
            .button(if sess.paused { "▶ Resume Session" } else { "❚❚ Pause Session" })
            .clicked()
        {
            let _ = app.server.toggle_pause(&st.id);
            ui.close_menu();
        }
        if ui.button("⇄ Move / Change PC...").clicked() {
            app.transfer_source_id = Some(st.id.clone());
            app.show_transfer_modal = true;
            ui.close_menu();
        }
        if sess.mode == "prepaid" && ui.button("⇄ Give Time (Rate-Synced)...").clicked() {
            app.share_source_id = Some(st.id.clone());
            app.share_target_id = None;
            app.share_pesos = 1;
            app.share_lock_source = false;
            app.show_share_time_modal = true;
            ui.close_menu();
        }
        let end_lbl = if sess.mode == "open_time" {
            "Stop & Checkout"
        } else {
            "End Session..."
        };
        if ui.button(end_lbl).clicked() {
            handle_station_double_click(app, st);
            ui.close_menu();
        }
        ui.separator();
    }
    if st.connected && ui.button("Live Screen View").clicked() {
        app.selected_terminal_id = Some(st.id.clone());
        app.focus_live_station_id = Some(st.id.clone());
        ui.close_menu();
    }
    if st.connected && ui.button("Task Manager (Running Apps)...").clicked() {
        app.selected_terminal_id = Some(st.id.clone());
        app.task_mgr_terminal_id = Some(st.id.clone());
        app.task_mgr_last_poll_mono_ms = 0;
        app.server.request_process_list(&st.id);
        ui.close_menu();
    }
    if ui
        .button(if st.hardware_tamper_alert.is_some() {
            "▲ PC Specs & Info (HW Alert!)..."
        } else {
            "PC Specs & Info..."
        })
        .clicked()
    {
        app.selected_terminal_id = Some(st.id.clone());
        app.pc_specs_terminal_id = Some(st.id.clone());
        if st.connected {
            app.server.request_system_specs(&st.id);
        }
        ui.close_menu();
    }
    if st.connected && ui.button("Network IP / DNS Settings...").clicked() {
        app.net_cfg_terminal_id = Some(st.id.clone());
        app.net_cfg_loaded_from_client = false;
        app.server.request_network_config(&st.id);
        app.show_net_cfg_modal = true;
        ui.close_menu();
    }
    if ui
        .button(if st.in_maintenance { "Re-Lock PC" } else { "Maintenance Unlock" })
        .clicked()
    {
        app.server.set_maintenance(&st.id, !st.in_maintenance);
        ui.close_menu();
    }
    if st.connected && ui.button("Push Update to This PC").clicked() {
        if let Some(exe) = crate::config::default_client_update_exe() {
            match app.server.push_update_binary(&exe, Some(st.id.clone())) {
                Ok(n) => app.toast_info = Some(format!("Sending LanCafeClient.exe to {n} station(s).")),
                Err(e) => app.toast_error = Some(e.to_string()),
            }
        } else {
            app.toast_error = Some("Bundled updates\\LanCafeClient.exe not found.".into());
        }
        ui.close_menu();
    }
    ui.separator();
    if ui.button("Wake-on-LAN").clicked() {
        let _ = app.server.wake_station(&st.id);
        ui.close_menu();
    }
    if ui.button("Reboot PC").clicked() {
        app.server.send_power_cmd(&st.id, PowerAction::Reboot);
        ui.close_menu();
    }
    if ui.button("Shutdown PC").clicked() {
        app.server.send_power_cmd(&st.id, PowerAction::Shutdown);
        ui.close_menu();
    }
}

fn handle_station_select_click(app: &mut ServerConsoleApp, tid: &str, ctrl_held: bool) {
    if ctrl_held || app.multi_select_mode {
        if app.selected_terminal_ids.contains(tid) {
            app.selected_terminal_ids.remove(tid);
            if app.selected_terminal_id.as_deref() == Some(tid) {
                app.selected_terminal_id = app.selected_terminal_ids.iter().next().cloned();
            }
        } else {
            // Preserve previously focused single station when starting Ctrl+Click multi-select
            if let Some(prev) = app.selected_terminal_id.clone() {
                app.selected_terminal_ids.insert(prev);
            }
            app.selected_terminal_ids.insert(tid.to_string());
            app.selected_terminal_id = Some(tid.to_string());
        }
    } else {
        app.selected_terminal_ids.clear();
        app.selected_terminal_ids.insert(tid.to_string());
        app.selected_terminal_id = Some(tid.to_string());
    }
}

fn handle_station_double_click(
    app: &mut ServerConsoleApp,
    st: &crate::billing::session_sm::StationRuntime,
) {
    let sstate = st.state();
    if sstate == StationState::Idle {
        quick_start_open_time_for_idle(app, &st.id, &st.display_name);
        return;
    }
    if st.session.is_some() {
        app.request_end_station_session(st);
    }
}

fn quick_start_open_time_for_idle(app: &mut ServerConsoleApp, tid: &str, name: &str) {
    let tariffs = app.server.state.lock().db.list_tariffs().unwrap_or_default();
    let active_tariff = tariffs
        .iter()
        .find(|t| Some(t.id) == app.selected_tariff_id)
        .or_else(|| tariffs.first())
        .cloned();
    let rate_s = active_tariff.as_ref().map(|t| t.seconds_per_peso).unwrap_or(360);
    let min_open = active_tariff.as_ref().map(|t| t.min_open_pesos).unwrap_or(1);
    match app.server.start_open_time(
        tid,
        active_tariff.as_ref().map(|t| t.id),
        rate_s,
        min_open,
        "Guest",
    ) {
        Ok(_) => {
            app.selected_terminal_id = Some(tid.to_string());
            app.toast_info = Some(format!("{name}: Open Time started (double-click)."));
        }
        Err(e) => app.toast_error = Some(e.to_string()),
    }
}

fn render_live_screens_view(
    app: &mut ServerConsoleApp,
    ui: &mut Ui,
    stations: &[crate::billing::session_sm::StationRuntime],
) {
    let p = app.theme.palette();
    let ctx = ui.ctx().clone();

    ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        let gap = 12.0;
        let avail = ui.available_width().max(260.0);
        let cols = (((avail + gap) / (300.0 + gap)).floor() as usize).max(1);
        let card_w = ((avail - gap * (cols.saturating_sub(1) as f32)) / cols as f32).floor().max(230.0);
        let thumb_w = (card_w - 18.0).max(160.0);
        let thumb_h = (thumb_w * 9.0 / 16.0).round();

        egui::Grid::new("stations_live_grid").spacing([gap, gap]).show(ui, |ui| {
            for (idx, st) in stations.iter().enumerate() {
                let sstate = st.state();
                let sc = p.status_color(sstate);
                let is_multi_sel = app.selected_terminal_ids.contains(&st.id);
                let is_sel = app.selected_terminal_id.as_deref() == Some(st.id.as_str()) || is_multi_sel;

                let frame_resp = egui::Frame::none()
                    .fill(p.bg_card)
                    .stroke(Stroke::new(
                        if is_sel { 2.0_f32 } else { p.border_width },
                        if is_sel { p.accent } else { p.border },
                    ))
                    .rounding(8.0)
                    .inner_margin(8.0)
                    .show(ui, |ui| {
                        // Explicit ui.vertical so header ALWAYS stacks cleanly ABOVE the 16:9 thumbnail!
                        ui.vertical(|ui| {
                            ui.set_min_width(thumb_w);
                            ui.set_max_width(thumb_w);

                            // Top header bar
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(truncate_chars(&st.display_name, 16))
                                        .strong()
                                        .size(13.0)
                                        .color(p.text_primary),
                                );
                                ui.colored_label(sc, format!("{} {}", sstate.glyph(), sstate.label()));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let meta = if let Some(sess) = &st.session {
                                        if sess.mode == "open_time" {
                                            format!("{} • {}", sess.display_label, format_duration_hms(sess.elapsed_seconds))
                                        } else {
                                            format!("{} • {}", sess.display_label, format_duration_hms(sess.remaining_seconds()))
                                        }
                                    } else {
                                        "Idle".into()
                                    };
                                    ui.label(RichText::new(meta).monospace().size(11.0).color(p.text_muted));
                                });
                            });
                            ui.add_space(6.0);

                            // 16:9 Live Thumbnail Viewport
                            let (vp_rect, vp_resp) =
                                ui.allocate_exact_size(Vec2::new(thumb_w, thumb_h), egui::Sense::click());
                            ui.painter().rect_filled(vp_rect, 6.0, Color32::from_rgb(0x0B, 0x0F, 0x15));

                            if st.connected {
                                if let Some((tex_id, fw, fh, _ts)) = app.get_or_update_live_texture(&ctx, &st.id) {
                                    let fit_scale = (vp_rect.width() / fw as f32)
                                        .min(vp_rect.height() / fh as f32);
                                    let draw_sz = Vec2::new(fw as f32 * fit_scale, fh as f32 * fit_scale);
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
                                        "Waiting for first frame...",
                                        egui::FontId::proportional(12.5),
                                        p.text_muted,
                                    );
                                }
                            } else {
                                ui.painter().text(
                                    vp_rect.center(),
                                    egui::Align2::CENTER_CENTER,
                                    "Offline",
                                    egui::FontId::proportional(13.0),
                                    p.offline,
                                );
                            }

                            ui.painter().rect_stroke(vp_rect, 6.0, Stroke::new(1.0_f32, p.border));

                            let vp_resp = vp_resp
                                .on_hover_text("Click to open sharp 1280×720 Live Screen View (4–5 FPS) • Right-click for quick actions");
                            if vp_resp.clicked() && st.connected {
                                app.selected_terminal_id = Some(st.id.clone());
                                app.focus_live_station_id = Some(st.id.clone());
                            }
                            vp_resp.context_menu(|ui| {
                                render_station_context_menu(app, ui, st);
                            });
                        });
                    });

                if frame_resp.response.clicked() {
                    app.selected_terminal_id = Some(st.id.clone());
                }

                if (idx + 1) % cols == 0 {
                    ui.end_row();
                }
            }
        });
    });
}
