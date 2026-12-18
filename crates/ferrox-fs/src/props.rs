//! What the properties dialog needs: folder sizes, owners and permission changes.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::{listing, sys};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Totals {
    pub bytes: u64,
    pub files: u64,
    pub dirs: u64,
}

/// Adds up everything under `path` without following links. `report` gets running totals.
pub fn tree_size(path: &Path, cancel: &AtomicBool, mut report: impl FnMut(Totals)) -> Totals {
    let mut t = Totals::default();
    let mut stack = vec![path.to_path_buf()];
    let mut n = 0u32;
    while let Some(p) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let Ok(m) = std::fs::symlink_metadata(&p) else { continue };
        if m.is_dir() {
            if p != path {
                t.dirs += 1;
            }
            if let Ok(rd) = std::fs::read_dir(&p) {
                stack.extend(rd.flatten().map(|e| e.path()));
            }
        } else {
            t.files += 1;
            t.bytes += m.len();
        }
        n += 1;
        if n.is_multiple_of(2048) {
            report(t);
        }
    }
    report(t);
    t
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owner {
    pub user: String,
    pub group: String,
}

pub fn owner(path: &Path) -> Option<Owner> {
    let (uid, gid) = listing::owner_ids(path)?;
    Some(Owner {
        user: sys::user_name(uid).unwrap_or_else(|| uid.to_string()),
        group: sys::group_name(gid).unwrap_or_else(|| gid.to_string()),
    })
}

pub fn set_mode(path: &Path, mode: u32) -> std::io::Result<()> {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode & 0o7777))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    #[test]
    fn sizes_and_modes() {
        let t = TempDir::new("props");
        std::fs::create_dir_all(t.path().join("a/b")).unwrap();
        std::fs::write(t.path().join("a/b/f"), [0u8; 10]).unwrap();
        std::fs::write(t.path().join("a/g"), [0u8; 5]).unwrap();
        let totals = tree_size(t.path(), &AtomicBool::new(false), |_| {});
        assert_eq!(totals, Totals { bytes: 15, files: 2, dirs: 2 });
        set_mode(&t.path().join("a/g"), 0o600).unwrap();
        assert_eq!(listing::entry_from(&t.path().join("a/g")).unwrap().mode, 0o600);
        assert!(owner(t.path()).is_some());
    }
}
