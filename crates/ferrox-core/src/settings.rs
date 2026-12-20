//! User settings, stored as TOML. Unknown or missing keys fall back to defaults, so an older or
//! newer file always loads; a file that does not parse is kept aside instead of being overwritten.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::sort::SortSpec;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Theme {
    #[default]
    System,
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ViewMode {
    #[default]
    Details,
    Grid,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct SessionTab {
    pub left: PathBuf,
    pub right: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: Theme,
    /// Accent colour, RGB; used when `system_accent` is off or the desktop has none.
    pub accent: [u8; 3],
    /// Follow the desktop's accent colour.
    pub system_accent: bool,
    /// Let the window manager draw the title bar instead of Ferrox's own (tabs then sit below it).
    pub system_titlebar: bool,
    /// A see-through window that lets the desktop show faintly (blurred where the compositor blurs).
    pub translucent: bool,
    /// How solid the translucent window is, 0.4 (very see-through) to 1.0 (solid).
    pub opacity: f32,
    /// Use the desktop's interface font instead of Ferrox's own (Inal Sans).
    pub desktop_font: bool,
    /// Minutes an opened locked item may sit unused before it locks itself again.
    pub relock_minutes: u32,
    /// Give locked files random names (`Locked-xxxxxx`) instead of the items' own, so not even
    /// the name shows without the PIN.
    pub hide_locked_names: bool,
    pub ui_scale: f32,
    pub show_hidden: bool,
    pub sort: SortSpec,
    pub view: ViewMode,
    /// Grid tile size in points.
    pub grid_size: f32,
    /// How far the wheel and touchpad scroll: 1.0 is normal.
    pub scroll_speed: f32,
    pub show_sidebar: bool,
    pub show_preview: bool,
    pub single_click_open: bool,
    /// A preview card when the pointer rests on a file.
    pub hover_preview: bool,
    /// Archives (zip, 7z, rar, tar…) open like folders, rather than in another app.
    pub open_archives: bool,
    /// The format Compress… offered last: `zip`, `tar.gz`, `tar.xz`, `tar.zst` or `7z`.
    pub compress_format: String,
    pub confirm_trash: bool,
    /// Empty means "detect" (see `ferrox_fs::launch::terminal`).
    pub terminal: String,
    pub restore_session: bool,
    /// Look for a newer release on GitHub (at most once a day).
    pub check_updates: bool,
    /// When that was last done, in seconds since the epoch.
    pub update_checked_at: i64,
    /// A version the user chose to skip: no reminder for it.
    pub update_skipped: String,
    /// What opened folders before Ferrox was made the default, to hand them back to.
    pub previous_file_manager: Option<String>,
    pub bookmarks: Vec<PathBuf>,
    pub session: Vec<SessionTab>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: Theme::System,
            accent: [0xF0, 0x6A, 0x2A], // a rusty orange
            system_accent: true,
            system_titlebar: false,
            translucent: true,
            opacity: 0.84,
            desktop_font: false,
            relock_minutes: 5,
            hide_locked_names: false,
            ui_scale: 1.0,
            show_hidden: false,
            sort: SortSpec::default(),
            view: ViewMode::Details,
            grid_size: 96.0,
            scroll_speed: 1.0,
            show_sidebar: true,
            show_preview: false,
            single_click_open: false,
            hover_preview: false,
            open_archives: true,
            compress_format: "zip".into(),
            confirm_trash: false,
            terminal: String::new(),
            restore_session: true,
            check_updates: true,
            update_checked_at: 0,
            update_skipped: String::new(),
            previous_file_manager: None,
            bookmarks: Vec::new(),
            session: Vec::new(),
        }
    }
}

impl Settings {
    pub const MIN_OPACITY: f32 = 0.4;

    /// `$FERROX_CONFIG_DIR/settings.toml`, else `$XDG_CONFIG_HOME/ferrox/settings.toml`.
    pub fn default_path() -> PathBuf {
        if let Some(dir) = std::env::var_os("FERROX_CONFIG_DIR") {
            return PathBuf::from(dir).join("settings.toml");
        }
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .unwrap_or_else(|| PathBuf::from("/tmp"));
        base.join("ferrox").join("settings.toml")
    }

    pub fn load(path: &Path) -> Settings {
        match std::fs::read_to_string(path) {
            Ok(text) => match toml::from_str::<Settings>(&text) {
                Ok(s) => s.sanitized(),
                Err(e) => {
                    log::warn!("settings at {} are unreadable ({e}); keeping them aside", path.display());
                    let ts = chrono::Local::now().format("%Y%m%d-%H%M%S");
                    let _ = std::fs::rename(path, path.with_extension(format!("toml.broken-{ts}")));
                    Settings::default()
                }
            },
            Err(_) => Settings::default(),
        }
    }

    /// Writes to a temporary file and renames it over the old one: a crash mid-write never
    /// leaves a half-written settings file.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = toml::to_string_pretty(self).map_err(std::io::Error::other)?;
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, path)
    }

    /// Clamps values a hand-edited file could break the UI with.
    fn sanitized(mut self) -> Self {
        self.ui_scale = if self.ui_scale.is_finite() { self.ui_scale.clamp(0.5, 3.0) } else { 1.0 };
        self.opacity = if self.opacity.is_finite() { self.opacity.clamp(Self::MIN_OPACITY, 1.0) } else { 0.84 };
        self.grid_size = if self.grid_size.is_finite() { self.grid_size.clamp(48.0, 256.0) } else { 96.0 };
        self.scroll_speed = if self.scroll_speed.is_finite() { self.scroll_speed.clamp(0.5, 3.0) } else { 1.0 };
        self.bookmarks.dedup();
        self
    }

    pub fn toggle_bookmark(&mut self, path: &Path) {
        if let Some(i) = self.bookmarks.iter().position(|b| b == path) {
            self.bookmarks.remove(i);
        } else {
            self.bookmarks.push(path.to_path_buf());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ferrox-settings-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn save_and_load() {
        let dir = temp_dir("rt");
        let path = dir.join("settings.toml");
        let mut s = Settings { show_hidden: true, ..Default::default() };
        s.toggle_bookmark(Path::new("/tmp"));
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path), s);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn partial_and_broken_files() {
        let dir = temp_dir("broken");
        let path = dir.join("settings.toml");
        std::fs::write(&path, "show_hidden = true\nui_scale = 99.0\nopacity = 0.0\n").unwrap();
        let s = Settings::load(&path);
        assert!(s.show_hidden);
        assert_eq!(s.ui_scale, 3.0);
        assert_eq!(s.opacity, Settings::MIN_OPACITY);

        std::fs::write(&path, "this is = = not toml").unwrap();
        assert_eq!(Settings::load(&path), Settings::default());
        assert!(!path.exists(), "the broken file was moved aside");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
