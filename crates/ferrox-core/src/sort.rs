//! Ordering of a folder's entries.

use std::cmp::Ordering;

use serde::{Deserialize, Serialize};

use crate::entry::Entry;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortKey {
    Name,
    Size,
    Modified,
    Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SortSpec {
    pub key: SortKey,
    pub descending: bool,
    pub folders_first: bool,
}

impl Default for SortSpec {
    fn default() -> Self {
        SortSpec { key: SortKey::Name, descending: false, folders_first: true }
    }
}

impl SortSpec {
    /// A click on a column heading: the same column reverses, another one starts ascending
    /// (except dates and sizes, where the newest/largest first is what people look for).
    pub fn clicked(self, key: SortKey) -> Self {
        if self.key == key {
            SortSpec { descending: !self.descending, ..self }
        } else {
            SortSpec { key, descending: matches!(key, SortKey::Modified | SortKey::Size), ..self }
        }
    }

    pub fn compare(&self, a: &Entry, b: &Entry) -> Ordering {
        if self.folders_first {
            match (a.is_dir(), b.is_dir()) {
                (true, false) => return Ordering::Less,
                (false, true) => return Ordering::Greater,
                _ => {}
            }
        }
        let primary = match self.key {
            SortKey::Name => Ordering::Equal,
            SortKey::Size => a.size.cmp(&b.size),
            SortKey::Modified => a.modified_ms.cmp(&b.modified_ms),
            SortKey::Kind => a.file_kind.label().cmp(b.file_kind.label()).then_with(|| a.extension().cmp(&b.extension())),
        };
        // The name always breaks ties, so equal sizes/dates still come in a stable, readable order.
        let ord = primary.then_with(|| natural_cmp(&a.name, &b.name));
        if self.descending { ord.reverse() } else { ord }
    }

    /// Sorts indices into `entries` (the entries themselves never move, so selections by index survive).
    pub fn sort_indices(&self, entries: &[Entry], idx: &mut [u32]) {
        idx.sort_unstable_by(|&x, &y| self.compare(&entries[x as usize], &entries[y as usize]));
    }
}

/// Natural, case-insensitive order: `file2` < `file10`, `a` < `B`. Digit runs compare by value;
/// equal values with different zero padding (`01` vs `1`) fall back to the shorter run first.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut ai, mut bi) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return a.cmp(b), // case-insensitively equal: keep a total order
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let ra = take_digits(&mut ai);
                let rb = take_digits(&mut bi);
                let (ta, tb) = (ra.trim_start_matches('0'), rb.trim_start_matches('0'));
                let ord = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb)).then_with(|| ra.len().cmp(&rb.len()));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(x), Some(y)) => {
                let ord = x.to_lowercase().cmp(y.to_lowercase());
                if ord != Ordering::Equal {
                    return ord;
                }
                ai.next();
                bi.next();
            }
        }
    }
}

fn take_digits(it: &mut std::iter::Peekable<std::str::Chars<'_>>) -> String {
    let mut s = String::new();
    while let Some(&c) = it.peek() {
        if !c.is_ascii_digit() {
            break;
        }
        s.push(c);
        it.next();
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entry::EntryKind;

    #[test]
    fn natural() {
        let mut v = vec!["file10", "file2", "File1", "file02", "a", "B", "file1"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["a", "B", "File1", "file1", "file2", "file02", "file10"]);
    }

    #[test]
    fn huge_numbers_do_not_overflow() {
        assert_eq!(natural_cmp("x99999999999999999999999", "x100000000000000000000000"), Ordering::Less);
    }

    #[test]
    fn folders_first_and_reverse() {
        let d = Entry::new("z".into(), "z".into(), EntryKind::Dir, 0, 0, 0);
        let f = Entry::new("a".into(), "a".into(), EntryKind::File, 5, 0, 0);
        let spec = SortSpec::default();
        assert_eq!(spec.compare(&d, &f), Ordering::Less);
        let by_size = spec.clicked(SortKey::Size);
        assert!(by_size.descending);
        assert!(!by_size.clicked(SortKey::Size).descending);
    }
}
