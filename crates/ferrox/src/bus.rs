//! "Show in folder" for other apps, on Ferrox's side: holds the `org.freedesktop.FileManager1`
//! service while Ferrox is the default file manager, and hands what other apps ask for to the
//! window. The bus answers on its own thread; the window picks the requests up each frame.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender};
use eframe::egui;
use ferrox_fs::default_app;
use ferrox_fs::file_manager1::{self as fm1, Request};

pub struct ShowInFolder {
    tx: Sender<Request>,
    rx: Receiver<Request>,
    /// The window's context, once there is one, to wake it when a request comes.
    ctx: Arc<OnceLock<egui::Context>>,
    handle: Arc<Mutex<Option<fm1::Handle>>>,
}

impl Default for ShowInFolder {
    fn default() -> Self {
        let (tx, rx) = crossbeam_channel::unbounded();
        ShowInFolder { tx, rx, ctx: Arc::default(), handle: Arc::default() }
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl ShowInFolder {
    fn sink(&self) -> impl Fn(Request) + Send + Sync + 'static {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        move |r| {
            let _ = tx.send(r);
            if let Some(c) = ctx.get() {
                c.request_repaint();
            }
        }
    }

    /// Started by the bus for a call: takes the service before the window exists and waits a
    /// moment for that call, so the window opens where it should rather than at Home first.
    pub fn serve_now(&self, wait: Duration) -> Option<Request> {
        match fm1::serve(self.sink()) {
            Ok(h) => *lock(&self.handle) = Some(h),
            Err(e) => {
                log::warn!("{e}");
                return None;
            }
        }
        self.rx.recv_timeout(wait).ok()
    }

    /// Once the window exists: takes the service if Ferrox is the default file manager (asking
    /// takes a moment, so off this thread), putting its activation file back if it went missing.
    pub fn start(&self, ctx: &egui::Context) {
        let _ = self.ctx.set(ctx.clone());
        if lock(&self.handle).is_some() || std::env::var_os("FERROX_NO_DBUS").is_some() {
            return;
        }
        let handle = self.handle.clone();
        let sink = self.sink();
        std::thread::spawn(move || {
            if !default_app::is_default() {
                return;
            }
            if !ferrox_fs::update::is_dev_build()
                && let Some(exe) = default_app::this_program()
                && default_app::repair_service(&exe)
            {
                log::info!("Put back the activation file for \"Show in folder\"");
            }
            serve_into(&handle, sink);
        });
    }

    /// Takes the service now (Ferrox was just made the default), off this thread.
    pub fn take_service(&self) {
        let handle = self.handle.clone();
        let sink = self.sink();
        if lock(&handle).is_some() {
            return;
        }
        std::thread::spawn(move || serve_into(&handle, sink));
    }

    /// Gives the service up (Ferrox is no longer the default), off this thread: closing the
    /// connection waits on the bus.
    pub fn give_up(&self) {
        let old = lock(&self.handle).take();
        if old.is_some() {
            std::thread::spawn(move || drop(old));
        }
    }

    /// What other apps asked for since the last frame.
    pub fn requests(&self) -> Vec<Request> {
        self.rx.try_iter().collect()
    }
}

fn serve_into(handle: &Mutex<Option<fm1::Handle>>, sink: impl Fn(Request) + Send + Sync + 'static) {
    match fm1::serve(sink) {
        Ok(h) => {
            if !h.owner {
                log::info!("Another file manager answers \"Show in folder\" until it quits");
            }
            let mut slot = lock(handle);
            if slot.is_none() {
                *slot = Some(h);
            }
        }
        Err(e) => log::warn!("\"Show in folder\" is off: {e}"),
    }
}
