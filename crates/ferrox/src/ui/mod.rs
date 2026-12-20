//! The window's layout. Each part is a module that draws from the app's state and queues `Cmd`s.
//!
//! ```text
//! ┌ title bar: sidebar toggle · tabs · + ··························· – □ × ┐
//! │ address row: ← → ↑ ⟳  [ ⌂ › Home › Projects            ]  [ 🔍 Search ] │
//! │ sidebar      ╭ card ─────────────────────────────────────────────────╮ │
//! │  Home        │ command bar: New ▾ ✂ ⧉ 📋 ✎ 🗑 ⓘ …        Sort ▾ View ▾ ▯ │ │
//! │  Places      │ the folder (details or grid), one or two panes │ preview│ │
//! │  Drives      │ status: 12 items · 1 selected                          │ │
//! │  ⚙ Settings  ╰───────────────────────────────────────────────────────╯ │
//! └──────────────────────────────────────────────────────────────────────────┘
//! ```

pub mod address;
mod code_view;
mod commandbar;
pub mod dialogs;
mod dnd;
pub mod files;
mod form;
pub mod icons;
pub mod menus;
mod pdf_view;
pub mod peek;
mod player;
pub mod preview;
mod settings;
mod sidebar;
mod status;
pub mod storage;
mod tabs;
pub mod theme;
mod toolbar;
pub mod update;
mod window;

use eframe::egui::{self, Frame, Margin};

use crate::app::{Cmd, FerroxApp};
use crate::worker::Thumbnails;
use theme::Palette;

/// Drag-and-drop payload inside the app: the paths being dragged.
#[derive(Clone)]
pub struct DragPaths(pub Vec<std::path::PathBuf>);

pub fn draw(app: &mut FerroxApp, ui: &mut egui::Ui) {
    let p = Palette::of(ui.ctx());
    let own_frame = app.own_frame;
    files::set_scroll_speed(ui.ctx(), app.settings.scroll_speed);
    window::background(ui, &p, own_frame);

    egui::Panel::top("titlebar")
        .frame(Frame::new().inner_margin(Margin { left: 6, right: 0, top: 0, bottom: 0 }))
        .exact_size(theme::TITLEBAR_H)
        .show_separator_line(false)
        .show(ui, |ui| tabs::show(app, ui, own_frame));
    egui::Panel::top("address")
        .frame(Frame::new().inner_margin(Margin { left: 8, right: 8, top: 2, bottom: 8 }))
        .show_separator_line(false)
        .show(ui, |ui| toolbar::show(app, ui));
    if app.settings.show_sidebar {
        egui::Panel::left("sidebar")
            .resizable(true)
            .default_size(224.0)
            .size_range(170.0..=380.0)
            .frame(Frame::new().inner_margin(Margin { left: 6, right: 6, top: 0, bottom: 8 }))
            .show_separator_line(false)
            .show(ui, |ui| sidebar::show(app, ui));
    }
    let left = if app.settings.show_sidebar { 0 } else { 8 };
    egui::CentralPanel::default()
        .frame(Frame::new().inner_margin(Margin { left, right: 8, top: 0, bottom: 8 }))
        .show(ui, |ui| card(app, ui, &p));

    dnd::ghost(ui.ctx());
    update::tick(app, ui.ctx());
    peek::show(app, ui.ctx());
    dialogs::show(app, ui.ctx());
    toasts(app, ui.ctx(), &p);
    paint_theme_fade(ui.ctx());
    if own_frame {
        window::resize_edges(ui.ctx());
    }
}

// ── theme change ────────────────────────────────────────────────────────────────────────────
//
// egui can't blend two themes, so a change of theme is dissolved instead: the window's old colour
// is laid over the new look and fades away in a quarter of a second.

const THEME_FADE: f64 = 0.25;

#[derive(Clone, Copy)]
struct ThemeFade {
    start: f64,
    color: egui::Color32,
    radius: u8,
}

/// Call just before the theme changes: remembers the window's colour now.
pub fn start_theme_fade(ctx: &egui::Context, own_frame: bool) {
    let p = Palette::of(ctx);
    // The colour behind everything, made solid so the old look covers the new one fully at first.
    let color =
        theme::solid(p.shell, if p.dark { egui::Color32::from_rgb(0x20, 0x20, 0x20) } else { egui::Color32::from_rgb(0xF3, 0xF3, 0xF3) });
    let fade = ThemeFade { start: ctx.input(|i| i.time), color, radius: window::corner(ctx, own_frame) };
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("theme-fade"), fade));
}

fn paint_theme_fade(ctx: &egui::Context) {
    let id = egui::Id::unique("theme-fade");
    let Some(fade) = ctx.data(|d| d.get_temp::<ThemeFade>(id)) else { return };
    let t = ((ctx.input(|i| i.time) - fade.start) / THEME_FADE) as f32;
    if t >= 1.0 {
        ctx.data_mut(|d| d.remove::<ThemeFade>(id));
        return;
    }
    // Eased: quick to begin clearing, gentle at the end.
    let left = 1.0 - egui::emath::easing::cubic_out(t.clamp(0.0, 1.0));
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, id));
    painter.rect_filled(ctx.content_rect(), egui::CornerRadius::same(fade.radius), fade.color.gamma_multiply(left));
    ctx.request_repaint();
}

/// The rounded surface the files sit on, with its command bar, status bar and preview pane.
fn card(app: &mut FerroxApp, ui: &mut egui::Ui, p: &Palette) {
    let rect = ui.max_rect();
    ui.painter().rect(rect, theme::RADIUS, p.card, egui::Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    ui.visuals_mut().widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, p.divider);
    if app.tab().storage.is_some() {
        egui::CentralPanel::default().frame(Frame::new()).show(ui, |ui| storage::show(app, ui));
        return;
    }

    egui::Panel::top("commandbar")
        .frame(Frame::new().inner_margin(Margin::symmetric(8, 6)))
        .show_separator_line(true)
        .show(ui, |ui| commandbar::show(app, ui));
    egui::Panel::bottom("status")
        .frame(Frame::new().inner_margin(Margin::symmetric(12, 0)))
        .exact_size(30.0)
        .show_separator_line(false)
        .show(ui, |ui| status::show(app, ui));
    if app.settings.show_preview {
        egui::Panel::right("preview")
            .resizable(true)
            .default_size(300.0)
            .size_range(220.0..=640.0)
            .frame(Frame::new().inner_margin(Margin::same(12)))
            .show(ui, |ui| preview::show_pane(app, ui));
    }
    egui::CentralPanel::default()
        .frame(Frame::new().inner_margin(Margin { left: 4, right: 4, top: 0, bottom: 0 }))
        .show(ui, |ui| panes(app, ui));
}

/// What a folder view needs from the app besides its own pane.
pub struct ViewCtx<'a> {
    pub settings: &'a ferrox_core::Settings,
    pub thumbs: &'a mut Thumbnails,
    pub cut: Option<&'a [std::path::PathBuf]>,
    pub queue: &'a mut Vec<Cmd>,
    pub active: bool,
    pub index: usize,
    pub has_clipboard: bool,
    pub dual: bool,
}

fn panes(app: &mut FerroxApp, ui: &mut egui::Ui) {
    let FerroxApp { tabs, active_tab, settings, thumbs, clipboard, queue, .. } = app;
    let tab = &mut tabs[*active_tab];
    let cut = clipboard.as_ref().filter(|c| c.cut).map(|c| c.paths.as_slice());
    let has_clipboard = clipboard.is_some();
    let n = tab.panes.len();
    let active = tab.active;
    if n == 1 {
        let mut v = ViewCtx { settings, thumbs, cut, queue, active: true, index: 0, has_clipboard, dual: false };
        files::show(ui, &mut tab.panes[0], &mut v);
        return;
    }
    let divider = Palette::of(ui.ctx()).divider;
    ui.columns(n, |cols| {
        for (i, (col, pane)) in cols.iter_mut().zip(tab.panes.iter_mut()).enumerate() {
            if i > 0 {
                let r = col.max_rect();
                col.painter().vline(r.min.x - 4.0, r.y_range(), egui::Stroke::new(1.0, divider));
            }
            let mut v = ViewCtx { settings, thumbs, cut, queue: &mut *queue, active: i == active, index: i, has_clipboard, dual: true };
            files::show(col, pane, &mut v);
        }
    });
}

fn toasts(app: &mut FerroxApp, ctx: &egui::Context, p: &Palette) {
    if app.toasts.is_empty() {
        return;
    }
    egui::Area::new(egui::Id::unique("toasts"))
        .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -52.0))
        .order(egui::Order::Foreground)
        .interactable(false)
        .show(ctx, |ui| {
            for (text, _) in app.toasts.iter().rev().take(3) {
                Frame::popup(ui.style()).corner_radius(theme::RADIUS).inner_margin(Margin::symmetric(14, 10)).show(ui, |ui| {
                    ui.set_max_width(520.0);
                    ui.label(egui::RichText::new(text).color(p.text));
                });
                ui.add_space(6.0);
            }
        });
}
