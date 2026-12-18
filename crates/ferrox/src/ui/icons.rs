//! File icons, painted rather than loaded: crisp at every zoom, no icon theme required.
//! A folder is a tabbed folder shape; a file is a page with a folded corner and a coloured label.

use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Shape, Stroke, StrokeKind, pos2, vec2};
use ferrox_core::{Entry, EntryKind, FileKind};

pub fn kind_color(kind: FileKind) -> Color32 {
    use FileKind::*;
    match kind {
        Folder => Color32::from_rgb(0x5B, 0x9B, 0xEA),
        Image => Color32::from_rgb(0x3F, 0xB9, 0x8A),
        Video => Color32::from_rgb(0xE0, 0x5A, 0x8C),
        Audio => Color32::from_rgb(0xA0, 0x6C, 0xE4),
        Archive => Color32::from_rgb(0xD9, 0x9A, 0x2B),
        Document => Color32::from_rgb(0x3D, 0x7E, 0xDB),
        Spreadsheet => Color32::from_rgb(0x2E, 0xA0, 0x57),
        Presentation => Color32::from_rgb(0xE5, 0x6B, 0x2F),
        Pdf => Color32::from_rgb(0xD6, 0x45, 0x45),
        Code => Color32::from_rgb(0x4C, 0xB5, 0xC9),
        Text => Color32::from_rgb(0x8A, 0x91, 0x9E),
        Font => Color32::from_rgb(0xB0, 0x7A, 0x54),
        Executable => Color32::from_rgb(0x6C, 0x75, 0x86),
        DiskImage => Color32::from_rgb(0x7A, 0x84, 0x94),
        Other => Color32::from_rgb(0x9A, 0xA0, 0xAA),
    }
}

/// Paints the icon of `entry` centred in `rect` (a square).
pub fn paint_entry(painter: &egui::Painter, rect: Rect, entry: &Entry, dark: bool) {
    if entry.is_dir() {
        paint_folder(painter, rect, kind_color(FileKind::Folder));
    } else {
        let label = entry.extension();
        paint_file(painter, rect, kind_color(entry.file_kind), &label, dark);
    }
    if entry.is_symlink() {
        paint_link_badge(painter, rect, matches!(entry.kind, EntryKind::Symlink { broken: true, .. }));
    }
}

pub fn paint_folder(painter: &egui::Painter, rect: Rect, color: Color32) {
    let s = rect.width().min(rect.height());
    let r = Rect::from_center_size(rect.center(), vec2(s * 0.92, s * 0.74));
    let round = (s * 0.08).max(1.5) as u8;
    let back = color.gamma_multiply(0.78);
    // The tab sticking out of the back of the folder.
    let tab = Rect::from_min_size(r.min, vec2(r.width() * 0.42, r.height() * 0.3));
    painter.rect_filled(tab, CornerRadius::same(round), back);
    let body_back = Rect::from_min_max(pos2(r.min.x, r.min.y + r.height() * 0.12), r.max);
    painter.rect_filled(body_back, CornerRadius::same(round), back);
    let front = Rect::from_min_max(pos2(r.min.x, r.min.y + r.height() * 0.26), r.max);
    painter.rect_filled(front, CornerRadius::same(round), color);
}

pub fn paint_file(painter: &egui::Painter, rect: Rect, color: Color32, ext: &str, dark: bool) {
    let s = rect.width().min(rect.height());
    let r = Rect::from_center_size(rect.center(), vec2(s * 0.72, s * 0.9));
    let fold = r.width() * 0.3;
    let paper = if dark { Color32::from_rgb(0xD8, 0xDB, 0xE2) } else { Color32::from_rgb(0xFF, 0xFF, 0xFF) };
    let edge = if dark { Color32::from_black_alpha(0) } else { Color32::from_rgb(0xC9, 0xCC, 0xD3) };
    let pts = vec![r.min, pos2(r.max.x - fold, r.min.y), pos2(r.max.x, r.min.y + fold), r.max, pos2(r.min.x, r.max.y)];
    painter.add(Shape::convex_polygon(pts, paper, Stroke::new(1.0, edge)));
    let corner = vec![pos2(r.max.x - fold, r.min.y), pos2(r.max.x - fold, r.min.y + fold), pos2(r.max.x, r.min.y + fold)];
    painter.add(Shape::convex_polygon(corner, paper.gamma_multiply(0.82), Stroke::NONE));

    // A coloured band with the extension, when there is room for text.
    let band_h = (r.height() * 0.3).max(4.0);
    let band = Rect::from_min_size(pos2(r.min.x - s * 0.04, r.max.y - band_h - r.height() * 0.12), vec2(r.width() * 0.9, band_h));
    painter.rect_filled(band, CornerRadius::same((s * 0.04).max(1.0) as u8), color);
    if s >= 28.0 && !ext.is_empty() {
        let text: String = ext.chars().take(4).collect::<String>().to_uppercase();
        let size = (band_h * 0.62).clamp(6.0, 22.0);
        painter.text(band.center(), egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(size), Color32::WHITE);
    } else {
        // Small sizes: a few "text lines" read better than an unreadable label.
        for i in 0..2 {
            let y = r.min.y + r.height() * (0.3 + i as f32 * 0.14);
            painter.line_segment(
                [pos2(r.min.x + r.width() * 0.18, y), pos2(r.max.x - r.width() * 0.3, y)],
                Stroke::new((s * 0.04).max(1.0), color.gamma_multiply(0.6)),
            );
        }
    }
}

fn paint_link_badge(painter: &egui::Painter, rect: Rect, broken: bool) {
    let s = rect.width().min(rect.height());
    let c = Pos2::new(rect.min.x + s * 0.22, rect.max.y - s * 0.22);
    let radius = (s * 0.2).max(4.0);
    painter.circle_filled(c, radius, if broken { Color32::from_rgb(0xD6, 0x45, 0x45) } else { Color32::from_rgb(0x30, 0x33, 0x3A) });
    painter.circle_stroke(c, radius, Stroke::new(1.0, Color32::WHITE));
    let a = radius * 0.5;
    let stroke = Stroke::new((radius * 0.22).max(1.0), Color32::WHITE);
    painter.line_segment([pos2(c.x - a, c.y + a), pos2(c.x + a, c.y - a)], stroke);
    painter.line_segment([pos2(c.x + a, c.y - a), pos2(c.x, c.y - a)], stroke);
    painter.line_segment([pos2(c.x + a, c.y - a), pos2(c.x + a, c.y)], stroke);
}

/// A thumbnail fitted into `rect`, with a hairline border so light images keep an edge.
pub fn paint_thumbnail(painter: &egui::Painter, rect: Rect, tex: &egui::TextureHandle) {
    let size = tex.resolution_vec2();
    let scale = (rect.width() / size.x).min(rect.height() / size.y).min(1.0);
    let r = Rect::from_center_size(rect.center(), size * scale);
    painter.image(tex.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    painter.rect_stroke(r, CornerRadius::ZERO, Stroke::new(1.0, Color32::from_black_alpha(40)), StrokeKind::Inside);
}

/// Interface symbols, drawn as strokes so they don't depend on what the fonts contain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Glyph {
    Back,
    Forward,
    Up,
    Refresh,
    Menu,
    Grid,
    List,
    Plus,
    Close,
    Home,
    Desktop,
    Documents,
    Downloads,
    Music,
    Pictures,
    Videos,
    Trash,
    Drive,
    Removable,
    Network,
    Star,
    Folder,
    SortUp,
    SortDown,
}

pub fn paint_glyph(painter: &egui::Painter, rect: Rect, glyph: Glyph, color: Color32) {
    let s = rect.width().min(rect.height());
    let c = rect.center();
    let u = s / 16.0; // one unit of a 16×16 design grid
    let p = |x: f32, y: f32| pos2(c.x + (x - 8.0) * u, c.y + (y - 8.0) * u);
    let stroke = Stroke::new((1.6 * u).max(1.2), color);
    let line = |pts: &[Pos2]| {
        painter.add(Shape::line(pts.to_vec(), stroke));
    };
    let r = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(p(x0, y0), p(x1, y1));
    use Glyph::*;
    match glyph {
        Back => line(&[p(10.0, 3.0), p(5.0, 8.0), p(10.0, 13.0)]),
        Forward => line(&[p(6.0, 3.0), p(11.0, 8.0), p(6.0, 13.0)]),
        Up => line(&[p(3.0, 10.5), p(8.0, 5.5), p(13.0, 10.5)]),
        SortUp => {
            painter.add(Shape::convex_polygon(vec![p(4.0, 10.0), p(8.0, 5.0), p(12.0, 10.0)], color, Stroke::NONE));
        }
        SortDown => {
            painter.add(Shape::convex_polygon(vec![p(4.0, 6.0), p(12.0, 6.0), p(8.0, 11.0)], color, Stroke::NONE));
        }
        Refresh => {
            // An open circle with an arrowhead where it starts.
            let (rad, from, sweep) = (5.0 * u, 0.25 * std::f32::consts::PI, 1.6 * std::f32::consts::PI);
            let at = |a: f32| pos2(c.x + rad * a.cos(), c.y - rad * a.sin());
            painter.add(Shape::line((0..=24).map(|i| at(from + sweep * i as f32 / 24.0)).collect(), stroke));
            let tip = at(from);
            line(&[pos2(tip.x - 3.2 * u, tip.y), tip, pos2(tip.x, tip.y - 3.2 * u)]);
        }
        Menu => {
            for y in [4.5, 8.0, 11.5] {
                line(&[p(3.0, y), p(13.0, y)]);
            }
        }
        Grid => {
            for (x, y) in [(3.0, 3.0), (9.0, 3.0), (3.0, 9.0), (9.0, 9.0)] {
                painter.rect_stroke(r(x, y, x + 4.0, y + 4.0), CornerRadius::same((u * 1.0) as u8), stroke, StrokeKind::Middle);
            }
        }
        List => {
            for y in [4.0, 8.0, 12.0] {
                painter.circle_filled(p(3.5, y), 1.0 * u, color);
                line(&[p(6.0, y), p(13.0, y)]);
            }
        }
        Plus => {
            line(&[p(8.0, 3.0), p(8.0, 13.0)]);
            line(&[p(3.0, 8.0), p(13.0, 8.0)]);
        }
        Close => {
            line(&[p(4.5, 4.5), p(11.5, 11.5)]);
            line(&[p(11.5, 4.5), p(4.5, 11.5)]);
        }
        Home => {
            line(&[p(2.5, 8.0), p(8.0, 3.0), p(13.5, 8.0)]);
            line(&[p(4.5, 6.5), p(4.5, 13.0), p(11.5, 13.0), p(11.5, 6.5)]);
            line(&[p(7.0, 13.0), p(7.0, 10.0), p(9.0, 10.0), p(9.0, 13.0)]);
        }
        Desktop => {
            painter.rect_stroke(r(2.5, 3.0, 13.5, 11.0), CornerRadius::same(u as u8), stroke, StrokeKind::Middle);
            line(&[p(8.0, 11.0), p(8.0, 13.5)]);
            line(&[p(5.5, 13.5), p(10.5, 13.5)]);
        }
        Documents => {
            line(&[p(4.0, 2.5), p(9.5, 2.5), p(12.0, 5.0), p(12.0, 13.5), p(4.0, 13.5), p(4.0, 2.5)]);
            line(&[p(6.0, 8.0), p(10.0, 8.0)]);
            line(&[p(6.0, 10.5), p(10.0, 10.5)]);
        }
        Downloads => {
            line(&[p(8.0, 2.5), p(8.0, 10.0)]);
            line(&[p(4.5, 6.8), p(8.0, 10.3), p(11.5, 6.8)]);
            line(&[p(3.0, 13.0), p(13.0, 13.0)]);
        }
        Music => {
            line(&[p(6.5, 11.5), p(6.5, 3.5), p(12.5, 2.5), p(12.5, 10.5)]);
            painter.circle_filled(p(5.0, 11.8), 1.8 * u, color);
            painter.circle_filled(p(11.0, 10.8), 1.8 * u, color);
        }
        Pictures => {
            painter.rect_stroke(r(2.5, 3.5, 13.5, 12.5), CornerRadius::same(u as u8), stroke, StrokeKind::Middle);
            line(&[p(3.0, 11.5), p(6.5, 8.0), p(9.0, 10.5), p(10.5, 9.0), p(13.0, 11.5)]);
            painter.circle_filled(p(10.5, 6.0), 1.1 * u, color);
        }
        Videos => {
            painter.rect_stroke(r(2.5, 4.0, 10.5, 12.0), CornerRadius::same(u as u8), stroke, StrokeKind::Middle);
            line(&[p(10.5, 7.0), p(13.5, 5.0), p(13.5, 11.0), p(10.5, 9.0)]);
        }
        Trash => {
            line(&[p(3.0, 4.5), p(13.0, 4.5)]);
            line(&[p(6.5, 4.5), p(6.5, 2.8), p(9.5, 2.8), p(9.5, 4.5)]);
            line(&[p(4.3, 4.5), p(5.0, 13.5), p(11.0, 13.5), p(11.7, 4.5)]);
            line(&[p(8.0, 7.0), p(8.0, 11.0)]);
        }
        Drive => {
            painter.rect_stroke(r(2.5, 5.0, 13.5, 11.5), CornerRadius::same((1.5 * u) as u8), stroke, StrokeKind::Middle);
            painter.circle_filled(p(11.0, 8.25), 0.9 * u, color);
            line(&[p(4.5, 8.25), p(8.0, 8.25)]);
        }
        Removable => {
            painter.add(Shape::convex_polygon(vec![p(3.5, 9.0), p(8.0, 3.5), p(12.5, 9.0)], color, Stroke::NONE));
            line(&[p(3.5, 12.5), p(12.5, 12.5)]);
        }
        Network => {
            painter.rect_stroke(r(5.5, 2.5, 10.5, 6.5), CornerRadius::same(u as u8), stroke, StrokeKind::Middle);
            line(&[p(8.0, 6.5), p(8.0, 9.5)]);
            line(&[p(3.5, 9.5), p(12.5, 9.5)]);
            line(&[p(3.5, 9.5), p(3.5, 11.5)]);
            line(&[p(12.5, 9.5), p(12.5, 11.5)]);
            painter.circle_stroke(p(3.5, 12.5), 1.2 * u, stroke);
            painter.circle_stroke(p(12.5, 12.5), 1.2 * u, stroke);
        }
        Star => {
            let pts: Vec<Pos2> = (0..10)
                .map(|i| {
                    let a = std::f32::consts::PI * (i as f32 / 5.0) - std::f32::consts::FRAC_PI_2;
                    let rad = if i % 2 == 0 { 6.0 } else { 2.6 } * u;
                    pos2(c.x + rad * a.cos(), c.y + 0.6 * u + rad * a.sin())
                })
                .collect();
            let mut closed = pts.clone();
            closed.push(pts[0]);
            painter.add(Shape::line(closed, stroke));
        }
        Folder => paint_folder(painter, rect.shrink(s * 0.1), color),
    }
}

/// A toolbar button showing a painted glyph.
pub fn glyph_button(ui: &mut egui::Ui, glyph: Glyph, tip: &str, enabled: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(30.0, 28.0), if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    let visuals = ui.visuals();
    if enabled && resp.hovered() {
        ui.painter().rect_filled(rect, 6.0, visuals.faint_bg_color);
    }
    let color = if enabled { visuals.text_color() } else { visuals.weak_text_color().gamma_multiply(0.6) };
    paint_glyph(ui.painter(), Rect::from_center_size(rect.center(), vec2(16.0, 16.0)), glyph, color);
    resp.on_hover_text(tip)
}
