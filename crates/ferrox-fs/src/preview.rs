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
    Some(fit(reader.decode().ok()?, max_side))
}

/// Decodes encoded image bytes (PNG, JPEG...) and shrinks them to fit `max_side`.
pub fn decode_image(bytes: &[u8], max_side: u32) -> Option<RgbaImage> {
    Some(fit(image::load_from_memory(bytes).ok()?, max_side))
}

fn fit(img: image::DynamicImage, max_side: u32) -> RgbaImage {
    let img = if img.width() > max_side || img.height() > max_side { img.thumbnail(max_side, max_side) } else { img };
    img.into_rgba8()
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

/// Office documents (Word, OpenDocument, PowerPoint, Excel) are zip archives of XML. The
/// thumbnail some of them carry, as encoded image bytes.
pub fn embedded_thumbnail(path: &Path) -> Option<Vec<u8>> {
    let mut zip = open_zip(path)?;
    for name in ["Thumbnails/thumbnail.png", "docProps/thumbnail.jpeg", "docProps/thumbnail.png", "docProps/thumbnail.jpg"] {
        if let Ok(f) = zip.by_name(name)
            && f.size() <= 8 << 20
        {
            let mut buf = Vec::new();
            f.take(8 << 20).read_to_end(&mut buf).ok()?;
            return Some(buf);
        }
    }
    None
}

/// The opening text of an office document, a paragraph a line, up to about `limit` bytes.
pub fn document_text(path: &Path, limit: usize) -> Option<String> {
    let mut zip = open_zip(path)?;
    // The part holding the text, and the elements that end a paragraph in it.
    let parts: [(&str, &[&str]); 5] = [
        ("word/document.xml", &["w:p"]),
        ("content.xml", &["text:p", "text:h"]),
        ("ppt/slides/slide1.xml", &["a:p"]),
        ("xl/sharedStrings.xml", &["si"]),
        ("index.xml", &["p"]),
    ];
    for (part, breaks) in parts {
        let Ok(f) = zip.by_name(part) else { continue };
        let mut xml = Vec::new();
        // Enough XML for `limit` characters of text in all but the most markup-heavy files.
        f.take((limit as u64) * 40).read_to_end(&mut xml).ok()?;
        let text = xml_text(&String::from_utf8_lossy(&xml), breaks, limit);
        return (!text.trim().is_empty()).then_some(text);
    }
    None
}

fn open_zip(path: &Path) -> Option<zip::ZipArchive<std::fs::File>> {
    if std::fs::metadata(path).ok()?.len() > 256 << 20 {
        return None;
    }
    zip::ZipArchive::new(std::fs::File::open(path).ok()?).ok()
}

/// The text between the tags of `xml`, with a line break after each element named in `breaks`.
fn xml_text(xml: &str, breaks: &[&str], limit: usize) -> String {
    let mut out = String::new();
    let mut rest = xml;
    while let Some(lt) = rest.find('<') {
        out.push_str(&unescape(&rest[..lt]));
        let Some(gt) = rest[lt..].find('>') else { break };
        let tag = &rest[lt + 1..lt + gt];
        if let Some(name) = tag.strip_prefix('/')
            && breaks.contains(&name.trim())
        {
            out.push('\n');
        } else if matches!(tag.split_whitespace().next(), Some("w:tab" | "w:tab/" | "text:tab" | "text:tab/")) {
            out.push('\t');
        }
        rest = &rest[lt + gt + 1..];
        if out.len() >= limit {
            break;
        }
    }
    out
}

fn unescape(s: &str) -> std::borrow::Cow<'_, str> {
    if !s.contains('&') {
        return s.into();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let end = tail.find(';').filter(|&e| e <= 10);
        let decoded = end.and_then(|e| match &tail[1..e] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            n if n.starts_with("#x") => u32::from_str_radix(&n[2..], 16).ok().and_then(char::from_u32),
            n if n.starts_with('#') => n[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        });
        match (decoded, end) {
            (Some(c), Some(e)) => {
                out.push(c);
                rest = &tail[e + 1..];
            }
            _ => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out.into()
}

#[cfg(test)]
mod tests {
    #[test]
    fn office_xml_becomes_lines_of_text() {
        let xml = r#"<w:body><w:p><w:r><w:t>Hello &amp; welcome</w:t></w:r></w:p><w:p><w:r><w:tab/><w:t xml:space="preserve">Line &#8212; two</w:t></w:r></w:p></w:body>"#;
        assert_eq!(super::xml_text(xml, &["w:p"], 1000), "Hello & welcome\n\tLine \u{2014} two\n");
        assert_eq!(super::unescape("a &bogus b &lt;"), "a &bogus b <");
    }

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
