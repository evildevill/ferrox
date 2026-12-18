//! Reading a folder.

use std::fs;
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;
use std::time::UNIX_EPOCH;

use ferrox_core::{Entry, EntryKind};

/// Lists `dir`, hidden items included (the view filters them, so toggling needs no re-read).
/// Items that vanish or can't be read mid-listing are skipped rather than failing the folder.
pub fn list_dir(dir: &Path) -> io::Result<Vec<Entry>> {
    let mut out = Vec::new();
    for item in fs::read_dir(dir)? {
        let Ok(item) = item else { continue };
        if let Some(e) = entry_from(&item.path()) {
            out.push(e);
        }
    }
    Ok(out)
}

/// One entry from its path (`lstat`, then `stat` through a link to learn where it points).
pub fn entry_from(path: &Path) -> Option<Entry> {
    let name = path.file_name()?.to_string_lossy().into_owned();
    let meta = fs::symlink_metadata(path).ok()?;
    let ft = meta.file_type();
    let (kind, size, meta) = if ft.is_symlink() {
        match fs::metadata(path) {
            Ok(target) => {
                let to_dir = target.is_dir();
                let size = if to_dir { 0 } else { target.len() };
                (EntryKind::Symlink { to_dir, broken: false }, size, target)
            }
            Err(_) => (EntryKind::Symlink { to_dir: false, broken: true }, 0, meta),
        }
    } else if ft.is_dir() {
        (EntryKind::Dir, 0, meta)
    } else if ft.is_file() {
        let len = meta.len();
        (EntryKind::File, len, meta)
    } else {
        (EntryKind::Special, 0, meta)
    };
    let modified_ms = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64).unwrap_or(0);
    Some(Entry::new(name, path.to_path_buf(), kind, size, modified_ms, meta.permissions().mode() & 0o7777))
}

/// Owner and group ids, for the properties dialog.
pub fn owner_ids(path: &Path) -> Option<(u32, u32)> {
    fs::symlink_metadata(path).ok().map(|m| (m.uid(), m.gid()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    #[test]
    fn lists_kinds() {
        let t = TempDir::new("listing");
        fs::create_dir(t.path().join("sub")).unwrap();
        fs::write(t.path().join("a.txt"), b"hello").unwrap();
        std::os::unix::fs::symlink(t.path().join("sub"), t.path().join("link")).unwrap();
        std::os::unix::fs::symlink(t.path().join("gone"), t.path().join("dead")).unwrap();

        let mut v = list_dir(t.path()).unwrap();
        v.sort_by(|a, b| a.name.cmp(&b.name));
        let names: Vec<_> = v.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["a.txt", "dead", "link", "sub"]);
        assert_eq!(v[0].size, 5);
        assert_eq!(v[1].kind, EntryKind::Symlink { to_dir: false, broken: true });
        assert!(v[2].is_dir() && v[2].is_symlink());
        assert_eq!(v[3].kind, EntryKind::Dir);
    }
}
