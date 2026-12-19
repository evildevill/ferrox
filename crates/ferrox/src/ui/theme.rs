//! The look, after rustyfiles' Fluent palette as it draws on Linux: a see-through window tinted
//! nearly opaque (the desktop, blurred where the compositor blurs, shows faintly, as Mica shows the
//! wallpaper), a darker translucent layer under the files, "lens" pills for what is chosen (the
//! tab, the sidebar place), a neutral selection with an accent pill, folders in the accent, and
//! Inal Sans as the type. Every colour of the interface comes from [`Palette`].

use std::sync::Arc;

use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Margin, Rect, Shadow, Stroke, StrokeKind, Visuals, vec2};
use ferrox_core::{Settings, Theme};
use ferrox_fs::desktop::DesktopLook;

pub const RADIUS: u8 = 8;
pub const RADIUS_SM: u8 = 6;
pub const ROW_H: f32 = 30.0;
pub const TITLEBAR_H: f32 = 44.0;
pub const BODY: f32 = 13.5;
pub const SMALL: f32 = 12.0;

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    /// The window: title bar, address row, sidebar. Translucent unless the window is solid.
    pub shell: Color32,
    /// The layer the files sit on, over the shell.
    pub card: Color32,
    /// Menus, dialogs, tooltips (always opaque).
    pub popup: Color32,
    /// Fields: the address pill, the search box.
    pub control: Color32,
    /// What is chosen in a strip (the tab, the sidebar place): a raised pill.
    pub lens: Color32,
    pub lens_border: Color32,
    pub border: Color32,
    pub divider: Color32,
    pub text: Color32,
    pub text2: Color32,
    pub text3: Color32,
    pub hover: Color32,
    pub pressed: Color32,
    pub selection: Color32,
    pub accent: Color32,
    pub folder: Color32,
}

/// What the palette is made from; kept in the context so any part can ask for the palette.
#[derive(Debug, Clone, Copy)]
struct Look {
    accent: Color32,
    /// The shell's opacity: 1.0 for a solid window.
    opacity: f32,
}

impl Palette {
    fn new(dark: bool, look: Look) -> Self {
        let a = look.accent;
        let alpha = look.opacity.clamp(0.0, 1.0);
        if dark {
            // The grey takes a little of the accent, as Mica takes a little of the wallpaper.
            let shell = with_alpha(mix(rgb(0x202020), a, 0.035), alpha);
            Palette {
                dark,
                shell,
                card: black(0.30),
                popup: rgb(0x2C2C2C),
                control: white(0.055),
                lens: white(0.075),
                lens_border: white(0.10),
                border: white(0.08),
                divider: white(0.07),
                text: white(0.94),
                text2: white(0.70),
                text3: white(0.46),
                hover: white(0.06),
                pressed: white(0.10),
                selection: white(0.085),
                accent: mix(a, Color32::WHITE, 0.30),
                folder: mix(a, Color32::WHITE, 0.35),
            }
        } else {
            let shell = with_alpha(mix(rgb(0xF3F3F3), a, 0.04), alpha);
            Palette {
                dark,
                shell,
                card: Color32::from_white_alpha(128),
                popup: rgb(0xF9F9F9),
                control: Color32::from_white_alpha(170),
                lens: Color32::from_white_alpha(215),
                lens_border: black(0.07),
                border: black(0.07),
                divider: black(0.07),
                text: black(0.90),
                text2: black(0.62),
                text3: black(0.45),
                hover: black(0.04),
                pressed: black(0.07),
                selection: black(0.06),
                accent: mix(a, Color32::BLACK, 0.12),
                folder: mix(a, Color32::BLACK, 0.08),
            }
        }
    }

    /// The palette in effect for this frame.
    pub fn of(ctx: &egui::Context) -> Self {
        let look = ctx.data(|d| d.get_temp::<Look>(look_id())).unwrap_or(Look { accent: rgb(0xF06A2A), opacity: 1.0 });
        Palette::new(ctx.global_style().visuals.dark_mode, look)
    }
}

fn look_id() -> egui::Id {
    egui::Id::unique("ferrox-look")
}

/// The accent in use: the desktop's when asked and known, else the chosen one.
pub fn accent(settings: &Settings, desktop: &DesktopLook) -> Color32 {
    let [r, g, b] = desktop.accent.filter(|_| settings.system_accent).unwrap_or(settings.accent);
    Color32::from_rgb(r, g, b)
}

pub fn apply(ctx: &egui::Context, settings: &Settings, desktop: &DesktopLook) {
    let opacity = if settings.translucent { settings.opacity } else { 1.0 };
    let look = Look { accent: accent(settings, desktop), opacity };
    ctx.data_mut(|d| d.insert_temp(look_id(), look));
    ctx.set_visuals_of(egui::Theme::Dark, visuals(&Palette::new(true, look)));
    ctx.set_visuals_of(egui::Theme::Light, visuals(&Palette::new(false, look)));
    ctx.set_theme(match (settings.theme, desktop.dark) {
        (Theme::Dark, _) | (Theme::System, Some(true)) => egui::ThemePreference::Dark,
        (Theme::Light, _) | (Theme::System, Some(false)) => egui::ThemePreference::Light,
        (Theme::System, None) => egui::ThemePreference::System,
    });
    ctx.set_zoom_factor(settings.ui_scale);
    // Ctrl +/−/0 are Ferrox's own Zoom actions (they keep the setting in step); egui's built-in
    // keyboard zoom would change the scale a second time, behind the setting's back.
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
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
        s.button_padding = vec2(12.0, 5.0);
        s.interact_size.y = 30.0;
        s.menu_margin = Margin::same(6);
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
    v.panel_fill = Color32::TRANSPARENT;
    v.window_fill = p.popup;
    v.faint_bg_color = p.hover;
    let field = solid(p.control, p.popup);
    v.extreme_bg_color = field;
    v.text_edit_bg_color = Some(field);
    v.override_text_color = Some(p.text);
    v.weak_text_color = Some(p.text3);
    v.hyperlink_color = p.accent;
    v.selection.bg_fill = p.accent.gamma_multiply(if p.dark { 0.40 } else { 0.28 });
    v.selection.stroke = Stroke::new(1.5, p.accent);
    v.window_corner_radius = CornerRadius::same(RADIUS + 4);
    v.menu_corner_radius = CornerRadius::same(RADIUS);
    v.window_stroke = Stroke::new(1.0, if p.dark { white(0.10) } else { black(0.10) });
    let shadow = Shadow { offset: [0, 8], blur: 32, spread: 0, color: Color32::from_black_alpha(if p.dark { 120 } else { 45 }) };
    v.window_shadow = shadow;
    v.popup_shadow = Shadow { offset: [0, 6], blur: 20, ..shadow };
    v.slider_trailing_fill = true;
    v.handle_shape = egui::style::HandleShape::Circle;
    v.indent_has_left_vline = false;

    let w = &mut v.widgets;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.divider);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    w.noninteractive.bg_fill = p.popup;
    w.noninteractive.weak_bg_fill = p.popup;
    let control = solid(if p.dark { white(0.07) } else { Color32::WHITE }, p.popup);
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
        s.corner_radius = CornerRadius::same(RADIUS_SM - 1);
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

/// Inal Sans (bundled), or with `desktop_font` the desktop's own interface font, in a regular and a
/// semibold weight, with egui's fonts behind for the characters they lack.
pub fn install_fonts(ctx: &egui::Context, desktop_font: bool) {
    let mut fonts = egui::FontDefinitions::default();
    let fallbacks = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mut strong = fallbacks;
    let (regular, semibold) = desktop_font.then(load_desktop_font).flatten().unwrap_or_else(|| {
        (
            egui::FontData::from_static(include_bytes!("../../assets/fonts/InalSans-Regular.ttf")),
            egui::FontData::from_static(include_bytes!("../../assets/fonts/InalSans-SemiBold.ttf")),
        )
    });
    fonts.font_data.insert("ui".into(), Arc::new(regular));
    fonts.font_data.insert("ui-strong".into(), Arc::new(semibold));
    fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "ui".into());
    strong.insert(0, "ui-strong".into());
    fonts.families.insert(strong_family(), strong);
    ctx.set_fonts(fonts);
}

fn load_desktop_font() -> Option<(egui::FontData, egui::FontData)> {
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

/// Where a selected row meets selected neighbours: a run of them is drawn as one block.
#[derive(Debug, Clone, Copy, Default)]
pub struct Joins {
    pub up: bool,
    pub down: bool,
}

/// A selected row: the neutral fill and, on its left edge, the accent pill (Fluent's list selection).
/// `rect` is the whole row; rows of a run touch, and the pill runs on through them.
pub fn paint_selection(painter: &egui::Painter, rect: Rect, p: &Palette, focused: bool, joins: Joins) {
    const GAP: f32 = 1.0;
    let r = RADIUS_SM - 2;
    let (top, bottom) = (rect.min.y + if joins.up { 0.0 } else { GAP }, rect.max.y - if joins.down { 0.0 } else { GAP });
    let fill = Rect::from_x_y_ranges(rect.x_range(), top..=bottom);
    let corners = CornerRadius {
        nw: if joins.up { 0 } else { r },
        ne: if joins.up { 0 } else { r },
        sw: if joins.down { 0 } else { r },
        se: if joins.down { 0 } else { r },
    };
    painter.rect_filled(fill, corners, if focused { p.selection } else { p.selection.gamma_multiply(0.6) });
    if focused {
        const INSET: f32 = 8.0;
        let pill_top = if joins.up { rect.min.y } else { rect.min.y + INSET };
        let pill_bottom = if joins.down { rect.max.y } else { rect.max.y - INSET };
        let pill = Rect::from_x_y_ranges(rect.min.x..=rect.min.x + 3.0, pill_top..=pill_bottom);
        let pr = CornerRadius {
            nw: if joins.up { 0 } else { 2 },
            ne: if joins.up { 0 } else { 2 },
            sw: if joins.down { 0 } else { 2 },
            se: if joins.down { 0 } else { 2 },
        };
        painter.rect_filled(pill, pr, p.accent);
    }
}

/// The chosen item of a strip (tab, sidebar place): a raised pill with a hairline edge and, on light,
/// a faint shadow under it.
pub fn paint_lens(painter: &egui::Painter, rect: Rect, p: &Palette, radius: u8) {
    if !p.dark {
        let shadow = Shadow { offset: [0, 1], blur: 4, spread: 0, color: black(0.08) };
        painter.add(shadow.as_shape(rect, radius));
    }
    painter.rect(rect, radius, p.lens, Stroke::new(1.0, p.lens_border), StrokeKind::Inside);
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

fn with_alpha(c: Color32, alpha: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (alpha * 255.0).round() as u8)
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

/// The colour of a role in highlighted code: calm, readable tones in the spirit of GitHub's light
/// theme and One Dark, with plain text and punctuation from the palette.
pub fn syntax(token: ferrox_core::highlight::Token, p: &Palette) -> Color32 {
    use ferrox_core::highlight::Token::*;
    let (light, dark) = match token {
        Plain => return p.text,
        Punctuation | Operator => return p.text2,
        Comment => (0x6E7781, 0x7F8794),
        String => (0x0A3069, 0x98C379),
        Number | Constant => (0x0550AE, 0xD19A66),
        Keyword => (0xCF222E, 0xC678DD),
        Function => (0x8250DF, 0x61AFEF),
        Type => (0x953800, 0xE5C07B),
        Tag | Inserted => (0x116329, 0x7FBF7F),
        Attribute => (0x0550AE, 0x56B6C2),
        Heading | Link => return p.accent,
        Emphasis => return p.text,
        Deleted => (0x82071E, 0xE06C75),
    };
    rgb(if p.dark { dark } else { light })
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

    #[test]
    fn solid_window_is_opaque_and_translucent_is_not() {
        let accent = rgb(0x3584E4);
        assert_eq!(Palette::new(true, Look { accent, opacity: 1.0 }).shell.a(), 255);
        assert!(Palette::new(true, Look { accent, opacity: 0.84 }).shell.a() < 255);
    }
}
