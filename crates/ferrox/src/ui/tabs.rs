//! The title bar: sidebar toggle, the tabs, a new-tab button, and (with our own frame) the drag
//! area and window buttons. Middle-click closes a tab; a drop on a tab moves (Ctrl: copies) into
//! its folder.

use eframe::egui::{self, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use ferrox_core::Theme;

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
        if own_frame {
            ui.spacing_mut().item_spacing.x = 0.0;
            window::controls(ui, &p);
            ui.spacing_mut().item_spacing.x = 4.0;
        }
        if icon_button(ui, Glyph::Sidebar, "Sidebar (Ctrl+B)", true).clicked() {
            app.queue.push(Cmd::Run(Action::ToggleSidebar));
        }
        ui.add_space(2.0);

        let reserved = 40.0 + SWITCH_W + 16.0 + if own_frame { 60.0 } else { 0.0 };
        let room = (ui.available_width() - reserved).max(120.0);
        let width = (room / app.tabs.len() as f32 - 4.0).clamp(96.0, 230.0);
        let closable = app.tabs.len() > 1;
        for i in 0..app.tabs.len() {
            tab(app, ui, &p, i, width, closable);
        }
        if new_tab_button(ui, &p).clicked() {
            app.queue.push(Cmd::Run(Action::NewTab));
        }

        // The theme switch at the right end; the space before it drags the window.
        let rest = ui.available_rect_before_wrap();
        let switch = Rect::from_center_size(pos2(rest.max.x - 12.0 - SWITCH_W / 2.0, rest.center().y), vec2(SWITCH_W, SWITCH_H));
        if own_frame {
            window::drag_area(ui, Rect::from_min_max(rest.min, pos2(switch.min.x - 8.0, rest.max.y)));
        }
        if theme_switch(ui, &p, switch).clicked() {
            let to = if p.dark { Theme::Light } else { Theme::Dark };
            super::start_theme_fade(ui.ctx(), app.own_frame);
            app.settings.theme = to;
            app.queue.push(Cmd::SettingsChanged);
        }
    });
}

const SWITCH_W: f32 = 58.0;
const SWITCH_H: f32 = 28.0;

/// Light or dark: a pill with a sun and a moon, and a knob that slides to the one in effect.
fn theme_switch(ui: &mut egui::Ui, p: &Palette, rect: Rect) -> egui::Response {
    let resp = ui.interact(rect, egui::Id::unique("theme-switch"), Sense::click());
    let resp = resp.on_hover_text(if p.dark { "Switch to light mode" } else { "Switch to dark mode" });
    let t = ui.ctx().animate_bool_with_time_and_easing(resp.id, p.dark, 0.28, egui::emath::easing::cubic_in_out);
    let painter = ui.painter();
    let radius = egui::CornerRadius::same((SWITCH_H / 2.0) as u8);
    let track = if resp.hovered() { p.lens } else { p.control };
    painter.rect(rect, radius, track, Stroke::new(1.0, p.border), StrokeKind::Inside);

    // The knob, with a soft shadow, over the sun (0) or the moon (1).
    let r = SWITCH_H / 2.0 - 3.0;
    let left = pos2(rect.min.x + 3.0 + r, rect.center().y);
    let right = pos2(rect.max.x - 3.0 - r, rect.center().y);
    let knob = left.lerp(right, t);
    let knob_fill = if p.dark { egui::Color32::from_rgb(0x3A, 0x3A, 0x40) } else { egui::Color32::WHITE };
    painter.circle_filled(knob + vec2(0.0, 1.0), r + 0.5, egui::Color32::from_black_alpha(if p.dark { 70 } else { 34 }));
    painter.circle_filled(knob, r, knob_fill);

    // The icons: the active one bright on the knob, the other quiet on the track.
    let sun = egui::Color32::from_rgb(0xF5, 0xA6, 0x23);
    let moon = egui::Color32::from_rgb(0xA8, 0xB4, 0xFF);
    let icon = |at: egui::Pos2, glyph, active: f32, color: egui::Color32| {
        let c = p.text3.lerp_to_gamma(color, active);
        paint_glyph(painter, Rect::from_center_size(at, vec2(13.0, 13.0)), glyph, c);
    };
    icon(left, Glyph::Sun, 1.0 - t, sun);
    icon(right, Glyph::Moon, t, moon);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

fn tab(app: &mut FerroxApp, ui: &mut egui::Ui, p: &Palette, i: usize, width: f32, closable: bool) {
    let tab = &app.tabs[i];
    let active = i == app.active_tab;
    let title = if tab.storage.is_some() {
        "Storage".to_string()
    } else {
        tab.panes.iter().map(|p| app.pane_title(p)).collect::<Vec<_>>().join("  ·  ")
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(width, TAB_H), Sense::click());
    if active {
        theme::paint_lens(ui.painter(), rect, p, theme::RADIUS);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, theme::RADIUS, p.hover);
    }

    let icon = Rect::from_center_size(pos2(rect.min.x + 18.0, rect.center().y), vec2(15.0, 15.0));
    let glyph = if tab.storage.is_some() {
        Glyph::Storage
    } else if tab.pane().is_trash() {
        Glyph::Trash
    } else if tab.pane().archive().is_some() {
        Glyph::FileArchive
    } else {
        Glyph::Folder
    };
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
    let title = tab.pane().title();
    let resp = resp.on_hover_text(&title);
    // Files held over a tab switch to it, to be dropped in its view; let go at once, they go
    // into its folder.
    if let Some(dir) = tab.pane().dir() {
        let t = super::dnd::target(ui, &resp, rect, f32::from(theme::RADIUS), super::dnd::Glow::Fill, dir, &title);
        if let Some(cmd) = t.drop {
            app.queue.push(cmd);
        } else if resp.dnd_hover_payload::<DragPaths>().is_some() && i != app.active_tab {
            let (wait, switch) = super::dnd::spring(ui.ctx(), resp.id, super::dnd::SPRING_TAB);
            super::dnd::paint_spring(ui, rect, wait);
            if switch {
                app.queue.push(Cmd::ActivateTab(i));
            }
        }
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
