//! The app's side of file operations: running jobs, their conflict questions, and feeding what
//! they did into the undo journal.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use eframe::egui;
use ferrox_core::undo::UndoStack;
use ferrox_fs::jobs::{self, Conflict, JobEvent, JobHandle, JobSpec};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    User,
    Undo,
    Redo,
}

pub struct Running {
    pub handle: JobHandle,
    origin: Origin,
    started: std::time::Instant,
    /// The paths it reads or writes, to tell whether a device is in use.
    touches: Vec<PathBuf>,
}

impl Running {
    /// Short jobs don't flash a progress bar.
    pub fn worth_showing(&self) -> bool {
        self.started.elapsed().as_millis() > 300
    }
}

/// What finished jobs report back to the app this frame.
#[derive(Default)]
pub struct Finished {
    pub touched: Vec<PathBuf>,
    pub messages: Vec<String>,
    /// Where newly created items are, so the view can select them.
    pub created: Vec<PathBuf>,
    /// Files taken out of an archive to be opened.
    pub open: Vec<PathBuf>,
    /// Jobs that stopped for an archive's password.
    pub passwords: Vec<ferrox_fs::jobs::PasswordAsk>,
}

#[derive(Default)]
pub struct JobCenter {
    next_id: u64,
    pub running: Vec<Running>,
    pub conflicts: VecDeque<Conflict>,
    pub undo: UndoStack,
}

impl JobCenter {
    pub fn start(&mut self, ctx: &egui::Context, spec: JobSpec, origin: Origin) {
        let empty = match &spec {
            JobSpec::Transfer { pairs, .. } => pairs.is_empty(),
            JobSpec::Trash(v) | JobSpec::Restore(v) | JobSpec::Delete(v) => v.is_empty(),
            JobSpec::Lock { paths, .. } | JobSpec::Unlock { paths, .. } => paths.is_empty(),
            _ => false,
        };
        if empty {
            return;
        }
        let touches = match &spec {
            JobSpec::Transfer { pairs, .. } => pairs.iter().flat_map(|(a, b)| [a.clone(), b.clone()]).collect(),
            JobSpec::Trash(v) | JobSpec::Restore(v) | JobSpec::Delete(v) => v.clone(),
            JobSpec::Lock { paths, .. } | JobSpec::Unlock { paths, .. } => paths.clone(),
            JobSpec::Create { path, .. } => vec![path.clone()],
            JobSpec::EmptyTrash => Vec::new(),
            JobSpec::Extract { archive, dest, .. } => vec![archive.clone(), dest.clone()],
            JobSpec::Compress { sources, dest, .. } => sources.iter().cloned().chain([dest.clone()]).collect(),
        };
        self.next_id += 1;
        let c = ctx.clone();
        let handle = jobs::start(self.next_id, spec, move || c.request_repaint());
        self.running.push(Running { handle, origin, started: std::time::Instant::now(), touches });
    }

    pub fn undo(&mut self, ctx: &egui::Context) -> Option<String> {
        let done = self.undo.take_undo()?;
        let label = done.label();
        self.start(ctx, JobSpec::reversing(&done), Origin::Undo);
        Some(format!("Undo: {label}"))
    }

    pub fn redo(&mut self, ctx: &egui::Context) -> Option<String> {
        let done = self.undo.take_redo()?;
        let label = done.label();
        self.start(ctx, JobSpec::reversing(&done), Origin::Redo);
        Some(format!("Redo: {label}"))
    }

    pub fn pump(&mut self) -> Finished {
        let mut out = Finished::default();
        let mut i = 0;
        while i < self.running.len() {
            let mut finished = None;
            for ev in self.running[i].handle.events.try_iter() {
                match ev {
                    JobEvent::Conflict(c) => self.conflicts.push_back(c),
                    JobEvent::Finished(o) => finished = Some(o),
                }
            }
            let Some(outcome) = finished else {
                i += 1;
                continue;
            };
            let job = self.running.remove(i);
            if let Some(done) = outcome.done {
                use ferrox_core::undo::Done;
                match &done {
                    Done::Copied(v) | Done::Moved(v) | Done::Restored(v) => out.created.extend(v.iter().map(|(_, to)| to.clone())),
                    Done::Created { path, .. } => out.created.push(path.clone()),
                    Done::Trashed(_) => {}
                }
                match job.origin {
                    Origin::User => self.undo.record(done),
                    Origin::Undo => self.undo.push_redo(done),
                    Origin::Redo => self.undo.push_undo(done),
                }
            }
            out.touched.extend(outcome.touched);
            if outcome.open {
                out.open.extend(outcome.created);
            } else {
                out.created.extend(outcome.created);
            }
            out.passwords.extend(outcome.password);
            if outcome.cancelled {
                out.messages.push(format!("{} — cancelled", job.handle.title));
            }
            match outcome.errors.as_slice() {
                [] => {}
                [(p, e)] => out.messages.push(format!("{}: {e}", p.display())),
                [(p, e), rest @ ..] => out.messages.push(format!("{}: {e} (and {} more problems)", p.display(), rest.len())),
            }
        }
        out
    }

    /// Whether a running job reads or writes anything under `root`.
    pub fn busy_under(&self, root: &Path) -> bool {
        self.running.iter().any(|r| r.touches.iter().any(|p| p.starts_with(root)))
    }

    pub fn busy(&self) -> bool {
        !self.running.is_empty()
    }
}
