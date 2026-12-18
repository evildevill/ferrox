//! The desktop's own look: its dark/light preference and accent colour, so Ferrox matches the
//! apps around it. Read from GNOME's settings (also used by Budgie, Cinnamon and Pantheon);
//! anything missing is `None` and the app falls back to its own settings.

use std::process::{Command, Stdio};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DesktopLook {
    pub dark: Option<bool>,
    pub accent: Option<[u8; 3]>,
}

/// Runs `gsettings`; call it off the UI thread.
pub fn look() -> DesktopLook {
    if !crate::on_path("gsettings") {
        return DesktopLook::default();
    }
    DesktopLook {
        dark: gsetting("color-scheme").and_then(|v| parse_color_scheme(&v)),
        accent: gsetting("accent-color").and_then(|v| parse_accent(&v)),
    }
}

fn gsetting(key: &str) -> Option<String> {
    let out = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", key])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().trim_matches('\'').to_string())
}

/// `prefer-dark` → dark, `prefer-light`/`default` → light.
fn parse_color_scheme(v: &str) -> Option<bool> {
    match v {
        "prefer-dark" => Some(true),
        "prefer-light" | "default" => Some(false),
        _ => None,
    }
}

/// GNOME's named accents, with the colours libadwaita gives them.
fn parse_accent(v: &str) -> Option<[u8; 3]> {
    Some(match v {
        "blue" => [0x35, 0x84, 0xE4],
        "teal" => [0x21, 0x90, 0xA4],
        "green" => [0x3A, 0x94, 0x4A],
        "yellow" => [0xC8, 0x88, 0x00],
        "orange" => [0xED, 0x5B, 0x00],
        "red" => [0xE6, 0x2D, 0x42],
        "pink" => [0xD5, 0x61, 0x99],
        "purple" => [0x91, 0x41, 0xAC],
        "slate" => [0x6F, 0x83, 0x96],
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_gnome_values() {
        assert_eq!(parse_color_scheme("prefer-dark"), Some(true));
        assert_eq!(parse_color_scheme("default"), Some(false));
        assert_eq!(parse_color_scheme("nonsense"), None);
        assert_eq!(parse_accent("red"), Some([0xE6, 0x2D, 0x42]));
        assert_eq!(parse_accent(""), None);
    }
}
