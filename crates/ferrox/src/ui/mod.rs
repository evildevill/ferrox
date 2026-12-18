//! The window's layout. Each part is a module that draws from the app's state and queues `Cmd`s.

pub mod dialogs;
pub mod files;
pub mod icons;
pub mod menus;
pub mod preview;
mod sidebar;
mod status;
mod tabs;
pub mod theme;
mod toolbar;

use eframe::egui;

use crate::app::{Cmd, FerroxApp};
use crate::worker::Thumbnails;

/// Drag-and-drop payload inside the app: the paths being dragged.
#[derive(Clone)]
pub struct DragPaths(pub Vec<std::path::PathBuf>);

pub fn draw(app: &mut FerroxApp, ui: &mut egui::Ui) {
    let bar = egui::Frame::new().fill(ui.visuals().window_fill).inner_margin(egui::Margin::symmetric(8, 4));
    egui::Panel::top("tabs").frame(bar).show_separator_line(false).show(ui, |ui| tabs::show(app, ui));
    egui::Panel::top("toolbar").frame(bar).show(ui, |ui| toolbar::show(app, ui));
    egui::Panel::bottom("status").frame(bar).show(ui, |ui| status::show(app, ui));
    if app.settings.show_sidebar {
        egui::Panel::left("sidebar")
            .resizable(true)
            .default_size(210.0)
            .size_range(150.0..=400.0)
            .frame(egui::Frame::new().fill(ui.visuals().window_fill).inner_margin(egui::Margin::symmetric(6, 8)))
            .show(ui, |ui| sidebar::show(app, ui));
    }
    if app.settings.show_preview {
        egui::Panel::right("preview")
            .resizable(true)
            .default_size(300.0)
            .size_range(200.0..=700.0)
            .frame(egui::Frame::new().fill(ui.visuals().window_fill).inner_margin(egui::Margin::same(10)))
            .show(ui, |ui| preview::show_pane(app, ui));
    }
    egui::CentralPanel::default().frame(egui::Frame::new().fill(ui.visuals().panel_fill)).show(ui, |ui| panes(app, ui));
    dialogs::show(app, ui.ctx());
    toasts(app, ui.ctx());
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
    ui.columns(n, |cols| {
        for (i, (col, pane)) in cols.iter_mut().zip(tab.panes.iter_mut()).enumerate() {
            let mut v = ViewCtx { settings, thumbs, cut, queue: &mut *queue, active: i == active, index: i, has_clipboard, dual: true };
            files::show(col, pane, &mut v);
        }
    });
}

fn toasts(app: &mut FerroxApp, ctx: &egui::Context) {
    if app.toasts.is_empty() {
        return;
    }
    egui::Area::new(egui::Id::unique("toasts"))
        .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -48.0))
        .order(egui::Order::Foreground)
        .interactable(false)
        .show(ctx, |ui| {
            for (text, _) in app.toasts.iter().rev().take(3) {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(520.0);
                    ui.label(text);
                });
            }
        });
}
