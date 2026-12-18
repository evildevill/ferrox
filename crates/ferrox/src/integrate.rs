//! Fitting into the desktop: the window icon, and a launcher entry the dock can match.
//!
//! GNOME on Wayland shows a running window with the icon of the `.desktop` file named after the
//! window's app id; without one the dock shows a generic gear. A package (or `install.sh`) puts
//! that file in place; when Ferrox runs without either, it adds one for the current user, pointing
//! at the binary that is running, and keeps it pointing there.

use std::fs;
use std::path::{Path, PathBuf};

use eframe::egui::IconData;

pub const APP_ID: &str = "io.github.ferrox.Ferrox";
const ICON_SVG: &str = include_str!("../../../packaging/io.github.ferrox.Ferrox.svg");
const DESKTOP: &str = include_str!("../../../packaging/io.github.ferrox.Ferrox.desktop");
/// Marks a launcher entry Ferrox wrote itself (so it may update it, and never touches others).
const AUTO: &str = "X-Ferrox-Added=true";

/// The icon for the window (X11 shows it; Wayland takes the launcher entry's).
pub fn window_icon() -> Option<IconData> {
    const PX: u32 = 256;
    let tree = resvg::usvg::Tree::from_data(ICON_SVG.as_bytes(), &resvg::usvg::Options::default()).ok()?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(PX, PX)?;
    let scale = PX as f32 / tree.size().width();
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    // IconData wants straight alpha; tiny-skia keeps it premultiplied.
    let rgba = pixmap
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect();
    Some(IconData { rgba, width: PX, height: PX })
}

/// Adds the launcher entry and icon for this user if no installed one exists (in the background:
/// it is a few small files, but startup does not wait for disks).
pub fn ensure_launcher() {
    std::thread::spawn(|| {
        if let Err(e) = add_launcher() {
            log::warn!("launcher entry: {e}");
        }
    });
}

fn add_launcher() -> std::io::Result<()> {
    let home = dirs::home_dir().ok_or(std::io::ErrorKind::NotFound)?;
    let data_home = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or(home.join(".local/share"));
    let data_dirs = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    let name = format!("{APP_ID}.desktop");
    let ours = data_home.join("applications").join(&name);

    // Installed properly (by a package, by install.sh, or by hand): leave it be.
    let installed = data_dirs.split(':').filter(|d| !d.is_empty()).any(|d| Path::new(d).join("applications").join(&name).exists());
    let existing = fs::read_to_string(&ours).ok();
    if installed || existing.as_deref().is_some_and(|t| !t.contains(AUTO)) {
        return Ok(());
    }

    let exe = launch_path()?;
    let entry = launcher_entry(&exe);
    if existing.as_deref() != Some(entry.as_str()) {
        write(&ours, entry.as_bytes())?;
    }
    let icon = data_home.join("icons/hicolor/scalable/apps").join(format!("{APP_ID}.svg"));
    if fs::read_to_string(&icon).ok().as_deref() != Some(ICON_SVG) {
        write(&icon, ICON_SVG.as_bytes())?;
    }
    Ok(())
}

/// What the launcher should run. Inside an AppImage the running binary sits in a mount that
/// changes every run, so it is the `.AppImage` file itself; inside a snap the binary's path holds
/// the revision, which changes on every update, so it is the snap's stable command.
fn launch_path() -> std::io::Result<PathBuf> {
    if let Some(image) = std::env::var_os("APPIMAGE").map(PathBuf::from).filter(|p| p.is_absolute() && p.is_file()) {
        return Ok(image);
    }
    if let Ok(name) = std::env::var("SNAP_NAME")
        && !name.is_empty()
        && !name.contains('/')
    {
        return Ok(PathBuf::from("/snap/bin").join(name));
    }
    std::env::current_exe()
}

/// The packaged entry, run from `exe`, and marked as ours.
fn launcher_entry(exe: &Path) -> String {
    let exec = quote(&exe.to_string_lossy());
    let mut out = String::new();
    for line in DESKTOP.lines() {
        match line.strip_prefix("Exec=ferrox") {
            Some(rest) => out.push_str(&format!("Exec={exec}{rest}")),
            None => out.push_str(line),
        }
        out.push('\n');
        if line == "[Desktop Entry]" {
            out.push_str(AUTO);
            out.push('\n');
        }
    }
    out
}

/// Quotes a path for an `Exec=` line (Desktop Entry spec: double quotes, with `"`, `` ` ``, `$`
/// and `\` escaped; then `\` escaped again, since the value is a string).
fn quote(path: &str) -> String {
    if path.chars().all(|c| c.is_ascii_alphanumeric() || "/._-+".contains(c)) {
        return path.to_string();
    }
    let mut q = String::from("\"");
    for c in path.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            q.push('\\');
        }
        q.push(c);
    }
    q.push('"');
    q.replace('\\', "\\\\")
}

fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    // Whole or not at all: a half-written entry would show a broken launcher.
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icon_renders() {
        let icon = window_icon().expect("icon renders");
        assert_eq!(icon.rgba.len(), 256 * 256 * 4);
        // Opaque in the middle of the tile, see-through in the corner.
        let at = |x: usize, y: usize| icon.rgba[(y * 256 + x) * 4 + 3];
        assert_eq!(at(128, 128), 255);
        assert_eq!(at(1, 1), 0);
    }

    #[test]
    fn launcher_runs_this_binary() {
        let entry = launcher_entry(Path::new("/opt/My Apps/ferrox"));
        assert!(entry.contains("\nX-Ferrox-Added=true\n"));
        assert!(entry.contains("\nExec=\"/opt/My Apps/ferrox\" %U\n"), "{entry}");
        assert!(entry.contains(&format!("StartupWMClass={APP_ID}")));
        assert_eq!(quote("/home/a/.cargo/bin/ferrox"), "/home/a/.cargo/bin/ferrox");
        assert_eq!(quote("/a$b/f"), "\"/a\\\\$b/f\"");
    }
}
