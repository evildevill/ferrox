//! Background work for the UI: one-shot tasks and the thumbnail pool. Results come back over
//! channels and wake the window with `request_repaint`; the UI thread never waits.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};

use crossbeam_channel::{Receiver, Sender, unbounded};
use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};

/// Runs `f` on its own thread; the receiver gets the result once.
pub fn spawn<T: Send + 'static>(ctx: &egui::Context, f: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
    let (tx, rx) = crossbeam_channel::bounded(1);
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let _ = tx.send(f());
        ctx.request_repaint();
    });
    rx
}

pub fn to_color_image(img: &image::RgbaImage) -> ColorImage {
    ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw())
}

enum Thumb {
    Pending,
    Ready(Preview),
    Failed,
}

/// What a file's tile shows in place of its icon.
#[derive(Clone)]
pub enum Preview {
    /// A picture: the image itself, a PDF's first page, a video frame, an album cover...
    Image(TextureHandle),
    /// The opening lines of a text file or an office document, shown as a page.
    Text(Arc<str>),
}

enum Made {
    Image(ColorImage),
    Text(String),
}

fn image_bytes(t: &Thumb) -> usize {
    match t {
        Thumb::Ready(Preview::Image(t)) => t.resolution()[0] * t.resolution()[1] * 4,
        _ => 0,
    }
}

/// Lines and columns of text a page preview can show.
const PAGE_LINES: usize = 24;
const PAGE_COLUMNS: usize = 90;

/// Makes the preview of one file, on a worker thread.
fn make(path: &Path) -> Option<Made> {
    use ferrox_core::FileKind::*;
    let name = path.file_name()?.to_string_lossy();
    let kind = ferrox_core::FileKind::from_name(&name);
    // Only regular files: reading a pipe or a device would never finish.
    if matches!(kind, Folder | Locked | Archive | DiskImage | Executable) || !std::fs::metadata(path).is_ok_and(|m| m.is_file()) {
        return None;
    }
    if let Some(img) = ferrox_fs::thumbs::thumbnail(path, SIZE) {
        return Some(Made::Image(to_color_image(&img)));
    }
    let text = match kind {
        Text | Code | Other if std::fs::metadata(path).is_ok_and(|m| m.len() <= 64 << 20) => ferrox_fs::preview::read_text(path, 4096),
        Document | Spreadsheet | Presentation => ferrox_fs::preview::document_text(path, 4096),
        _ => None,
    }?;
    page_text(&text).map(Made::Text)
}

/// The first lines of `text` that fit a page: tabs as spaces, no control characters, no blank top.
fn page_text(text: &str) -> Option<String> {
    let lines: Vec<String> = text
        .lines()
        .skip_while(|l| l.trim().is_empty())
        .take(PAGE_LINES)
        .map(|l| l.replace('\t', "    ").chars().filter(|c| !c.is_control()).take(PAGE_COLUMNS).collect::<String>().trim_end().to_string())
        .collect();
    let out = lines.join("\n");
    (!out.trim().is_empty()).then_some(out)
}

/// Thumbnails for the grid view, made on a small pool of threads. Requests are served newest
/// first, so what is on screen now comes before what was scrolled past.
pub struct Thumbnails {
    ctx: egui::Context,
    cache: HashMap<PathBuf, (Thumb, u64)>,
    queue: Arc<(Mutex<Vec<PathBuf>>, Condvar)>,
    done: Receiver<(PathBuf, Option<Made>)>,
    frame: u64,
    /// Pixel bytes of the pictures in `cache` (they live on the GPU).
    bytes: usize,
}

const SIZE: u32 = 256;
const QUEUE_LIMIT: usize = 512;
const CACHE_LIMIT: usize = 1500;
/// At most this much picture memory is kept: about 400 full-size thumbnails.
const BYTE_LIMIT: usize = 96 << 20;
const UPLOAD_BUDGET: std::time::Duration = std::time::Duration::from_millis(3);

impl Thumbnails {
    pub fn new(ctx: &egui::Context) -> Self {
        let queue: Arc<(Mutex<Vec<PathBuf>>, Condvar)> = Arc::default();
        let (tx, rx) = unbounded();
        let threads = std::thread::available_parallelism().map(|n| n.get().clamp(2, 4)).unwrap_or(2);
        for i in 0..threads {
            let (queue, tx, ctx): (_, Sender<_>, _) = (queue.clone(), tx.clone(), ctx.clone());
            std::thread::Builder::new()
                .name(format!("ferrox-thumbs-{i}"))
                .spawn(move || {
                    loop {
                        let path = {
                            let (lock, cv) = &*queue;
                            let mut q = lock.lock().unwrap();
                            while q.is_empty() {
                                q = cv.wait(q).unwrap();
                            }
                            q.pop().unwrap()
                        };
                        let made = make(&path);
                        if tx.send((path, made)).is_err() {
                            return;
                        }
                        ctx.request_repaint();
                    }
                })
                .expect("spawning a thumbnail thread");
        }
        Thumbnails { ctx: ctx.clone(), cache: HashMap::new(), queue, done: rx, frame: 0, bytes: 0 }
    }

    /// The thumbnail if it is ready, without asking for it.
    pub fn peek(&self, path: &Path) -> Option<&Preview> {
        match self.cache.get(path) {
            Some((Thumb::Ready(t), _)) => Some(t),
            _ => None,
        }
    }

    /// The thumbnail if it is ready; otherwise asks for it and returns `None` this frame.
    pub fn get(&mut self, path: &Path) -> Option<&Preview> {
        let frame = self.frame;
        if !self.cache.contains_key(path) {
            self.cache.insert(path.to_path_buf(), (Thumb::Pending, frame));
            let (lock, cv) = &*self.queue;
            let mut q = lock.lock().unwrap();
            q.push(path.to_path_buf());
            if q.len() > QUEUE_LIMIT {
                // Far off screen by now; it will be asked again if it comes back into view.
                let excess = q.len() - QUEUE_LIMIT;
                let dropped: Vec<PathBuf> = q.drain(..excess).collect();
                for d in dropped {
                    self.cache.remove(&d);
                }
            }
            cv.notify_one();
        }
        let (thumb, used) = self.cache.get_mut(path)?;
        *used = frame;
        match thumb {
            Thumb::Ready(t) => Some(t),
            _ => None,
        }
    }

    /// Call once per frame: uploads finished thumbnails and evicts the least recently used.
    pub fn pump(&mut self) {
        self.frame += 1;
        // Upload what finished, but only a few milliseconds' worth a frame: a folder of photos
        // finishing at once would otherwise stall one frame for tens of milliseconds.
        let start = std::time::Instant::now();
        while start.elapsed() < UPLOAD_BUDGET {
            let Ok((path, made)) = self.done.try_recv() else { break };
            // Scrolled away and forgotten meanwhile: nothing to upload.
            let Some(slot) = self.cache.get_mut(&path) else { continue };
            slot.0 = match made {
                Some(Made::Image(img)) => {
                    self.bytes += img.width() * img.height() * 4;
                    Thumb::Ready(Preview::Image(self.ctx.load_texture(path.to_string_lossy(), img, TextureOptions::LINEAR)))
                }
                Some(Made::Text(t)) => Thumb::Ready(Preview::Text(t.into())),
                None => Thumb::Failed,
            };
        }
        if !self.done.is_empty() {
            self.ctx.request_repaint();
        }
        if self.cache.len() > CACHE_LIMIT || self.bytes > BYTE_LIMIT {
            self.evict();
        }
    }

    /// Forgets the least recently shown thumbnails until a quarter under the limits; never the
    /// ones on screen now.
    fn evict(&mut self) {
        let mut ages: Vec<(u64, PathBuf)> =
            self.cache.iter().filter(|(_, (_, used))| *used + 1 < self.frame).map(|(p, (_, used))| (*used, p.clone())).collect();
        ages.sort_unstable_by_key(|(used, _)| *used);
        for (_, p) in ages {
            if self.cache.len() <= CACHE_LIMIT * 3 / 4 && self.bytes <= BYTE_LIMIT * 3 / 4 {
                break;
            }
            if let Some((t, _)) = self.cache.remove(&p) {
                self.bytes = self.bytes.saturating_sub(image_bytes(&t));
            }
        }
    }

    /// Forget a file's thumbnail (it changed on disk).
    pub fn invalidate_dir(&mut self, dir: &Path) {
        self.cache.retain(|p, _| p.parent() != Some(dir));
        self.bytes = self.cache.values().map(|(t, _)| image_bytes(t)).sum();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn page_text_skips_the_blank_top_and_cuts_long_lines() {
        let t = format!("\n\n\tfn main() {{}}\n{}\n", "x".repeat(200));
        let page = super::page_text(&t).unwrap();
        assert_eq!(page.lines().next(), Some("    fn main() {}"));
        assert_eq!(page.lines().nth(1).unwrap().len(), super::PAGE_COLUMNS);
        assert!(super::page_text(" \n\t\n").is_none());
    }
}
