//! Thumbnails, shared with every other freedesktop file manager through
//! `$XDG_CACHE_HOME/thumbnails/{normal,large}/<md5 of the file URI>.png`.
//!
//! A cached thumbnail is valid when its `Thumb::MTime` text chunk equals the file's modification
//! time. The `image` crate neither reads nor writes PNG text chunks, so the few bytes it takes are
//! handled here.

use std::io;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use ferrox_core::uri::file_uri;
use image::RgbaImage;
use md5::{Digest, Md5};

/// The spec's two common sizes; we pick by the requested size.
fn bucket(size: u32) -> (&'static str, u32) {
    match size {
        0..=128 => ("normal", 128),
        129..=256 => ("large", 256),
        _ => ("x-large", 512),
    }
}

/// Where failures are remembered, as the spec asks: per application.
const FAIL_DIR: &str = "fail/ferrox";

fn cache_root() -> PathBuf {
    std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| dirs::home_dir().map(|h| h.join(".cache")))
        .unwrap_or_else(|| PathBuf::from("/tmp"))
        .join("thumbnails")
}

fn cache_path(uri: &str, dir: &str) -> PathBuf {
    let digest = Md5::digest(uri.as_bytes());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    cache_root().join(dir).join(format!("{hex}.png"))
}

/// A thumbnail of `path` no larger than `size`, from the cache or made now (and cached).
/// Runs on a worker thread; it reads and decodes files.
pub fn thumbnail(path: &Path, size: u32) -> Option<RgbaImage> {
    let name = path.file_name()?.to_string_lossy().to_lowercase();
    let decodable = ferrox_core::FileKind::is_decodable_image(ferrox_core::names::split_ext(&name).1);
    use ferrox_core::FileKind::{Document, Presentation, Spreadsheet};
    let office = matches!(ferrox_core::FileKind::from_name(&name), Document | Spreadsheet | Presentation);
    let tools = crate::thumbnailers::shared();
    // Anything else needs a thumbnailer (PDFs, videos, fonts...) or a picture inside it (office files).
    if !decodable && !office && !tools.handles(path) {
        return None;
    }
    let meta = std::fs::metadata(path).ok()?;
    let mtime = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    let abs = std::path::absolute(path).ok()?;
    let uri = file_uri(&abs);
    let (dir, px) = bucket(size);
    let cached = cache_path(&uri, dir);
    // Never cache thumbnails of the cache itself.
    // Nor thumbnails of what is inside an opened locked item: the cache is on the disk.
    let inside_cache = abs.starts_with(cache_root()) || crate::vault::is_session_path(&abs);

    if let Ok(bytes) = std::fs::read(&cached)
        && text_chunk(&bytes, "Thumb::MTime").and_then(|v| v.parse::<u64>().ok()) == Some(mtime)
        && let Ok(img) = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
    {
        return Some(img.into_rgba8());
    }
    // A thumbnailer that failed on this version of the file isn't run again.
    let failed = cache_path(&uri, FAIL_DIR);
    if !decodable
        && let Ok(bytes) = std::fs::read(&failed)
        && text_chunk(&bytes, "Thumb::MTime").and_then(|v| v.parse::<u64>().ok()) == Some(mtime)
    {
        return None;
    }
    let img = if decodable {
        crate::preview::load_image(path, px)
    } else {
        office
            .then(|| crate::preview::embedded_thumbnail(path).and_then(|b| crate::preview::decode_image(&b, px)))
            .flatten()
            .or_else(|| tools.make(path, &uri, px))
    };
    let Some(img) = img else {
        if !decodable && !inside_cache {
            let _ = store(&failed, &RgbaImage::new(1, 1), &uri, mtime);
        }
        return None;
    };
    if !inside_cache && let Err(e) = store(&cached, &img, &uri, mtime) {
        log::debug!("thumbnail not cached: {e}");
    }
    Some(img)
}

/// Drops the cached thumbnails of `path` in every size, so a locked picture leaves no preview behind.
pub fn forget(path: &Path) {
    let Ok(abs) = std::path::absolute(path) else { return };
    let uri = file_uri(&abs);
    for dir in ["normal", "large", "x-large", "xx-large", FAIL_DIR] {
        let _ = std::fs::remove_file(cache_path(&uri, dir));
    }
}

fn store(path: &Path, img: &RgbaImage, uri: &str, mtime: u64) -> io::Result<()> {
    let dir = path.parent().ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    let mut png = Vec::new();
    img.write_to(&mut io::Cursor::new(&mut png), image::ImageFormat::Png).map_err(io::Error::other)?;
    let png = insert_text_chunks(&png, &[("Thumb::URI", uri), ("Thumb::MTime", &mtime.to_string())])
        .ok_or_else(|| io::Error::other("unexpected PNG layout"))?;
    // Write under a private temporary name, then rename: readers never see half a file.
    let tmp = path.with_extension(format!("png.{}.tmp", std::process::id()));
    {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
        f.write_all(&png)?;
    }
    std::fs::rename(&tmp, path)
}

const PNG_SIG: usize = 8;

/// Value of a `tEXt` chunk with `key`, if present.
fn text_chunk(png: &[u8], key: &str) -> Option<String> {
    let mut i = PNG_SIG;
    while i + 8 <= png.len() {
        let len = u32::from_be_bytes(png[i..i + 4].try_into().ok()?) as usize;
        let kind = &png[i + 4..i + 8];
        let data = png.get(i + 8..i + 8 + len)?;
        if kind == b"tEXt" {
            if let Some(nul) = data.iter().position(|&b| b == 0)
                && &data[..nul] == key.as_bytes()
            {
                return Some(String::from_utf8_lossy(&data[nul + 1..]).into_owned());
            }
        } else if kind == b"IDAT" {
            // The spec puts its text before the image data; stop early.
            return None;
        }
        i += 12 + len;
    }
    None
}

/// Inserts `tEXt` chunks right after IHDR.
fn insert_text_chunks(png: &[u8], pairs: &[(&str, &str)]) -> Option<Vec<u8>> {
    let ihdr_len = u32::from_be_bytes(png.get(PNG_SIG..PNG_SIG + 4)?.try_into().ok()?) as usize;
    let after_ihdr = PNG_SIG + 12 + ihdr_len;
    let mut out = Vec::with_capacity(png.len() + 256);
    out.extend_from_slice(png.get(..after_ihdr)?);
    for (k, v) in pairs {
        let mut body = Vec::new();
        body.extend_from_slice(b"tEXt");
        body.extend_from_slice(k.as_bytes());
        body.push(0);
        body.extend_from_slice(v.as_bytes());
        out.extend_from_slice(&((body.len() - 4) as u32).to_be_bytes());
        out.extend_from_slice(&body);
        out.extend_from_slice(&crc32(&body).to_be_bytes());
    }
    out.extend_from_slice(&png[after_ihdr..]);
    Some(out)
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_matches_reference() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn text_chunks_round_trip_and_decode() {
        let img = RgbaImage::from_pixel(4, 4, image::Rgba([1, 2, 3, 255]));
        let mut png = Vec::new();
        img.write_to(&mut io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let with = insert_text_chunks(&png, &[("Thumb::MTime", "42"), ("Thumb::URI", "file:///x")]).unwrap();
        assert_eq!(text_chunk(&with, "Thumb::MTime").as_deref(), Some("42"));
        assert_eq!(text_chunk(&with, "Thumb::URI").as_deref(), Some("file:///x"));
        assert_eq!(text_chunk(&with, "Missing"), None);
        // Still a valid PNG (the CRCs are right).
        assert_eq!(image::load_from_memory(&with).unwrap().into_rgba8(), img);
    }

    #[test]
    fn cache_name_follows_the_spec() {
        // md5("file:///home/jens/photos/me.png") from the thumbnail spec's own example.
        assert!(cache_path("file:///home/jens/photos/me.png", "normal").ends_with("c6ee772d9e49320e97ec29a7eb5b1697.png"));
    }
}
