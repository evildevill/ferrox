//! One folder view: where it is, what is in it, what is shown and what is selected.
//!
//! Selection is kept by path, so it survives re-listing when the folder changes on disk.
//! The pane itself never touches the disk: it asks for listings and receives them.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use crossbeam_channel::Receiver;
use eframe::egui;
use ferrox_core::filter::NameFilter;
use ferrox_core::{Entry, History, Location, SortSpec};
use ferrox_fs::search::{SearchEvent, SearchHandle};

pub struct Listing {
    pub generation: u64,
    pub result: Result<Vec<Entry>, String>,
    /// For the Trash: each item's original path.
    pub origins: HashMap<PathBuf, PathBuf>,
}

pub struct Search {
    pub query: String,
    pub running: bool,
    pub scanned: u64,
    /// Whether its first results have replaced what was shown before (the folder, or the results
    /// of the query typed before), so typing never flashes an empty view.
    fresh: bool,
    rx: Receiver<SearchEvent>,
    _handle: SearchHandle,
}

pub struct Pane {
    pub id: u64,
    pub location: Location,
    pub history: History,
    pub entries: Vec<Entry>,
    pub origins: HashMap<PathBuf, PathBuf>,
    /// Indices into `entries`, filtered and sorted: what the view shows.
    pub visible: Vec<u32>,
    pub selected: Selection,
    pub cursor: Option<PathBuf>,
    anchor: Option<PathBuf>,
    pub filter_text: String,
    pub search: Option<Search>,
    /// When the search box last changed: the search starts once typing pauses.
    pub search_due: Option<std::time::Instant>,
    pub loading: bool,
    pub error: Option<String>,
    generation: u64,
    listing: Option<Receiver<Listing>>,
    /// Ask the view to scroll the cursor into sight next frame.
    pub scroll_to_cursor: bool,
    /// After navigating "up", select the folder we came from.
    /// Items to select once the listing has them.
    reveal: Vec<PathBuf>,
    type_ahead: (String, Option<Instant>),
    /// Inline rename in progress: the item and the text being edited.
    pub renaming: Option<(PathBuf, String)>,
}

/// The selected paths, counting its changes: what is worked out from a selection (the status
/// line's count and size) is kept until it changes, not redone every frame.
#[derive(Default, Clone)]
pub struct Selection {
    set: HashSet<PathBuf>,
    rev: u64,
}

impl std::ops::Deref for Selection {
    type Target = HashSet<PathBuf>;
    fn deref(&self) -> &HashSet<PathBuf> {
        &self.set
    }
}

impl Selection {
    /// Changes with every change to the selection.
    pub fn revision(&self) -> u64 {
        self.rev
    }
    pub fn set(&mut self, set: HashSet<PathBuf>) {
        self.set = set;
        self.rev += 1;
    }
    pub fn clear(&mut self) {
        if !self.set.is_empty() {
            self.set.clear();
            self.rev += 1;
        }
    }
    pub fn insert(&mut self, path: PathBuf) -> bool {
        self.rev += 1;
        self.set.insert(path)
    }
    pub fn remove(&mut self, path: &Path) -> bool {
        self.rev += 1;
        self.set.remove(path)
    }
    pub fn retain(&mut self, keep: impl FnMut(&PathBuf) -> bool) {
        let before = self.set.len();
        self.set.retain(keep);
        if self.set.len() != before {
            self.rev += 1;
        }
    }
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

impl Pane {
    pub fn new(location: Location) -> Self {
        Pane {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            location,
            history: History::new(),
            entries: Vec::new(),
            origins: HashMap::new(),
            visible: Vec::new(),
            selected: Selection::default(),
            cursor: None,
            anchor: None,
            filter_text: String::new(),
            search: None,
            search_due: None,
            loading: false,
            error: None,
            generation: 0,
            listing: None,
            scroll_to_cursor: false,
            reveal: Vec::new(),
            type_ahead: (String::new(), None),
            renaming: None,
        }
    }

    pub fn dir(&self) -> Option<&Path> {
        self.location.dir().map(PathBuf::as_path)
    }

    pub fn is_trash(&self) -> bool {
        self.location == Location::Trash
    }

    /// The archive this pane is inside, and the folder in it.
    pub fn archive(&self) -> Option<(&Path, &str)> {
        match &self.location {
            Location::Archive { file, inner } => Some((file.as_path(), inner.as_str())),
            _ => None,
        }
    }

    /// A listed member's path inside the archive (`docs/a.txt`).
    pub fn member(&self, path: &Path) -> Option<String> {
        let (file, _) = self.archive()?;
        Some(path.strip_prefix(file).ok()?.to_string_lossy().into_owned())
    }

    /// Goes somewhere new, recording history.
    pub fn navigate(&mut self, ctx: &egui::Context, to: Location) {
        if to == self.location && self.search.is_none() {
            return;
        }
        let from = std::mem::replace(&mut self.location, to);
        self.reveal = match (&from, &self.location) {
            (Location::Dir(f), Location::Dir(t)) if f.parent() == Some(t.as_path()) => vec![f.clone()],
            _ => Vec::new(),
        };
        self.history.push(from);
        self.enter(ctx);
    }

    pub fn back(&mut self, ctx: &egui::Context) {
        if let Some(to) = self.history.back(self.location.clone()) {
            self.reveal.clear();
            self.location = to;
            self.enter(ctx);
        }
    }

    pub fn forward(&mut self, ctx: &egui::Context) {
        if let Some(to) = self.history.forward(self.location.clone()) {
            self.reveal.clear();
            self.location = to;
            self.enter(ctx);
        }
    }

    /// Opens `dir` (or reads it again, if it is open) and selects `items` once they are listed.
    pub fn show(&mut self, ctx: &egui::Context, dir: PathBuf, items: Vec<PathBuf>) {
        let to = Location::Dir(dir);
        if to != self.location || self.search.is_some() {
            self.navigate(ctx, to);
        } else {
            self.refresh(ctx);
        }
        self.reveal = items;
    }

    pub fn up(&mut self, ctx: &egui::Context) {
        if let Location::Archive { file, inner } = &self.location {
            let (file, inner) = (file.clone(), inner.clone());
            if inner.is_empty() {
                // Out of the archive, to its folder, with it selected.
                if let Some(dir) = file.parent() {
                    self.show(ctx, dir.to_path_buf(), vec![file.clone()]);
                }
            } else {
                let up = inner.rsplit_once('/').map_or(String::new(), |(p, _)| p.to_string());
                self.navigate(ctx, Location::Archive { file: file.clone(), inner: up });
                self.reveal = vec![file.join(&inner)];
            }
            return;
        }
        let parent = self.dir().and_then(Path::parent).map(Path::to_path_buf);
        if let Some(p) = parent {
            self.navigate(ctx, Location::Dir(p));
        }
    }

    fn enter(&mut self, ctx: &egui::Context) {
        self.entries.clear();
        self.visible.clear();
        self.selected.clear();
        self.cursor = None;
        self.anchor = None;
        self.filter_text.clear();
        self.search = None;
        self.search_due = None;
        self.renaming = None;
        self.refresh(ctx);
    }

    /// Re-reads the folder in the background. The old entries stay on screen until the new ones
    /// arrive, so a live update never flashes an empty view.
    pub fn refresh(&mut self, ctx: &egui::Context) {
        if self.search.is_some() {
            return;
        }
        self.generation += 1;
        let generation = self.generation;
        let location = self.location.clone();
        self.loading = true;
        self.listing = Some(crate::worker::spawn(ctx, move || read_location(&location, generation)));
    }

    /// Applies finished background work. Returns true when the entries changed.
    pub fn pump(&mut self, sort: SortSpec, show_hidden: bool) -> bool {
        let mut changed = false;
        if let Some(rx) = &self.listing
            && let Ok(l) = rx.try_recv()
        {
            self.listing = None;
            if l.generation == self.generation {
                self.loading = false;
                match l.result {
                    Ok(entries) => {
                        self.entries = entries;
                        self.origins = l.origins;
                        self.error = None;
                    }
                    Err(e) => {
                        self.entries.clear();
                        self.error = Some(e);
                    }
                }
                changed = true;
            }
        }
        if let Some(s) = &mut self.search {
            for ev in s.rx.try_iter() {
                if !s.fresh {
                    s.fresh = true;
                    self.entries.clear();
                }
                match ev {
                    SearchEvent::Found(v) => {
                        self.entries.extend(v);
                        changed = true;
                    }
                    SearchEvent::Done { scanned } => {
                        s.running = false;
                        s.scanned = scanned;
                        changed = true;
                    }
                }
            }
        }
        if changed {
            self.rebuild(sort, show_hidden);
        }
        changed
    }

    /// Recomputes `visible` and drops selected paths that are gone.
    pub fn rebuild(&mut self, sort: SortSpec, show_hidden: bool) {
        // Also over search results: while the next search is on its way, what is shown narrows
        // with every key.
        let filter = NameFilter::new(&self.filter_text);
        let mut idx: Vec<u32> = (0..self.entries.len() as u32)
            .filter(|&i| {
                let e = &self.entries[i as usize];
                (show_hidden || !e.is_hidden() || self.is_trash()) && filter.matches(&e.name)
            })
            .collect();
        sort.sort_indices(&self.entries, &mut idx);
        self.visible = idx;
        let present: HashSet<&Path> = self.visible.iter().map(|&i| self.entries[i as usize].path.as_path()).collect();
        self.selected.retain(|p| present.contains(p.as_path()));
        if self.cursor.as_ref().is_some_and(|c| !present.contains(c.as_path())) {
            self.cursor = None;
        }
        if !self.reveal.is_empty() {
            let found: Vec<PathBuf> = self.reveal.iter().filter(|r| present.contains(r.as_path())).cloned().collect();
            // Waits for the rest while the folder is still being read.
            if found.len() == self.reveal.len() || !self.loading {
                self.reveal.clear();
                let mut found = found.into_iter();
                if let Some(first) = found.next() {
                    self.select_only(first);
                    for f in found {
                        self.selected.insert(f);
                    }
                }
            }
        }
    }

    pub fn start_search(&mut self, ctx: &egui::Context, query: String, show_hidden: bool) {
        let Some(root) = self.dir().map(Path::to_path_buf) else { return };
        if query.trim().is_empty() {
            return;
        }
        let (tx, rx) = crossbeam_channel::unbounded();
        let c = ctx.clone();
        let handle = ferrox_fs::search::start(root, &query, show_hidden, tx, move || c.request_repaint());
        self.selected.clear();
        self.cursor = None;
        self.search_due = None;
        self.generation += 1; // a listing still on its way no longer applies
        self.search = Some(Search { query, running: true, scanned: 0, fresh: false, rx, _handle: handle });
    }

    pub fn end_search(&mut self, ctx: &egui::Context) {
        self.search_due = None;
        if self.search.take().is_some() {
            self.filter_text.clear();
            self.refresh(ctx);
        }
    }

    pub fn entry(&self, visible_row: usize) -> &Entry {
        &self.entries[self.visible[visible_row] as usize]
    }

    pub fn row_of(&self, path: &Path) -> Option<usize> {
        self.visible.iter().position(|&i| self.entries[i as usize].path == path)
    }

    pub fn find(&self, path: &Path) -> Option<&Entry> {
        self.entries.iter().find(|e| e.path == path)
    }

    /// Selected entries in view order (what operations act on).
    pub fn selection(&self) -> Vec<&Entry> {
        self.visible.iter().map(|&i| &self.entries[i as usize]).filter(|e| self.selected.contains(&e.path)).collect()
    }

    pub fn selected_paths(&self) -> Vec<PathBuf> {
        self.selection().into_iter().map(|e| e.path.clone()).collect()
    }

    pub fn select_only(&mut self, path: PathBuf) {
        self.selected.clear();
        self.selected.insert(path.clone());
        self.anchor = Some(path.clone());
        self.cursor = Some(path);
        self.scroll_to_cursor = true;
    }

    /// A click with the modifiers held: plain selects one, Ctrl toggles, Shift extends a range.
    pub fn click(&mut self, row: usize, ctrl: bool, shift: bool) {
        let path = self.entry(row).path.clone();
        if shift {
            let anchor_row = self.anchor.as_ref().and_then(|a| self.row_of(a)).unwrap_or(row);
            let (a, b) = if anchor_row <= row { (anchor_row, row) } else { (row, anchor_row) };
            if !ctrl {
                self.selected.clear();
            }
            for r in a..=b {
                self.selected.insert(self.entry(r).path.clone());
            }
            self.cursor = Some(path);
        } else if ctrl {
            if !self.selected.remove(&path) {
                self.selected.insert(path.clone());
            }
            self.anchor = Some(path.clone());
            self.cursor = Some(path);
        } else {
            self.select_only(path);
        }
    }

    pub fn select_all(&mut self) {
        self.selected.set(self.visible.iter().map(|&i| self.entries[i as usize].path.clone()).collect());
    }

    pub fn invert_selection(&mut self) {
        let all: HashSet<PathBuf> = self.visible.iter().map(|&i| self.entries[i as usize].path.clone()).collect();
        let inverted = all.difference(&self.selected).cloned().collect();
        self.selected.set(inverted);
    }

    /// Moves the cursor by `delta` rows (keyboard), selecting or extending with Shift.
    pub fn move_cursor(&mut self, delta: isize, shift: bool) {
        if self.visible.is_empty() {
            return;
        }
        let cur = self.cursor.as_ref().and_then(|c| self.row_of(c));
        let next = match cur {
            None => 0,
            Some(c) => (c as isize).saturating_add(delta).clamp(0, self.visible.len() as isize - 1) as usize,
        };
        if shift {
            self.click(next, false, true);
        } else {
            self.click(next, false, false);
        }
        self.scroll_to_cursor = true;
    }

    /// Typing letters jumps to the next name starting with them (letters typed within a second
    /// add up: "do" finds "Downloads").
    pub fn type_ahead(&mut self, text: &str) {
        let now = Instant::now();
        let fresh = self.type_ahead.1.is_none_or(|t| now.duration_since(t).as_millis() > 1000);
        if fresh {
            self.type_ahead.0.clear();
        }
        self.type_ahead.0.push_str(&text.to_lowercase());
        self.type_ahead.1 = Some(now);
        let prefix = self.type_ahead.0.clone();
        let start = if fresh {
            self.cursor.as_ref().and_then(|c| self.row_of(c)).map_or(0, |r| r + 1)
        } else {
            self.cursor.as_ref().and_then(|c| self.row_of(c)).unwrap_or(0)
        };
        let n = self.visible.len();
        if let Some(row) = (0..n).map(|k| (start + k) % n).find(|&r| self.entry(r).name.to_lowercase().starts_with(&prefix)) {
            self.click(row, false, false);
        }
    }

    pub fn title(&self) -> String {
        match &self.search {
            Some(s) => format!("Search: {}", s.query),
            None => self.location.title(),
        }
    }
}

fn read_location(location: &Location, generation: u64) -> Listing {
    match location {
        Location::Dir(p) => {
            Listing { generation, result: ferrox_fs::listing::list_dir(p).map_err(|e| e.to_string()), origins: HashMap::new() }
        }
        Location::Archive { file, inner } => {
            let result = ferrox_fs::archive::cached_index(file, ferrox_fs::archive::password_for(file).as_ref().map(|p| p.as_str()))
                .map_err(|e| e.to_string())
                .and_then(|index| {
                    if !index.has_dir(inner) {
                        return Err(format!("\"{inner}\" isn't in this archive"));
                    }
                    Ok(index
                        .children(inner)
                        .filter(|m| !m.is_link)
                        .map(|m| {
                            let kind = if m.is_dir { ferrox_core::EntryKind::Dir } else { ferrox_core::EntryKind::File };
                            Entry::new(m.name().to_string(), file.join(&m.path), kind, m.size, m.modified_ms, 0o644)
                        })
                        .collect())
                });
            Listing { generation, result, origins: HashMap::new() }
        }
        Location::Trash => {
            let items = ferrox_fs::trash::Trash::home().list();
            let origins = items.iter().map(|i| (i.entry.path.clone(), i.original.clone())).collect();
            Listing { generation, result: Ok(items.into_iter().map(|i| i.entry).collect()), origins }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferrox_core::EntryKind;

    fn pane_with(names: &[&str]) -> Pane {
        let mut p = Pane::new(Location::Dir("/x".into()));
        p.entries = names.iter().map(|n| Entry::new(n.to_string(), PathBuf::from("/x").join(n), EntryKind::File, 0, 0, 0)).collect();
        p.rebuild(SortSpec::default(), false);
        p
    }

    #[test]
    fn click_ctrl_shift() {
        let mut p = pane_with(&["a", "b", "c", "d"]);
        p.click(1, false, false);
        p.click(3, false, true);
        assert_eq!(p.selected.len(), 3);
        p.click(2, true, false);
        assert_eq!(p.selected.len(), 2);
        p.invert_selection();
        assert_eq!(p.selected_paths(), [PathBuf::from("/x/a"), PathBuf::from("/x/c")]);
    }

    #[test]
    fn hidden_filter_and_selection_survive_rebuild() {
        let mut p = pane_with(&["a.txt", ".hidden", "b.rs"]);
        assert_eq!(p.visible.len(), 2);
        p.select_all();
        p.filter_text = "*.rs".into();
        p.rebuild(SortSpec::default(), false);
        assert_eq!(p.visible.len(), 1);
        assert_eq!(p.selected.len(), 1, "filtered-out items are deselected");
    }

    #[test]
    fn type_ahead_cycles() {
        let mut p = pane_with(&["apple", "banana", "berry"]);
        p.type_ahead("b");
        assert_eq!(p.cursor.as_deref(), Some(Path::new("/x/banana")));
        p.type_ahead("e");
        assert_eq!(p.cursor.as_deref(), Some(Path::new("/x/berry")));
    }
}
