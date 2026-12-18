//! Locked items opened for a while (see `vault::Session`). Opening checks the PIN and decrypts
//! into RAM on a worker thread; each opened item locks itself again once it has not been used for
//! the chosen time: not shown in a pane, not held open by another program, not changed. Closing
//! Ferrox locks everything at once.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::time::{Duration, Instant, SystemTime};

use crossbeam_channel::{Receiver, Sender, unbounded};
use eframe::egui;
use ferrox_core::pin::Pin;
use ferrox_fs::vault::{self, Session, VaultError};

/// How often other programs are checked for open files.
const SCAN_EVERY: Duration = Duration::from_secs(5);

struct Live {
    session: Session,
    item: PathBuf,
    /// When it was last seen in use (shown, open elsewhere, or changed).
    used: Instant,
}

enum Msg {
    Opened(PathBuf, Result<Session, VaultError>),
    Closed(Result<(PathBuf, PathBuf, String), Box<(Session, VaultError)>>),
    /// For each root scanned: whether another program uses it, and its newest change.
    Usage(Vec<(PathBuf, bool, Option<SystemTime>)>),
}

/// What happened, for the app to act on.
pub enum Event {
    /// The PIN was right: show `item` (a folder) or open it (a file).
    Opened {
        locked: PathBuf,
        item: PathBuf,
    },
    Failed {
        locked: PathBuf,
        error: String,
    },
    /// It is locked again; panes inside it should leave.
    Closed {
        locked: PathBuf,
        root: PathBuf,
        name: String,
    },
    Message(String),
}

pub struct Opened {
    live: Vec<Live>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    /// Locked files being opened or locked again right now.
    pending: Vec<PathBuf>,
    scanning: bool,
    last_scan: Option<Instant>,
}

impl Default for Opened {
    fn default() -> Self {
        let (tx, rx) = unbounded();
        Opened { live: Vec::new(), tx, rx, pending: Vec::new(), scanning: false, last_scan: None }
    }
}

impl Opened {
    /// The item, if `locked` is open already.
    pub fn item_of(&mut self, locked: &Path) -> Option<PathBuf> {
        let l = self.live.iter_mut().find(|l| l.session.locked == locked)?;
        l.used = Instant::now();
        Some(l.item.clone())
    }

    /// Checks the PIN and decrypts, off the UI thread.
    pub fn open(&mut self, ctx: &egui::Context, locked: PathBuf, pin: Pin) {
        if self.pending.contains(&locked) || self.is_open(&locked) {
            return;
        }
        self.pending.push(locked.clone());
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let device = vault::DeviceKey::load(&vault::DeviceKey::default_path()).unwrap_or_else(|e| {
                log::warn!("device key: {e}");
                None
            });
            let (cancel, progress) = (AtomicBool::new(false), AtomicU64::new(0));
            let ctl = vault::Ctl { cancel: &cancel, progress: &progress };
            let result = Session::open(&locked, &pin, device.as_ref(), &ctl);
            let _ = tx.send(Msg::Opened(locked, result));
            ctx.request_repaint();
        });
    }

    pub fn is_pending(&self, locked: &Path) -> bool {
        self.pending.iter().any(|p| p == locked)
    }

    /// The opened item that `path` is in, as `(locked file, item)`.
    pub fn containing(&self, path: &Path) -> Option<(&Path, &Path)> {
        self.live.iter().find(|l| path.starts_with(l.session.root())).map(|l| (l.session.locked.as_path(), l.item.as_path()))
    }

    pub fn is_open(&self, locked: &Path) -> bool {
        self.live.iter().any(|l| l.session.locked == locked)
    }

    /// Locks `locked` again now.
    pub fn close(&mut self, ctx: &egui::Context, locked: &Path) {
        let Some(i) = self.live.iter().position(|l| l.session.locked == locked) else { return };
        let live = self.live.remove(i);
        self.pending.push(live.session.locked.clone());
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let (cancel, progress) = (AtomicBool::new(false), AtomicU64::new(0));
            let ctl = vault::Ctl { cancel: &cancel, progress: &progress };
            let (locked, root) = (live.session.locked.clone(), live.session.root().to_path_buf());
            let name = live.item.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let result = live.session.close(&ctl).map(|()| (locked, root, name));
            let _ = tx.send(Msg::Closed(result));
            ctx.request_repaint();
        });
    }

    /// Locks everything again before Ferrox ends, waiting for it (also for what is being locked
    /// on a worker thread right now: ending the process would cut it off).
    pub fn close_all_now(&mut self) {
        while !self.pending.is_empty() {
            match self.rx.recv_timeout(Duration::from_secs(120)) {
                Ok(Msg::Opened(locked, Ok(session))) => {
                    self.pending.retain(|p| p != &locked);
                    let item = session.item().unwrap_or_default();
                    self.live.push(Live { session, item, used: Instant::now() });
                }
                Ok(Msg::Opened(locked, Err(_))) | Ok(Msg::Closed(Ok((locked, _, _)))) => self.pending.retain(|p| p != &locked),
                Ok(Msg::Closed(Err(failed))) => {
                    let session = failed.0;
                    self.pending.retain(|p| p != &session.locked);
                    let item = session.item().unwrap_or_default();
                    self.live.push(Live { session, item, used: Instant::now() });
                }
                Ok(Msg::Usage(_)) => {}
                Err(_) => break,
            }
        }
        let (cancel, progress) = (AtomicBool::new(false), AtomicU64::new(0));
        let ctl = vault::Ctl { cancel: &cancel, progress: &progress };
        for live in self.live.drain(..) {
            if let Err(failed) = live.session.close(&ctl) {
                let (session, e) = *failed;
                // Left in RAM: the next Ferrox picks it up again (after the PIN) and locks it.
                log::error!("could not lock {} again: {e}", session.locked.display());
            }
        }
    }

    /// Takes results, and locks again what has been left unused for `after`. `shown` are the
    /// folders the panes show.
    pub fn pump(&mut self, ctx: &egui::Context, shown: &[PathBuf], after: Duration) -> Vec<Event> {
        let mut events = Vec::new();
        let now = Instant::now();
        for msg in self.rx.try_iter().collect::<Vec<_>>() {
            match msg {
                Msg::Opened(locked, result) => {
                    self.pending.retain(|p| p != &locked);
                    match result.and_then(|s| s.item().map(|item| (s, item)).ok_or(VaultError::Damaged)) {
                        Ok((session, item)) => {
                            events.push(Event::Opened { locked, item: item.clone() });
                            self.live.push(Live { session, item, used: now });
                        }
                        Err(e) => events.push(Event::Failed { locked, error: e.to_string() }),
                    }
                }
                Msg::Closed(Ok((locked, root, name))) => {
                    self.pending.retain(|p| p != &locked);
                    events.push(Event::Closed { locked, root, name });
                }
                Msg::Closed(Err(failed)) => {
                    let (session, e) = *failed;
                    self.pending.retain(|p| p != &session.locked);
                    let name = session.locked.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    events.push(Event::Message(format!("Couldn't lock {name} again: {e}. It stays open; try Lock now.")));
                    let item = session.item().unwrap_or_default();
                    self.live.push(Live { session, item, used: now });
                }
                Msg::Usage(usage) => {
                    self.scanning = false;
                    for (root, busy, changed) in usage {
                        if let Some(l) = self.live.iter_mut().find(|l| l.session.root() == root) {
                            let recently = changed.and_then(|t| t.elapsed().ok()).is_some_and(|d| d < SCAN_EVERY * 2);
                            if busy || recently {
                                l.used = now;
                            }
                        }
                    }
                }
            }
        }

        if self.live.is_empty() {
            return events;
        }
        for l in &mut self.live {
            if shown.iter().any(|d| d.starts_with(l.session.root())) {
                l.used = now;
            }
        }
        // Check other programs every few seconds, off the UI thread.
        if !self.scanning && self.last_scan.is_none_or(|t| t.elapsed() >= SCAN_EVERY) {
            self.scanning = true;
            self.last_scan = Some(now);
            let roots: Vec<PathBuf> = self.live.iter().map(|l| l.session.root().to_path_buf()).collect();
            let items: Vec<Option<PathBuf>> = self.live.iter().map(|l| Some(l.item.clone())).collect();
            let (tx, c) = (self.tx.clone(), ctx.clone());
            std::thread::spawn(move || {
                let busy = vault::in_use(&roots);
                let usage = roots
                    .into_iter()
                    .zip(busy)
                    .zip(items)
                    .map(|((root, busy), item)| {
                        let changed = item.and_then(|i| newest_change(&i));
                        (root, busy, changed)
                    })
                    .collect();
                let _ = tx.send(Msg::Usage(usage));
                c.request_repaint();
            });
        }
        let idle: Vec<PathBuf> = self.live.iter().filter(|l| l.used.elapsed() >= after).map(|l| l.session.locked.clone()).collect();
        for locked in idle {
            self.close(ctx, &locked);
        }
        ctx.request_repaint_after(SCAN_EVERY);
        events
    }

    /// When the item that `path` is in locks itself again, if nothing uses it from now on.
    pub fn locks_in(&self, path: &Path, after: Duration) -> Option<Duration> {
        let l = self.live.iter().find(|l| path.starts_with(l.session.root()))?;
        Some(after.saturating_sub(l.used.elapsed()))
    }
}

/// The newest modification time in a tree (cheap enough every few seconds: opened items are what
/// a person works on, not whole disks).
fn newest_change(item: &Path) -> Option<SystemTime> {
    let mut newest = None::<SystemTime>;
    let mut stack = vec![item.to_path_buf()];
    let mut budget = 20_000;
    while let Some(p) = stack.pop() {
        budget -= 1;
        if budget == 0 {
            break;
        }
        let Ok(m) = std::fs::symlink_metadata(&p) else { continue };
        if let Ok(t) = m.modified() {
            newest = Some(newest.map_or(t, |n| n.max(t)));
        }
        if m.is_dir()
            && let Ok(rd) = std::fs::read_dir(&p)
        {
            stack.extend(rd.flatten().map(|e| e.path()));
        }
    }
    newest
}
