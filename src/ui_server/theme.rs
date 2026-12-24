use crate::billing::session_sm::StationState;
use egui::{Color32, Context, FontData, FontDefinitions, FontFamily, Stroke, Visuals};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiTheme {
    SlateDark,
    CleanLight,
    HighContrast,
}

impl UiTheme {
    pub fn from_key(k: &str) -> Self {
        match k {
            "clean_light" => Self::CleanLight,
            "high_contrast" => Self::HighContrast,
            _ => Self::SlateDark,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::SlateDark => "slate_dark",
            Self::CleanLight => "clean_light",
            Self::HighContrast => "high_contrast",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::SlateDark => "Slate Dark",
            Self::CleanLight => "Clean Light",
            Self::HighContrast => "High-Contrast",
        }
    }

    #[allow(dead_code)]
    pub fn cycle(self) -> Self {
        match self {
            Self::SlateDark => Self::CleanLight,
            Self::CleanLight => Self::HighContrast,
            Self::HighContrast => Self::SlateDark,
        }
    }

    pub fn palette(self) -> Palette {
        match self {
            Self::SlateDark => Palette {
                bg_canvas: rgb(0x0B, 0x0F, 0x15),
                bg_panel: rgb(0x11, 0x17, 0x22),
                bg_card: rgb(0x16, 0x1E, 0x2B),
                border: rgb(0x24, 0x30, 0x42),
                border_width: 1.0,
                text_primary: rgb(0xF1, 0xF5, 0xF9),
                text_muted: rgb(0x8B, 0x9B, 0xB2),
                accent: rgb(0x3B, 0x82, 0xF6),
                idle: rgb(0x64, 0x74, 0x8B),
                prepaid: rgb(0x22, 0xC5, 0x5E),
                open_time: rgb(0xF5, 0x9E, 0x0B),
                member: rgb(0x38, 0xBD, 0xF8),
                paused: rgb(0xA8, 0x55, 0xF7),
                offline: rgb(0xEF, 0x44, 0x44),
                maint: rgb(0x14, 0xB8, 0xA6),
            },
            Self::CleanLight => Palette {
                bg_canvas: rgb(0xF4, 0xF6, 0xF9),
                bg_panel: rgb(0xFF, 0xFF, 0xFF),
                bg_card: rgb(0xFF, 0xFF, 0xFF),
                border: rgb(0xD5, 0xDC, 0xE6),
                border_width: 1.0,
                text_primary: rgb(0x16, 0x20, 0x2C),
                text_muted: rgb(0x52, 0x62, 0x77),
                accent: rgb(0x25, 0x63, 0xEB),
                idle: rgb(0x64, 0x74, 0x8B),
                prepaid: rgb(0x16, 0xA3, 0x4A),
                open_time: rgb(0xD9, 0x77, 0x06),
                member: rgb(0x02, 0x84, 0xC7),
                paused: rgb(0x7C, 0x3A, 0xED),
                offline: rgb(0xDC, 0x26, 0x26),
                maint: rgb(0x0D, 0x94, 0x88),
            },
            Self::HighContrast => Palette {
                bg_canvas: Color32::BLACK,
                bg_panel: rgb(0x0A, 0x0A, 0x0A),
                bg_card: rgb(0x14, 0x14, 0x14),
                border: Color32::WHITE,
                border_width: 2.0,
                text_primary: Color32::WHITE,
                text_muted: rgb(0xE5, 0xE7, 0xEB),
                accent: rgb(0x00, 0xE5, 0xFF),
                idle: rgb(0xD1, 0xD5, 0xDB),
                prepaid: rgb(0x00, 0xFF, 0x66),
                open_time: rgb(0xFF, 0xD4, 0x00),
                member: rgb(0x00, 0xE5, 0xFF),
                paused: rgb(0xFF, 0x80, 0xFF),
                offline: rgb(0xFF, 0x3B, 0x30),
                maint: rgb(0x00, 0xFF, 0xCC),
            },
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub bg_canvas: Color32,
    pub bg_panel: Color32,
    pub bg_card: Color32,
    pub border: Color32,
    pub border_width: f32,
    pub text_primary: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub idle: Color32,
    pub prepaid: Color32,
    pub open_time: Color32,
    pub member: Color32,
    pub paused: Color32,
    pub offline: Color32,
    pub maint: Color32,
}

impl Palette {
    pub fn status_color(self, st: StationState) -> Color32 {
        match st {
            StationState::Offline => self.offline,
            StationState::PendingApproval => self.open_time,
            StationState::Idle => self.idle,
            StationState::ActivePrepaid => self.prepaid,
            StationState::ActiveOpenTime => self.open_time,
            StationState::ActiveMember => self.member,
            StationState::Paused => self.paused,
            StationState::CheckoutPending => self.open_time,
            StationState::Maintenance => self.maint,
        }
    }
}

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

/// Loads native Windows 10/11 system fonts (`Segoe UI`, `Segoe UI Symbol`, `Consolas`)
/// so currency symbols like `₱` (`U+20B1`) and standard symbols render crisply with zero binary bloat.
pub fn install_windows_system_fonts(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    let fonts_dir = std::env::var_os("WINDIR")
        .map(|w| PathBuf::from(w).join("Fonts"))
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows\Fonts"));

    if let Ok(bytes) = std::fs::read(fonts_dir.join("segoeui.ttf")) {
        fonts
            .font_data
            .insert("segoe_ui".to_owned(), Arc::new(FontData::from_owned(bytes)));
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "segoe_ui".to_owned());
    }

    if let Ok(bytes) = std::fs::read(fonts_dir.join("seguisym.ttf")) {
        fonts
            .font_data
            .insert("segoe_sym".to_owned(), Arc::new(FontData::from_owned(bytes)));
        let prop = fonts.families.entry(FontFamily::Proportional).or_default();
        let insert_idx = 1.min(prop.len());
        prop.insert(insert_idx, "segoe_sym".to_owned());
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .push("segoe_sym".to_owned());
    }

    if let Ok(bytes) = std::fs::read(fonts_dir.join("consola.ttf")) {
        fonts
            .font_data
            .insert("consolas".to_owned(), Arc::new(FontData::from_owned(bytes)));
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, "consolas".to_owned());
    }

    ctx.set_fonts(fonts);
}

pub fn apply_theme(ctx: &Context, theme: UiTheme) {
    let p = theme.palette();
    ctx.style_mut(|s| {
        s.spacing.button_padding = egui::vec2(10.0, 5.0);
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
    });
    let mut visuals = match theme {
        UiTheme::CleanLight => Visuals::light(),
        _ => Visuals::dark(),
    };
    visuals.window_fill = p.bg_panel;
    visuals.panel_fill = p.bg_canvas;
    visuals.extreme_bg_color = p.bg_panel;
    visuals.widgets.noninteractive.bg_fill = p.bg_card;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(p.border_width, p.border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.inactive.bg_fill = p.bg_card;
    visuals.widgets.inactive.bg_stroke = Stroke::new(p.border_width, p.border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.hovered.bg_fill = p.bg_card;
    visuals.widgets.hovered.bg_stroke = Stroke::new(p.border_width.max(1.5), p.accent);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    match theme {
        UiTheme::HighContrast => {
            visuals.selection.bg_fill = rgb(0x00, 0xE5, 0xFF);
            visuals.selection.stroke = Stroke::new(2.0_f32, Color32::BLACK);
        }
        UiTheme::SlateDark | UiTheme::CleanLight => {
            visuals.selection.bg_fill = rgb(0x25, 0x63, 0xEB);
            visuals.selection.stroke = Stroke::new(1.5_f32, Color32::WHITE);
        }
    }
    visuals.widgets.noninteractive.rounding = egui::Rounding::same(6.0);
    visuals.widgets.inactive.rounding = egui::Rounding::same(6.0);
    visuals.widgets.hovered.rounding = egui::Rounding::same(6.0);
    visuals.widgets.active.rounding = egui::Rounding::same(6.0);
    visuals.window_rounding = egui::Rounding::same(10.0);
    visuals.menu_rounding = egui::Rounding::same(8.0);
    ctx.set_visuals(visuals);
}

/// Sleek modern pill toggle switch for Settings and preference controls.
#[cfg(feature = "server")]
pub fn toggle_switch(ui: &mut egui::Ui, on: &mut bool, p: Palette) -> egui::Response {
    let desired_size = egui::vec2(38.0, 20.0);
    let (rect, mut resp) = ui.allocate_exact_size(desired_size, egui::Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    if ui.is_rect_visible(rect) {
        let how_on = ui.ctx().animate_bool_responsive(resp.id, *on);
        let radius = 0.5 * rect.height();
        let bg = if *on {
            p.accent
        } else if resp.hovered() {
            p.border
        } else {
            p.bg_panel
        };
        ui.painter().rect(
            rect,
            radius,
            bg,
            Stroke::new(1.0_f32, if *on { p.accent } else { p.border }),
        );
        let cx = egui::lerp((rect.left() + radius)..=(rect.right() - radius), how_on);
        let center = egui::pos2(cx, rect.center().y);
        let knob_col = if *on { Color32::WHITE } else { p.text_muted };
        ui.painter().circle_filled(center, 0.72 * radius, knob_col);
    }
    resp
}

#[cfg(feature = "server")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiTextSize {
    Compact,
    Normal,
    Large,
}

#[cfg(feature = "server")]
impl UiTextSize {
    pub fn from_key(k: &str) -> Self {
        match k {
            "compact" => Self::Compact,
            "large" => Self::Large,
            _ => Self::Normal,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Normal => "normal",
            Self::Large => "large",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Compact => "Compact",
            Self::Normal => "Normal",
            Self::Large => "Large",
        }
    }

    pub fn delta_pt(self) -> f32 {
        match self {
            Self::Compact => -0.75,
            Self::Normal => 0.0,
            Self::Large => 1.5,
        }
    }
}

/// Applies clean font-size scaling (`Compact` / `Normal` / `Large`) while keeping `zoom_factor = 1.0`
/// so native Windows DPI scaling + responsive layouts never shrink or break.
#[cfg(feature = "server")]
pub fn apply_text_size(ctx: &Context, size: UiTextSize) {
    use egui::{FontFamily, FontId, TextStyle};
    ctx.set_zoom_factor(1.0);
    let d = size.delta_pt();
    ctx.style_mut(|s| {
        s.text_styles.insert(TextStyle::Small, FontId::new((10.5 + d).max(9.0), FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Body, FontId::new((13.0 + d).max(11.0), FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Button, FontId::new((13.0 + d).max(11.0), FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Monospace, FontId::new((12.5 + d).max(10.5), FontFamily::Monospace));
        s.text_styles.insert(TextStyle::Heading, FontId::new((18.0 + d).max(15.0), FontFamily::Proportional));
    });
}
