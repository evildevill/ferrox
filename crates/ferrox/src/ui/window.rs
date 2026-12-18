//! Ferrox's own window frame (the default; Settings can hand it back to the window manager):
//! the rounded background, resizing from the edges, dragging by the title bar, and the
//! minimise / maximise / close buttons.

use eframe::egui::{self, Color32, CornerRadius, CursorIcon, Rect, ResizeDirection, Sense, Stroke, StrokeKind, ViewportCommand, vec2};

use super::icons::{Glyph, paint_glyph};
use super::theme::Palette;

const CORNER: u8 = 10;
const EDGE: f32 = 6.0;

fn maximized(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false))
}

/// The window's background: rounded with a hairline edge when we draw the frame and it floats.
pub fn background(ui: &egui::Ui, p: &Palette, own_frame: bool) {
    let rect = ui.ctx().content_rect();
    let floating = own_frame && !maximized(ui.ctx());
    let (radius, stroke) = if floating {
        (CORNER, Stroke::new(1.0, if p.dark { Color32::from_white_alpha(28) } else { Color32::from_black_alpha(40) }))
    } else {
        (0, Stroke::NONE)
    };
    ui.painter().rect(rect, CornerRadius::same(radius), p.shell, stroke, StrokeKind::Inside);
}

/// Resizing from the window's edges and corners; call after everything else is drawn so the
/// cursor shape wins.
pub fn resize_edges(ctx: &egui::Context) {
    if maximized(ctx) {
        return;
    }
    let rect = ctx.content_rect();
    let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else { return };
    let (l, r, t, b) = (pos.x < rect.min.x + EDGE, pos.x > rect.max.x - EDGE, pos.y < rect.min.y + EDGE, pos.y > rect.max.y - EDGE);
    use ResizeDirection::*;
    let (dir, cursor) = match (l, r, t, b) {
        (true, _, true, _) => (NorthWest, CursorIcon::ResizeNorthWest),
        (_, true, true, _) => (NorthEast, CursorIcon::ResizeNorthEast),
        (true, _, _, true) => (SouthWest, CursorIcon::ResizeSouthWest),
        (_, true, _, true) => (SouthEast, CursorIcon::ResizeSouthEast),
        (true, ..) => (West, CursorIcon::ResizeWest),
        (_, true, ..) => (East, CursorIcon::ResizeEast),
        (_, _, true, _) => (North, CursorIcon::ResizeNorth),
        (.., true) => (South, CursorIcon::ResizeSouth),
        _ => return,
    };
    ctx.set_cursor_icon(cursor);
    if ctx.input(|i| i.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
    }
}

/// The empty part of the title bar: drag moves the window, a double click maximises it.
pub fn drag_area(ui: &mut egui::Ui, rect: Rect) {
    let resp = ui.interact(rect, egui::Id::unique("titlebar-drag"), Sense::click_and_drag());
    if resp.double_clicked() {
        let max = maximized(ui.ctx());
        ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!max));
    } else if resp.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
}

/// Minimise, maximise/restore and close, right-aligned in the title bar.
pub fn controls(ui: &mut egui::Ui, p: &Palette) {
    let max = maximized(ui.ctx());
    let ctx = ui.ctx().clone();
    if control(ui, p, Glyph::Close, "Close", true).clicked() {
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }
    let (glyph, tip) = if max { (Glyph::Restore, "Restore") } else { (Glyph::Maximize, "Maximise") };
    if control(ui, p, glyph, tip, false).clicked() {
        ctx.send_viewport_cmd(ViewportCommand::Maximized(!max));
    }
    if control(ui, p, Glyph::Minimize, "Minimise", false).clicked() {
        ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
    }
}

/// Width taken by [`controls`].
pub const CONTROLS_W: f32 = 3.0 * 46.0;

fn control(ui: &mut egui::Ui, p: &Palette, glyph: Glyph, tip: &str, close: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(46.0, ui.available_height()), Sense::click());
    let hot = resp.hovered();
    let (fill, color) = match (hot, close) {
        (true, true) => (Color32::from_rgb(0xC4, 0x2B, 0x1C), Color32::WHITE),
        (true, false) => (if resp.is_pointer_button_down_on() { p.pressed } else { p.hover }, p.text),
        _ => (Color32::TRANSPARENT, p.text2),
    };
    // The close button follows the window's rounded corner.
    let radius = if close && !maximized(ui.ctx()) { CornerRadius { ne: CORNER, ..Default::default() } } else { CornerRadius::ZERO };
    ui.painter().rect_filled(rect, radius, fill);
    paint_glyph(ui.painter(), Rect::from_center_size(rect.center(), vec2(11.0, 11.0)), glyph, color);
    resp.on_hover_text(tip)
}
