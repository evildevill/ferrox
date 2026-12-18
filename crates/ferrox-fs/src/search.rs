//! Recursive name search: streams matches in batches, stops on cancel, never follows links
//! into folders (no loops) and skips the kernel's virtual file systems.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crossbeam_channel::Sender;
use ferrox_core::Entry;
use ferrox_core::filter::NameFilter;

use crate::listing;

pub enum SearchEvent {
    Found(Vec<Entry>),
    Done { scanned: u64 },
}

const SKIP: [&str; 4] = ["/proc", "/sys", "/dev", "/run"];
const MAX_RESULTS: usize = 20_000;

pub struct SearchHandle {
    cancel: Arc<AtomicBool>,
}

impl SearchHandle {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Drop for SearchHandle {
    fn drop(&mut self) {
        self.cancel();
    }
}

pub fn start(root: PathBuf, query: &str, show_hidden: bool, tx: Sender<SearchEvent>, wake: impl Fn() + Send + 'static) -> SearchHandle {
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    let filter = NameFilter::new(query);
    std::thread::Builder::new()
        .name("ferrox-search".into())
        .spawn(move || {
            let mut batch = Vec::new();
            let mut last = Instant::now();
            let (mut scanned, mut found) = (0u64, 0usize);
            let mut stack = vec![root];
            while let Some(dir) = stack.pop() {
                if flag.load(Ordering::Relaxed) || found >= MAX_RESULTS {
                    break;
                }
                let Ok(rd) = std::fs::read_dir(&dir) else { continue };
                for item in rd.flatten() {
                    scanned += 1;
                    let name = item.file_name();
                    let name = name.to_string_lossy();
                    if !show_hidden && name.starts_with('.') {
                        continue;
                    }
                    let path = item.path();
                    let is_real_dir = item.file_type().map(|t| t.is_dir()).unwrap_or(false);
                    if is_real_dir && !SKIP.iter().any(|s| path == Path::new(s)) {
                        stack.push(path.clone());
                    }
                    if filter.matches(&name)
                        && let Some(e) = listing::entry_from(&path)
                    {
                        batch.push(e);
                        found += 1;
                    }
                }
                // Send a few times a second, not per match: the UI re-sorts on every batch.
                if !batch.is_empty() && last.elapsed() > Duration::from_millis(120) {
                    let _ = tx.send(SearchEvent::Found(std::mem::take(&mut batch)));
                    wake();
                    last = Instant::now();
                }
            }
            if !batch.is_empty() {
                let _ = tx.send(SearchEvent::Found(batch));
            }
            let _ = tx.send(SearchEvent::Done { scanned });
            wake();
        })
        .expect("spawning the search thread");
    SearchHandle { cancel }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    #[test]
    fn finds_nested_matches() {
        let t = TempDir::new("search");
        std::fs::create_dir_all(t.path().join("a/b/.hidden")).unwrap();
        std::fs::write(t.path().join("a/b/report.txt"), "").unwrap();
        std::fs::write(t.path().join("a/b/.hidden/report2.txt"), "").unwrap();
        std::fs::write(t.path().join("other.md"), "").unwrap();
        let (tx, rx) = crossbeam_channel::unbounded();
        let _h = start(t.path().to_path_buf(), "report", false, tx, || {});
        let mut names = Vec::new();
        for ev in rx.iter() {
            match ev {
                SearchEvent::Found(v) => names.extend(v.into_iter().map(|e| e.name)),
                SearchEvent::Done { .. } => break,
            }
        }
        assert_eq!(names, ["report.txt"]);
    }
}
