//! PDFs in Quick Look: every page laid out at its size from the start, so the scroll bar is right
//! at once; a page is drawn (by `pdftoppm`, on a worker) only when it comes near the view, and
//! dropped again when it is far away, so a long document costs no more than a short one.

use std::path::PathBuf;

use crossbeam_channel::Receiver;
use eframe::egui::{self, Color32, ColorImage, CornerRadius, Rect, Sense, TextureHandle, TextureOptions, pos2, vec2};

use super::theme::{self, Palette};

/// Pages drawn at once; more would only slow the one in view.
const PARALLEL: usize = 2;
/// Pages kept drawn on each side of the ones in view.
const KEEP: usize = 4;
const GAP: f32 = 18.0;
const MAX_WIDTH: f32 = 860.0;

enum Page {
    Blank,
    Drawing(Receiver<Option<ColorImage>>, u32),
    Drawn(TextureHandle, u32),
    Failed,
}

pub struct PdfView {
    path: PathBuf,
    /// In points, as shown.
    sizes: Vec<(f32, f32)>,
    pages: Vec<Page>,
    offset: f32,
    view_h: f32,
}

impl PdfView {
    pub fn new(path: PathBuf, sizes: Vec<(f32, f32)>) -> Self {
        let pages = sizes.iter().map(|_| Page::Blank).collect();
        PdfView { path, sizes, pages, offset: 0.0, view_h: 0.0 }
    }

    pub fn page_count(&self) -> usize {
        self.sizes.len()
    }
}

/// Draws the document filling the space available. Page Up/Down, Home and End move through it.
pub fn show(ui: &mut egui::Ui, v: &mut PdfView, salt: (&str, u64)) {
    let ctx = ui.ctx().clone();
    let p = Palette::of(&ctx);
    let outer = ui.available_rect_before_wrap();
    // Opaque, so a translucent window never shows through behind the pages.
    let stage = if p.dark { Color32::from_rgb(0x1B, 0x1B, 0x1E) } else { Color32::from_rgb(0xE9, 0xE9, 0xE7) };
    ui.painter().rect_filled(outer, theme::RADIUS, stage);

    // Pages keep their relative sizes; the widest fills the width (up to a readable maximum).
    let widest = v.sizes.iter().map(|s| s.0).fold(1.0f32, f32::max);
    let scale = ((outer.width() - 2.0 * GAP - 16.0).min(MAX_WIDTH) / widest).max(0.05);
    let rects: Vec<Rect> = {
        let mut y = GAP;
        v.sizes
            .iter()
            .map(|&(w, h)| {
                let r = Rect::from_min_size(pos2(0.0, y), vec2(w * scale, h * scale));
                y += h * scale + GAP;
                r
            })
            .collect()
    };
    let total = rects.last().map_or(0.0, |r| r.bottom() + GAP);

    let page_h = (v.view_h - 60.0).max(60.0);
    let starts: Vec<f32> = rects.iter().map(|r| r.top() - GAP / 2.0).collect();
    let current = starts.iter().rposition(|&y| y <= v.offset + v.view_h * 0.35).unwrap_or(0);
    let jump = ui.input(|i| {
        if i.key_pressed(egui::Key::PageDown) {
            Some(starts.get(current + 1).copied().unwrap_or(v.offset + page_h))
        } else if i.key_pressed(egui::Key::PageUp) {
            Some(if v.offset > starts[current] + 4.0 {
                starts[current]
            } else {
                starts.get(current.wrapping_sub(1)).copied().unwrap_or(0.0)
            })
        } else if i.key_pressed(egui::Key::Home) {
            Some(0.0)
        } else if i.key_pressed(egui::Key::End) {
            Some(total)
        } else {
            None
        }
    });

    let ppp = ctx.pixels_per_point();
    let out = super::files::smooth_area(ui, salt, jump).show_viewport(ui, |ui, viewport| {
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), total), Sense::hover());
        let column = rects.iter().map(|r| r.width()).fold(0.0, f32::max);
        let left = area.min.x + (area.width() - column) / 2.0;
        let near = viewport.expand2(vec2(0.0, viewport.height()));
        let mut drawing = v.pages.iter().filter(|p| matches!(p, Page::Drawing(..))).count();
        for (i, r) in rects.iter().enumerate() {
            let shown = Rect::from_min_size(pos2(left + (column - r.width()) / 2.0, area.min.y + r.top()), r.size());
            let width_px = ((r.width() * ppp) / 64.0).ceil() as u32 * 64;
            // Collect a finished drawing.
            if let Page::Drawing(rx, w) = &v.pages[i]
                && let Ok(img) = rx.try_recv()
            {
                let w = *w;
                v.pages[i] = match img {
                    Some(img) => Page::Drawn(ctx.load_texture(format!("pdf-page-{i}"), img, TextureOptions::LINEAR), w),
                    None => Page::Failed,
                };
            }
            let in_view = r.intersects(near);
            let far = !r.intersects(viewport.expand2(vec2(0.0, viewport.height() * KEEP as f32)));
            match &v.pages[i] {
                // Drawn too small for the space it has now (the window grew): draw it again.
                _ if in_view && drawing < PARALLEL && needs_drawing(&v.pages[i], width_px) => {
                    let (path, n) = (v.path.clone(), i + 1);
                    let rx = crate::worker::spawn(&ctx, move || {
                        ferrox_fs::pdf::render(&path, n, width_px).map(|i| crate::worker::to_color_image(&i))
                    });
                    v.pages[i] = Page::Drawing(rx, width_px);
                    drawing += 1;
                }
                Page::Drawn(..) if far => v.pages[i] = Page::Blank,
                _ => {}
            }
            if shown.intersects(ui.clip_rect()) {
                paint_page(ui, shown, &v.pages[i], &p);
            }
        }
    });
    super::files::remember_scroll(ui, salt, &out);
    v.offset = out.state.clamped_offset().y;
    v.view_h = out.inner_rect.height();

    // Which page is in view, in a pill at the bottom.
    if v.sizes.len() > 1 {
        let text = format!("{} / {}", current + 1, v.sizes.len());
        let galley = ui.painter().layout_no_wrap(text, theme::body(12.0), Color32::WHITE);
        let pill = Rect::from_center_size(pos2(outer.center().x, outer.bottom() - 26.0), galley.size() + vec2(22.0, 10.0));
        ui.painter().rect_filled(pill, CornerRadius::same(255), Color32::from_black_alpha(150));
        ui.painter().galley(pill.center() - galley.size() / 2.0, galley, Color32::WHITE);
    }
}

fn needs_drawing(page: &Page, width_px: u32) -> bool {
    match page {
        Page::Blank => true,
        Page::Drawn(_, w) => width_px > w + w / 4,
        _ => false,
    }
}

fn paint_page(ui: &egui::Ui, r: Rect, page: &Page, p: &Palette) {
    let painter = ui.painter();
    let radius = CornerRadius::same(3);
    let shadow =
        egui::epaint::Shadow { offset: [0, 4], blur: 18, spread: 0, color: Color32::from_black_alpha(if p.dark { 110 } else { 40 }) };
    painter.add(shadow.as_shape(r, radius));
    painter.rect_filled(r, radius, Color32::WHITE);
    match page {
        Page::Drawn(tex, _) => {
            painter.image(tex.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        Page::Failed => {
            painter.text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                "This page could not be shown",
                theme::body(12.0),
                Color32::from_gray(120),
            );
        }
        // Grey bars where the text will be, while the page is drawn.
        _ => {
            let line = Color32::from_gray(236);
            let m = r.width() * 0.1;
            let mut y = r.top() + m;
            let h = (r.width() * 0.012).max(3.0);
            let mut n = 0;
            while y + h < r.bottom() - m {
                let w = if n % 5 == 4 { 0.55 } else { 1.0 };
                painter.rect_filled(
                    Rect::from_min_size(pos2(r.left() + m, y), vec2((r.width() - 2.0 * m) * w, h)),
                    CornerRadius::same(2),
                    line,
                );
                y += h * 2.6;
                n += 1;
            }
        }
    }
}
