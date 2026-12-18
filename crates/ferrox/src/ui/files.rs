//! The folder view: details (a table) and grid (tiles with thumbnails). Both are virtualised:
//! only the rows on screen are laid out, so 100,000 entries scroll as smoothly as 100.

use eframe::egui::{self, Color32, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use ferrox_core::{Entry, FileKind, Location, SortKey, ViewMode, format};
use ferrox_fs::jobs::TransferMode;

use super::{DragPaths, ViewCtx, icons, menus};
use crate::app::Cmd;
use crate::pane::Pane;

const ROW_H: f32 = 28.0;

pub fn show(ui: &mut egui::Ui, pane: &mut Pane, v: &mut ViewCtx) {
    let accent = super::theme::accent(v.settings);
    let outer = ui.available_rect_before_wrap();
    if v.dual {
        pane_header(ui, pane, v, accent);
    }
    let rect = ui.available_rect_before_wrap();
    // The background first: rows drawn later sit on top of it and win the pointer.
    let bg = ui.interact(rect, egui::Id::unique(("pane-bg", pane.id)), Sense::click());
    background(ui, &bg, pane, v, accent);

    if let Some(err) = &pane.error {
        centered(ui, rect, &format!("Can't open this folder\n{err}"));
    } else if pane.visible.is_empty() && !pane.loading {
        let msg = if pane.search.as_ref().is_some_and(|s| !s.running) {
            "Nothing found"
        } else if pane.search.is_some() {
            ""
        } else if !pane.filter_text.is_empty() {
            "No names match the filter"
        } else if pane.is_trash() {
            "The Trash is empty"
        } else {
            "This folder is empty"
        };
        centered(ui, rect, msg);
    } else {
        match v.settings.view {
            ViewMode::Details => details(ui, pane, v, accent),
            ViewMode::Grid => grid(ui, pane, v, accent),
        }
    }
    if v.dual && v.active {
        ui.painter().rect_stroke(outer, 0.0, Stroke::new(1.0, accent.gamma_multiply(0.6)), StrokeKind::Inside);
    }
}

fn pane_header(ui: &mut egui::Ui, pane: &Pane, v: &mut ViewCtx, accent: Color32) {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
    let text = pane.dir().map(|d| d.display().to_string()).unwrap_or_else(|| pane.title());
    let color = if v.active { accent } else { ui.visuals().weak_text_color() };
    cell(ui, &ui.painter_at(rect), rect.shrink2(vec2(8.0, 0.0)), &text, color);
    if resp.clicked() {
        v.queue.push(Cmd::FocusPane(v.index));
    }
}

fn centered(ui: &egui::Ui, rect: Rect, text: &str) {
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(15.0), ui.visuals().weak_text_color());
}

fn background(ui: &mut egui::Ui, bg: &egui::Response, pane: &mut Pane, v: &mut ViewCtx, accent: Color32) {
    if bg.clicked() || bg.secondary_clicked() {
        v.queue.push(Cmd::FocusPane(v.index));
        if bg.clicked() && !ui.input(|i| i.modifiers.ctrl || i.modifiers.shift) {
            pane.selected.clear();
        }
    }
    bg.context_menu(|ui| menus::background(ui, pane, v));
    if let Some(dir) = pane.dir() {
        if let Some(drop) = bg.dnd_release_payload::<DragPaths>() {
            v.queue.push(transfer(ui, &drop.0, dir));
        } else if bg.dnd_hover_payload::<DragPaths>().is_some() {
            ui.painter().rect_stroke(bg.rect.shrink(2.0), 6.0, Stroke::new(1.5, accent.gamma_multiply(0.5)), StrokeKind::Inside);
        }
    }
}

fn transfer(ui: &egui::Ui, sources: &[std::path::PathBuf], dest: &std::path::Path) -> Cmd {
    let mode = if ui.input(|i| i.modifiers.ctrl) { TransferMode::Copy } else { TransferMode::Move };
    Cmd::Transfer { sources: sources.to_vec(), dest: dest.to_path_buf(), mode }
}

// ── details ─────────────────────────────────────────────────────────────────────────────────

struct Columns {
    name: f32,
    rest: Vec<(&'static str, Option<SortKey>, f32)>,
}

fn columns(width: f32, trash: bool) -> Columns {
    let rest: Vec<(&'static str, Option<SortKey>, f32)> = if trash {
        vec![("Original location", None, 240.0), ("Deleted", Some(SortKey::Modified), 150.0), ("Size", Some(SortKey::Size), 90.0)]
    } else {
        vec![
            ("Size", Some(SortKey::Size), 90.0),
            ("Modified", Some(SortKey::Modified), 150.0),
            ("Kind", Some(SortKey::Kind), 120.0),
            ("Permissions", None, 100.0),
        ]
    };
    // Drop the least important columns first when the pane is narrow.
    let mut rest = rest;
    while rest.len() > 1 && width - rest.iter().map(|c| c.2).sum::<f32>() < 220.0 {
        rest.pop();
    }
    let name = (width - rest.iter().map(|c| c.2).sum::<f32>()).max(120.0);
    Columns { name, rest }
}

fn details(ui: &mut egui::Ui, pane: &mut Pane, v: &mut ViewCtx, accent: Color32) {
    let width = ui.available_width();
    let cols = columns(width, pane.is_trash());
    header(ui, &cols, v);

    let n = pane.visible.len();
    let scroll_id = ("rows", pane.id);
    let mut area = egui::ScrollArea::vertical().id_salt(scroll_id).auto_shrink([false, false]);
    if let Some(offset) = scroll_target(ui, pane, scroll_id, ROW_H, 1) {
        area = area.vertical_scroll_offset(offset);
    }
    let out = area.show_rows(ui, ROW_H, n, |ui, range| {
        for row in range {
            let (rect, resp) = ui.allocate_exact_size(vec2(width, ROW_H), Sense::click_and_drag());
            let entry = pane.entry(row).clone();
            row_background(ui, rect, &resp, pane, &entry, row, v, accent);
            let dim = is_cut(v, &entry);
            let text_color = if dim { ui.visuals().weak_text_color() } else { ui.visuals().text_color() };
            let painter = ui.painter_at(rect);

            let icon = Rect::from_min_size(rect.min + vec2(8.0, 4.0), vec2(20.0, 20.0));
            icons::paint_entry(&painter, icon, &entry, ui.visuals().dark_mode);
            let name_rect = Rect::from_min_max(pos2(rect.min.x + 36.0, rect.min.y), pos2(rect.min.x + cols.name - 8.0, rect.max.y));
            if !inline_rename(ui, pane, &entry, name_rect, v) {
                cell(ui, &painter, name_rect, &entry.name, text_color);
            }
            let mut x = rect.min.x + cols.name;
            let weak = ui.visuals().weak_text_color();
            for (title, _, w) in &cols.rest {
                let r = Rect::from_min_size(pos2(x, rect.min.y), vec2(*w - 8.0, ROW_H));
                let text = column_text(pane, &entry, title);
                cell(ui, &painter, r, &text, weak);
                x += w;
            }
            item_interaction(ui, &resp, pane, &entry, row, v);
        }
    });
    remember_view_height(ui, scroll_id, out.inner_rect.height());
}

fn header(ui: &mut egui::Ui, cols: &Columns, v: &mut ViewCtx) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
    let sort = v.settings.sort;
    let mut x = rect.min.x;
    let mut all = vec![("Name", Some(SortKey::Name), cols.name)];
    all.extend(cols.rest.iter().cloned());
    for (i, (title, key, w)) in all.into_iter().enumerate() {
        let r = Rect::from_min_size(pos2(x, rect.min.y), vec2(w, rect.height()));
        let resp = ui.interact(r, ui.scope_id().with(("col", i)), if key.is_some() { Sense::click() } else { Sense::hover() });
        if resp.hovered() && key.is_some() {
            ui.painter().rect_filled(r.shrink(1.0), 4.0, ui.visuals().faint_bg_color);
        }
        let pad = if i == 0 { 36.0 } else { 0.0 };
        let weak = ui.visuals().weak_text_color();
        let text =
            ui.painter().text(pos2(r.min.x + pad, r.center().y), egui::Align2::LEFT_CENTER, title, egui::FontId::proportional(12.5), weak);
        if key == Some(sort.key) {
            let glyph = if sort.descending { icons::Glyph::SortDown } else { icons::Glyph::SortUp };
            icons::paint_glyph(ui.painter(), Rect::from_center_size(pos2(text.max.x + 9.0, r.center().y), vec2(12.0, 12.0)), glyph, weak);
        }
        if let (true, Some(k)) = (resp.clicked(), key) {
            v.queue.push(Cmd::SortBy(k));
        }
        x += w;
    }
    ui.painter().hline(rect.x_range(), rect.max.y, ui.visuals().widgets.noninteractive.bg_stroke);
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
        "Modified" | "Deleted" => format::date(e.modified_ms),
        "Kind" => e.file_kind.label().to_string(),
        "Permissions" => format::permissions(
            e.mode,
            if e.is_symlink() {
                'l'
            } else if e.is_dir() {
                'd'
            } else {
                '-'
            },
        ),
        "Original location" => pane.origins.get(&e.path).and_then(|o| o.parent()).map(|p| p.display().to_string()).unwrap_or_default(),
        _ => String::new(),
    }
}

/// Text clipped to its cell with an ellipsis.
fn cell(ui: &egui::Ui, painter: &egui::Painter, rect: Rect, text: &str, color: Color32) {
    let font = egui::FontId::proportional(14.0);
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width().max(1.0));
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    painter.galley(pos2(rect.min.x, rect.center().y - galley.size().y / 2.0), galley, color);
}

// ── grid ────────────────────────────────────────────────────────────────────────────────────

fn grid(ui: &mut egui::Ui, pane: &mut Pane, v: &mut ViewCtx, accent: Color32) {
    let g = v.settings.grid_size;
    let (tile_w, tile_h) = (g + 16.0, g + 46.0);
    let width = ui.available_width();
    ui.ctx().memory_mut(|m| m.data.insert_temp(egui::Id::unique(("grid-width", pane.id)), width));
    let cols = ((width / tile_w).floor() as usize).max(1);
    let pad = (width - cols as f32 * tile_w) / 2.0;
    let n = pane.visible.len();
    let rows = n.div_ceil(cols);
    let scroll_id = ("tiles", pane.id);
    let mut area = egui::ScrollArea::vertical().id_salt(scroll_id).auto_shrink([false, false]);
    if let Some(offset) = scroll_target(ui, pane, scroll_id, tile_h, cols) {
        area = area.vertical_scroll_offset(offset);
    }
    let out = area.show_rows(ui, tile_h, rows, |ui, range| {
        for r in range {
            let (line, _) = ui.allocate_exact_size(vec2(width, tile_h), Sense::hover());
            for c in 0..cols {
                let row = r * cols + c;
                if row >= n {
                    break;
                }
                let rect = Rect::from_min_size(pos2(line.min.x + pad + c as f32 * tile_w, line.min.y), vec2(tile_w, tile_h)).shrink(3.0);
                let resp = ui.interact(rect, egui::Id::unique(("tile", pane.id, row)), Sense::click_and_drag());
                let entry = pane.entry(row).clone();
                row_background(ui, rect, &resp, pane, &entry, row, v, accent);
                let painter = ui.painter_at(rect);
                let icon_rect = Rect::from_min_size(pos2(rect.center().x - g / 2.0, rect.min.y + 6.0), vec2(g, g));
                let thumb = (entry.file_kind == FileKind::Image && FileKind::is_decodable_image(&entry.extension()))
                    .then(|| v.thumbs.get(&entry.path).cloned())
                    .flatten();
                match thumb {
                    Some(t) => icons::paint_thumbnail(&painter, icon_rect, &t),
                    None => icons::paint_entry(&painter, icon_rect.shrink(g * 0.08), &entry, ui.visuals().dark_mode),
                }
                let name_rect = Rect::from_min_max(pos2(rect.min.x + 4.0, icon_rect.max.y + 4.0), pos2(rect.max.x - 4.0, rect.max.y - 2.0));
                if !inline_rename(ui, pane, &entry, name_rect.with_max_y(name_rect.min.y + 24.0), v) {
                    let color = if is_cut(v, &entry) { ui.visuals().weak_text_color() } else { ui.visuals().text_color() };
                    let mut job =
                        egui::text::LayoutJob::simple(entry.name.clone(), egui::FontId::proportional(13.0), color, name_rect.width());
                    job.halign = egui::Align::Center;
                    job.wrap.max_rows = 2;
                    job.wrap.break_anywhere = true;
                    let galley = ui.fonts_mut(|f| f.layout_job(job));
                    painter.galley(pos2(name_rect.center().x, name_rect.min.y), galley, color);
                }
                item_interaction(ui, &resp, pane, &entry, row, v);
            }
        }
    });
    remember_view_height(ui, scroll_id, out.inner_rect.height());
}

// ── shared row behaviour ────────────────────────────────────────────────────────────────────

#[allow(clippy::too_many_arguments)]
fn row_background(ui: &egui::Ui, rect: Rect, resp: &egui::Response, pane: &Pane, entry: &Entry, row: usize, v: &ViewCtx, accent: Color32) {
    let selected = pane.selected.contains(&entry.path);
    let visuals = ui.visuals();
    let drop_here = entry.is_dir() && resp.dnd_hover_payload::<DragPaths>().is_some_and(|p| !p.0.contains(&entry.path));
    let fill = if selected {
        if v.active { visuals.selection.bg_fill } else { visuals.selection.bg_fill.gamma_multiply(0.5) }
    } else if resp.hovered() || drop_here {
        visuals.faint_bg_color
    } else if v.settings.view == ViewMode::Details && row % 2 == 1 {
        visuals.faint_bg_color.gamma_multiply(0.35)
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, 6.0, fill);
    if drop_here {
        ui.painter().rect_stroke(rect, 6.0, Stroke::new(1.5, accent), StrokeKind::Inside);
    } else if pane.cursor.as_ref() == Some(&entry.path) && v.active && !selected {
        ui.painter().rect_stroke(rect, 6.0, Stroke::new(1.0, accent.gamma_multiply(0.6)), StrokeKind::Inside);
    }
}

fn is_cut(v: &ViewCtx, e: &Entry) -> bool {
    v.cut.is_some_and(|c| c.contains(&e.path))
}

fn item_interaction(ui: &mut egui::Ui, resp: &egui::Response, pane: &mut Pane, entry: &Entry, row: usize, v: &mut ViewCtx) {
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

    if resp.drag_started() && !pane.selected.contains(&entry.path) {
        pane.select_only(entry.path.clone());
    }
    if resp.dragged() && !pane.is_trash() {
        resp.dnd_set_drag_payload(DragPaths(pane.selected_paths()));
        let n = pane.selected.len();
        egui::Tooltip::always_open(ui.ctx().clone(), ui.layer_id(), egui::Id::unique("drag-tip"), egui::PopupAnchor::Pointer).show(|ui| {
            ui.label(format!("{} — Ctrl copies", format::count(n, "item", "items")));
        });
    }
    if entry.is_dir()
        && let Some(drop) = resp.dnd_release_payload::<DragPaths>()
        && !drop.0.contains(&entry.path)
    {
        v.queue.push(transfer(ui, &drop.0, &entry.path));
    }
    if let Location::Dir(_) = pane.location {
        resp.clone().on_hover_text_at_pointer(tooltip(entry));
    }
}

fn tooltip(e: &Entry) -> String {
    let mut s = e.name.clone();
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
    let resp = ui.put(rect, egui::TextEdit::singleline(text).id(id).margin(egui::Margin::symmetric(4, 2)));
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

// ── scrolling the cursor into view ──────────────────────────────────────────────────────────

fn remember_view_height(ui: &egui::Ui, salt: (&str, u64), h: f32) {
    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique((salt, "h")), h));
}

/// The scroll offset that brings the cursor into view, if it is out of view.
fn scroll_target(ui: &egui::Ui, pane: &mut Pane, salt: (&str, u64), row_h: f32, per_row: usize) -> Option<f32> {
    if !std::mem::take(&mut pane.scroll_to_cursor) {
        return None;
    }
    let row = pane.cursor.as_ref().and_then(|c| pane.row_of(c))? / per_row.max(1);
    let view_h = ui.ctx().data(|d| d.get_temp::<f32>(egui::Id::unique((salt, "h")))).unwrap_or(400.0);
    let spacing = ui.spacing().item_spacing.y;
    let top = row as f32 * (row_h + spacing);
    let current = egui::scroll_area::State::load(ui.ctx(), ui.make_persistent_id(salt)).map_or(0.0, |s| s.clamped_offset().y);
    if top < current {
        Some(top)
    } else if top + row_h > current + view_h {
        Some(top + row_h - view_h)
    } else {
        None
    }
}
