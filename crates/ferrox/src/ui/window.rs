//! Ferrox's own window frame (the default; Settings can hand it back to the window manager):
//! the rounded background, resizing from the edges, dragging by the title bar, and the
//! minimise / maximise / close buttons.

use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, Rect, ResizeDirection, Sense, Stroke, StrokeKind, ViewportCommand, pos2, vec2,
};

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
    let radius = corner(ui.ctx(), own_frame);
    let stroke = if radius > 0 {
        Stroke::new(1.0, if p.dark { Color32::from_white_alpha(28) } else { Color32::from_black_alpha(40) })
    } else {
        Stroke::NONE
    };
    ui.painter().rect(rect, CornerRadius::same(radius), p.shell, stroke, StrokeKind::Inside);
}

/// The window's corner radius: rounded while it floats in our own frame, square otherwise.
pub fn corner(ctx: &egui::Context, own_frame: bool) -> u8 {
    if own_frame && !maximized(ctx) { CORNER } else { 0 }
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

/// macOS's traffic lights at the left of the title bar: close, minimise, zoom. Their symbols show
/// while the pointer is over the group; they turn grey while the window is in the background.
pub fn controls(ui: &mut egui::Ui, p: &Palette) {
    const LIGHT: f32 = 12.0;
    const GAP: f32 = 8.0;
    let (rect, _) = ui.allocate_exact_size(vec2(CONTROLS_W, ui.available_height()), Sense::hover());
    let ctx = ui.ctx().clone();
    let group = Rect::from_center_size(rect.center(), vec2(3.0 * LIGHT + 2.0 * GAP + 8.0, LIGHT + 10.0));
    let near = ui.rect_contains_pointer(group);
    let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
    let max = maximized(&ctx);
    let lights = [
        (Color32::from_rgb(0xFF, 0x5F, 0x57), Color32::from_rgb(0xE0, 0x44, 0x3E), Glyph::Close, "Close"),
        (Color32::from_rgb(0xFE, 0xBC, 0x2E), Color32::from_rgb(0xDE, 0xA1, 0x23), Glyph::Minimize, "Minimise"),
        (
            Color32::from_rgb(0x28, 0xC8, 0x40),
            Color32::from_rgb(0x1A, 0xAB, 0x29),
            if max { Glyph::Restore } else { Glyph::Plus },
            if max { "Restore" } else { "Zoom" },
        ),
    ];
    for (i, (fill, rim, glyph, tip)) in lights.into_iter().enumerate() {
        let c = pos2(group.min.x + 4.0 + LIGHT / 2.0 + i as f32 * (LIGHT + GAP), rect.center().y);
        let hit = Rect::from_center_size(c, vec2(LIGHT + GAP, LIGHT + 8.0));
        let resp = ui.interact(hit, egui::Id::unique(("traffic-light", i)), Sense::click()).on_hover_text(tip);
        let (fill, rim) = if focused || near {
            (if resp.is_pointer_button_down_on() { fill.lerp_to_gamma(Color32::BLACK, 0.18) } else { fill }, rim)
        } else {
            let grey = if p.dark { Color32::from_gray(0x55) } else { Color32::from_gray(0xD0) };
            (grey, grey.lerp_to_gamma(Color32::BLACK, 0.08))
        };
        ui.painter().circle(c, LIGHT / 2.0, fill, Stroke::new(0.5, rim));
        if near {
            let ink = Color32::from_black_alpha(150);
            paint_glyph(ui.painter(), Rect::from_center_size(c, vec2(8.5, 8.5)), glyph, ink);
        }
        if resp.clicked() {
            ctx.send_viewport_cmd(match i {
                0 => ViewportCommand::Close,
                1 => ViewportCommand::Minimized(true),
                _ => ViewportCommand::Maximized(!max),
            });
        }
    }
}

/// Width taken by [`controls`].
pub const CONTROLS_W: f32 = 78.0;
