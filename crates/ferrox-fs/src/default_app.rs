//! Making Ferrox the program that opens folders, the freedesktop way: an entry in the user's
//! `mimeapps.list`, which GNOME, KDE, Xfce, Cinnamon, MATE and the rest read (and `xdg-open` with
//! them). A copy of Ferrox with no desktop entry (an AppImage, the plain binary) gets one written
//! for it first, so the desktop has something to name.
//!
//! "Show in folder" from other apps doesn't read those lists: it calls the
//! `org.freedesktop.FileManager1` D-Bus service. A user activation file for that service, which
//! wins over the system's, makes the bus start Ferrox for it.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The desktop entry the packages install.
pub const DESKTOP_ID: &str = "io.github.ferrox.Ferrox.desktop";
/// What a file manager opens: folders, and GNOME's saved searches.
pub const MIME_TYPES: [&str; 2] = ["inode/directory", "application/x-gnome-saved-search"];
const SECTION: &str = "Default Applications";

const ENTRY: &str = include_str!("../../../packaging/io.github.ferrox.Ferrox.desktop");
const ICON: &[u8] = include_bytes!("../../../packaging/io.github.ferrox.Ferrox.svg");

fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"))
}

fn config_home() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home().join(".config"))
}

fn data_home() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home().join(".local/share"))
}

fn data_dirs() -> Vec<PathBuf> {
    let system = std::env::var("XDG_DATA_DIRS").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    std::iter::once(data_home()).chain(system.split(':').map(PathBuf::from)).collect()
}

/// The desktop entry this Ferrox is known by, if one is installed (a snap's is named after it).
pub fn installed_entry() -> Option<String> {
    if data_dirs().iter().any(|d| d.join("applications").join(DESKTOP_ID).is_file()) {
        return Some(DESKTOP_ID.to_string());
    }
    let snaps = std::fs::read_dir("/var/lib/snapd/desktop/applications").ok()?;
    snaps.flatten().filter_map(|e| e.file_name().into_string().ok()).find(|n| n.starts_with("ferrox_") && n.ends_with(".desktop"))
}

fn ours(id: &str) -> bool {
    id == DESKTOP_ID || (id.starts_with("ferrox_") && id.ends_with(".desktop"))
}

/// The desktop entry that opens folders now, as `xdg-open` would choose it.
pub fn current() -> Option<String> {
    let out = Command::new("xdg-mime").args(["query", "default", MIME_TYPES[0]]).stderr(std::process::Stdio::null()).output();
    if let Ok(out) = out
        && out.status.success()
    {
        let id = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !id.is_empty() {
            return Some(id);
        }
    }
    // No xdg-utils: the user's own lists, the desktop's first.
    lists(&config_home()).iter().find_map(|f| {
        let text = std::fs::read_to_string(f).ok()?;
        get_key(&text, SECTION, MIME_TYPES[0]).and_then(|v| v.split(';').next().map(str::to_string)).filter(|v| !v.is_empty())
    })
}

/// An entry's name as the desktop shows it ("Files" for Nautilus), else its id without ".desktop".
pub fn display_name(id: &str) -> String {
    let file = data_dirs().into_iter().map(|d| d.join("applications").join(id)).find(|p| p.is_file());
    let named =
        file.and_then(|f| std::fs::read_to_string(f).ok()).and_then(|text| get_key(&text, "Desktop Entry", "Name").map(str::to_string));
    named.unwrap_or_else(|| id.trim_end_matches(".desktop").rsplit('.').next().unwrap_or(id).to_string())
}

pub fn is_default() -> bool {
    is_default_id(current().as_deref())
}

/// Whether the entry `current()` gave is Ferrox's.
pub fn is_default_id(current: Option<&str>) -> bool {
    current.is_some_and(ours)
}

/// The user's lists in the order they count: `<desktop>-mimeapps.list` for each name in
/// `$XDG_CURRENT_DESKTOP`, then `mimeapps.list`.
fn lists(config: &Path) -> Vec<PathBuf> {
    let desktops = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    desktops
        .split(':')
        .filter(|d| !d.is_empty())
        .map(|d| config.join(format!("{}-mimeapps.list", d.to_lowercase())))
        .chain(std::iter::once(config.join("mimeapps.list")))
        .collect()
}

/// The program that starts this copy of Ferrox, as other programs should name it: the AppImage
/// rather than what it unpacked, a snap's command rather than its versioned folder.
pub fn this_program() -> Option<PathBuf> {
    if let Some(a) = std::env::var_os("APPIMAGE").map(PathBuf::from).filter(|p| p.is_absolute()) {
        return Some(a);
    }
    if std::env::var_os("SNAP").is_some() {
        let name = std::env::var("SNAP_NAME").unwrap_or_else(|_| "ferrox".into());
        return Some(PathBuf::from("/snap/bin").join(name));
    }
    crate::update::own_exe()
}

/// The flag Ferrox is started with by the bus, for "Show in folder".
pub const SERVICE_FLAG: &str = "--file-manager-service";
const SERVICE_MARK: &str = "# Written by Ferrox; removed when it stops being the default file manager.";

/// Where the user's activation file for `org.freedesktop.FileManager1` goes.
pub fn service_file() -> PathBuf {
    data_home().join("dbus-1/services").join(format!("{}.service", crate::file_manager1::NAME))
}

/// The program a Ferrox activation file starts, if the file is Ferrox's.
pub fn service_program(text: &str) -> Option<PathBuf> {
    if !text.contains(SERVICE_MARK) {
        return None;
    }
    let exec = get_key(text, "D-BUS Service", "Exec")?;
    // The first word, as a shell splits it: quoted parts joined, `\` escaping outside quotes.
    let mut program = String::new();
    let mut chars = exec.chars();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        match c {
            '\'' => quoted = !quoted,
            '\\' if !quoted => program.push(chars.next()?),
            c if c.is_whitespace() && !quoted => break,
            c => program.push(c),
        }
    }
    (!quoted && !program.is_empty()).then(|| PathBuf::from(program))
}

/// The activation file that has the bus start `exe` for "Show in folder".
fn service_text(exe: &Path) -> String {
    let program = exe.to_string_lossy();
    // The bus splits `Exec` the way a shell does: single quotes keep anything as it is.
    let quoted = if program.chars().all(|c| c.is_ascii_alphanumeric() || "/._-+".contains(c)) {
        program.to_string()
    } else {
        format!("'{}'", program.replace('\'', "'\\''"))
    };
    format!("{SERVICE_MARK}\n[D-BUS Service]\nName={}\nExec={quoted} {SERVICE_FLAG}\n", crate::file_manager1::NAME)
}

fn write_service(file: &Path, exe: &Path) -> Result<(), String> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("Can't create {}: {e}", dir.display()))?;
    }
    let tmp = file.with_extension("service.ferrox-tmp");
    std::fs::write(&tmp, service_text(exe)).and_then(|_| std::fs::rename(&tmp, file)).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("Can't write {}: {e}", file.display())
    })
}

/// Removes the activation file if it is Ferrox's; another program's is left alone.
fn remove_service(file: &Path) -> Result<(), String> {
    match std::fs::read_to_string(file) {
        Ok(text) if service_program(&text).is_some() => {
            std::fs::remove_file(file).map_err(|e| format!("Can't remove {}: {e}", file.display()))
        }
        _ => Ok(()),
    }
}

/// While Ferrox is the default: puts its activation file back if it is missing, or if the
/// program it names is gone (an AppImage moved, say), and never replaces another program's.
/// True when it wrote one.
pub fn repair_service(exe: &Path) -> bool {
    let file = service_file();
    let fine = match std::fs::read_to_string(&file) {
        Ok(text) => match service_program(&text) {
            Some(program) => program.is_file(),
            None => true,
        },
        Err(_) => false,
    };
    if fine {
        return false;
    }
    let wrote = write_service(&file, exe).is_ok();
    if wrote {
        crate::file_manager1::reload_bus();
    }
    wrote
}

/// Makes Ferrox open folders, and show files in their folders for other apps. `exe` is what a
/// desktop entry and the activation file should start. Returns the entry that opened folders
/// before, to go back to.
pub fn make_default(exe: &Path) -> Result<Option<String>, String> {
    let previous = current().filter(|c| !ours(c));
    let id = match installed_entry() {
        Some(id) => id,
        None => {
            write_entry(&data_home(), exe)?;
            DESKTOP_ID.to_string()
        }
    };
    set_default_in(&config_home(), &lists(&config_home()), Some(&id))?;
    // Another program's activation file is never overwritten.
    let file = service_file();
    let theirs = std::fs::read_to_string(&file).is_ok_and(|t| service_program(&t).is_none());
    if !theirs {
        write_service(&file, exe)?;
        crate::file_manager1::reload_bus();
    }
    Ok(previous)
}

/// Hands folders back: to `previous` if it is known, else to whatever the system chooses.
pub fn restore(previous: Option<&str>) -> Result<(), String> {
    set_default_in(&config_home(), &lists(&config_home()), previous.filter(|p| !ours(p)))?;
    remove_service(&service_file())?;
    crate::file_manager1::reload_bus();
    Ok(())
}

/// Sets (or with `None` removes) the folder types' default in `mimeapps.list`, and in any
/// desktop-specific list that names them too (it would win otherwise).
fn set_default_in(config: &Path, lists: &[PathBuf], id: Option<&str>) -> Result<(), String> {
    std::fs::create_dir_all(config).map_err(|e| format!("Can't create {}: {e}", config.display()))?;
    let main = config.join("mimeapps.list");
    for file in lists {
        let text = std::fs::read_to_string(file).unwrap_or_default();
        let names_them = MIME_TYPES.iter().any(|m| get_key(&text, SECTION, m).is_some());
        if *file != main && !names_them {
            continue;
        }
        let mut out = text.clone();
        for m in MIME_TYPES {
            out = set_key(&out, SECTION, m, id.map(|id| format!("{id};")).as_deref());
        }
        if out != text {
            write_atomic(file, &out)?;
        }
    }
    Ok(())
}

fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    let tmp = path.with_extension("list.ferrox-tmp");
    std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, path)).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("Can't write {}: {e}", path.display())
    })
}

/// Writes a desktop entry (and the icon) for this copy of Ferrox into `data`.
fn write_entry(data: &Path, exe: &Path) -> Result<(), String> {
    let apps = data.join("applications");
    let icons = data.join("icons/hicolor/scalable/apps");
    std::fs::create_dir_all(&apps)
        .and_then(|_| std::fs::create_dir_all(&icons))
        .map_err(|e| format!("Can't create {}: {e}", apps.display()))?;
    let exec = exec_quote(&exe.to_string_lossy());
    let entry: String = ENTRY
        .lines()
        .map(|l| match l.strip_prefix("Exec=ferrox") {
            Some(rest) => format!("Exec={exec}{rest}\n"),
            None => format!("{l}\n"),
        })
        .collect();
    std::fs::write(apps.join(DESKTOP_ID), entry).map_err(|e| format!("Can't write the desktop entry: {e}"))?;
    std::fs::write(icons.join("io.github.ferrox.Ferrox.svg"), ICON).map_err(|e| format!("Can't write the icon: {e}"))?;
    // Refreshes the desktop's cache where it keeps one; harmless where it doesn't.
    let _ = Command::new("update-desktop-database").arg(&apps).stderr(std::process::Stdio::null()).status();
    Ok(())
}

/// A program path as a desktop entry's `Exec` wants it: quoted, with `"`, `` ` ``, `$` and `\`
/// escaped, when it holds anything but plain characters.
pub fn exec_quote(path: &str) -> String {
    if path.chars().all(|c| c.is_ascii_alphanumeric() || "/._-+".contains(c)) {
        return path.to_string();
    }
    let mut out = String::from("\"");
    for c in path.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            // `\` itself is doubled again by the general escaping of string values.
            out.push_str(if c == '\\' { "\\\\\\\\" } else { "\\\\" });
            if c != '\\' {
                out.push(c);
            }
        } else if c == '%' {
            out.push_str("%%");
        } else {
            out.push(c);
        }
    }
    out.push('"');
    out
}

/// The value of `key` in `[section]`, if set.
pub fn get_key<'a>(text: &'a str, section: &str, key: &str) -> Option<&'a str> {
    let mut inside = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            inside = t == format!("[{section}]");
        } else if inside
            && let Some((k, v)) = t.split_once('=')
            && k.trim() == key
        {
            return Some(v.trim());
        }
    }
    None
}

/// `text` with `key` in `[section]` set to `value` (or removed, for `None`); everything else as it was.
pub fn set_key(text: &str, section: &str, key: &str, value: Option<&str>) -> String {
    let header = format!("[{section}]");
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let start = lines.iter().position(|l| l.trim() == header);
    let Some(start) = start else {
        let Some(value) = value else { return text.to_string() };
        let mut out = text.trim_end().to_string();
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(&format!("{header}\n{key}={value}\n"));
        return out;
    };
    let end = lines[start + 1..].iter().position(|l| l.trim_start().starts_with('[')).map_or(lines.len(), |i| start + 1 + i);
    let found = (start + 1..end).find(|&i| lines[i].split_once('=').is_some_and(|(k, _)| k.trim() == key));
    match (found, value) {
        (Some(i), Some(v)) => lines[i] = format!("{key}={v}"),
        (Some(i), None) => {
            lines.remove(i);
        }
        (None, Some(v)) => {
            // After the section's last entry, before any blank lines that end it.
            let mut at = end;
            while at > start + 1 && lines[at - 1].trim().is_empty() {
                at -= 1;
            }
            lines.insert(at, format!("{key}={v}"));
        }
        (None, None) => return text.to_string(),
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_set_and_removed_in_their_section_only() {
        let text = "[Added Associations]\ninode/directory=a.desktop;\n\n[Default Applications]\ntext/plain=gedit.desktop;\n\n[Removed Associations]\n";
        let set = set_key(text, SECTION, "inode/directory", Some("f.desktop;"));
        assert_eq!(get_key(&set, SECTION, "inode/directory"), Some("f.desktop;"));
        assert_eq!(get_key(&set, "Added Associations", "inode/directory"), Some("a.desktop;"));
        assert_eq!(get_key(&set, SECTION, "text/plain"), Some("gedit.desktop;"));
        assert!(set.contains("text/plain=gedit.desktop;\ninode/directory=f.desktop;\n\n[Removed"));
        let again = set_key(&set, SECTION, "inode/directory", Some("g.desktop;"));
        assert_eq!(again.matches("inode/directory=").count(), 2);
        assert_eq!(get_key(&again, SECTION, "inode/directory"), Some("g.desktop;"));
        let removed = set_key(&again, SECTION, "inode/directory", None);
        assert_eq!(get_key(&removed, SECTION, "inode/directory"), None);
        assert_eq!(get_key(&removed, "Added Associations", "inode/directory"), Some("a.desktop;"));
        // No section yet; an empty file.
        assert_eq!(set_key("", SECTION, "inode/directory", Some("f;")), "[Default Applications]\ninode/directory=f;\n");
        assert_eq!(set_key("x=1\n", SECTION, "k", None), "x=1\n");
    }

    #[test]
    fn default_is_set_where_it_counts_and_restored() {
        let dir = std::env::temp_dir().join(format!("ferrox-mime-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let gnome = dir.join("gnome-mimeapps.list");
        let kde = dir.join("kde-mimeapps.list");
        std::fs::write(&gnome, "[Default Applications]\ninode/directory=org.gnome.Nautilus.desktop;\n").unwrap();
        std::fs::write(&kde, "[Default Applications]\ntext/plain=kate.desktop;\n").unwrap();
        let lists = [gnome.clone(), kde.clone(), dir.join("mimeapps.list")];

        set_default_in(&dir, &lists, Some(DESKTOP_ID)).unwrap();
        let main = std::fs::read_to_string(dir.join("mimeapps.list")).unwrap();
        assert_eq!(get_key(&main, SECTION, "inode/directory"), Some("io.github.ferrox.Ferrox.desktop;"));
        assert_eq!(get_key(&main, SECTION, "application/x-gnome-saved-search"), Some("io.github.ferrox.Ferrox.desktop;"));
        // The desktop's own list named folders, so it is changed too; the other is left alone.
        let g = std::fs::read_to_string(&gnome).unwrap();
        assert_eq!(get_key(&g, SECTION, "inode/directory"), Some("io.github.ferrox.Ferrox.desktop;"));
        assert_eq!(std::fs::read_to_string(&kde).unwrap(), "[Default Applications]\ntext/plain=kate.desktop;\n");

        set_default_in(&dir, &lists, Some("org.gnome.Nautilus.desktop")).unwrap();
        let main = std::fs::read_to_string(dir.join("mimeapps.list")).unwrap();
        assert_eq!(get_key(&main, SECTION, "inode/directory"), Some("org.gnome.Nautilus.desktop;"));
        set_default_in(&dir, &lists, None).unwrap();
        let main = std::fs::read_to_string(dir.join("mimeapps.list")).unwrap();
        assert_eq!(get_key(&main, SECTION, "inode/directory"), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn activation_files_start_this_copy_and_only_ours_are_removed() {
        let dir = std::env::temp_dir().join(format!("ferrox-service-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("dbus-1/services/org.freedesktop.FileManager1.service");
        for exe in ["/usr/bin/ferrox", "/home/me/Apps/Ferrox it's 0.1.AppImage"] {
            write_service(&file, Path::new(exe)).unwrap();
            let text = std::fs::read_to_string(&file).unwrap();
            assert_eq!(get_key(&text, "D-BUS Service", "Name"), Some("org.freedesktop.FileManager1"));
            assert_eq!(service_program(&text), Some(PathBuf::from(exe)), "{text}");
            assert!(text.contains(SERVICE_FLAG));
        }
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("Exec='/home/me/Apps/Ferrox it'\\''s 0.1.AppImage' --file-manager-service"), "{text}");
        remove_service(&file).unwrap();
        assert!(!file.exists());
        // Someone else's is kept.
        let other = "[D-BUS Service]\nName=org.freedesktop.FileManager1\nExec=/usr/bin/dolphin\n";
        std::fs::write(&file, other).unwrap();
        assert_eq!(service_program(other), None);
        remove_service(&file).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), other);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn entries_start_this_copy() {
        let dir = std::env::temp_dir().join(format!("ferrox-entry-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        write_entry(&dir, Path::new("/home/me/Apps/Ferrox 0.1.AppImage")).unwrap();
        let entry = std::fs::read_to_string(dir.join("applications").join(DESKTOP_ID)).unwrap();
        assert!(entry.contains("Exec=\"/home/me/Apps/Ferrox 0.1.AppImage\" %U\n"), "{entry}");
        assert!(entry.contains("MimeType=inode/directory;"));
        assert!(dir.join("icons/hicolor/scalable/apps/io.github.ferrox.Ferrox.svg").is_file());
        assert_eq!(exec_quote("/usr/bin/ferrox"), "/usr/bin/ferrox");
        assert_eq!(exec_quote("/a b/$x"), "\"/a b/\\\\$x\"");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
