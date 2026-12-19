//! The transfer engine: copy, move, trash, restore, delete and create, each on its own thread.
//!
//! The UI reads progress from shared atomics (no message per file) and gets two kinds of message:
//! a conflict question, which blocks only the job's thread until answered, and the final outcome.
//! Name conflicts are never resolved silently; replacing a file writes the copy under a temporary
//! name first, so a failed copy never destroys the file it was meant to replace.

use std::fs;
use std::io::{self, Read};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;

use crossbeam_channel::{Receiver, Sender, bounded, unbounded};
use ferrox_core::names;
use ferrox_core::undo::Done;

use crate::sys;
use crate::trash::{Trash, rename_mv};
use crate::vault;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferMode {
    Copy,
    Move,
}

#[derive(Debug, Clone)]
pub enum JobSpec {
    /// `(source, destination path)` pairs; the destination's parent must exist.
    Transfer {
        pairs: Vec<(PathBuf, PathBuf)>,
        mode: TransferMode,
    },
    Trash(Vec<PathBuf>),
    /// Paths inside the Trash's `files/` folder.
    Restore(Vec<PathBuf>),
    /// Permanent delete. The UI must have asked first.
    Delete(Vec<PathBuf>),
    EmptyTrash,
    Create {
        path: PathBuf,
        dir: bool,
    },
    /// Seal each item under `pin` (see `vault`); `device` also ties it to this computer's key.
    Lock {
        paths: Vec<PathBuf>,
        pin: ferrox_core::pin::Pin,
        device: bool,
        /// Give the locked files random names instead of the items' own.
        hide_name: bool,
    },
    /// Unseal locked files back to what they were.
    Unlock {
        paths: Vec<PathBuf>,
        pin: ferrox_core::pin::Pin,
    },
    /// Unpack (some of) an archive into `dest`, never replacing anything there. With `open`,
    /// what it made is opened after.
    Extract {
        archive: PathBuf,
        selection: crate::archive::Selection,
        dest: PathBuf,
        place: crate::archive::Place,
        open: bool,
    },
    /// Pack `sources` into the new archive `dest`.
    Compress {
        sources: Vec<PathBuf>,
        dest: PathBuf,
        format: crate::archive::Format,
        level: crate::archive::Level,
    },
}

impl JobSpec {
    /// Copy or move `sources` into `dir`, keeping their names.
    pub fn into_dir(sources: &[PathBuf], dir: &Path, mode: TransferMode) -> Self {
        let pairs = sources.iter().filter_map(|s| Some((s.clone(), dir.join(s.file_name()?)))).collect();
        JobSpec::Transfer { pairs, mode }
    }

    /// The job that reverses `done` (see `ferrox_core::undo`).
    pub fn reversing(done: &Done) -> Self {
        match done {
            Done::Moved(v) => {
                JobSpec::Transfer { pairs: v.iter().map(|(from, to)| (to.clone(), from.clone())).collect(), mode: TransferMode::Move }
            }
            Done::Copied(v) => JobSpec::Trash(v.iter().map(|(_, copy)| copy.clone()).collect()),
            Done::Trashed(v) => JobSpec::Restore(v.iter().map(|(_, t)| t.clone()).collect()),
            Done::Restored(v) => JobSpec::Trash(v.iter().map(|(_, r)| r.clone()).collect()),
            Done::Created { path, .. } => JobSpec::Trash(vec![path.clone()]),
        }
    }

    pub fn title(&self) -> String {
        let n = |len: usize| ferrox_core::format::count(len, "item", "items");
        match self {
            JobSpec::Transfer { pairs, mode: TransferMode::Copy } => format!("Copying {}", n(pairs.len())),
            JobSpec::Transfer { pairs, mode: TransferMode::Move } => format!("Moving {}", n(pairs.len())),
            JobSpec::Trash(v) => format!("Moving {} to the Trash", n(v.len())),
            JobSpec::Restore(v) => format!("Restoring {}", n(v.len())),
            JobSpec::Delete(v) => format!("Deleting {}", n(v.len())),
            JobSpec::EmptyTrash => "Emptying the Trash".into(),
            JobSpec::Create { dir: true, .. } => "Creating a folder".into(),
            JobSpec::Create { dir: false, .. } => "Creating a file".into(),
            JobSpec::Lock { paths, .. } => format!("Locking {}", n(paths.len())),
            JobSpec::Unlock { paths, .. } => format!("Unlocking {}", n(paths.len())),
            JobSpec::Extract { archive, open: true, .. } => format!("Opening from {}", file_name(archive)),
            JobSpec::Extract { archive, .. } => format!("Extracting {}", file_name(archive)),
            JobSpec::Compress { dest, .. } => format!("Compressing into {}", file_name(dest)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolution {
    Replace,
    Skip,
    KeepBoth,
    Cancel,
}

#[derive(Debug)]
pub struct Conflict {
    pub source: PathBuf,
    pub dest: PathBuf,
    /// Both items as they are now, read by the job's thread so the dialog needs no disk access.
    pub source_entry: Option<ferrox_core::Entry>,
    pub dest_entry: Option<ferrox_core::Entry>,
    reply: Sender<(Resolution, bool)>,
}

impl Conflict {
    /// Answers the question; `for_all` applies the answer to the rest of this job.
    pub fn answer(self, resolution: Resolution, for_all: bool) {
        let _ = self.reply.send((resolution, for_all));
    }
}

#[derive(Debug, Default)]
pub struct Outcome {
    /// What was done, for the undo journal (`None` when nothing reversible happened).
    pub done: Option<Done>,
    pub errors: Vec<(PathBuf, String)>,
    pub cancelled: bool,
    /// Folders whose contents changed, so open views can re-read them without waiting for inotify.
    pub touched: Vec<PathBuf>,
    /// New items that are not in the undo journal (locked and unlocked items), to select them.
    pub created: Vec<PathBuf>,
    /// Open `created` (a file taken out of an archive to be opened).
    pub open: bool,
    /// The archive needed a password (or the one given was wrong): ask, then run `retry`.
    pub password: Option<PasswordAsk>,
}

/// A job that stopped for an archive's password.
#[derive(Debug)]
pub struct PasswordAsk {
    pub archive: PathBuf,
    pub wrong: bool,
    pub retry: JobSpec,
}

pub enum JobEvent {
    Conflict(Conflict),
    Finished(Outcome),
}

#[derive(Debug, Default)]
pub struct Progress {
    pub total_bytes: AtomicU64,
    pub done_bytes: AtomicU64,
    pub total_items: AtomicU64,
    pub done_items: AtomicU64,
    /// Still counting what there is to do.
    pub scanning: AtomicBool,
}

impl Progress {
    /// 0.0–1.0; bytes when there are any, items otherwise.
    pub fn fraction(&self) -> f32 {
        let (tb, db) = (self.total_bytes.load(Ordering::Relaxed), self.done_bytes.load(Ordering::Relaxed));
        let (ti, di) = (self.total_items.load(Ordering::Relaxed), self.done_items.load(Ordering::Relaxed));
        if tb > 0 {
            (db as f64 / tb as f64).min(1.0) as f32
        } else if ti > 0 {
            (di as f64 / ti as f64).min(1.0) as f32
        } else {
            0.0
        }
    }
}

pub struct JobHandle {
    pub id: u64,
    pub title: String,
    pub progress: Arc<Progress>,
    cancel: Arc<AtomicBool>,
    pub events: Receiver<JobEvent>,
}

impl JobHandle {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// Starts `spec` on a new thread. `wake` is called whenever there is something new for the UI.
pub fn start(id: u64, spec: JobSpec, wake: impl Fn() + Send + 'static) -> JobHandle {
    let progress = Arc::new(Progress::default());
    let cancel = Arc::new(AtomicBool::new(false));
    let (tx, rx) = unbounded();
    let title = spec.title();
    let mut runner = Runner {
        progress: progress.clone(),
        cancel: cancel.clone(),
        events: tx.clone(),
        wake: Box::new(wake),
        policy: None,
        errors: Vec::new(),
        touched: Vec::new(),
        created: Vec::new(),
        open: false,
        password: None,
    };
    thread::Builder::new()
        .name(format!("ferrox-job-{id}"))
        .spawn(move || {
            let done = runner.run(spec);
            let outcome = Outcome {
                done,
                errors: std::mem::take(&mut runner.errors),
                cancelled: runner.cancelled(),
                touched: std::mem::take(&mut runner.touched),
                created: std::mem::take(&mut runner.created),
                open: runner.open,
                password: runner.password.take(),
            };
            let _ = tx.send(JobEvent::Finished(outcome));
            (runner.wake)();
        })
        .expect("spawning a job thread");
    JobHandle { id, title, progress, cancel, events: rx }
}

const CHUNK: u64 = 8 << 20;

struct Runner {
    progress: Arc<Progress>,
    cancel: Arc<AtomicBool>,
    events: Sender<JobEvent>,
    wake: Box<dyn Fn() + Send>,
    /// A conflict answer the user applied to all.
    policy: Option<Resolution>,
    errors: Vec<(PathBuf, String)>,
    touched: Vec<PathBuf>,
    created: Vec<PathBuf>,
    open: bool,
    password: Option<PasswordAsk>,
}

impl Runner {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    fn fail(&mut self, path: &Path, e: impl std::fmt::Display) {
        log::warn!("{}: {e}", path.display());
        self.errors.push((path.to_path_buf(), e.to_string()));
    }

    fn touch(&mut self, path: &Path) {
        if let Some(p) = path.parent()
            && !self.touched.iter().any(|t| t == p)
        {
            self.touched.push(p.to_path_buf());
        }
    }

    fn run(&mut self, spec: JobSpec) -> Option<Done> {
        match spec {
            JobSpec::Transfer { pairs, mode } => self.transfer(pairs, mode),
            JobSpec::Trash(paths) => self.trash(paths),
            JobSpec::Restore(paths) => self.restore(paths),
            JobSpec::Delete(paths) => {
                self.scan(&paths);
                for p in &paths {
                    if self.cancelled() {
                        break;
                    }
                    self.touch(p);
                    if let Err(e) = self.remove_tree(p) {
                        self.fail(p, e);
                    }
                }
                None
            }
            JobSpec::EmptyTrash => {
                let trash = Trash::home();
                let items: Vec<PathBuf> = trash.list().into_iter().map(|i| i.entry.path).collect();
                self.progress.total_items.store(items.len() as u64, Ordering::Relaxed);
                for p in items {
                    if self.cancelled() {
                        break;
                    }
                    if let Err(e) = trash.erase(&p) {
                        self.fail(&p, e);
                    }
                    self.progress.done_items.fetch_add(1, Ordering::Relaxed);
                }
                self.touched.push(trash.files_dir());
                None
            }
            JobSpec::Create { path, dir } => {
                self.touch(&path);
                let r =
                    if dir { fs::create_dir(&path) } else { fs::OpenOptions::new().write(true).create_new(true).open(&path).map(|_| ()) };
                match r {
                    Ok(()) => Some(Done::Created { path, dir }),
                    Err(e) => {
                        self.fail(&path, e);
                        None
                    }
                }
            }
            JobSpec::Lock { paths, pin, device, hide_name } => {
                self.scan(&paths);
                let key = if device {
                    match vault::DeviceKey::load_or_create(&vault::DeviceKey::default_path()) {
                        Ok(k) => Some(k),
                        Err(e) => {
                            self.fail(&vault::DeviceKey::default_path(), e);
                            return None;
                        }
                    }
                } else {
                    None
                };
                self.seal(paths, |p, ctl| vault::lock(p, &pin, key.as_ref(), hide_name, ctl));
                None
            }
            JobSpec::Extract { archive, selection, dest, place, open } => {
                let (cancel, progress) = (self.cancel.clone(), self.progress.clone());
                let ctl = crate::archive::Ctl { cancel: &cancel, done: &progress.done_bytes, total: &progress.total_bytes };
                let password = crate::archive::password_for(&archive);
                match crate::archive::extract(&archive, &selection, &dest, place.clone(), password.as_ref().map(|p| p.as_str()), &ctl) {
                    Ok(made) => {
                        self.touched.push(dest.clone());
                        self.created = made;
                        self.open = open;
                    }
                    Err(crate::archive::Error::Cancelled) => {}
                    Err(e @ (crate::archive::Error::NeedsPassword | crate::archive::Error::WrongPassword)) => {
                        let wrong = e == crate::archive::Error::WrongPassword;
                        let retry = JobSpec::Extract { archive: archive.clone(), selection, dest, place, open };
                        self.password = Some(PasswordAsk { archive, wrong, retry });
                    }
                    Err(e) => self.fail(&archive, e),
                }
                None
            }
            JobSpec::Compress { sources, dest, format, level } => {
                let (cancel, progress) = (self.cancel.clone(), self.progress.clone());
                let ctl = crate::archive::Ctl { cancel: &cancel, done: &progress.done_bytes, total: &progress.total_bytes };
                self.touch(&dest);
                match crate::archive::compress(&sources, &dest, format, level, &ctl) {
                    Ok(()) => Some(Done::Created { path: dest, dir: false }),
                    Err(crate::archive::Error::Cancelled) => None,
                    Err(e) => {
                        self.fail(&dest, e);
                        None
                    }
                }
            }
            JobSpec::Unlock { paths, pin } => {
                let bytes = paths.iter().filter_map(|p| fs::metadata(p).ok()).map(|m| m.len()).sum();
                self.progress.total_bytes.store(bytes, Ordering::Relaxed);
                let key = match vault::DeviceKey::load(&vault::DeviceKey::default_path()) {
                    Ok(k) => k,
                    Err(e) => {
                        // Only locks tied to this computer need it; they will say so.
                        log::warn!("device key: {e}");
                        None
                    }
                };
                self.seal(paths, |p, ctl| vault::unlock(p, &pin, key.as_ref(), ctl));
                None
            }
        }
    }

    /// Runs `op` (lock or unlock) on each path, collecting what it made.
    fn seal(&mut self, paths: Vec<PathBuf>, op: impl Fn(&Path, &vault::Ctl) -> Result<PathBuf, vault::VaultError>) {
        for p in paths {
            if self.cancelled() {
                break;
            }
            self.touch(&p);
            let ctl = vault::Ctl { cancel: &self.cancel, progress: &self.progress.done_bytes };
            match op(&p, &ctl) {
                Ok(made) => self.created.push(made),
                Err(vault::VaultError::Cancelled) => {}
                Err(e) => self.fail(&p, e),
            }
            self.progress.done_items.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Counts items and bytes so progress means something. Cheap next to the work itself.
    fn scan(&mut self, roots: &[PathBuf]) {
        self.progress.scanning.store(true, Ordering::Relaxed);
        let (mut items, mut bytes) = (0u64, 0u64);
        let mut stack: Vec<PathBuf> = roots.to_vec();
        while let Some(p) = stack.pop() {
            if self.cancelled() {
                break;
            }
            let Ok(m) = fs::symlink_metadata(&p) else { continue };
            items += 1;
            if m.is_dir() {
                if let Ok(rd) = fs::read_dir(&p) {
                    stack.extend(rd.flatten().map(|e| e.path()));
                }
            } else if m.is_file() {
                bytes += m.len();
            }
            if items % 512 == 0 {
                self.progress.total_items.store(items, Ordering::Relaxed);
                self.progress.total_bytes.store(bytes, Ordering::Relaxed);
            }
        }
        self.progress.total_items.store(items, Ordering::Relaxed);
        self.progress.total_bytes.store(bytes, Ordering::Relaxed);
        self.progress.scanning.store(false, Ordering::Relaxed);
    }

    fn ask(&mut self, source: &Path, dest: &Path) -> Resolution {
        if let Some(p) = self.policy {
            return p;
        }
        let (reply, answer) = bounded(1);
        let q = Conflict {
            source: source.to_path_buf(),
            dest: dest.to_path_buf(),
            source_entry: crate::listing::entry_from(source),
            dest_entry: crate::listing::entry_from(dest),
            reply,
        };
        if self.events.send(JobEvent::Conflict(q)).is_err() {
            return Resolution::Cancel;
        }
        (self.wake)();
        match answer.recv() {
            Ok((r, for_all)) => {
                if for_all {
                    self.policy = Some(r);
                }
                if r == Resolution::Cancel {
                    self.cancel.store(true, Ordering::Relaxed);
                }
                r
            }
            Err(_) => Resolution::Cancel,
        }
    }

    fn transfer(&mut self, pairs: Vec<(PathBuf, PathBuf)>, mode: TransferMode) -> Option<Done> {
        let sources: Vec<PathBuf> = pairs.iter().map(|(s, _)| s.clone()).collect();
        self.scan(&sources);
        let mut done = Vec::new();
        for (src, dst) in pairs {
            if self.cancelled() {
                break;
            }
            // A path "starts with" itself; that case is the paste-in-place copy below, not a loop.
            if dst != src && dst.starts_with(&src) {
                self.fail(&src, "A folder can't be copied or moved into itself");
                continue;
            }
            if src == dst && mode == TransferMode::Move {
                continue;
            }
            self.touch(&dst);
            if mode == TransferMode::Move {
                self.touch(&src);
            }
            match self.transfer_one(&src, &dst, mode) {
                Ok(Some(final_dst)) => done.push((src, final_dst)),
                Ok(None) => {}
                Err(e) => self.fail(&src, e),
            }
        }
        if done.is_empty() {
            None
        } else if mode == TransferMode::Copy {
            Some(Done::Copied(done))
        } else {
            Some(Done::Moved(done))
        }
    }

    /// Returns where the item ended up, or `None` when it was skipped.
    fn transfer_one(&mut self, src: &Path, dst: &Path, mode: TransferMode) -> io::Result<Option<PathBuf>> {
        let src_meta = fs::symlink_metadata(src)?;
        let mut dst = dst.to_path_buf();
        let mut replace = false;
        if fs::symlink_metadata(&dst).is_ok() && src != dst {
            match self.ask(src, &dst) {
                Resolution::Skip | Resolution::Cancel => return Ok(None),
                Resolution::KeepBoth => dst = free_name(&dst, src_meta.is_dir()),
                Resolution::Replace => replace = true,
            }
        } else if src == dst {
            // Copying onto itself (paste into the same folder) means "make a copy".
            dst = free_name(&dst, src_meta.is_dir());
        }

        if mode == TransferMode::Move && !replace {
            match sys::rename_noreplace(src, &dst) {
                Ok(()) => {
                    self.count_done_tree(&src_meta, &dst);
                    return Ok(Some(dst));
                }
                Err(e) if e.raw_os_error() == Some(libc::EXDEV) => {} // other device: copy, then delete
                Err(e) => return Err(e),
            }
        }
        self.copy_tree(src, &dst, replace)?;
        if self.cancelled() {
            return Ok(None);
        }
        if mode == TransferMode::Move {
            let total = self.progress.done_bytes.load(Ordering::Relaxed);
            self.remove_tree(src)?;
            // remove_tree counts items again; moving counts each item once.
            self.progress.done_bytes.store(total, Ordering::Relaxed);
        }
        Ok(Some(dst))
    }

    fn count_done_tree(&self, meta: &fs::Metadata, _at: &Path) {
        // A rename is instant; count it as the whole subtree so the bar doesn't stall.
        if meta.is_dir() {
            self.progress.done_items.store(self.progress.total_items.load(Ordering::Relaxed), Ordering::Relaxed);
            self.progress.done_bytes.store(self.progress.total_bytes.load(Ordering::Relaxed), Ordering::Relaxed);
        } else {
            self.progress.done_items.fetch_add(1, Ordering::Relaxed);
            self.progress.done_bytes.fetch_add(meta.len(), Ordering::Relaxed);
        }
    }

    fn copy_tree(&mut self, src: &Path, dst: &Path, replace: bool) -> io::Result<()> {
        let meta = fs::symlink_metadata(src)?;
        let ft = meta.file_type();
        if ft.is_dir() {
            match fs::symlink_metadata(dst) {
                // Folder onto folder merges; conflicts inside are asked one by one.
                Ok(m) if m.is_dir() => {}
                Ok(_) if replace => {
                    fs::remove_file(dst)?;
                    fs::create_dir(dst)?;
                }
                Ok(_) => return Err(io::Error::from(io::ErrorKind::AlreadyExists)),
                Err(_) => fs::create_dir(dst)?,
            }
            self.progress.done_items.fetch_add(1, Ordering::Relaxed);
            let mut children: Vec<_> = fs::read_dir(src)?.flatten().map(|e| e.path()).collect();
            children.sort();
            for child in children {
                if self.cancelled() {
                    return Ok(());
                }
                let Some(name) = child.file_name() else { continue };
                let target = dst.join(name);
                let mut child_replace = false;
                if fs::symlink_metadata(&target).is_ok() {
                    let child_is_dir = fs::symlink_metadata(&child).map(|m| m.is_dir()).unwrap_or(false);
                    let target_is_dir = fs::symlink_metadata(&target).map(|m| m.is_dir()).unwrap_or(false);
                    if !(child_is_dir && target_is_dir) {
                        match self.ask(&child, &target) {
                            Resolution::Skip | Resolution::Cancel => continue,
                            Resolution::KeepBoth => {
                                let free = free_name(&target, child_is_dir);
                                if let Err(e) = self.copy_tree(&child, &free, false) {
                                    self.fail(&child, e);
                                }
                                continue;
                            }
                            Resolution::Replace => child_replace = true,
                        }
                    }
                }
                if let Err(e) = self.copy_tree(&child, &target, child_replace) {
                    self.fail(&child, e);
                }
            }
            let _ = fs::set_permissions(dst, fs::Permissions::from_mode(meta.mode() & 0o7777));
            Ok(())
        } else if ft.is_symlink() {
            let target = fs::read_link(src)?;
            if replace {
                remove_one(dst)?;
            }
            std::os::unix::fs::symlink(target, dst)?;
            self.progress.done_items.fetch_add(1, Ordering::Relaxed);
            Ok(())
        } else if ft.is_file() {
            if replace {
                if fs::symlink_metadata(dst)?.is_dir() {
                    remove_all(dst)?;
                }
                // Copy beside the old file, then swap: the old file survives a failed copy.
                let tmp = free_name(&dst.with_file_name(format!(".{}.ferrox-part", file_name(dst))), false);
                let r = self.copy_file(src, &tmp, &meta).and_then(|()| fs::rename(&tmp, dst));
                if r.is_err() {
                    let _ = fs::remove_file(&tmp);
                }
                r
            } else {
                let r = self.copy_file(src, dst, &meta);
                if r.is_err() || self.cancelled() {
                    let _ = fs::remove_file(dst);
                }
                r
            }
        } else {
            Err(io::Error::new(io::ErrorKind::Unsupported, "special files (sockets, devices) are not copied"))
        }
    }

    /// Chunked so progress moves and cancel works inside big files; `io::copy` between files
    /// uses `copy_file_range`, so the data never passes through our memory.
    fn copy_file(&mut self, src: &Path, dst: &Path, meta: &fs::Metadata) -> io::Result<()> {
        let mut from = fs::File::open(src)?;
        let mut to = fs::OpenOptions::new().write(true).create_new(true).open(dst)?;
        loop {
            if self.cancelled() {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
            }
            let n = io::copy(&mut (&mut from).take(CHUNK), &mut to)?;
            if n == 0 {
                break;
            }
            self.progress.done_bytes.fetch_add(n, Ordering::Relaxed);
        }
        to.set_permissions(fs::Permissions::from_mode(meta.mode() & 0o7777))?;
        if let Ok(t) = meta.modified() {
            let _ = to.set_modified(t);
        }
        self.progress.done_items.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn remove_tree(&mut self, path: &Path) -> io::Result<()> {
        let meta = fs::symlink_metadata(path)?;
        if meta.is_dir() {
            for child in fs::read_dir(path)?.flatten() {
                if self.cancelled() {
                    return Ok(());
                }
                self.remove_tree(&child.path())?;
            }
            fs::remove_dir(path)?;
        } else {
            fs::remove_file(path)?;
            self.progress.done_bytes.fetch_add(meta.len(), Ordering::Relaxed);
        }
        self.progress.done_items.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn trash(&mut self, paths: Vec<PathBuf>) -> Option<Done> {
        // The Trash is on the disk: what is inside an opened locked item must not end up there.
        let (inside, paths): (Vec<PathBuf>, Vec<PathBuf>) = paths.into_iter().partition(|p| vault::is_session_path(p));
        for p in inside {
            self.fail(
                &p,
                "Inside a locked item: it can't go to the Trash (that would leave it unencrypted on the disk). Use Delete permanently",
            );
        }
        let trash = Trash::home();
        let trash_dev = {
            let _ = fs::create_dir_all(trash.files_dir());
            sys::device_of(&trash.files_dir())
        };
        self.progress.total_items.store(paths.len() as u64, Ordering::Relaxed);
        let mut done = Vec::new();
        for p in paths {
            if self.cancelled() {
                break;
            }
            self.touch(&p);
            let same_device = trash_dev.is_some() && sys::device_of(&p) == trash_dev;
            let result = trash.trash(&p, |from, to| {
                if same_device {
                    rename_mv(from, to)
                } else {
                    // Another device: there is no rename, so copy into the home Trash, then delete.
                    self.copy_tree(from, to, false)?;
                    remove_all(from)
                }
            });
            match result {
                Ok(t) => done.push((p, t)),
                Err(e) => self.fail(&p, e),
            }
            self.progress.done_items.fetch_add(1, Ordering::Relaxed);
        }
        self.touched.push(trash.files_dir());
        (!done.is_empty()).then_some(Done::Trashed(done))
    }

    fn restore(&mut self, paths: Vec<PathBuf>) -> Option<Done> {
        let trash = Trash::home();
        self.progress.total_items.store(paths.len() as u64, Ordering::Relaxed);
        let mut done = Vec::new();
        for t in paths {
            let r = trash.restore(&t, |from, to| match sys::rename_noreplace(from, to) {
                Err(e) if e.raw_os_error() == Some(libc::EXDEV) => {
                    let mut copier = self.sub_runner();
                    copier.copy_tree(from, to, false)?;
                    remove_all(from)
                }
                other => other,
            });
            match r {
                Ok(back) => {
                    self.touch(&back);
                    done.push((t, back));
                }
                Err(e) => self.fail(&t, e),
            }
            self.progress.done_items.fetch_add(1, Ordering::Relaxed);
        }
        self.touched.push(trash.files_dir());
        (!done.is_empty()).then_some(Done::Restored(done))
    }

    /// A runner sharing this one's progress and cancel flag, for copies made inside a callback.
    fn sub_runner(&self) -> Runner {
        Runner {
            progress: self.progress.clone(),
            cancel: self.cancel.clone(),
            events: self.events.clone(),
            wake: Box::new(|| {}),
            policy: Some(Resolution::KeepBoth),
            errors: Vec::new(),
            touched: Vec::new(),
            created: Vec::new(),
            open: false,
            password: None,
        }
    }
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

pub(crate) fn free_name(path: &Path, is_dir: bool) -> PathBuf {
    let parent = path.parent().unwrap_or(Path::new("/"));
    let name = names::unique_name(&file_name(path), is_dir, |n| fs::symlink_metadata(parent.join(n)).is_ok());
    parent.join(name)
}

fn remove_one(p: &Path) -> io::Result<()> {
    if fs::symlink_metadata(p)?.is_dir() { fs::remove_dir_all(p) } else { fs::remove_file(p) }
}

/// Deletes a file, link or whole folder (links are removed, never followed).
pub fn remove_all(p: &Path) -> io::Result<()> {
    remove_one(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    fn run(spec: JobSpec, answer: Resolution) -> Outcome {
        let h = start(1, spec, || {});
        loop {
            match h.events.recv().unwrap() {
                JobEvent::Conflict(c) => c.answer(answer, false),
                JobEvent::Finished(o) => return o,
            }
        }
    }

    #[test]
    fn copy_tree_and_conflicts() {
        let t = TempDir::new("jobs-copy");
        let src = t.path().join("src");
        fs::create_dir_all(src.join("inner")).unwrap();
        fs::write(src.join("inner/a.txt"), "aaa").unwrap();
        std::os::unix::fs::symlink("inner/a.txt", src.join("link")).unwrap();
        let dest = t.path().join("dest");
        fs::create_dir(&dest).unwrap();

        let o = run(JobSpec::into_dir(std::slice::from_ref(&src), &dest, TransferMode::Copy), Resolution::Skip);
        assert!(o.errors.is_empty(), "{:?}", o.errors);
        assert_eq!(fs::read_to_string(dest.join("src/inner/a.txt")).unwrap(), "aaa");
        assert_eq!(fs::read_link(dest.join("src/link")).unwrap(), PathBuf::from("inner/a.txt"));
        assert!(matches!(o.done, Some(Done::Copied(ref v)) if v.len() == 1));

        // Again, keeping both: a second folder appears.
        let o = run(JobSpec::into_dir(std::slice::from_ref(&src), &dest, TransferMode::Copy), Resolution::KeepBoth);
        assert!(dest.join("src (2)/inner/a.txt").exists());
        assert!(o.errors.is_empty());

        // Replace merges folders and replaces the file inside.
        fs::write(src.join("inner/a.txt"), "new").unwrap();
        run(JobSpec::into_dir(std::slice::from_ref(&src), &dest, TransferMode::Copy), Resolution::Replace);
        assert_eq!(fs::read_to_string(dest.join("src/inner/a.txt")).unwrap(), "new");
        assert!(!fs::read_dir(dest.join("src/inner")).unwrap().flatten().any(|e| e.file_name().to_string_lossy().contains("ferrox-part")));
    }

    #[test]
    fn paste_into_same_folder_makes_a_copy() {
        let t = TempDir::new("jobs-dup");
        let a = t.path().join("a.txt");
        fs::write(&a, "x").unwrap();
        run(JobSpec::into_dir(std::slice::from_ref(&a), t.path(), TransferMode::Copy), Resolution::Cancel);
        assert!(t.path().join("a (2).txt").exists());
    }

    #[test]
    fn move_and_undo() {
        let t = TempDir::new("jobs-move");
        let a = t.path().join("a.txt");
        fs::write(&a, "x").unwrap();
        let sub = t.path().join("sub");
        fs::create_dir(&sub).unwrap();
        let o = run(JobSpec::into_dir(std::slice::from_ref(&a), &sub, TransferMode::Move), Resolution::Skip);
        assert!(!a.exists() && sub.join("a.txt").exists());
        let back = run(JobSpec::reversing(&o.done.unwrap()), Resolution::Skip);
        assert!(a.exists() && !sub.join("a.txt").exists());
        assert!(matches!(back.done, Some(Done::Moved(_))));
    }

    #[test]
    fn folder_into_itself_is_refused() {
        let t = TempDir::new("jobs-self");
        let d = t.path().join("d");
        fs::create_dir(&d).unwrap();
        let o = run(JobSpec::into_dir(std::slice::from_ref(&d), &d, TransferMode::Copy), Resolution::Skip);
        assert_eq!(o.errors.len(), 1);
    }

    #[test]
    fn create_and_delete() {
        let t = TempDir::new("jobs-create");
        let p = t.path().join("New Folder");
        let o = run(JobSpec::Create { path: p.clone(), dir: true }, Resolution::Skip);
        assert!(p.is_dir() && matches!(o.done, Some(Done::Created { .. })));
        let o = run(JobSpec::Create { path: p.clone(), dir: true }, Resolution::Skip);
        assert_eq!(o.errors.len(), 1, "never replaces");
        fs::write(p.join("f"), "1").unwrap();
        run(JobSpec::Delete(vec![p.clone()]), Resolution::Skip);
        assert!(!p.exists());
    }

    #[test]
    fn lock_and_unlock_jobs() {
        use ferrox_core::pin::Pin;
        let t = TempDir::new("jobs-lock");
        let d = t.path().join("Private");
        fs::create_dir(&d).unwrap();
        fs::write(d.join("diary.txt"), "dear diary").unwrap();
        let pin = || Pin::new("482915").unwrap();

        let o = run(JobSpec::Lock { paths: vec![d.clone()], pin: pin(), device: false, hide_name: true }, Resolution::Skip);
        assert!(o.errors.is_empty(), "{:?}", o.errors);
        let [locked] = o.created.as_slice() else { panic!("{:?}", o.created) };
        assert!(!d.exists() && crate::vault::is_locked(locked));

        let o = run(JobSpec::Unlock { paths: vec![locked.clone()], pin: Pin::new("482916").unwrap() }, Resolution::Skip);
        assert_eq!(o.errors.len(), 1);
        assert_eq!(o.errors[0].1, "Wrong PIN");
        assert!(locked.exists());

        let o = run(JobSpec::Unlock { paths: vec![locked.clone()], pin: pin() }, Resolution::Skip);
        assert!(o.errors.is_empty(), "{:?}", o.errors);
        assert_eq!(o.created, vec![d.clone()]);
        assert_eq!(fs::read_to_string(d.join("diary.txt")).unwrap(), "dear diary");
        // The PIN never shows in a job's description.
        assert!(!format!("{:?}", JobSpec::Unlock { paths: vec![], pin: pin() }).contains("482915"));
    }
}
