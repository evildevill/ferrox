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
    Ready(TextureHandle),
    Failed,
}

/// Thumbnails for the grid view, made on a small pool of threads. Requests are served newest
/// first, so what is on screen now comes before what was scrolled past.
pub struct Thumbnails {
    ctx: egui::Context,
    cache: HashMap<PathBuf, (Thumb, u64)>,
    queue: Arc<(Mutex<Vec<PathBuf>>, Condvar)>,
    done: Receiver<(PathBuf, Option<ColorImage>)>,
    frame: u64,
}

const SIZE: u32 = 256;
const QUEUE_LIMIT: usize = 512;
const CACHE_LIMIT: usize = 1500;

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
                        let img = ferrox_fs::thumbs::thumbnail(&path, SIZE).map(|i| to_color_image(&i));
                        if tx.send((path, img)).is_err() {
                            return;
                        }
                        ctx.request_repaint();
                    }
                })
                .expect("spawning a thumbnail thread");
        }
        Thumbnails { ctx: ctx.clone(), cache: HashMap::new(), queue, done: rx, frame: 0 }
    }

    /// The thumbnail if it is ready; otherwise asks for it and returns `None` this frame.
    pub fn get(&mut self, path: &Path) -> Option<&TextureHandle> {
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
        for (path, img) in self.done.try_iter() {
            let thumb = match img {
                Some(img) => Thumb::Ready(self.ctx.load_texture(path.to_string_lossy(), img, TextureOptions::LINEAR)),
                None => Thumb::Failed,
            };
            if let Some(slot) = self.cache.get_mut(&path) {
                slot.0 = thumb;
            }
        }
        if self.cache.len() > CACHE_LIMIT {
            let mut ages: Vec<(u64, PathBuf)> = self.cache.iter().map(|(p, (_, used))| (*used, p.clone())).collect();
            ages.sort_unstable_by_key(|(used, _)| *used);
            for (_, p) in ages.into_iter().take(CACHE_LIMIT / 4) {
                self.cache.remove(&p);
            }
        }
    }

    /// Forget a file's thumbnail (it changed on disk).
    pub fn invalidate_dir(&mut self, dir: &Path) {
        self.cache.retain(|p, _| p.parent() != Some(dir));
    }
}
