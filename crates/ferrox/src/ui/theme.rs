//! The look: one palette for dark and one for light (Fluent-style values: a quiet shell, the files
//! on a card, a neutral selection with an accent pill), the desktop's own font, and the styling of
//! egui's widgets so dialogs and menus match the rest.

use std::sync::Arc;

use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Margin, Rect, Shadow, Stroke, Visuals, pos2, vec2};
use ferrox_core::{Settings, Theme};
use ferrox_fs::desktop::DesktopLook;

pub const RADIUS: u8 = 8;
pub const RADIUS_SM: u8 = 6;
pub const ROW_H: f32 = 30.0;
pub const TITLEBAR_H: f32 = 40.0;
pub const BODY: f32 = 13.5;
pub const SMALL: f32 = 12.0;

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    /// The window behind everything: title bar, address row, sidebar.
    pub shell: Color32,
    /// The card the files sit on.
    pub card: Color32,
    /// Menus, dialogs, tooltips.
    pub popup: Color32,
    /// Buttons, fields, the address pill.
    pub control: Color32,
    pub border: Color32,
    pub divider: Color32,
    pub text: Color32,
    pub text2: Color32,
    pub text3: Color32,
    pub hover: Color32,
    pub pressed: Color32,
    pub selection: Color32,
    pub accent: Color32,
}

impl Palette {
    pub fn new(dark: bool, accent: Color32) -> Self {
        if dark {
            Palette {
                dark,
                shell: rgb(0x202020),
                card: rgb(0x1A1A1A),
                popup: rgb(0x2C2C2C),
                control: white(0.06),
                border: white(0.08),
                divider: white(0.07),
                text: white(0.94),
                text2: white(0.70),
                text3: white(0.46),
                hover: white(0.06),
                pressed: white(0.10),
                selection: white(0.085),
                // A light accent reads on dark, as Fluent does it.
                accent: mix(accent, Color32::WHITE, 0.22),
            }
        } else {
            Palette {
                dark,
                shell: rgb(0xEEEEEE),
                card: rgb(0xF9F9F9),
                popup: rgb(0xFBFBFB),
                control: Color32::from_white_alpha(200),
                border: black(0.09),
                divider: black(0.07),
                text: black(0.90),
                text2: black(0.62),
                text3: black(0.45),
                hover: black(0.04),
                pressed: black(0.07),
                selection: black(0.065),
                accent: mix(accent, Color32::BLACK, 0.08),
            }
        }
    }

    /// The palette in effect for this frame.
    pub fn of(ctx: &egui::Context) -> Self {
        let accent = ctx.data(|d| d.get_temp::<Color32>(accent_id())).unwrap_or(rgb(0xF06A2A));
        Palette::new(ctx.global_style().visuals.dark_mode, accent)
    }
}

fn accent_id() -> egui::Id {
    egui::Id::unique("ferrox-accent")
}

/// The accent in use: the desktop's when asked and known, else the chosen one.
pub fn accent(settings: &Settings, desktop: &DesktopLook) -> Color32 {
    let [r, g, b] = desktop.accent.filter(|_| settings.system_accent).unwrap_or(settings.accent);
    Color32::from_rgb(r, g, b)
}

pub fn apply(ctx: &egui::Context, settings: &Settings, desktop: &DesktopLook) {
    let accent = accent(settings, desktop);
    ctx.data_mut(|d| d.insert_temp(accent_id(), accent));
    ctx.set_visuals_of(egui::Theme::Dark, visuals(&Palette::new(true, accent)));
    ctx.set_visuals_of(egui::Theme::Light, visuals(&Palette::new(false, accent)));
    ctx.set_theme(match (settings.theme, desktop.dark) {
        (Theme::Dark, _) | (Theme::System, Some(true)) => egui::ThemePreference::Dark,
        (Theme::Light, _) | (Theme::System, Some(false)) => egui::ThemePreference::Light,
        (Theme::System, None) => egui::ThemePreference::System,
    });
    ctx.set_zoom_factor(settings.ui_scale);
    ctx.all_styles_mut(|style| {
        use egui::TextStyle::*;
        style.text_styles = [
            (Heading, FontId::new(20.0, strong_family())),
            (Body, FontId::proportional(BODY)),
            (Button, FontId::proportional(BODY)),
            (Small, FontId::proportional(SMALL)),
            (Monospace, FontId::monospace(12.5)),
        ]
        .into();
        let s = &mut style.spacing;
        s.item_spacing = vec2(8.0, 6.0);
        s.button_padding = vec2(10.0, 5.0);
        s.interact_size.y = 30.0;
        s.menu_margin = Margin::same(4);
        s.window_margin = Margin::same(20);
        s.text_edit_width = 260.0;
        s.combo_height = 300.0;
        s.scroll = egui::style::ScrollStyle::floating();
        s.scroll.bar_width = 8.0;
        style.interaction.tooltip_delay = 0.45;
    });
}

fn visuals(p: &Palette) -> Visuals {
    let mut v = if p.dark { Visuals::dark() } else { Visuals::light() };
    v.panel_fill = p.shell;
    v.window_fill = p.popup;
    v.faint_bg_color = p.hover;
    v.extreme_bg_color = if p.dark { rgb(0x1C1C1C) } else { Color32::WHITE };
    v.text_edit_bg_color = Some(v.extreme_bg_color);
    v.override_text_color = Some(p.text);
    v.weak_text_color = Some(p.text3);
    v.hyperlink_color = p.accent;
    v.selection.bg_fill = p.accent.gamma_multiply(if p.dark { 0.45 } else { 0.30 });
    v.selection.stroke = Stroke::new(1.5, p.accent);
    v.window_corner_radius = CornerRadius::same(RADIUS + 2);
    v.menu_corner_radius = CornerRadius::same(RADIUS);
    v.window_stroke = Stroke::new(1.0, p.border);
    let shadow = Shadow { offset: [0, 8], blur: 28, spread: 0, color: Color32::from_black_alpha(if p.dark { 110 } else { 40 }) };
    v.window_shadow = shadow;
    v.popup_shadow = Shadow { offset: [0, 6], blur: 18, ..shadow };
    v.slider_trailing_fill = true;
    v.handle_shape = egui::style::HandleShape::Circle;
    v.indent_has_left_vline = false;

    let w = &mut v.widgets;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.divider);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    w.noninteractive.bg_fill = p.card;
    w.noninteractive.weak_bg_fill = p.card;
    let control = solid(p.control, p.popup);
    w.inactive.bg_fill = control;
    w.inactive.weak_bg_fill = control;
    w.inactive.bg_stroke = Stroke::new(1.0, p.border);
    w.inactive.fg_stroke = Stroke::new(1.0, p.text);
    w.hovered.bg_fill = solid(p.hover, control);
    w.hovered.weak_bg_fill = solid(p.hover, control);
    w.hovered.bg_stroke = Stroke::new(1.0, p.border);
    w.hovered.fg_stroke = Stroke::new(1.0, p.text);
    w.hovered.expansion = 0.0;
    w.active.bg_fill = solid(p.pressed, control);
    w.active.weak_bg_fill = solid(p.pressed, control);
    w.active.bg_stroke = Stroke::new(1.0, p.border);
    w.active.fg_stroke = Stroke::new(1.0, p.text2);
    w.active.expansion = 0.0;
    w.open = w.hovered;
    for s in [&mut w.noninteractive, &mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
        s.corner_radius = CornerRadius::same(RADIUS_SM - 2);
    }
    v
}

// ── fonts ───────────────────────────────────────────────────────────────────────────────────

pub fn strong_family() -> FontFamily {
    FontFamily::Name("strong".into())
}

pub fn body(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn strong(size: f32) -> FontId {
    FontId::new(size, strong_family())
}

/// The desktop's interface font, in a regular and a semibold weight, with egui's fonts behind
/// it for the characters it lacks. Read once at start; without any of them egui's own is used.
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let fallbacks = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mut strong = fallbacks.clone();
    if let Some((regular, semibold)) = load_ui_font() {
        fonts.font_data.insert("ui".into(), Arc::new(regular));
        fonts.font_data.insert("ui-strong".into(), Arc::new(semibold));
        fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "ui".into());
        strong.insert(0, "ui-strong".into());
    }
    fonts.families.insert(strong_family(), strong);
    ctx.set_fonts(fonts);
}

fn load_ui_font() -> Option<(egui::FontData, egui::FontData)> {
    // Variable fonts give both weights from one file.
    const VARIABLE: &[&str] = &[
        "/usr/share/fonts/opentype/inter/InterVariable.ttf",
        "/usr/share/fonts/truetype/inter/InterVariable.ttf",
        "/usr/share/fonts/inter/InterVariable.ttf",
        "/usr/share/fonts/adwaita-sans-fonts/AdwaitaSans-Regular.ttf",
        "/usr/share/fonts/Adwaita/AdwaitaSans-Regular.ttf",
        "/usr/share/fonts/truetype/ubuntu/UbuntuSans[wdth,wght].ttf",
        "/usr/share/fonts/ubuntu/UbuntuSans[wdth,wght].ttf",
        "/usr/share/fonts/opentype/cantarell/Cantarell-VF.otf",
        "/usr/share/fonts/cantarell/Cantarell-VF.otf",
        "/usr/share/fonts/abattis-cantarell-vf-fonts/Cantarell-VF.otf",
    ];
    const STATIC: &[(&str, &str)] = &[
        ("/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf", "/usr/share/fonts/truetype/noto/NotoSans-SemiBold.ttf"),
        ("/usr/share/fonts/noto/NotoSans-Regular.ttf", "/usr/share/fonts/noto/NotoSans-SemiBold.ttf"),
        ("/usr/share/fonts/google-noto/NotoSans-Regular.ttf", "/usr/share/fonts/google-noto/NotoSans-SemiBold.ttf"),
    ];
    let weight = |bytes: Vec<u8>, w: f32| {
        egui::FontData::from_owned(bytes)
            .tweak(egui::FontTweak { coords: egui::epaint::text::VariationCoords::new([(b"wght", w)]), ..Default::default() })
    };
    for path in VARIABLE {
        if let Ok(bytes) = std::fs::read(path) {
            log::debug!("interface font: {path}");
            return Some((weight(bytes.clone(), 400.0), weight(bytes, 600.0)));
        }
    }
    for (regular, bold) in STATIC {
        if let Ok(r) = std::fs::read(regular) {
            let b = std::fs::read(bold).unwrap_or_else(|_| r.clone());
            return Some((egui::FontData::from_owned(r), egui::FontData::from_owned(b)));
        }
    }
    None
}

// ── painting helpers ────────────────────────────────────────────────────────────────────────

/// A selected row or item: the neutral fill and, on its left edge, the accent pill.
pub fn paint_selection(painter: &egui::Painter, rect: Rect, p: &Palette, focused: bool) {
    painter.rect_filled(rect, CornerRadius::same(4), if focused { p.selection } else { p.selection.gamma_multiply(0.6) });
    if focused {
        let h = (rect.height() - 16.0).clamp(10.0, 18.0);
        let pill = Rect::from_center_size(pos2(rect.min.x + 1.5, rect.center().y), vec2(3.0, h));
        painter.rect_filled(pill, CornerRadius::same(2), p.accent);
    }
}

/// `top` laid over `base`: a translucent colour made solid, for places egui wants an opaque fill.
pub fn solid(top: Color32, base: Color32) -> Color32 {
    let a = top.a() as f32 / 255.0;
    if a <= 0.0 {
        return base;
    }
    let un = |c: u8| (c as f32 / a).min(255.0); // un-premultiply
    let ch = |t: u8, b: u8| (un(t) * a + b as f32 * (1.0 - a)).round() as u8;
    Color32::from_rgb(ch(top.r(), base.r()), ch(top.g(), base.g()), ch(top.b(), base.b()))
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let ch = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(ch(a.r(), b.r()), ch(a.g(), b.g()), ch(a.b(), b.b()))
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

fn white(alpha: f32) -> Color32 {
    Color32::from_white_alpha((alpha * 255.0).round() as u8)
}

fn black(alpha: f32) -> Color32 {
    Color32::from_black_alpha((alpha * 255.0).round() as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solid_blends_translucent_over_base() {
        assert_eq!(solid(Color32::TRANSPARENT, rgb(0x202020)), rgb(0x202020));
        assert_eq!(solid(Color32::WHITE, rgb(0x202020)), Color32::WHITE);
        let half = solid(Color32::from_white_alpha(128), Color32::BLACK);
        assert!((126..=130).contains(&half.r()));
    }
}
