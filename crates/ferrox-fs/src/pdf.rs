//! PDF pages for Quick Look, through Poppler's `pdfinfo` (page sizes) and `pdftoppm` (one page as
//! a picture). Pages are drawn one at a time, as they scroll into view.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::Duration;

use image::RgbaImage;

const TIMEOUT: Duration = Duration::from_secs(15);
/// Sizes are read for this many pages; a longer document is shown up to here.
pub const MAX_PAGES: usize = 2000;

/// Whether `pdfinfo` and `pdftoppm` are installed.
pub fn available() -> bool {
    static A: OnceLock<bool> = OnceLock::new();
    *A.get_or_init(|| crate::on_path("pdfinfo") && crate::on_path("pdftoppm"))
}

/// An absolute path, so it can never be read as an option.
fn arg(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Each page's size in points as shown (turned pages swapped), or `None` if the file can't be read
/// (damaged, or locked with a password).
pub fn page_sizes(path: &Path) -> Option<Vec<(f32, f32)>> {
    if !available() {
        return None;
    }
    let mut cmd = Command::new("pdfinfo");
    cmd.args(["-f", "1", "-l", &MAX_PAGES.to_string()]).arg(arg(path));
    let out = run(&mut cmd, 4 << 20)?;
    let sizes = parse_sizes(&String::from_utf8_lossy(&out));
    (!sizes.is_empty()).then_some(sizes)
}

fn parse_sizes(text: &str) -> Vec<(f32, f32)> {
    let mut pages: Vec<(f32, f32)> = Vec::new();
    for line in text.lines() {
        // "Page    3 size: 612 x 792 pts (letter)" and "Page    3 rot:  90"
        let Some(rest) = line.strip_prefix("Page") else { continue };
        let Some((num, rest)) = rest.trim_start().split_once(' ') else { continue };
        let Ok(n) = num.parse::<usize>() else { continue };
        let rest = rest.trim_start();
        if let Some(size) = rest.strip_prefix("size:") {
            let mut it = size.split_whitespace();
            let w = it.next().and_then(|w| w.parse::<f32>().ok());
            let h = it.nth(1).and_then(|h| h.parse::<f32>().ok());
            if let (Some(w), Some(h)) = (w, h)
                && w > 0.0
                && h > 0.0
                && n == pages.len() + 1
            {
                pages.push((w, h));
            }
        } else if let Some(rot) = rest.strip_prefix("rot:") {
            let turned = rot.trim().parse::<f32>().is_ok_and(|r| (r.round() as i32).rem_euclid(180) == 90);
            if turned && let Some(p) = pages.get_mut(n - 1) {
                *p = (p.1, p.0);
            }
        }
    }
    pages
}

/// Page `page` (from 1) as a picture `width` pixels wide.
pub fn render(path: &Path, page: usize, width: u32) -> Option<RgbaImage> {
    if !available() || page == 0 {
        return None;
    }
    let (p, w) = (page.to_string(), width.clamp(64, 4096).to_string());
    let mut cmd = Command::new("pdftoppm");
    cmd.args(["-f", &p, "-l", &p, "-singlefile", "-png", "-scale-to-x", &w, "-scale-to-y", "-1"]).arg(arg(path));
    let png = run(&mut cmd, 128 << 20)?;
    image::load_from_memory(&png).ok().map(|i| i.to_rgba8())
}

fn run(cmd: &mut Command, cap: usize) -> Option<Vec<u8>> {
    crate::media::capture_for(cmd, cap, TIMEOUT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_follow_rotation() {
        let text = "Pages:           3\nPage    1 size: 612 x 792 pts (letter)\nPage    1 rot:  0\n\
                    Page    2 size: 612 x 792 pts (letter)\nPage    2 rot:  90\nPage    3 size: 841.89 x 595.276 pts (A4)\nPage    3 rot:  0\n";
        assert_eq!(parse_sizes(text), vec![(612.0, 792.0), (792.0, 612.0), (841.89, 595.276)]);
        assert!(parse_sizes("Pages: 0\n").is_empty());
    }
}
