//! The preview pane (Alt+P) and the content renderer it shares with Quick Look (Space).

use std::path::{Path, PathBuf};

use crossbeam_channel::Receiver;
use eframe::egui::{self, ColorImage, RichText, TextureHandle, TextureOptions};
use ferrox_core::{Entry, FileKind, format};

use super::icons;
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
    let pane = app.pane();
    let entry = pane.cursor.as_ref().and_then(|c| pane.find(c)).or_else(|| pane.selection().first().copied()).cloned();
    let Some(entry) = entry else {
        app.preview = Preview::default();
        ui.centered_and_justified(|ui| ui.label(RichText::new("Select a file to preview it").weak()));
        return;
    };
    if app.preview.path.as_ref() != Some(&entry.path) {
        app.preview = Preview::load(ui.ctx(), entry.path.clone(), 1024);
    }
    ui.label(RichText::new(&entry.name).strong().size(15.0));
    let mut facts = vec![entry.file_kind.label().to_string()];
    if !entry.is_dir() {
        facts.push(format::size(entry.size));
    }
    ui.label(RichText::new(facts.join(" · ")).weak());
    ui.label(RichText::new(format!("Modified {}", format::date_full(entry.modified_ms))).weak().small());
    ui.separator();
    content(ui, &mut app.preview, Some(&entry));
}
