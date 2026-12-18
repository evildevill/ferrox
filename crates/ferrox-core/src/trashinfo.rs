//! The `.trashinfo` file of the freedesktop.org Trash specification 1.0:
//!
//! ```text
//! [Trash Info]
//! Path=/home/me/My%20file.txt
//! DeletionDate=2026-12-18T10:30:00
//! ```

use std::path::{Path, PathBuf};

use chrono::{Local, NaiveDateTime, TimeZone};

use crate::uri::{escape_path, unescape_path};

const DATE_FORMAT: &str = "%Y-%m-%dT%H:%M:%S";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrashInfo {
    /// Where the item came from. Absolute for the home trash.
    pub original: PathBuf,
    /// Local time, as the spec stores it.
    pub deleted: NaiveDateTime,
}

impl TrashInfo {
    pub fn now(original: &Path) -> Self {
        // Seconds only: the spec's format has no fraction.
        let deleted =
            NaiveDateTime::parse_from_str(&Local::now().format(DATE_FORMAT).to_string(), DATE_FORMAT).expect("our own format parses");
        TrashInfo { original: original.to_path_buf(), deleted }
    }

    pub fn render(&self) -> String {
        format!("[Trash Info]\nPath={}\nDeletionDate={}\n", escape_path(&self.original), self.deleted.format(DATE_FORMAT))
    }

    /// Parses a `.trashinfo`. A missing or unreadable date is tolerated (other tools write odd ones);
    /// a missing `Path` is not, because the item could not be restored.
    pub fn parse(text: &str) -> Option<Self> {
        let mut in_section = false;
        let (mut path, mut date) = (None, None);
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('[') {
                in_section = line == "[Trash Info]";
                continue;
            }
            if !in_section {
                continue;
            }
            if let Some(v) = line.strip_prefix("Path=") {
                path = Some(unescape_path(v));
            } else if let Some(v) = line.strip_prefix("DeletionDate=") {
                date = NaiveDateTime::parse_from_str(v, DATE_FORMAT).ok();
            }
        }
        Some(TrashInfo { original: path?, deleted: date.unwrap_or_default() })
    }

    /// Unix milliseconds of the deletion, for sorting with the other entries' dates.
    pub fn deleted_ms(&self) -> i64 {
        Local.from_local_datetime(&self.deleted).earliest().map(|t| t.timestamp_millis()).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let info = TrashInfo::now(Path::new("/home/me/a b%.txt"));
        let text = info.render();
        assert!(text.contains("Path=/home/me/a%20b%25.txt"));
        assert_eq!(TrashInfo::parse(&text), Some(info));
    }

    #[test]
    fn tolerant_parse() {
        let t = "[Trash Info]\nPath=/x\nDeletionDate=garbage\n";
        assert_eq!(TrashInfo::parse(t).unwrap().original, PathBuf::from("/x"));
        assert!(TrashInfo::parse("[Other]\nPath=/x\n").is_none());
    }
}
