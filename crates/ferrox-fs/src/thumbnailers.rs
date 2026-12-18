//! Previews of files the image decoder can't read (PDFs, videos, album covers, fonts, office
//! documents...), made by the thumbnailers the desktop installs in
//! `<data dir>/thumbnailers/*.thumbnailer`: the same programs GNOME Files and other file managers
//! run. Without one, `ffmpeg` (video) and `pdftoppm` (PDF) are used when they are installed.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use image::RgbaImage;

use crate::apps::AppDb;

/// A thumbnailer that runs longer than this is stopped; the file keeps its icon.
const TIMEOUT: Duration = Duration::from_secs(12);

pub struct Thumbnailers {
    /// MIME type → the command line, with `%s %u %i %o` still in it.
    by_mime: HashMap<String, Vec<String>>,
    mimes: AppDb,
}

/// The installed thumbnailers, read once.
pub fn shared() -> &'static Thumbnailers {
    static SHARED: OnceLock<Thumbnailers> = OnceLock::new();
    SHARED.get_or_init(Thumbnailers::load)
}

impl Thumbnailers {
    fn load() -> Thumbnailers {
        let mut by_mime = HashMap::new();
        // Highest priority first; the first thumbnailer for a type wins.
        for d in crate::apps::data_dirs() {
            let Ok(dir) = std::fs::read_dir(d.join("thumbnailers")) else { continue };
            let mut files: Vec<PathBuf> = dir.flatten().map(|e| e.path()).collect();
            files.sort();
            for f in files.iter().filter(|f| f.extension().is_some_and(|e| e == "thumbnailer")) {
                let Ok(text) = std::fs::read_to_string(f) else { continue };
                let Some((exec, mimes)) = parse(&text) else { continue };
                for m in mimes {
                    by_mime.entry(m).or_insert_with(|| exec.clone());
                }
            }
        }
        Thumbnailers { by_mime, mimes: AppDb::mime_types() }
    }

    /// The MIME type of `path` from its name.
    pub fn mime(&self, path: &Path) -> String {
        let name = path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
        self.mimes.mime_for(&name, false)
    }

    /// The commands that preview `mime`, to try in turn: the registered thumbnailer, then a
    /// built-in one (some installed thumbnailers fail outside their own desktop's session).
    fn commands_for(&self, mime: &str) -> Vec<Vec<String>> {
        let mut out: Vec<Vec<String>> = self.mimes.mime_chain(mime).iter().find_map(|m| self.by_mime.get(m)).cloned().into_iter().collect();
        out.extend(fallback(mime));
        out
    }

    /// Whether anything can preview files like `path`.
    pub fn handles(&self, path: &Path) -> bool {
        !self.commands_for(&self.mime(path)).is_empty()
    }

    /// Runs the thumbnailers for `path` until one gives a picture, no larger than `size`.
    pub fn make(&self, path: &Path, uri: &str, size: u32) -> Option<RgbaImage> {
        self.commands_for(&self.mime(path)).iter().find_map(|cmd| run_one(cmd, path, uri, size))
    }
}

fn fallback(mime: &str) -> Option<Vec<String>> {
    let words = |s: &str| s.split(' ').map(str::to_string).collect::<Vec<_>>();
    if mime.starts_with("video/") && in_path("ffmpeg") {
        // A frame a few seconds in (most videos open on black), scaled to fit `size`.
        return Some(words(
            "ffmpeg -nostdin -loglevel error -y -ss 3 -i %i -frames:v 1 -vf thumbnail,scale=%s:%s:force_original_aspect_ratio=decrease -f image2 -c:v png %o",
        ));
    }
    if mime == "application/pdf" && in_path("pdftoppm") {
        return Some(words("pdftoppm -png -singlefile -f 1 -l 1 -scale-to %s %i %O"));
    }
    None
}

fn run_one(cmd: &[String], path: &Path, uri: &str, size: u32) -> Option<RgbaImage> {
    let out = scratch_file();
    // pdftoppm adds ".png" to the name it is given (`%O`).
    let out_stem = out.with_extension("");
    let args: Vec<String> = cmd.iter().map(|a| expand(a, size, uri, path, &out, &out_stem)).collect();
    let (prog, rest) = args.split_first()?;
    let ok = run(Command::new(prog).args(rest));
    let img = if ok { crate::preview::load_image(&out, size) } else { None };
    let _ = std::fs::remove_file(&out);
    img
}

/// `Exec` (split into words) and `MimeType` of a `.thumbnailer` file whose program is installed.
fn parse(text: &str) -> Option<(Vec<String>, Vec<String>)> {
    let (mut exec, mut try_exec, mut mimes) = (None, None, Vec::new());
    let mut in_entry = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            in_entry = line == "[Thumbnailer Entry]";
            continue;
        }
        let Some((k, v)) = line.split_once('=').filter(|_| in_entry) else { continue };
        match k.trim() {
            "Exec" => exec = Some(split_exec(v.trim())),
            "TryExec" => try_exec = Some(v.trim().to_string()),
            "MimeType" => mimes = v.split(';').map(str::trim).filter(|m| !m.is_empty()).map(str::to_string).collect(),
            _ => {}
        }
    }
    let exec = exec.filter(|e| !e.is_empty())?;
    let program = try_exec.unwrap_or_else(|| exec[0].clone());
    (in_path(&program) && !mimes.is_empty()).then_some((exec, mimes))
}

/// Splits an `Exec` line into words, honouring double quotes and backslash escapes.
fn split_exec(s: &str) -> Vec<String> {
    let (mut words, mut cur, mut quoted, mut any) = (Vec::new(), String::new(), false, false);
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            '\\' if quoted => cur.extend(chars.next()),
            c if c.is_whitespace() && !quoted => {
                if any || !cur.is_empty() {
                    words.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        words.push(cur);
    }
    words
}

/// Replaces the field codes in one argument.
fn expand(arg: &str, size: u32, uri: &str, input: &Path, out: &Path, out_stem: &Path) -> String {
    let mut s = String::new();
    let mut chars = arg.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            s.push(c);
            continue;
        }
        match chars.next() {
            Some('s') => s.push_str(&size.to_string()),
            Some('u') => s.push_str(uri),
            Some('i') => s.push_str(&input.to_string_lossy()),
            Some('o') => s.push_str(&out.to_string_lossy()),
            Some('O') => s.push_str(&out_stem.to_string_lossy()),
            Some('%') => s.push('%'),
            _ => {}
        }
    }
    s
}

fn in_path(program: &str) -> bool {
    if program.contains('/') {
        return Path::new(program).is_file();
    }
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(program).is_file()))
}

/// A fresh name for a thumbnailer's output in a folder only this user can read.
fn scratch_file() -> PathBuf {
    static N: AtomicU64 = AtomicU64::new(0);
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .unwrap_or_else(|| dirs::cache_dir().unwrap_or_else(std::env::temp_dir));
    let dir = base.join("ferrox-thumbs");
    {
        use std::os::unix::fs::DirBuilderExt;
        let _ = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir);
    }
    dir.join(format!("{}-{}.png", std::process::id(), N.fetch_add(1, Ordering::Relaxed)))
}

/// Runs a command quietly, stopping it after `TIMEOUT`. True when it succeeded.
fn run(cmd: &mut Command) -> bool {
    let Ok(mut child) = cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() else { return false };
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if start.elapsed() < TIMEOUT => std::thread::sleep(Duration::from_millis(15)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exec_lines_split_and_expand() {
        assert_eq!(split_exec(r#"papers-thumbnailer -s %s %u "%o""#), ["papers-thumbnailer", "-s", "%s", "%u", "%o"]);
        assert_eq!(split_exec(r#"a "b c" "d\"e""#), ["a", "b c", "d\"e"]);
        let (i, o) = (Path::new("/x/a b.pdf"), Path::new("/t/1.png"));
        assert_eq!(expand("%s", 256, "file:///x/a%20b.pdf", i, o, Path::new("/t/1")), "256");
        assert_eq!(expand("%u", 256, "file:///x/a%20b.pdf", i, o, Path::new("/t/1")), "file:///x/a%20b.pdf");
        assert_eq!(expand("--in=%i", 256, "", i, o, Path::new("/t/1")), "--in=/x/a b.pdf");
        assert_eq!(expand("%O", 256, "", i, o, Path::new("/t/1")), "/t/1");
        assert_eq!(expand("100%%", 256, "", i, o, Path::new("/t/1")), "100%");
    }

    #[test]
    fn entries_without_their_program_are_skipped() {
        let t = "[Thumbnailer Entry]\nTryExec=sh\nExec=sh -c x %o\nMimeType=application/pdf;video/mp4;\n";
        let (exec, mimes) = parse(t).unwrap();
        assert_eq!(exec[0], "sh");
        assert_eq!(mimes, ["application/pdf", "video/mp4"]);
        assert!(parse("[Thumbnailer Entry]\nExec=no-such-program-here %o\nMimeType=a/b;\n").is_none());
    }
}
