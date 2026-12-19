//! Every command of the app, in one place. Keyboard shortcuts, menus and the command palette all
//! come from this table, so a command is named and bound exactly once.

use eframe::egui::{Key, KeyboardShortcut, Modifiers};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    // Tabs and windows
    NewTab,
    CloseTab,
    ReopenTab,
    NextTab,
    PrevTab,
    NewWindow,
    Quit,
    // Navigation
    Back,
    Forward,
    Up,
    Home,
    Refresh,
    FocusAddress,
    Find,
    // View
    ToggleHidden,
    ToggleDualPane,
    SwitchPane,
    ToggleSidebar,
    TogglePreview,
    ViewDetails,
    ViewGrid,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    // Selection
    SelectAll,
    InvertSelection,
    // Files
    Open,
    OpenWith,
    OpenTerminal,
    Copy,
    Cut,
    Paste,
    CopyPath,
    Rename,
    Duplicate,
    Compress,
    ExtractHere,
    Trash,
    DeletePermanently,
    NewFolder,
    NewFile,
    CopyToOtherPane,
    MoveToOtherPane,
    Undo,
    Redo,
    Properties,
    QuickLook,
    Bookmark,
    EmptyTrash,
    Lock,
    Unlock,
    // App
    CommandPalette,
    Settings,
}

const fn sc(modifiers: Modifiers, key: Key) -> KeyboardShortcut {
    KeyboardShortcut::new(modifiers, key)
}

const NONE: Modifiers = Modifiers::NONE;
const CTRL: Modifiers = Modifiers::CTRL;
const ALT: Modifiers = Modifiers::ALT;
const SHIFT: Modifiers = Modifiers::SHIFT;
const CTRL_SHIFT: Modifiers = Modifiers { ctrl: true, shift: true, command: true, ..Modifiers::NONE };
const CTRL_ALT: Modifiers = Modifiers { ctrl: true, alt: true, command: true, ..Modifiers::NONE };

impl Action {
    pub const ALL: &'static [Action] = &[
        Action::NewTab,
        Action::CloseTab,
        Action::ReopenTab,
        Action::NextTab,
        Action::PrevTab,
        Action::NewWindow,
        Action::Quit,
        Action::Back,
        Action::Forward,
        Action::Up,
        Action::Home,
        Action::Refresh,
        Action::FocusAddress,
        Action::Find,
        Action::ToggleHidden,
        Action::ToggleDualPane,
        Action::SwitchPane,
        Action::ToggleSidebar,
        Action::TogglePreview,
        Action::ViewDetails,
        Action::ViewGrid,
        Action::ZoomIn,
        Action::ZoomOut,
        Action::ZoomReset,
        Action::SelectAll,
        Action::InvertSelection,
        Action::Open,
        Action::OpenWith,
        Action::OpenTerminal,
        Action::Copy,
        Action::Cut,
        Action::Paste,
        Action::CopyPath,
        Action::Rename,
        Action::Duplicate,
        Action::Compress,
        Action::ExtractHere,
        Action::Trash,
        Action::DeletePermanently,
        Action::NewFolder,
        Action::NewFile,
        Action::CopyToOtherPane,
        Action::MoveToOtherPane,
        Action::Undo,
        Action::Redo,
        Action::Properties,
        Action::QuickLook,
        Action::Bookmark,
        Action::EmptyTrash,
        Action::Lock,
        Action::Unlock,
        Action::CommandPalette,
        Action::Settings,
    ];

    pub fn label(self) -> &'static str {
        use Action::*;
        match self {
            NewTab => "New tab",
            CloseTab => "Close tab",
            ReopenTab => "Reopen closed tab",
            NextTab => "Next tab",
            PrevTab => "Previous tab",
            NewWindow => "New window",
            Quit => "Quit",
            Back => "Back",
            Forward => "Forward",
            Up => "Parent folder",
            Home => "Home folder",
            Refresh => "Refresh",
            FocusAddress => "Edit location",
            Find => "Filter / search",
            ToggleHidden => "Show hidden files",
            ToggleDualPane => "Dual pane",
            SwitchPane => "Switch pane",
            ToggleSidebar => "Sidebar",
            TogglePreview => "Preview pane",
            ViewDetails => "Details view",
            ViewGrid => "Grid view",
            ZoomIn => "Zoom in",
            ZoomOut => "Zoom out",
            ZoomReset => "Reset zoom",
            SelectAll => "Select all",
            InvertSelection => "Invert selection",
            Open => "Open",
            OpenWith => "Open with…",
            OpenTerminal => "Open terminal here",
            Copy => "Copy",
            Cut => "Cut",
            Paste => "Paste",
            CopyPath => "Copy path",
            Rename => "Rename…",
            Duplicate => "Duplicate",
            Compress => "Compress…",
            ExtractHere => "Extract Here",
            Trash => "Move to Trash",
            DeletePermanently => "Delete permanently…",
            NewFolder => "New folder…",
            NewFile => "New empty file…",
            CopyToOtherPane => "Copy to other pane",
            MoveToOtherPane => "Move to other pane",
            Undo => "Undo",
            Redo => "Redo",
            Properties => "Properties",
            QuickLook => "Quick look",
            Bookmark => "Bookmark this folder",
            EmptyTrash => "Empty Trash…",
            Lock => "Lock with PIN…",
            Unlock => "Unlock permanently…",
            CommandPalette => "Command palette",
            Settings => "Settings",
        }
    }

    /// The default shortcuts; the first one is shown in menus.
    pub fn shortcuts(self) -> &'static [KeyboardShortcut] {
        use Action::*;
        match self {
            NewTab => &const { [sc(CTRL, Key::T)] },
            CloseTab => &const { [sc(CTRL, Key::W)] },
            ReopenTab => &const { [sc(CTRL_SHIFT, Key::T)] },
            NextTab => &const { [sc(CTRL, Key::Tab), sc(CTRL, Key::PageDown)] },
            PrevTab => &const { [sc(CTRL_SHIFT, Key::Tab), sc(CTRL, Key::PageUp)] },
            NewWindow => &const { [sc(CTRL, Key::N)] },
            Quit => &const { [sc(CTRL, Key::Q)] },
            Back => &const { [sc(ALT, Key::ArrowLeft), sc(NONE, Key::Backspace)] },
            Forward => &const { [sc(ALT, Key::ArrowRight)] },
            Up => &const { [sc(ALT, Key::ArrowUp)] },
            Home => &const { [sc(ALT, Key::Home)] },
            Refresh => &const { [sc(NONE, Key::F5), sc(CTRL, Key::R)] },
            FocusAddress => &const { [sc(CTRL, Key::L), sc(ALT, Key::D)] },
            Find => &const { [sc(CTRL, Key::F)] },
            ToggleHidden => &const { [sc(CTRL, Key::H)] },
            ToggleDualPane => &const { [sc(CTRL_SHIFT, Key::D), sc(NONE, Key::F3)] },
            SwitchPane => &const { [sc(NONE, Key::F6)] },
            ToggleSidebar => &const { [sc(CTRL, Key::B), sc(NONE, Key::F9)] },
            TogglePreview => &const { [sc(ALT, Key::P)] },
            ViewDetails => &const { [sc(CTRL_SHIFT, Key::Num1), sc(CTRL, Key::Num1)] },
            ViewGrid => &const { [sc(CTRL_SHIFT, Key::Num2), sc(CTRL, Key::Num2)] },
            ZoomIn => &const { [sc(CTRL, Key::Equals), sc(CTRL, Key::Plus)] },
            ZoomOut => &const { [sc(CTRL, Key::Minus)] },
            ZoomReset => &const { [sc(CTRL, Key::Num0)] },
            SelectAll => &const { [sc(CTRL, Key::A)] },
            InvertSelection => &const { [sc(CTRL_SHIFT, Key::I)] },
            Open => &const { [sc(NONE, Key::Enter)] },
            OpenWith => &[],
            OpenTerminal => &const { [sc(NONE, Key::F4)] },
            Copy => &const { [sc(CTRL, Key::C)] },
            Cut => &const { [sc(CTRL, Key::X)] },
            Paste => &const { [sc(CTRL, Key::V)] },
            CopyPath => &const { [sc(CTRL_SHIFT, Key::C)] },
            Rename => &const { [sc(NONE, Key::F2)] },
            Duplicate => &const { [sc(CTRL_ALT, Key::D)] },
            Compress | ExtractHere => &[],
            Trash => &const { [sc(NONE, Key::Delete)] },
            DeletePermanently => &const { [sc(SHIFT, Key::Delete)] },
            NewFolder => &const { [sc(CTRL_SHIFT, Key::N)] },
            NewFile => &const { [sc(CTRL_ALT, Key::N)] },
            CopyToOtherPane => &const { [sc(SHIFT, Key::F5)] },
            MoveToOtherPane => &const { [sc(SHIFT, Key::F6)] },
            Undo => &const { [sc(CTRL, Key::Z)] },
            Redo => &const { [sc(CTRL, Key::Y), sc(CTRL_SHIFT, Key::Z)] },
            Properties => &const { [sc(ALT, Key::Enter)] },
            QuickLook => &const { [sc(NONE, Key::Space)] },
            Bookmark => &const { [sc(CTRL, Key::D)] },
            EmptyTrash => &[],
            Lock => &const { [sc(CTRL_SHIFT, Key::L)] },
            Unlock => &const { [sc(CTRL_SHIFT, Key::U)] },
            CommandPalette => &const { [sc(CTRL_SHIFT, Key::P), sc(NONE, Key::F1)] },
            Settings => &const { [sc(CTRL, Key::Comma)] },
        }
    }

    /// Whether the shortcut still works while a text field has the keyboard. Plain keys, and the
    /// editing shortcuts a text field uses itself (Ctrl+A/C/X/V/Z…), belong to the field.
    pub fn works_while_typing(self, shortcut: &KeyboardShortcut) -> bool {
        let m = shortcut.modifiers;
        let editing =
            matches!(self, Action::SelectAll | Action::Copy | Action::Cut | Action::Paste | Action::Undo | Action::Redo | Action::Back);
        (m.ctrl || m.alt || matches!(shortcut.logical_key, Key::F1 | Key::F5 | Key::F6)) && !editing
    }

    /// Every key-press shortcut and its action, most specific first. egui matches Shift and Alt
    /// loosely (Ctrl+Shift+N also matches Ctrl+N), so Ctrl+Shift+N must be tried, and consumed,
    /// before Ctrl+N gets a chance at it.
    pub fn shortcut_table() -> Vec<(Action, KeyboardShortcut)> {
        let mut table: Vec<(Action, KeyboardShortcut)> =
            Action::ALL.iter().filter(|a| !a.is_clipboard()).flat_map(|&a| a.shortcuts().iter().map(move |sc| (a, *sc))).collect();
        let weight = |m: Modifiers| u8::from(m.ctrl || m.command) + u8::from(m.shift) + u8::from(m.alt);
        // Stable: equally specific shortcuts keep the order of `ALL`.
        table.sort_by_key(|(_, sc)| std::cmp::Reverse(weight(sc.modifiers)));
        table
    }

    /// Clipboard actions arrive as egui's Copy/Cut/Paste events, not key presses (see `app::input`).
    pub fn is_clipboard(self) -> bool {
        matches!(self, Action::Copy | Action::Cut | Action::Paste)
    }

    pub fn shortcut_text(self) -> String {
        self.shortcuts().first().map(format_shortcut).unwrap_or_default()
    }

    /// The first shortcut's keys, one by one.
    pub fn shortcut_keys(self) -> Vec<&'static str> {
        self.shortcuts().first().map(shortcut_keys).unwrap_or_default()
    }

    /// The group the command palette lists it under.
    pub fn group(self) -> &'static str {
        use Action::*;
        match self {
            NewTab | CloseTab | ReopenTab | NextTab | PrevTab | NewWindow | Quit => "Tabs and windows",
            Back | Forward | Up | Home | Refresh | FocusAddress | Find => "Go",
            ToggleHidden | ToggleDualPane | SwitchPane | ToggleSidebar | TogglePreview | ViewDetails | ViewGrid | ZoomIn | ZoomOut
            | ZoomReset => "View",
            SelectAll | InvertSelection => "Select",
            CommandPalette | Settings => "Ferrox",
            _ => "Files",
        }
    }
}

pub fn format_shortcut(s: &KeyboardShortcut) -> String {
    shortcut_keys(s).join("+")
}

/// The keys of a shortcut, one by one ("Ctrl", "Shift", "T"), for drawing them as keycaps.
pub fn shortcut_keys(s: &KeyboardShortcut) -> Vec<&'static str> {
    let mut out = Vec::with_capacity(4);
    if s.modifiers.ctrl || s.modifiers.command {
        out.push("Ctrl");
    }
    if s.modifiers.alt {
        out.push("Alt");
    }
    if s.modifiers.shift {
        out.push("Shift");
    }
    out.push(key_name(s.logical_key));
    out
}

/// A key's name as shown: egui names the arrows with symbols most fonts lack (⏴), so they get
/// the plain arrows every interface font has.
pub fn key_name(key: Key) -> &'static str {
    match key {
        Key::ArrowLeft => "←",
        Key::ArrowRight => "→",
        Key::ArrowUp => "↑",
        Key::ArrowDown => "↓",
        k => k.symbol_or_name(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// Presses each shortcut in a headless egui context, as `app::input` reads them, and checks
    /// that exactly its own action fires: Ctrl+Shift+N is New folder, not New window.
    #[test]
    fn each_shortcut_fires_only_its_own_action() {
        use eframe::egui::{self, Event, RawInput};
        let ctx = egui::Context::default();
        let table = Action::shortcut_table();
        for &(want, sc) in &table {
            let event = Event::Key { key: sc.logical_key, physical_key: None, pressed: true, repeat: false, modifiers: sc.modifiers };
            let raw = RawInput { events: vec![event], ..Default::default() };
            let mut fired = Vec::new();
            let mut out = ctx.run_ui(raw, |ui| {
                ui.input_mut(|i| {
                    for (a, s) in &table {
                        if i.consume_shortcut(s) {
                            fired.push(*a);
                        }
                    }
                });
            });
            out.textures_delta.clear();
            assert_eq!(fired, [want], "{} fired {fired:?}", format_shortcut(&sc));
        }
    }

    #[test]
    fn every_action_listed_once_and_shortcuts_unique() {
        let mut seen = std::collections::HashSet::new();
        for a in Action::ALL {
            assert!(seen.insert(*a), "{a:?} listed twice");
        }
        let mut owners: HashMap<String, Action> = HashMap::new();
        for a in Action::ALL {
            for s in a.shortcuts() {
                if let Some(other) = owners.insert(format_shortcut(s), *a) {
                    panic!("{} is bound to both {other:?} and {a:?}", format_shortcut(s));
                }
            }
        }
    }
}
