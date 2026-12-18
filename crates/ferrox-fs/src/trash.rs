//! The freedesktop.org home Trash (`$XDG_DATA_HOME/Trash`), shared with Nautilus, Dolphin,
//! Thunar and `gio trash`.
//!
//! Items on another device are moved across into the home Trash (copy, then delete). The spec's
//! per-device `.Trash-$uid` folders are a roadmap item: they avoid that copy on big external drives.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use ferrox_core::trashinfo::TrashInfo;
use ferrox_core::{Entry, names};

use crate::{listing, sys};

#[derive(Debug, Clone)]
pub struct Trash {
    root: PathBuf,
}

#[derive(Debug, Clone)]
pub struct TrashedItem {
    /// The entry as it sits in `files/` (its name is the trash name, its date the deletion date).
    pub entry: Entry,
    pub original: PathBuf,
}

impl Trash {
    pub fn home() -> Self {
        let data = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| dirs::home_dir().map(|h| h.join(".local/share")))
            .unwrap_or_else(|| PathBuf::from("/tmp"));
        Trash { root: data.join("Trash") }
    }

    #[cfg(test)]
    pub fn at(root: PathBuf) -> Self {
        Trash { root }
    }

    pub fn files_dir(&self) -> PathBuf {
        self.root.join("files")
    }

    fn info_dir(&self) -> PathBuf {
        self.root.join("info")
    }

    fn info_path(&self, trash_name: &str) -> PathBuf {
        self.info_dir().join(format!("{trash_name}.trashinfo"))
    }

    /// Whether `path` is inside the Trash (trashing it again makes no sense).
    pub fn contains(&self, path: &Path) -> bool {
        path.starts_with(&self.root)
    }

    /// Moves `path` into the Trash and returns where it went. The `.trashinfo` is created first
    /// with `create_new`, which reserves the name atomically even if two programs trash at once.
    pub fn trash(&self, path: &Path, mv: impl FnOnce(&Path, &Path) -> io::Result<()>) -> io::Result<PathBuf> {
        let path = std::path::absolute(path)?;
        if self.contains(&path) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "already in the Trash"));
        }
        fs::create_dir_all(self.files_dir())?;
        fs::create_dir_all(self.info_dir())?;
        let base = path.file_name().ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?.to_string_lossy().into_owned();
        let is_dir = fs::symlink_metadata(&path)?.is_dir();
        let info = TrashInfo::now(&path).render();
        for _ in 0..64 {
            let name =
                names::unique_name(&base, is_dir, |n| self.info_path(n).exists() || fs::symlink_metadata(self.files_dir().join(n)).is_ok());
            let info_path = self.info_path(&name);
            match fs::OpenOptions::new().write(true).create_new(true).open(&info_path) {
                Ok(mut f) => {
                    use std::io::Write;
                    f.write_all(info.as_bytes())?;
                    let dest = self.files_dir().join(&name);
                    return match mv(&path, &dest) {
                        Ok(()) => Ok(dest),
                        Err(e) => {
                            let _ = fs::remove_file(&info_path);
                            Err(e)
                        }
                    };
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(io::Error::other("could not find a free name in the Trash"))
    }

    pub fn list(&self) -> Vec<TrashedItem> {
        let Ok(files) = listing::list_dir(&self.files_dir()) else { return Vec::new() };
        files
            .into_iter()
            .map(|mut entry| {
                let info = fs::read_to_string(self.info_path(&entry.name)).ok().and_then(|t| TrashInfo::parse(&t));
                let original = match &info {
                    Some(i) => i.original.clone(),
                    None => PathBuf::from(&entry.name),
                };
                if let Some(i) = &info {
                    entry.modified_ms = i.deleted_ms();
                }
                TrashedItem { entry, original }
            })
            .collect()
    }

    /// Puts a trashed item back. Never overwrites: if the original place is taken, the item comes
    /// back under a free name next to it.
    pub fn restore(&self, trashed: &Path, mv: impl Fn(&Path, &Path) -> io::Result<()>) -> io::Result<PathBuf> {
        let name = trashed.file_name().ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?.to_string_lossy().into_owned();
        let info_path = self.info_path(&name);
        let info = TrashInfo::parse(&fs::read_to_string(&info_path)?)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "unreadable .trashinfo"))?;
        let original = info.original;
        let parent = original.parent().ok_or_else(|| io::Error::from(io::ErrorKind::InvalidData))?;
        fs::create_dir_all(parent)?;
        let wanted = original.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(name);
        let is_dir = fs::symlink_metadata(trashed)?.is_dir();
        let free = names::unique_name(&wanted, is_dir, |n| fs::symlink_metadata(parent.join(n)).is_ok());
        let dest = parent.join(free);
        mv(trashed, &dest)?;
        let _ = fs::remove_file(info_path);
        Ok(dest)
    }

    /// Deletes a trashed item for good.
    pub fn erase(&self, trashed: &Path) -> io::Result<()> {
        if !trashed.starts_with(self.files_dir()) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "not in the Trash"));
        }
        crate::jobs::remove_all(trashed)?;
        if let Some(n) = trashed.file_name() {
            let _ = fs::remove_file(self.info_path(&n.to_string_lossy()));
        }
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        fs::read_dir(self.files_dir()).map(|mut d| d.next().is_none()).unwrap_or(true)
    }
}

/// The default way to move into or out of the Trash: a rename when on the same device.
pub fn rename_mv(from: &Path, to: &Path) -> io::Result<()> {
    sys::rename_noreplace(from, to)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    #[test]
    fn trash_list_restore_erase() {
        let t = TempDir::new("trash");
        let trash = Trash::at(t.path().join("Trash"));
        let docs = t.path().join("docs");
        fs::create_dir(&docs).unwrap();
        let a = docs.join("a b.txt");
        fs::write(&a, "1").unwrap();

        let t1 = trash.trash(&a, rename_mv).unwrap();
        fs::write(&a, "2").unwrap();
        let t2 = trash.trash(&a, rename_mv).unwrap();
        assert_ne!(t1, t2, "a second item of the same name gets its own slot");
        assert_eq!(trash.list().len(), 2);
        assert!(trash.list().iter().all(|i| i.original == a));

        let back = trash.restore(&t1, rename_mv).unwrap();
        assert_eq!(back, a);
        fs::write(&a, "occupied").unwrap();
        let back2 = trash.restore(&t2, rename_mv).unwrap();
        assert_eq!(back2, docs.join("a b (2).txt"), "restoring never overwrites");
        assert!(trash.is_empty());

        let t3 = trash.trash(&back2, rename_mv).unwrap();
        trash.erase(&t3).unwrap();
        assert!(trash.list().is_empty());
        assert!(trash.trash(&t.path().join("Trash/files"), rename_mv).is_err());
    }
}
