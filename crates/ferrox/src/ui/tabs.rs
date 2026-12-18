//! The title bar: sidebar toggle, the tabs, a new-tab button, and (with our own frame) the drag
//! area and window buttons. Middle-click closes a tab; a drop on a tab moves (Ctrl: copies) into
//! its folder.

use eframe::egui::{self, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use ferrox_fs::jobs::TransferMode;

use super::DragPaths;
use super::icons::{Glyph, icon_button, paint_glyph};
use super::theme::{self, Palette};
use super::window;
use crate::actions::Action;
use crate::app::{Cmd, FerroxApp};

const TAB_H: f32 = 32.0;

pub fn show(app: &mut FerroxApp, ui: &mut egui::Ui, own_frame: bool) {
    let p = Palette::of(ui.ctx());
    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        if icon_button(ui, Glyph::Sidebar, "Sidebar (Ctrl+B)", true).clicked() {
            app.queue.push(Cmd::Run(Action::ToggleSidebar));
        }
        ui.add_space(2.0);

        let reserved = 40.0 + if own_frame { window::CONTROLS_W + 40.0 } else { 0.0 };
        let room = (ui.available_width() - reserved).max(120.0);
        let width = (room / app.tabs.len() as f32 - 4.0).clamp(96.0, 230.0);
        let closable = app.tabs.len() > 1;
        for i in 0..app.tabs.len() {
            tab(app, ui, &p, i, width, closable);
        }
        if new_tab_button(ui, &p).clicked() {
            app.queue.push(Cmd::Run(Action::NewTab));
        }

        if own_frame {
            let rest = ui.available_rect_before_wrap();
            let drag = Rect::from_min_max(rest.min, pos2(rest.max.x - window::CONTROLS_W, rest.max.y));
            window::drag_area(ui, drag);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                window::controls(ui, &p);
            });
        }
    });
}

fn tab(app: &mut FerroxApp, ui: &mut egui::Ui, p: &Palette, i: usize, width: f32, closable: bool) {
    let tab = &app.tabs[i];
    let active = i == app.active_tab;
    let title = tab.panes.iter().map(|p| p.title()).collect::<Vec<_>>().join("  ·  ");
    let (rect, resp) = ui.allocate_exact_size(vec2(width, TAB_H), Sense::click());
    if active {
        theme::paint_lens(ui.painter(), rect, p, theme::RADIUS);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, theme::RADIUS, p.hover);
    }

    let icon = Rect::from_center_size(pos2(rect.min.x + 18.0, rect.center().y), vec2(15.0, 15.0));
    let glyph = if tab.pane().is_trash() { Glyph::Trash } else { Glyph::Folder };
    paint_glyph(ui.painter(), icon, glyph, if active { p.accent } else { p.text2 });

    let close_rect = Rect::from_center_size(rect.right_center() - vec2(16.0, 0.0), vec2(22.0, 22.0));
    let show_close = closable && (resp.hovered() || active);
    let text_right = if show_close { close_rect.min.x - 4.0 } else { rect.max.x - 10.0 };
    let text_rect = Rect::from_min_max(pos2(icon.max.x + 8.0, rect.min.y), pos2(text_right, rect.max.y));
    let color = if active { p.text } else { p.text2 };
    let mut job = egui::text::LayoutJob::simple_singleline(title, theme::body(13.0), color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(text_rect.width().max(1.0));
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    ui.painter().galley(pos2(text_rect.min.x, rect.center().y - galley.size().y / 2.0), galley, color);

    let close = closable && {
        let c = ui.interact(close_rect, egui::Id::unique(("tab-close", i)), Sense::click());
        if show_close {
            if c.hovered() {
                ui.painter().rect_filled(close_rect, 4.0, p.hover);
            }
            paint_glyph(ui.painter(), close_rect.shrink(6.0), Glyph::Close, p.text2);
        }
        c.clicked()
    };
    if close || resp.middle_clicked() {
        app.queue.push(Cmd::CloseTabAt(i));
    } else if resp.clicked() {
        app.queue.push(Cmd::ActivateTab(i));
    }
    let tip = tab.pane().dir().map(|d| d.display().to_string()).unwrap_or_else(|| tab.pane().title());
    let resp = resp.on_hover_text(tip);
    if let (Some(payload), Some(dir)) = (resp.dnd_release_payload::<DragPaths>(), tab.pane().dir()) {
        let mode = if ui.input(|i| i.modifiers.ctrl) { TransferMode::Copy } else { TransferMode::Move };
        app.queue.push(Cmd::Transfer { sources: payload.0.clone(), dest: dir.to_path_buf(), mode });
    } else if resp.dnd_hover_payload::<DragPaths>().is_some() {
        ui.painter().rect_stroke(rect, theme::RADIUS, Stroke::new(1.5, p.accent), StrokeKind::Inside);
    }
}

/// The round "+" after the tabs.
fn new_tab_button(ui: &mut egui::Ui, p: &Palette) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(32.0, TAB_H), Sense::click());
    let fill = if resp.is_pointer_button_down_on() {
        p.pressed
    } else if resp.hovered() {
        p.lens
    } else {
        p.control
    };
    ui.painter().circle_filled(rect.center(), 13.0, fill);
    paint_glyph(ui.painter(), Rect::from_center_size(rect.center(), vec2(15.0, 15.0)), Glyph::Plus, p.text2);
    resp.on_hover_text("New tab (Ctrl+T)")
}
