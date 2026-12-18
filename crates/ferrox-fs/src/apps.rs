//! Installed applications and which of them open a file, per the freedesktop specs:
//! Desktop Entry (`*.desktop`), shared-mime-info (`globs2`, `subclasses`) and MIME Apps (`mimeapps.list`).
//!
//! The database is read once, on a background thread, and then answers by file name only, so
//! asking it never touches the disk from the UI thread.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    /// Desktop file id, e.g. `org.gnome.TextEditor.desktop`.
    pub id: String,
    pub name: String,
    pub exec: String,
    pub terminal: bool,
    pub mime_types: Vec<String>,
}

#[derive(Debug, Default)]
pub struct AppDb {
    apps: Vec<App>,
    /// `*.ext` (lower case) → MIME type, highest weight wins.
    ext_mime: HashMap<String, String>,
    /// Literal file names (`Makefile`) → MIME type.
    name_mime: HashMap<String, String>,
    parents: HashMap<String, Vec<String>>,
    defaults: HashMap<String, Vec<String>>,
    added: HashMap<String, Vec<String>>,
}

pub(crate) fn data_dirs() -> Vec<PathBuf> {
    let mut v = Vec::new();
    let home = dirs::home_dir().unwrap_or_default();
    v.push(std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".local/share")));
    let sys = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    v.extend(sys.split(':').filter(|s| !s.is_empty()).map(PathBuf::from));
    // Flatpak and Snap export their apps here; XDG_DATA_DIRS usually lists them, but not always.
    for extra in [home.join(".local/share/flatpak/exports/share"), "/var/lib/flatpak/exports/share".into(), "/var/lib/snapd/desktop".into()]
    {
        if !v.contains(&extra) {
            v.push(extra);
        }
    }
    v
}

impl AppDb {
    /// Only the MIME type tables (globs and subclasses), without reading any applications.
    pub fn mime_types() -> AppDb {
        let mut db = AppDb::default();
        for d in data_dirs().iter().rev() {
            if let Ok(t) = std::fs::read_to_string(d.join("mime/globs2")) {
                db.add_globs(&t);
            }
            if let Ok(t) = std::fs::read_to_string(d.join("mime/subclasses")) {
                db.add_subclasses(&t);
            }
        }
        db
    }

    /// `mime` and the types it is a kind of, nearest first (`text/x-rust`, `text/plain`).
    pub fn mime_chain(&self, mime: &str) -> Vec<String> {
        let mut chain = vec![mime.to_string()];
        let mut i = 0;
        while i < chain.len() && chain.len() < 16 {
            if let Some(ps) = self.parents.get(&chain[i]) {
                chain.extend(ps.iter().filter(|p| !chain.contains(p)).cloned().collect::<Vec<_>>());
            }
            i += 1;
        }
        chain
    }

    pub fn load() -> AppDb {
        let mut db = AppDb::default();
        let dirs = data_dirs();
        // Lowest priority first, so higher-priority directories overwrite.
        for d in dirs.iter().rev() {
            if let Ok(t) = std::fs::read_to_string(d.join("mime/globs2")) {
                db.add_globs(&t);
            }
            if let Ok(t) = std::fs::read_to_string(d.join("mime/subclasses")) {
                db.add_subclasses(&t);
            }
        }
        let mut seen = std::collections::HashSet::new();
        for d in &dirs {
            let apps_dir = d.join("applications");
            collect_desktop_files(&apps_dir, &apps_dir, &mut |id, path| {
                if seen.insert(id.to_string())
                    && let Some(app) = std::fs::read_to_string(path).ok().and_then(|t| parse_desktop(id, &t))
                {
                    db.apps.push(app);
                }
            });
        }
        db.apps.sort_by_key(|a| a.name.to_lowercase());
        let home = dirs::home_dir().unwrap_or_default();
        let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".config"));
        let mut lists = vec![config.join("mimeapps.list")];
        lists.extend(dirs.iter().map(|d| d.join("applications/mimeapps.list")));
        lists.push(PathBuf::from("/etc/xdg/mimeapps.list"));
        // Highest priority first; the first list that names a default wins.
        for l in lists {
            if let Ok(t) = std::fs::read_to_string(&l) {
                db.add_mimeapps(&t);
            }
        }
        log::info!("{} applications, {} file types", db.apps.len(), db.ext_mime.len());
        db
    }

    fn add_globs(&mut self, text: &str) {
        let mut weights: HashMap<String, u32> = HashMap::new();
        for line in text.lines().filter(|l| !l.starts_with('#')) {
            let mut parts = line.split(':');
            let (Some(w), Some(mime), Some(glob)) = (parts.next(), parts.next(), parts.next()) else { continue };
            let w: u32 = w.parse().unwrap_or(50);
            if let Some(ext) = glob.strip_prefix("*.").filter(|e| !e.contains(['*', '?', '['])) {
                let key = ext.to_lowercase();
                if weights.get(&key).is_none_or(|&old| w > old) {
                    weights.insert(key.clone(), w);
                    self.ext_mime.insert(key, mime.to_string());
                }
            } else if !glob.contains(['*', '?', '[']) {
                self.name_mime.insert(glob.to_string(), mime.to_string());
            }
        }
    }

    fn add_subclasses(&mut self, text: &str) {
        for line in text.lines() {
            if let Some((child, parent)) = line.split_once(' ') {
                self.parents.entry(child.to_string()).or_default().push(parent.trim().to_string());
            }
        }
    }

    fn add_mimeapps(&mut self, text: &str) {
        let mut section = "";
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                section = line;
                continue;
            }
            let Some((mime, ids)) = line.split_once('=') else { continue };
            let ids: Vec<String> = ids.split(';').filter(|s| !s.is_empty()).map(str::to_string).collect();
            let map = match section {
                "[Default Applications]" => &mut self.defaults,
                "[Added Associations]" => &mut self.added,
                _ => continue,
            };
            map.entry(mime.trim().to_string()).or_insert(ids);
        }
    }

    /// The MIME type of a file from its name alone; folders are `inode/directory`.
    pub fn mime_for(&self, name: &str, is_dir: bool) -> String {
        if is_dir {
            return "inode/directory".into();
        }
        if let Some(m) = self.name_mime.get(name) {
            return m.clone();
        }
        // Longest extension first: "x.tar.gz" is application/x-compressed-tar, not gzip.
        let lower = name.to_lowercase();
        let mut rest = lower.as_str();
        while let Some(i) = rest.find('.') {
            rest = &rest[i + 1..];
            if let Some(m) = self.ext_mime.get(rest) {
                return m.clone();
            }
        }
        "application/octet-stream".into()
    }

    /// Applications that can open `mime`, the default first. Types without their own apps fall
    /// back to their parents (`text/x-rust` → `text/plain`); unknown files offer text editors.
    pub fn apps_for(&self, mime: &str) -> Vec<&App> {
        let mut chain = vec![mime.to_string()];
        let mut i = 0;
        while i < chain.len() && chain.len() < 16 {
            if let Some(ps) = self.parents.get(&chain[i]) {
                chain.extend(ps.iter().filter(|p| !chain.contains(p)).cloned().collect::<Vec<_>>());
            }
            i += 1;
        }
        if mime.starts_with("text/") || mime == "application/octet-stream" {
            chain.push("text/plain".into());
        }
        let mut out: Vec<&App> = Vec::new();
        fn push<'a>(app: &'a App, out: &mut Vec<&'a App>) {
            if !out.iter().any(|a| a.id == app.id) {
                out.push(app);
            }
        }
        for m in &chain {
            for id in self.defaults.get(m).into_iter().flatten().chain(self.added.get(m).into_iter().flatten()) {
                if let Some(app) = self.apps.iter().find(|a| &a.id == id) {
                    push(app, &mut out);
                }
            }
        }
        for m in &chain {
            for app in self.apps.iter().filter(|a| a.mime_types.iter().any(|t| t == m)) {
                push(app, &mut out);
            }
        }
        out
    }

    pub fn all(&self) -> &[App] {
        &self.apps
    }
}

fn collect_desktop_files(root: &Path, dir: &Path, f: &mut dyn FnMut(&str, &Path)) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect_desktop_files(root, &p, f);
        } else if p.extension().is_some_and(|x| x == "desktop")
            && let Ok(rel) = p.strip_prefix(root)
        {
            // The spec's desktop file id: sub/foo.desktop → sub-foo.desktop.
            let id = rel.to_string_lossy().replace('/', "-");
            f(&id, &p);
        }
    }
}

pub(crate) fn parse_desktop(id: &str, text: &str) -> Option<App> {
    let mut in_entry = false;
    let (mut name, mut exec, mut mime) = (None, None, Vec::new());
    let (mut terminal, mut hidden, mut is_app) = (false, false, false);
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        match k.trim() {
            "Name" => name = Some(v.trim().to_string()),
            "Exec" => exec = Some(v.trim().to_string()),
            "MimeType" => mime = v.split(';').filter(|s| !s.is_empty()).map(str::to_string).collect(),
            "Terminal" => terminal = v.trim() == "true",
            "NoDisplay" | "Hidden" => hidden |= v.trim() == "true",
            "Type" => is_app = v.trim() == "Application",
            _ => {}
        }
    }
    if !is_app || hidden {
        return None;
    }
    Some(App { id: id.to_string(), name: name?, exec: exec?, terminal, mime_types: mime })
}

/// Splits an `Exec` value into arguments and substitutes the files, following the Desktop Entry
/// spec's quoting. Files are separate arguments, never re-parsed, so no name can inject anything.
pub fn exec_argv(exec: &str, files: &[PathBuf]) -> Vec<String> {
    let mut args: Vec<String> = Vec::new();
    let mut used_files = false;
    for token in split_exec(exec) {
        match token.as_str() {
            "%f" | "%u" => {
                if let Some(f) = files.first() {
                    args.push(f.to_string_lossy().into_owned());
                }
                used_files = true;
            }
            "%F" | "%U" => {
                args.extend(files.iter().map(|f| f.to_string_lossy().into_owned()));
                used_files = true;
            }
            "%i" | "%c" | "%k" => {}
            _ => {
                // Deprecated codes (%d, %n…) are dropped; %% is a literal percent sign.
                let mut out = String::new();
                let mut chars = token.chars().peekable();
                while let Some(c) = chars.next() {
                    if c == '%' {
                        if let Some('%') = chars.next() {
                            out.push('%')
                        }
                    } else {
                        out.push(c);
                    }
                }
                if !out.is_empty() {
                    args.push(out);
                }
            }
        }
    }
    // Apps without a file code would open empty; hand them the files the way most file managers do.
    if !used_files {
        args.extend(files.iter().map(|f| f.to_string_lossy().into_owned()));
    }
    args
}

fn split_exec(exec: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let (mut in_quotes, mut any) = (false, false);
    let mut chars = exec.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                in_quotes = !in_quotes;
                any = true;
            }
            '\\' if in_quotes => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            }
            ' ' | '\t' if !in_quotes => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            _ => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_parsing() {
        let t = "[Desktop Entry]\nType=Application\nName=Editor\nExec=editor %F\nMimeType=text/plain;\n[Desktop Action new]\nName=Other\n";
        let a = parse_desktop("e.desktop", t).unwrap();
        assert_eq!(a.name, "Editor");
        assert_eq!(a.mime_types, ["text/plain"]);
        assert!(parse_desktop("x", "[Desktop Entry]\nType=Application\nName=X\nExec=x\nNoDisplay=true\n").is_none());
    }

    #[test]
    fn exec_expansion_is_injection_safe() {
        let files = vec![PathBuf::from("/tmp/a b; rm -rf ~.txt")];
        assert_eq!(exec_argv("editor --new %F", &files), ["editor", "--new", "/tmp/a b; rm -rf ~.txt"]);
        assert_eq!(exec_argv(r#""/opt/My App/run" %u"#, &files)[0], "/opt/My App/run");
        assert_eq!(exec_argv("viewer", &files), ["viewer", "/tmp/a b; rm -rf ~.txt"]);
        assert_eq!(exec_argv("app --x=100%% %i %f", &files), ["app", "--x=100%", "/tmp/a b; rm -rf ~.txt"]);
    }

    #[test]
    fn mime_lookup_and_fallbacks() {
        let mut db = AppDb::default();
        db.add_globs(
            "50:text/x-rust:*.rs\n50:application/gzip:*.gz\n50:application/x-compressed-tar:*.tar.gz\n50:text/x-makefile:Makefile\n",
        );
        db.add_subclasses("text/x-rust text/plain\n");
        db.apps.push(App {
            id: "ed.desktop".into(),
            name: "Ed".into(),
            exec: "ed".into(),
            terminal: false,
            mime_types: vec!["text/plain".into()],
        });
        assert_eq!(db.mime_for("main.RS", false), "text/x-rust");
        assert_eq!(db.mime_for("a.tar.gz", false), "application/x-compressed-tar");
        assert_eq!(db.mime_for("Makefile", false), "text/x-makefile");
        assert_eq!(db.apps_for("text/x-rust")[0].id, "ed.desktop");
        assert_eq!(db.apps_for("application/octet-stream").len(), 1);
    }
}
