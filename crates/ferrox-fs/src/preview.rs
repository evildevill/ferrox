//! Content for the preview pane: decoded images and the start of text files. Worker threads only.

use std::io::Read;
use std::path::Path;

use image::RgbaImage;

/// Files bigger than this are not decoded for a preview (a 200 MB TIFF would stall a worker).
const MAX_IMAGE_BYTES: u64 = 64 << 20;

/// Decodes an image and shrinks it to fit `max_side`, keeping its proportions.
pub fn load_image(path: &Path, max_side: u32) -> Option<RgbaImage> {
    if std::fs::metadata(path).ok()?.len() > MAX_IMAGE_BYTES {
        return None;
    }
    let reader = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let img = reader.decode().ok()?;
    let img = if img.width() > max_side || img.height() > max_side { img.thumbnail(max_side, max_side) } else { img };
    Some(img.into_rgba8())
}

/// The first `limit` bytes of a text file as a string, or `None` when it looks binary.
pub fn read_text(path: &Path, limit: usize) -> Option<String> {
    let mut buf = Vec::with_capacity(limit.min(1 << 20));
    std::fs::File::open(path).ok()?.take(limit as u64).read_to_end(&mut buf).ok()?;
    if buf.contains(&0) {
        return None;
    }
    // A cut in the middle of a UTF-8 sequence is fine; anything else invalid means binary.
    match std::str::from_utf8(&buf) {
        Ok(s) => Some(s.to_string()),
        Err(e) if e.error_len().is_none() => Some(String::from_utf8_lossy(&buf[..e.valid_up_to()]).into_owned()),
        Err(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    #[test]
    fn text_and_binary() {
        let t = TempDir::new("preview");
        let txt = t.path().join("a.txt");
        std::fs::write(&txt, "héllo world").unwrap();
        assert_eq!(read_text(&txt, 2).as_deref(), Some("h"), "cut inside é drops the partial char");
        assert_eq!(read_text(&txt, 100).as_deref(), Some("héllo world"));
        let bin = t.path().join("b.bin");
        std::fs::write(&bin, [0u8, 1, 2]).unwrap();
        assert!(read_text(&bin, 100).is_none());
    }
}
