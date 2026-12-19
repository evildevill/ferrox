//! Menus. Entries are actions, so their labels and shortcuts match the palette and keys. Every
//! menu is drawn with [`item`] and [`separator`]: rows of one height, an icon column so the labels
//! line up, the shortcut right-aligned and dimmed, and a rounded highlight inset from the edges.

use eframe::egui::{self, Rect, Sense, Stroke, pos2, vec2};
use ferrox_core::SortKey;

use super::ViewCtx;
use super::icons::{Glyph, paint_glyph};
use super::theme::{self, Palette};
use crate::actions::Action;
use crate::app::Cmd;
use crate::pane::Pane;

const ROW_H: f32 = 30.0;

/// The icon of an action in menus, if it has one.
pub fn glyph(a: Action) -> Option<Glyph> {
    use Action::*;
    Some(match a {
        Open => Glyph::FolderOpen,
        OpenWith => Glyph::AppWindow,
        OpenTerminal => Glyph::Terminal,
        QuickLook => Glyph::Eye,
        Cut => Glyph::Cut,
        Copy => Glyph::Copy,
        Paste => Glyph::Paste,
        CopyPath => Glyph::Link,
        Rename => Glyph::Rename,
        Duplicate => Glyph::DuplicateItem,
        Compress | ExtractHere => Glyph::FileArchive,
        Trash | DeletePermanently | EmptyTrash => Glyph::Delete,
        NewFolder => Glyph::NewFolder,
        NewFile => Glyph::NewFile,
        NewTab | NewWindow => Glyph::NewTab,
        CopyToOtherPane | MoveToOtherPane => Glyph::DualPane,
        Undo => Glyph::Undo,
        Redo => Glyph::Redo,
        Properties => Glyph::Info,
        Bookmark => Glyph::Bookmark,
        Lock => Glyph::Lock,
        Unlock => Glyph::Unlock,
        ToggleHidden => Glyph::EyeOff,
        CommandPalette => Glyph::Search,
        Settings => Glyph::Settings,
        Refresh => Glyph::Refresh,
        ToggleSidebar => Glyph::Sidebar,
        TogglePreview => Glyph::PreviewPane,
        ToggleDualPane => Glyph::DualPane,
        ViewDetails => Glyph::ViewList,
        ViewGrid => Glyph::ViewGrid,
        _ => return None,
    })
}

/// One menu row: icon, label, shortcut. `on` draws a check mark in the icon column instead.
pub fn item(ui: &mut egui::Ui, icon: Option<Glyph>, label: &str, shortcut: &str, enabled: bool, on: bool) -> egui::Response {
    let p = Palette::of(ui.ctx());
    let width = ui.available_width();
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(vec2(width, ROW_H), sense);
    if enabled && (resp.hovered() || resp.has_focus()) {
        let fill = if resp.is_pointer_button_down_on() { p.pressed } else { p.hover };
        ui.painter().rect_filled(rect.shrink2(vec2(0.0, 1.0)), theme::RADIUS_SM - 1, fill);
    }
    let (ink, ink2) = if enabled { (p.text, p.text2) } else { (p.text3, p.text3) };
    let y = rect.center().y;
    let icon_rect = Rect::from_center_size(pos2(rect.min.x + 19.0, y), vec2(16.0, 16.0));
    match (on, icon) {
        (true, _) => paint_glyph(ui.painter(), icon_rect, Glyph::Check, p.accent),
        (false, Some(g)) => paint_glyph(ui.painter(), icon_rect, g, ink2),
        _ => {}
    }
    ui.painter().text(pos2(rect.min.x + 38.0, y), egui::Align2::LEFT_CENTER, label, theme::body(theme::BODY), ink);
    if !shortcut.is_empty() {
        ui.painter().text(pos2(rect.max.x - 12.0, y), egui::Align2::RIGHT_CENTER, shortcut, theme::body(theme::SMALL), p.text3);
    }
    resp
}

/// A thin line between groups, with room above and below.
pub fn separator(ui: &mut egui::Ui) {
    let p = Palette::of(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0), Sense::hover());
    ui.painter().hline(rect.min.x + 10.0..=rect.max.x - 10.0, rect.center().y, Stroke::new(1.0, p.divider));
}

/// A row that runs `cmd` and closes the menu.
pub fn command(ui: &mut egui::Ui, icon: Option<Glyph>, label: &str, cmd: Cmd, queue: &mut Vec<Cmd>) {
    if item(ui, icon, label, "", true, false).clicked() {
        queue.push(cmd);
        ui.close();
    }
}

/// One menu entry for an action, with its icon and shortcut.
pub fn action(ui: &mut egui::Ui, a: Action, queue: &mut Vec<Cmd>) {
    action_enabled(ui, a, true, queue);
}

pub fn action_enabled(ui: &mut egui::Ui, a: Action, enabled: bool, queue: &mut Vec<Cmd>) {
    if item(ui, glyph(a), a.label(), &a.shortcut_text(), enabled, false).clicked() {
        queue.push(Cmd::Run(a));
        ui.close();
    }
}

/// A menu entry that shows whether something is on.
pub fn toggle(ui: &mut egui::Ui, label: &str, on: bool, a: Action, queue: &mut Vec<Cmd>) {
    if item(ui, None, label, &a.shortcut_text(), true, on).clicked() {
        queue.push(Cmd::Run(a));
        ui.close();
    }
}

/// Menus get a little room around their rows.
pub fn frame(ui: &mut egui::Ui, width: f32) {
    ui.set_min_width(width);
    ui.set_max_width(width);
    ui.spacing_mut().item_spacing.y = 0.0;
}

/// The menu of the selected items.
pub fn items(ui: &mut egui::Ui, pane: &Pane, v: &mut ViewCtx) {
    frame(ui, 280.0);
    let sel = pane.selection();
    let q = &mut *v.queue;
    if pane.is_trash() {
        command(ui, Some(Glyph::RestoreItem), "Restore", Cmd::Restore(pane.selected_paths()), q);
        action(ui, Action::DeletePermanently, q);
        separator(ui);
        action(ui, Action::EmptyTrash, q);
        return;
    }
    let single_dir = matches!(sel.as_slice(), [e] if e.is_dir());
    if pane.archive().is_some() {
        // Read-only: open, look, take out.
        action(ui, Action::Open, q);
        action(ui, Action::QuickLook, q);
        separator(ui);
        action(ui, Action::ExtractHere, q);
        action(ui, Action::Copy, q);
        if v.dual {
            action(ui, Action::CopyToOtherPane, q);
        }
        action(ui, Action::CopyPath, q);
        return;
    }
    let archives = !sel.is_empty() && sel.iter().all(|e| !e.is_dir() && ferrox_fs::archive::is_archive(&e.name));
    action(ui, Action::Open, q);
    if single_dir {
        command(ui, Some(Glyph::NewTab), "Open in new tab", Cmd::OpenInNewTab(sel[0].path.clone()), q);
    } else {
        action(ui, Action::OpenWith, q);
    }
    action(ui, Action::QuickLook, q);
    if archives {
        action(ui, Action::ExtractHere, q);
    }
    separator(ui);
    action(ui, Action::Cut, q);
    action(ui, Action::Copy, q);
    if single_dir && v.has_clipboard {
        command(ui, Some(Glyph::Paste), "Paste into folder", Cmd::PasteInto(sel[0].path.clone()), q);
    }
    action(ui, Action::CopyPath, q);
    if v.dual {
        action(ui, Action::CopyToOtherPane, q);
        action(ui, Action::MoveToOtherPane, q);
    }
    separator(ui);
    action(ui, Action::Rename, q);
    action(ui, Action::Duplicate, q);
    action(ui, Action::Trash, q);
    action(ui, Action::DeletePermanently, q);
    separator(ui);
    action(ui, Action::Compress, q);
    if sel.iter().all(|e| e.file_kind == ferrox_core::FileKind::Locked) {
        action(ui, Action::Unlock, q);
    } else {
        action(ui, Action::Lock, q);
    }
    separator(ui);
    if single_dir {
        command(ui, Some(Glyph::Bookmark), "Bookmark", Cmd::ToggleBookmark(sel[0].path.clone()), q);
    }
    action(ui, Action::Properties, q);
}

/// The menu of the folder's empty space.
pub fn background(ui: &mut egui::Ui, pane: &Pane, v: &mut ViewCtx) {
    frame(ui, 280.0);
    let q = &mut *v.queue;
    if pane.is_trash() {
        action(ui, Action::EmptyTrash, q);
        return;
    }
    if pane.archive().is_some() {
        action(ui, Action::ExtractHere, q);
        action(ui, Action::SelectAll, q);
        return;
    }
    action(ui, Action::NewFolder, q);
    action(ui, Action::NewFile, q);
    action_enabled(ui, Action::Paste, v.has_clipboard, q);
    separator(ui);
    action(ui, Action::SelectAll, q);
    action(ui, Action::OpenTerminal, q);
    separator(ui);
    let sort = v.settings.sort;
    for (label, key) in [
        ("Sort by name", SortKey::Name),
        ("Sort by date", SortKey::Modified),
        ("Sort by type", SortKey::Kind),
        ("Sort by size", SortKey::Size),
    ] {
        if item(ui, None, label, "", true, sort.key == key).clicked() {
            q.push(Cmd::SortBy(key));
            ui.close();
        }
    }
    separator(ui);
    toggle(ui, "Show hidden files", v.settings.show_hidden, Action::ToggleHidden, q);
    separator(ui);
    action(ui, Action::Bookmark, q);
    action(ui, Action::Properties, q);
}
