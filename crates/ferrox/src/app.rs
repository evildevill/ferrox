//! The application: state, the frame loop, and what every command does.
//!
//! Each frame: apply background results → handle keys → draw (the UI queues `Cmd`s) → run the
//! queued commands. Drawing never mutates app-wide state directly, which keeps borrows simple
//! and every effect in one place: `run_cmd` and `run_action`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossbeam_channel::Receiver;
use eframe::egui;
use ferrox_core::{Location, Settings, SortKey, ViewMode};
use ferrox_fs::apps::AppDb;
use ferrox_fs::desktop::DesktopLook;
use ferrox_fs::devices::Device;
use ferrox_fs::jobs::{JobSpec, TransferMode};
use ferrox_fs::places::{Mount, Space, UserFolder};
use ferrox_fs::watch::DirWatcher;

use crate::actions::Action;
use crate::jobs::{JobCenter, Origin};
use crate::pane::Pane;
use crate::ui;
use crate::ui::dialogs::Dialog;
use crate::ui::preview::Preview;
use crate::ui::storage::StoragePage;
use crate::worker::Thumbnails;

/// What the UI asks for; run after drawing.
pub enum Cmd {
    Run(Action),
    Go(Location),
    Open(Vec<PathBuf>),
    OpenInNewTab(PathBuf),
    OpenWithApp(String, Vec<PathBuf>),
    Transfer {
        sources: Vec<PathBuf>,
        dest: PathBuf,
        mode: TransferMode,
    },
    FocusPane(usize),
    ActivateTab(usize),
    CloseTabAt(usize),
    ToggleBookmark(PathBuf),
    SortBy(SortKey),
    SetSort(ferrox_core::SortSpec),
    Restore(Vec<PathBuf>),
    PasteInto(PathBuf),
    Rename {
        from: PathBuf,
        to: String,
    },
    Job(JobSpec),
    Toast(String),
    SettingsChanged,
    /// Open a locked item for a while, with this PIN.
    OpenLocked(PathBuf, ferrox_core::pin::Pin),
    /// Lock an opened item again now (by its locked file).
    LockNow(PathBuf),
    /// Show the Properties of these paths.
    Properties(Vec<PathBuf>),
    /// Answer "Show in folder" for other apps (Ferrox was made the default), or stop.
    ShowInFolderService(bool),
    /// Ask for this archive's password, then read it again.
    AskArchivePassword(PathBuf),
    /// Open a device, mounting it first if needed (in a new tab with `new_tab`).
    OpenDevice {
        device: Device,
        new_tab: bool,
    },
    /// Unmount a device; with `eject`, also make it safe to unplug.
    UnmountDevice {
        device: Device,
        eject: bool,
    },
    /// Show the Storage page for this place (home if none).
    OpenStorage(Option<PathBuf>),
    /// Ask, then move these to the Trash (or delete them for good).
    Remove {
        paths: Vec<PathBuf>,
        delete: bool,
    },
    /// Show the folder this is in, with it selected.
    Reveal(PathBuf),
}

pub struct Tab {
    pub panes: Vec<Pane>,
    pub active: usize,
    /// The Storage page, shown instead of the panes while it is open.
    pub storage: Option<StoragePage>,
}

impl Tab {
    fn new(ctx: &egui::Context, loc: Location) -> Self {
        let mut p = Pane::new(loc);
        p.refresh(ctx);
        Tab { panes: vec![p], active: 0, storage: None }
    }

    pub fn pane(&self) -> &Pane {
        &self.panes[self.active]
    }

    pub fn pane_mut(&mut self) -> &mut Pane {
        &mut self.panes[self.active]
    }
}

pub struct Clipboard {
    pub paths: Vec<PathBuf>,
    pub cut: bool,
    /// The text we put on the system clipboard, to recognise our own copy on paste.
    pub text: String,
}

/// User folders, mounts and devices with their free space, as read by a worker.
struct PlacesScan {
    user: Vec<UserFolder>,
    mounts: Vec<(Mount, Option<Space>)>,
    devices: Vec<(Device, Option<Space>)>,
}

#[derive(Default)]
pub struct Places {
    pub user: Vec<UserFolder>,
    pub mounts: Vec<(Mount, Option<Space>)>,
    /// Phones, cameras, USB drives…, mounted or not (see `ferrox_fs::devices`).
    pub devices: Vec<(Device, Option<Space>)>,
    /// Devices being mounted or unmounted, by key, with what is happening ("Opening…").
    pub busy: std::collections::HashMap<String, &'static str>,
    rx: Option<Receiver<PlacesScan>>,
    last: Option<Instant>,
    ops: Vec<Receiver<DeviceDone>>,
}

impl Places {
    /// What can be read at once, before the first scan: your folders and the fixed drives.
    /// Connected devices take the desktop's device service a moment to list (a USB drive's
    /// mount waits for them too, so it doesn't show under Drives and then move); they come
    /// with the first scan.
    fn at_start() -> Self {
        let mounts = ferrox_fs::places::mounts()
            .into_iter()
            .filter(|m| !m.removable)
            .map(|m| {
                let space = if m.network { None } else { ferrox_fs::places::space(&m.mount_point) };
                (m, space)
            })
            .collect();
        Places { user: ferrox_fs::places::user_folders(), mounts, ..Default::default() }
    }
}

/// The end of a mount or unmount run by a worker.
enum DeviceDone {
    Mounted { device: Device, new_tab: bool, result: Result<PathBuf, String> },
    Unmounted { device: Device, eject: bool, result: Result<(), String> },
}

/// Free space on a device; a phone or network share that doesn't answer within a second is
/// left without (its thread finishes on its own when it does).
fn device_space(path: &Path) -> Option<Space> {
    if !ferrox_fs::devices::is_gvfs_path(path) {
        return ferrox_fs::places::space(path);
    }
    let (tx, rx) = crossbeam_channel::bounded(1);
    let p = path.to_path_buf();
    std::thread::spawn(move || {
        let _ = tx.send(ferrox_fs::places::space(&p));
    });
    rx.recv_timeout(Duration::from_secs(1)).ok().flatten()
}

pub struct FerroxApp {
    pub settings: Settings,
    settings_path: PathBuf,
    pub tabs: Vec<Tab>,
    pub active_tab: usize,
    closed_tabs: Vec<Location>,
    pub jobs: JobCenter,
    pub thumbs: Thumbnails,
    pub apps: Option<Arc<AppDb>>,
    apps_rx: Option<Receiver<AppDb>>,
    pub places: Places,
    pub clipboard: Option<Clipboard>,
    pub dialog: Option<Dialog>,
    pub toasts: Vec<(String, Instant)>,
    pub preview: Preview,
    /// The card shown while the pointer rests on a file.
    pub peek: crate::ui::peek::Peek,
    pub updater: crate::updater::Updater,
    /// "Show in folder" for other apps.
    show_in_folder: crate::bus::ShowInFolder,
    /// Where a file taken out of an archive for Quick Look lands (it is shown, not opened).
    look_from_archive: Option<PathBuf>,
    /// The desktop's accent and dark/light preference, read once in the background.
    pub desktop: DesktopLook,
    pub opened: crate::opened::Opened,
    window_title: String,
    /// Whether we draw the window frame; fixed when the window opens.
    pub own_frame: bool,
    fonts_from_desktop: bool,
    desktop_rx: Option<Receiver<DesktopLook>>,
    watcher: Option<DirWatcher>,
    watch_rx: Receiver<PathBuf>,
    changed_dirs: HashSet<PathBuf>,
    last_change: Option<Instant>,
    /// Set by actions; the toolbar consumes them when it draws.
    pub focus_address: bool,
    pub focus_filter: bool,
    pub address_edit: Option<String>,
    /// Suggestions while the location is typed.
    pub suggest: crate::ui::address::Suggest,
    pub queue: Vec<Cmd>,
    screenshot: Option<crate::shot::Shot>,
}

impl FerroxApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        start: Vec<ferrox_fs::file_manager1::Request>,
        settings: Settings,
        show_in_folder: crate::bus::ShowInFolder,
    ) -> Self {
        let ctx = cc.egui_ctx.clone();
        let settings_path = Settings::default_path();
        ui::theme::install_fonts(&ctx, settings.desktop_font);
        ui::theme::apply(&ctx, &settings, &DesktopLook::default());

        let mut tabs = Vec::new();
        // Folders and files asked for (on the command line, or by another app) open instead of
        // the last session; the ones that don't exist are left out.
        let start: Vec<_> = start.into_iter().filter(|r| r.paths().iter().any(|p| p.exists())).collect();
        if start.is_empty() && settings.restore_session {
            for s in settings.session.iter().filter(|s| s.left.is_dir()) {
                let mut t = Tab::new(&ctx, Location::Dir(s.left.clone()));
                if let Some(r) = s.right.as_ref().filter(|r| r.is_dir()) {
                    let mut p = Pane::new(Location::Dir(r.clone()));
                    p.refresh(&ctx);
                    t.panes.push(p);
                }
                tabs.push(t);
            }
        }
        let (wtx, watch_rx) = crossbeam_channel::unbounded();
        let c = ctx.clone();
        let watcher = DirWatcher::new(wtx, move || c.request_repaint_after(Duration::from_millis(150)));
        let apps_rx = Some(crate::worker::spawn(&ctx, AppDb::load));
        let desktop_rx = Some(crate::worker::spawn(&ctx, ferrox_fs::desktop::look));
        let screenshot = crate::shot::Shot::from_env();

        let own_frame = !settings.system_titlebar;
        let fonts_from_desktop = settings.desktop_font;
        let mut updater = crate::updater::Updater::default();
        if crate::updater::Updater::due(&settings) {
            updater.check(&ctx, false);
        }
        show_in_folder.start(&ctx);
        let mut app = FerroxApp {
            show_in_folder,
            look_from_archive: None,
            updater,
            settings,
            settings_path,
            tabs,
            active_tab: 0,
            closed_tabs: Vec::new(),
            jobs: JobCenter::default(),
            thumbs: Thumbnails::new(&ctx),
            apps: None,
            apps_rx,
            places: Places::at_start(),
            clipboard: None,
            dialog: None,
            toasts: Vec::new(),
            preview: Preview::default(),
            peek: Default::default(),
            desktop: DesktopLook::default(),
            opened: Default::default(),
            window_title: String::new(),
            own_frame,
            fonts_from_desktop,
            desktop_rx,
            watcher,
            watch_rx,
            changed_dirs: HashSet::new(),
            last_change: None,
            focus_address: false,
            focus_filter: false,
            address_edit: None,
            suggest: Default::default(),
            queue: Vec::new(),
            screenshot,
        };
        for r in start {
            app.show_request(&ctx, r);
        }
        if app.tabs.is_empty() {
            app.tabs.push(Tab::new(&ctx, Location::Dir(home())));
        }
        app.active_tab = 0;
        app
    }

    /// Shows what was asked for, on the command line or by another app ("Show in folder"): each
    /// folder in a tab (the one already showing it, else a new one), with the items selected.
    fn show_request(&mut self, ctx: &egui::Context, request: ferrox_fs::file_manager1::Request) {
        use ferrox_fs::file_manager1::Request;
        /// More tabs than this from one request is a mistake, not a wish.
        const MAX_TABS: usize = 12;
        let mut groups: Vec<(PathBuf, Vec<PathBuf>)> = Vec::new();
        let mut add = |dir: PathBuf, item: Option<PathBuf>| {
            let i = groups.iter().position(|(d, _)| *d == dir).unwrap_or_else(|| {
                groups.push((dir, Vec::new()));
                groups.len() - 1
            });
            groups[i].1.extend(item);
        };
        let properties = matches!(request, Request::Properties(_));
        let paths: Vec<PathBuf> = request.paths().iter().filter(|p| p.exists()).cloned().collect();
        for p in &paths {
            match (&request, p.parent()) {
                (Request::Folders(_), _) if p.is_dir() => add(p.clone(), None),
                (_, Some(parent)) => add(parent.to_path_buf(), Some(p.clone())),
                // The root itself, as an item: it has no folder to be shown in.
                (_, None) => add(p.clone(), None),
            }
        }
        if groups.len() > MAX_TABS {
            log::warn!("Showing {MAX_TABS} of the {} folders asked for", groups.len());
            groups.truncate(MAX_TABS);
        }
        for (dir, items) in groups {
            let open = self.tabs.iter().position(|t| t.panes.iter().any(|p| p.dir() == Some(dir.as_path())));
            match open {
                Some(i) => {
                    self.active_tab = i;
                    let tab = &mut self.tabs[i];
                    tab.active = tab.panes.iter().position(|p| p.dir() == Some(dir.as_path())).unwrap_or(tab.active);
                    tab.pane_mut().show(ctx, dir, items);
                }
                None => {
                    let mut pane = Pane::new(Location::Dir(dir.clone()));
                    pane.show(ctx, dir, items);
                    let at = (self.active_tab + 1).min(self.tabs.len());
                    self.tabs.insert(at, Tab { panes: vec![pane], active: 0, storage: None });
                    self.active_tab = at;
                }
            }
        }
        if properties && !paths.is_empty() {
            self.queue.push(Cmd::Properties(paths));
        }
    }

    /// Answers other apps' "Show in folder", and brings the window forward for it.
    fn answer_other_apps(&mut self, ctx: &egui::Context) {
        let requests = self.show_in_folder.requests();
        if requests.is_empty() {
            return;
        }
        for r in requests {
            self.show_request(ctx, r);
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    pub fn tab(&self) -> &Tab {
        &self.tabs[self.active_tab]
    }

    pub fn tab_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.active_tab]
    }

    pub fn pane(&self) -> &Pane {
        self.tab().pane()
    }

    pub fn pane_mut(&mut self) -> &mut Pane {
        self.tab_mut().pane_mut()
    }

    pub fn toast(&mut self, text: impl Into<String>) {
        self.toasts.push((text.into(), Instant::now()));
    }

    fn save_settings(&mut self) {
        // Never a path inside an opened locked item: it would name what is hidden, on the disk.
        let opened = &self.opened;
        let on_disk = |p: &Path| match opened.containing(p) {
            Some((locked, _)) => locked.parent().map(Path::to_path_buf),
            None if ferrox_fs::vault::is_session_path(p) => None,
            None => Some(p.to_path_buf()),
        };
        self.settings.session = self
            .tabs
            .iter()
            .filter_map(|t| {
                // A pane inside an archive comes back in the archive's folder.
                fn place(p: &Pane) -> Option<&Path> {
                    p.dir().or_else(|| p.archive().and_then(|(f, _)| f.parent()))
                }
                let left = on_disk(place(&t.panes[0])?)?;
                let right = t.panes.get(1).and_then(place).and_then(on_disk);
                Some(ferrox_core::settings::SessionTab { left, right })
            })
            .collect();
        if let Err(e) = self.settings.save(&self.settings_path) {
            log::warn!("settings not saved: {e}");
        }
    }

    // ── background results ───────────────────────────────────────────────────────────────────

    fn pump(&mut self, ctx: &egui::Context) {
        let (sort, hidden) = (self.settings.sort, self.settings.show_hidden);
        for tab in &mut self.tabs {
            for pane in &mut tab.panes {
                pane.pump(sort, hidden);
            }
        }
        self.thumbs.pump();

        if let Some(db) = self.apps_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.apps = Some(Arc::new(db));
            self.apps_rx = None;
        }

        // Sidebar places: re-read every few seconds (USB sticks come and go).
        if let Some(look) = self.desktop_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.desktop = look;
            self.desktop_rx = None;
            ui::theme::apply(ctx, &self.settings, &self.desktop);
        }
        if let Some(rx) = &self.places.rx {
            if let Ok(scan) = rx.try_recv() {
                self.places.rx = None;
                self.places.user = scan.user;
                self.places.mounts = scan.mounts;
                let before = std::mem::replace(&mut self.places.devices, scan.devices);
                self.leave_vanished_devices(ctx, &before);
            }
        } else if self.places.last.is_none_or(|t| t.elapsed() > Duration::from_secs(4)) {
            self.places.last = Some(Instant::now());
            self.places.rx = Some(crate::worker::spawn(ctx, || {
                let devices: Vec<(Device, Option<Space>)> = ferrox_fs::devices::list()
                    .into_iter()
                    .map(|d| {
                        let space = d.path.as_deref().and_then(device_space);
                        (d, space)
                    })
                    .collect();
                let mounts = ferrox_fs::places::mounts()
                    .into_iter()
                    // A USB drive is listed with the devices, not twice.
                    .filter(|m| !devices.iter().any(|(d, _)| d.path.as_ref() == Some(&m.mount_point)))
                    .map(|m| {
                        // A hung network mount must not hold up the rest: only local ones get statvfs.
                        let space = if m.network { None } else { ferrox_fs::places::space(&m.mount_point) };
                        (m, space)
                    })
                    .collect();
                PlacesScan { user: ferrox_fs::places::user_folders(), mounts, devices }
            }));
            ctx.request_repaint_after(Duration::from_secs(4));
        }
        self.pump_devices(ctx);

        // Jobs: progress, conflicts, results.
        let finished = self.jobs.pump();
        if !finished.touched.is_empty() {
            // Something was removed (or added): the Storage pages look again.
            for t in &mut self.tabs {
                if let Some(s) = &mut t.storage {
                    s.recheck = true;
                }
            }
        }
        for m in finished.messages {
            self.toast(m);
        }
        self.changed_dirs.extend(finished.touched);
        for f in finished.open {
            if self.look_from_archive.as_ref().is_some_and(|d| f.starts_with(d)) {
                self.look_from_archive = None;
                self.dialog = Some(Dialog::quick_look(ctx, f));
                continue;
            }
            if let Err(e) = ferrox_fs::launch::open_default(&f) {
                self.toast(format!("Couldn't open {}: {e}", f.display()));
            }
        }
        if let Some(ask) = finished.passwords.into_iter().next() {
            self.dialog = Some(Dialog::archive_password(ask.archive, ask.wrong, Some(ask.retry)));
        }
        if !finished.created.is_empty() {
            let pane = self.pane_mut();
            if let Some(dir) = pane.dir().map(Path::to_path_buf) {
                let here: Vec<PathBuf> = finished.created.into_iter().filter(|p| p.parent() == Some(dir.as_path())).collect();
                if !here.is_empty() {
                    pane.selected.set(here.iter().cloned().collect());
                    pane.cursor = here.last().cloned();
                    pane.scroll_to_cursor = true;
                }
            }
        }
        if !self.changed_dirs.is_empty() && self.last_change.is_none() {
            self.last_change = Some(Instant::now());
        }
        if self.jobs.busy() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }

        // Live updates: coalesce bursts (an extract writes thousands of files) into one re-read.
        for dir in self.watch_rx.try_iter() {
            self.changed_dirs.insert(dir);
            self.last_change.get_or_insert_with(Instant::now);
        }
        if let Some(t) = self.last_change {
            if t.elapsed() >= Duration::from_millis(200) {
                let dirs = std::mem::take(&mut self.changed_dirs);
                self.last_change = None;
                for dir in &dirs {
                    self.thumbs.invalidate_dir(dir);
                }
                let trash_files = ferrox_fs::trash::Trash::home().files_dir();
                for tab in &mut self.tabs {
                    for pane in &mut tab.panes {
                        let hit = match &pane.location {
                            Location::Dir(d) => dirs.contains(d),
                            Location::Trash => dirs.contains(&trash_files),
                            // The archive changed (or went): read it again.
                            Location::Archive { file, .. } => file.parent().is_some_and(|p| dirs.contains(p)),
                        };
                        if hit {
                            pane.refresh(ctx);
                        }
                    }
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(200));
            }
        }

        // Watch exactly the folders on screen.
        if let Some(w) = &mut self.watcher {
            let mut dirs: Vec<PathBuf> = self.tabs[self.active_tab]
                .panes
                .iter()
                .filter_map(|p| match &p.location {
                    Location::Archive { file, .. } => file.parent().map(Path::to_path_buf),
                    _ => p.dir().map(Path::to_path_buf),
                })
                .collect();
            if self.tabs[self.active_tab].panes.iter().any(Pane::is_trash) {
                dirs.push(ferrox_fs::trash::Trash::home().files_dir());
            }
            w.set(dirs);
        }

        self.toasts.retain(|(_, t)| t.elapsed() < Duration::from_secs(5));
        if !self.toasts.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
    }

    // ── keyboard ─────────────────────────────────────────────────────────────────────────────

    fn input(&mut self, ctx: &egui::Context) {
        if self.dialog.is_some() || !self.jobs.conflicts.is_empty() {
            return; // dialogs own the keyboard
        }
        let typing = ctx.egui_wants_keyboard_input();
        let mut fired = Vec::new();
        ctx.input_mut(|i| {
            for (action, sc) in Action::shortcut_table() {
                if (!typing || action.works_while_typing(&sc)) && i.consume_shortcut(&sc) {
                    fired.push(action);
                }
            }
        });
        for a in fired {
            self.queue.push(Cmd::Run(a));
        }
        if self.tab().storage.is_some() {
            if !typing && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.tab_mut().storage = None;
            }
            return;
        }
        if typing || self.pane().renaming.is_some() {
            return;
        }
        // Clipboard keys arrive as events (see actions.rs), together with the clipboard's text.
        let events = ctx.input(|i| i.events.clone());
        let mut typed = String::new();
        for ev in events {
            match ev {
                egui::Event::Copy => self.queue.push(Cmd::Run(Action::Copy)),
                egui::Event::Cut => self.queue.push(Cmd::Run(Action::Cut)),
                egui::Event::Paste(text) => self.paste(Some(&text), None),
                // Typing in the folder searches: the search box takes the letters and the focus.
                egui::Event::Text(t) if !t.trim().is_empty() || !typed.is_empty() => typed.push_str(&t),
                _ => {}
            }
        }
        if !typed.is_empty() {
            let (sort, hidden) = (self.settings.sort, self.settings.show_hidden);
            self.pane_mut().type_to_search(&typed, sort, hidden);
            self.focus_filter = true;
            return;
        }
        let (grid, cols) = (self.settings.view == ViewMode::Grid, self.grid_columns(ctx));
        let step = if grid { cols as isize } else { 1 };
        let (deltas, shift) = ctx.input(|i| {
            let page = 12 * step;
            let mut keys = vec![
                (egui::Key::ArrowDown, step),
                (egui::Key::ArrowUp, -step),
                (egui::Key::PageDown, page),
                (egui::Key::PageUp, -page),
                (egui::Key::Home, isize::MIN / 2),
                (egui::Key::End, isize::MAX / 2),
            ];
            if grid {
                keys.extend([(egui::Key::ArrowRight, 1), (egui::Key::ArrowLeft, -1)]);
            }
            let deltas: Vec<isize> = keys.iter().filter(|(k, _)| !i.modifiers.alt && i.key_pressed(*k)).map(|(_, d)| *d).collect();
            (deltas, i.modifiers.shift)
        });
        for d in deltas {
            self.pane_mut().move_cursor(d, shift);
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            let pane = self.pane_mut();
            if pane.search.is_some() {
                pane.end_search(ctx);
            } else if !pane.filter_text.is_empty() {
                pane.filter_text.clear();
                let (s, h) = (self.settings.sort, self.settings.show_hidden);
                self.pane_mut().rebuild(s, h);
            } else {
                pane.selected.clear();
            }
        }
    }

    /// Columns of the grid view in the active pane (for Up/Down moving a whole row).
    fn grid_columns(&self, ctx: &egui::Context) -> usize {
        let width = ctx.memory(|m| m.data.get_temp::<f32>(egui::Id::unique(("grid-width", self.pane().id)))).unwrap_or(800.0);
        ((width / (self.settings.grid_size + 16.0)).floor() as usize).max(1)
    }

    // ── commands ─────────────────────────────────────────────────────────────────────────────

    fn run_queue(&mut self, ctx: &egui::Context) {
        let mut guard = 0;
        while !self.queue.is_empty() && guard < 8 {
            guard += 1;
            for cmd in std::mem::take(&mut self.queue) {
                self.run_cmd(ctx, cmd);
            }
        }
    }

    fn run_cmd(&mut self, ctx: &egui::Context, cmd: Cmd) {
        match cmd {
            Cmd::Run(a) => self.run_action(ctx, a),
            Cmd::Go(loc) => {
                self.address_edit = None;
                self.tab_mut().storage = None;
                self.pane_mut().navigate(ctx, loc);
            }
            Cmd::Open(paths) => self.open(ctx, paths),
            Cmd::OpenInNewTab(p) => {
                self.tabs.insert(self.active_tab + 1, Tab::new(ctx, Location::Dir(p)));
            }
            Cmd::OpenWithApp(id, files) => {
                let app = self.apps.as_ref().and_then(|db| db.all().iter().find(|a| a.id == id).cloned());
                if let Some(app) = app
                    && let Err(e) = ferrox_fs::launch::launch_app(&app, &files, &self.settings.terminal)
                {
                    self.toast(format!("Couldn't start {}: {e}", app.name));
                }
            }
            // Out of an archive (dragged, pasted, copied to the other pane): extracted.
            Cmd::Transfer { sources, dest, .. } if sources.first().is_some_and(|s| ferrox_fs::archive::split(s).is_some()) => {
                for spec in extract_jobs(&sources, &dest) {
                    self.jobs.start(ctx, spec, Origin::User);
                }
            }
            Cmd::Transfer { sources, dest, mode } => {
                let sources: Vec<PathBuf> =
                    sources.into_iter().filter(|s| mode == TransferMode::Copy || s.parent() != Some(dest.as_path())).collect();
                self.jobs.start(ctx, JobSpec::into_dir(&sources, &dest, mode), Origin::User);
            }
            Cmd::FocusPane(i) => {
                let tab = self.tab_mut();
                if i < tab.panes.len() {
                    tab.active = i;
                }
            }
            Cmd::ActivateTab(i) => {
                if i < self.tabs.len() {
                    self.active_tab = i;
                    self.address_edit = None;
                }
            }
            Cmd::CloseTabAt(i) => self.close_tab(i),
            Cmd::ToggleBookmark(p) if ferrox_fs::vault::is_session_path(&p) => {
                self.toast("What is inside a locked item can't be bookmarked: the bookmark would name it");
            }
            Cmd::ToggleBookmark(p) => {
                self.settings.toggle_bookmark(&p);
                self.save_settings();
            }
            Cmd::SortBy(key) => {
                self.settings.sort = self.settings.sort.clicked(key);
                self.resort();
                self.save_settings();
            }
            Cmd::Restore(paths) => self.jobs.start(ctx, JobSpec::Restore(paths), Origin::User),
            Cmd::PasteInto(dir) => self.paste(None, Some(dir)),
            Cmd::Rename { from, to } => {
                if to.is_empty() || from.file_name().is_some_and(|n| n.to_string_lossy() == to) {
                    return;
                }
                match ferrox_core::names::validate(&to) {
                    Ok(()) => {
                        // If the name is taken, the job asks before anything is replaced.
                        let dest = from.with_file_name(&to);
                        self.jobs.start(ctx, JobSpec::Transfer { pairs: vec![(from, dest)], mode: TransferMode::Move }, Origin::User);
                    }
                    Err(e) => self.toast(e.to_string()),
                }
            }
            // Dropped on the Trash from a phone or camera: they keep no Trash, so ask to delete.
            Cmd::Job(JobSpec::Trash(paths)) if paths.iter().any(|p| ferrox_fs::devices::is_gvfs_path(p)) => {
                self.dialog = Some(Dialog::ConfirmDelete(paths));
            }
            Cmd::Job(JobSpec::Trash(paths) | JobSpec::Delete(paths)) if paths.iter().any(|p| ferrox_fs::archive::split(p).is_some()) => {
                self.toast(READ_ONLY);
            }
            Cmd::Job(spec) => self.jobs.start(ctx, spec, Origin::User),
            Cmd::AskArchivePassword(file) => self.dialog = Some(Dialog::archive_password(file, false, None)),
            Cmd::Toast(t) => self.toast(t),
            Cmd::SetSort(sort) => {
                self.settings.sort = sort;
                self.resort();
                self.save_settings();
            }
            Cmd::SettingsChanged => {
                if self.fonts_from_desktop != self.settings.desktop_font {
                    self.fonts_from_desktop = self.settings.desktop_font;
                    ui::theme::install_fonts(ctx, self.fonts_from_desktop);
                }
                ui::theme::apply(ctx, &self.settings, &self.desktop);
                self.resort();
                self.save_settings();
            }
            Cmd::OpenLocked(locked, pin) => self.opened.open(ctx, locked, pin),
            Cmd::LockNow(locked) => self.opened.close(ctx, &locked),
            Cmd::Properties(paths) => self.dialog = Some(Dialog::properties(ctx, paths)),
            Cmd::ShowInFolderService(on) => {
                if on {
                    self.show_in_folder.take_service();
                } else {
                    self.show_in_folder.give_up();
                }
            }
            Cmd::OpenDevice { device, new_tab } => {
                if !new_tab {
                    self.tab_mut().storage = None;
                }
                self.open_device(ctx, device, new_tab)
            }
            Cmd::OpenStorage(root) => {
                let root = root.unwrap_or_else(home);
                let tab = self.tab_mut();
                if tab.storage.as_ref().is_none_or(|s| s.root != root) {
                    tab.storage = Some(StoragePage::new(root));
                }
            }
            Cmd::Remove { paths, delete } if !paths.is_empty() => {
                self.dialog = Some(if delete { Dialog::ConfirmDelete(paths) } else { Dialog::ConfirmTrash(paths) });
            }
            Cmd::Remove { .. } => {}
            Cmd::Reveal(path) => {
                self.tab_mut().storage = None;
                if let Some(dir) = path.parent().map(Path::to_path_buf) {
                    self.address_edit = None;
                    self.pane_mut().show(ctx, dir, vec![path]);
                }
            }
            Cmd::UnmountDevice { device, eject } => self.unmount_device(ctx, device, eject),
        }
    }

    /// Shows an opened locked item: a folder in this pane, a file in its app.
    fn show_opened(&mut self, ctx: &egui::Context, item: PathBuf) {
        if item.is_dir() {
            self.pane_mut().navigate(ctx, Location::Dir(item));
        } else if let Err(e) = ferrox_fs::launch::open_default(&item) {
            self.toast(format!("Couldn't open {}: {e}", item.display()));
        }
    }

    // ── devices ──────────────────────────────────────────────────────────────────────────────

    /// A device that was there and is gone (pulled out, or unmounted elsewhere): panes showing
    /// it go home.
    fn leave_vanished_devices(&mut self, ctx: &egui::Context, before: &[(Device, Option<Space>)]) {
        for (old, _) in before {
            let Some(root) = &old.path else { continue };
            let still = self.places.devices.iter().any(|(d, _)| d.path.as_ref() == Some(root));
            if still {
                continue;
            }
            if self.move_panes_off(ctx, root) {
                self.toast(format!("{} was disconnected", old.name));
            }
        }
    }

    /// The connected device `path` is on, if any.
    pub fn device_at(&self, path: &Path) -> Option<&Device> {
        self.places
            .devices
            .iter()
            .map(|(d, _)| d)
            .filter(|d| d.contains(path))
            .max_by_key(|d| d.path.as_ref().map_or(0, |p| p.as_os_str().len()))
    }

    /// A pane's title, with a device's own name for its top folder (not GVfs's `mtp:host=…`).
    pub fn pane_title(&self, pane: &Pane) -> String {
        if pane.search.is_none()
            && let Some(dir) = pane.dir()
            && let Some(d) = self.device_at(dir)
            && d.path.as_deref() == Some(dir)
        {
            return d.name.clone();
        }
        pane.title()
    }

    /// Sends every pane showing something under `root` home; whether any was.
    fn move_panes_off(&mut self, ctx: &egui::Context, root: &Path) -> bool {
        let mut moved = false;
        for tab in &mut self.tabs {
            for pane in &mut tab.panes {
                if pane.dir().is_some_and(|d| d.starts_with(root)) {
                    pane.navigate(ctx, Location::Dir(home()));
                    moved = true;
                }
            }
        }
        moved
    }

    fn open_device(&mut self, ctx: &egui::Context, device: Device, new_tab: bool) {
        if let Some(path) = &device.path {
            if new_tab {
                self.tabs.insert(self.active_tab + 1, Tab::new(ctx, Location::Dir(path.clone())));
                self.active_tab += 1;
            } else {
                self.address_edit = None;
                self.pane_mut().navigate(ctx, Location::Dir(path.clone()));
            }
            return;
        }
        if !device.can_mount {
            self.toast(format!("{} can't be opened", device.name));
            return;
        }
        if self.places.busy.contains_key(&device.key) {
            return;
        }
        self.places.busy.insert(device.key.clone(), "Opening…");
        self.places.ops.push(crate::worker::spawn(ctx, move || {
            let result = ferrox_fs::devices::mount(&device).and_then(|()| {
                // Where it went: list again and find it by its key.
                ferrox_fs::devices::list()
                    .into_iter()
                    .find(|d| d.key == device.key)
                    .and_then(|d| d.path)
                    .ok_or_else(|| "It was mounted but can't be browsed here".to_string())
            });
            DeviceDone::Mounted { device, new_tab, result }
        }));
    }

    fn unmount_device(&mut self, ctx: &egui::Context, device: Device, eject: bool) {
        if self.places.busy.contains_key(&device.key) {
            return;
        }
        if let Some(root) = &device.path {
            // Cutting a copy short would leave half a file behind.
            if self.jobs.busy_under(root) {
                self.toast(format!("{} is in use by a file operation; wait for it to finish", device.name));
                return;
            }
            self.move_panes_off(ctx, root);
            if self.clipboard.as_ref().is_some_and(|c| c.paths.iter().any(|p| p.starts_with(root))) {
                self.clipboard = None;
            }
        }
        self.places.busy.insert(device.key.clone(), if eject { "Ejecting…" } else { "Unmounting…" });
        self.places.ops.push(crate::worker::spawn(ctx, move || {
            let result = ferrox_fs::devices::unmount(&device, eject);
            DeviceDone::Unmounted { device, eject, result }
        }));
    }

    fn pump_devices(&mut self, ctx: &egui::Context) {
        let mut done = Vec::new();
        self.places.ops.retain(|rx| match rx.try_recv() {
            Ok(d) => {
                done.push(d);
                false
            }
            Err(crossbeam_channel::TryRecvError::Empty) => true,
            Err(crossbeam_channel::TryRecvError::Disconnected) => false,
        });
        for d in done {
            // Show the change at once rather than at the next refresh.
            self.places.last = None;
            match d {
                DeviceDone::Mounted { device, new_tab, result } => {
                    self.places.busy.remove(&device.key);
                    match result {
                        Ok(path) => self.open_device(ctx, Device { path: Some(path), ..device }, new_tab),
                        Err(e) => self.toast(format!("Couldn't open {}: {e}", device.name)),
                    }
                }
                DeviceDone::Unmounted { device, eject, result } => {
                    self.places.busy.remove(&device.key);
                    match result {
                        Ok(()) if eject && device.can_eject => self.toast(format!("{} can be safely removed", device.name)),
                        Ok(()) => self.toast(format!("{} was unmounted", device.name)),
                        Err(e) => self.toast(format!("Couldn't unmount {}: {e}", device.name)),
                    }
                }
            }
        }
    }

    /// Opened locked items: results, and locking again what is no longer used.
    fn pump_opened(&mut self, ctx: &egui::Context) {
        let shown: Vec<PathBuf> = self.tabs.iter().flat_map(|t| &t.panes).filter_map(|p| p.dir().map(Path::to_path_buf)).collect();
        let after = Duration::from_secs(u64::from(self.settings.relock_minutes.max(1)) * 60);
        for event in self.opened.pump(ctx, &shown, after) {
            match event {
                crate::opened::Event::Opened { locked, item } => {
                    if matches!(&self.dialog, Some(Dialog::Unlock(f)) if f.paths == [locked.clone()]) {
                        self.dialog = None;
                    }
                    self.show_opened(ctx, item);
                }
                crate::opened::Event::Failed { locked, error } => match &mut self.dialog {
                    Some(Dialog::Unlock(f)) if f.paths == [locked.clone()] => {
                        f.waiting = false;
                        f.error = Some(error);
                    }
                    _ => self.toast(format!("Couldn't open {}: {error}", locked.display())),
                },
                crate::opened::Event::Closed { locked, root, name } => {
                    // Panes inside it go back to where the locked file is.
                    let back = locked.parent().map(Path::to_path_buf).unwrap_or_else(home);
                    for tab in &mut self.tabs {
                        for pane in &mut tab.panes {
                            if pane.dir().is_some_and(|d| d.starts_with(&root)) {
                                pane.navigate(ctx, Location::Dir(back.clone()));
                            }
                        }
                    }
                    self.toast(format!("{name} is locked again"));
                }
                crate::opened::Event::Message(m) => self.toast(m),
            }
        }
    }

    fn resort(&mut self) {
        let (s, h) = (self.settings.sort, self.settings.show_hidden);
        for tab in &mut self.tabs {
            for p in &mut tab.panes {
                p.rebuild(s, h);
            }
        }
    }

    fn close_tab(&mut self, i: usize) {
        if self.tabs.len() == 1 {
            return;
        }
        let tab = self.tabs.remove(i);
        self.closed_tabs.push(tab.panes[0].location.clone());
        if self.active_tab >= self.tabs.len() || self.active_tab > i {
            self.active_tab = self.active_tab.saturating_sub(1).min(self.tabs.len() - 1);
        }
    }

    /// Opens folders here (one) or files with their default app.
    fn open(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>) {
        if self.pane().archive().is_some() {
            self.open_in_archive(ctx, paths, false);
            return;
        }
        // What we listed already knows which items are folders; only unknown paths are asked.
        let is_dir = |p: &PathBuf| self.pane().find(p).map(|e| e.is_dir()).unwrap_or_else(|| p.is_dir());
        let (dirs, files): (Vec<PathBuf>, Vec<PathBuf>) = paths.into_iter().partition(is_dir);
        // Archives open like folders.
        let browse = self.settings.open_archives;
        let (archives, files): (Vec<PathBuf>, Vec<PathBuf>) = files.into_iter().partition(|p| {
            browse && p.file_name().and_then(|n| n.to_str()).is_some_and(ferrox_fs::archive::is_archive) && !ferrox_fs::vault::is_locked(p)
        });
        for (i, a) in archives.into_iter().enumerate() {
            let loc = Location::Archive { file: a, inner: String::new() };
            if i == 0 && dirs.is_empty() {
                self.pane_mut().navigate(ctx, loc);
            } else {
                self.tabs.push(Tab::new(ctx, loc));
            }
        }
        if let [dir] = dirs.as_slice() {
            self.pane_mut().navigate(ctx, Location::Dir(dir.clone()));
        } else {
            for d in dirs {
                self.tabs.push(Tab::new(ctx, Location::Dir(d)));
            }
        }
        // A locked item opens for a while, after its PIN (or at once if it is open already).
        let (locked, files): (Vec<PathBuf>, Vec<PathBuf>) = files.into_iter().partition(|p| ferrox_fs::vault::is_locked(p));
        if let Some(l) = locked.into_iter().next() {
            match self.opened.item_of(&l) {
                Some(item) => self.show_opened(ctx, item),
                None if self.opened.is_pending(&l) => {}
                None => self.dialog = Some(Dialog::open_locked(l)),
            }
        }
        for f in files {
            if let Err(e) = ferrox_fs::launch::open_default(&f) {
                self.toast(format!("Couldn't open {}: {e}", f.display()));
            }
        }
    }

    /// Opens items listed inside an archive: a folder is browsed; files are taken out into a
    /// private folder and opened from there (or, with `look`, shown in Quick Look).
    fn open_in_archive(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>, look: bool) {
        let Some((file, inner)) = self.pane().archive().map(|(f, i)| (f.to_path_buf(), i.to_string())) else { return };
        let (dirs, files): (Vec<PathBuf>, Vec<PathBuf>) = paths.into_iter().partition(|p| self.pane().find(p).is_some_and(|e| e.is_dir()));
        if let ([d], false) = (dirs.as_slice(), look) {
            if let Some(member) = self.pane().member(d) {
                self.pane_mut().navigate(ctx, Location::Archive { file, inner: member });
            }
            return;
        }
        let members: Vec<String> = files.iter().filter_map(|p| self.pane().member(p)).collect();
        if members.is_empty() {
            return;
        }
        match ferrox_fs::archive::open_dir() {
            Ok(dest) => {
                if look {
                    self.look_from_archive = Some(dest.clone());
                }
                let selection = ferrox_fs::archive::Selection { members: Some(members), base: inner };
                let place = ferrox_fs::archive::Place::Plain;
                self.jobs.start(ctx, JobSpec::Extract { archive: file, selection, dest, place, open: true }, Origin::User);
            }
            Err(e) => self.toast(format!("Couldn't open it: {e}")),
        }
    }

    /// Extract Here: the selected archives next to themselves; inside an archive, the selected
    /// items (or the folder shown) next to the archive.
    fn extract_here(&mut self, ctx: &egui::Context, selection: Vec<PathBuf>) {
        use ferrox_fs::archive::{Place, Selection};
        if let Some((file, inner)) = self.pane().archive().map(|(f, i)| (f.to_path_buf(), i.to_string())) {
            let Some(dest) = file.parent().map(Path::to_path_buf) else { return };
            let members: Vec<String> = selection.iter().filter_map(|p| self.pane().member(p)).collect();
            let (selection, place) = match (members.is_empty(), inner.is_empty()) {
                (false, _) => (Selection { members: Some(members), base: inner }, Place::Plain),
                (true, true) => (Selection::default(), Place::Smart),
                (true, false) => {
                    let base = inner.rsplit_once('/').map_or(String::new(), |(p, _)| p.to_string());
                    (Selection { members: Some(vec![inner]), base }, Place::Plain)
                }
            };
            self.jobs.start(ctx, JobSpec::Extract { archive: file, selection, dest, place, open: false }, Origin::User);
            return;
        }
        let archives: Vec<PathBuf> =
            selection.into_iter().filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(ferrox_fs::archive::is_archive)).collect();
        if archives.is_empty() {
            self.toast("Select an archive to extract");
        }
        for a in archives {
            let Some(dest) = a.parent().map(Path::to_path_buf) else { continue };
            let spec = JobSpec::Extract { archive: a, selection: Selection::default(), dest, place: Place::Smart, open: false };
            self.jobs.start(ctx, spec, Origin::User);
        }
    }

    fn other_pane_dir(&self) -> Option<PathBuf> {
        let tab = self.tab();
        tab.panes.get(1 - tab.active.min(1)).filter(|_| tab.panes.len() == 2).and_then(|p| p.dir().map(Path::to_path_buf))
    }

    fn set_clipboard(&mut self, ctx: &egui::Context, cut: bool) {
        let paths = self.pane().selected_paths();
        if paths.is_empty() {
            return;
        }
        let text = paths.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>().join("\n");
        ctx.copy_text(text.clone());
        let n = paths.len();
        self.clipboard = Some(Clipboard { paths, cut, text });
        self.toast(format!("{} {}", ferrox_core::format::count(n, "item", "items"), if cut { "cut" } else { "copied" }));
    }

    /// Pastes our own clipboard, or paths copied as text by another program (one per line,
    /// plain or `file://`), into the folder that is open.
    fn paste(&mut self, system_text: Option<&str>, into: Option<PathBuf>) {
        let Some(dest) = into.or_else(|| self.pane().dir().map(Path::to_path_buf)) else { return };
        let ours = self.clipboard.as_ref().filter(|c| system_text.is_none_or(|t| t.trim() == c.text.trim()));
        let (sources, cut) = match ours {
            Some(c) => (c.paths.clone(), c.cut),
            None => {
                let Some(text) = system_text else { return };
                let paths: Vec<PathBuf> = text
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .map(|l| l.strip_prefix("file://").map(ferrox_core::uri::unescape_path).unwrap_or_else(|| PathBuf::from(l)))
                    .collect();
                if paths.is_empty() || !paths.iter().all(|p| p.is_absolute() && p.exists()) {
                    return; // ordinary text, not files
                }
                (paths, false)
            }
        };
        let mode = if cut { TransferMode::Move } else { TransferMode::Copy };
        self.queue.push(Cmd::Transfer { sources, dest, mode });
        if cut {
            self.clipboard = None; // a cut is pasted once
        }
    }

    fn run_action(&mut self, ctx: &egui::Context, action: Action) {
        use Action::*;
        // On the Storage page, going anywhere leaves it, and nothing acts on the hidden folder's selection.
        if let Some(page) = &mut self.tab_mut().storage {
            match action {
                Back | Up => {
                    self.tab_mut().storage = None;
                    return;
                }
                Refresh => {
                    page.rescan();
                    return;
                }
                Forward | Home | Find | FocusAddress | ToggleDualPane | SwitchPane | ViewDetails | ViewGrid => {
                    self.tab_mut().storage = None
                }
                SelectAll | InvertSelection | Open | OpenWith | OpenTerminal | Copy | Cut | Paste | CopyPath | Rename | Duplicate
                | Compress | ExtractHere | Trash | DeletePermanently | NewFolder | NewFile | CopyToOtherPane | MoveToOtherPane
                | Properties | QuickLook | Bookmark | Lock | Unlock => return,
                _ => {}
            }
        }
        let selection = self.pane().selected_paths();
        let changes = matches!(
            action,
            Cut | Paste | Rename | Duplicate | Trash | DeletePermanently | NewFolder | NewFile | Lock | Unlock | MoveToOtherPane | Compress
        );
        if changes && self.pane().archive().is_some() {
            self.toast(READ_ONLY);
            return;
        }
        // These read the items from the disk: an archive's must be taken out first.
        if matches!(action, OpenWith | Properties | OpenTerminal) && self.pane().archive().is_some() {
            self.toast("Extract it first: archives are read-only");
            return;
        }
        match action {
            Compress => {
                if let (Some(dir), false) = (self.pane().dir().map(Path::to_path_buf), selection.is_empty()) {
                    self.dialog = Some(Dialog::compress(selection, dir, &self.settings.compress_format));
                } else {
                    self.toast("Select what to compress");
                }
            }
            ExtractHere => self.extract_here(ctx, selection),
            NewTab => {
                let loc = self.pane().location.clone();
                self.tabs.insert(self.active_tab + 1, Tab::new(ctx, loc));
                self.active_tab += 1;
            }
            CloseTab => {
                if self.tabs.len() == 1 {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                } else {
                    self.close_tab(self.active_tab);
                }
            }
            ReopenTab => {
                if let Some(loc) = self.closed_tabs.pop() {
                    self.tabs.insert(self.active_tab + 1, Tab::new(ctx, loc));
                    self.active_tab += 1;
                }
            }
            NextTab => self.active_tab = (self.active_tab + 1) % self.tabs.len(),
            PrevTab => self.active_tab = (self.active_tab + self.tabs.len() - 1) % self.tabs.len(),
            NewWindow => {
                let dir = self.pane().dir().map(Path::to_path_buf).unwrap_or_else(home);
                if let Ok(exe) = std::env::current_exe()
                    && let Err(e) = std::process::Command::new(exe).arg(dir).spawn()
                {
                    self.toast(format!("Couldn't open a window: {e}"));
                }
            }
            Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Back => self.pane_mut().back(ctx),
            Forward => self.pane_mut().forward(ctx),
            Up => {
                // Up from an opened item leads to where its locked file is, not into memory.
                let dir = self.pane().dir().map(Path::to_path_buf);
                let to = dir.as_deref().and_then(|d| self.opened.containing(d)).filter(|(_, item)| dir.as_deref() == Some(*item));
                match to.and_then(|(locked, _)| locked.parent()).map(Path::to_path_buf) {
                    Some(parent) => self.pane_mut().navigate(ctx, Location::Dir(parent)),
                    None => self.pane_mut().up(ctx),
                }
            }
            Home => self.pane_mut().navigate(ctx, Location::Dir(home())),
            Refresh => {
                let pane = self.pane_mut();
                if pane.search.is_none() {
                    pane.refresh(ctx);
                }
            }
            FocusAddress => self.focus_address = true,
            Find => self.focus_filter = true,
            ToggleHidden => {
                self.settings.show_hidden = !self.settings.show_hidden;
                self.queue.push(Cmd::SettingsChanged);
            }
            ToggleDualPane => {
                let tab = self.tab_mut();
                if tab.panes.len() == 2 {
                    tab.panes.truncate(1);
                    tab.active = 0;
                } else {
                    let mut p = Pane::new(tab.pane().location.clone());
                    p.refresh(ctx);
                    tab.panes.push(p);
                    tab.active = 1;
                }
            }
            SwitchPane => {
                let tab = self.tab_mut();
                tab.active = (tab.active + 1) % tab.panes.len();
            }
            ToggleSidebar => {
                self.settings.show_sidebar = !self.settings.show_sidebar;
                self.save_settings();
            }
            TogglePreview => {
                self.settings.show_preview = !self.settings.show_preview;
                self.save_settings();
            }
            ViewDetails | ViewGrid => {
                self.settings.view = if action == ViewDetails { ViewMode::Details } else { ViewMode::Grid };
                self.save_settings();
            }
            ZoomIn | ZoomOut | ZoomReset => {
                if self.settings.view == ViewMode::Grid {
                    let g = &mut self.settings.grid_size;
                    *g = match action {
                        ZoomIn => (*g * 1.2).min(256.0),
                        ZoomOut => (*g / 1.2).max(48.0),
                        _ => 96.0,
                    };
                } else {
                    let s = &mut self.settings.ui_scale;
                    *s = match action {
                        ZoomIn => (*s + 0.1).min(2.0),
                        ZoomOut => (*s - 0.1).max(0.7),
                        _ => 1.0,
                    };
                    // Whole percents, so the Settings slider shows (and steps from) a clean value.
                    *s = (*s * 100.0).round() / 100.0;
                }
                self.queue.push(Cmd::SettingsChanged);
            }
            SelectAll => self.pane_mut().select_all(),
            InvertSelection => self.pane_mut().invert_selection(),
            Open => {
                if self.pane().is_trash() {
                    return;
                }
                self.open(ctx, selection);
            }
            Lock | Unlock => {
                if self.pane().is_trash() {
                    return;
                }
                let (locked, open): (Vec<PathBuf>, Vec<PathBuf>) = selection.into_iter().partition(|p| ferrox_fs::vault::is_locked(p));
                let here = self.pane().dir().and_then(|d| self.opened.containing(d)).map(|(l, _)| l.to_path_buf());
                match action {
                    // Nothing selected inside an opened item: lock it again now.
                    Lock if open.is_empty() && locked.is_empty() && here.is_some() => self.opened.close(ctx, &here.unwrap_or_default()),
                    Lock if !open.is_empty() => self.dialog = Some(Dialog::lock(open)),
                    Lock if !locked.is_empty() => self.toast("Already locked"),
                    Unlock if !locked.is_empty() => self.dialog = Some(Dialog::unlock(locked)),
                    Unlock if !open.is_empty() => self.toast("Nothing locked is selected"),
                    _ => {}
                }
            }
            OpenWith => {
                if let (Some(db), false) = (self.apps.clone(), selection.is_empty()) {
                    self.dialog = Some(Dialog::open_with(&db, selection));
                }
            }
            OpenTerminal => {
                let dir = self.pane().dir().map(Path::to_path_buf).unwrap_or_else(home);
                if let Err(e) = ferrox_fs::launch::open_terminal(&dir, &self.settings.terminal) {
                    self.toast(format!("Couldn't open a terminal: {e}. Set one in Settings."));
                }
            }
            Copy => self.set_clipboard(ctx, false),
            Cut => self.set_clipboard(ctx, true),
            Paste => self.paste(None, None),
            CopyPath => {
                let paths =
                    if selection.is_empty() { self.pane().dir().map(|d| vec![d.to_path_buf()]).unwrap_or_default() } else { selection };
                let text = paths.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>().join("\n");
                ctx.copy_text(text);
                self.toast("Path copied");
            }
            Rename => match selection.as_slice() {
                [] => {}
                [one] if !self.pane().is_trash() => {
                    let name = one.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    self.pane_mut().renaming = Some((one.clone(), name));
                }
                _ if !self.pane().is_trash() => self.dialog = Some(Dialog::bulk_rename(selection)),
                _ => {}
            },
            Duplicate => {
                if let Some(dir) = self.pane().dir().map(Path::to_path_buf) {
                    // Into the same folder: the engine names each copy "name (2)".
                    self.jobs.start(ctx, JobSpec::into_dir(&selection, &dir, TransferMode::Copy), Origin::User);
                }
            }
            Trash => {
                // The Trash is on the disk; inside an opened locked item, deleting is for good.
                // So are phones, cameras and network shares: they keep no Trash.
                if self.pane().is_trash()
                    || selection.iter().any(|p| ferrox_fs::vault::is_session_path(p) || ferrox_fs::devices::is_gvfs_path(p))
                {
                    if !selection.is_empty() {
                        self.dialog = Some(Dialog::ConfirmDelete(selection));
                    }
                } else if self.settings.confirm_trash && !selection.is_empty() {
                    self.dialog = Some(Dialog::ConfirmTrash(selection));
                } else {
                    self.jobs.start(ctx, JobSpec::Trash(selection), Origin::User);
                }
            }
            DeletePermanently => {
                if !selection.is_empty() {
                    self.dialog = Some(Dialog::ConfirmDelete(selection));
                }
            }
            NewFolder | NewFile => {
                if let Some(dir) = self.pane().dir() {
                    self.dialog = Some(Dialog::new_item(dir.to_path_buf(), action == NewFolder));
                }
            }
            CopyToOtherPane | MoveToOtherPane => match self.other_pane_dir() {
                Some(dest) => {
                    let mode = if action == CopyToOtherPane { TransferMode::Copy } else { TransferMode::Move };
                    self.queue.push(Cmd::Transfer { sources: selection, dest, mode });
                }
                None => self.toast("Open the dual pane first (F3)"),
            },
            Undo => match self.jobs.undo(ctx) {
                Some(m) => self.toast(m),
                None => self.toast("Nothing to undo"),
            },
            Redo => match self.jobs.redo(ctx) {
                Some(m) => self.toast(m),
                None => self.toast("Nothing to redo"),
            },
            Properties => {
                let paths =
                    if selection.is_empty() { self.pane().dir().map(|d| vec![d.to_path_buf()]).unwrap_or_default() } else { selection };
                if !paths.is_empty() {
                    self.dialog = Some(Dialog::properties(ctx, paths));
                }
            }
            QuickLook => {
                // The file whose hover card is up, if any (it becomes the selection, so the
                // arrow keys go on from there); else the cursor.
                let hovered = self.peek.showing().filter(|p| self.pane().row_of(p).is_some());
                if let Some(path) = &hovered {
                    self.pane_mut().select_only(path.clone());
                }
                if let Some(path) = hovered.or_else(|| self.pane().cursor.clone()).or_else(|| selection.first().cloned()) {
                    if self.pane().archive().is_some() {
                        // Taken out first; shown when it is (a moment for most files).
                        self.open_in_archive(ctx, vec![path], true);
                    } else {
                        self.dialog = Some(Dialog::quick_look(ctx, path));
                    }
                }
            }
            Bookmark => {
                if let Some(d) = self.pane().dir().map(Path::to_path_buf) {
                    self.queue.push(Cmd::ToggleBookmark(d));
                }
            }
            EmptyTrash => self.dialog = Some(Dialog::ConfirmEmptyTrash),
            CommandPalette => self.dialog = Some(Dialog::palette()),
            Settings => self.dialog = Some(Dialog::Settings),
        }
    }

    // ── drawing ──────────────────────────────────────────────────────────────────────────────

    fn title(&self) -> String {
        // The folder's name alone, as the window list and the task switcher show it.
        self.pane().title()
    }

    fn handle_external_drop(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        if !dropped.is_empty()
            && let Some(dest) = self.pane().dir().map(Path::to_path_buf)
        {
            self.queue.push(Cmd::Transfer { sources: dropped, dest, mode: TransferMode::Copy });
        }
    }

    fn screenshot_hook(&mut self, ctx: &egui::Context) {
        let Some(shot) = &mut self.screenshot else { return };
        let actions = shot.actions();
        shot.frame(ctx);
        self.queue.extend(actions.into_iter().map(Cmd::Run));
    }
}

impl eframe::App for FerroxApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        // Our own frame has rounded corners: what lies outside them stays see-through.
        [0.0; 4]
    }

    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        if let Some(shot) = &mut self.screenshot {
            shot.input(raw);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.pump(&ctx);
        self.pump_opened(&ctx);
        self.answer_other_apps(&ctx);
        self.input(&ctx);
        self.run_queue(&ctx);
        self.handle_external_drop(&ctx);

        ui::draw(self, ui);

        self.run_queue(&ctx);
        // Only when it changes: every viewport command asks for another frame, so sending it
        // each frame would keep the window redrawing forever.
        let title = self.title();
        if title != self.window_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.window_title = title;
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            self.save_settings();
            self.opened.close_all_now();
        }
        self.screenshot_hook(&ctx);
    }
}

/// Said when something would change an archive.
const READ_ONLY: &str = "Archives are read-only here. Drag items out, or use Extract Here.";

/// Items dragged or pasted out of archives: one extraction per archive, the items landing as
/// they are (without the folders above them in the archive).
fn extract_jobs(sources: &[PathBuf], dest: &Path) -> Vec<JobSpec> {
    use ferrox_fs::archive::{Place, Selection, split};
    let mut by_archive: Vec<(PathBuf, Vec<String>)> = Vec::new();
    for s in sources {
        let Some((archive, member)) = split(s) else { continue };
        match by_archive.iter_mut().find(|(a, _)| *a == archive) {
            Some((_, m)) => m.push(member),
            None => by_archive.push((archive, vec![member])),
        }
    }
    by_archive
        .into_iter()
        .map(|(archive, members)| {
            let base = members[0].rsplit_once('/').map_or(String::new(), |(p, _)| p.to_string());
            let selection = Selection { members: Some(members), base };
            JobSpec::Extract { archive, selection, dest: dest.to_path_buf(), place: Place::Plain, open: false }
        })
        .collect()
}

pub fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"))
}
