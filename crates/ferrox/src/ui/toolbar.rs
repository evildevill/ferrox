//! The address row: back, forward, up and refresh; the location as a breadcrumb in a pill (a text
//! field while editing); and the search box, which filters as you type and searches subfolders on
//! Enter.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Key, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use ferrox_core::Location;

use super::icons::{Glyph, icon_button, paint_glyph};
use super::theme::{self, Palette};
use crate::actions::Action;
use crate::app::{Cmd, FerroxApp};

const H: f32 = 32.0;
const SEARCH_W: f32 = 250.0;

pub fn show(app: &mut FerroxApp, ui: &mut egui::Ui) {
    let p = Palette::of(ui.ctx());
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let pane = app.pane();
        let page = app.tab().storage.is_some();
        let (back, fwd, up) = (
            page || pane.history.can_back(),
            pane.history.can_forward(),
            page || pane.dir().is_some_and(|d| d.parent().is_some()) || pane.archive().is_some(),
        );
        for (glyph, tip, enabled, action) in [
            (Glyph::Back, "Back (Alt+Left)", back, Action::Back),
            (Glyph::Forward, "Forward (Alt+Right)", fwd, Action::Forward),
            (Glyph::Up, "Parent folder (Alt+Up)", up, Action::Up),
            (Glyph::Refresh, "Refresh (F5)", true, Action::Refresh),
        ] {
            if icon_button(ui, glyph, tip, enabled).clicked() {
                app.queue.push(Cmd::Run(action));
            }
        }
        ui.add_space(6.0);
        let search_w = SEARCH_W.min(ui.available_width() * 0.35);
        let address_w = ui.available_width() - search_w - 8.0;
        location_bar(app, ui, &p, address_w);
        ui.add_space(8.0);
        search_box(app, ui, &p, search_w);
    });
}

/// A rounded field background; returns the rect inside it.
fn pill(ui: &egui::Ui, rect: Rect, p: &Palette, focused: bool) {
    ui.painter().rect(rect, theme::RADIUS_SM, p.control, Stroke::new(1.0, p.border), StrokeKind::Inside);
    if focused {
        // Fluent's focused field: an accent line along the bottom.
        let line = Rect::from_min_max(pos2(rect.min.x + 1.0, rect.max.y - 2.0), pos2(rect.max.x - 1.0, rect.max.y));
        ui.painter().rect_filled(line, egui::CornerRadius { sw: theme::RADIUS_SM, se: theme::RADIUS_SM, ..Default::default() }, p.accent);
    }
}

fn search_box(app: &mut FerroxApp, ui: &mut egui::Ui, p: &Palette, width: f32) {
    let ctx = ui.ctx().clone();
    let (sort, hidden) = (app.settings.sort, app.settings.show_hidden);
    let focus = std::mem::take(&mut app.focus_filter);
    let title = app.pane_title(app.pane());
    let pane = app.pane_mut();
    let searching = pane.search.as_ref().is_some_and(|s| s.running);
    let hint = match pane.dir() {
        Some(_) => format!("Search {title}"),
        None => "Filter".to_string(),
    };
    let mut text = pane.filter_text.clone();
    let (rect, _) = ui.allocate_exact_size(vec2(width, H), Sense::hover());
    let id = egui::Id::unique("search-box");
    let focused = ui.memory(|m| m.has_focus(id));
    pill(ui, rect, p, focused);
    paint_glyph(ui.painter(), Rect::from_center_size(pos2(rect.min.x + 18.0, rect.center().y), vec2(14.0, 14.0)), Glyph::Search, p.text2);
    let field = Rect::from_min_max(pos2(rect.min.x + 32.0, rect.min.y), pos2(rect.max.x - if searching { 28.0 } else { 8.0 }, rect.max.y));
    let resp = ui.put(
        field,
        egui::TextEdit::singleline(&mut text)
            .id(id)
            .frame(egui::Frame::NONE)
            .hint_text(egui::RichText::new(hint).color(p.text3))
            .align(egui::Align2::LEFT_CENTER)
            .desired_width(field.width()),
    );
    if searching {
        ui.put(Rect::from_center_size(pos2(rect.max.x - 16.0, rect.center().y), vec2(14.0, 14.0)), egui::Spinner::new().size(14.0));
    }
    if focus {
        resp.request_focus();
        // With the caret after the text, so typing that started the search carries on.
        if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), id) {
            let end = egui::text::CCursor::new(text.chars().count());
            state.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
            state.store(ui.ctx(), id);
        } else {
            let mut state = egui::text_edit::TextEditState::default();
            state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(text.chars().count()))));
            state.store(ui.ctx(), id);
        }
    }
    // Live: what is shown narrows with every key, and once typing pauses the whole folder tree is
    // searched (the search before is dropped). Enter searches at once.
    const PAUSE: std::time::Duration = std::time::Duration::from_millis(250);
    if resp.changed() {
        pane.filter_text = text.clone();
        if text.trim().is_empty() {
            pane.end_search(&ctx);
        } else if pane.dir().is_some() {
            pane.search_due = Some(std::time::Instant::now());
            ctx.request_repaint_after(PAUSE);
        }
        pane.rebuild(sort, hidden);
    }
    let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    let paused = pane.search_due.is_some_and(|t| t.elapsed() >= PAUSE);
    if (enter || paused) && !text.trim().is_empty() && pane.search.as_ref().is_none_or(|s| s.query != text) {
        pane.start_search(&ctx, text, hidden);
    } else if paused {
        pane.search_due = None;
    } else if let Some(t) = pane.search_due {
        ctx.request_repaint_after(PAUSE.saturating_sub(t.elapsed()));
    }
    if resp.has_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
        pane.end_search(&ctx);
        pane.filter_text.clear();
        pane.rebuild(sort, hidden);
        resp.surrender_focus();
    }
    resp.on_hover_text("Filter this folder; Enter searches subfolders too (Ctrl+F)");
}

fn location_bar(app: &mut FerroxApp, ui: &mut egui::Ui, p: &Palette, width: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(width.max(80.0), H), Sense::hover());
    let id = egui::Id::unique("address");
    if std::mem::take(&mut app.focus_address) {
        let text = app.pane().location.shown_path().map(|d| d.display().to_string()).unwrap_or_default();
        app.suggest.begin(&text);
        app.address_edit = Some(text);
        ui.memory_mut(|m| m.request_focus(id));
    }
    if app.address_edit.is_some() {
        pill(ui, rect, p, true);
        super::address::edit(app, ui, p, rect, rect.shrink2(vec2(10.0, 0.0)), id);
        return;
    }
    pill(ui, rect, p, false);
    breadcrumb(app, ui, p, rect);
}

/// `~` expands to home; relative paths are taken from the open folder.
pub fn resolve(text: &str, base: Option<&Path>) -> Option<PathBuf> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    let p = if t == "~" {
        crate::app::home()
    } else if let Some(rest) = t.strip_prefix("~/") {
        crate::app::home().join(rest)
    } else if let Some(rest) = t.strip_prefix("file://") {
        ferrox_core::uri::unescape_path(rest)
    } else {
        let p = PathBuf::from(t);
        if p.is_absolute() { p } else { base?.join(p) }
    };
    Some(p)
}

fn breadcrumb(app: &mut FerroxApp, ui: &mut egui::Ui, p: &Palette, rect: Rect) {
    if let Some(page) = &app.tab().storage {
        // The Storage page: what it looks at. Clicking the bar types a path, which leaves it.
        let text = format!("Storage  ›  {}", super::storage::shown(&page.root));
        paint_glyph(
            ui.painter(),
            Rect::from_center_size(pos2(rect.min.x + 19.0, rect.center().y), vec2(15.0, 15.0)),
            Glyph::Storage,
            p.text2,
        );
        ui.painter().text(pos2(rect.min.x + 38.0, rect.center().y), egui::Align2::LEFT_CENTER, text, theme::body(13.5), p.text);
        if ui.interact(rect, egui::Id::unique("storage-crumb"), Sense::click()).on_hover_cursor(egui::CursorIcon::Text).clicked() {
            app.focus_address = true;
        }
        return;
    }
    let pane = app.pane();
    // Inside an opened locked item the path is in memory; show it where its locked file is.
    let opened = pane.dir().and_then(|d| app.opened.containing(d)).map(|(l, i)| (l.to_path_buf(), i.to_path_buf()));
    let device = pane.dir().and_then(|d| app.device_at(d)).and_then(|d| Some((d.name.clone(), d.path.clone()?, d.kind)));
    let crumbs: Vec<(String, Location)> = match (&pane.location, &opened) {
        (Location::Trash, _) => vec![("Trash".into(), Location::Trash)],
        // The archive's own folder, the archive, then the folders inside it.
        (Location::Archive { file, inner }, _) => {
            let mut c = file.parent().map(crumbs).unwrap_or_default();
            c.push((
                file.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                Location::Archive { file: file.clone(), inner: String::new() },
            ));
            let mut base = String::new();
            for part in inner.split('/').filter(|p| !p.is_empty()) {
                if !base.is_empty() {
                    base.push('/');
                }
                base.push_str(part);
                c.push((part.to_string(), Location::Archive { file: file.clone(), inner: base.clone() }));
            }
            c
        }
        (Location::Dir(d), Some((locked, item))) => {
            let mut c = locked.parent().map(crumbs).unwrap_or_default();
            let mut base = item.clone();
            c.push((item.file_name().unwrap_or_default().to_string_lossy().into_owned(), Location::Dir(base.clone())));
            for part in d.strip_prefix(item).into_iter().flat_map(Path::components) {
                base.push(part);
                c.push((part.as_os_str().to_string_lossy().into_owned(), Location::Dir(base.clone())));
            }
            c
        }
        (Location::Dir(d), None) => match device.as_ref().and_then(|(name, root, _)| Some((name, root, d.strip_prefix(root).ok()?))) {
            // On a device: its name, then the folders inside it.
            Some((name, root, rest)) => {
                let mut c = vec![(name.clone(), Location::Dir(root.clone()))];
                let mut base = root.clone();
                for part in rest.components() {
                    base.push(part);
                    c.push((part.as_os_str().to_string_lossy().into_owned(), Location::Dir(base.clone())));
                }
                c
            }
            None => crumbs(d),
        },
    };
    let lead = match &pane.location {
        _ if opened.is_some() => Glyph::Unlock,
        _ if device.is_some() => device.as_ref().map(|(_, _, k)| super::icons::device_glyph(*k)).unwrap_or(Glyph::Drive),
        Location::Trash => Glyph::Trash,
        Location::Archive { .. } => Glyph::FileArchive,
        Location::Dir(d) if d.starts_with(crate::app::home()) => Glyph::Home,
        Location::Dir(_) => Glyph::Drive,
    };
    let inner = rect.shrink2(vec2(6.0, 0.0));
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::left_to_right(egui::Align::Center)));
    ui.spacing_mut().item_spacing.x = 0.0;
    let (icon_rect, icon) = ui.allocate_exact_size(vec2(26.0, H - 6.0), Sense::click());
    if icon.hovered() {
        ui.painter().rect_filled(icon_rect, 4.0, p.hover);
    }
    paint_glyph(ui.painter(), Rect::from_center_size(icon_rect.center(), vec2(15.0, 15.0)), lead, p.text2);
    if icon.on_hover_text("Home").clicked() {
        app.queue.push(Cmd::Go(Location::Dir(crate::app::home())));
    }

    // Measure the crumbs, and keep the tail visible on long paths: that's where you are.
    let last = crumbs.len().saturating_sub(1);
    let widths: Vec<f32> = crumbs
        .iter()
        .enumerate()
        .map(|(i, (name, _))| {
            let font = if i == last { theme::strong(13.5) } else { theme::body(13.5) };
            ui.fonts_mut(|f| f.layout_no_wrap(name.clone(), font, p.text).size().x) + 16.0 + 16.0
        })
        .collect();
    let budget = ui.available_width() - 40.0;
    let mut used = 0.0;
    let mut start = crumbs.len();
    while start > 0 && (used + widths[start - 1] <= budget || start == crumbs.len()) {
        used += widths[start - 1];
        start -= 1;
    }
    if start > 0 {
        chevron(&mut ui, p);
        ui.label(egui::RichText::new("…").color(p.text3));
    }
    for (i, (name, loc)) in crumbs.iter().enumerate().skip(start) {
        chevron(&mut ui, p);
        let font = if i == last { theme::strong(13.5) } else { theme::body(13.5) };
        let galley = ui.fonts_mut(|f| f.layout_no_wrap(name.clone(), font, if i == last { p.text } else { p.text2 }));
        let (r, resp) = ui.allocate_exact_size(vec2(galley.size().x + 12.0, H - 6.0), Sense::click());
        if resp.hovered() {
            ui.painter().rect_filled(r, 4.0, p.hover);
        }
        ui.painter().galley(pos2(r.min.x + 6.0, r.center().y - galley.size().y / 2.0), galley, p.text);
        if resp.clicked() {
            app.queue.push(Cmd::Go(loc.clone()));
        }
        if let Location::Dir(d) = loc {
            let t = super::dnd::target(&ui, &resp, r, 4.0, super::dnd::Glow::Fill, d, name);
            if let Some(cmd) = t.drop {
                app.queue.push(cmd);
            } else if t.ready && i != last {
                // Held over a folder up the path: go there.
                let (wait, go) = super::dnd::spring(ui.ctx(), resp.id, super::dnd::SPRING);
                super::dnd::paint_spring(&ui, r, wait);
                if go {
                    app.queue.push(Cmd::Go(loc.clone()));
                }
            }
        }
    }
    // The empty rest of the bar switches to typing, like other file managers.
    let rest = ui.allocate_response(ui.available_size(), Sense::click());
    if rest.on_hover_cursor(egui::CursorIcon::Text).clicked() {
        app.focus_address = true;
    }
}

fn chevron(ui: &mut egui::Ui, p: &Palette) {
    let (r, _) = ui.allocate_exact_size(vec2(16.0, H - 6.0), Sense::hover());
    paint_glyph(ui.painter(), Rect::from_center_size(r.center(), vec2(10.0, 10.0)), Glyph::ChevronRight, p.text3);
}

fn crumbs(dir: &Path) -> Vec<(String, Location)> {
    let home = crate::app::home();
    let mut out = Vec::new();
    let mut base = PathBuf::new();
    let components = dir.components().peekable();
    if dir.starts_with(&home) && home != Path::new("/") {
        out.push(("Home".to_string(), Location::Dir(home.clone())));
        base = home.clone();
        let rest = dir.strip_prefix(&home).unwrap_or(Path::new(""));
        for c in rest.components() {
            base.push(c);
            out.push((c.as_os_str().to_string_lossy().into_owned(), Location::Dir(base.clone())));
        }
        return out;
    }
    for c in components {
        base.push(c);
        let name = match c {
            std::path::Component::RootDir => "/".to_string(),
            other => other.as_os_str().to_string_lossy().into_owned(),
        };
        out.push((name, Location::Dir(base.clone())));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_paths() {
        assert_eq!(resolve("/etc", None), Some(PathBuf::from("/etc")));
        assert_eq!(resolve("sub", Some(Path::new("/a"))), Some(PathBuf::from("/a/sub")));
        assert_eq!(resolve("~", None), Some(crate::app::home()));
        assert_eq!(resolve("file:///a%20b", None), Some(PathBuf::from("/a b")));
        assert_eq!(resolve("  ", None), None);
    }

    #[test]
    fn crumbs_outside_home() {
        let c = crumbs(Path::new("/usr/share"));
        let names: Vec<&str> = c.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["/", "usr", "share"]);
    }
}
