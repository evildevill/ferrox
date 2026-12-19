//! The card's command bar: New ▾ and the everyday file commands on the left; sort, view and the
//! panes on the right. Every entry is an `Action`, so it does exactly what its shortcut does.

use eframe::egui::{self, Color32, Rect, Sense, pos2, vec2};
use ferrox_core::{SortKey, SortSpec, ViewMode};

use super::icons::{Glyph, icon_button, paint_glyph, toggle_button};
use super::menus;
use super::theme::{self, Palette};
use crate::actions::Action;
use crate::app::{Cmd, FerroxApp};

pub fn show(app: &mut FerroxApp, ui: &mut egui::Ui) {
    let p = Palette::of(ui.ctx());
    let pane = app.pane();
    let trash = pane.is_trash();
    let has_sel = !pane.selected.is_empty();
    let has_clip = app.clipboard.is_some();
    let all_locked = has_sel && pane.selected.iter().all(|p| ferrox_fs::vault::is_locked(p));
    // Inside an opened locked item: offer to lock it again now, and say when it will by itself.
    let after = std::time::Duration::from_secs(u64::from(app.settings.relock_minutes.max(1)) * 60);
    let opened = pane.dir().and_then(|d| Some((app.opened.containing(d)?.0.to_path_buf(), app.opened.locks_in(d, after)?)));
    let mut q = Vec::new();

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        if pane.archive().is_some() {
            // Read-only: take things out.
            let r = labeled(ui, &p, Glyph::FileArchive, if has_sel { "Extract Selected" } else { "Extract All" }, false, true);
            if r.clicked() {
                q.push(Cmd::Run(Action::ExtractHere));
            }
            separator(ui, &p);
            run(ui, &mut q, Glyph::Copy, Action::Copy, has_sel);
            run(ui, &mut q, Glyph::Eye, Action::QuickLook, has_sel);
        } else if trash {
            let r = labeled(ui, &p, Glyph::Refresh, "Restore", false, has_sel);
            if r.clicked() {
                q.push(Cmd::Restore(app.pane().selected_paths()));
            }
            run(ui, &mut q, Glyph::Delete, Action::DeletePermanently, has_sel);
            separator(ui, &p);
            let r = labeled(ui, &p, Glyph::Trash, "Empty Trash", false, true);
            if r.clicked() {
                q.push(Cmd::Run(Action::EmptyTrash));
            }
        } else {
            let new = labeled(ui, &p, Glyph::NewItem, "New", true, true);
            egui::Popup::menu(&new).width(220.0).show(|ui| {
                menus::frame(ui, 220.0);
                menus::action(ui, Action::NewFolder, &mut q);
                menus::action(ui, Action::NewFile, &mut q);
            });
            separator(ui, &p);
            run(ui, &mut q, Glyph::Cut, Action::Cut, has_sel);
            run(ui, &mut q, Glyph::Copy, Action::Copy, has_sel);
            run(ui, &mut q, Glyph::Paste, Action::Paste, has_clip);
            run(ui, &mut q, Glyph::Rename, Action::Rename, has_sel);
            run(ui, &mut q, Glyph::Delete, Action::Trash, has_sel);
            separator(ui, &p);
            run(ui, &mut q, Glyph::Info, Action::Properties, has_sel);
            if all_locked {
                run(ui, &mut q, Glyph::Unlock, Action::Unlock, true);
            } else {
                run(ui, &mut q, Glyph::Lock, Action::Lock, has_sel);
            }
            run(ui, &mut q, Glyph::Terminal, Action::OpenTerminal, true);
        }
        if let Some((locked, left)) = &opened {
            separator(ui, &p);
            let r = labeled(ui, &p, Glyph::Lock, "Lock now", false, true);
            let mins = left.as_secs().div_ceil(60);
            if r.on_hover_text(format!(
                "This item is unlocked in memory. It locks itself again once unused for {mins} min, and when Ferrox closes."
            ))
            .clicked()
            {
                q.push(Cmd::LockNow(locked.clone()));
            }
        }
        let more = icon_button(ui, Glyph::More, "More", true);
        egui::Popup::menu(&more).width(250.0).show(|ui| {
            menus::frame(ui, 250.0);
            for a in [Action::SelectAll, Action::InvertSelection] {
                menus::action(ui, a, &mut q);
            }
            menus::separator(ui);
            for a in [Action::CopyPath, Action::Duplicate, Action::Bookmark] {
                menus::action(ui, a, &mut q);
            }
            menus::separator(ui);
            for a in [Action::Undo, Action::Redo] {
                menus::action(ui, a, &mut q);
            }
            menus::separator(ui);
            for a in [Action::NewWindow, Action::CommandPalette, Action::Settings] {
                menus::action(ui, a, &mut q);
            }
        });

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let s = &app.settings;
            if toggle_button(ui, Glyph::PreviewPane, "Preview pane (Alt+P)", true, s.show_preview).clicked() {
                q.push(Cmd::Run(Action::TogglePreview));
            }
            let dual = app.tab().panes.len() > 1;
            if toggle_button(ui, Glyph::DualPane, "Dual pane (F3)", true, dual).clicked() {
                q.push(Cmd::Run(Action::ToggleDualPane));
            }
            separator(ui, &p);
            let glyph = if s.view == ViewMode::Grid { Glyph::ViewGrid } else { Glyph::ViewList };
            let view = labeled(ui, &p, glyph, "", true, true).on_hover_text("View");
            egui::Popup::menu(&view).width(230.0).show(|ui| {
                menus::frame(ui, 230.0);
                menus::toggle(ui, "Details", s.view == ViewMode::Details, Action::ViewDetails, &mut q);
                menus::toggle(ui, "Grid", s.view == ViewMode::Grid, Action::ViewGrid, &mut q);
                menus::separator(ui);
                menus::toggle(ui, "Hidden files", s.show_hidden, Action::ToggleHidden, &mut q);
                menus::toggle(ui, "Sidebar", s.show_sidebar, Action::ToggleSidebar, &mut q);
                menus::separator(ui);
                menus::action(ui, Action::ZoomIn, &mut q);
                menus::action(ui, Action::ZoomOut, &mut q);
            });
            let sort = labeled(ui, &p, Glyph::Sort, "", true, true).on_hover_text("Sort");
            egui::Popup::menu(&sort).width(210.0).show(|ui| sort_menu(ui, s.sort, &mut q));
        });
    });
    app.queue.extend(q);
}

fn sort_menu(ui: &mut egui::Ui, sort: SortSpec, q: &mut Vec<Cmd>) {
    menus::frame(ui, 210.0);
    let mut pick = |ui: &mut egui::Ui, label: &str, on: bool, to: SortSpec| {
        if menus::item(ui, None, label, "", true, on).clicked() {
            q.push(Cmd::SetSort(to));
            ui.close();
        }
    };
    for (key, label) in [(SortKey::Name, "Name"), (SortKey::Modified, "Date modified"), (SortKey::Kind, "Type"), (SortKey::Size, "Size")] {
        pick(ui, label, sort.key == key, SortSpec { key, ..sort });
    }
    menus::separator(ui);
    for (descending, label) in [(false, "Ascending"), (true, "Descending")] {
        pick(ui, label, sort.descending == descending, SortSpec { descending, ..sort });
    }
    menus::separator(ui);
    pick(ui, "Folders first", sort.folders_first, SortSpec { folders_first: !sort.folders_first, ..sort });
}

fn run(ui: &mut egui::Ui, q: &mut Vec<Cmd>, glyph: Glyph, a: Action, enabled: bool) {
    let tip = match a.shortcut_text() {
        s if s.is_empty() => a.label().to_string(),
        s => format!("{} ({s})", a.label()),
    };
    if icon_button(ui, glyph, &tip, enabled).clicked() {
        q.push(Cmd::Run(a));
    }
}

/// A command with a glyph, an optional label and, for menus, a small chevron.
fn labeled(ui: &mut egui::Ui, p: &Palette, glyph: Glyph, label: &str, chevron: bool, enabled: bool) -> egui::Response {
    let galley = (!label.is_empty()).then(|| ui.fonts_mut(|f| f.layout_no_wrap(label.to_string(), theme::body(13.5), p.text)));
    let text_w = galley.as_ref().map_or(0.0, |g| g.size().x + 6.0);
    let w = 10.0 + 16.0 + text_w + if chevron { 16.0 } else { 0.0 } + 8.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 32.0), if enabled { Sense::click() } else { Sense::hover() });
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp));
    let fill = if enabled && (resp.is_pointer_button_down_on() || open) {
        p.pressed
    } else if enabled && resp.hovered() {
        p.hover
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, theme::RADIUS_SM, fill);
    let color = if enabled { p.text } else { p.text3.gamma_multiply(0.7) };
    let mut x = rect.min.x + 10.0;
    paint_glyph(ui.painter(), Rect::from_min_size(pos2(x, rect.center().y - 8.0), vec2(16.0, 16.0)), glyph, color);
    x += 16.0;
    if let Some(g) = galley {
        ui.painter().galley(pos2(x + 6.0, rect.center().y - g.size().y / 2.0), g, color);
        x += text_w;
    }
    if chevron {
        paint_glyph(ui.painter(), Rect::from_min_size(pos2(x + 4.0, rect.center().y - 5.0), vec2(10.0, 10.0)), Glyph::ChevronDown, p.text2);
    }
    resp
}

fn separator(ui: &mut egui::Ui, p: &Palette) {
    let (r, _) = ui.allocate_exact_size(vec2(9.0, 32.0), Sense::hover());
    ui.painter().vline(r.center().x, (r.min.y + 8.0)..=(r.max.y - 8.0), egui::Stroke::new(1.0, p.divider));
}
