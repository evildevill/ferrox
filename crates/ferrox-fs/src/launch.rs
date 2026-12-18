//! Starting other programs: the default app, a chosen app, a terminal. Always detached, always
//! with an argument vector (never `sh -c`), so file names can't be read as commands.

use std::io;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::apps::{App, exec_argv};

fn spawn_detached(argv: &[String], cwd: Option<&Path>) -> io::Result<()> {
    let (program, args) = argv.split_first().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "empty command"))?;
    let mut cmd = Command::new(program);
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // Its own process group: closing Ferrox (or Ctrl+C in the terminal it was started from)
    // doesn't take the opened app with it.
    cmd.process_group(0);
    if let Some(d) = cwd {
        cmd.current_dir(d);
    }
    let mut child = cmd.spawn()?;
    // Reap it when it exits, so it never lingers as a zombie.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Opens with the desktop's default application (`xdg-open`, else `gio open`).
pub fn open_default(path: &Path) -> io::Result<()> {
    let p = path.to_string_lossy().into_owned();
    if crate::on_path("xdg-open") {
        spawn_detached(&["xdg-open".into(), p], path.parent())
    } else {
        spawn_detached(&["gio".into(), "open".into(), p], path.parent())
    }
}

/// Opens a web link in the desktop's browser (`xdg-open`, else `gio open`). Only `http` and
/// `https` links: anything else could name a program or a file.
pub fn open_url(url: &str) -> io::Result<()> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a web link"));
    }
    let argv: Vec<String> =
        if crate::on_path("xdg-open") { vec!["xdg-open".into(), url.into()] } else { vec!["gio".into(), "open".into(), url.into()] };
    spawn_detached(&argv, None)
}

pub fn launch_app(app: &App, files: &[PathBuf], terminal_setting: &str) -> io::Result<()> {
    let mut argv = exec_argv(&app.exec, files);
    if app.terminal {
        let mut t = terminal(terminal_setting).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no terminal found"))?;
        t.push(exec_flag(&t[0]).into());
        t.append(&mut argv);
        argv = t;
    }
    let cwd = files.first().and_then(|f| f.parent());
    spawn_detached(&argv, cwd)
}

/// The terminal to use: the setting (split on spaces), `$TERMINAL`, or the first one installed.
pub fn terminal(setting: &str) -> Option<Vec<String>> {
    let setting = setting.trim();
    if !setting.is_empty() {
        return Some(setting.split_whitespace().map(str::to_string).collect());
    }
    if let Ok(t) = std::env::var("TERMINAL")
        && !t.trim().is_empty()
        && crate::on_path(t.trim())
    {
        return Some(vec![t.trim().to_string()]);
    }
    const KNOWN: [&str; 14] = [
        "x-terminal-emulator",
        "ptyxis",
        "gnome-terminal",
        "kgx",
        "konsole",
        "xfce4-terminal",
        "tilix",
        "kitty",
        "alacritty",
        "wezterm",
        "foot",
        "ghostty",
        "terminator",
        "xterm",
    ];
    KNOWN.iter().find(|t| crate::on_path(t)).map(|t| vec![t.to_string()])
}

/// How each terminal takes a command to run.
fn exec_flag(term: &str) -> &'static str {
    let base = Path::new(term).file_name().and_then(|n| n.to_str()).unwrap_or(term);
    match base {
        "gnome-terminal" | "ptyxis" | "kgx" | "tilix" | "terminator" => "--",
        "wezterm" => "start",
        _ => "-e",
    }
}

pub fn open_terminal(dir: &Path, setting: &str) -> io::Result<()> {
    let mut argv = terminal(setting).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no terminal found"))?;
    let base = Path::new(&argv[0]).file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
    // Most terminals start in their working directory; a few want to be told.
    let d = dir.to_string_lossy().into_owned();
    match base.as_str() {
        "gnome-terminal" | "ptyxis" | "xfce4-terminal" | "tilix" | "kgx" => argv.push(format!("--working-directory={d}")),
        "konsole" => argv.extend(["--workdir".into(), d]),
        "wezterm" => argv.extend(["start".into(), "--cwd".into(), d]),
        "kitty" => argv.push(format!("--directory={d}")),
        _ => {}
    }
    spawn_detached(&argv, Some(dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_links_open() {
        for bad in ["file:///etc/passwd", "/usr/bin/xterm", "javascript:alert(1)", "--help", ""] {
            assert_eq!(open_url(bad).unwrap_err().kind(), io::ErrorKind::InvalidInput, "{bad}");
        }
    }

    #[test]
    fn explicit_terminal_wins() {
        assert_eq!(terminal("foot --app-id x"), Some(vec!["foot".into(), "--app-id".into(), "x".into()]));
        assert_eq!(exec_flag("/usr/bin/gnome-terminal"), "--");
        assert_eq!(exec_flag("xterm"), "-e");
    }
}
