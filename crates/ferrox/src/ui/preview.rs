//! The preview pane (Alt+P) and the content renderer it shares with Quick Look (Space).

use std::path::{Path, PathBuf};

use crossbeam_channel::Receiver;
use eframe::egui::{self, ColorImage, RichText, TextureHandle, TextureOptions};
use ferrox_core::{Entry, FileKind, format};
use ferrox_fs::media::MediaInfo;

use super::code_view::CodeView;
use super::icons;
use super::pdf_view::PdfView;
use super::player::{self, Player};
use super::theme::{self, Palette};
use crate::app::FerroxApp;

/// Text shown in the preview pane, and in Quick Look.
const TEXT_LIMIT: usize = 96 * 1024;
const QUICK_LOOK_TEXT_LIMIT: usize = 384 * 1024;

pub enum Loaded {
    /// The picture, and the file's own size in pixels when it is a picture file.
    Image(ColorImage, Option<[u32; 2]>),
    Code(Box<CodeView>),
    Folder {
        items: usize,
        hidden: usize,
    },
    Pdf(Vec<(f32, f32)>),
    Media(MediaInfo, Option<ColorImage>),
    Nothing,
}

#[derive(Default)]
pub enum Content {
    #[default]
    Empty,
    Loading(Receiver<Loaded>),
    Image(TextureHandle),
    Code(Box<CodeView>),
    Folder {
        items: usize,
        hidden: usize,
    },
    Pdf(Box<PdfView>),
    Media(Box<Player>),
    Nothing,
}

#[derive(Default)]
pub struct Preview {
    pub path: Option<PathBuf>,
    pub content: Content,
    /// A picture file's size in pixels.
    pub dims: Option<[u32; 2]>,
}

/// How much a preview shows: a picture and some text in the pane; pages, playback and whole
/// files in Quick Look.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Depth {
    Pane,
    QuickLook,
}

impl Preview {
    pub fn load(ctx: &egui::Context, path: PathBuf, max_side: u32) -> Self {
        Self::start(ctx, path, max_side, Depth::Pane)
    }

    /// Everything Quick Look can show of `path`: PDF pages, video and sound, whole texts.
    pub fn quick_look(ctx: &egui::Context, path: PathBuf) -> Self {
        Self::start(ctx, path, 2048, Depth::QuickLook)
    }

    fn start(ctx: &egui::Context, path: PathBuf, max_side: u32, depth: Depth) -> Self {
        let p = path.clone();
        let rx = crate::worker::spawn(ctx, move || read(&p, max_side, depth));
        Preview { path: Some(path), content: Content::Loading(rx), dims: None }
    }

    /// Turns a finished load into what can be drawn (textures need the context).
    pub fn poll(&mut self, ctx: &egui::Context) {
        let Content::Loading(rx) = &self.content else { return };
        let Ok(loaded) = rx.try_recv() else { return };
        let path = self.path.clone().unwrap_or_default();
        self.content = match loaded {
            Loaded::Image(img, dims) => {
                self.dims = dims;
                Content::Image(ctx.load_texture("preview", img, TextureOptions::LINEAR))
            }
            Loaded::Code(v) => Content::Code(v),
            Loaded::Folder { items, hidden } => Content::Folder { items, hidden },
            Loaded::Pdf(sizes) => Content::Pdf(Box::new(PdfView::new(path, sizes))),
            Loaded::Media(info, cover) => Content::Media(Box::new(Player::new(ctx, path, info, cover))),
            Loaded::Nothing => Content::Nothing,
        };
    }

    /// A line about the content for Quick Look's title: "Rust · 240 lines", "12 pages", "3:05".
    pub fn summary(&self) -> Option<String> {
        match &self.content {
            Content::Code(v) => {
                let lines = format::count(v.lines(), "line", "lines");
                Some(match v.language() {
                    Some(l) => format!("{l} · {lines}"),
                    None => lines,
                })
            }
            Content::Pdf(v) => Some(format::count(v.page_count(), "page", "pages")),
            Content::Media(pl) => {
                let i = pl.info();
                let mut parts = Vec::new();
                if let Some(v) = &i.video {
                    parts.push(format!("{} × {}", v.width, v.height));
                }
                if i.duration > 0.0 {
                    parts.push(player::clock(i.duration));
                }
                Some(parts.join(" · ")).filter(|s| !s.is_empty())
            }
            Content::Image(_) => self.dims.map(|[w, h]| format!("{w} × {h}")),
            Content::Folder { items, .. } => Some(format::count(*items, "item", "items")),
            _ => None,
        }
    }
}

fn read(path: &Path, max_side: u32, depth: Depth) -> Loaded {
    if path.is_dir() {
        return match std::fs::read_dir(path) {
            Ok(rd) => {
                let names: Vec<_> = rd.flatten().map(|e| e.file_name()).collect();
                let hidden = names.iter().filter(|n| n.to_string_lossy().starts_with('.')).count();
                Loaded::Folder { items: names.len(), hidden }
            }
            Err(_) => Loaded::Nothing,
        };
    }
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let kind = FileKind::from_name(&name);
    let ext = ferrox_core::names::split_ext(&name).1.to_lowercase();
    if kind == FileKind::Image && FileKind::is_decodable_image(&ext) {
        let dims = image::image_dimensions(path).ok().map(|(w, h)| [w, h]);
        return ferrox_fs::preview::load_image(path, max_side)
            .map(|i| Loaded::Image(crate::worker::to_color_image(&i), dims))
            .unwrap_or(Loaded::Nothing);
    }
    // Text, code, and extension-less files (README, Makefile) that turn out to be text.
    let limit = if depth == Depth::QuickLook { QUICK_LOOK_TEXT_LIMIT } else { TEXT_LIMIT };
    if (kind.is_textual() || kind == FileKind::Other)
        && let Some(t) = ferrox_fs::preview::read_text(path, limit)
    {
        return Loaded::Code(Box::new(CodeView::new(&name, t)));
    }
    if kind == FileKind::Locked || !path.is_file() {
        return Loaded::Nothing;
    }
    if depth == Depth::QuickLook {
        if kind == FileKind::Pdf
            && let Some(sizes) = ferrox_fs::pdf::page_sizes(path)
        {
            return Loaded::Pdf(sizes);
        }
        let tools = ferrox_fs::media::tools();
        if matches!(kind, FileKind::Video | FileKind::Audio)
            && tools.ffmpeg
            && let Some(info) = ferrox_fs::media::probe(path)
        {
            let cover = if info.cover { ferrox_fs::media::cover(path, 512).map(|c| crate::worker::to_color_image(&c)) } else { None };
            return Loaded::Media(info, cover);
        }
    }
    // PDFs, videos, album covers, fonts, office files: what the thumbnailers make.
    if let Some(img) = ferrox_fs::thumbs::thumbnail(path, max_side.min(512)) {
        return Loaded::Image(crate::worker::to_color_image(&img), None);
    }
    // An office document without a picture of itself: its text.
    if matches!(kind, FileKind::Document | FileKind::Spreadsheet | FileKind::Presentation)
        && let Some(t) = ferrox_fs::preview::document_text(path, TEXT_LIMIT)
    {
        return Loaded::Code(Box::new(CodeView::new(&name, t)));
    }
    Loaded::Nothing
}

/// Draws the content into the space available.
pub fn content(ui: &mut egui::Ui, preview: &mut Preview, entry: Option<&Entry>) {
    preview.poll(ui.ctx());
    match &mut preview.content {
        Content::Empty => {}
        Content::Loading(_) => {
            ui.centered_and_justified(|ui| ui.spinner());
        }
        Content::Image(tex) => {
            let avail = ui.available_size();
            let size = tex.resolution_vec2();
            let scale = (avail.x / size.x).min(avail.y / size.y).min(1.0);
            ui.vertical_centered(|ui| ui.image((tex.id(), size * scale)));
        }
        Content::Code(v) => super::code_view::show(ui, v, 13.0, ("quick-look-code", 0)),
        Content::Pdf(v) => super::pdf_view::show(ui, v, ("quick-look-pdf", 0)),
        Content::Media(pl) => super::player::show(ui, pl),
        Content::Folder { items, hidden } => {
            big_icon(ui, entry);
            ui.vertical_centered(|ui| {
                ui.label(format::count(*items, "item", "items"));
                if *hidden > 0 {
                    ui.label(RichText::new(format!("{hidden} hidden")).weak());
                }
            });
        }
        Content::Nothing => big_icon(ui, entry),
    }
}

fn big_icon(ui: &mut egui::Ui, entry: Option<&Entry>) {
    if let Some(e) = entry {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 120.0), egui::Sense::hover());
        let r = egui::Rect::from_center_size(rect.center(), egui::vec2(110.0, 110.0));
        icons::paint_entry(ui.painter(), r, e, ui.visuals().dark_mode);
    }
}

pub fn show_pane(app: &mut FerroxApp, ui: &mut egui::Ui) {
    let p = Palette::of(ui.ctx());
    let pane = app.pane();
    let entry = pane.cursor.as_ref().and_then(|c| pane.find(c)).or_else(|| pane.selection().first().copied()).cloned();
    let Some(entry) = entry else {
        app.preview = Preview::default();
        let c = ui.max_rect().center() - egui::vec2(0.0, 20.0);
        icons::paint_glyph(ui.painter(), egui::Rect::from_center_size(c, egui::vec2(40.0, 40.0)), icons::Glyph::PreviewPane, p.text3);
        ui.painter().text(
            c + egui::vec2(0.0, 40.0),
            egui::Align2::CENTER_CENTER,
            "Select a file to preview it",
            theme::body(12.5),
            p.text3,
        );
        return;
    };
    if app.preview.path.as_ref() != Some(&entry.path) {
        app.preview = Preview::load(ui.ctx(), entry.path.clone(), 1024);
    }
    app.preview.poll(ui.ctx());

    // The picture: the image itself, else the item's icon, on a quiet rounded box.
    let (frame, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 190.0), egui::Sense::hover());
    ui.painter().rect_filled(frame, theme::RADIUS, p.control);
    match &app.preview.content {
        Content::Image(tex) => {
            icons::paint_thumbnail(ui.painter(), frame.shrink(10.0), tex);
        }
        Content::Loading(_) => {
            ui.put(egui::Rect::from_center_size(frame.center(), egui::vec2(20.0, 20.0)), egui::Spinner::new());
        }
        _ => icons::paint_entry(ui.painter(), egui::Rect::from_center_size(frame.center(), egui::vec2(96.0, 96.0)), &entry, p.dark),
    }
    ui.add_space(12.0);
    ui.label(RichText::new(entry.display_name()).font(theme::strong(14.5)).color(p.text));
    ui.add_space(8.0);

    let mut facts: Vec<(&str, String)> = vec![("Type", if entry.is_dir() { "Folder".into() } else { entry.file_kind.label().to_string() })];
    if !entry.is_dir() {
        facts.push(("Size", format!("{} ({} bytes)", format::size(entry.size), entry.size)));
    }
    if let Content::Folder { items, hidden } = &app.preview.content {
        let mut t = format::count(*items, "item", "items");
        if *hidden > 0 {
            t.push_str(&format!(", {hidden} hidden"));
        }
        facts.push(("Contains", t));
    }
    if let Content::Code(v) = &app.preview.content
        && let Some(l) = v.language()
    {
        facts.push(("Language", l.to_string()));
    }
    facts.push(("Modified", format::date_full(entry.modified_ms)));
    if let Some(parent) = entry.path.parent() {
        facts.push(("Location", super::address::tilde(parent)));
    }
    ui.spacing_mut().interact_size.y = 16.0;
    egui::Grid::new("preview-facts").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
        for (k, v) in facts {
            ui.label(RichText::new(k).size(12.0).color(p.text3));
            ui.add(egui::Label::new(RichText::new(v).size(12.0).color(p.text2)).wrap());
            ui.end_row();
        }
    });

    if let Content::Code(v) = &mut app.preview.content {
        ui.add_space(12.0);
        super::code_view::show(ui, v, 12.0, ("preview-pane-code", 0));
    }
}
