//! Icons: Lucide's outline symbols (bundled SVGs, ISC), rendered once per size by resvg into a white
//! texture and tinted when drawn, so one picture serves every colour, theme and zoom. File types wear
//! their own colour (a soft fill under the outline, as SwiftUI symbols do); folders wear the accent.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Stroke, StrokeKind, TextureHandle, pos2, vec2};
use ferrox_core::{Entry, EntryKind, FileKind};

use super::theme::{self, Palette};

/// Every symbol the interface uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
    Palette,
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
    Phone,
    Camera,
    Star,
    Github,
    Sun,
    Moon,
    Volume,
    Muted,
    Heart,
    ExternalLink,
    Lock,
    Unlock,
    FolderOpen,
    Eye,
    EyeOff,
    Link,
    DuplicateItem,
    Bookmark,
    NewFolder,
    NewFile,
    NewTab,
    Check,
    Redo,
    Undo,
    RestoreItem,
    AppWindow,
    Folder,
    Minimize,
    Restore,
    SortUp,
    SortDown,
    // File types
    File,
    FileText,
    FileImage,
    FileVideo,
    FileAudio,
    FileArchive,
    FileCode,
    FileSheet,
    FileSlides,
    FileFont,
    FileApp,
    FileDisc,
}

fn svg(g: Glyph) -> &'static str {
    use Glyph::*;
    macro_rules! icon {
        ($name:literal) => {
            include_str!(concat!("../../assets/icons/", $name, ".svg"))
        };
    }
    match g {
        Back => icon!("arrow-left"),
        Forward => icon!("arrow-right"),
        Up => icon!("arrow-up"),
        Refresh => icon!("rotate-cw"),
        ChevronRight => icon!("chevron-right"),
        ChevronDown | SortDown => icon!("chevron-down"),
        SortUp => icon!("chevron-up"),
        Plus => icon!("plus"),
        NewItem => icon!("circle-plus"),
        Close => icon!("x"),
        More => icon!("ellipsis"),
        Cut => icon!("scissors"),
        Copy | Restore => icon!("copy"),
        Paste => icon!("clipboard-paste"),
        Rename => icon!("text-cursor-input"),
        Delete | Trash => icon!("trash"),
        Info => icon!("info"),
        Github => icon!("github"),
        Sun => icon!("sun"),
        Moon => icon!("moon"),
        Volume => icon!("volume-2"),
        Muted => icon!("volume-x"),
        Heart => icon!("heart"),
        ExternalLink => icon!("arrow-up-right"),
        Sort => icon!("arrow-up-down"),
        ViewGrid => icon!("layout-grid"),
        ViewList => icon!("list"),
        PreviewPane => icon!("panel-right"),
        DualPane => icon!("columns-2"),
        Sidebar => icon!("panel-left"),
        Search => icon!("search"),
        Settings => icon!("settings"),
        Glyph::Palette => icon!("palette"),
        Terminal => icon!("square-terminal"),
        Home => icon!("house"),
        Desktop => icon!("monitor"),
        Documents | FileText => icon!("file-text"),
        Downloads => icon!("download"),
        Music => icon!("eighth-notes"),
        Pictures => icon!("image"),
        Videos => icon!("video"),
        Drive => icon!("hard-drive"),
        Removable => icon!("usb"),
        Network => icon!("globe"),
        Phone => icon!("smartphone"),
        Camera => icon!("camera"),
        Star => icon!("star"),
        Lock => icon!("lock"),
        Unlock => icon!("lock-open"),
        FolderOpen => icon!("folder-open"),
        Eye => icon!("eye"),
        EyeOff => icon!("eye-off"),
        Link => icon!("link"),
        DuplicateItem => icon!("copy-plus"),
        Bookmark => icon!("bookmark"),
        NewFolder => icon!("folder-plus"),
        NewFile => icon!("file-plus"),
        NewTab => icon!("square-plus"),
        Check => icon!("check"),
        Redo => icon!("redo-2"),
        Undo => icon!("undo-2"),
        RestoreItem => icon!("rotate-ccw"),
        AppWindow | FileApp => icon!("app-window"),
        Folder => icon!("folder"),
        Minimize => icon!("minus"),
        File => icon!("file"),
        FileImage => icon!("file-image"),
        FileVideo => icon!("file-video-camera"),
        FileAudio => icon!("file-music"),
        FileArchive => icon!("file-archive"),
        FileCode => icon!("file-code"),
        FileSheet => icon!("file-spreadsheet"),
        FileSlides => icon!("presentation"),
        FileFont => icon!("file-type"),
        FileDisc => icon!("disc-3"),
    }
}

// ── rendering ───────────────────────────────────────────────────────────────────────────────

/// How a symbol is drawn: its outline alone, with a soft fill of the same colour inside (files),
/// or nearly solid (folders).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Style {
    Outline,
    Filled,
    Solid,
}

type Key = (Glyph, Style, u32);

#[derive(Clone, Default)]
struct Cache(Arc<Mutex<HashMap<Key, Option<TextureHandle>>>>);

/// The white texture of `glyph` at `px` physical pixels, rendered on first use.
fn texture(ctx: &egui::Context, glyph: Glyph, style: Style, px: u32) -> Option<TextureHandle> {
    let cache = ctx.data_mut(|d| d.get_temp_mut_or_default::<Cache>(egui::Id::unique("ferrox-icons")).clone());
    let mut map = cache.0.lock().unwrap_or_else(|e| e.into_inner());
    map.entry((glyph, style, px))
        .or_insert_with(|| {
            let image = rasterize(glyph, style, px)?;
            Some(ctx.load_texture(format!("icon-{glyph:?}-{px}"), image, egui::TextureOptions::LINEAR))
        })
        .clone()
}

fn rasterize(glyph: Glyph, style: Style, px: u32) -> Option<egui::ColorImage> {
    let mut text = svg(glyph).replace("currentColor", "#ffffff");
    // Lucide's 2-unit stroke is made for 16–24 px; larger, it would turn heavy, so it thins.
    if px > 32 {
        let width = (2.0 * 32.0 / px as f32).max(1.0);
        text = text.replacen("stroke-width=\"2\"", &format!("stroke-width=\"{width:.2}\""), 1);
    }
    let fill = match style {
        Style::Outline => None,
        Style::Filled => Some(0.2),
        Style::Solid => Some(0.8),
    };
    if let Some(opacity) = fill {
        text = text.replacen("fill=\"none\"", &format!("fill=\"#ffffff\" fill-opacity=\"{opacity}\""), 1);
    }
    let tree = resvg::usvg::Tree::from_data(text.as_bytes(), &resvg::usvg::Options::default()).ok()?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(px, px)?;
    let scale = px as f32 / tree.size().width().max(tree.size().height());
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    // tiny-skia's pixels are premultiplied RGBA, as egui wants them.
    let pixels = pixmap.pixels().iter().map(|p| Color32::from_rgba_premultiplied(p.red(), p.green(), p.blue(), p.alpha())).collect();
    Some(egui::ColorImage::new([px as usize, px as usize], pixels))
}

fn paint(painter: &egui::Painter, rect: Rect, glyph: Glyph, style: Style, color: Color32) {
    let side = rect.width().min(rect.height());
    let r = Rect::from_center_size(rect.center(), vec2(side, side));
    let px = (side * painter.ctx().pixels_per_point()).round().clamp(8.0, 512.0) as u32;
    if let Some(tex) = texture(painter.ctx(), glyph, style, px) {
        painter.image(tex.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), color);
    }
}

/// The symbol of a kind of connected device.
pub fn device_glyph(kind: ferrox_fs::devices::DeviceKind) -> Glyph {
    use ferrox_fs::devices::DeviceKind::*;
    match kind {
        Phone => Glyph::Phone,
        Camera => Glyph::Camera,
        Usb => Glyph::Removable,
        Optical => Glyph::FileDisc,
        Network => Glyph::Network,
        Disk => Glyph::Drive,
    }
}

/// Draws an interface symbol in `color`, fitted into `rect`.
pub fn paint_glyph(painter: &egui::Painter, rect: Rect, glyph: Glyph, color: Color32) {
    paint(painter, rect, glyph, Style::Outline, color);
}

// ── file icons ──────────────────────────────────────────────────────────────────────────────

/// The colour of each kind of file (folders take the accent instead).
pub fn kind_color(kind: FileKind) -> Color32 {
    use FileKind::*;
    let hex = match kind {
        Folder => 0xF2B33D,
        Image => 0xAF52DE,
        Video => 0xFF375F,
        Audio => 0xFF9F0A,
        Archive => 0xA2845E,
        Document => 0x0A84FF,
        Spreadsheet => 0x30D158,
        Presentation => 0xFF7A1A,
        Pdf => 0xFF453A,
        Code => 0x30B0C7,
        Text => 0x7D8FB3,
        Font => 0xBF8B5E,
        Executable => 0x5E5CE6,
        DiskImage => 0x8E9AAF,
        Locked => 0xE8A317,
        Other => 0x8E8E93,
    };
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

fn kind_glyph(kind: FileKind) -> Glyph {
    use FileKind::*;
    match kind {
        Folder => Glyph::Folder,
        Image => Glyph::FileImage,
        Video => Glyph::FileVideo,
        Audio => Glyph::FileAudio,
        Archive => Glyph::FileArchive,
        Document | Pdf | Text => Glyph::FileText,
        Spreadsheet => Glyph::FileSheet,
        Presentation => Glyph::FileSlides,
        Code => Glyph::FileCode,
        Font => Glyph::FileFont,
        Executable => Glyph::FileApp,
        DiskImage => Glyph::FileDisc,
        Locked => Glyph::Lock,
        Other => Glyph::File,
    }
}

/// Paints the icon of `entry` centred in `rect` (a square).
pub fn paint_entry(painter: &egui::Painter, rect: Rect, entry: &Entry, _dark: bool) {
    let p = Palette::of(painter.ctx());
    if entry.is_dir() {
        paint(painter, rect, Glyph::Folder, Style::Solid, p.folder);
    } else {
        paint(painter, rect, kind_glyph(entry.file_kind), Style::Filled, tone(entry.file_kind, &p));
    }
    if entry.is_symlink() {
        paint_link_badge(painter, rect, matches!(entry.kind, EntryKind::Symlink { broken: true, .. }));
    }
}

/// Paints the icon of a file or folder known only by its name (suggestions, before it is listed).
pub fn paint_named(painter: &egui::Painter, rect: Rect, name: &str, is_dir: bool) {
    let p = Palette::of(painter.ctx());
    if is_dir {
        paint(painter, rect, Glyph::Folder, Style::Solid, p.folder);
    } else {
        let kind = FileKind::from_name(name);
        paint(painter, rect, kind_glyph(kind), Style::Filled, tone(kind, &p));
    }
}

/// Kind colours a little softer on dark, a little deeper on light, as Apple's system colours are.
fn tone(kind: FileKind, p: &Palette) -> Color32 {
    let c = kind_color(kind);
    if p.dark { c } else { c.lerp_to_gamma(Color32::BLACK, 0.12) }
}

fn paint_link_badge(painter: &egui::Painter, rect: Rect, broken: bool) {
    let s = rect.width().min(rect.height());
    let radius = (s * 0.15).clamp(4.0, 9.0);
    let c = Pos2::new(rect.min.x + radius, rect.max.y - radius);
    let fill = if broken { Color32::from_rgb(0xE0, 0x4F, 0x4F) } else { Color32::from_rgb(0x3A, 0x3A, 0x3C) };
    painter.circle(c, radius, fill, Stroke::new(1.0, Color32::from_white_alpha(200)));
    paint_glyph(painter, Rect::from_center_size(c, vec2(radius * 1.5, radius * 1.5)), Glyph::Forward, Color32::WHITE);
}

/// A thumbnail fitted into `rect`, rounded, with a hairline edge so light images keep their shape.
/// A page with the opening lines of a text file or document, and a label with its type.
pub fn paint_page(painter: &egui::Painter, rect: Rect, text: &str, entry: &Entry) {
    let p = Palette::of(painter.ctx());
    let h = rect.height() * 0.96;
    let page = Rect::from_center_size(rect.center(), vec2(h * 0.78, h));
    let radius = CornerRadius::same(if h > 60.0 { 5 } else { 3 });
    // A soft shadow under paper that stays white, as a printed page would, in either theme.
    painter.rect_filled(page.translate(vec2(0.0, 1.5)).expand(0.5), radius, Color32::from_black_alpha(if p.dark { 90 } else { 26 }));
    painter.rect(page, radius, Color32::from_rgb(0xFC, 0xFC, 0xFB), Stroke::new(1.0, Color32::from_black_alpha(30)), StrokeKind::Inside);

    // The text, small enough that a page's worth of it shows; code in a fixed-width face.
    let pad = (page.width() * 0.09).max(3.0);
    let size = (page.height() * 0.052).clamp(3.0, 9.0);
    let font = if entry.file_kind == FileKind::Code { egui::FontId::monospace(size) } else { egui::FontId::proportional(size) };
    let ink = Color32::from_rgb(0x3C, 0x3C, 0x43);
    let mut job = egui::text::LayoutJob::simple(text.to_string(), font, ink, f32::INFINITY);
    job.wrap.max_width = f32::INFINITY;
    let galley = painter.ctx().fonts_mut(|f| f.layout_job(job));
    let inner = page.shrink(pad);
    painter.with_clip_rect(inner.intersect(painter.clip_rect())).galley(inner.min, galley, ink);

    // The type label at the foot, in the kind's colour: "TXT", "RS", "DOCX".
    let ext = entry.extension().to_uppercase();
    if !ext.is_empty() && ext.len() <= 5 {
        let font = egui::FontId::new((page.height() * 0.1).clamp(7.0, 12.0), egui::FontFamily::Name("strong".into()));
        let label = painter.layout_no_wrap(ext, font.clone(), Color32::WHITE);
        let size = label.size() + vec2(8.0, 2.0);
        let pill = Rect::from_min_size(pos2(page.min.x + pad * 0.6, page.max.y - pad * 0.6 - size.y), size);
        // A band of paper behind the label, so the text above fades out under it rather than touching.
        painter.rect_filled(
            Rect::from_min_max(pos2(page.min.x + 1.0, pill.min.y - 3.0), pos2(page.max.x - 1.0, page.max.y - 1.0)),
            CornerRadius { nw: 0, ne: 0, sw: radius.sw, se: radius.se },
            Color32::from_rgb(0xFC, 0xFC, 0xFB),
        );
        painter.rect_filled(pill, CornerRadius::same(3), kind_color(entry.file_kind));
        painter.galley(pill.center() - label.size() / 2.0, label, Color32::WHITE);
    }
}

/// A round play mark in the middle of a video's picture.
pub fn paint_play_badge(painter: &egui::Painter, shown: Rect) {
    let r = (shown.width().min(shown.height()) * 0.18).clamp(8.0, 20.0);
    let c = shown.center();
    painter.circle(c, r, Color32::from_black_alpha(120), Stroke::new(1.0, Color32::from_white_alpha(170)));
    let t = r * 0.42;
    let tri = vec![c + vec2(-t * 0.7, -t), c + vec2(t * 1.05, 0.0), c + vec2(-t * 0.7, t)];
    painter.add(egui::Shape::convex_polygon(tri, Color32::WHITE, Stroke::NONE));
}

/// Paints a thumbnail fitted into `rect`; returns where the picture went.
pub fn paint_thumbnail(painter: &egui::Painter, rect: Rect, tex: &egui::TextureHandle) -> Rect {
    let size = tex.resolution_vec2();
    let scale = (rect.width() / size.x).min(rect.height() / size.y).min(1.0);
    let r = Rect::from_center_size(rect.center(), size * scale);
    let radius = CornerRadius::same(if r.width().min(r.height()) > 40.0 { 6 } else { 2 });
    // Paper behind see-through pictures (icons, fonts, drawings), which are mostly dark ink.
    painter.rect_filled(r, radius, Color32::from_rgb(0xFC, 0xFC, 0xFB));
    painter.add(
        egui::epaint::RectShape::filled(r, radius, Color32::WHITE)
            .with_texture(tex.id(), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))),
    );
    painter.rect_stroke(r, radius, Stroke::new(1.0, Color32::from_black_alpha(36)), StrokeKind::Inside);
    r
}

// ── buttons ─────────────────────────────────────────────────────────────────────────────────

/// A borderless square button showing a glyph: a fill when hovered, pressed or `on`.
pub fn icon_button(ui: &mut egui::Ui, glyph: Glyph, tip: &str, enabled: bool) -> egui::Response {
    toggle_button(ui, glyph, tip, enabled, false)
}

pub fn toggle_button(ui: &mut egui::Ui, glyph: Glyph, tip: &str, enabled: bool, on: bool) -> egui::Response {
    let sense = if enabled { egui::Sense::click() } else { egui::Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(vec2(34.0, 32.0), sense);
    let p = Palette::of(ui.ctx());
    let fill = if enabled && resp.is_pointer_button_down_on() {
        p.pressed
    } else if on {
        p.selection
    } else if enabled && resp.hovered() {
        p.hover
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), fill);
    let color = if !enabled {
        p.text3.gamma_multiply(0.6)
    } else if on {
        p.text
    } else {
        p.text2
    };
    paint_glyph(ui.painter(), Rect::from_center_size(rect.center(), vec2(16.0, 16.0)), glyph, color);
    resp.on_hover_text(tip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_bundled_icon_renders() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icons");
        for file in std::fs::read_dir(dir).unwrap() {
            let path = file.unwrap().path();
            if path.extension().is_some_and(|e| e == "svg") {
                let tree = resvg::usvg::Tree::from_data(&std::fs::read(&path).unwrap(), &Default::default());
                assert!(tree.is_ok(), "{} does not parse", path.display());
            }
        }
        for glyph in [
            Glyph::Folder,
            Glyph::FileImage,
            Glyph::Settings,
            Glyph::Github,
            Glyph::Heart,
            Glyph::ExternalLink,
            Glyph::Sun,
            Glyph::Moon,
            Glyph::Volume,
            Glyph::Muted,
        ] {
            for style in [Style::Outline, Style::Filled, Style::Solid] {
                let image = rasterize(glyph, style, 48).unwrap();
                assert!(image.pixels().iter().any(|p| p.a() > 0), "{glyph:?} renders blank");
            }
        }
    }
}
