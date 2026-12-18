//! One item of a folder, as the views show it.

use std::path::PathBuf;

use crate::kind::FileKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EntryKind {
    Dir,
    File,
    /// A symbolic link; `to_dir` says whether it resolves to a folder (so it opens like one).
    Symlink {
        to_dir: bool,
        broken: bool,
    },
    /// Sockets, FIFOs, device nodes.
    Special,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub kind: EntryKind,
    /// Bytes; 0 for folders (their size is counted on demand, never while listing).
    pub size: u64,
    /// Unix milliseconds; 0 when unknown.
    pub modified_ms: i64,
    /// `st_mode` permission bits (0o7777).
    pub mode: u32,
    /// The file family derived from the name, computed once at listing time.
    pub file_kind: FileKind,
}

impl Entry {
    /// The name to show: a locked item's is its own, without the `.ferrox-lock` the file carries.
    pub fn display_name(&self) -> &str {
        if self.file_kind == FileKind::Locked {
            let ext = crate::kind::LOCKED_EXT;
            if let Some(stem) = self.name.strip_suffix(ext).and_then(|s| s.strip_suffix('.')).filter(|s| !s.is_empty()) {
                return stem;
            }
        }
        &self.name
    }

    pub fn new(name: String, path: PathBuf, kind: EntryKind, size: u64, modified_ms: i64, mode: u32) -> Self {
        let file_kind = if Self::kind_is_dir(kind) { FileKind::Folder } else { FileKind::from_name(&name) };
        Entry { name, path, kind, size, modified_ms, mode, file_kind }
    }

    fn kind_is_dir(kind: EntryKind) -> bool {
        matches!(kind, EntryKind::Dir | EntryKind::Symlink { to_dir: true, .. })
    }

    /// Opens like a folder (a folder, or a link to one).
    pub fn is_dir(&self) -> bool {
        Self::kind_is_dir(self.kind)
    }

    pub fn is_symlink(&self) -> bool {
        matches!(self.kind, EntryKind::Symlink { .. })
    }

    /// Dot-files are hidden on Linux; there is no attribute bit.
    pub fn is_hidden(&self) -> bool {
        self.name.starts_with('.')
    }

    /// Lower-case extension without the dot ("" for folders and dot-files like `.bashrc`).
    pub fn extension(&self) -> String {
        if self.is_dir() {
            return String::new();
        }
        crate::names::split_ext(&self.name).1.to_lowercase()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn locked_items_show_their_own_name() {
        let e = |name: &str| Entry::new(name.into(), PathBuf::from(name), EntryKind::File, 0, 0, 0o644);
        assert_eq!(e("report.pdf.ferrox-lock").display_name(), "report.pdf");
        assert_eq!(e("Locked-3f9a2c.ferrox-lock").display_name(), "Locked-3f9a2c");
        assert_eq!(e(".ferrox-lock").display_name(), ".ferrox-lock");
        assert_eq!(e("notes.txt").display_name(), "notes.txt");
    }

    use super::*;

    fn file(name: &str) -> Entry {
        Entry::new(name.into(), PathBuf::from(name), EntryKind::File, 1, 0, 0o644)
    }

    #[test]
    fn hidden_and_extension() {
        assert!(file(".bashrc").is_hidden());
        assert_eq!(file(".bashrc").extension(), "");
        assert_eq!(file("Photo.JPG").extension(), "jpg");
        assert_eq!(file("archive.tar.gz").extension(), "gz");
    }

    #[test]
    fn link_to_dir_is_a_folder() {
        let e = Entry::new("l".into(), "l".into(), EntryKind::Symlink { to_dir: true, broken: false }, 0, 0, 0);
        assert!(e.is_dir() && e.is_symlink());
        assert_eq!(e.file_kind, FileKind::Folder);
    }
}
