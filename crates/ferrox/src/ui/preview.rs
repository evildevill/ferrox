//! The preview pane (Alt+P) and the content renderer it shares with Quick Look (Space).

use std::path::{Path, PathBuf};

use crossbeam_channel::Receiver;
use eframe::egui::{self, ColorImage, RichText, TextureHandle, TextureOptions};
use ferrox_core::{Entry, FileKind, format};

use super::icons;
use super::theme::{self, Palette};
use crate::app::FerroxApp;

const TEXT_LIMIT: usize = 96 * 1024;

pub enum Loaded {
    Image(ColorImage),
    Text(String),
    Folder { items: usize, hidden: usize },
    Nothing,
}

#[derive(Default)]
pub enum Content {
    #[default]
    Empty,
    Loading(Receiver<Loaded>),
    Image(TextureHandle),
    Text(String),
    Folder {
        items: usize,
        hidden: usize,
    },
    Nothing,
}

#[derive(Default)]
pub struct Preview {
    pub path: Option<PathBuf>,
    pub content: Content,
}

impl Preview {
    pub fn load(ctx: &egui::Context, path: PathBuf, max_side: u32) -> Self {
        let p = path.clone();
        let rx = crate::worker::spawn(ctx, move || read(&p, max_side));
        Preview { path: Some(path), content: Content::Loading(rx) }
    }

    /// Turns a finished load into what can be drawn (textures need the context).
    pub fn poll(&mut self, ctx: &egui::Context) {
        let Content::Loading(rx) = &self.content else { return };
        let Ok(loaded) = rx.try_recv() else { return };
        self.content = match loaded {
            Loaded::Image(img) => Content::Image(ctx.load_texture("preview", img, TextureOptions::LINEAR)),
            Loaded::Text(t) => Content::Text(t),
            Loaded::Folder { items, hidden } => Content::Folder { items, hidden },
            Loaded::Nothing => Content::Nothing,
        };
    }
}

fn read(path: &Path, max_side: u32) -> Loaded {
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
        return ferrox_fs::preview::load_image(path, max_side)
            .map(|i| Loaded::Image(crate::worker::to_color_image(&i)))
            .unwrap_or(Loaded::Nothing);
    }
    // Text, code, and extension-less files (README, Makefile) that turn out to be text.
    if (kind.is_textual() || kind == FileKind::Other)
        && let Some(t) = ferrox_fs::preview::read_text(path, TEXT_LIMIT)
    {
        return Loaded::Text(t);
    }
    if kind == FileKind::Locked || !path.is_file() {
        return Loaded::Nothing;
    }
    // PDFs, videos, album covers, fonts, office files: what the thumbnailers make.
    if let Some(img) = ferrox_fs::thumbs::thumbnail(path, max_side.min(512)) {
        return Loaded::Image(crate::worker::to_color_image(&img));
    }
    // An office document without a picture of itself: its text.
    if matches!(kind, FileKind::Document | FileKind::Spreadsheet | FileKind::Presentation)
        && let Some(t) = ferrox_fs::preview::document_text(path, TEXT_LIMIT)
    {
        return Loaded::Text(t);
    }
    Loaded::Nothing
}

/// Draws the content into the space available.
pub fn content(ui: &mut egui::Ui, preview: &mut Preview, entry: Option<&Entry>) {
    preview.poll(ui.ctx());
    match &preview.content {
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
        Content::Text(t) => {
            egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(t.as_str()).monospace().size(12.5)).selectable(true).extend());
            });
        }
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

    if let Content::Text(t) = &app.preview.content {
        ui.add_space(12.0);
        egui::Frame::new().fill(p.control).corner_radius(theme::RADIUS_SM).inner_margin(10).show(ui, |ui| {
            egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(t.as_str()).monospace().size(12.0).color(p.text2)).selectable(true).extend());
            });
        });
    }
}
