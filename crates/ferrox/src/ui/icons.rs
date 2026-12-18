//! File icons, painted rather than loaded: crisp at every zoom, no icon theme required.
//! A folder is a tabbed folder shape; a file is a page with a folded corner and a coloured label.

use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Shape, Stroke, StrokeKind, pos2, vec2};
use ferrox_core::{Entry, EntryKind, FileKind};

pub fn kind_color(kind: FileKind) -> Color32 {
    use FileKind::*;
    match kind {
        Folder => Color32::from_rgb(0xFF, 0xC8, 0x3D),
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
    let round = (s * 0.07).max(1.5) as u8;
    let back = color.lerp_to_gamma(Color32::from_rgb(0xC0, 0x7A, 0x0A), 0.45);
    // The tab sticking out of the back of the folder.
    let tab = Rect::from_min_size(r.min, vec2(r.width() * 0.42, r.height() * 0.3));
    painter.rect_filled(tab, CornerRadius::same(round), back);
    let body_back = Rect::from_min_max(pos2(r.min.x, r.min.y + r.height() * 0.12), r.max);
    painter.rect_filled(body_back, CornerRadius::same(round), back);
    let front = Rect::from_min_max(pos2(r.min.x, r.min.y + r.height() * 0.26), r.max);
    painter.rect_filled(front, CornerRadius::same(round), color);
    // A thin light edge along the top of the front makes it read as paper, not a flat block.
    if s >= 24.0 {
        let y = front.min.y + 0.75;
        painter.line_segment(
            [pos2(front.min.x + round as f32, y), pos2(front.max.x - round as f32, y)],
            Stroke::new(1.0, Color32::from_white_alpha(90)),
        );
    }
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

/// Interface symbols on a 16-unit grid, drawn as strokes: crisp at any zoom, no icon font needed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Glyph {
    Back,
    Forward,
    Up,
    Refresh,
    ChevronRight,
    ChevronDown,
    Plus,
    NewItem,
    Close,
    More,
    Cut,
    Copy,
    Paste,
    Rename,
    Delete,
    Info,
    Sort,
    ViewGrid,
    ViewList,
    PreviewPane,
    DualPane,
    Sidebar,
    Search,
    Settings,
    Terminal,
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
    Minimize,
    Maximize,
    Restore,
    SortUp,
    SortDown,
}

pub fn paint_glyph(painter: &egui::Painter, rect: Rect, glyph: Glyph, color: Color32) {
    let s = rect.width().min(rect.height());
    let c = rect.center();
    let u = s / 16.0;
    let p = |x: f32, y: f32| pos2(c.x + (x - 8.0) * u, c.y + (y - 8.0) * u);
    let stroke = Stroke::new((1.25 * u).max(1.0), color);
    let line = |pts: &[Pos2]| {
        painter.add(Shape::line(pts.to_vec(), stroke));
    };
    let closed = |pts: &[Pos2]| {
        painter.add(Shape::closed_line(pts.to_vec(), stroke));
    };
    let r = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(p(x0, y0), p(x1, y1));
    let rounded = |rect: Rect, radius: f32| {
        painter.rect_stroke(rect, CornerRadius::same((radius * u) as u8), stroke, StrokeKind::Middle);
    };
    let dot = |x: f32, y: f32, rad: f32| {
        painter.circle_filled(p(x, y), rad * u, color);
    };
    use Glyph::*;
    match glyph {
        Back => {
            line(&[p(13.0, 8.0), p(3.0, 8.0)]);
            line(&[p(7.5, 3.5), p(3.0, 8.0), p(7.5, 12.5)]);
        }
        Forward => {
            line(&[p(3.0, 8.0), p(13.0, 8.0)]);
            line(&[p(8.5, 3.5), p(13.0, 8.0), p(8.5, 12.5)]);
        }
        Up => {
            line(&[p(8.0, 13.0), p(8.0, 3.0)]);
            line(&[p(3.5, 7.5), p(8.0, 3.0), p(12.5, 7.5)]);
        }
        Refresh => {
            let (rad, from, sweep) = (5.0 * u, 0.3 * std::f32::consts::PI, 1.55 * std::f32::consts::PI);
            let at = |a: f32| pos2(c.x + rad * a.cos(), c.y - rad * a.sin());
            painter.add(Shape::line((0..=24).map(|i| at(from + sweep * i as f32 / 24.0)).collect(), stroke));
            let tip = at(from);
            line(&[pos2(tip.x - 3.0 * u, tip.y - 0.4 * u), tip, pos2(tip.x + 0.4 * u, tip.y - 3.0 * u)]);
        }
        ChevronRight => line(&[p(6.0, 3.5), p(10.5, 8.0), p(6.0, 12.5)]),
        ChevronDown => line(&[p(3.5, 6.0), p(8.0, 10.5), p(12.5, 6.0)]),
        SortUp => line(&[p(4.0, 10.0), p(8.0, 6.0), p(12.0, 10.0)]),
        SortDown => line(&[p(4.0, 6.0), p(8.0, 10.0), p(12.0, 6.0)]),
        Plus => {
            line(&[p(8.0, 2.5), p(8.0, 13.5)]);
            line(&[p(2.5, 8.0), p(13.5, 8.0)]);
        }
        NewItem => {
            painter.circle_stroke(c, 6.0 * u, stroke);
            line(&[p(8.0, 5.0), p(8.0, 11.0)]);
            line(&[p(5.0, 8.0), p(11.0, 8.0)]);
        }
        Close => {
            line(&[p(4.0, 4.0), p(12.0, 12.0)]);
            line(&[p(12.0, 4.0), p(4.0, 12.0)]);
        }
        More => {
            for x in [3.5, 8.0, 12.5] {
                dot(x, 8.0, 1.1);
            }
        }
        Cut => {
            painter.circle_stroke(p(4.8, 11.8), 2.1 * u, stroke);
            painter.circle_stroke(p(11.2, 11.8), 2.1 * u, stroke);
            line(&[p(6.3, 10.3), p(11.5, 2.5)]);
            line(&[p(9.7, 10.3), p(4.5, 2.5)]);
        }
        Copy => {
            rounded(r(5.5, 5.5, 13.0, 14.0), 1.5);
            line(&[p(3.0, 11.0), p(3.0, 3.5), p(3.5, 2.5), p(10.0, 2.5)]);
        }
        Paste => {
            rounded(r(3.0, 3.5, 13.0, 14.0), 1.5);
            rounded(r(5.8, 2.0, 10.2, 5.0), 1.0);
        }
        Rename => {
            rounded(r(1.5, 4.5, 14.5, 11.5), 1.5);
            line(&[p(4.0, 8.0), p(8.0, 8.0)]);
            line(&[p(10.5, 2.5), p(10.5, 13.5)]);
        }
        Delete => {
            line(&[p(2.5, 4.0), p(13.5, 4.0)]);
            line(&[p(6.0, 4.0), p(6.5, 2.0), p(9.5, 2.0), p(10.0, 4.0)]);
            line(&[p(4.0, 4.0), p(4.8, 13.5), p(11.2, 13.5), p(12.0, 4.0)]);
            line(&[p(6.8, 6.8), p(7.0, 11.0)]);
            line(&[p(9.2, 6.8), p(9.0, 11.0)]);
        }
        Info => {
            painter.circle_stroke(c, 6.2 * u, stroke);
            line(&[p(8.0, 7.2), p(8.0, 11.2)]);
            dot(8.0, 5.0, 0.9);
        }
        Sort => {
            line(&[p(5.0, 13.0), p(5.0, 3.0)]);
            line(&[p(2.5, 5.5), p(5.0, 3.0), p(7.5, 5.5)]);
            line(&[p(11.0, 3.0), p(11.0, 13.0)]);
            line(&[p(8.5, 10.5), p(11.0, 13.0), p(13.5, 10.5)]);
        }
        ViewGrid => {
            for (x, y) in [(2.5, 2.5), (9.0, 2.5), (2.5, 9.0), (9.0, 9.0)] {
                rounded(r(x, y, x + 4.5, y + 4.5), 1.2);
            }
        }
        ViewList => {
            for y in [3.5, 8.0, 12.5] {
                dot(3.0, y, 0.9);
                line(&[p(5.5, y), p(13.5, y)]);
            }
        }
        PreviewPane => {
            rounded(r(1.5, 2.5, 14.5, 13.5), 2.0);
            line(&[p(10.0, 2.5), p(10.0, 13.5)]);
        }
        DualPane => {
            rounded(r(1.5, 2.5, 14.5, 13.5), 2.0);
            line(&[p(8.0, 2.5), p(8.0, 13.5)]);
        }
        Sidebar => {
            rounded(r(1.5, 2.5, 14.5, 13.5), 2.0);
            line(&[p(5.5, 2.5), p(5.5, 13.5)]);
        }
        Search => {
            painter.circle_stroke(p(7.0, 7.0), 4.5 * u, stroke);
            line(&[p(10.3, 10.3), p(14.0, 14.0)]);
        }
        Settings => {
            painter.circle_stroke(c, 2.2 * u, stroke);
            let teeth: Vec<Pos2> = (0..=48)
                .map(|i| {
                    let a = std::f32::consts::TAU * i as f32 / 48.0;
                    let rad = if (i / 3) % 2 == 0 { 6.3 } else { 4.9 } * u;
                    pos2(c.x + rad * a.cos(), c.y + rad * a.sin())
                })
                .collect();
            painter.add(Shape::line(teeth, stroke));
        }
        Terminal => {
            rounded(r(1.5, 2.5, 14.5, 13.5), 2.0);
            line(&[p(4.5, 6.0), p(6.8, 8.0), p(4.5, 10.0)]);
            line(&[p(8.5, 10.5), p(11.5, 10.5)]);
        }
        Home => {
            line(&[p(2.0, 7.5), p(8.0, 2.5), p(14.0, 7.5)]);
            line(&[p(3.8, 6.0), p(3.8, 13.5), p(12.2, 13.5), p(12.2, 6.0)]);
            line(&[p(6.6, 13.5), p(6.6, 9.5), p(9.4, 9.5), p(9.4, 13.5)]);
        }
        Desktop => {
            rounded(r(1.5, 2.5, 14.5, 11.0), 1.5);
            line(&[p(8.0, 11.0), p(8.0, 13.5)]);
            line(&[p(5.0, 13.5), p(11.0, 13.5)]);
        }
        Documents => {
            closed(&[p(3.5, 1.8), p(9.5, 1.8), p(12.5, 4.8), p(12.5, 14.2), p(3.5, 14.2)]);
            line(&[p(9.5, 1.8), p(9.5, 4.8), p(12.5, 4.8)]);
            line(&[p(5.8, 8.5), p(10.2, 8.5)]);
            line(&[p(5.8, 11.0), p(10.2, 11.0)]);
        }
        Downloads => {
            line(&[p(8.0, 2.0), p(8.0, 10.0)]);
            line(&[p(4.5, 6.8), p(8.0, 10.3), p(11.5, 6.8)]);
            line(&[p(2.5, 13.5), p(13.5, 13.5)]);
        }
        Music => {
            line(&[p(6.0, 12.0), p(6.0, 3.0), p(13.0, 1.8), p(13.0, 10.8)]);
            painter.circle_stroke(p(4.2, 12.0), 1.9 * u, stroke);
            painter.circle_stroke(p(11.2, 10.8), 1.9 * u, stroke);
        }
        Pictures => {
            rounded(r(1.5, 2.5, 14.5, 13.5), 2.0);
            line(&[p(2.0, 12.0), p(6.0, 8.0), p(9.0, 11.0), p(10.8, 9.2), p(14.0, 12.4)]);
            painter.circle_stroke(p(10.5, 5.8), 1.2 * u, stroke);
        }
        Videos => {
            rounded(r(1.5, 3.5, 10.5, 12.5), 2.0);
            closed(&[p(10.5, 6.5), p(14.5, 4.5), p(14.5, 11.5), p(10.5, 9.5)]);
        }
        Trash => {
            line(&[p(2.5, 4.0), p(13.5, 4.0)]);
            line(&[p(6.0, 4.0), p(6.5, 2.0), p(9.5, 2.0), p(10.0, 4.0)]);
            line(&[p(4.0, 4.0), p(4.8, 13.5), p(11.2, 13.5), p(12.0, 4.0)]);
        }
        Drive => {
            rounded(r(1.5, 4.5, 14.5, 11.5), 2.0);
            dot(11.5, 8.0, 0.9);
        }
        Removable => {
            closed(&[p(3.5, 8.5), p(8.0, 3.0), p(12.5, 8.5)]);
            line(&[p(3.5, 12.0), p(12.5, 12.0)]);
        }
        Network => {
            painter.circle_stroke(c, 6.2 * u, stroke);
            painter.add(Shape::ellipse_stroke(c, vec2(2.8 * u, 6.2 * u), stroke));
            line(&[p(1.8, 8.0), p(14.2, 8.0)]);
        }
        Star => {
            let pts: Vec<Pos2> = (0..10)
                .map(|i| {
                    let a = std::f32::consts::PI * (i as f32 / 5.0) - std::f32::consts::FRAC_PI_2;
                    let rad = if i % 2 == 0 { 6.3 } else { 2.8 } * u;
                    pos2(c.x + rad * a.cos(), c.y + 0.6 * u + rad * a.sin())
                })
                .collect();
            closed(&pts);
        }
        Folder => {
            closed(&[p(1.5, 3.0), p(6.0, 3.0), p(7.5, 4.8), p(14.5, 4.8), p(14.5, 13.0), p(1.5, 13.0)]);
            line(&[p(1.5, 6.8), p(14.5, 6.8)]);
        }
        Minimize => line(&[p(3.0, 8.0), p(13.0, 8.0)]),
        Maximize => rounded(r(3.0, 3.0, 13.0, 13.0), 1.5),
        Restore => {
            rounded(r(3.0, 5.0, 11.0, 13.0), 1.5);
            line(&[p(5.0, 3.0), p(12.0, 3.0), p(13.0, 4.0), p(13.0, 11.0)]);
        }
    }
}

/// A borderless square button showing a glyph: a fill when hovered, pressed or `on`.
pub fn icon_button(ui: &mut egui::Ui, glyph: Glyph, tip: &str, enabled: bool) -> egui::Response {
    toggle_button(ui, glyph, tip, enabled, false)
}

pub fn toggle_button(ui: &mut egui::Ui, glyph: Glyph, tip: &str, enabled: bool, on: bool) -> egui::Response {
    let sense = if enabled { egui::Sense::click() } else { egui::Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(vec2(32.0, 32.0), sense);
    let p = super::theme::Palette::of(ui.ctx());
    let fill = if enabled && resp.is_pointer_button_down_on() {
        p.pressed
    } else if on {
        p.selection
    } else if enabled && resp.hovered() {
        p.hover
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, CornerRadius::same(super::theme::RADIUS_SM), fill);
    let color = if enabled { p.text } else { p.text3.gamma_multiply(0.7) };
    paint_glyph(ui.painter(), Rect::from_center_size(rect.center(), vec2(16.0, 16.0)), glyph, color);
    resp.on_hover_text(tip)
}
