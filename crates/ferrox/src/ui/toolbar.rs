//! Navigation buttons, the location bar (breadcrumb, or a text field while editing) and the
//! filter/search field.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Key, RichText};
use ferrox_core::{Location, ViewMode};
use ferrox_fs::jobs::TransferMode;

use super::DragPaths;
use super::icons::{Glyph, glyph_button};
use crate::actions::Action;
use crate::app::{Cmd, FerroxApp};

pub fn show(app: &mut FerroxApp, ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        let pane = app.pane();
        let (back, fwd, up) = (pane.history.can_back(), pane.history.can_forward(), pane.dir().is_some_and(|d| d.parent().is_some()));
        if glyph_button(ui, Glyph::Back, "Back (Alt+Left)", back).clicked() {
            app.queue.push(Cmd::Run(Action::Back));
        }
        if glyph_button(ui, Glyph::Forward, "Forward (Alt+Right)", fwd).clicked() {
            app.queue.push(Cmd::Run(Action::Forward));
        }
        if glyph_button(ui, Glyph::Up, "Parent folder (Alt+Up)", up).clicked() {
            app.queue.push(Cmd::Run(Action::Up));
        }
        if glyph_button(ui, Glyph::Refresh, "Refresh (F5)", true).clicked() {
            app.queue.push(Cmd::Run(Action::Refresh));
        }

        // Right side first, so the location bar takes whatever width is left.
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if glyph_button(ui, Glyph::Menu, "Command palette (Ctrl+Shift+P)", true).clicked() {
                app.queue.push(Cmd::Run(Action::CommandPalette));
            }
            let grid = app.settings.view == ViewMode::Grid;
            if glyph_button(
                ui,
                if grid { Glyph::List } else { Glyph::Grid },
                if grid { "Details view (Ctrl+1)" } else { "Grid view (Ctrl+2)" },
                true,
            )
            .clicked()
            {
                app.queue.push(Cmd::Run(if grid { Action::ViewDetails } else { Action::ViewGrid }));
            }
            filter_field(app, ui);
            ui.add_space(4.0);
            location_bar(app, ui);
        });
    });
}

fn filter_field(app: &mut FerroxApp, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let (sort, hidden) = (app.settings.sort, app.settings.show_hidden);
    let focus = std::mem::take(&mut app.focus_filter);
    let pane = app.pane_mut();
    let searching = pane.search.as_ref().map(|s| s.running);
    let hint = if pane.dir().is_some() { "Filter — Enter searches subfolders" } else { "Filter" };
    let mut text = match &pane.search {
        Some(s) => s.query.clone(),
        None => pane.filter_text.clone(),
    };
    let resp = ui.add(egui::TextEdit::singleline(&mut text).hint_text(hint).desired_width(230.0));
    if focus {
        resp.request_focus();
    }
    if searching == Some(true) {
        ui.spinner();
    }
    if resp.changed() {
        if pane.search.is_some() {
            pane.end_search(&ctx);
        }
        pane.filter_text = text.clone();
        pane.rebuild(sort, hidden);
    }
    if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !text.trim().is_empty() {
        pane.start_search(&ctx, text, hidden);
    }
    if resp.has_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
        pane.end_search(&ctx);
        pane.filter_text.clear();
        pane.rebuild(sort, hidden);
        resp.surrender_focus();
    }
}

fn location_bar(app: &mut FerroxApp, ui: &mut egui::Ui) {
    let width = ui.available_width();
    if std::mem::take(&mut app.focus_address) {
        app.address_edit = Some(app.pane().dir().map(|d| d.display().to_string()).unwrap_or_default());
        ui.memory_mut(|m| m.request_focus(egui::Id::unique("address")));
    }
    if let Some(text) = &mut app.address_edit {
        let resp = ui.add(egui::TextEdit::singleline(text).id(egui::Id::unique("address")).desired_width(width));
        if resp.lost_focus() {
            let entered = ui.input(|i| i.key_pressed(Key::Enter));
            let text = std::mem::take(text);
            app.address_edit = None;
            if entered {
                match resolve(&text, app.pane().dir()) {
                    Some(p) if p.is_dir() => app.queue.push(Cmd::Go(Location::Dir(p))),
                    Some(p) if p.exists() => app.queue.push(Cmd::Open(vec![p])),
                    _ => app.queue.push(Cmd::Toast(format!("\"{text}\" doesn't exist"))),
                }
            }
        }
        return;
    }
    breadcrumb(app, ui, width);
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

fn breadcrumb(app: &mut FerroxApp, ui: &mut egui::Ui, width: f32) {
    let frame = egui::Frame::new()
        .fill(ui.visuals().extreme_bg_color)
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(4, 2))
        .stroke(ui.visuals().widgets.noninteractive.bg_stroke);
    let resp = frame
        .show(ui, |ui| {
            ui.set_width(width - 10.0);
            ui.set_height(24.0);
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let pane = app.pane();
                let crumbs: Vec<(String, Location)> = match &pane.location {
                    Location::Trash => vec![("Trash".into(), Location::Trash)],
                    Location::Dir(d) => crumbs(d),
                };
                // Long paths: keep the tail visible, as that's where you are.
                let budget = ui.available_width() - 30.0;
                let mut used = 0.0;
                let mut start = crumbs.len();
                while start > 0 {
                    let w = crumbs[start - 1].0.len() as f32 * 7.5 + 22.0;
                    if used + w > budget && start < crumbs.len() {
                        break;
                    }
                    used += w;
                    start -= 1;
                }
                if start > 0 {
                    ui.label(RichText::new("…").weak());
                }
                let last = crumbs.len().saturating_sub(1);
                for (i, (name, loc)) in crumbs.iter().enumerate().skip(start) {
                    if i > start || start > 0 {
                        ui.label(RichText::new(" › ").weak());
                    }
                    let text = if i == last { RichText::new(name).strong() } else { RichText::new(name) };
                    let r = ui.add(egui::Button::new(text).frame(false));
                    if r.clicked() {
                        app.queue.push(Cmd::Go(loc.clone()));
                    }
                    if let (Some(drop), Location::Dir(d)) = (r.dnd_release_payload::<DragPaths>(), loc) {
                        let mode = if ui.input(|i| i.modifiers.ctrl) { TransferMode::Copy } else { TransferMode::Move };
                        app.queue.push(Cmd::Transfer { sources: drop.0.clone(), dest: d.clone(), mode });
                    }
                }
                // The empty rest of the bar switches to typing, like other file managers.
                let rest = ui.allocate_response(ui.available_size(), egui::Sense::click());
                rest.clicked()
            })
            .inner
        })
        .inner;
    if resp {
        app.focus_address = true;
    }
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
