//! The folder view: details (a table) and grid (tiles with thumbnails). Both are virtualised:
//! only the rows on screen are laid out, so 100,000 entries scroll as smoothly as 100.

use eframe::egui::{self, Align2, Color32, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use ferrox_core::{Entry, FileKind, Location, SortKey, ViewMode, format};

use super::theme::{self, Palette, ROW_H};
use super::{DragPaths, ViewCtx, dnd, icons, menus};
use crate::app::Cmd;
use crate::pane::Pane;
use crate::worker::Preview;

pub fn show(ui: &mut egui::Ui, pane: &mut Pane, v: &mut ViewCtx) {
    let p = Palette::of(ui.ctx());
    if v.dual {
        pane_header(ui, pane, v, &p);
    }
    let rect = ui.available_rect_before_wrap();
    // The background first: rows drawn later sit on top of it and win the pointer. A drag that
    // starts on it draws a selection box.
    let bg = ui.interact(rect, egui::Id::unique(("pane-bg", pane.id)), Sense::click_and_drag());
    background(ui, &bg, pane, v);

    if let Some(err) = &pane.error {
        match pane.archive() {
            Some((file, _)) if *err == ferrox_fs::archive::Error::NeedsPassword.to_string() => {
                empty(
                    ui,
                    rect,
                    &p,
                    icons::Glyph::Lock,
                    "This archive is protected",
                    "Its names are encrypted: type its password to see inside.",
                );
                let at = Rect::from_center_size(rect.center() + vec2(0.0, 76.0), vec2(150.0, 32.0));
                let b = ui.put(at, super::dialogs::primary(ui, "Enter Password…"));
                if b.clicked() {
                    v.queue.push(Cmd::AskArchivePassword(file.to_path_buf()));
                }
            }
            Some(_) => empty(ui, rect, &p, icons::Glyph::FileArchive, "Can't open this archive", err),
            None => empty(ui, rect, &p, icons::Glyph::Info, "Can't open this folder", err),
        }
    } else if pane.visible.is_empty() && !pane.loading {
        let (glyph, msg, detail) = if pane.search.as_ref().is_some_and(|s| !s.running) {
            (icons::Glyph::Search, "Nothing found", "No file or folder below this one has that name.")
        } else if pane.search.is_some() {
            (icons::Glyph::Search, "", "")
        } else if !pane.filter_text.is_empty() {
            (icons::Glyph::Search, "No names match", "Press Enter to search the subfolders too.")
        } else if pane.is_trash() {
            (icons::Glyph::Trash, "The Trash is empty", "Deleted files wait here until you empty it.")
        } else if pane.archive().is_some() {
            (icons::Glyph::FileArchive, "Nothing in here", "This folder of the archive is empty.")
        } else {
            (icons::Glyph::Folder, "This folder is empty", "Drop files here, or create one with New.")
        };
        if !msg.is_empty() {
            empty(ui, rect, &p, glyph, msg, detail);
        }
    } else {
        match v.settings.view {
            ViewMode::Details => details(ui, pane, v, &p),
            ViewMode::Grid => grid(ui, pane, v, &p),
        }
    }
    // Last, so a folder under the pointer takes dropped files before the view around it does.
    if let Some(dir) = pane.dir()
        && !dnd::claimed(ui.ctx())
    {
        let name = pane.title();
        if let Some(cmd) = dnd::target(ui, &bg, bg.rect.shrink(2.0), 8.0, dnd::Glow::Outline, dir, &name).drop {
            v.queue.push(Cmd::FocusPane(v.index));
            v.queue.push(cmd);
        }
    }
}

fn pane_header(ui: &mut egui::Ui, pane: &Pane, v: &mut ViewCtx, p: &Palette) {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    let text = pane.location.shown_path().map(|d| d.display().to_string()).unwrap_or_else(|| pane.title());
    let dot = pos2(rect.min.x + 12.0, rect.center().y);
    ui.painter().circle_filled(dot, 3.5, if v.active { p.accent } else { p.divider });
    let color = if v.active { p.text } else { p.text3 };
    cell(ui, &ui.painter_at(rect), Rect::from_min_max(pos2(rect.min.x + 24.0, rect.min.y), rect.max - vec2(8.0, 0.0)), &text, color, 12.5);
    ui.painter().hline(rect.x_range(), rect.max.y, Stroke::new(1.0, p.divider));
    if resp.clicked() {
        v.queue.push(Cmd::FocusPane(v.index));
    }
}

/// An empty view: a large quiet glyph, a title and a hint.
fn empty(ui: &egui::Ui, rect: Rect, p: &Palette, glyph: icons::Glyph, title: &str, detail: &str) {
    let c = rect.center() - vec2(0.0, 30.0);
    icons::paint_glyph(ui.painter(), Rect::from_center_size(c, vec2(48.0, 48.0)), glyph, p.text3);
    ui.painter().text(c + vec2(0.0, 44.0), Align2::CENTER_CENTER, title, theme::strong(15.0), p.text2);
    ui.painter().text(c + vec2(0.0, 68.0), Align2::CENTER_CENTER, detail, theme::body(12.5), p.text3);
}

fn background(ui: &mut egui::Ui, bg: &egui::Response, pane: &mut Pane, v: &mut ViewCtx) {
    if bg.drag_started()
        && let Some(at) = ui.input(|i| i.pointer.press_origin())
    {
        v.queue.push(Cmd::FocusPane(v.index));
        start_marquee(ui, pane, at);
    }
    if bg.clicked() || bg.secondary_clicked() {
        v.queue.push(Cmd::FocusPane(v.index));
        if bg.clicked() && !ui.input(|i| i.modifiers.ctrl || i.modifiers.shift) {
            pane.selected.clear();
        }
    }
    bg.context_menu(|ui| menus::background(ui, pane, v));
}

// ── details ─────────────────────────────────────────────────────────────────────────────────

struct Column {
    title: &'static str,
    key: Option<SortKey>,
    width: f32,
    right: bool,
}

struct Columns {
    name: f32,
    rest: Vec<Column>,
}

const PAD: f32 = 12.0;

fn columns(width: f32, trash: bool) -> Columns {
    let col = |title, key, width, right| Column { title, key, width, right };
    let mut rest = if trash {
        vec![
            col("Original location", None, 240.0, false),
            col("Date deleted", Some(SortKey::Modified), 150.0, false),
            col("Size", Some(SortKey::Size), 96.0, true),
        ]
    } else {
        vec![
            col("Date modified", Some(SortKey::Modified), 160.0, false),
            col("Type", Some(SortKey::Kind), 130.0, false),
            col("Size", Some(SortKey::Size), 96.0, true),
        ]
    };
    // Narrow panes drop the least important columns first (type, then location).
    while rest.len() > 1 && width - rest.iter().map(|c| c.width).sum::<f32>() < 240.0 {
        rest.remove(if rest.len() == 3 { 1 } else { 0 });
    }
    let name = (width - rest.iter().map(|c| c.width).sum::<f32>()).max(140.0);
    Columns { name, rest }
}

fn details(ui: &mut egui::Ui, pane: &mut Pane, v: &mut ViewCtx, p: &Palette) {
    let width = ui.available_width();
    let cols = columns(width, pane.is_trash());
    header(ui, pane.id, &cols, v, p);

    let n = pane.visible.len();
    let scroll_id = ("rows", pane.id);
    // Rows touch: no spacing, so where a row is drawn and where the scroll area counts it agree.
    ui.spacing_mut().item_spacing.y = 0.0;
    let pitch = ROW_H;
    let jump = scroll_target(ui, pane, scroll_id, ROW_H, 1).or_else(|| edge_scroll(ui, pane.id, scroll_id));
    let area = smooth_area(ui, scroll_id, jump);
    let out = area.show_rows(ui, ROW_H, n, |ui, range| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for row in range {
            let (rect, resp) = ui.allocate_exact_size(vec2(width, ROW_H), Sense::click_and_drag());
            let entry = pane.entry(row).clone();
            let selected = |r: usize| r < n && pane.selected.contains(&pane.entry(r).path);
            let joins = theme::Joins { up: row > 0 && selected(row - 1), down: selected(row + 1) };
            item_background(ui, rect, joins, &resp, pane, &entry, v, p);
            let dim = is_cut(v, &entry);
            let painter = ui.painter_at(rect);

            let icon = Rect::from_center_size(pos2(rect.min.x + PAD + 10.0, rect.center().y), vec2(20.0, 20.0));
            icons::paint_entry(&painter, icon, &entry, p.dark);
            let name_rect = Rect::from_min_max(pos2(icon.max.x + 10.0, rect.min.y), pos2(rect.min.x + cols.name - PAD, rect.max.y));
            // The icon and the name pick the row up; a drag from the rest of it draws a box.
            let mut grab = Rect::from_min_max(rect.min, pos2(name_rect.min.x + 24.0, rect.max.y));
            if !inline_rename(ui, pane, &entry, name_rect.expand2(vec2(4.0, -3.0)), v) {
                let w = cell(ui, &painter, name_rect, entry.display_name(), if dim { p.text3 } else { p.text }, theme::BODY);
                grab.max.x = grab.max.x.max(name_rect.min.x + w + 12.0);
            }
            let mut x = rect.min.x + cols.name;
            for c in &cols.rest {
                let r = Rect::from_min_size(pos2(x, rect.min.y), vec2(c.width - PAD, ROW_H));
                let text = column_text(pane, &entry, c.title);
                if c.right {
                    cell_right(ui, &painter, r, &text, p.text2);
                } else {
                    cell(ui, &painter, r, &text, p.text2, 13.0);
                }
                x += c.width;
            }
            item_interaction(ui, &resp, grab, pane, &entry, row, v);
        }
    });
    remember_view_height(ui, scroll_id, out.inner_rect.height());
    remember_scroll(ui, scroll_id, &out);
    run_marquee(ui, pane, out.inner_rect, out.state.clamped_offset().y, |r| {
        let first = (r.min.y / pitch).floor().max(0.0) as usize;
        let last = ((r.max.y / pitch).floor().max(0.0) as usize).min(n.saturating_sub(1));
        (first..=last).filter(|&i| i < n && (i as f32 * pitch) < r.max.y && (i as f32 * pitch + ROW_H) > r.min.y).collect()
    });
}

fn header(ui: &mut egui::Ui, pane_id: u64, cols: &Columns, v: &mut ViewCtx, p: &Palette) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
    let sort = v.settings.sort;
    let mut x = rect.min.x;
    let name = Column { title: "Name", key: Some(SortKey::Name), width: cols.name, right: false };
    for (i, c) in std::iter::once(&name).chain(cols.rest.iter()).enumerate() {
        let r = Rect::from_min_size(pos2(x, rect.min.y + 2.0), vec2(c.width, rect.height() - 6.0));
        let resp = ui.interact(r, egui::Id::unique(("col", pane_id, i)), if c.key.is_some() { Sense::click() } else { Sense::hover() });
        if resp.hovered() && c.key.is_some() {
            ui.painter().rect_filled(r.shrink2(vec2(2.0, 0.0)), 4.0, p.hover);
        }
        let pad = if i == 0 { PAD + 30.0 } else { 0.0 };
        let font = theme::body(12.5);
        let sorted = c.key == Some(sort.key);
        let galley = ui.fonts_mut(|f| f.layout_no_wrap(c.title.to_string(), font, p.text2));
        let w = galley.size().x + if sorted { 16.0 } else { 0.0 };
        let left = if c.right { r.max.x - PAD - w } else { r.min.x + pad };
        ui.painter().galley(pos2(left, r.center().y - galley.size().y / 2.0), galley, p.text2);
        if sorted {
            let glyph = if sort.descending { icons::Glyph::SortDown } else { icons::Glyph::SortUp };
            icons::paint_glyph(ui.painter(), Rect::from_center_size(pos2(left + w - 6.0, r.center().y), vec2(10.0, 10.0)), glyph, p.text2);
        }
        if let (true, Some(k)) = (resp.clicked(), c.key) {
            v.queue.push(Cmd::SortBy(k));
        }
        x += c.width;
    }
}

fn column_text(pane: &Pane, e: &Entry, title: &str) -> String {
    match title {
        "Size" => {
            if e.is_dir() {
                String::new()
            } else {
                format::size(e.size)
            }
        }
        "Date modified" | "Date deleted" => format::date(e.modified_ms),
        "Type" => {
            if e.is_dir() {
                "Folder".to_string()
            } else {
                match e.extension() {
                    x if x.is_empty() || e.file_kind != ferrox_core::FileKind::Other => e.file_kind.label().to_string(),
                    x => format!("{} file", x.to_uppercase()),
                }
            }
        }
        "Original location" => pane.origins.get(&e.path).and_then(|o| o.parent()).map(|p| p.display().to_string()).unwrap_or_default(),
        _ => String::new(),
    }
}

/// Text clipped to its cell with an ellipsis. Returns how wide it came out.
fn cell(ui: &egui::Ui, painter: &egui::Painter, rect: Rect, text: &str, color: Color32, size: f32) -> f32 {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), theme::body(size), color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width().max(1.0));
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let w = galley.size().x;
    painter.galley(pos2(rect.min.x, rect.center().y - galley.size().y / 2.0), galley, color);
    w
}

fn cell_right(ui: &egui::Ui, painter: &egui::Painter, rect: Rect, text: &str, color: Color32) {
    let galley = ui.fonts_mut(|f| f.layout_no_wrap(text.to_string(), theme::body(13.0), color));
    painter.galley(pos2(rect.max.x - galley.size().x, rect.center().y - galley.size().y / 2.0), galley, color);
}

// ── grid ────────────────────────────────────────────────────────────────────────────────────

fn grid(ui: &mut egui::Ui, pane: &mut Pane, v: &mut ViewCtx, p: &Palette) {
    let g = v.settings.grid_size;
    let (tile_w, tile_h) = (g + 40.0, g + 58.0);
    let width = ui.available_width();
    ui.ctx().memory_mut(|m| m.data.insert_temp(egui::Id::unique(("grid-width", pane.id)), width));
    let cols = ((width / tile_w).floor() as usize).max(1);
    let pad = (width - cols as f32 * tile_w) / 2.0;
    let n = pane.visible.len();
    let rows = n.div_ceil(cols);
    let scroll_id = ("tiles", pane.id);
    let pitch = tile_h + ui.spacing().item_spacing.y;
    let jump = scroll_target(ui, pane, scroll_id, tile_h, cols).or_else(|| edge_scroll(ui, pane.id, scroll_id));
    let area = smooth_area(ui, scroll_id, jump);
    let out = area.show_rows(ui, tile_h, rows, |ui, range| {
        for r in range {
            let (line, _) = ui.allocate_exact_size(vec2(width, tile_h), Sense::hover());
            for c in 0..cols {
                let row = r * cols + c;
                if row >= n {
                    break;
                }
                let rect = Rect::from_min_size(pos2(line.min.x + pad + c as f32 * tile_w, line.min.y), vec2(tile_w, tile_h)).shrink(4.0);
                let resp = ui.interact(rect, egui::Id::unique(("tile", pane.id, row)), Sense::click_and_drag());
                let entry = pane.entry(row).clone();
                item_background(ui, rect, theme::Joins::default(), &resp, pane, &entry, v, p);
                let painter = ui.painter_at(rect);
                let icon_rect = Rect::from_min_size(pos2(rect.center().x - g / 2.0, rect.min.y + 10.0), vec2(g, g));
                // On a phone or camera every byte comes over USB: big pictures keep their icon.
                let near = entry.size <= 16 << 20 || !ferrox_fs::devices::is_gvfs_path(&entry.path);
                // Locked items never show what is inside them.
                let thumb =
                    (!entry.is_dir() && entry.file_kind != FileKind::Locked && near).then(|| v.thumbs.get(&entry.path).cloned()).flatten();
                match thumb {
                    Some(Preview::Image(t)) => {
                        let shown = icons::paint_thumbnail(&painter, icon_rect, &t);
                        if entry.file_kind == FileKind::Video {
                            icons::paint_play_badge(&painter, shown);
                        }
                    }
                    Some(Preview::Text(text)) => icons::paint_page(&painter, icon_rect, &text, &entry),
                    None => icons::paint_entry(&painter, icon_rect.shrink(g * 0.06), &entry, p.dark),
                }
                let name_rect = Rect::from_min_max(pos2(rect.min.x + 6.0, icon_rect.max.y + 8.0), pos2(rect.max.x - 6.0, rect.max.y - 4.0));
                if !inline_rename(ui, pane, &entry, name_rect.with_max_y(name_rect.min.y + 24.0), v) {
                    let color = if is_cut(v, &entry) { p.text3 } else { p.text };
                    let mut job =
                        egui::text::LayoutJob::simple(entry.display_name().to_string(), theme::body(12.5), color, name_rect.width());
                    job.halign = egui::Align::Center;
                    job.wrap.max_rows = 2;
                    job.wrap.break_anywhere = true;
                    let galley = ui.fonts_mut(|f| f.layout_job(job));
                    painter.galley(pos2(name_rect.center().x, name_rect.min.y), galley, color);
                }
                item_interaction(ui, &resp, rect, pane, &entry, row, v);
            }
        }
    });
    remember_view_height(ui, scroll_id, out.inner_rect.height());
    remember_scroll(ui, scroll_id, &out);
    let left = out.inner_rect.min.x + pad;
    run_marquee(ui, pane, out.inner_rect, out.state.clamped_offset().y, |r| {
        let first = (r.min.y / pitch).floor().max(0.0) as usize;
        let last = (r.max.y / pitch).floor().max(0.0) as usize;
        let mut hits = Vec::new();
        for line in first..=last.min(rows.saturating_sub(1)) {
            for c in 0..cols {
                let i = line * cols + c;
                let tile = Rect::from_min_size(pos2(left + c as f32 * tile_w, line as f32 * pitch), vec2(tile_w, tile_h)).shrink(5.0);
                if i < n && tile.intersects(r) {
                    hits.push(i);
                }
            }
        }
        hits
    });
}

// ── shared row behaviour ────────────────────────────────────────────────────────────────────

/// Hover, selection (fill and accent pill) and keyboard cursor, for rows and tiles.
#[allow(clippy::too_many_arguments)]
fn item_background(
    ui: &egui::Ui,
    rect: Rect,
    joins: theme::Joins,
    resp: &egui::Response,
    pane: &Pane,
    entry: &Entry,
    v: &ViewCtx,
    p: &Palette,
) {
    let selected = pane.selected.contains(&entry.path);
    let tile = v.settings.view == ViewMode::Grid;
    if selected {
        if tile {
            ui.painter().rect(rect, theme::RADIUS_SM, p.selection, Stroke::new(1.0, p.border), StrokeKind::Inside);
        } else {
            theme::paint_selection(ui.painter(), rect, p, v.active, joins);
        }
    } else if resp.hovered() {
        let r = if tile { rect } else { rect.shrink2(vec2(0.0, 1.0)) };
        ui.painter().rect_filled(r, if tile { theme::RADIUS_SM } else { 4 }, p.hover);
    }
    if pane.cursor.as_ref() == Some(&entry.path) && v.active && !selected && pane.selected.is_empty() {
        ui.painter().rect_stroke(rect, 4.0, Stroke::new(1.0, p.text3), StrokeKind::Inside);
    }
}

fn is_cut(v: &ViewCtx, e: &Entry) -> bool {
    v.cut.is_some_and(|c| c.contains(&e.path))
}

/// Clicks, the menu, dragging and dropping, and the hover card, for a row or tile. A drag that
/// starts outside `grab` draws a selection box instead of picking the item up.
#[allow(clippy::too_many_arguments)]
fn item_interaction(ui: &mut egui::Ui, resp: &egui::Response, grab: Rect, pane: &mut Pane, entry: &Entry, row: usize, v: &mut ViewCtx) {
    let (ctrl, shift) = ui.input(|i| (i.modifiers.ctrl, i.modifiers.shift));
    let any = resp.clicked() || resp.secondary_clicked() || resp.double_clicked() || resp.drag_started() || resp.middle_clicked();
    if any {
        v.queue.push(Cmd::FocusPane(v.index));
    }
    if resp.clicked() {
        pane.click(row, ctrl, shift);
        if v.settings.single_click_open && !ctrl && !shift && !pane.is_trash() {
            v.queue.push(Cmd::Open(vec![entry.path.clone()]));
        }
    }
    if resp.double_clicked() && !v.settings.single_click_open && !pane.is_trash() {
        v.queue.push(Cmd::Open(vec![entry.path.clone()]));
    }
    if resp.middle_clicked() && entry.is_dir() {
        v.queue.push(Cmd::OpenInNewTab(entry.path.clone()));
    }
    if resp.secondary_clicked() && !pane.selected.contains(&entry.path) {
        pane.select_only(entry.path.clone());
    }
    resp.context_menu(|ui| menus::items(ui, pane, v));

    let origin = ui.input(|i| i.pointer.press_origin());
    if resp.drag_started()
        && let Some(at) = origin.filter(|o| !grab.contains(*o))
    {
        start_marquee(ui, pane, at);
    } else if resp.drag_started() && !pane.is_trash() {
        if !pane.selected.contains(&entry.path) {
            pane.select_only(entry.path.clone());
        }
        let items = pane.selection();
        let thumb = items.first().and_then(|e| match v.thumbs.peek(&e.path) {
            Some(Preview::Image(t)) => Some(t.clone()),
            _ => None,
        });
        dnd::begin(ui.ctx(), items.iter().take(3).map(|e| (*e).clone()).collect(), items.len(), thumb);
        resp.dnd_set_drag_payload(DragPaths(pane.selected_paths()));
    }
    // A folder takes files dropped on it, and opens when they are held over it a moment (not
    // in an archive, which is read-only).
    if entry.is_dir() && pane.archive().is_none() && dnd::payload(ui.ctx()).is_some() {
        let tile = v.settings.view == ViewMode::Grid;
        let (rect, radius) = if tile { (resp.rect, f32::from(theme::RADIUS_SM)) } else { (resp.rect.shrink2(vec2(0.0, 1.0)), 4.0) };
        let t = dnd::target(ui, resp, rect, radius, dnd::Glow::Fill, &entry.path, entry.display_name());
        if let Some(cmd) = t.drop {
            v.queue.push(Cmd::FocusPane(v.index));
            v.queue.push(cmd);
        } else if t.ready {
            let (wait, open) = dnd::spring(ui.ctx(), resp.id, dnd::SPRING);
            dnd::paint_spring(ui, rect, wait);
            if open {
                v.queue.push(Cmd::FocusPane(v.index));
                v.queue.push(Cmd::Go(Location::Dir(entry.path.clone())));
            }
        }
    }
    if let Location::Dir(_) = pane.location {
        if v.settings.hover_preview {
            // The preview card, which carries these facts too, replaces the text tooltip.
            if resp.hovered() {
                super::peek::hover(ui.ctx(), entry, resp.rect);
            }
        } else {
            resp.clone().on_hover_text_at_pointer(tooltip(entry));
        }
    }
}

fn tooltip(e: &Entry) -> String {
    let mut s = e.display_name().to_string();
    if !e.is_dir() {
        s.push_str(&format!("\n{} · {}", e.file_kind.label(), format::size(e.size)));
    }
    s.push_str(&format!("\nModified {}", format::date_full(e.modified_ms)));
    s
}

/// Draws the rename field over the name when this entry is being renamed. Returns whether it did.
fn inline_rename(ui: &mut egui::Ui, pane: &mut Pane, entry: &Entry, rect: Rect, v: &mut ViewCtx) -> bool {
    let Some((path, text)) = &mut pane.renaming else { return false };
    if path != &entry.path {
        return false;
    }
    let id = egui::Id::unique(("rename", pane.id));
    let fresh = ui.memory(|m| !m.has_focus(id)) && !ui.ctx().data(|d| d.get_temp::<bool>(id).unwrap_or(false));
    let resp = ui.put(rect, egui::TextEdit::singleline(text).align(egui::Align2::LEFT_CENTER).id(id).margin(egui::Margin::symmetric(4, 2)));
    if fresh {
        // Select the name without its extension, as every file manager does.
        resp.request_focus();
        let stem = if entry.is_dir() { text.chars().count() } else { ferrox_core::names::split_ext(text).0.chars().count() };
        if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), id) {
            let range = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(stem));
            state.cursor.set_char_range(Some(range));
            state.store(ui.ctx(), id);
        }
        ui.ctx().data_mut(|d| d.insert_temp(id, true));
    }
    let cancel = ui.input(|i| i.key_pressed(egui::Key::Escape));
    if resp.lost_focus() || cancel {
        if !cancel {
            v.queue.push(Cmd::Rename { from: path.clone(), to: text.trim().to_string() });
        }
        pane.renaming = None;
        ui.ctx().data_mut(|d| d.remove::<bool>(id));
    }
    true
}

// ── selecting with a box ────────────────────────────────────────────────────────────────────
//
// A drag from empty space draws a box; what it touches is selected, live, and with Ctrl or
// Shift held it adds to what was selected before. The box is kept in content coordinates, so
// it stretches as the view scrolls under it (which it does by itself at the top and bottom edges).

#[derive(Clone)]
struct Marquee {
    /// Where the press was, on screen, until the view first places it in its content.
    start: egui::Pos2,
    origin: Option<egui::Pos2>,
    /// What it covered last frame (first, last, how many): the selection is rebuilt only when
    /// that changes, not every frame.
    covered: Option<(usize, usize, usize)>,
    base: std::sync::Arc<std::collections::HashSet<std::path::PathBuf>>,
}

fn marquee_id(pane: u64) -> egui::Id {
    egui::Id::unique(("marquee", pane))
}

fn marquee_active(ui: &egui::Ui, pane: u64) -> bool {
    ui.ctx().data(|d| d.get_temp::<Option<Marquee>>(marquee_id(pane)).flatten()).is_some()
}

fn start_marquee(ui: &egui::Ui, pane: &mut Pane, at: egui::Pos2) {
    let keep = ui.input(|i| i.modifiers.ctrl || i.modifiers.shift);
    let base = if keep { (*pane.selected).clone() } else { Default::default() };
    if !keep {
        pane.selected.clear();
    }
    pane.renaming = None;
    let m = Marquee { start: at, origin: None, covered: None, base: std::sync::Arc::new(base) };
    ui.ctx().data_mut(|d| d.insert_temp(marquee_id(pane.id), Some(m)));
}

/// Follows the pointer with the box, selects what it touches (`hits`: the rows a box in content
/// coordinates covers) and draws it over the view.
fn run_marquee(ui: &egui::Ui, pane: &mut Pane, view: Rect, offset: f32, hits: impl Fn(Rect) -> Vec<usize>) {
    let id = marquee_id(pane.id);
    let Some(mut m) = ui.ctx().data(|d| d.get_temp::<Option<Marquee>>(id).flatten()) else { return };
    let (down, escape, pointer) = ui.input(|i| (i.pointer.primary_down(), i.key_pressed(egui::Key::Escape), i.pointer.latest_pos()));
    if escape {
        pane.selected.set((*m.base).clone());
    }
    let (Some(pointer), true, false) = (pointer, down, escape) else {
        ui.ctx().data_mut(|d| d.remove_temp::<Option<Marquee>>(id));
        return;
    };
    let to_content = |p: egui::Pos2| pos2(p.x, p.y - view.min.y + offset);
    let origin = *m.origin.get_or_insert_with(|| to_content(m.start));
    let area = Rect::from_two_pos(origin, to_content(pointer));
    let rows = hits(area);
    // Rows run in order and a box covers a block of them, so the ends and the count tell one
    // covering from another.
    let covered = (rows.first().copied().unwrap_or(0), rows.last().copied().unwrap_or(0), rows.len());
    if m.covered != Some(covered) {
        m.covered = Some(covered);
        let mut selected = (*m.base).clone();
        selected.extend(rows.iter().map(|&r| pane.entry(r).path.clone()));
        if let Some(&last) = rows.last() {
            pane.cursor = Some(pane.entry(last).path.clone());
        }
        pane.selected.set(selected);
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, Some(m)));

    let p = Palette::of(ui.ctx());
    let shown = area.translate(vec2(0.0, view.min.y - offset));
    let painter = ui.painter_at(view);
    painter.rect_filled(shown, 4.0, p.accent.gamma_multiply(if p.dark { 0.16 } else { 0.10 }));
    painter.rect_stroke(shown, 4.0, Stroke::new(1.0, p.accent.gamma_multiply(0.85)), StrokeKind::Inside);
    ui.ctx().request_repaint();
}

/// While a box is drawn or files are dragged, the pointer near the top or bottom edge scrolls
/// the view, faster the further in (or past) it is: a target for the glide.
fn edge_scroll(ui: &egui::Ui, pane: u64, salt: (&str, u64)) -> Option<f32> {
    const EDGE: f32 = 40.0;
    const SPEED: f32 = 900.0;
    let view = ui.available_rect_before_wrap();
    let boxing = marquee_active(ui, pane);
    let dragging = dnd::payload(ui.ctx()).is_some();
    if !(boxing || dragging) || !ui.input(|i| i.pointer.primary_down()) {
        return None;
    }
    let pos = ui.input(|i| i.pointer.latest_pos())?;
    // Files dragged elsewhere (the sidebar, the tabs) leave the view where it is.
    if dragging && !boxing && !(view.x_range().contains(pos.x) && pos.y > view.min.y - EDGE && pos.y < view.max.y + EDGE) {
        return None;
    }
    let over = if pos.y < view.min.y + EDGE {
        pos.y - (view.min.y + EDGE)
    } else if pos.y > view.max.y - EDGE {
        pos.y - (view.max.y - EDGE)
    } else {
        return None;
    };
    let g: Glide = ui.ctx().data(|d| d.get_temp(glide_id(salt))).unwrap_or_default();
    if (over < 0.0 && g.pos <= 0.0) || (over > 0.0 && g.pos >= g.end) {
        return None;
    }
    ui.ctx().request_repaint();
    // The glide closes a gap in about GLIDE_TAU, so a target this far ahead moves at this speed.
    Some(g.pos + (over / EDGE).clamp(-2.0, 2.0) * SPEED * GLIDE_TAU)
}

// ── smooth scrolling ────────────────────────────────────────────────────────────────────────
//
// egui eases a wheel notch over a tenth of a second, measured by the time since the last frame;
// Ferrox only draws when something changes, so after a pause most of a notch landed in one jump.
// The views glide instead: the wheel (and the keyboard, through `scroll_target`) moves a target,
// and the view eases toward it every frame, frame-rate independent, until it arrives.
//
// Touchpads (and mice that scroll smoothly) send small exact steps many times a second: easing
// those only makes the view lag behind the fingers. They move the view at once, a little further
// than they moved, and a flick carries on after the fingers lift and slows down by itself, as
// GTK and phones do. The setting "Scrolling speed" scales both.

/// How quickly the view catches up: about 95% of the way in three of these.
const GLIDE_TAU: f32 = 0.055;
/// Points one wheel notch scrolls, when the wheel turns slowly.
const WHEEL_LINE: f32 = 170.0;
/// A wheel spun fast goes further per notch, up to this many times as far.
const WHEEL_BOOST: f32 = 4.0;
/// How much further than the fingers the view moves.
const TOUCH_GAIN: f32 = 2.4;
/// After a flick, the speed falls to a third in this long.
const COAST_TAU: f32 = 0.33;
/// Fingers lifted: no steps for this long.
const LIFT: f64 = 0.06;
/// Slower than this (points a second), a lift just stops.
const COAST_MIN: f32 = 240.0;

#[derive(Clone, Copy, Default)]
struct Glide {
    target: f32,
    active: bool,
    /// Where the view is and the largest offset, as the scroll area reported them last frame.
    pos: f32,
    end: f32,
    /// The fingers' speed (points a second), and when their last step came.
    vel: f32,
    last_touch: f64,
    coasting: bool,
}

fn glide_id(salt: (&str, u64)) -> egui::Id {
    egui::Id::unique((salt, "glide"))
}

fn speed_id() -> egui::Id {
    egui::Id::unique("scroll-speed")
}

/// Sets how fast the views scroll (the setting, 1.0 is normal).
pub fn set_scroll_speed(ctx: &egui::Context, speed: f32) {
    ctx.data_mut(|d| d.insert_temp(speed_id(), speed.clamp(0.25, 4.0)));
}

/// A vertical scroll area whose wheel scrolling (and `jump`, a target from the keyboard) glides.
pub(super) fn smooth_area(ui: &egui::Ui, salt: (&str, u64), jump: Option<f32>) -> egui::ScrollArea {
    let area = egui::ScrollArea::vertical()
        .id_salt(salt)
        .auto_shrink([false, false])
        .scroll_source(egui::scroll_area::ScrollSource { mouse_wheel: false, ..Default::default() });
    match glide(ui, salt, ui.available_rect_before_wrap(), jump) {
        Some(offset) => area.vertical_scroll_offset(offset),
        None => area,
    }
}

/// The offset to show this frame while gliding.
fn glide(ui: &egui::Ui, salt: (&str, u64), view: Rect, jump: Option<f32>) -> Option<f32> {
    let ctx = ui.ctx();
    let id = glide_id(salt);
    let mut g: Glide = ctx.data(|d| d.get_temp(id)).unwrap_or_default();
    let speed: f32 = ctx.data(|d| d.get_temp(speed_id())).unwrap_or(1.0);
    let current = g.pos;
    let (wheel, touch) = if ui.rect_contains_pointer(view) { wheel_points(ui, view.height()) } else { (0.0, 0.0) };
    let (now, dt) = ui.input(|i| (i.time, i.unstable_dt.clamp(1.0 / 240.0, 1.0 / 30.0)));
    let end = g.end.max(0.0);
    let mut out = None;

    if let Some(t) = jump {
        g.target = t;
        g.active = true;
        g.coasting = false;
        g.vel = 0.0;
    }
    if wheel != 0.0 {
        g.coasting = false;
        g.vel = 0.0;
        if !g.active {
            g.target = current;
        }
        let wheel = wheel * speed;
        // Notches that arrive while the view is still catching up in the same direction add up
        // faster: a quick spin crosses a long folder, a slow one moves a row at a time.
        let ahead = g.target - current;
        let boost = if g.active && ahead * wheel > 0.0 { (1.0 + ahead.abs() / (WHEEL_LINE * 4.0)).min(WHEEL_BOOST) } else { 1.0 };
        g.target += wheel * boost;
        g.active = true;
    }
    if touch != 0.0 {
        // The view follows the fingers at once.
        let d = touch * TOUCH_GAIN * speed;
        let base = if g.active { g.target } else { current };
        let next = (base + d).clamp(0.0, end);
        let gap = (now - g.last_touch) as f32;
        let step_vel = d / gap.clamp(1.0 / 240.0, 1.0 / 20.0);
        // A fresh touch starts its speed anew; steps in a row are averaged.
        g.vel = if gap > 0.1 || g.vel * step_vel < 0.0 { step_vel } else { g.vel * 0.6 + step_vel * 0.4 };
        g.last_touch = now;
        g.coasting = false;
        g.active = false;
        g.target = next;
        out = Some(next);
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(LIFT));
    } else if !g.coasting && g.vel != 0.0 {
        if now - g.last_touch >= LIFT {
            // The fingers lifted: a flick carries on.
            g.coasting = g.vel.abs() >= COAST_MIN;
            if !g.coasting {
                g.vel = 0.0;
            }
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(LIFT - (now - g.last_touch)));
        }
    }
    // Dragging the scroll bar (or anything) takes over from a glide.
    if wheel == 0.0 && touch == 0.0 && jump.is_none() && ui.input(|i| i.pointer.any_down()) {
        g.active = false;
        g.coasting = false;
        g.vel = 0.0;
    }
    if g.coasting {
        let next = (current + g.vel * dt).clamp(0.0, end);
        g.vel *= (-dt / COAST_TAU).exp();
        if g.vel.abs() < 20.0 || next <= 0.0 || next >= end {
            g.coasting = false;
            g.vel = 0.0;
        } else {
            ctx.request_repaint();
        }
        out = Some(next);
    } else if g.active {
        g.target = g.target.clamp(0.0, end);
        // A frame after a pause reports a long gap: count it as one frame, so the glide starts gently.
        let dt = dt.min(1.0 / 50.0);
        let mut next = current + (g.target - current) * (1.0 - (-dt / GLIDE_TAU).exp());
        if (g.target - next).abs() < 0.5 {
            next = g.target;
            g.active = false;
        } else {
            ctx.request_repaint();
        }
        out = Some(next);
    }
    ctx.data_mut(|d| d.insert_temp(id, g));
    out
}

/// What the wheel turned this frame, in points the view should move down (negative: up): from
/// notched wheels, and from touchpads and smooth wheels, which report exact points.
fn wheel_points(ui: &egui::Ui, page: f32) -> (f32, f32) {
    ui.input(|i| {
        let (mut wheel, mut touch) = (0.0, 0.0);
        for e in &i.events {
            // Ctrl+wheel is zoom, not scrolling.
            if let egui::Event::MouseWheel { unit, delta, modifiers, .. } = e
                && !modifiers.command
            {
                let d = -if delta.y != 0.0 { delta.y } else { delta.x * f32::from(modifiers.shift) };
                match unit {
                    egui::MouseWheelUnit::Point => touch += d,
                    egui::MouseWheelUnit::Line => wheel += d * WHEEL_LINE,
                    egui::MouseWheelUnit::Page => wheel += d * page,
                }
            }
        }
        (wheel, touch)
    })
}

pub(super) fn remember_scroll<R>(ui: &egui::Ui, salt: (&str, u64), out: &egui::scroll_area::ScrollAreaOutput<R>) {
    let id = glide_id(salt);
    ui.ctx().data_mut(|d| {
        let mut g: Glide = d.get_temp(id).unwrap_or_default();
        g.pos = out.state.clamped_offset().y;
        g.end = (out.content_size.y - out.inner_rect.height()).max(0.0);
        d.insert_temp(id, g);
    });
}

// ── scrolling the cursor into view ──────────────────────────────────────────────────────────

fn remember_view_height(ui: &egui::Ui, salt: (&str, u64), h: f32) {
    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique((salt, "h")), h));
}

/// The scroll offset that brings the cursor into view, if it is out of view.
fn scroll_target(ui: &egui::Ui, pane: &mut Pane, salt: (&str, u64), row_h: f32, per_row: usize) -> Option<f32> {
    if !pane.scroll_to_cursor {
        return None;
    }
    // A view not laid out yet (a new tab) can't scroll anywhere: asked again next frame, once it
    // knows its size.
    let Some(view_h) = ui.ctx().data(|d| d.get_temp::<f32>(egui::Id::unique((salt, "h")))) else {
        ui.ctx().request_repaint();
        return None;
    };
    pane.scroll_to_cursor = false;
    let row = pane.cursor.as_ref().and_then(|c| pane.row_of(c))? / per_row.max(1);
    let spacing = ui.spacing().item_spacing.y;
    let top = row as f32 * (row_h + spacing);
    // Where the view is, or is gliding to (the scroll area's own state isn't stored under an id
    // we can name from here, so the glide keeps the offset the area last reported).
    let mut g: Glide = ui.ctx().data(|d| d.get_temp(glide_id(salt))).unwrap_or_default();
    // The range the area last reported may be from before this listing came in (a new tab's
    // empty one): the rows say how far it goes now.
    let rows = pane.visible.len().div_ceil(per_row.max(1));
    g.end = g.end.max(rows as f32 * (row_h + spacing) - view_h);
    ui.ctx().data_mut(|d| d.insert_temp(glide_id(salt), g));
    let current = if g.active { g.target } else { g.pos };
    if top < current {
        Some(top)
    } else if top + row_h > current + view_h {
        Some(top + row_h - view_h)
    } else {
        None
    }
}
