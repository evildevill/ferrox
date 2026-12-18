//! inotify watches on the folders that are open, so views follow changes made by other programs.

use std::collections::HashSet;
use std::path::PathBuf;

use crossbeam_channel::Sender;
use notify::{RecommendedWatcher, RecursiveMode, Watcher};

pub struct DirWatcher {
    inner: RecommendedWatcher,
    watched: HashSet<PathBuf>,
}

impl DirWatcher {
    /// Each event sends the folder that changed. Bursts are coalesced by the receiver.
    pub fn new(tx: Sender<PathBuf>, wake: impl Fn() + Send + 'static) -> Option<Self> {
        let handler = move |res: notify::Result<notify::Event>| {
            let Ok(ev) = res else { return };
            if matches!(ev.kind, notify::EventKind::Access(_)) {
                return;
            }
            for p in ev.paths {
                // Events name the child that changed; the open folder is its parent.
                if let Some(dir) = p.parent() {
                    let _ = tx.send(dir.to_path_buf());
                }
                let _ = tx.send(p);
            }
            wake();
        };
        match notify::recommended_watcher(handler) {
            Ok(inner) => Some(DirWatcher { inner, watched: HashSet::new() }),
            Err(e) => {
                log::warn!("live updates are off: {e}");
                None
            }
        }
    }

    /// Watches exactly `dirs` (adds the new ones, drops the rest).
    pub fn set(&mut self, dirs: impl IntoIterator<Item = PathBuf>) {
        let wanted: HashSet<PathBuf> = dirs.into_iter().collect();
        for gone in self.watched.difference(&wanted).cloned().collect::<Vec<_>>() {
            let _ = self.inner.unwatch(&gone);
            self.watched.remove(&gone);
        }
        for new in wanted {
            if !self.watched.contains(&new) {
                match self.inner.watch(&new, RecursiveMode::NonRecursive) {
                    Ok(()) => {
                        self.watched.insert(new);
                    }
                    Err(e) => log::debug!("can't watch {}: {e}", new.display()),
                }
            }
        }
    }
}
