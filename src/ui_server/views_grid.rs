use crate::billing::session_sm::StationState;
use crate::config::{format_duration_hms, format_pesos};
use crate::net::protocol::PowerAction;
use crate::security::os_detect::os_tier_label;
use crate::ui_server::ServerConsoleApp;
use egui::{RichText, ScrollArea, Stroke, Ui, Vec2};

pub fn render_stations_workspace(app: &mut ServerConsoleApp, ui: &mut Ui) {
    let p = app.theme.palette();

    // Brownout recovery banner (#3)
    let recovered_count = app.server.state.lock().recovered_banner_count;
    if recovered_count > 0 {
        egui::Frame::group(ui.style())
            .fill(p.paused.linear_multiply(0.22))
            .stroke(Stroke::new(1.5_f32, p.paused))
            .inner_margin(8.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "Recovered {recovered_count} paused session(s) from previous shutdown/brownout."
                        ))
                        .strong(),
                    );
                    if ui.button("Resume All").clicked() {
                        app.server.resume_all_recovered();
                    }
                    if ui.button("Dismiss").clicked() {
                        app.server.state.lock().recovered_banner_count = 0;
                    }
                });
            });
        ui.add_space(6.0);
    }

    // Pending checkout alert bar
    let pending_len = app.server.state.lock().pending_checkouts.len();
    if pending_len > 0 && app.active_checkout.is_none() {
        egui::Frame::group(ui.style())
            .fill(p.open_time.linear_multiply(0.20))
            .stroke(Stroke::new(1.5_f32, p.open_time))
            .inner_margin(8.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{pending_len} Open Time checkout(s) awaiting payment.")).strong());
                    if ui.button("Open Checkout").clicked() {
                        if let Some(pc) = app.server.state.lock().pending_checkouts.first().cloned() {
                            app.tendered_pesos = pc.amount_centavos / 100;
                            app.active_checkout = Some(pc);
                        }
                    }
                });
            });
        ui.add_space(6.0);
    }

    // Action & filter toolbar
    ui.horizontal_wrapped(|ui| {
        if let Some(sel_id) = app.selected_terminal_id.clone() {
            if ui.button("⚒ Maint Toggle").clicked() {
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
            if ui.button("Clean Apps").clicked() {
                app.server.send_power_cmd(&sel_id, PowerAction::CloseAllApps);
            }
            if ui.button("⚡ WoL").clicked() {
                if let Err(e) = app.server.wake_station(&sel_id) {
                    app.toast_error = Some(e.to_string());
                }
            }
            if ui.button("↻ Reboot").clicked() {
                app.server.send_power_cmd(&sel_id, PowerAction::Reboot);
            }
            if ui.button("⏻ Shutdown").clicked() {
                app.server.send_power_cmd(&sel_id, PowerAction::Shutdown);
            }
        }
        ui.separator();
        if ui.button("⏻ Shutdown All Idle").clicked() {
            let n = app.server.bulk_shutdown_idle();
            app.toast_info = Some(format!("Sent shutdown to {n} idle station(s)."));
        }
        ui.separator();
        ui.selectable_value(&mut app.table_view, false, "Cards");
        ui.selectable_value(&mut app.table_view, true, "Table");
        ui.separator();
        egui::ComboBox::from_id_salt("station_filter")
            .selected_text(&app.station_filter)
            .width(92.0)
            .show_ui(ui, |ui| {
                for f in ["All", "Idle", "Active", "Paused", "Offline"] {
                    ui.selectable_value(&mut app.station_filter, f.to_string(), f);
                }
            });
        ui.add(egui::TextEdit::singleline(&mut app.search_query).hint_text("Search PC...").desired_width(120.0));
    });

    ui.separator();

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
            ui.add_space(48.0);
            ui.label(RichText::new("Waiting for Client PCs...").size(18.0).color(p.text_muted));
            ui.label(
                RichText::new(format!(
                    "Server UDP discovery active on port {}  •  Encrypted TCP on port {}",
                    app.server.udp_port, app.server.tcp_port
                ))
                .color(p.text_muted),
            );
            ui.add_space(8.0);
            ui.label(RichText::new("Run lancafe.exe --client on any PC in this LAN for instant zero-config pairing.").size(12.0).color(p.text_muted));
        });
        return;
    }

    ScrollArea::vertical().show(ui, |ui| {
        if app.table_view {
            egui::Grid::new("stations_tbl").striped(true).spacing([14.0, 6.0]).show(ui, |ui| {
                for h in ["Station", "Status", "User / Label", "Timer", "Charge", "IP / OS", "RAM"] {
                    ui.label(RichText::new(h).strong().color(p.text_muted));
                }
                ui.end_row();
                for st in &stations {
                    let sstate = st.state();
                    let sc = p.status_color(sstate);
                    let sel = app.selected_terminal_id.as_deref() == Some(st.id.as_str());
                    if ui.selectable_label(sel, &st.display_name).clicked() {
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
                    ui.label(t_txt);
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
        } else {
            let card_w = 172.0;
            let card_h = 112.0;
            let cols = ((ui.available_width() / (card_w + 10.0)).floor() as usize).max(1);
            egui::Grid::new("stations_cards").spacing([10.0, 10.0]).show(ui, |ui| {
                for (idx, st) in stations.iter().enumerate() {
                    let sstate = st.state();
                    let sc = p.status_color(sstate);
                    let is_sel = app.selected_terminal_id.as_deref() == Some(st.id.as_str());

                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(card_w, card_h), egui::Sense::click());
                    let painter = ui.painter();
                    painter.rect_filled(rect, 8.0, p.bg_card);
                    painter.rect_stroke(
                        rect,
                        8.0,
                        Stroke::new(if is_sel { 2.5 } else { p.border_width }, if is_sel { p.accent } else { p.border }),
                    );
                    // Top status bar
                    let bar = egui::Rect::from_min_size(rect.min, Vec2::new(rect.width(), 6.0));
                    painter.rect_filled(bar, egui::Rounding { nw: 8.0, ne: 8.0, sw: 0.0, se: 0.0 }, sc);

                    painter.text(
                        rect.min + Vec2::new(10.0, 16.0),
                        egui::Align2::LEFT_TOP,
                        &st.display_name,
                        egui::FontId::proportional(15.5),
                        p.text_primary,
                    );
                    painter.text(
                        rect.min + Vec2::new(10.0, 38.0),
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
                            rect.min + Vec2::new(10.0, 60.0),
                            egui::Align2::LEFT_TOP,
                            t_txt,
                            egui::FontId::monospace(14.5),
                            p.text_primary,
                        );
                        painter.text(
                            rect.min + Vec2::new(10.0, 84.0),
                            egui::Align2::LEFT_TOP,
                            format!("{}  •  {}", sess.display_label, format_pesos(sess.current_due_centavos())),
                            egui::FontId::proportional(11.5),
                            p.text_muted,
                        );
                    } else {
                        painter.text(
                            rect.min + Vec2::new(10.0, 62.0),
                            egui::Align2::LEFT_TOP,
                            if st.connected { "Ready" } else { "Offline" },
                            egui::FontId::proportional(13.0),
                            p.text_muted,
                        );
                        painter.text(
                            rect.min + Vec2::new(10.0, 84.0),
                            egui::Align2::LEFT_TOP,
                            format!("{}  •  {}", os_tier_label(st.os_build), st.last_ip),
                            egui::FontId::proportional(10.5),
                            p.text_muted,
                        );
                    }

                    if st.unread_chat > 0 {
                        painter.text(
                            egui::pos2(rect.max.x - 10.0, rect.min.y + 16.0),
                            egui::Align2::RIGHT_TOP,
                            format!("💬{}", st.unread_chat),
                            egui::FontId::proportional(12.0),
                            p.open_time,
                        );
                    }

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
        }
    });
}
