//! The undo/redo journal. Each record says what was done, with enough to reverse it.
//!
//! Undo and redo are one mechanism: take a record, run the job that reverses it, and push what
//! that job did onto the other stack. Undoing a copy trashes the copies (recorded as `Trashed`);
//! redoing it restores them from the Trash (whose reverse trashes them again), and so on.

use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Done {
    /// Items moved or renamed: `(from, to)`.
    Moved(Vec<(PathBuf, PathBuf)>),
    /// Items copied: `(source, created copy)`.
    Copied(Vec<(PathBuf, PathBuf)>),
    /// Items moved to the Trash: `(original path, path inside the Trash)`.
    Trashed(Vec<(PathBuf, PathBuf)>),
    /// Items brought back from the Trash: `(path inside the Trash, restored path)`.
    Restored(Vec<(PathBuf, PathBuf)>),
    /// A new, empty folder or file.
    Created { path: PathBuf, dir: bool },
}

impl Done {
    /// For the Edit menu: "Undo Move 3 items".
    pub fn label(&self) -> String {
        let n = |len: usize| if len == 1 { "1 item".to_string() } else { format!("{len} items") };
        match self {
            Done::Moved(v) if v.len() == 1 && v[0].0.parent() == v[0].1.parent() => "Rename".into(),
            Done::Moved(v) => format!("Move {}", n(v.len())),
            Done::Copied(v) => format!("Copy {}", n(v.len())),
            Done::Trashed(v) => format!("Trash {}", n(v.len())),
            Done::Restored(v) => format!("Restore {}", n(v.len())),
            Done::Created { dir: true, .. } => "New folder".into(),
            Done::Created { dir: false, .. } => "New file".into(),
        }
    }
}

const LIMIT: usize = 100;

#[derive(Debug, Default)]
pub struct UndoStack {
    undo: Vec<Done>,
    redo: Vec<Done>,
}

impl UndoStack {
    /// A new action by the user: redo history no longer applies.
    pub fn record(&mut self, done: Done) {
        self.redo.clear();
        self.push_undo(done);
    }

    /// The result of a redo goes back on the undo stack without clearing the rest of the redo stack.
    pub fn push_undo(&mut self, done: Done) {
        self.undo.push(done);
        if self.undo.len() > LIMIT {
            self.undo.remove(0);
        }
    }

    pub fn push_redo(&mut self, done: Done) {
        self.redo.push(done);
    }

    pub fn take_undo(&mut self) -> Option<Done> {
        self.undo.pop()
    }

    pub fn take_redo(&mut self) -> Option<Done> {
        self.redo.pop()
    }

    pub fn peek_undo(&self) -> Option<&Done> {
        self.undo.last()
    }

    pub fn peek_redo(&self) -> Option<&Done> {
        self.redo.last()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_clears_redo() {
        let mut s = UndoStack::default();
        s.record(Done::Created { path: "/a".into(), dir: true });
        let d = s.take_undo().unwrap();
        s.push_redo(d);
        assert!(s.peek_redo().is_some());
        s.record(Done::Created { path: "/b".into(), dir: false });
        assert!(s.peek_redo().is_none());
    }

    #[test]
    fn labels() {
        assert_eq!(Done::Moved(vec![("/d/a".into(), "/d/b".into())]).label(), "Rename");
        assert_eq!(Done::Moved(vec![("/d/a".into(), "/e/a".into())]).label(), "Move 1 item");
        assert_eq!(Done::Trashed(vec![]).label(), "Trash 0 items");
    }
}
