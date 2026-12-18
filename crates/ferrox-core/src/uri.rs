//! Percent-encoding of paths, as the freedesktop Trash and thumbnail specs write them.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// Encodes every byte except RFC 3986 unreserved characters and `/`. Non-UTF-8 names survive
/// because we work on raw bytes.
pub fn escape_path(path: &Path) -> String {
    let mut out = String::new();
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Reverses [`escape_path`]; malformed escapes are kept literally.
pub fn unescape_path(s: &str) -> PathBuf {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok());
            if let Some(v) = hex {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    PathBuf::from(OsStr::from_bytes(&out))
}

/// `file:///home/me/a%20b.png` for an absolute path.
pub fn file_uri(path: &Path) -> String {
    format!("file://{}", escape_path(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        for p in ["/home/me/a b+c%.txt", "/tmp/çalışma/ü", "/x"] {
            let e = escape_path(Path::new(p));
            assert!(!e.contains(' '));
            assert_eq!(unescape_path(&e), PathBuf::from(p));
        }
        assert_eq!(file_uri(Path::new("/a b")), "file:///a%20b");
    }

    #[test]
    fn malformed_escape_is_literal() {
        assert_eq!(unescape_path("/a%2"), PathBuf::from("/a%2"));
        assert_eq!(unescape_path("/a%zz"), PathBuf::from("/a%zz"));
    }
}
