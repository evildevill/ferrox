//! Colours and spacing. Dark and light share one shape; the accent colour comes from settings.

use eframe::egui::{self, Color32, CornerRadius, Stroke, Visuals};
use ferrox_core::{Settings, Theme};

pub fn accent(settings: &Settings) -> Color32 {
    let [r, g, b] = settings.accent;
    Color32::from_rgb(r, g, b)
}

pub fn apply(ctx: &egui::Context, settings: &Settings) {
    let accent = accent(settings);
    ctx.set_visuals_of(egui::Theme::Dark, visuals(true, accent));
    ctx.set_visuals_of(egui::Theme::Light, visuals(false, accent));
    ctx.set_theme(match settings.theme {
        Theme::System => egui::ThemePreference::System,
        Theme::Dark => egui::ThemePreference::Dark,
        Theme::Light => egui::ThemePreference::Light,
    });
    ctx.set_zoom_factor(settings.ui_scale);
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8.0, 4.0);
        style.spacing.button_padding = egui::vec2(8.0, 4.0);
        style.spacing.interact_size.y = 26.0;
        style.spacing.menu_margin = egui::Margin::same(6);
        style.interaction.tooltip_delay = 0.4;
        for (_, font) in style.text_styles.iter_mut() {
            font.size = (font.size + 0.5).round();
        }
    });
}

fn visuals(dark: bool, accent: Color32) -> Visuals {
    let mut v = if dark { Visuals::dark() } else { Visuals::light() };
    let (bg, panel, faint, extreme, text) = if dark {
        (rgb(0x1C1D21), rgb(0x232429), rgb(0x2B2D33), rgb(0x16171A), rgb(0xE4E5E9))
    } else {
        (rgb(0xFAFAFB), rgb(0xF1F1F4), rgb(0xE6E7EB), rgb(0xFFFFFF), rgb(0x1E1F24))
    };
    v.window_fill = panel;
    v.panel_fill = bg;
    v.faint_bg_color = faint;
    v.extreme_bg_color = extreme;
    v.override_text_color = Some(text);
    v.hyperlink_color = accent;
    v.selection.bg_fill = accent.linear_multiply(if dark { 0.45 } else { 0.30 });
    v.selection.stroke = Stroke::new(1.0, accent);
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(8);
    v.window_stroke = Stroke::new(1.0, if dark { rgb(0x34363D) } else { rgb(0xD9DAE0) });
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open, &mut v.widgets.noninteractive] {
        w.corner_radius = CornerRadius::same(6);
    }
    v.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    v.widgets.inactive.bg_fill = faint;
    v.widgets.hovered.weak_bg_fill = faint;
    v.widgets.hovered.bg_stroke = Stroke::NONE;
    v.widgets.active.weak_bg_fill = accent.linear_multiply(0.35);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, if dark { rgb(0x2E3036) } else { rgb(0xE1E2E7) });
    v
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}
