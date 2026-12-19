//! Back/forward history of one pane.

use std::path::PathBuf;

/// Where a pane is. The Trash is its own place so it can list `.trashinfo` metadata; an archive
/// is browsed like a folder, read-only.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Location {
    Dir(PathBuf),
    Trash,
    /// Inside the archive `file`, in its folder `inner` (`""` at the top, `docs/old` below).
    Archive {
        file: PathBuf,
        inner: String,
    },
}

impl Location {
    pub fn dir(&self) -> Option<&PathBuf> {
        match self {
            Location::Dir(p) => Some(p),
            Location::Trash | Location::Archive { .. } => None,
        }
    }

    /// The path this place shows as: an archive's folders as if the archive were one
    /// (`/home/me/a.zip/docs`).
    pub fn shown_path(&self) -> Option<PathBuf> {
        match self {
            Location::Dir(p) => Some(p.clone()),
            Location::Trash => None,
            Location::Archive { file, inner } if inner.is_empty() => Some(file.clone()),
            Location::Archive { file, inner } => Some(file.join(inner)),
        }
    }

    pub fn title(&self) -> String {
        match self {
            Location::Trash => "Trash".into(),
            Location::Archive { file, inner } => match inner.rsplit('/').next().filter(|n| !n.is_empty()) {
                Some(n) => n.to_string(),
                None => file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            },
            Location::Dir(p) => match p.file_name() {
                Some(n) => n.to_string_lossy().into_owned(),
                None => "/".into(),
            },
        }
    }
}

const LIMIT: usize = 200;

#[derive(Debug, Clone)]
pub struct History {
    back: Vec<Location>,
    forward: Vec<Location>,
}

impl History {
    pub fn new() -> Self {
        History { back: Vec::new(), forward: Vec::new() }
    }

    /// Records leaving `from` for a new place: forward history is dropped, as in a browser.
    pub fn push(&mut self, from: Location) {
        if self.back.last() != Some(&from) {
            self.back.push(from);
            if self.back.len() > LIMIT {
                self.back.remove(0);
            }
        }
        self.forward.clear();
    }

    pub fn back(&mut self, current: Location) -> Option<Location> {
        let to = self.back.pop()?;
        self.forward.push(current);
        Some(to)
    }

    pub fn forward(&mut self, current: Location) -> Option<Location> {
        let to = self.forward.pop()?;
        self.back.push(current);
        Some(to)
    }

    pub fn can_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub fn can_forward(&self) -> bool {
        !self.forward.is_empty()
    }
}

impl Default for History {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(p: &str) -> Location {
        Location::Dir(p.into())
    }

    #[test]
    fn back_and_forward() {
        let mut h = History::new();
        h.push(d("/a"));
        h.push(d("/b"));
        assert_eq!(h.back(d("/c")), Some(d("/b")));
        assert_eq!(h.back(d("/b")), Some(d("/a")));
        assert!(!h.can_back());
        assert_eq!(h.forward(d("/a")), Some(d("/b")));
        h.push(d("/b"));
        assert!(!h.can_forward());
    }

    #[test]
    fn titles() {
        assert_eq!(d("/").title(), "/");
        assert_eq!(d("/home/me").title(), "me");
        assert_eq!(Location::Trash.title(), "Trash");
    }
}
