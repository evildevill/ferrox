//! Context menus. Entries are actions, so their labels and shortcuts match the palette and keys.

use eframe::egui;
use ferrox_core::SortKey;

use super::ViewCtx;
use crate::actions::Action;
use crate::app::Cmd;
use crate::pane::Pane;

/// One menu entry for an action, with its shortcut on the right.
pub fn action(ui: &mut egui::Ui, a: Action, queue: &mut Vec<Cmd>) {
    action_enabled(ui, a, true, queue);
}

fn action_enabled(ui: &mut egui::Ui, a: Action, enabled: bool, queue: &mut Vec<Cmd>) {
    let b = egui::Button::new(a.label()).shortcut_text(a.shortcut_text());
    if ui.add_enabled(enabled, b).clicked() {
        queue.push(Cmd::Run(a));
        ui.close();
    }
}

/// The menu of the selected items.
pub fn items(ui: &mut egui::Ui, pane: &Pane, v: &mut ViewCtx) {
    ui.set_min_width(240.0);
    let sel = pane.selection();
    let q = &mut *v.queue;
    if pane.is_trash() {
        if ui.button("Restore").clicked() {
            q.push(Cmd::Restore(pane.selected_paths()));
            ui.close();
        }
        action(ui, Action::DeletePermanently, q);
        ui.separator();
        action(ui, Action::EmptyTrash, q);
        return;
    }
    let single_dir = matches!(sel.as_slice(), [e] if e.is_dir());
    action(ui, Action::Open, q);
    if single_dir {
        if ui.button("Open in new tab").clicked() {
            q.push(Cmd::OpenInNewTab(sel[0].path.clone()));
            ui.close();
        }
    } else {
        action(ui, Action::OpenWith, q);
    }
    action(ui, Action::QuickLook, q);
    ui.separator();
    action(ui, Action::Cut, q);
    action(ui, Action::Copy, q);
    if single_dir && v.has_clipboard && ui.button("Paste into folder").clicked() {
        q.push(Cmd::PasteInto(sel[0].path.clone()));
        ui.close();
    }
    action(ui, Action::CopyPath, q);
    if v.dual {
        action(ui, Action::CopyToOtherPane, q);
        action(ui, Action::MoveToOtherPane, q);
    }
    ui.separator();
    action(ui, Action::Rename, q);
    action(ui, Action::Duplicate, q);
    action(ui, Action::Trash, q);
    action(ui, Action::DeletePermanently, q);
    ui.separator();
    if sel.iter().all(|e| e.file_kind == ferrox_core::FileKind::Locked) {
        action(ui, Action::Unlock, q);
    } else {
        action(ui, Action::Lock, q);
    }
    ui.separator();
    if single_dir && ui.button("Bookmark").clicked() {
        q.push(Cmd::ToggleBookmark(sel[0].path.clone()));
        ui.close();
    }
    action(ui, Action::Properties, q);
}

/// The menu of the folder's empty space.
pub fn background(ui: &mut egui::Ui, pane: &Pane, v: &mut ViewCtx) {
    ui.set_min_width(240.0);
    let q = &mut *v.queue;
    if pane.is_trash() {
        action(ui, Action::EmptyTrash, q);
        return;
    }
    action(ui, Action::NewFolder, q);
    action(ui, Action::NewFile, q);
    action_enabled(ui, Action::Paste, v.has_clipboard, q);
    ui.separator();
    action(ui, Action::SelectAll, q);
    action(ui, Action::OpenTerminal, q);
    ui.separator();
    ui.menu_button("Sort by", |ui| {
        let sort = v.settings.sort;
        for (label, key) in [("Name", SortKey::Name), ("Size", SortKey::Size), ("Modified", SortKey::Modified), ("Kind", SortKey::Kind)] {
            if ui.radio(sort.key == key, label).clicked() {
                q.push(Cmd::SortBy(key));
                ui.close();
            }
        }
    });
    let mut hidden = v.settings.show_hidden;
    if ui.checkbox(&mut hidden, "Show hidden files").clicked() {
        q.push(Cmd::Run(Action::ToggleHidden));
        ui.close();
    }
    ui.separator();
    action(ui, Action::Bookmark, q);
    action(ui, Action::Properties, q);
}
