//! The storage analyzer: what fills a disk, what was added lately and where, and what can go.
//!
//! One scan walks a folder tree on several threads, staying on its disk and never following links.
//! Sizes are the space files take on the disk (their blocks), hard links counted once, so the
//! totals agree with `du`. Every file lands in one [`Category`], decided first by where it is (the
//! Trash, a cache, a build folder, an app's data, the system) and then by its type. Meanwhile it
//! notes what cleaning up could take: caches, build folders, the Trash, installers already used,
//! archives already extracted, big files untouched for months, and (in a second pass, by content)
//! duplicate files.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crossbeam_channel::{Receiver, Sender};
use ferrox_core::kind::FileKind;
use sha2::{Digest, Sha256};

use crate::places::Space;

pub const DAY: i64 = 86_400;
/// "Lately" is this many days.
pub const RECENT_DAYS: i64 = 7;
/// Files at least this big are compared for duplicates.
const DUP_MIN: u64 = 1 << 20;
/// Files at least this big, unused for `OLD_DAYS`, are offered for review.
const OLD_MIN: u64 = 100 << 20;
const OLD_DAYS: i64 = 180;
/// Installers in Downloads older than this have probably been installed.
const INSTALLER_DAYS: i64 = 7;
/// At most this much is read to tell duplicates apart.
const HASH_BUDGET: u64 = 24 << 30;

// ── categories ───────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Category {
    Images,
    Videos,
    Music,
    Documents,
    Archives,
    Installers,
    DiskImages,
    Code,
    AppData,
    Caches,
    Build,
    Trash,
    System,
    Other,
}

impl Category {
    pub const ALL: [Category; 14] = [
        Category::Images,
        Category::Videos,
        Category::Music,
        Category::Documents,
        Category::Archives,
        Category::Installers,
        Category::DiskImages,
        Category::Code,
        Category::AppData,
        Category::Caches,
        Category::Build,
        Category::Trash,
        Category::System,
        Category::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Category::Images => "Images",
            Category::Videos => "Videos",
            Category::Music => "Music & audio",
            Category::Documents => "Documents",
            Category::Archives => "Archives",
            Category::Installers => "Apps & games",
            Category::DiskImages => "Disk images",
            Category::Code => "Code & projects",
            Category::AppData => "App data",
            Category::Caches => "Caches",
            Category::Build => "Build files",
            Category::Trash => "Trash",
            Category::System => "System",
            Category::Other => "Other files",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Category::Images => "Photos, pictures and artwork",
            Category::Videos => "Films, clips and recordings",
            Category::Music => "Songs, recordings and sounds",
            Category::Documents => "PDFs, office files, e-books and text",
            Category::Archives => "Zip, tar, 7z, RAR and other packed files",
            Category::Installers => "Games, programs, AppImages and packages",
            Category::DiskImages => "ISO files and virtual machine disks",
            Category::Code => "Source code and Git history",
            Category::AppData => "Settings and data that apps keep in hidden folders",
            Category::Caches => "Copies apps keep to be faster; they are made again when needed",
            Category::Build => "node_modules, target and other folders a build makes again",
            Category::Trash => "Deleted files, until the Trash is emptied",
            Category::System => "The operating system and installed software",
            Category::Other => "Everything else",
        }
    }

    pub fn index(self) -> usize {
        self as usize
    }

    /// The category of a file named `name` among the user's own files.
    pub fn of_name(name: &str) -> Category {
        let lower = name.to_ascii_lowercase();
        let ext = lower.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
        match ext {
            "deb" | "rpm" | "apk" | "aab" | "xapk" | "snap" | "flatpak" | "pkg" => return Category::Installers,
            "desktop" => return Category::Other,
            _ => {}
        }
        match FileKind::from_name(name) {
            FileKind::Image => Category::Images,
            FileKind::Video => Category::Videos,
            FileKind::Audio => Category::Music,
            FileKind::Document | FileKind::Spreadsheet | FileKind::Presentation | FileKind::Pdf | FileKind::Text => Category::Documents,
            FileKind::Archive => Category::Archives,
            FileKind::Executable => Category::Installers,
            FileKind::DiskImage => Category::DiskImages,
            FileKind::Code => Category::Code,
            _ => Category::Other,
        }
    }
}

/// What a folder is, which decides the category of everything in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    /// The user's own files.
    User,
    /// A hidden folder in the user's files: app data.
    Hidden,
    /// A Git repository's history.
    Repo,
    Cache,
    Build,
    Trash,
    /// Outside the home folder, when a whole disk is scanned.
    System,
    /// A program or game's own folder (it holds .exe, .dll or game data packs).
    Program,
}

impl Place {
    fn category(self, name: &str) -> Category {
        match self {
            Place::User => Category::of_name(name),
            Place::Hidden => Category::AppData,
            Place::Repo => Category::Code,
            Place::Cache => Category::Caches,
            Place::Build => Category::Build,
            Place::Trash => Category::Trash,
            Place::System => Category::System,
            Place::Program => Category::Installers,
        }
    }
}

/// Why a folder is worth noting for cleaning up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark {
    None,
    /// A folder of caches (`~/.cache`): each thing in it is offered.
    CacheList,
    /// One cache, offered whole.
    CacheItem,
    /// One build folder, offered whole.
    BuildItem,
    /// The Trash.
    Trash,
}

/// Folders apps use only as caches, offered whole.
const CACHE_NAMES: [&str; 9] =
    ["Cache", "cache", "Code Cache", "GPUCache", "CachedData", "ShaderCache", "GrShaderCache", "DawnCache", "DawnWebGPUCache"];
/// Folders a build or a package manager makes again.
const BUILD_NAMES: [&str; 13] = [
    "node_modules",
    "__pycache__",
    ".pytest_cache",
    ".mypy_cache",
    ".ruff_cache",
    ".next",
    ".nuxt",
    ".svelte-kit",
    ".parcel-cache",
    ".turbo",
    ".angular",
    ".gradle",
    ".dart_tool",
];

// ── the result ───────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileItem {
    pub path: PathBuf,
    /// Space on the disk.
    pub bytes: u64,
    /// When it was added or last changed (seconds since 1970).
    pub changed: i64,
    pub category: Category,
}

#[derive(Debug, Clone, Default)]
pub struct CategoryStat {
    pub bytes: u64,
    pub files: u64,
    pub recent_bytes: u64,
    pub recent_files: u64,
    /// Its biggest files, biggest first.
    pub largest: Vec<FileItem>,
}

/// What was added or changed in the last [`RECENT_DAYS`] days.
#[derive(Debug, Clone, Default)]
pub struct Recent {
    pub bytes: u64,
    pub files: u64,
    /// The biggest of those files.
    pub largest: Vec<FileItem>,
    /// Where it went: folders holding most of it, the most first.
    pub hotspots: Vec<(PathBuf, u64)>,
}

/// A folder in the scanned tree.
#[derive(Debug, Clone)]
pub struct Node {
    pub parent: u32,
    pub name: OsString,
    /// Everything under it.
    pub bytes: u64,
    pub files: u64,
    pub recent: u64,
    place: Place,
    mark: Mark,
    /// The newest change in it (seconds since 1970).
    pub newest: i64,
}

/// The folder tree with sizes, children biggest first.
#[derive(Debug, Clone, Default)]
pub struct Tree {
    nodes: Vec<Node>,
    start: Vec<u32>,
    kids: Vec<u32>,
}

impl Tree {
    pub const ROOT: u32 = 0;

    pub fn node(&self, i: u32) -> &Node {
        &self.nodes[i as usize]
    }

    pub fn children(&self, i: u32) -> &[u32] {
        let i = i as usize;
        &self.kids[self.start[i] as usize..self.start[i + 1] as usize]
    }

    pub fn path(&self, mut i: u32) -> PathBuf {
        let mut parts = Vec::new();
        loop {
            let n = &self.nodes[i as usize];
            parts.push(n.name.as_os_str());
            if i == Self::ROOT {
                break;
            }
            i = n.parent;
        }
        parts.iter().rev().collect()
    }

    /// The node of `path`, if it was scanned.
    pub fn find(&self, path: &Path) -> Option<u32> {
        let rest = path.strip_prefix(self.path(Self::ROOT)).ok()?;
        let mut i = Self::ROOT;
        for part in rest.components() {
            i = *self.children(i).iter().find(|&&k| self.nodes[k as usize].name == part.as_os_str())?;
        }
        Some(i)
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }
}

/// A kind of cleaning up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CleanKind {
    Trash,
    Caches,
    Build,
    Installers,
    Extracted,
    Duplicates,
    OldLarge,
}

/// How a suggestion's items go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removal {
    /// Empty the Trash.
    EmptyTrash,
    /// Deleted for good: made again when needed, so the Trash would only keep the space taken.
    Delete,
    /// To the Trash (or deleted, if the user chooses).
    Trash,
}

impl CleanKind {
    pub fn title(self) -> &'static str {
        match self {
            CleanKind::Trash => "Empty the Trash",
            CleanKind::Caches => "App caches",
            CleanKind::Build => "Build and dependency folders",
            CleanKind::Installers => "Installers in Downloads",
            CleanKind::Extracted => "Archives you already extracted",
            CleanKind::Duplicates => "Duplicate files",
            CleanKind::OldLarge => "Large files you haven't used in months",
        }
    }

    pub fn why(self) -> &'static str {
        match self {
            CleanKind::Trash => "Files you deleted still take their space until the Trash is emptied.",
            CleanKind::Caches => "Apps make these again when they need them. Close an app before clearing its cache.",
            CleanKind::Build => "node_modules, target, __pycache__ and the like. The next build or install makes them again.",
            CleanKind::Installers => "Packages and AppImages downloaded more than a week ago. Once installed, they aren't needed.",
            CleanKind::Extracted => "Each has a folder of the same name beside it, so its contents are already there.",
            CleanKind::Duplicates => "Files with exactly the same contents. One copy of each is kept unticked.",
            CleanKind::OldLarge => "Over 100 MB and not opened or changed for six months. Nothing is ticked: you decide.",
        }
    }

    pub fn removal(self) -> Removal {
        match self {
            CleanKind::Trash => Removal::EmptyTrash,
            CleanKind::Caches | CleanKind::Build => Removal::Delete,
            _ => Removal::Trash,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanItem {
    pub path: PathBuf,
    pub bytes: u64,
    /// A short explanation ("Copy of Photos/a.jpg", "Not used for 8 months").
    pub note: String,
    /// Ticked to start with.
    pub pick: bool,
    /// Duplicates of one another share a group.
    pub group: u32,
    pub category: Category,
}

#[derive(Debug, Clone)]
pub struct Suggestion {
    pub kind: CleanKind,
    pub items: Vec<CleanItem>,
}

impl Suggestion {
    pub fn bytes(&self) -> u64 {
        self.items.iter().map(|i| i.bytes).sum()
    }

    /// What the ticked-at-first items free.
    pub fn picked_bytes(&self) -> u64 {
        self.items.iter().filter(|i| i.pick).map(|i| i.bytes).sum()
    }
}

#[derive(Debug, Clone)]
pub struct Report {
    pub root: PathBuf,
    /// The disk's size and free space.
    pub space: Option<Space>,
    pub bytes: u64,
    pub files: u64,
    pub dirs: u64,
    /// Folders that couldn't be read (another user's, the system's).
    pub unreadable: u64,
    pub took: Duration,
    pub now: i64,
    pub categories: Vec<CategoryStat>,
    pub recent: Recent,
    /// The biggest files anywhere, biggest first.
    pub largest: Vec<FileItem>,
    pub tree: Tree,
    pub cleanup: Vec<Suggestion>,
}

impl Report {
    pub fn category(&self, c: Category) -> &CategoryStat {
        &self.categories[c.index()]
    }

    /// Forgets files that are gone (cleaned up): they leave the totals, lists and suggestions.
    /// Returns the space they took.
    pub fn forget(&mut self, gone: &dyn Fn(&Path) -> bool) -> u64 {
        let mut freed = 0;
        let mut seen = HashSet::new();
        for s in &mut self.cleanup {
            s.items.retain(|it| {
                if !gone(&it.path) {
                    return true;
                }
                if seen.insert(it.path.clone()) {
                    freed += it.bytes;
                    let c = &mut self.categories[it.category.index()];
                    c.bytes = c.bytes.saturating_sub(it.bytes);
                    self.bytes = self.bytes.saturating_sub(it.bytes);
                }
                false
            });
            // A duplicate alone in its group is no longer a duplicate.
            if s.kind == CleanKind::Duplicates {
                let mut count: HashMap<u32, usize> = HashMap::new();
                for it in &s.items {
                    *count.entry(it.group).or_default() += 1;
                }
                s.items.retain(|it| count[&it.group] > 1);
            }
        }
        self.cleanup.retain(|s| !s.items.is_empty());
        let keep = |v: &mut Vec<FileItem>| v.retain(|f| !gone(&f.path));
        keep(&mut self.largest);
        keep(&mut self.recent.largest);
        for c in &mut self.categories {
            keep(&mut c.largest);
        }
        freed
    }
}

// ── scanning ─────────────────────────────────────────────────────────────────────────────────

/// Where things are, for telling what they are.
#[derive(Debug, Clone)]
pub struct Options {
    pub root: PathBuf,
    pub home: Option<PathBuf>,
    pub downloads: Option<PathBuf>,
    /// The home Trash (`~/.local/share/Trash`).
    pub trash: Option<PathBuf>,
    /// Folders that hold only caches (`~/.cache`).
    pub cache_lists: Vec<PathBuf>,
    /// Single caches elsewhere (`~/.npm/_cacache`…).
    pub cache_items: Vec<PathBuf>,
    /// Now, in seconds since 1970.
    pub now: i64,
    pub threads: usize,
}

impl Options {
    /// For scanning `root` as the user who runs Ferrox.
    pub fn for_root(root: PathBuf) -> Self {
        let home = dirs::home_dir();
        let mut cache_lists = Vec::new();
        cache_lists.extend(dirs::cache_dir());
        let mut cache_items = Vec::new();
        if let Some(h) = &home {
            for rel in [
                ".npm/_cacache",
                ".cargo/registry/cache",
                ".cargo/registry/src",
                ".cargo/git/checkouts",
                ".gradle/caches",
                ".m2/repository",
                ".nuget/packages",
            ] {
                cache_items.push(h.join(rel));
            }
        }
        Options {
            root,
            downloads: dirs::download_dir().filter(|d| Some(d) != home.as_ref()),
            trash: dirs::data_local_dir().map(|d| d.join("Trash")),
            home,
            cache_lists,
            cache_items,
            now: now(),
            threads: std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(2, 12),
        }
    }

    fn root_place(&self) -> Place {
        let r = &self.root;
        if self.trash.as_ref().is_some_and(|t| r.starts_with(t)) {
            Place::Trash
        } else if self.cache_lists.iter().chain(&self.cache_items).any(|c| r.starts_with(c)) {
            Place::Cache
        } else if self.home.as_ref().is_some_and(|h| r.starts_with(h)) {
            // A hidden folder on the way down from home is app data.
            let rel = self.home.as_ref().and_then(|h| r.strip_prefix(h).ok());
            if rel.is_some_and(|rel| rel.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.'))) {
                Place::Hidden
            } else {
                Place::User
            }
        } else if r == Path::new("/") || ["/usr", "/var", "/opt", "/boot", "/etc", "/srv", "/snap"].iter().any(|s| r.starts_with(s)) {
            Place::System
        } else {
            Place::User
        }
    }

    /// What the folder `name` (at `path`) in a folder of kind `parent` is.
    fn child(&self, parent: Place, name: &str, path: &Path) -> (Place, Mark) {
        if matches!(parent, Place::Trash | Place::Cache | Place::Build | Place::Program) {
            return (parent, Mark::None);
        }
        if self.trash.as_deref() == Some(path) || (name.starts_with(".Trash-") || name == ".Trash") && parent != Place::Hidden {
            return (Place::Trash, Mark::Trash);
        }
        if self.home.as_deref() == Some(path) {
            return (Place::User, Mark::None);
        }
        if parent == Place::System {
            let cache = ["/var/cache", "/var/tmp", "/tmp"].iter().any(|c| path == Path::new(c));
            return (if cache { Place::Cache } else { Place::System }, Mark::None);
        }
        if self.cache_lists.iter().any(|c| c == path) {
            return (Place::Cache, Mark::CacheList);
        }
        if self.cache_items.iter().any(|c| c == path) {
            return (Place::Cache, Mark::CacheItem);
        }
        if parent == Place::Hidden && CACHE_NAMES.contains(&name) {
            return (Place::Cache, Mark::CacheItem);
        }
        if matches!(parent, Place::User | Place::Repo) && BUILD_NAMES.contains(&name) {
            return (Place::Build, Mark::BuildItem);
        }
        if name == ".git" {
            return (Place::Repo, Mark::None);
        }
        // Snap keeps each app's data in ~/snap.
        if parent == Place::User && (name.starts_with('.') || self.home.as_ref().is_some_and(|h| path == h.join("snap"))) {
            return (Place::Hidden, Mark::None);
        }
        (parent, Mark::None)
    }
}

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// What a scan is doing, read by the UI while it runs.
#[derive(Debug, Default)]
pub struct Progress {
    pub files: AtomicU64,
    pub bytes: AtomicU64,
    /// 0 counting, 1 comparing duplicates, 2 done.
    pub phase: AtomicU8,
    pub hashed: AtomicU64,
    pub to_hash: AtomicU64,
    pub cancel: AtomicBool,
}

pub const PHASE_COUNTING: u8 = 0;
pub const PHASE_DUPLICATES: u8 = 1;
pub const PHASE_DONE: u8 = 2;

/// Starts a scan on its own threads. The receiver gets the report (or `None` if cancelled).
pub fn start(opts: Options) -> (Arc<Progress>, Receiver<Option<Report>>) {
    let progress = Arc::new(Progress::default());
    let (tx, rx) = crossbeam_channel::bounded(2);
    let p = progress.clone();
    std::thread::Builder::new()
        .name("ferrox-storage".into())
        .spawn(move || {
            // Once counted, the report is shown; duplicates follow when they are compared.
            let report = scan_with(&opts, &p, &mut |counted| {
                let _ = tx.send(Some(counted.clone()));
            });
            p.phase.store(PHASE_DONE, Relaxed);
            let _ = tx.send(report);
        })
        .expect("spawn storage scan");
    (progress, rx)
}

/// A folder waiting to be read.
struct Job {
    node: u32,
    path: PathBuf,
    place: Place,
    downloads: bool,
}

/// The biggest `cap` items seen.
struct Top {
    cap: usize,
    heap: BinaryHeap<Reverse<(u64, i64, PathBuf, Category)>>,
}

impl Top {
    fn new(cap: usize) -> Self {
        Top { cap, heap: BinaryHeap::new() }
    }

    fn would_take(&self, bytes: u64) -> bool {
        self.heap.len() < self.cap || self.heap.peek().is_some_and(|Reverse(t)| bytes > t.0)
    }

    fn push(&mut self, f: FileItem) {
        if self.would_take(f.bytes) {
            self.heap.push(Reverse((f.bytes, f.changed, f.path, f.category)));
            if self.heap.len() > self.cap {
                self.heap.pop();
            }
        }
    }

    fn merge(&mut self, other: Top) {
        for Reverse((bytes, changed, path, category)) in other.heap {
            self.push(FileItem { path, bytes, changed, category });
        }
    }

    fn into_sorted(self) -> Vec<FileItem> {
        let mut v: Vec<FileItem> =
            self.heap.into_iter().map(|Reverse((bytes, changed, path, category))| FileItem { path, bytes, changed, category }).collect();
        v.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.path.cmp(&b.path)));
        v
    }
}

/// What one thread learned.
struct Local {
    stats: Vec<(u64, u64, u64, u64)>,
    by_category: Vec<Top>,
    largest: Top,
    recent: Top,
    old: Top,
    installers: Vec<FileItem>,
    extracted: Vec<(FileItem, String)>,
    dup: Vec<(u64, PathBuf, i64, Category)>,
    unreadable: u64,
}

impl Local {
    fn new() -> Self {
        Local {
            stats: vec![(0, 0, 0, 0); Category::ALL.len()],
            by_category: Category::ALL.iter().map(|_| Top::new(60)).collect(),
            largest: Top::new(200),
            recent: Top::new(100),
            old: Top::new(200),
            installers: Vec::new(),
            extracted: Vec::new(),
            dup: Vec::new(),
            unreadable: 0,
        }
    }

    fn merge(&mut self, o: Local) {
        for (a, b) in self.stats.iter_mut().zip(o.stats) {
            a.0 += b.0;
            a.1 += b.1;
            a.2 += b.2;
            a.3 += b.3;
        }
        for (a, b) in self.by_category.iter_mut().zip(o.by_category) {
            a.merge(b);
        }
        self.largest.merge(o.largest);
        self.recent.merge(o.recent);
        self.old.merge(o.old);
        self.installers.extend(o.installers);
        self.extracted.extend(o.extracted);
        self.dup.extend(o.dup);
        self.unreadable += o.unreadable;
    }
}

struct Shared<'a> {
    opts: &'a Options,
    progress: &'a Progress,
    dev: u64,
    nodes: Mutex<Vec<Node>>,
    /// Hard-linked files already counted, by device and inode.
    links: Mutex<HashSet<(u64, u64)>>,
    tx: Sender<Job>,
    pending: AtomicUsize,
}

/// Scans `opts.root` (blocking). `None` if cancelled or the root can't be read.
pub fn scan(opts: &Options, progress: &Progress) -> Option<Report> {
    scan_with(opts, progress, &mut |_| {})
}

/// [`scan`], handing over the report once counted, before duplicates are compared.
pub fn scan_with(opts: &Options, progress: &Progress, counted: &mut dyn FnMut(&Report)) -> Option<Report> {
    let started = Instant::now();
    let meta = std::fs::metadata(&opts.root).ok()?;
    let place = opts.root_place();
    let root = Node {
        parent: 0,
        name: opts.root.clone().into_os_string(),
        bytes: 0,
        files: 0,
        recent: 0,
        place,
        mark: if place == Place::Trash { Mark::Trash } else { Mark::None },
        newest: 0,
    };
    let (tx, rx) = crossbeam_channel::unbounded();
    let shared = Shared {
        opts,
        progress,
        dev: meta.dev(),
        nodes: Mutex::new(vec![root]),
        links: Mutex::new(HashSet::new()),
        tx,
        pending: AtomicUsize::new(1),
    };
    let downloads = opts.downloads.as_ref().is_some_and(|d| opts.root.starts_with(d));
    shared.tx.send(Job { node: 0, path: opts.root.clone(), place, downloads }).ok()?;

    let mut local = Local::new();
    std::thread::scope(|s| {
        let handles: Vec<_> = (0..opts.threads.max(1))
            .map(|_| {
                let rx = rx.clone();
                let shared = &shared;
                s.spawn(move || {
                    let mut l = Local::new();
                    loop {
                        if shared.progress.cancel.load(Relaxed) {
                            break;
                        }
                        match rx.recv_timeout(Duration::from_millis(5)) {
                            Ok(job) => {
                                read_dir(shared, job, &mut l);
                                shared.pending.fetch_sub(1, Relaxed);
                            }
                            Err(_) if shared.pending.load(Relaxed) == 0 => break,
                            Err(_) => {}
                        }
                    }
                    l
                })
            })
            .collect();
        for h in handles {
            if let Ok(l) = h.join() {
                local.merge(l);
            }
        }
    });
    if progress.cancel.load(Relaxed) {
        return None;
    }
    let nodes = shared.nodes.into_inner().unwrap_or_else(|e| e.into_inner());
    let tree = build_tree(nodes);
    let dup = std::mem::take(&mut local.dup);
    let mut report = finish(opts, tree, local, started);
    counted(&report);
    // Duplicates, by content.
    progress.phase.store(PHASE_DUPLICATES, Relaxed);
    let groups = duplicates(dup, progress, opts.threads);
    if progress.cancel.load(Relaxed) {
        return None;
    }
    add_duplicates(&mut report, groups);
    report.took = started.elapsed();
    Some(report)
}

/// Reads one folder: counts its files and queues its folders.
fn read_dir(shared: &Shared, job: Job, l: &mut Local) {
    let opts = shared.opts;
    let Ok(rd) = std::fs::read_dir(&job.path) else {
        l.unreadable += 1;
        return;
    };
    let mut entries: Vec<(OsString, std::fs::Metadata)> = Vec::new();
    for e in rd.flatten() {
        // A DirEntry's metadata doesn't follow links: a link is counted as itself, never its target.
        if let Ok(m) = e.metadata() {
            entries.push((e.file_name(), m));
        }
    }

    // A folder marked as a cache (CACHEDIR.TAG, as cargo's target has) or a Python virtualenv is
    // made again by its tools.
    let mut place = job.place;
    let mut mark = None;
    if matches!(place, Place::User | Place::Hidden | Place::Repo) && job.node != 0 {
        let has = |n: &str| entries.iter().any(|(name, m)| name == n && m.is_file());
        if has("CACHEDIR.TAG") || has("pyvenv.cfg") {
            (place, mark) = if place == Place::Hidden && !has("pyvenv.cfg") {
                (Place::Cache, Some(Mark::CacheItem))
            } else {
                (Place::Build, Some(Mark::BuildItem))
            };
        }
    }

    // A program's or game's folder: everything in it belongs to the program.
    if place == Place::User && job.node != 0 && entries.iter().any(|(n, m)| m.is_file() && is_program_part(&n.to_string_lossy())) {
        place = Place::Program;
    }

    let now = opts.now;
    let recent_since = now - RECENT_DAYS * DAY;
    let dirs_here: HashSet<&OsStr> = entries.iter().filter(|(_, m)| m.is_dir()).map(|(n, _)| n.as_os_str()).collect();
    let (mut own, mut files, mut recent, mut newest) = (0u64, 0u64, 0u64, 0i64);
    let mut subdirs = Vec::new();

    for (name, m) in &entries {
        if m.is_dir() {
            if m.dev() == shared.dev {
                subdirs.push(name.clone());
            }
            continue;
        }
        if m.nlink() > 1 && !m.is_symlink() {
            let mut links = shared.links.lock().unwrap_or_else(|e| e.into_inner());
            if !links.insert((m.dev(), m.ino())) {
                continue;
            }
        }
        let bytes = m.blocks() * 512;
        let name_str = name.to_string_lossy();
        let category = if m.is_file() { place.category(&name_str) } else { place.category("") };
        let category = if m.is_file() || place != Place::User { category } else { Category::Other };
        // When it arrived or last changed: a copied old file is new to this disk.
        let born = m.created().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
        let changed = m.mtime().max(born).min(now);
        let is_recent = changed >= recent_since;

        own += bytes;
        files += 1;
        newest = newest.max(changed);
        let st = &mut l.stats[category.index()];
        st.0 += bytes;
        st.1 += 1;
        if is_recent {
            recent += bytes;
            st.2 += bytes;
            st.3 += 1;
        }
        let item = |_: &Local| FileItem { path: job.path.join(name), bytes, changed, category };
        if l.by_category[category.index()].would_take(bytes) {
            let f = item(l);
            l.by_category[category.index()].push(f);
        }
        if l.largest.would_take(bytes) {
            let f = item(l);
            l.largest.push(f);
        }
        if is_recent && l.recent.would_take(bytes) {
            let f = item(l);
            l.recent.push(f);
        }
        if place != Place::User || !m.is_file() {
            continue;
        }
        let last_use = m.atime().max(m.mtime());
        if m.len() >= OLD_MIN && last_use < now - OLD_DAYS * DAY && l.old.would_take(bytes) {
            l.old.push(FileItem { path: job.path.join(name), bytes, changed: last_use, category });
        }
        if job.downloads && matches!(category, Category::Installers | Category::DiskImages) && changed < now - INSTALLER_DAYS * DAY {
            l.installers.push(item(l));
        }
        if category == Category::Archives
            && let Some(stem) = archive_stem(&name_str)
            && dirs_here.contains(OsStr::new(stem))
        {
            l.extracted.push((item(l), stem.to_string()));
        }
        if m.len() >= DUP_MIN && category != Category::Code && l.dup.len() < 500_000 {
            l.dup.push((m.len(), job.path.join(name), born.min(m.mtime()).max(0), category));
        }
    }
    shared.progress.files.fetch_add(files, Relaxed);
    shared.progress.bytes.fetch_add(own, Relaxed);

    // Record this folder, and make nodes for its folders.
    let mut jobs = Vec::with_capacity(subdirs.len());
    {
        let mut nodes = shared.nodes.lock().unwrap_or_else(|e| e.into_inner());
        let n = &mut nodes[job.node as usize];
        n.bytes = own;
        n.files = files;
        n.recent = recent;
        n.newest = newest;
        n.place = place;
        if let Some(mk) = mark {
            n.mark = mk;
        }
        for name in subdirs {
            let path = job.path.join(&name);
            let (child_place, child_mark) = opts.child(place, &name.to_string_lossy(), &path);
            let idx = nodes.len() as u32;
            nodes.push(Node { parent: job.node, name, bytes: 0, files: 0, recent: 0, place: child_place, mark: child_mark, newest: 0 });
            let downloads = job.downloads || opts.downloads.as_deref() == Some(path.as_path());
            jobs.push(Job { node: idx, path, place: child_place, downloads });
        }
    }
    shared.pending.fetch_add(jobs.len(), Relaxed);
    for j in jobs {
        let _ = shared.tx.send(j);
    }
}

/// Files only a program's or game's own folder has.
fn is_program_part(name: &str) -> bool {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "exe" | "dll" | "rpf" | "pak" | "vpk" | "ucas" | "utoc" | "bsa" | "ba2" | "upk" | "forge" | "assets" | "bank")
}

/// The name an archive extracts to: `photos.tar.gz` → `photos`.
fn archive_stem(name: &str) -> Option<&str> {
    let lower = name.to_ascii_lowercase();
    for suffix in [".tar.gz", ".tar.xz", ".tar.zst", ".tar.bz2", ".tgz", ".txz", ".zip", ".7z", ".rar", ".tar"] {
        if lower.ends_with(suffix) && name.len() > suffix.len() {
            return Some(&name[..name.len() - suffix.len()]);
        }
    }
    None
}

/// Adds each folder's size to its parents' and lists children biggest first. A node's parent
/// always comes before it.
fn build_tree(mut nodes: Vec<Node>) -> Tree {
    for i in (1..nodes.len()).rev() {
        let (bytes, files, recent, newest) = (nodes[i].bytes, nodes[i].files, nodes[i].recent, nodes[i].newest);
        let parent = nodes[i].parent as usize;
        let p = &mut nodes[parent];
        p.bytes += bytes;
        p.files += files;
        p.recent += recent;
        p.newest = p.newest.max(newest);
    }
    let mut count = vec![0u32; nodes.len() + 1];
    for n in nodes.iter().skip(1) {
        count[n.parent as usize] += 1;
    }
    let mut start = vec![0u32; nodes.len() + 1];
    for i in 0..nodes.len() {
        start[i + 1] = start[i] + count[i];
    }
    let mut fill = start.clone();
    let mut kids = vec![0u32; nodes.len().saturating_sub(1)];
    for (i, n) in nodes.iter().enumerate().skip(1) {
        let slot = &mut fill[n.parent as usize];
        kids[*slot as usize] = i as u32;
        *slot += 1;
    }
    for i in 0..nodes.len() {
        kids[start[i] as usize..start[i + 1] as usize].sort_by(|&a, &b| nodes[b as usize].bytes.cmp(&nodes[a as usize].bytes));
    }
    Tree { nodes, start, kids }
}

/// Where the recent bytes went: from each top folder, down while one folder holds most of it.
fn hotspots(tree: &Tree) -> Vec<(PathBuf, u64)> {
    let total = tree.node(Tree::ROOT).recent;
    if total == 0 {
        return Vec::new();
    }
    let floor = (total / 100).max(1 << 20);
    let mut out = Vec::new();
    let mut tops: Vec<u32> = tree.children(Tree::ROOT).to_vec();
    tops.sort_by_key(|&k| Reverse(tree.node(k).recent));
    // Files right in the root.
    let in_kids: u64 = tops.iter().map(|&k| tree.node(k).recent).sum();
    if total - in_kids >= floor {
        out.push((tree.path(Tree::ROOT), total - in_kids));
    }
    for top in tops {
        let mut at = top;
        let here = tree.node(at).recent;
        if here < floor {
            break;
        }
        loop {
            let r = tree.node(at).recent;
            match tree.children(at).iter().copied().max_by_key(|&k| tree.node(k).recent) {
                Some(k) if tree.node(k).recent * 10 >= r * 7 && tree.node(k).recent > 0 => at = k,
                _ => break,
            }
        }
        out.push((tree.path(at), tree.node(at).recent));
    }
    out.sort_by_key(|(_, b)| Reverse(*b));
    out.truncate(8);
    out
}

fn age_note(now: i64, then: i64, verb: &str) -> String {
    let days = (now - then).max(0) / DAY;
    match days {
        0..=1 => format!("{verb} today"),
        2..=60 => format!("{verb} {days} days ago"),
        61..=730 => format!("Not {} for {} months", verb.to_lowercase(), days / 30),
        _ => format!("Not {} for {} years", verb.to_lowercase(), days / 365),
    }
}

fn finish(opts: &Options, tree: Tree, local: Local, started: Instant) -> Report {
    let now = opts.now;
    let mut categories: Vec<CategoryStat> = Vec::new();
    for (st, top) in local.stats.iter().zip(local.by_category) {
        categories.push(CategoryStat { bytes: st.0, files: st.1, recent_bytes: st.2, recent_files: st.3, largest: top.into_sorted() });
    }
    let root = tree.node(Tree::ROOT);
    let recent = Recent {
        bytes: root.recent,
        files: categories.iter().map(|c| c.recent_files).sum(),
        largest: local.recent.into_sorted(),
        hotspots: hotspots(&tree),
    };

    let mut cleanup = Vec::new();
    // The Trash.
    let trash: Vec<CleanItem> = (0..tree.len() as u32)
        .filter(|&i| tree.node(i).mark == Mark::Trash && tree.node(i).bytes > 0)
        .map(|i| CleanItem {
            path: tree.path(i),
            bytes: tree.node(i).bytes,
            note: ferrox_core::format::count(tree.node(i).files as usize, "file", "files"),
            pick: true,
            group: 0,
            category: Category::Trash,
        })
        .collect();
    if !trash.is_empty() {
        cleanup.push(Suggestion { kind: CleanKind::Trash, items: trash });
    }
    // Caches: each one in a cache folder, and single caches elsewhere.
    let mut caches = Vec::new();
    let mut builds = Vec::new();
    for i in 0..tree.len() as u32 {
        let n = tree.node(i);
        match n.mark {
            Mark::CacheList => {
                for &k in tree.children(i) {
                    let c = tree.node(k);
                    if c.bytes >= 1 << 20 {
                        let note = format!(
                            "{} · {}",
                            ferrox_core::format::count(c.files as usize, "file", "files"),
                            age_note(now, c.newest, "Used")
                        );
                        caches.push(CleanItem {
                            path: tree.path(k),
                            bytes: c.bytes,
                            note,
                            pick: true,
                            group: 0,
                            category: Category::Caches,
                        });
                    }
                }
            }
            Mark::CacheItem if n.bytes >= 1 << 20 => {
                let path = tree.path(i);
                let owner = path.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let note = format!("{owner} · {}", age_note(now, n.newest, "Used"));
                caches.push(CleanItem { path, bytes: n.bytes, note, pick: true, group: 0, category: Category::Caches });
            }
            Mark::BuildItem if n.bytes >= 1 << 20 => {
                let path = tree.path(i);
                // The project it belongs to: untouched for a month, its build folder can surely go.
                let project = tree.node(n.parent);
                let stale = now - project.newest.max(0) > 30 * DAY;
                let note = age_note(now, project.newest, "Worked on");
                builds.push(CleanItem { path, bytes: n.bytes, note, pick: stale, group: 0, category: Category::Build });
            }
            _ => {}
        }
    }
    let by_size = |v: &mut Vec<CleanItem>| v.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.path.cmp(&b.path)));
    by_size(&mut caches);
    by_size(&mut builds);
    if !caches.is_empty() {
        cleanup.push(Suggestion { kind: CleanKind::Caches, items: caches });
    }
    if !builds.is_empty() {
        cleanup.push(Suggestion { kind: CleanKind::Build, items: builds });
    }
    // Installers already used, archives already extracted.
    let mut installers: Vec<CleanItem> = local
        .installers
        .into_iter()
        .map(|f| CleanItem {
            note: age_note(now, f.changed, "Downloaded"),
            pick: true,
            group: 0,
            category: f.category,
            bytes: f.bytes,
            path: f.path,
        })
        .collect();
    by_size(&mut installers);
    if !installers.is_empty() {
        cleanup.push(Suggestion { kind: CleanKind::Installers, items: installers });
    }
    let mut extracted: Vec<CleanItem> = local
        .extracted
        .into_iter()
        .map(|(f, stem)| CleanItem {
            note: format!("Its files are in “{stem}”"),
            pick: true,
            group: 0,
            category: f.category,
            bytes: f.bytes,
            path: f.path,
        })
        .collect();
    by_size(&mut extracted);
    if !extracted.is_empty() {
        cleanup.push(Suggestion { kind: CleanKind::Extracted, items: extracted });
    }
    let old: Vec<CleanItem> = local
        .old
        .into_sorted()
        .into_iter()
        .map(|f| CleanItem {
            note: age_note(now, f.changed, "Used"),
            pick: false,
            group: 0,
            category: f.category,
            bytes: f.bytes,
            path: f.path,
        })
        .collect();
    if !old.is_empty() {
        cleanup.push(Suggestion { kind: CleanKind::OldLarge, items: old });
    }

    let dirs = tree.len() as u64;
    Report {
        space: crate::places::space(&opts.root),
        root: opts.root.clone(),
        bytes: root.bytes,
        files: root.files,
        dirs,
        unreadable: local.unreadable,
        took: started.elapsed(),
        now,
        categories,
        recent,
        largest: local.largest.into_sorted(),
        tree,
        cleanup,
    }
}

/// Adds the duplicate groups to the suggestions.
fn add_duplicates(report: &mut Report, groups: Vec<Vec<Candidate>>) {
    let mut dups = Vec::new();
    for (g, mut copies) in groups.into_iter().enumerate() {
        // Keep the oldest copy (the original, most likely), or else the one with the shortest path.
        copies.sort_by(|a, b| a.2.cmp(&b.2).then_with(|| a.1.as_os_str().len().cmp(&b.1.as_os_str().len())).then_with(|| a.1.cmp(&b.1)));
        let keep = copies[0].1.clone();
        let keep_name = keep.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        for (i, (bytes, path, _, category)) in copies.into_iter().enumerate() {
            let note = if i == 0 {
                String::new() // filled in below, once the group is counted
            } else {
                let place = keep.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                format!("Same as {keep_name} in {place}")
            };
            dups.push(CleanItem { path, bytes, note, pick: i > 0, group: g as u32, category });
        }
    }
    // A group's first line says how many copies there are.
    let mut counts: HashMap<u32, usize> = HashMap::new();
    for d in &dups {
        *counts.entry(d.group).or_default() += 1;
    }
    for d in &mut dups {
        if !d.pick {
            d.note = format!("Kept · {} copies", counts[&d.group]);
        }
    }
    if !dups.is_empty() {
        // Before the large old files, which are only for review.
        let at = report.cleanup.iter().position(|s| s.kind == CleanKind::OldLarge).unwrap_or(report.cleanup.len());
        report.cleanup.insert(at, Suggestion { kind: CleanKind::Duplicates, items: dups });
    }
}

// ── duplicates ───────────────────────────────────────────────────────────────────────────────

type Candidate = (u64, PathBuf, i64, Category);

/// Groups of files with the same contents (each 2 or more), the most space wasted first. Files
/// of one size are told apart by a hash of their first 64 KiB, then of all of them.
fn duplicates(cands: Vec<Candidate>, progress: &Progress, threads: usize) -> Vec<Vec<Candidate>> {
    let mut by_len: HashMap<u64, Vec<Candidate>> = HashMap::new();
    for c in cands {
        by_len.entry(c.0).or_default().push(c);
    }
    let mut groups: Vec<Vec<Candidate>> = by_len.into_values().filter(|g| g.len() > 1).collect();
    // The biggest first: within the budget, those matter most.
    groups.sort_by_key(|g| Reverse(g[0].0));
    progress.to_hash.store(groups.iter().map(|g| g[0].0 * g.len() as u64).sum::<u64>().min(HASH_BUDGET), Relaxed);

    let budget = AtomicU64::new(HASH_BUDGET);
    let next = AtomicUsize::new(0);
    let out = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..threads.clamp(1, 4) {
            s.spawn(|| {
                loop {
                    if progress.cancel.load(Relaxed) {
                        return;
                    }
                    let i = next.fetch_add(1, Relaxed);
                    let Some(group) = groups.get(i) else { return };
                    let need = group[0].0 * group.len() as u64;
                    if budget.fetch_sub(need.min(budget.load(Relaxed)), Relaxed) < need {
                        return;
                    }
                    let found = split_by(group, |p| hash(p, Some(64 << 10), progress))
                        .into_iter()
                        .flat_map(|g| split_by(&g, |p| hash(p, None, progress)))
                        .collect::<Vec<_>>();
                    out.lock().unwrap_or_else(|e| e.into_inner()).extend(found);
                }
            });
        }
    });
    let mut v = out.into_inner().unwrap_or_else(|e| e.into_inner());
    v.sort_by_key(|g| Reverse(g[0].0 * (g.len() as u64 - 1)));
    v
}

/// Splits a group by a key; keeps the parts of 2 or more.
fn split_by(group: &[Candidate], key: impl Fn(&Path) -> Option<[u8; 32]>) -> Vec<Vec<Candidate>> {
    let mut parts: HashMap<[u8; 32], Vec<Candidate>> = HashMap::new();
    for c in group {
        if let Some(k) = key(&c.1) {
            parts.entry(k).or_default().push(c.clone());
        }
    }
    parts.into_values().filter(|g| g.len() > 1).collect()
}

fn hash(path: &Path, limit: Option<u64>, progress: &Progress) -> Option<[u8; 32]> {
    let file = std::fs::File::open(path).ok()?;
    let mut reader: Box<dyn Read> = match limit {
        Some(n) => Box::new(file.take(n)),
        None => Box::new(file),
    };
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 256 << 10];
    loop {
        if progress.cancel.load(Relaxed) {
            return None;
        }
        let n = reader.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        if limit.is_none() {
            progress.hashed.fetch_add(n as u64, Relaxed);
        }
    }
    Some(h.finalize().into())
}

#[cfg(test)]
mod tests;
