//! The Storage page: what fills a disk (by kind of file, by folder), what was added in the last
//! week and where, and what can be cleaned up, with the files to review and remove.
//!
//! The scan runs on its own threads (`ferrox_fs::storage`); the page shows its progress, the
//! report as soon as everything is counted, and the duplicate files once they are compared.
//! Removing goes through the usual confirmations and jobs; when a job finishes, the page forgets
//! what is gone and counts what was freed.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

use crossbeam_channel::{Receiver, TryRecvError};
use eframe::egui::{self, Color32, CornerRadius, Margin, Rect, Sense, Stroke, pos2, vec2};
use ferrox_core::Location;
use ferrox_core::format::{count, size};
use ferrox_fs::storage::{self, Category, CleanKind, FileItem, Progress, Removal, Report, Tree};

use super::icons::{Glyph, paint_glyph};
use super::theme::{self, Palette};
use crate::app::{Cmd, FerroxApp};

/// What the page shows.
#[derive(Debug, Clone, Copy, PartialEq)]
enum View {
    Overview,
    Category(Category),
    Recent,
    Largest,
    Folder(u32),
    Clean(CleanKind),
}

pub struct StoragePage {
    pub root: PathBuf,
    progress: Arc<Progress>,
    rx: Option<Receiver<Option<Report>>>,
    report: Option<Report>,
    view: View,
    /// Files ticked in the file lists (a category, the newest, the largest).
    chosen: HashSet<PathBuf>,
    /// A job finished: look again for what is gone.
    pub recheck: bool,
    freed: u64,
    failed: bool,
}

impl StoragePage {
    pub fn new(root: PathBuf) -> Self {
        let (progress, rx) = storage::start(storage::Options::for_root(root.clone()));
        StoragePage {
            root,
            progress,
            rx: Some(rx),
            report: None,
            view: View::Overview,
            chosen: HashSet::new(),
            recheck: false,
            freed: 0,
            failed: false,
        }
    }

    pub fn scanning(&self) -> bool {
        self.rx.is_some()
    }

    pub fn rescan(&mut self) {
        let view = self.view;
        *self = StoragePage::new(self.root.clone());
        // A folder's number may mean another folder in the new scan.
        self.view = if matches!(view, View::Folder(_)) { View::Overview } else { view };
    }

    /// Takes in what the scan sent, and forgets removed files.
    fn pump(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.rx {
            loop {
                match rx.try_recv() {
                    Ok(Some(new)) => {
                        // The report with duplicates replaces the first; keep what was ticked.
                        if let Some(old) = &self.report {
                            let mut new = new;
                            for s in &mut new.cleanup {
                                if let Some(o) = old.cleanup.iter().find(|o| o.kind == s.kind) {
                                    for it in &mut s.items {
                                        if let Some(was) = o.items.iter().find(|w| w.path == it.path) {
                                            it.pick = was.pick;
                                        }
                                    }
                                }
                            }
                            self.report = Some(new);
                            self.recheck = true;
                        } else {
                            self.report = Some(new);
                        }
                    }
                    Ok(None) => self.failed = self.report.is_none(),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        self.rx = None;
                        break;
                    }
                }
            }
        }
        if self.rx.is_some() {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
        if std::mem::take(&mut self.recheck)
            && let Some(r) = &mut self.report
        {
            let trash = dirs::data_local_dir().map(|d| d.join("Trash"));
            let trash_empty = ferrox_fs::trash::Trash::home().is_empty();
            let gone = |p: &Path| if trash.as_deref() == Some(p) { trash_empty } else { p.symlink_metadata().is_err() };
            self.freed += r.forget(&gone);
            self.chosen.retain(|p| !gone(p));
        }
    }
}

impl Drop for StoragePage {
    fn drop(&mut self) {
        self.progress.cancel.store(true, Relaxed);
    }
}

pub fn color(c: Category) -> Color32 {
    let (r, g, b) = match c {
        Category::Images => (0xE8, 0xA3, 0x3D),
        Category::Videos => (0xE0, 0x5A, 0x7E),
        Category::Music => (0xA6, 0x6C, 0xE0),
        Category::Documents => (0x3D, 0x8B, 0xE8),
        Category::Archives => (0x9C, 0x7A, 0x5B),
        Category::Installers => (0x2F, 0xB3, 0x9A),
        Category::DiskImages => (0x60, 0x7D, 0x8B),
        Category::Code => (0x5C, 0x6B, 0xC0),
        Category::AppData => (0x26, 0xA6, 0xD1),
        Category::Caches => (0xF0, 0x7D, 0x3C),
        Category::Build => (0xC2, 0xA2, 0x2E),
        Category::Trash => (0xE0, 0x4F, 0x4F),
        Category::System => (0x7E, 0x8A, 0x97),
        Category::Other => (0xA5, 0xAC, 0xB3),
    };
    Color32::from_rgb(r, g, b)
}

fn glyph(c: Category) -> Glyph {
    match c {
        Category::Images => Glyph::Pictures,
        Category::Videos => Glyph::Videos,
        Category::Music => Glyph::Music,
        Category::Documents => Glyph::Documents,
        Category::Archives => Glyph::FileArchive,
        Category::Installers => Glyph::FileApp,
        Category::DiskImages => Glyph::FileDisc,
        Category::Code => Glyph::FileCode,
        Category::AppData => Glyph::Settings,
        Category::Caches => Glyph::Refresh,
        Category::Build => Glyph::FileCode,
        Category::Trash => Glyph::Trash,
        Category::System => Glyph::Desktop,
        Category::Other => Glyph::File,
    }
}

fn clean_glyph(k: CleanKind) -> Glyph {
    match k {
        CleanKind::Trash => Glyph::Trash,
        CleanKind::Caches => Glyph::Refresh,
        CleanKind::Build => Glyph::FileCode,
        CleanKind::Installers => Glyph::Downloads,
        CleanKind::Extracted => Glyph::FileArchive,
        CleanKind::Duplicates => Glyph::Copy,
        CleanKind::OldLarge => Glyph::Clock,
    }
}

/// `~/Pictures/a.jpg` for paths in the home folder.
pub fn shown(path: &Path) -> String {
    let home = crate::app::home();
    match path.strip_prefix(&home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

fn name_of(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string())
}

/// `2,453,848`.
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn percent(part: u64, whole: u64) -> String {
    if whole == 0 {
        return String::new();
    }
    let v = part as f64 * 100.0 / whole as f64;
    if v > 0.0 && v < 1.0 { "<1%".into() } else { format!("{v:.0}%") }
}

/// Places that can be looked at: home and the drives in the sidebar.
fn roots(app: &FerroxApp) -> Vec<(String, PathBuf)> {
    let home = crate::app::home();
    let mut v = vec![("Home folder".to_string(), home)];
    for (m, _) in &app.places.mounts {
        if !v.iter().any(|(_, p)| p == &m.mount_point) {
            v.push((m.label.clone(), m.mount_point.clone()));
        }
    }
    v
}

// ── layout ───────────────────────────────────────────────────────────────────────────────────
//
// One centred column, at most `MAX_W` wide, on the card. Sections are cards ("surfaces") a
// little lighter than the page, with the same corner radius, spacing and type scale throughout:
// 24 pt section titles apart by `SECTION`, `GAP` between cards, rows of `ROW` with a tinted icon
// chip, the name and a quiet second line, and the size right-aligned.

const MAX_W: f32 = 1040.0;
const GAP: f32 = 14.0;
const SECTION: f32 = 30.0;
const PAD: f32 = 20.0;
const ROW: f32 = 56.0;
const R: u8 = 12;

/// The page's surfaces: a touch lighter than the card behind them.
fn surface(p: &Palette) -> Color32 {
    if p.dark { Color32::from_white_alpha(9) } else { Color32::from_white_alpha(150) }
}

/// A surface under the pointer.
fn surface_hover(p: &Palette) -> Color32 {
    if p.dark { Color32::from_white_alpha(18) } else { Color32::from_white_alpha(230) }
}

fn track(p: &Palette) -> Color32 {
    if p.dark { Color32::from_white_alpha(20) } else { Color32::from_black_alpha(13) }
}

fn shadow(p: &Palette) -> egui::Shadow {
    egui::Shadow { offset: [0, 1], blur: 6, spread: 0, color: Color32::from_black_alpha(if p.dark { 40 } else { 10 }) }
}

/// `add` in a column `MAX_W` wide (or less), centred.
fn centered<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let full = ui.available_width();
    let w = (full - 2.0 * 28.0).clamp(200.0, MAX_W);
    let pad = ((full - w) / 2.0).max(0.0);
    ui.horizontal_top(|ui| {
        ui.add_space(pad);
        ui.vertical(|ui| {
            ui.set_width(w);
            add(ui)
        })
        .inner
    })
    .inner
}

/// A card: the page's surface with a hairline border and a soft shadow.
fn card<R>(ui: &mut egui::Ui, p: &Palette, pad: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(surface(p))
        .stroke(Stroke::new(1.0, p.divider))
        .corner_radius(R)
        .shadow(shadow(p))
        .inner_margin(Margin::same(pad as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// Text laid out on one line, cut with "…" to `max_w`.
fn line(ui: &egui::Ui, s: impl Into<String>, font: egui::FontId, color: Color32, max_w: f32) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(s.into(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_w.max(1.0));
    ui.fonts_mut(|f| f.layout_job(job))
}

/// Text wrapped to at most `rows` lines.
fn para(ui: &egui::Ui, s: impl Into<String>, font: egui::FontId, color: Color32, max_w: f32, rows: usize) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(s.into(), font, color, max_w.max(1.0));
    job.wrap.max_rows = rows;
    job.wrap.overflow_character = Some('…');
    ui.fonts_mut(|f| f.layout_job(job))
}

/// A rounded square tinted with `tint`, with the glyph in it.
fn chip(painter: &egui::Painter, center: egui::Pos2, side: f32, glyph: Glyph, tint: Color32) {
    let r = Rect::from_center_size(center, vec2(side, side));
    painter.rect_filled(r, (side * 0.28) as u8, tint.gamma_multiply(0.16));
    paint_glyph(painter, Rect::from_center_size(center, vec2(side * 0.5, side * 0.5)), glyph, tint);
}

/// A section's title and a line under it, with an optional link on the right; whether the
/// link was clicked.
fn section_title(ui: &mut egui::Ui, p: &Palette, title: &str, sub: &str, link: Option<&str>) -> bool {
    let mut clicked = false;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(egui::RichText::new(title).font(theme::strong(17.0)).color(p.text));
            if !sub.is_empty() {
                ui.label(egui::RichText::new(sub).size(theme::SMALL + 0.5).color(p.text3));
            }
        });
        if let Some(l) = link {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                clicked = link_button(ui, p, l).clicked();
            });
        }
    });
    ui.add_space(12.0);
    clicked
}

/// An accent text link with a chevron, underlined on hover.
fn link_button(ui: &mut egui::Ui, p: &Palette, text: &str) -> egui::Response {
    link(ui, p, &format!("{text}  ›"))
}

/// An accent text link.
fn link(ui: &mut egui::Ui, p: &Palette, text: &str) -> egui::Response {
    let g = line(ui, text, theme::body(theme::BODY), p.accent, 300.0);
    let (r, resp) = ui.allocate_exact_size(g.size() + vec2(8.0, 8.0), Sense::click());
    ui.painter().galley(r.min + vec2(4.0, 4.0), g.clone(), p.accent);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        ui.painter().hline(r.min.x + 4.0..=r.min.x + 4.0 + g.size().x, r.max.y - 3.0, Stroke::new(1.0, p.accent));
    }
    resp
}

/// A quiet rounded button with an optional glyph.
fn pill(ui: &mut egui::Ui, p: &Palette, glyph: Option<Glyph>, text: &str) -> egui::Response {
    let g = line(ui, text, theme::body(theme::BODY), p.text, 400.0);
    let icon = if glyph.is_some() { 22.0 } else { 0.0 };
    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + icon + 24.0, 32.0), Sense::click());
    let fill = if resp.is_pointer_button_down_on() {
        p.pressed
    } else if resp.hovered() {
        p.hover
    } else {
        surface(p)
    };
    ui.painter().rect(r, 8, fill, Stroke::new(1.0, p.divider), egui::StrokeKind::Inside);
    let mut x = r.min.x + 12.0;
    if let Some(gl) = glyph {
        paint_glyph(ui.painter(), Rect::from_center_size(pos2(x + 8.0, r.center().y), vec2(15.0, 15.0)), gl, p.text2);
        x += icon;
    }
    ui.painter().galley(pos2(x, r.center().y - g.size().y / 2.0), g, p.text);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

fn hover_cursor(ui: &egui::Ui, resp: &egui::Response) {
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
}

// ── the page ─────────────────────────────────────────────────────────────────────────────────

pub fn show(app: &mut FerroxApp, ui: &mut egui::Ui) {
    let p = Palette::of(ui.ctx());
    let roots = roots(app);
    let FerroxApp { tabs, active_tab, queue, .. } = app;
    let Some(page) = tabs[*active_tab].storage.as_mut() else { return };
    page.pump(ui.ctx());
    let mut q = Vec::new();
    ui.add_space(18.0);
    centered(ui, |ui| header(ui, &p, page, &roots, &mut q));
    ui.add_space(16.0);
    if page.report.is_none() {
        counting(ui, &p, page);
    } else {
        match page.view {
            View::Overview => overview(ui, &p, page, &mut q),
            View::Category(c) => category(ui, &p, page, c, &mut q),
            View::Recent => recent(ui, &p, page, &mut q),
            View::Largest => largest(ui, &p, page, &mut q),
            View::Folder(n) => folder(ui, &p, page, n, &mut q),
            View::Clean(k) => clean(ui, &p, page, k, &mut q),
        }
    }
    queue.extend(q);
}

fn header(ui: &mut egui::Ui, p: &Palette, page: &mut StoragePage, roots: &[(String, PathBuf)], q: &mut Vec<Cmd>) {
    ui.horizontal(|ui| {
        ui.set_min_height(36.0);
        if page.view == View::Overview {
            let (r, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
            chip(ui.painter(), r.center(), 36.0, Glyph::Storage, p.accent);
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(egui::RichText::new("Storage").font(theme::strong(21.0)).color(p.text));
                ui.label(egui::RichText::new("What fills your disk, and what can go").size(theme::SMALL).color(p.text3));
            });
        } else if pill(ui, p, Some(Glyph::Back), "Overview").clicked() {
            page.view = View::Overview;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if !page.scanning() && pill(ui, p, Some(Glyph::Refresh), "Scan again").on_hover_text("Count everything again (F5)").clicked() {
                page.rescan();
            }
            let label = roots.iter().find(|(_, r)| *r == page.root).map(|(l, _)| l.clone()).unwrap_or_else(|| shown(&page.root));
            let icon = if page.root == crate::app::home() { Glyph::Home } else { Glyph::Drive };
            let pick = pill(ui, p, Some(icon), &format!("{label}   ▾"));
            egui::Popup::menu(&pick).width(250.0).show(|ui| {
                super::menus::frame(ui, 250.0);
                for (l, r) in roots {
                    let icon = if *r == crate::app::home() { Glyph::Home } else { Glyph::Drive };
                    if super::menus::item(ui, Some(icon), l, "", true, *r == page.root).clicked() {
                        q.push(Cmd::OpenStorage(Some(r.clone())));
                    }
                }
            });
            if page.scanning() && page.report.is_some() {
                let pr = &page.progress;
                let text = if pr.phase.load(Relaxed) == storage::PHASE_DUPLICATES {
                    let (done, all) = (pr.hashed.load(Relaxed), pr.to_hash.load(Relaxed).max(1));
                    format!("Comparing files… {}%", (done * 100 / all).min(99))
                } else {
                    "Counting…".to_string()
                };
                ui.label(egui::RichText::new(text).color(p.text2));
                ui.add(egui::Spinner::new().size(14.0).color(p.text2));
            }
            if page.freed > 0 {
                let green = Color32::from_rgb(0x2F, 0xA8, 0x62);
                egui::Frame::new().fill(green.gamma_multiply(0.14)).corner_radius(16).inner_margin(Margin::symmetric(12, 6)).show(
                    ui,
                    |ui| {
                        ui.label(egui::RichText::new(format!("✓  {} freed", size(page.freed))).color(green).strong());
                    },
                );
            }
        });
    });
}

fn counting(ui: &mut egui::Ui, p: &Palette, page: &StoragePage) {
    let h = ui.available_height();
    ui.add_space((h * 0.28).max(20.0));
    ui.vertical_centered(|ui| {
        if page.failed {
            ui.label(egui::RichText::new("This place couldn't be read.").font(theme::strong(17.0)).color(p.text));
            return;
        }
        // A ring that turns while counting.
        let (r, _) = ui.allocate_exact_size(vec2(84.0, 84.0), Sense::hover());
        let c = r.center();
        ui.painter().circle_stroke(c, 34.0, Stroke::new(8.0, track(p)));
        let t = ui.input(|i| i.time) as f32;
        let a0 = t * 4.0;
        let pts: Vec<egui::Pos2> = (0..=32).map(|k| a0 + k as f32 / 32.0 * 1.6).map(|a| c + 34.0 * vec2(a.cos(), a.sin())).collect();
        ui.painter().add(egui::Shape::line(pts, Stroke::new(8.0, p.accent)));
        ui.ctx().request_repaint();
        ui.add_space(18.0);
        ui.label(egui::RichText::new(format!("Looking through {}", shown(&page.root))).font(theme::strong(18.0)).color(p.text));
        ui.add_space(6.0);
        let pr = &page.progress;
        ui.label(
            egui::RichText::new(format!("{} files  ·  {}", grouped(pr.files.load(Relaxed)), size(pr.bytes.load(Relaxed))))
                .font(theme::body(15.0))
                .color(p.text2),
        );
        ui.add_space(4.0);
        ui.label(egui::RichText::new("You can keep using Ferrox meanwhile.").color(p.text3));
    });
}

// ── charts ───────────────────────────────────────────────────────────────────────────────────

/// A ring of coloured arcs, one per kind; the kind under the pointer (and whether it was clicked).
fn donut(ui: &mut egui::Ui, p: &Palette, parts: &[(Category, u64)], whole: u64, side: f32) -> (Option<Category>, bool) {
    use std::f32::consts::{FRAC_PI_2, TAU};
    let (rect, resp) = ui.allocate_exact_size(vec2(side, side), Sense::click());
    let c = rect.center();
    let thick = side * 0.12;
    let r = side / 2.0 - thick / 2.0 - 4.0;
    ui.painter().circle_stroke(c, r, Stroke::new(thick, track(p)));
    let hover_angle = resp.hover_pos().and_then(|h| {
        let d = h - c;
        (d.length() > r - thick && d.length() < r + thick).then(|| (d.y.atan2(d.x) + FRAC_PI_2).rem_euclid(TAU))
    });
    let mut hovered = None;
    let mut start = 0.0f32;
    for (cat, b) in parts.iter().filter(|(_, b)| *b > 0) {
        let sweep = TAU * *b as f32 / whole.max(1) as f32;
        if hover_angle.is_some_and(|a| a >= start && a < start + sweep) {
            hovered = Some(*cat);
        }
        start += sweep;
    }
    let mut start = 0.0f32;
    for (cat, b) in parts.iter().filter(|(_, b)| *b > 0) {
        let sweep = TAU * *b as f32 / whole.max(1) as f32;
        let gap = if sweep > 0.05 { 0.022 } else { 0.0 };
        let (a0, a1) = (start + gap / 2.0 - FRAC_PI_2, start + sweep - gap / 2.0 - FRAC_PI_2);
        let n = ((sweep * 48.0) as usize).max(2);
        let lift = if hovered == Some(*cat) { 5.0 } else { 0.0 };
        let pts: Vec<egui::Pos2> = (0..=n).map(|k| a0 + (a1 - a0) * k as f32 / n as f32).map(|a| c + r * vec2(a.cos(), a.sin())).collect();
        let col = if hovered.is_some() && hovered != Some(*cat) { color(*cat).gamma_multiply(0.45) } else { color(*cat) };
        ui.painter().add(egui::Shape::line(pts, Stroke::new(thick + lift, col)));
        start += sweep;
    }
    // In the middle: the total, or the kind under the pointer.
    let (big, small) = match hovered {
        Some(cat) => {
            let b = parts.iter().find(|(c, _)| *c == cat).map(|(_, b)| *b).unwrap_or(0);
            (size(b), format!("{} · {}", cat.label(), percent(b, whole)))
        }
        None => (size(whole), "in use".to_string()),
    };
    let g1 = line(ui, big, theme::strong(side * 0.13), p.text, r * 1.5);
    let g2 = line(ui, small, theme::body(theme::SMALL), p.text3, r * 1.5);
    let top = c.y - (g1.size().y + g2.size().y) / 2.0;
    ui.painter().galley(pos2(c.x - g1.size().x / 2.0, top), g1.clone(), p.text);
    ui.painter().galley(pos2(c.x - g2.size().x / 2.0, top + g1.size().y), g2, p.text3);
    if hovered.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    (hovered, resp.clicked() && hovered.is_some())
}

/// One rounded bar made of coloured parts; the part clicked, if any.
fn stacked_bar(ui: &mut egui::Ui, p: &Palette, parts: &[(Category, u64)], whole: u64, h: f32, id: &str) -> Option<Category> {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    let r = (h / 2.0) as u8;
    ui.painter().rect_filled(rect, r, track(p));
    if whole == 0 {
        return None;
    }
    let shown: Vec<&(Category, u64)> = parts.iter().filter(|(_, b)| *b > 0).collect();
    let mut x = rect.min.x;
    let mut clicked = None;
    for (i, (c, b)) in shown.iter().enumerate() {
        let w = (rect.width() * *b as f32 / whole as f32).max(2.0);
        let seg = Rect::from_min_max(pos2(x, rect.min.y), pos2((x + w).min(rect.max.x), rect.max.y));
        x += w;
        let corners = CornerRadius {
            nw: if i == 0 { r } else { 0 },
            sw: if i == 0 { r } else { 0 },
            ne: if i + 1 == shown.len() { r } else { 0 },
            se: if i + 1 == shown.len() { r } else { 0 },
        };
        let resp = ui.interact(seg, egui::Id::unique(("storage-bar", id, i)), Sense::click());
        let fill = if resp.hovered() { color(*c).gamma_multiply(0.75) } else { color(*c) };
        ui.painter().rect_filled(seg, corners, fill);
        if i > 0 {
            ui.painter().vline(seg.min.x, seg.y_range(), Stroke::new(2.0, surface_solid(p)));
        }
        hover_cursor(ui, &resp);
        if resp.on_hover_text(format!("{}  ·  {}  ·  {}", c.label(), size(*b), percent(*b, whole))).clicked() {
            clicked = Some(*c);
        }
    }
    clicked
}

/// The surface's colour over the card, for the gaps between bar segments.
fn surface_solid(p: &Palette) -> Color32 {
    theme::solid(surface(p), p.card)
}

/// A slim bar `frac` full.
fn meter(painter: &egui::Painter, p: &Palette, r: Rect, frac: f32, tint: Color32) {
    let rad = (r.height() / 2.0) as u8;
    painter.rect_filled(r, rad, track(p));
    let w = (r.width() * frac.clamp(0.0, 1.0)).max(r.height());
    painter.rect_filled(Rect::from_min_size(r.min, vec2(w, r.height())), rad, tint);
}

// ── rows ─────────────────────────────────────────────────────────────────────────────────────

/// What a row shows.
struct RowSpec<'a> {
    glyph: Glyph,
    tint: Color32,
    name: &'a str,
    sub: &'a str,
    bytes: u64,
    /// A bar under the size, this full.
    frac: Option<f32>,
    /// A tick box, ticked or not.
    tick: Option<bool>,
    /// A chevron: clicking goes somewhere.
    chevron: bool,
}

/// A row in a list card: [tick] chip · name and second line · size (and bar) [›]. A divider is
/// drawn above every row but the first.
fn row(ui: &mut egui::Ui, p: &Palette, spec: RowSpec<'_>, first: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
    let painter = ui.painter();
    if spec.tick == Some(true) {
        painter.rect_filled(rect.shrink2(vec2(6.0, 3.0)), 8, p.selection);
    } else if resp.hovered() {
        painter.rect_filled(rect.shrink2(vec2(6.0, 3.0)), 8, p.hover);
    }
    let mut x = rect.min.x + 16.0;
    if !first {
        painter.hline(x + if spec.tick.is_some() { 34.0 } else { 0.0 } + 46.0..=rect.max.x - 16.0, rect.min.y, Stroke::new(1.0, p.divider));
    }
    let cy = rect.center().y;
    if let Some(t) = spec.tick {
        let b = Rect::from_center_size(pos2(x + 9.0, cy), vec2(18.0, 18.0));
        if t {
            painter.rect_filled(b, 5, p.accent);
            let ink = if p.dark { Color32::BLACK } else { Color32::WHITE };
            paint_glyph(painter, b.shrink(3.0), Glyph::Check, ink);
        } else {
            painter.rect_stroke(b, 5, Stroke::new(1.4, if resp.hovered() { p.text2 } else { p.text3 }), egui::StrokeKind::Inside);
        }
        x += 34.0;
    }
    chip(painter, pos2(x + 18.0, cy), 36.0, spec.glyph, spec.tint);
    x += 46.0;
    let mut right = rect.max.x - 16.0;
    if spec.chevron {
        paint_glyph(painter, Rect::from_center_size(pos2(right - 6.0, cy), vec2(12.0, 12.0)), Glyph::ChevronRight, p.text3);
        right -= 24.0;
    }
    let sz = line(ui, size(spec.bytes), theme::strong(theme::BODY), p.text, 140.0);
    let size_w = sz.size().x.max(if spec.frac.is_some() { 96.0 } else { 0.0 });
    match spec.frac {
        Some(f) => {
            painter.galley(pos2(right - sz.size().x, cy - sz.size().y - 1.0), sz.clone(), p.text);
            meter(painter, p, Rect::from_min_size(pos2(right - size_w, cy + 5.0), vec2(size_w, 4.0)), f, spec.tint);
        }
        None => painter.galley(pos2(right - sz.size().x, cy - sz.size().y / 2.0), sz.clone(), p.text),
    }
    let w = right - size_w - 20.0 - x;
    let name = line(ui, spec.name, theme::body(theme::BODY + 0.5), p.text, w);
    let sub = line(ui, spec.sub, theme::body(theme::SMALL), p.text3, w);
    let top = cy - (name.size().y + sub.size().y + 2.0) / 2.0;
    painter.galley(pos2(x, top), name.clone(), p.text);
    painter.galley(pos2(x, top + name.size().y + 2.0), sub, p.text3);
    hover_cursor(ui, &resp);
    resp
}

/// The menu of a file or folder row.
fn item_menu(resp: &egui::Response, path: &Path, folder: bool, q: &mut Vec<Cmd>) {
    resp.context_menu(|ui| {
        super::menus::frame(ui, 230.0);
        if folder {
            super::menus::command(ui, Some(Glyph::FolderOpen), "Open folder", Cmd::Go(Location::Dir(path.to_path_buf())), q);
        } else {
            super::menus::command(ui, Some(Glyph::FolderOpen), "Open", Cmd::Open(vec![path.to_path_buf()]), q);
        }
        super::menus::command(ui, Some(Glyph::Folder), "Show in folder", Cmd::Reveal(path.to_path_buf()), q);
        if super::menus::item(ui, Some(Glyph::Link), "Copy path", "", true, false).clicked() {
            ui.ctx().copy_text(path.display().to_string());
            q.push(Cmd::Toast("Path copied".into()));
        }
        super::menus::separator(ui);
        super::menus::command(ui, Some(Glyph::Trash), "Move to Trash…", Cmd::Remove { paths: vec![path.to_path_buf()], delete: false }, q);
        super::menus::command(
            ui,
            Some(Glyph::Delete),
            "Delete for good…",
            Cmd::Remove { paths: vec![path.to_path_buf()], delete: true },
            q,
        );
    });
}

// ── the overview ─────────────────────────────────────────────────────────────────────────────

fn overview(ui: &mut egui::Ui, p: &Palette, page: &mut StoragePage, q: &mut Vec<Cmd>) {
    let Some(r) = page.report.as_ref() else { return };
    let mut go = None;
    let salt = ("storage-overview", 0);
    let out = super::files::smooth_area(ui, salt, None).show(ui, |ui| {
        centered(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(GAP, GAP);
            hero(ui, p, r, page.scanning(), &mut go);
            ui.add_space(SECTION - GAP);
            kinds(ui, p, r, &mut go);
            ui.add_space(SECTION - GAP);
            week(ui, p, r, &mut go, q);
            ui.add_space(SECTION - GAP);
            cleanup(ui, p, r, page.scanning(), &mut go);
            ui.add_space(SECTION - GAP);
            biggest(ui, p, r, &mut go, q);
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(format!(
                    "Counted in {} · sizes are the space files take on the disk, hard links once.",
                    if r.took.as_secs_f32() < 1.0 { "under a second".to_string() } else { format!("{:.1} s", r.took.as_secs_f32()) }
                ))
                .size(theme::SMALL)
                .color(p.text3),
            );
            ui.add_space(24.0);
        });
    });
    super::files::remember_scroll(ui, salt, &out);
    if let Some(v) = go {
        page.view = v;
    }
}

/// The ring, the disk and the headline numbers.
fn hero(ui: &mut egui::Ui, p: &Palette, r: &Report, scanning: bool, go: &mut Option<View>) {
    card(ui, p, 24.0, |ui| {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 28.0;
            let parts: Vec<(Category, u64)> = Category::ALL.iter().map(|&c| (c, r.category(c).bytes)).collect();
            if let (Some(c), true) = donut(ui, p, &parts, r.bytes, 196.0) {
                *go = Some(View::Category(c));
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.add_space(4.0);
                let title = if r.root == crate::app::home() { "Home folder".to_string() } else { name_of(&r.root) };
                ui.label(egui::RichText::new(title).font(theme::strong(22.0)).color(p.text));
                ui.label(
                    egui::RichText::new(format!("{}  ·  {} files in {} folders", shown(&r.root), grouped(r.files), grouped(r.dirs)))
                        .color(p.text2),
                );
                ui.add_space(16.0);
                if let Some(s) = r.space.filter(|s| s.total > 0) {
                    ui.label(egui::RichText::new("ON THE DISK").size(theme::SMALL - 1.0).color(p.text3).strong());
                    disk(ui, p, r.bytes, s);
                    ui.add_space(16.0);
                }
                // Headline numbers.
                let freeable: u64 = r.cleanup.iter().filter(|s| s.kind != CleanKind::OldLarge).map(|s| s.picked_bytes()).sum();
                let tiles = [
                    (Glyph::Clock, "New this week", format!("+{}", size(r.recent.bytes)), Some(View::Recent)),
                    (
                        Glyph::Sparkles,
                        "Can be freed",
                        if scanning && freeable == 0 { "…".into() } else { size(freeable) },
                        r.cleanup.first().map(|s| View::Clean(s.kind)),
                    ),
                    (Glyph::File, "Largest file", r.largest.first().map(|f| size(f.bytes)).unwrap_or_default(), Some(View::Largest)),
                ];
                let w = ui.available_width();
                let tw = (w - 2.0 * 10.0) / 3.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    for (g, label, value, view) in tiles {
                        let (rect, resp) = ui.allocate_exact_size(vec2(tw, 64.0), Sense::click());
                        let fill = if resp.hovered() { p.hover } else { track(p).gamma_multiply(0.55) };
                        ui.painter().rect_filled(rect, 10, fill);
                        paint_glyph(ui.painter(), Rect::from_min_size(rect.min + vec2(12.0, 12.0), vec2(14.0, 14.0)), g, p.accent);
                        ui.painter().galley(
                            rect.min + vec2(32.0, 11.0),
                            line(ui, label, theme::body(theme::SMALL), p.text3, tw - 40.0),
                            p.text3,
                        );
                        ui.painter().galley(rect.min + vec2(12.0, 31.0), line(ui, value, theme::strong(17.0), p.text, tw - 24.0), p.text);
                        hover_cursor(ui, &resp);
                        if resp.clicked() {
                            *go = view;
                        }
                    }
                });
            });
        });
        if r.unreadable > 0 {
            ui.add_space(12.0);
            ui.label(
                egui::RichText::new(format!(
                    "{} couldn't be read: they belong to the system or another user.",
                    count(r.unreadable as usize, "folder", "folders")
                ))
                .size(theme::SMALL)
                .color(p.text3),
            );
        }
    });
}

/// The disk: what this place takes, what the rest takes, what is free.
fn disk(ui: &mut egui::Ui, p: &Palette, here: u64, s: ferrox_fs::places::Space) {
    let used = s.total.saturating_sub(s.free);
    let here = here.min(used);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 10.0), Sense::hover());
    ui.painter().rect_filled(rect, 5, track(p));
    let wu = rect.width() * used as f32 / s.total as f32;
    let wh = rect.width() * here as f32 / s.total as f32;
    let other = if p.dark { Color32::from_white_alpha(70) } else { Color32::from_black_alpha(55) };
    ui.painter().rect_filled(Rect::from_min_size(rect.min, vec2(wu.max(10.0), 10.0)), 5, other);
    ui.painter().rect_filled(Rect::from_min_size(rect.min, vec2(wh.max(10.0), 10.0)), 5, p.accent);
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        for (c, label) in [
            (p.accent, format!("This place {}", size(here))),
            (other, format!("Everything else {}", size(used - here))),
            (track(p), format!("Free {} of {}", size(s.free), size(s.total))),
        ] {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (d, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                ui.painter().circle_filled(d.center(), 4.0, c);
                ui.label(egui::RichText::new(label).size(theme::SMALL).color(p.text2));
            });
        }
    });
}

/// Every kind as a tile: chip, name, size, share.
fn kinds(ui: &mut egui::Ui, p: &Palette, r: &Report, go: &mut Option<View>) {
    section_title(ui, p, "What's using space", "By kind of file. Click one to see its biggest files.", None);
    let mut cats: Vec<Category> = Category::ALL.iter().copied().filter(|&c| r.category(c).bytes > 0).collect();
    cats.sort_by_key(|&c| std::cmp::Reverse(r.category(c).bytes));
    let w = ui.available_width();
    let cols = ((w + GAP) / (220.0 + GAP)).floor().clamp(1.0, 4.0) as usize;
    let tw = (w - GAP * (cols - 1) as f32) / cols as f32;
    for chunk in cats.chunks(cols) {
        ui.horizontal(|ui| {
            for &c in chunk {
                let st = r.category(c);
                let (rect, resp) = ui.allocate_exact_size(vec2(tw, 92.0), Sense::click());
                let fill = if resp.hovered() { surface_hover(p) } else { surface(p) };
                ui.painter().rect(
                    rect,
                    R,
                    fill,
                    Stroke::new(1.0, if resp.hovered() { color(c).gamma_multiply(0.6) } else { p.divider }),
                    egui::StrokeKind::Inside,
                );
                let painter = ui.painter();
                chip(painter, rect.min + vec2(30.0, 30.0), 32.0, glyph(c), color(c));
                let x = rect.min.x + 56.0;
                let tw2 = rect.max.x - 14.0 - x;
                painter.galley(pos2(x, rect.min.y + 13.0), line(ui, c.label(), theme::body(theme::BODY), p.text2, tw2), p.text2);
                painter.galley(pos2(x, rect.min.y + 31.0), line(ui, size(st.bytes), theme::strong(18.0), p.text, tw2), p.text);
                let pct = line(ui, percent(st.bytes, r.bytes), theme::body(theme::SMALL), p.text3, 60.0);
                let bar = Rect::from_min_max(
                    pos2(rect.min.x + 16.0, rect.max.y - 18.0),
                    pos2(rect.max.x - 24.0 - pct.size().x, rect.max.y - 13.0),
                );
                meter(painter, p, bar, st.bytes as f32 / r.bytes.max(1) as f32, color(c));
                painter.galley(pos2(rect.max.x - 14.0 - pct.size().x, bar.center().y - pct.size().y / 2.0), pct, p.text3);
                hover_cursor(ui, &resp);
                if resp.on_hover_text(c.about()).clicked() {
                    *go = Some(View::Category(c));
                }
            }
        });
    }
}

/// The last week: how much, of what, and where.
fn week(ui: &mut egui::Ui, p: &Palette, r: &Report, go: &mut Option<View>, q: &mut Vec<Cmd>) {
    let sub = format!("Added or changed in the last {} days", storage::RECENT_DAYS);
    if section_title(ui, p, "This week", &sub, (r.recent.bytes > 0).then_some("See new files")) {
        *go = Some(View::Recent);
    }
    card(ui, p, PAD, |ui| {
        if r.recent.bytes == 0 {
            ui.label(egui::RichText::new("Nothing was added or changed this week.").color(p.text2));
            return;
        }
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(format!("+{}", size(r.recent.bytes))).font(theme::strong(26.0)).color(p.text));
            ui.add_space(4.0);
            ui.label(egui::RichText::new(format!("in {} files", grouped(r.recent.files))).color(p.text2));
        });
        ui.add_space(10.0);
        let parts: Vec<(Category, u64)> = Category::ALL.iter().map(|&c| (c, r.category(c).recent_bytes)).collect();
        if stacked_bar(ui, p, &parts, r.recent.bytes, 10.0, "recent").is_some() {
            *go = Some(View::Recent);
        }
        ui.add_space(10.0);
        // The kinds that grew most, as a legend.
        let mut grew: Vec<(Category, u64)> = parts.iter().copied().filter(|(_, b)| *b > 0).collect();
        grew.sort_by_key(|(_, b)| std::cmp::Reverse(*b));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(18.0, 6.0);
            for (c, b) in grew.iter().take(6) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let (d, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                    ui.painter().circle_filled(d.center(), 4.0, color(*c));
                    ui.label(egui::RichText::new(c.label()).size(theme::SMALL).color(p.text2));
                    ui.label(egui::RichText::new(size(*b)).size(theme::SMALL).color(p.text).strong());
                });
            }
        });
        if r.recent.hotspots.is_empty() {
            return;
        }
        ui.add_space(16.0);
        ui.label(egui::RichText::new("WHERE IT WENT").size(theme::SMALL - 1.0).color(p.text3).strong());
        ui.add_space(4.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        let top = r.recent.hotspots.first().map(|h| h.1).unwrap_or(1).max(1);
        for (i, (path, bytes)) in r.recent.hotspots.iter().take(5).enumerate() {
            let node = r.tree.find(path);
            let sub = match node.map(|n| r.tree.node(n)) {
                Some(n) if n.bytes <= *bytes => format!("All new · {}", count(n.files as usize, "file", "files")),
                Some(n) => format!("New this week, of {} in all", size(n.bytes)),
                None => String::new(),
            };
            let name = shown(path);
            let spec = RowSpec {
                glyph: Glyph::Folder,
                tint: p.accent,
                name: &name,
                sub: &sub,
                bytes: *bytes,
                frac: Some(*bytes as f32 / top as f32),
                tick: None,
                chevron: node.is_some(),
            };
            let resp = row(ui, p, spec, i == 0);
            if resp.clicked() {
                *go = node.map(View::Folder);
            }
            item_menu(&resp, path, true, q);
        }
    });
}

/// What can go, as cards.
fn cleanup(ui: &mut egui::Ui, p: &Palette, r: &Report, scanning: bool, go: &mut Option<View>) {
    let safe: u64 = r.cleanup.iter().filter(|s| s.kind != CleanKind::OldLarge).map(|s| s.picked_bytes()).sum();
    let sub = if r.cleanup.is_empty() {
        if scanning { "Looking for things to clean up…".to_string() } else { "Nothing to clean up. Nice and tidy.".to_string() }
    } else {
        format!("About {} can be freed. Review each before anything is removed.", size(safe))
    };
    section_title(ui, p, "Clean up", &sub, None);
    if r.cleanup.is_empty() {
        return;
    }
    let w = ui.available_width();
    let cols = ((w + GAP) / (300.0 + GAP)).floor().clamp(1.0, 3.0) as usize;
    let tw = (w - GAP * (cols - 1) as f32) / cols as f32;
    for chunk in r.cleanup.chunks(cols) {
        ui.horizontal_top(|ui| {
            for s in chunk {
                let (rect, resp) = ui.allocate_exact_size(vec2(tw, 150.0), Sense::click());
                let painter = ui.painter();
                let fill = if resp.hovered() { surface_hover(p) } else { surface(p) };
                painter.rect(
                    rect,
                    R,
                    fill,
                    Stroke::new(1.0, if resp.hovered() { p.accent.gamma_multiply(0.6) } else { p.divider }),
                    egui::StrokeKind::Inside,
                );
                let tint = if s.kind == CleanKind::OldLarge { p.text2 } else { p.accent };
                chip(painter, rect.min + vec2(34.0, 34.0), 36.0, clean_glyph(s.kind), tint);
                let sz = line(ui, size(s.bytes()), theme::strong(19.0), p.text, 140.0);
                painter.galley(pos2(rect.max.x - 18.0 - sz.size().x, rect.min.y + 22.0), sz.clone(), p.text);
                let x = rect.min.x + 18.0;
                let inner = rect.width() - 36.0;
                painter.galley(
                    pos2(x, rect.min.y + 64.0),
                    line(ui, s.kind.title(), theme::strong(theme::BODY + 0.5), p.text, inner),
                    p.text,
                );
                painter.galley(pos2(x, rect.min.y + 85.0), para(ui, s.kind.why(), theme::body(theme::SMALL), p.text3, inner, 2), p.text3);
                let foot = format!("{}  ·  Review  ›", count(s.items.len(), "item", "items"));
                let fg = line(ui, foot, theme::body(theme::SMALL + 0.5), p.accent, inner);
                painter.galley(pos2(x, rect.max.y - 14.0 - fg.size().y), fg, p.accent);
                hover_cursor(ui, &resp);
                if resp.clicked() {
                    *go = Some(View::Clean(s.kind));
                }
            }
        });
    }
    if scanning {
        ui.label(egui::RichText::new("Still comparing files for duplicates…").size(theme::SMALL).color(p.text3));
    }
}

/// The biggest folders and files, side by side when there is room.
fn biggest(ui: &mut egui::Ui, p: &Palette, r: &Report, go: &mut Option<View>, q: &mut Vec<Cmd>) {
    let w = ui.available_width();
    let two = w >= 820.0;
    let cw = if two { (w - GAP) / 2.0 } else { w };
    let folders = |ui: &mut egui::Ui, go: &mut Option<View>, q: &mut Vec<Cmd>| {
        ui.set_width(cw);
        if section_title(ui, p, "Largest folders", "Click to look inside", Some("Browse")) {
            *go = Some(View::Folder(Tree::ROOT));
        }
        card(ui, p, 6.0, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let total = r.tree.node(Tree::ROOT).bytes.max(1);
            for (i, &k) in r.tree.children(Tree::ROOT).iter().take(6).enumerate() {
                let n = r.tree.node(k);
                let name = n.name.to_string_lossy();
                let sub = format!("{} · {}", count(n.files as usize, "file", "files"), percent(n.bytes, total));
                let spec = RowSpec {
                    glyph: Glyph::Folder,
                    tint: p.accent,
                    name: &name,
                    sub: &sub,
                    bytes: n.bytes,
                    frac: Some(n.bytes as f32 / total as f32),
                    tick: None,
                    chevron: true,
                };
                let resp = row(ui, p, spec, i == 0);
                if resp.clicked() {
                    *go = Some(View::Folder(k));
                }
                item_menu(&resp, &r.tree.path(k), true, q);
            }
        });
    };
    let files = |ui: &mut egui::Ui, go: &mut Option<View>, q: &mut Vec<Cmd>| {
        ui.set_width(cw);
        if section_title(ui, p, "Largest files", "Double-click to open", Some("See all")) {
            *go = Some(View::Largest);
        }
        card(ui, p, 6.0, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (i, f) in r.largest.iter().take(6).enumerate() {
                let name = name_of(&f.path);
                let sub = format!("{} · {}", shown(f.path.parent().unwrap_or(&f.path)), f.category.label());
                let spec = RowSpec {
                    glyph: glyph(f.category),
                    tint: color(f.category),
                    name: &name,
                    sub: &sub,
                    bytes: f.bytes,
                    frac: None,
                    tick: None,
                    chevron: false,
                };
                let resp = row(ui, p, spec, i == 0);
                if resp.double_clicked() {
                    q.push(Cmd::Open(vec![f.path.clone()]));
                }
                item_menu(&resp, &f.path, false, q);
            }
        });
    };
    if two {
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| folders(ui, go, q));
            ui.vertical(|ui| files(ui, go, q));
        });
    } else {
        folders(ui, go, q);
        ui.add_space(SECTION - GAP);
        files(ui, go, q);
    }
}

// ── the detail views ─────────────────────────────────────────────────────────────────────────

/// A detail view's title block: a big chip, the title, a line under it, and facts as pills.
fn intro(ui: &mut egui::Ui, p: &Palette, glyph: Glyph, tint: Color32, title: &str, line_text: &str, facts: &[String]) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(48.0, 48.0), Sense::hover());
        chip(ui.painter(), r.center(), 48.0, glyph, tint);
        ui.add_space(8.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.label(egui::RichText::new(title).font(theme::strong(22.0)).color(p.text));
            ui.label(egui::RichText::new(line_text).color(p.text2));
        });
    });
    if !facts.is_empty() {
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            for f in facts {
                egui::Frame::new().fill(track(p).gamma_multiply(0.7)).corner_radius(14).inner_margin(Margin::symmetric(12, 5)).show(
                    ui,
                    |ui| {
                        ui.label(egui::RichText::new(f).size(theme::SMALL + 0.5).color(p.text));
                    },
                );
            }
        });
    }
    ui.add_space(16.0);
}

/// The floating bar under a list: what is ticked, tick all/none, and the buttons that remove.
fn action_bar(ui: &mut egui::Ui, p: &Palette, picked: &[PathBuf], bytes: u64, removal: Removal, q: &mut Vec<Cmd>) -> Option<bool> {
    let mut all = None;
    ui.add_space(12.0);
    egui::Frame::new()
        .fill(theme::solid(p.popup, p.card))
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(R)
        .shadow(egui::Shadow { offset: [0, 4], blur: 18, spread: 0, color: Color32::from_black_alpha(if p.dark { 90 } else { 28 }) })
        .inner_margin(Margin::symmetric(16, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.set_min_height(34.0);
                if picked.is_empty() {
                    ui.label(egui::RichText::new("Nothing ticked").color(p.text2));
                } else {
                    ui.label(egui::RichText::new(size(bytes)).font(theme::strong(16.0)).color(p.text));
                    ui.label(egui::RichText::new(format!("in {} ticked", count(picked.len(), "item", "items"))).color(p.text2));
                }
                ui.add_space(12.0);
                if link(ui, p, "Tick all").clicked() {
                    all = Some(true);
                }
                if link(ui, p, "Untick all").clicked() {
                    all = Some(false);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let some = !picked.is_empty();
                    let big = |ui: &egui::Ui, t: &str| super::dialogs::primary(ui, t).min_size(vec2(140.0, 34.0)).corner_radius(8);
                    match removal {
                        Removal::EmptyTrash => {
                            if ui.add_enabled(some, big(ui, "Empty Trash…")).clicked() {
                                q.push(Cmd::Run(crate::actions::Action::EmptyTrash));
                            }
                        }
                        Removal::Delete => {
                            if ui.add_enabled(some, big(ui, "Delete for good…")).clicked() {
                                q.push(Cmd::Remove { paths: picked.to_vec(), delete: true });
                            }
                        }
                        Removal::Trash => {
                            if ui.add_enabled(some, big(ui, "Move to Trash…")).clicked() {
                                q.push(Cmd::Remove { paths: picked.to_vec(), delete: false });
                            }
                            if ui
                                .add_enabled(some, egui::Button::new("Delete for good…").min_size(vec2(0.0, 34.0)).corner_radius(8))
                                .clicked()
                            {
                                q.push(Cmd::Remove { paths: picked.to_vec(), delete: true });
                            }
                        }
                    }
                });
            });
        });
    all
}

/// Room for a list card above its action bar.
fn list_height(ui: &egui::Ui) -> f32 {
    (ui.available_height() - 100.0).max(120.0)
}

/// A list card whose rows scroll (only those on screen are drawn).
fn list_card(ui: &mut egui::Ui, p: &Palette, salt: (&str, u64), n: usize, mut add: impl FnMut(&mut egui::Ui, usize)) {
    let h = list_height(ui);
    egui::Frame::new()
        .fill(surface(p))
        .stroke(Stroke::new(1.0, p.divider))
        .corner_radius(R)
        .shadow(shadow(p))
        .inner_margin(Margin::symmetric(4, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let out = super::files::smooth_area(ui, salt, None).max_height(h).show_rows(ui, ROW, n, |ui, range| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for i in range {
                    add(ui, i);
                }
            });
            super::files::remember_scroll(ui, salt, &out);
        });
}

/// Files with tick boxes, and the bar to remove the ticked ones.
fn file_list(ui: &mut egui::Ui, p: &Palette, salt: u64, files: &[FileItem], chosen: &mut HashSet<PathBuf>, q: &mut Vec<Cmd>) {
    if files.is_empty() {
        card(ui, p, 28.0, |ui| ui.label(egui::RichText::new("No files here.").color(p.text2)));
        return;
    }
    list_card(ui, p, ("storage-files", salt), files.len(), |ui, i| {
        let f = &files[i];
        let name = name_of(&f.path);
        let sub = format!("{}  ·  {}", shown(f.path.parent().unwrap_or(&f.path)), ferrox_core::format::date(f.changed * 1000));
        let ticked = chosen.contains(&f.path);
        let spec = RowSpec {
            glyph: glyph(f.category),
            tint: color(f.category),
            name: &name,
            sub: &sub,
            bytes: f.bytes,
            frac: None,
            tick: Some(ticked),
            chevron: false,
        };
        let resp = row(ui, p, spec, i == 0);
        if resp.double_clicked() {
            q.push(Cmd::Open(vec![f.path.clone()]));
        } else if resp.clicked() && !chosen.remove(&f.path) {
            chosen.insert(f.path.clone());
        }
        item_menu(&resp, &f.path, false, q);
    });
    let picked: Vec<PathBuf> = files.iter().filter(|f| chosen.contains(&f.path)).map(|f| f.path.clone()).collect();
    let bytes = files.iter().filter(|f| chosen.contains(&f.path)).map(|f| f.bytes).sum();
    match action_bar(ui, p, &picked, bytes, Removal::Trash, q) {
        Some(true) => chosen.extend(files.iter().map(|f| f.path.clone())),
        Some(false) => {
            for f in files {
                chosen.remove(&f.path);
            }
        }
        None => {}
    }
}

fn category(ui: &mut egui::Ui, p: &Palette, page: &mut StoragePage, c: Category, q: &mut Vec<Cmd>) {
    let Some(r) = page.report.as_ref() else { return };
    let st = r.category(c);
    centered(ui, |ui| {
        let facts = [
            size(st.bytes),
            format!("{} files", grouped(st.files)),
            format!("{} of everything", percent(st.bytes, r.bytes)),
            format!("+{} this week", size(st.recent_bytes)),
        ];
        intro(ui, p, glyph(c), color(c), c.label(), &format!("{}. The {} biggest are listed.", c.about(), st.largest.len()), &facts);
        file_list(ui, p, c.index() as u64, &st.largest, &mut page.chosen, q);
    });
}

fn largest(ui: &mut egui::Ui, p: &Palette, page: &mut StoragePage, q: &mut Vec<Cmd>) {
    let Some(r) = page.report.as_ref() else { return };
    centered(ui, |ui| {
        let total: u64 = r.largest.iter().map(|f| f.bytes).sum();
        let facts = [format!("{} files", r.largest.len()), format!("{} together", size(total))];
        intro(ui, p, Glyph::File, p.accent, "Largest files", &format!("The biggest files in {}.", shown(&r.root)), &facts);
        file_list(ui, p, 100, &r.largest, &mut page.chosen, q);
    });
}

fn recent(ui: &mut egui::Ui, p: &Palette, page: &mut StoragePage, q: &mut Vec<Cmd>) {
    let Some(r) = page.report.as_ref() else { return };
    centered(ui, |ui| {
        let facts = [format!("+{}", size(r.recent.bytes)), format!("{} files", grouped(r.recent.files))];
        let line_text = format!("Added or changed in the last {} days. The biggest are listed.", storage::RECENT_DAYS);
        intro(ui, p, Glyph::Clock, p.accent, "New this week", &line_text, &facts);
        file_list(ui, p, 101, &r.recent.largest, &mut page.chosen, q);
    });
}

fn folder(ui: &mut egui::Ui, p: &Palette, page: &mut StoragePage, at: u32, q: &mut Vec<Cmd>) {
    let Some(r) = page.report.as_ref() else { return };
    if at as usize >= r.tree.len() {
        page.view = View::Overview;
        return;
    }
    let mut go = None;
    centered(ui, |ui| {
        // The way down from the root, each step clickable.
        let mut chain = vec![at];
        while let Some(&last) = chain.last() {
            if last == Tree::ROOT {
                break;
            }
            chain.push(r.tree.node(last).parent);
        }
        chain.reverse();
        let node = r.tree.node(at);
        let path = r.tree.path(at);
        let title = if at == Tree::ROOT { shown(&r.root) } else { node.name.to_string_lossy().into_owned() };
        let mut facts = vec![size(node.bytes), format!("{} files", grouped(node.files))];
        if node.recent > 0 {
            facts.push(format!("+{} this week", size(node.recent)));
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (i, &n) in chain.iter().enumerate() {
                if i > 0 {
                    ui.label(egui::RichText::new("›").color(p.text3));
                }
                let name = if n == Tree::ROOT { shown(&r.root) } else { r.tree.node(n).name.to_string_lossy().into_owned() };
                if i + 1 == chain.len() {
                    ui.label(egui::RichText::new(name).color(p.text2));
                } else if link(ui, p, &name).clicked() {
                    go = Some(View::Folder(n));
                }
            }
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                intro(ui, p, Glyph::Folder, p.accent, &title, "Folders inside it, biggest first. Click one to go in.", &facts)
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                if pill(ui, p, Some(Glyph::FolderOpen), "Open in Ferrox").clicked() {
                    q.push(Cmd::Go(Location::Dir(path.clone())));
                }
            });
        });
        let kids = r.tree.children(at);
        let in_kids: u64 = kids.iter().map(|&k| r.tree.node(k).bytes).sum();
        let loose = node.bytes.saturating_sub(in_kids);
        let total = node.bytes.max(1);
        let n = kids.len() + usize::from(loose > 0);
        let h = (ui.available_height() - 28.0).max(120.0);
        egui::Frame::new()
            .fill(surface(p))
            .stroke(Stroke::new(1.0, p.divider))
            .corner_radius(R)
            .shadow(shadow(p))
            .inner_margin(Margin::symmetric(4, 6))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let salt = ("storage-folder", at as u64);
                let out = super::files::smooth_area(ui, salt, None).max_height(h).show_rows(ui, ROW, n, |ui, range| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for i in range {
                        if i == kids.len() {
                            let spec = RowSpec {
                                glyph: Glyph::File,
                                tint: p.text2,
                                name: "Files in this folder",
                                sub: "Not in any folder below",
                                bytes: loose,
                                frac: Some(loose as f32 / total as f32),
                                tick: None,
                                chevron: false,
                            };
                            if row(ui, p, spec, i == 0).clicked() {
                                q.push(Cmd::Go(Location::Dir(path.clone())));
                            }
                            continue;
                        }
                        let k = kids[i];
                        let c = r.tree.node(k);
                        let name = c.name.to_string_lossy();
                        let mut sub = format!("{} · {}", count(c.files as usize, "file", "files"), percent(c.bytes, total));
                        if c.recent > 0 {
                            sub.push_str(&format!(" · +{} this week", size(c.recent)));
                        }
                        let spec = RowSpec {
                            glyph: Glyph::Folder,
                            tint: p.accent,
                            name: &name,
                            sub: &sub,
                            bytes: c.bytes,
                            frac: Some(c.bytes as f32 / total as f32),
                            tick: None,
                            chevron: !r.tree.children(k).is_empty(),
                        };
                        let resp = row(ui, p, spec, i == 0);
                        if resp.clicked() {
                            go = Some(View::Folder(k));
                        }
                        item_menu(&resp, &r.tree.path(k), true, q);
                    }
                });
                super::files::remember_scroll(ui, salt, &out);
            });
    });
    if let Some(v) = go {
        page.view = v;
    }
}

fn clean(ui: &mut egui::Ui, p: &Palette, page: &mut StoragePage, kind: CleanKind, q: &mut Vec<Cmd>) {
    let Some(r) = page.report.as_mut() else { return };
    centered(ui, |ui| {
        let tint = if kind == CleanKind::OldLarge { p.text2 } else { p.accent };
        let Some(s) = r.cleanup.iter_mut().find(|s| s.kind == kind) else {
            intro(ui, p, clean_glyph(kind), tint, kind.title(), "All done here. Nothing is left to clean up.", &[]);
            return;
        };
        let facts = [size(s.bytes()), count(s.items.len(), "item", "items")];
        intro(ui, p, clean_glyph(kind), tint, kind.title(), kind.why(), &facts);
        let n = s.items.len();
        list_card(ui, p, ("storage-clean", kind as u64), n, |ui, i| {
            // Duplicates: a group starts with a little space and a stronger line.
            let new_group = kind == CleanKind::Duplicates && i > 0 && s.items[i].group != s.items[i - 1].group;
            let it = &mut s.items[i];
            let sub = format!("{}  ·  {}", shown(it.path.parent().unwrap_or(&it.path)), it.note);
            let is_dir = matches!(kind, CleanKind::Caches | CleanKind::Build | CleanKind::Trash);
            let (g, t) = if is_dir { (Glyph::Folder, p.accent) } else { (glyph(it.category), color(it.category)) };
            let name = name_of(&it.path);
            let spec =
                RowSpec { glyph: g, tint: t, name: &name, sub: &sub, bytes: it.bytes, frac: None, tick: Some(it.pick), chevron: false };
            let resp = row(ui, p, spec, i == 0 || new_group);
            if new_group {
                ui.painter().hline(resp.rect.x_range().shrink(12.0), resp.rect.min.y, Stroke::new(2.0, p.divider));
            }
            if resp.double_clicked() {
                q.push(if is_dir { Cmd::Go(Location::Dir(it.path.clone())) } else { Cmd::Open(vec![it.path.clone()]) });
            } else if resp.clicked() {
                it.pick = !it.pick;
            }
            item_menu(&resp, &it.path, is_dir, q);
        });
        let picked: Vec<PathBuf> = s.items.iter().filter(|i| i.pick).map(|i| i.path.clone()).collect();
        let bytes = s.picked_bytes();
        if let Some(all) = action_bar(ui, p, &picked, bytes, kind.removal(), q) {
            for it in &mut s.items {
                // Ticking all duplicates still keeps one of each.
                let keeper = kind == CleanKind::Duplicates && it.note.starts_with("Kept");
                it.pick = all && !keeper;
            }
        }
    });
}
