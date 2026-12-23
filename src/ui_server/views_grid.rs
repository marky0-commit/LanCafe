use crate::billing::session_sm::StationState;
use crate::config::{format_duration_hms, format_pesos};
use crate::net::protocol::PowerAction;
use crate::security::os_detect::os_tier_label;
use crate::ui_server::ServerConsoleApp;
use egui::{RichText, ScrollArea, Stroke, Ui, Vec2};

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

pub fn render_stations_workspace(app: &mut ServerConsoleApp, ui: &mut Ui) {
    let p = app.theme.palette();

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
        ui.add_space(6.0);
    }

    // Pending checkout alert bar
    let pending_len = app.server.state.lock().pending_checkouts.len();
    if pending_len > 0 && app.active_checkout.is_none() {
        egui::Frame::none()
            .fill(p.open_time.linear_multiply(0.18))
            .stroke(Stroke::new(1.5_f32, p.open_time))
            .rounding(8.0)
            .inner_margin(10.0)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(format!("{pending_len} Open Time checkout(s) awaiting payment.")).strong());
                    if ui
                        .button("Open Checkout")
                        .on_hover_text("Open the payment & change calculator modal")
                        .clicked()
                    {
                        if let Some(pc) = app.server.state.lock().pending_checkouts.first().cloned() {
                            app.tendered_pesos = pc.amount_centavos / 100;
                            app.active_checkout = Some(pc);
                        }
                    }
                });
            });
        ui.add_space(6.0);
    }

    // Responsive wrapped action & filter toolbar
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        if let Some(sel_id) = app.selected_terminal_id.clone() {
            if ui
                .button("Maint")
                .on_hover_text("Toggle Admin Maintenance Mode (temporarily unlocks PC and restores Explorer drives)")
                .clicked()
            {
                let cur = app
                    .server
                    .state
                    .lock()
                    .stations
                    .get(&sel_id)
                    .map(|r| r.in_maintenance)
                    .unwrap_or(false);
                app.server.set_maintenance(&sel_id, !cur);
            }
            if ui
                .button("Clean Apps")
                .on_hover_text("Force-close open customer apps & games and wipe clipboard on this PC")
                .clicked()
            {
                app.server.send_power_cmd(&sel_id, PowerAction::CloseAllApps);
            }
            if ui
                .button("WoL")
                .on_hover_text("Send Wake-on-LAN magic packet to power on this PC")
                .clicked()
            {
                if let Err(e) = app.server.wake_station(&sel_id) {
                    app.toast_error = Some(e.to_string());
                }
            }
            if ui
                .button("Reboot")
                .on_hover_text("Remotely reboot the selected Client PC")
                .clicked()
            {
                app.server.send_power_cmd(&sel_id, PowerAction::Reboot);
            }
            if ui
                .button("Shutdown")
                .on_hover_text("Remotely shut down the selected Client PC")
                .clicked()
            {
                app.server.send_power_cmd(&sel_id, PowerAction::Shutdown);
            }
            ui.separator();
        }
        if ui
            .button("Shutdown All Idle")
            .on_hover_text("Shut down every currently idle PC (active customers are never interrupted)")
            .clicked()
        {
            let n = app.server.bulk_shutdown_idle();
            app.toast_info = Some(format!("Sent shutdown to {n} idle station(s)."));
        }
        ui.separator();
        ui.selectable_value(&mut app.table_view, false, "Cards")
            .on_hover_text("Display stations as a fluid card grid");
        ui.selectable_value(&mut app.table_view, true, "Table")
            .on_hover_text("Display stations as a compact sortable table");
        ui.separator();
        egui::ComboBox::from_id_salt("station_filter")
            .selected_text(&app.station_filter)
            .width(96.0)
            .show_ui(ui, |ui| {
                for f in ["All", "Idle", "Active", "Paused", "Offline"] {
                    ui.selectable_value(&mut app.station_filter, f.to_string(), f);
                }
            });
        ui.add(egui::TextEdit::singleline(&mut app.search_query).hint_text("Search PC...").desired_width(130.0))
            .on_hover_text("Filter stations by name, IP address, or active user");
    });

    ui.add_space(6.0);
    ui.separator();
    ui.add_space(6.0);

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
            ui.add_space(56.0);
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
            ui.label(RichText::new("Install LanCafe in Client mode on any PC in this LAN to auto-pair.").size(12.5).color(p.text_muted));
        });
        return;
    }

    if app.table_view {
        ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
            egui::Grid::new("stations_tbl").striped(true).spacing([18.0, 8.0]).show(ui, |ui| {
                for h in ["Station", "Status", "User / Label", "Timer", "Charge", "IP / OS", "RAM"] {
                    ui.label(RichText::new(h).strong().color(p.text_muted));
                }
                ui.end_row();
                for st in &stations {
                    let sstate = st.state();
                    let sc = p.status_color(sstate);
                    let sel = app.selected_terminal_id.as_deref() == Some(st.id.as_str());
                    if ui
                        .selectable_label(sel, &st.display_name)
                        .on_hover_text("Click to select station in the left control panel")
                        .clicked()
                    {
                        app.selected_terminal_id = Some(st.id.clone());
                    }
                    ui.colored_label(sc, format!("{} {}", sstate.glyph(), sstate.label()));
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
                    ui.end_row();
                }
            });
        });
    } else {
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            // Fluid responsive card grid: cards expand to fill available width with zero overflow
            let gap = 12.0;
            let avail = ui.available_width().max(200.0);
            let cols = (((avail + gap) / (196.0 + gap)).floor() as usize).max(1);
            let card_w = ((avail - gap * (cols.saturating_sub(1) as f32)) / cols as f32).floor().max(168.0);
            let card_h = 122.0;
            let max_name_chars = ((card_w - 48.0) / 8.5).floor().max(10.0) as usize;
            let max_meta_chars = ((card_w - 24.0) / 6.8).floor().max(14.0) as usize;

            egui::Grid::new("stations_cards").spacing([gap, gap]).show(ui, |ui| {
                for (idx, st) in stations.iter().enumerate() {
                    let sstate = st.state();
                    let sc = p.status_color(sstate);
                    let is_sel = app.selected_terminal_id.as_deref() == Some(st.id.as_str());

                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(card_w, card_h), egui::Sense::click());
                    let painter = ui.painter().with_clip_rect(rect);
                    painter.rect_filled(rect, 8.0, p.bg_card);
                    painter.rect_stroke(
                        rect,
                        8.0,
                        Stroke::new(
                            if is_sel { 2.5_f32 } else { p.border_width },
                            if is_sel { p.accent } else { p.border },
                        ),
                    );

                    // Top status accent strip
                    let bar = egui::Rect::from_min_size(rect.min, Vec2::new(rect.width(), 5.0));
                    painter.rect_filled(bar, egui::Rounding { nw: 8.0, ne: 8.0, sw: 0.0, se: 0.0 }, sc);

                    painter.text(
                        rect.min + Vec2::new(12.0, 14.0),
                        egui::Align2::LEFT_TOP,
                        truncate_chars(&st.display_name, max_name_chars),
                        egui::FontId::proportional(15.5),
                        p.text_primary,
                    );
                    painter.text(
                        rect.min + Vec2::new(12.0, 36.0),
                        egui::Align2::LEFT_TOP,
                        format!("{} {}", sstate.glyph(), sstate.label()),
                        egui::FontId::proportional(11.5),
                        sc,
                    );

                    if let Some(sess) = &st.session {
                        let t_txt = if sess.mode == "open_time" {
                            format_duration_hms(sess.elapsed_seconds)
                        } else {
                            format_duration_hms(sess.remaining_seconds())
                        };
                        painter.text(
                            rect.min + Vec2::new(12.0, 58.0),
                            egui::Align2::LEFT_TOP,
                            t_txt,
                            egui::FontId::monospace(15.0),
                            p.text_primary,
                        );
                        painter.text(
                            rect.min + Vec2::new(12.0, 82.0),
                            egui::Align2::LEFT_TOP,
                            truncate_chars(&format!("{}  •  {}", sess.display_label, format_pesos(sess.current_due_centavos())), max_meta_chars),
                            egui::FontId::proportional(11.5),
                            p.text_muted,
                        );
                        // Progress bar for Prepaid / Member
                        if (sess.mode == "prepaid" || sess.mode == "member") && sess.allocated_seconds > 0 {
                            let frac = (sess.remaining_seconds() as f32 / sess.allocated_seconds as f32).clamp(0.0, 1.0);
                            let track = egui::Rect::from_min_max(
                                egui::pos2(rect.min.x + 12.0, rect.max.y - 14.0),
                                egui::pos2(rect.max.x - 12.0, rect.max.y - 8.0),
                            );
                            painter.rect_filled(track, 3.0, p.border);
                            let fill = egui::Rect::from_min_size(track.min, Vec2::new(track.width() * frac, track.height()));
                            painter.rect_filled(fill, 3.0, sc);
                        }
                    } else {
                        painter.text(
                            rect.min + Vec2::new(12.0, 62.0),
                            egui::Align2::LEFT_TOP,
                            if st.connected { "Ready" } else { "Offline" },
                            egui::FontId::proportional(13.0),
                            p.text_muted,
                        );
                        painter.text(
                            rect.min + Vec2::new(12.0, 86.0),
                            egui::Align2::LEFT_TOP,
                            truncate_chars(&format!("{}  •  {}", os_tier_label(st.os_build), st.last_ip), max_meta_chars),
                            egui::FontId::proportional(11.0),
                            p.text_muted,
                        );
                    }

                    if st.unread_chat > 0 {
                        painter.text(
                            egui::pos2(rect.max.x - 12.0, rect.min.y + 14.0),
                            egui::Align2::RIGHT_TOP,
                            format!("MSG {}", st.unread_chat),
                            egui::FontId::proportional(11.0),
                            p.open_time,
                        );
                    }

                    let tip = format!(
                        "{} ({}) — {} | IP: {} | RAM: {} MB\nClick to select • Right-click for quick actions",
                        st.display_name,
                        os_tier_label(st.os_build),
                        sstate.label(),
                        st.last_ip,
                        st.ram_mb
                    );
                    let resp = resp.on_hover_text(tip);

                    if resp.clicked() {
                        app.selected_terminal_id = Some(st.id.clone());
                    }
                    resp.context_menu(|ui| {
                        if ui.button("Select Station").clicked() {
                            app.selected_terminal_id = Some(st.id.clone());
                            ui.close_menu();
                        }
                        if st.session.is_some() {
                            if ui.button("Pause / Resume").clicked() {
                                let _ = app.server.toggle_pause(&st.id);
                                ui.close_menu();
                            }
                            if ui.button("Transfer PC...").clicked() {
                                app.transfer_source_id = Some(st.id.clone());
                                app.show_transfer_modal = true;
                                ui.close_menu();
                            }
                        }
                        if ui.button(if st.in_maintenance { "Re-Lock PC" } else { "Maintenance Unlock" }).clicked() {
                            app.server.set_maintenance(&st.id, !st.in_maintenance);
                            ui.close_menu();
                        }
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
                    });

                    if (idx + 1) % cols == 0 {
                        ui.end_row();
                    }
                }
            });
        });
    }
}
