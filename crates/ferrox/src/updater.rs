//! The update check, download and install, run on threads of their own, as a small state machine
//! the window polls. The window shows it in two places: a card in the corner when a new version
//! is found (`ui::update`), and the About page.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use crossbeam_channel::Receiver;
use eframe::egui;
use ferrox_fs::update::{self, Asset, Install, Progress, Release, Version};

/// Checked at most this often on its own.
const EVERY: i64 = 20 * 60 * 60;

/// Seconds since the epoch.
pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// A release newer than this one, and the package for this install.
#[derive(Clone)]
pub struct Found {
    pub release: Release,
    pub install: Install,
    pub asset: Option<Asset>,
}

pub enum State {
    Idle,
    Checking(Receiver<Result<Option<Found>, String>>),
    UpToDate,
    Available(Found),
    Downloading {
        found: Found,
        progress: Arc<Progress>,
        done: Receiver<Result<PathBuf, String>>,
    },
    Ready {
        found: Found,
        file: PathBuf,
    },
    Installing {
        found: Found,
        file: PathBuf,
        done: Receiver<Result<Option<PathBuf>, String>>,
    },
    /// Installed: start this to run the new version (none: a portable download, to unpack).
    Installed {
        found: Found,
        file: PathBuf,
        restart: Option<PathBuf>,
    },
    Failed {
        found: Option<Found>,
        message: String,
    },
}

/// What a check found, for the app to remember (the time) and show (the card).
pub enum Event {
    Checked { newer: Option<Version>, asked: bool },
}

pub struct Updater {
    pub state: State,
    /// The user asked (the About page's button): say so even when nothing is newer.
    asked: bool,
    /// The corner card is out of the way for this run.
    pub dismissed: bool,
}

impl Default for Updater {
    fn default() -> Self {
        Updater { state: State::Idle, asked: false, dismissed: false }
    }
}

impl Updater {
    /// Whether it is time for the daily look (and this is a copy that should look on its own).
    pub fn due(settings: &ferrox_core::Settings) -> bool {
        let now = now();
        settings.check_updates
            && now - settings.update_checked_at >= EVERY
            && std::env::var_os("FERROX_SCREENSHOT").is_none()
            && std::env::var_os("FERROX_NO_UPDATE_CHECK").is_none()
            && !update::is_dev_build()
    }

    pub fn busy(&self) -> bool {
        matches!(self.state, State::Checking(_) | State::Downloading { .. } | State::Installing { .. })
    }

    /// Looks for a newer release. `asked`: the user pressed the button.
    pub fn check(&mut self, ctx: &egui::Context, asked: bool) {
        if self.busy() {
            return;
        }
        self.asked = asked;
        let (tx, rx) = crossbeam_channel::bounded(1);
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("ferrox-update-check".into())
            .spawn(move || {
                let result = update::latest().map(|release| {
                    (release.version > Version::current()).then(|| {
                        let install = update::detect();
                        let asset = update::asset_for(&install, &release).cloned();
                        Found { release, install, asset }
                    })
                });
                let _ = tx.send(result);
                ctx.request_repaint();
            })
            .expect("spawning the update check");
        self.state = State::Checking(rx);
    }

    /// Downloads the package for this install.
    pub fn download(&mut self, ctx: &egui::Context) {
        let found = match &self.state {
            State::Available(f) => f.clone(),
            State::Failed { found: Some(f), .. } => f.clone(),
            _ => return,
        };
        let Some(asset) = found.asset.clone() else { return };
        let progress = Arc::new(Progress::default());
        let (tx, rx) = crossbeam_channel::bounded(1);
        let (p, release, dir, ctx) = (progress.clone(), found.release.clone(), update::download_dir(&found.install), ctx.clone());
        std::thread::Builder::new()
            .name("ferrox-update-download".into())
            .spawn(move || {
                let _ = tx.send(update::download(&release, &asset, &dir, &p));
                ctx.request_repaint();
            })
            .expect("spawning the update download");
        self.dismissed = false;
        self.state = State::Downloading { found, progress, done: rx };
    }

    pub fn cancel(&mut self) {
        if let State::Downloading { progress, .. } = &self.state {
            progress.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Installs the downloaded package (asking for the password, for a system package).
    pub fn install(&mut self, ctx: &egui::Context) {
        let State::Ready { found, file } = &self.state else { return };
        let (found, file) = (found.clone(), file.clone());
        let (tx, rx) = crossbeam_channel::bounded(1);
        let (install, f, ctx) = (found.install.clone(), file.clone(), ctx.clone());
        std::thread::Builder::new()
            .name("ferrox-update-install".into())
            .spawn(move || {
                let _ = tx.send(update::install(&install, &f));
                ctx.request_repaint();
            })
            .expect("spawning the update install");
        self.state = State::Installing { found, file, done: rx };
    }

    /// Moves on when a thread is done.
    pub fn poll(&mut self, ctx: &egui::Context) -> Option<Event> {
        let next = match &mut self.state {
            State::Checking(rx) => match rx.try_recv().ok()? {
                Ok(Some(found)) => State::Available(found),
                Ok(None) => State::UpToDate,
                Err(message) => State::Failed { found: None, message },
            },
            State::Downloading { found, progress, done } => match done.try_recv() {
                Ok(Ok(file)) => State::Ready { found: found.clone(), file },
                Ok(Err(message)) if message == "Cancelled" => State::Available(found.clone()),
                Ok(Err(message)) => State::Failed { found: Some(found.clone()), message },
                Err(_) => {
                    let _ = progress;
                    ctx.request_repaint_after(Duration::from_millis(120));
                    return None;
                }
            },
            State::Installing { found, file, done } => match done.try_recv().ok()? {
                Ok(restart) => State::Installed { found: found.clone(), file: file.clone(), restart },
                Err(message) if message == "Cancelled" => State::Ready { found: found.clone(), file: file.clone() },
                Err(message) => State::Failed { found: Some(found.clone()), message },
            },
            _ => return None,
        };
        let event = match (&self.state, &next) {
            (State::Checking(_), State::Available(f)) => Some(Event::Checked { newer: Some(f.release.version), asked: self.asked }),
            (State::Checking(_), State::UpToDate | State::Failed { .. }) => Some(Event::Checked { newer: None, asked: self.asked }),
            _ => None,
        };
        self.state = next;
        event
    }

    /// The newer version, while there is one to act on.
    pub fn found(&self) -> Option<&Found> {
        match &self.state {
            State::Available(f) | State::Ready { found: f, .. } | State::Installed { found: f, .. } => Some(f),
            State::Downloading { found, .. } | State::Installing { found, .. } => Some(found),
            State::Failed { found, .. } => found.as_ref(),
            _ => None,
        }
    }
}

impl Drop for Updater {
    /// Quitting mid-download: stop it, and give it a moment to remove its partial file.
    fn drop(&mut self) {
        if let State::Downloading { progress, done, .. } = &self.state {
            progress.cancel.store(true, Ordering::Relaxed);
            let _ = done.recv_timeout(Duration::from_secs(2));
        }
    }
}

/// Starts `program` (the new version) on `dir`, for the window to close after.
pub fn relaunch(program: &std::path::Path, dir: Option<&std::path::Path>) -> std::io::Result<()> {
    let mut cmd = std::process::Command::new(program);
    if let Some(d) = dir {
        cmd.arg(d);
    }
    // Its own session: it must outlive this process.
    use std::os::unix::process::CommandExt;
    cmd.process_group(0);
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    cmd.spawn().map(|_| ())
}
