//! Archives: browsed like folders, extracted, created.
//!
//! | Format | Browse / extract | Create |
//! |---|---|---|
//! | zip (and jar, cbz) | yes, with ZipCrypto / AES passwords | yes, on every core |
//! | 7z | yes, with passwords | yes, LZMA2 on every core |
//! | rar 1.5 - 5 (and cbr, volume sets) | yes, with passwords | no (RAR is closed) |
//! | tar, tar.gz, tar.bz2, tar.xz, tar.zst | yes | tar.gz, tar.xz, tar.zst, on every core |
//! | gz, bz2, xz, zst (one file) | yes | no |
//!
//! ZIP, 7z and RAR are read by `rarchive` (pure Rust, members decoded in parallel), the tar
//! family by `tar` and the codecs' own crates. Writing ZIP is done here (see [`zipw`]). Parts of
//! this module (the format table, 7z solid blocks, the extraction sink), `zipw` and `pardeflate`
//! are derived from RustyFiles' rf-archive, MIT licensed, Copyright (c) 2026 Özer Güzel
//! (gelenmedya); its notice is in THIRD-PARTY-NOTICES.md.
//!
//! Extraction never overwrites: everything is unpacked into a new hidden folder inside the
//! destination and then moved into place under free names, so a failure or a cancel leaves
//! nothing behind. Names that climb out (`..`, absolute) are refused, and links inside archives
//! are not made (they could point anywhere). Every function here blocks: call them off the UI
//! thread.

mod pardeflate;
mod zipw;

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ferrox_core::names;

// ── formats ──────────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Codec {
    Plain,
    Gz,
    Bz2,
    Xz,
    Zst,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Zip,
    SevenZ,
    Rar,
    Tar(Codec),
    /// One compressed file (`notes.txt.gz`).
    Single(Codec),
}

const SUFFIXES: &[(&str, Kind)] = &[
    (".tar.gz", Kind::Tar(Codec::Gz)),
    (".tgz", Kind::Tar(Codec::Gz)),
    (".tar.bz2", Kind::Tar(Codec::Bz2)),
    (".tbz2", Kind::Tar(Codec::Bz2)),
    (".tbz", Kind::Tar(Codec::Bz2)),
    (".tar.xz", Kind::Tar(Codec::Xz)),
    (".txz", Kind::Tar(Codec::Xz)),
    (".tar.zst", Kind::Tar(Codec::Zst)),
    (".tzst", Kind::Tar(Codec::Zst)),
    (".tar", Kind::Tar(Codec::Plain)),
    (".zip", Kind::Zip),
    (".jar", Kind::Zip),
    (".cbz", Kind::Zip),
    (".7z", Kind::SevenZ),
    (".rar", Kind::Rar),
    (".cbr", Kind::Rar),
    (".gz", Kind::Single(Codec::Gz)),
    (".bz2", Kind::Single(Codec::Bz2)),
    (".xz", Kind::Single(Codec::Xz)),
    (".zst", Kind::Single(Codec::Zst)),
];

/// The archive a file name says it is.
pub fn kind_of_name(name: &str) -> Option<Kind> {
    let lower = name.to_lowercase();
    SUFFIXES.iter().find(|(s, _)| lower.len() > s.len() && lower.ends_with(s)).map(|(_, k)| *k)
}

/// Whether Ferrox opens this file like a folder (by its name).
pub fn is_archive(name: &str) -> bool {
    kind_of_name(name).is_some()
}

/// The name without the archive's extension (`photos.tar.gz` → `photos`).
pub fn stem(name: &str) -> &str {
    let lower = name.to_lowercase();
    let stem = match SUFFIXES.iter().find(|(s, _)| lower.len() > s.len() && lower.ends_with(s)) {
        Some((s, _)) => &name[..name.len() - s.len()],
        None => name,
    };
    // A volume set ("photos.part1.rar") is named after the set, not its first part.
    match stem.rsplit_once('.') {
        Some((base, part))
            if !base.is_empty()
                && part.len() > 4
                && part[..4].eq_ignore_ascii_case("part")
                && part[4..].bytes().all(|b| b.is_ascii_digit()) =>
        {
            base
        }
        _ => stem,
    }
}

/// For a path inside an archive (`/home/me/a.zip/docs/x.txt`): the archive and the member
/// (`docs/x.txt`). `None` for an ordinary path.
pub fn split(path: &Path) -> Option<(PathBuf, String)> {
    // The path itself is an archive, not inside one: start from its folder.
    let mut archive = path.parent()?;
    while let Some(parent) = archive.parent() {
        if archive.file_name().and_then(|n| n.to_str()).is_some_and(is_archive) && archive.is_file() {
            break;
        }
        archive = parent;
    }
    // Reached the root: no archive on the way.
    archive.parent()?;
    let inner = path.strip_prefix(archive).ok()?.to_string_lossy().into_owned();
    Some((archive.to_path_buf(), inner))
}

// ── errors and control ───────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    NeedsPassword,
    WrongPassword,
    Cancelled,
    NoRoom {
        need: u64,
        free: u64,
    },
    /// What can't be read, and why.
    Unsupported(String),
    Damaged(String),
    Io(String),
    Other(String),
}

impl Error {
    pub(crate) fn io(path: &Path, e: io::Error) -> Self {
        Error::Io(format!("{}: {e}", path.display()))
    }

    pub(crate) fn write(e: io::Error) -> Self {
        if e.raw_os_error() == Some(libc::ENOSPC) {
            return Error::NoRoom { need: 0, free: 0 };
        }
        Error::Io(format!("Couldn't write: {e}"))
    }

    fn rar(e: rarchive::Error) -> Self {
        use rarchive::Error as R;
        match e {
            R::NeedPassword => Error::NeedsPassword,
            R::BadPassword => Error::WrongPassword,
            R::NotArchive => Error::Damaged("This isn't an archive Ferrox can read, or it is damaged".into()),
            R::OldFormat => Error::Unsupported("RAR 1.3 and 1.4 archives are too old to read".into()),
            R::Unsupported(what) => Error::Unsupported(format!("Not supported: {what}")),
            R::Corrupt(what) => Error::Damaged(format!("The archive is damaged ({what})")),
            R::BadChecksum(name) => Error::Damaged(format!("{name} is damaged (its checksum doesn't match)")),
            R::Io(e) => Error::Io(e.to_string()),
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NeedsPassword => f.write_str("This archive needs a password"),
            Error::WrongPassword => f.write_str("The password is wrong"),
            Error::Cancelled => f.write_str("Cancelled"),
            Error::NoRoom { need, free } if *need > 0 => write!(
                f,
                "Not enough space: it needs {} and {} is free",
                ferrox_core::format::size(*need),
                ferrox_core::format::size(*free)
            ),
            Error::NoRoom { .. } => f.write_str("The disk is full"),
            Error::Unsupported(s) | Error::Damaged(s) | Error::Io(s) | Error::Other(s) => f.write_str(s),
        }
    }
}

/// A job's cancel flag and byte counter.
pub struct Ctl<'a> {
    pub cancel: &'a AtomicBool,
    pub done: &'a AtomicU64,
    pub total: &'a AtomicU64,
}

impl Ctl<'_> {
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

// ── passwords ────────────────────────────────────────────────────────────────────────────────

/// Passwords typed for archives this session, kept in memory only (never written anywhere).
static PASSWORDS: Mutex<Vec<(PathBuf, zeroize::Zeroizing<String>)>> = Mutex::new(Vec::new());

/// Remembers `password` for `archive` until Ferrox quits.
pub fn remember_password(archive: &Path, password: &str) {
    let mut all = PASSWORDS.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|(p, _)| p != archive);
    all.push((archive.to_path_buf(), zeroize::Zeroizing::new(password.to_string())));
}

/// The password typed for `archive` this session, if any.
pub fn password_for(archive: &Path) -> Option<zeroize::Zeroizing<String>> {
    PASSWORDS.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(p, _)| p == archive).map(|(_, pw)| pw.clone())
}

// ── the index: what is inside ────────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct Member {
    /// `docs/notes.txt`: `/`-separated, no leading or trailing `/`.
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub packed: u64,
    /// Unix milliseconds; 0 when unknown.
    pub modified_ms: i64,
    pub encrypted: bool,
    pub is_link: bool,
}

impl Member {
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }
}

#[derive(Debug)]
pub struct Index {
    pub kind: Kind,
    pub members: Vec<Member>,
    /// Members left out for names that climb out of the archive (`..`, absolute).
    pub refused: usize,
    children: HashMap<String, Vec<u32>>,
}

impl Index {
    fn build(kind: Kind, raw: Vec<Member>) -> Index {
        let mut members: Vec<Member> = Vec::with_capacity(raw.len());
        let mut at: HashMap<String, u32> = HashMap::with_capacity(raw.len());
        let mut refused = 0;
        for mut m in raw {
            let Some(clean) = clean(&m.path) else {
                refused += 1;
                continue;
            };
            m.path = clean;
            // Folders the archive doesn't list on their own.
            let mut end = 0;
            while let Some(i) = m.path[end..].find('/') {
                let dir = &m.path[..end + i];
                if !at.contains_key(dir) {
                    at.insert(dir.to_string(), members.len() as u32);
                    members.push(Member {
                        path: dir.to_string(),
                        is_dir: true,
                        size: 0,
                        packed: 0,
                        modified_ms: m.modified_ms,
                        encrypted: false,
                        is_link: false,
                    });
                }
                end += i + 1;
            }
            match at.get(&m.path) {
                // A folder listed after its contents (or twice): the listed one has the time.
                Some(&i) if members[i as usize].is_dir && m.is_dir => members[i as usize].modified_ms = m.modified_ms,
                Some(&i) => members[i as usize] = m,
                None => {
                    at.insert(m.path.clone(), members.len() as u32);
                    members.push(m);
                }
            }
        }
        let mut children: HashMap<String, Vec<u32>> = HashMap::new();
        for (i, m) in members.iter().enumerate() {
            let parent = m.path.rsplit_once('/').map_or("", |(p, _)| p);
            children.entry(parent.to_string()).or_default().push(i as u32);
        }
        Index { kind, members, refused, children }
    }

    /// What is directly inside `dir` (`""` is the top).
    pub fn children(&self, dir: &str) -> impl Iterator<Item = &Member> {
        self.children.get(dir.trim_matches('/')).into_iter().flatten().map(|&i| &self.members[i as usize])
    }

    pub fn has_dir(&self, dir: &str) -> bool {
        let dir = dir.trim_matches('/');
        dir.is_empty() || self.children.contains_key(dir) || self.members.iter().any(|m| m.is_dir && m.path == dir)
    }

    pub fn encrypted(&self) -> bool {
        self.members.iter().any(|m| m.encrypted)
    }

    /// Bytes of the files under these members (each a file or a folder).
    pub fn size_of(&self, selected: &[String]) -> u64 {
        self.members.iter().filter(|m| !m.is_dir && wanted(&m.path, Some(selected))).map(|m| m.size).sum()
    }
}

/// A member's name made safe: `\` and `/` both separate, `.` and empty parts dropped. `None`
/// when it climbs out (`..`), holds a NUL, or is empty.
fn clean(name: &str) -> Option<String> {
    let mut parts = Vec::new();
    for p in name.split(['/', '\\']) {
        match p {
            "" | "." => {}
            ".." => return None,
            p if p.contains('\0') => return None,
            p => parts.push(p),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn wanted(path: &str, selected: Option<&[String]>) -> bool {
    match selected {
        None => true,
        Some(sel) => sel.iter().any(|s| path == s || (path.starts_with(s.as_str()) && path.as_bytes().get(s.len()) == Some(&b'/'))),
    }
}

fn ms(t: Option<SystemTime>) -> i64 {
    t.and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as i64)
}

/// A ZIP's MS-DOS date and time, in the local time it was made in.
fn dos_ms(dos: u32) -> i64 {
    use chrono::TimeZone;
    let (date, time) = ((dos >> 16) as u16, dos as u16);
    let local = chrono::Local
        .with_ymd_and_hms(
            1980 + i32::from(date >> 9),
            u32::from((date >> 5) & 15),
            u32::from(date & 31),
            u32::from(time >> 11),
            u32::from((time >> 5) & 63),
            u32::from(time & 31) * 2,
        )
        .earliest();
    local.map_or(0, |t| t.timestamp_millis())
}

/// Reads what is inside an archive. Tar files are read through (a compressed one has no index).
pub fn index(path: &Path, password: Option<&str>) -> Result<Index, Error> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let kind = kind_of_name(&name).ok_or_else(|| Error::Unsupported(format!("{name} isn't an archive")))?;
    let members = match kind {
        Kind::Zip | Kind::SevenZ | Kind::Rar => {
            let a = rarchive::Archive::open_with_password(path, password).map_err(Error::rar)?;
            a.entries()
                .iter()
                .map(|e| Member {
                    path: e.name.clone(),
                    is_dir: e.is_dir,
                    size: if e.is_dir { 0 } else { e.size },
                    packed: e.packed_size,
                    modified_ms: match (e.mtime, e.dos_time) {
                        (Some(t), _) => ms(Some(t)),
                        (None, Some(d)) => dos_ms(d),
                        _ => 0,
                    },
                    encrypted: e.encrypted,
                    is_link: is_link(e),
                })
                .collect()
        }
        Kind::Tar(codec) => {
            let file = File::open(path).map_err(|e| Error::io(path, e))?;
            let mut tar = tar::Archive::new(decoder(codec, file)?);
            let mut out = Vec::new();
            for entry in tar.entries().map_err(|e| Error::Damaged(e.to_string()))? {
                let entry = entry.map_err(|e| Error::Damaged(e.to_string()))?;
                let h = entry.header();
                let t = h.entry_type();
                if !(t.is_file() || t.is_dir() || t.is_symlink() || t.is_hard_link() || t == tar::EntryType::Continuous) {
                    continue;
                }
                out.push(Member {
                    path: String::from_utf8_lossy(&entry.path_bytes()).into_owned(),
                    is_dir: t.is_dir(),
                    size: if t.is_dir() { 0 } else { h.size().unwrap_or(0) },
                    packed: 0,
                    modified_ms: h.mtime().map_or(0, |s| s as i64 * 1000),
                    encrypted: false,
                    is_link: t.is_symlink() || t.is_hard_link(),
                });
                if out.len() > 5_000_000 {
                    return Err(Error::Unsupported("More than five million items".into()));
                }
            }
            out
        }
        Kind::Single(_) => {
            let m = fs::metadata(path).map_err(|e| Error::io(path, e))?;
            vec![Member {
                path: stem(&name).to_string(),
                is_dir: false,
                size: single_size(path, kind).unwrap_or(0),
                packed: m.len(),
                modified_ms: ms(m.modified().ok()),
                encrypted: false,
                is_link: false,
            }]
        }
    };
    Ok(Index::build(kind, members))
}

/// A gzip file's unpacked size, from its trailer (exact below 4 GiB).
fn single_size(path: &Path, kind: Kind) -> Option<u64> {
    use std::io::{Seek, SeekFrom};
    if kind != Kind::Single(Codec::Gz) {
        return None;
    }
    let mut f = File::open(path).ok()?;
    f.seek(SeekFrom::End(-4)).ok()?;
    let mut b = [0u8; 4];
    f.read_exact(&mut b).ok()?;
    Some(u64::from(u32::from_le_bytes(b)))
}

type Cached = (PathBuf, (u64, i64, Option<String>), Arc<Index>);

/// The last few archives read, kept while they don't change (browsing reads one many times).
static CACHE: Mutex<Vec<Cached>> = Mutex::new(Vec::new());

/// [`index`], remembered for as long as the file stays the same.
pub fn cached_index(path: &Path, password: Option<&str>) -> Result<Arc<Index>, Error> {
    let m = fs::metadata(path).map_err(|e| Error::io(path, e))?;
    let stamp = (m.len(), m.mtime() * 1_000_000_000 + m.mtime_nsec(), password.map(str::to_string));
    {
        let cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, _, i)) = cache.iter().find(|(p, s, _)| p == path && *s == stamp) {
            return Ok(i.clone());
        }
    }
    let i = Arc::new(index(path, password)?);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    cache.retain(|(p, _, _)| p != path);
    cache.insert(0, (path.to_path_buf(), stamp, i.clone()));
    cache.truncate(4);
    Ok(i)
}

fn decoder(codec: Codec, file: File) -> Result<Box<dyn Read + Send>, Error> {
    let threads = pardeflate::threads() as u32;
    Ok(match codec {
        Codec::Plain => Box::new(BufReader::with_capacity(1 << 20, file)),
        Codec::Gz => Box::new(flate2::read::MultiGzDecoder::new(BufReader::with_capacity(1 << 20, file))),
        Codec::Bz2 => Box::new(bzip2::read::MultiBzDecoder::new(BufReader::with_capacity(1 << 20, file))),
        Codec::Xz => Box::new(lzma_rust2::XzReaderMt::new(file, true, threads).map_err(|e| Error::Damaged(e.to_string()))?),
        Codec::Zst => Box::new(zstd::stream::read::Decoder::new(file).map_err(|e| Error::Damaged(e.to_string()))?),
    })
}

/// A new, private folder to take files out of an archive into, to open them. Folders from
/// earlier days are cleared on the way.
pub fn open_dir() -> Result<PathBuf, Error> {
    let root = dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("ferrox").join("from-archives");
    fs::create_dir_all(&root).map_err(|e| Error::io(&root, e))?;
    let _ = fs::set_permissions(&root, fs::Permissions::from_mode(0o700));
    let day = Duration::from_secs(24 * 3600);
    for e in fs::read_dir(&root).into_iter().flatten().flatten() {
        let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age > day);
        if old {
            let _ = fs::remove_dir_all(e.path());
        }
    }
    // A plain name: apps show the folder in their title bar.
    static N: AtomicU64 = AtomicU64::new(0);
    loop {
        let p = root.join(format!("{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        match fs::create_dir(&p) {
            Ok(()) => return Ok(p),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(Error::io(&root, e)),
        }
    }
}

// ── extracting ───────────────────────────────────────────────────────────────────────────────

/// Where extracted items go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// "Extract Here": one item at the top lands as it is; several go into a new folder
    /// named after the archive.
    Smart,
    /// The chosen members land in the destination as they are (dragged out of an archive).
    Plain,
}

/// What to extract.
#[derive(Debug, Clone, Default)]
pub struct Selection {
    /// These members and everything under them; `None` for all.
    pub members: Option<Vec<String>>,
    /// The folder the members are in, dropped from their paths (`docs` for `docs/a.txt`).
    pub base: String,
}

/// Extracts `archive` into `dest`. Returns the items it created there.
pub fn extract(
    archive: &Path,
    sel: &Selection,
    dest: &Path,
    place: Place,
    password: Option<&str>,
    ctl: &Ctl,
) -> Result<Vec<PathBuf>, Error> {
    let name = archive.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let kind = kind_of_name(&name).ok_or_else(|| Error::Unsupported(format!("{name} isn't an archive")))?;
    sweep_leftovers(dest);
    let work = unpack_dir(dest)?;
    let r = match kind {
        Kind::Zip | Kind::SevenZ | Kind::Rar => extract_rar(archive, sel, &work, password, ctl),
        Kind::Tar(codec) => extract_tar(archive, codec, sel, &work, ctl),
        Kind::Single(codec) => extract_single(archive, codec, &work, ctl),
    };
    let placed = r.and_then(|()| {
        if ctl.cancelled() {
            return Err(Error::Cancelled);
        }
        settle(&work, dest, stem(&name), place)
    });
    if placed.is_err() {
        let _ = fs::remove_dir_all(&work);
    }
    placed
}

/// A new, hidden folder in `dest` to unpack into.
/// Removes what a Ferrox that was killed mid-job left in `dir`: its hidden unpacking folders and
/// half-written archives. Only names Ferrox makes, and only of processes that are gone.
fn sweep_leftovers(dir: &Path) {
    let gone = |pid: &str| pid.parse::<u32>().is_ok_and(|p| p != std::process::id() && !Path::new(&format!("/proc/{p}")).exists());
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name();
        let Some(name) = name.to_str() else { continue };
        let pid = if let Some(rest) = name.strip_prefix(".ferrox-unpacking-") {
            rest.split_once('-').map(|(pid, _)| pid)
        } else if let Some(rest) = name.strip_suffix(".ferrox-part").filter(|_| name.starts_with('.')) {
            rest.rsplit_once('.').map(|(_, pid)| pid)
        } else {
            None
        };
        if pid.is_some_and(gone) {
            let p = e.path();
            // Never follow a link someone put there.
            match fs::symlink_metadata(&p) {
                Ok(m) if m.is_dir() => {
                    let _ = fs::remove_dir_all(&p);
                }
                Ok(_) => {
                    let _ = fs::remove_file(&p);
                }
                Err(_) => {}
            }
        }
    }
}

fn unpack_dir(dest: &Path) -> Result<PathBuf, Error> {
    static N: AtomicU64 = AtomicU64::new(0);
    loop {
        let n = N.fetch_add(1, Ordering::Relaxed);
        let p = dest.join(format!(".ferrox-unpacking-{}-{n}", std::process::id()));
        match fs::create_dir(&p) {
            Ok(()) => return Ok(p),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(Error::io(dest, e)),
        }
    }
}

/// Moves what was unpacked into `dest`, under free names.
fn settle(work: &Path, dest: &Path, stem: &str, place: Place) -> Result<Vec<PathBuf>, Error> {
    let tops: Vec<PathBuf> = fs::read_dir(work).map_err(|e| Error::io(work, e))?.flatten().map(|e| e.path()).collect();
    if place == Place::Smart && tops.len() != 1 {
        let to = free(dest, if stem.is_empty() { "Archive" } else { stem }, true);
        crate::sys::rename_noreplace(work, &to).map_err(|e| Error::io(&to, e))?;
        return Ok(vec![to]);
    }
    let mut out = Vec::new();
    for t in tops {
        let name = t.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let to = free(dest, &name, t.is_dir());
        crate::sys::rename_noreplace(&t, &to).map_err(|e| Error::io(&to, e))?;
        out.push(to);
    }
    let _ = fs::remove_dir(work);
    Ok(out)
}

fn free(dir: &Path, name: &str, is_dir: bool) -> PathBuf {
    dir.join(names::unique_name(name, is_dir, |n| dir.join(n).symlink_metadata().is_ok()))
}

/// Refuses an extraction that can't fit, before anything is written.
fn room(dest: &Path, need: u64) -> Result<(), Error> {
    match crate::sys::statvfs(dest) {
        Some(s) if need > s.free => Err(Error::NoRoom { need, free: s.free }),
        _ => Ok(()),
    }
}

/// The member's path below the selection's base, made safe. `None`: not wanted.
fn relative(path: &str, sel: &Selection) -> Option<String> {
    let path = clean(path)?;
    if !wanted(&path, sel.members.as_deref()) {
        return None;
    }
    let base = sel.base.trim_matches('/');
    if base.is_empty() {
        return Some(path);
    }
    path.strip_prefix(base).and_then(|r| r.strip_prefix('/')).map(str::to_string)
}

/// A new file at `want` (a free variant of its name if two members share it).
fn create(want: &Path) -> Result<(File, PathBuf), Error> {
    if let Some(parent) = want.parent() {
        fs::create_dir_all(parent).map_err(|e| Error::io(parent, e))?;
    }
    let mut at = want.to_path_buf();
    loop {
        match fs::OpenOptions::new().write(true).create_new(true).open(&at) {
            Ok(f) => return Ok((f, at)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                let (dir, name) = (want.parent().unwrap_or(Path::new("/")), want.file_name().unwrap_or_default().to_string_lossy());
                at = free(dir, &name, false);
            }
            Err(e) => return Err(Error::io(&at, e)),
        }
    }
}

fn finish_file(f: File, at: &Path, mtime: Option<SystemTime>, exec: bool) {
    if let Some(t) = mtime {
        let _ = f.set_modified(t);
    }
    if exec {
        let _ = fs::set_permissions(at, fs::Permissions::from_mode(0o755));
    }
}

struct Shared<'a> {
    work: &'a Path,
    sel: &'a Selection,
    ctl: &'a Ctl<'a>,
    error: Mutex<Option<Error>>,
}

struct DiskSink<'a> {
    sh: &'a Shared<'a>,
    open: Option<(BufWriter<File>, PathBuf, Option<SystemTime>, bool)>,
}

impl DiskSink<'_> {
    fn fail(&self, e: Error) -> io::Error {
        self.sh.error.lock().unwrap_or_else(|p| p.into_inner()).get_or_insert(e);
        io::Error::other("extraction stopped")
    }
}

impl rarchive::Sink for DiskSink<'_> {
    fn begin(&mut self, e: &rarchive::Entry) -> io::Result<bool> {
        if self.sh.ctl.cancelled() {
            return Err(self.fail(Error::Cancelled));
        }
        if is_link(e) {
            return Ok(false);
        }
        let Some(rel) = relative(&e.name, self.sh.sel) else { return Ok(false) };
        let want = self.sh.work.join(&rel);
        if e.is_dir {
            fs::create_dir_all(&want).map_err(|x| self.fail(Error::io(&want, x)))?;
            return Ok(false);
        }
        let (f, at) = create(&want).map_err(|x| self.fail(x))?;
        // A ZIP made on Unix keeps the mode in the high half of its attributes.
        let mode = (e.attributes >> 16) as u32;
        let exec = mode & 0o170000 == 0o100000 && mode & 0o111 != 0;
        let mtime = e.mtime.or_else(|| e.dos_time.map(|d| UNIX_EPOCH + Duration::from_millis(dos_ms(d).max(0) as u64)));
        self.open = Some((BufWriter::with_capacity(1 << 20, f), at, mtime, exec));
        Ok(true)
    }

    fn data(&mut self, b: &[u8]) -> io::Result<()> {
        if self.sh.ctl.cancelled() {
            return Err(self.fail(Error::Cancelled));
        }
        if let Some((w, ..)) = self.open.as_mut()
            && let Err(x) = w.write_all(b)
        {
            return Err(self.fail(Error::write(x)));
        }
        self.sh.ctl.done.fetch_add(b.len() as u64, Ordering::Relaxed);
        Ok(())
    }

    fn end(&mut self, _: &rarchive::Entry) -> io::Result<()> {
        let Some((w, at, mtime, exec)) = self.open.take() else { return Ok(()) };
        match w.into_inner() {
            Ok(f) => {
                finish_file(f, &at, mtime, exec);
                Ok(())
            }
            Err(x) => Err(self.fail(Error::write(x.into_error()))),
        }
    }
}

impl Drop for DiskSink<'_> {
    fn drop(&mut self) {
        // A member cut short (an error, a cancel, a bad checksum) leaves no half file.
        if let Some((w, at, ..)) = self.open.take() {
            drop(w);
            let _ = fs::remove_file(at);
        }
    }
}

/// A link: one `rarchive` knows of, or a Unix symlink a ZIP keeps as a file holding its target
/// (the type is in the high half of the attributes).
fn is_link(e: &rarchive::Entry) -> bool {
    e.is_link || (e.attributes >> 16) as u32 & 0o170000 == 0o120000
}

fn extract_rar(archive: &Path, sel: &Selection, work: &Path, password: Option<&str>, ctl: &Ctl) -> Result<(), Error> {
    let a = rarchive::Archive::open_with_password(archive, password).map_err(Error::rar)?;
    if let Some((e, why)) = a.unsupported() {
        return Err(Error::Unsupported(format!("{} ({})", Error::rar(why), e.name)));
    }
    if a.needs_password() {
        if password.is_none() {
            return Err(Error::NeedsPassword);
        }
        a.verify_password().map_err(Error::rar)?;
    }
    let total: u64 = a.entries().iter().filter(|e| !e.is_dir && !is_link(e) && relative(&e.name, sel).is_some()).map(|e| e.size).sum();
    ctl.total.store(total, Ordering::Relaxed);
    room(work, total)?;
    let sh = Shared { work, sel, ctl, error: Mutex::new(None) };
    let r = a.extract_parallel(rarchive::threads(), || DiskSink { sh: &sh, open: None });
    if let Some(e) = sh.error.into_inner().unwrap_or_else(|p| p.into_inner()) {
        return Err(e);
    }
    r.map_err(Error::rar)
}

/// Counts the compressed bytes read: a tar's progress, known without reading it twice.
struct Counted<'a> {
    inner: File,
    ctl: &'a Ctl<'a>,
}

impl io::Seek for Counted<'_> {
    fn seek(&mut self, pos: io::SeekFrom) -> io::Result<u64> {
        self.inner.seek(pos)
    }
}

impl Read for Counted<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.ctl.cancelled() {
            return Err(io::Error::other("cancelled"));
        }
        let n = self.inner.read(buf)?;
        self.ctl.done.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

fn counted_decoder<'a>(codec: Codec, archive: &Path, ctl: &'a Ctl<'a>) -> Result<Box<dyn Read + 'a>, Error> {
    let file = File::open(archive).map_err(|e| Error::io(archive, e))?;
    ctl.total.store(file.metadata().map_or(0, |m| m.len()), Ordering::Relaxed);
    let inner = Counted { inner: file, ctl };
    let threads = pardeflate::threads() as u32;
    Ok(match codec {
        Codec::Plain => Box::new(BufReader::with_capacity(1 << 20, inner)),
        Codec::Gz => Box::new(flate2::read::MultiGzDecoder::new(BufReader::with_capacity(1 << 20, inner))),
        Codec::Bz2 => Box::new(bzip2::read::MultiBzDecoder::new(BufReader::with_capacity(1 << 20, inner))),
        // Blocks decoded on every core (an xz made by one thread has one block: no faster).
        Codec::Xz => Box::new(lzma_rust2::XzReaderMt::new(inner, true, threads).map_err(|e| Error::Damaged(e.to_string()))?),
        Codec::Zst => Box::new(zstd::stream::read::Decoder::new(inner).map_err(|e| Error::Damaged(e.to_string()))?),
    })
}

fn stop_reason(e: io::Error, ctl: &Ctl) -> Error {
    if ctl.cancelled() { Error::Cancelled } else { Error::Damaged(format!("The archive is damaged or cut short ({e})")) }
}

fn extract_tar(archive: &Path, codec: Codec, sel: &Selection, work: &Path, ctl: &Ctl) -> Result<(), Error> {
    let mut tar = tar::Archive::new(counted_decoder(codec, archive, ctl)?);
    let mut buf = vec![0u8; 1 << 20];
    for entry in tar.entries().map_err(|e| stop_reason(e, ctl))? {
        let mut entry = entry.map_err(|e| stop_reason(e, ctl))?;
        let t = entry.header().entry_type();
        let Some(rel) = relative(&String::from_utf8_lossy(&entry.path_bytes()), sel) else { continue };
        let want = work.join(&rel);
        if t.is_dir() {
            fs::create_dir_all(&want).map_err(|e| Error::io(&want, e))?;
            continue;
        }
        if !(t.is_file() || t == tar::EntryType::Continuous) {
            // Links, devices, FIFOs: not made.
            continue;
        }
        let (f, at) = create(&want)?;
        let mut w = BufWriter::with_capacity(1 << 20, f);
        loop {
            let n = entry.read(&mut buf).map_err(|e| {
                let _ = fs::remove_file(&at);
                stop_reason(e, ctl)
            })?;
            if n == 0 {
                break;
            }
            w.write_all(&buf[..n]).map_err(Error::write)?;
        }
        let f = w.into_inner().map_err(|e| Error::write(e.into_error()))?;
        let mtime = entry.header().mtime().ok().map(|s| UNIX_EPOCH + Duration::from_secs(s));
        let exec = entry.header().mode().is_ok_and(|m| m & 0o111 != 0);
        finish_file(f, &at, mtime, exec);
    }
    Ok(())
}

fn extract_single(archive: &Path, codec: Codec, work: &Path, ctl: &Ctl) -> Result<(), Error> {
    let name = archive.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut r = counted_decoder(codec, archive, ctl)?;
    let (f, at) = create(&work.join(stem(&name)))?;
    let mut w = BufWriter::with_capacity(1 << 20, f);
    io::copy(&mut r, &mut w).map_err(|e| stop_reason(e, ctl))?;
    let f = w.into_inner().map_err(|e| Error::write(e.into_error()))?;
    finish_file(f, &at, fs::metadata(archive).and_then(|m| m.modified()).ok(), false);
    Ok(())
}

// ── creating ─────────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Zip,
    TarGz,
    TarXz,
    TarZst,
    SevenZ,
}

impl Format {
    pub const ALL: [Format; 5] = [Format::Zip, Format::TarGz, Format::TarXz, Format::TarZst, Format::SevenZ];

    pub fn ext(self) -> &'static str {
        match self {
            Format::Zip => "zip",
            Format::TarGz => "tar.gz",
            Format::TarXz => "tar.xz",
            Format::TarZst => "tar.zst",
            Format::SevenZ => "7z",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Fast,
    Normal,
    Best,
}

/// One thing to put in an archive.
pub(crate) struct Item {
    pub path: PathBuf,
    /// Its name in the archive, `/`-separated.
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub mtime: Option<SystemTime>,
    pub mode: u32,
    /// A link's target (links are stored as links, not followed).
    pub link: Option<PathBuf>,
}

/// Everything under `sources`, named from each source's own name down; folders before their contents.
fn collect(sources: &[PathBuf], ctl: &Ctl) -> Result<Vec<Item>, Error> {
    fn walk(path: &Path, name: String, out: &mut Vec<Item>, ctl: &Ctl) -> Result<(), Error> {
        if ctl.cancelled() {
            return Err(Error::Cancelled);
        }
        let m = fs::symlink_metadata(path).map_err(|e| Error::io(path, e))?;
        let ft = m.file_type();
        let base = Item {
            path: path.to_path_buf(),
            name: name.clone(),
            is_dir: false,
            size: 0,
            mtime: m.modified().ok(),
            mode: m.mode() & 0o7777,
            link: None,
        };
        if ft.is_symlink() {
            let target = fs::read_link(path).map_err(|e| Error::io(path, e))?;
            out.push(Item { link: Some(target), ..base });
        } else if ft.is_dir() {
            out.push(Item { is_dir: true, ..base });
            let mut kids: Vec<_> = fs::read_dir(path).map_err(|e| Error::io(path, e))?.flatten().map(|e| e.file_name()).collect();
            kids.sort();
            for k in kids {
                walk(&path.join(&k), format!("{name}/{}", k.to_string_lossy()), out, ctl)?;
            }
        } else if ft.is_file() {
            out.push(Item { size: m.len(), ..base });
        }
        Ok(())
    }
    let mut out = Vec::new();
    for s in sources {
        let name =
            s.file_name().map(|n| n.to_string_lossy().into_owned()).ok_or_else(|| Error::Other(format!("{} has no name", s.display())))?;
        walk(s, name, &mut out, ctl)?;
    }
    Ok(out)
}

/// Packs `sources` into a new archive at `dest` (which must not exist). It is written under a
/// hidden name beside it and only renamed when whole.
pub fn compress(sources: &[PathBuf], dest: &Path, format: Format, level: Level, ctl: &Ctl) -> Result<(), Error> {
    let items = collect(sources, ctl)?;
    ctl.total.store(items.iter().map(|i| i.size).sum(), Ordering::Relaxed);
    let dir = dest.parent().ok_or_else(|| Error::Other("No folder to write in".into()))?;
    sweep_leftovers(dir);
    let part = dir.join(format!(".{}.{}.ferrox-part", dest.file_name().unwrap_or_default().to_string_lossy(), std::process::id()));
    let file = fs::OpenOptions::new().write(true).create_new(true).open(&part).map_err(|e| Error::io(&part, e))?;
    let r = write_archive(&items, file, &part, format, level, ctl).and_then(|()| {
        if ctl.cancelled() {
            return Err(Error::Cancelled);
        }
        crate::sys::rename_noreplace(&part, dest).map_err(|e| Error::io(dest, e))
    });
    if r.is_err() {
        let _ = fs::remove_file(&part);
    }
    r
}

/// Reads a file into the archive, counting and stopping on cancel.
struct Feed<'a> {
    file: Option<File>,
    path: &'a Path,
    ctl: &'a Ctl<'a>,
}

impl Read for Feed<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.ctl.cancelled() {
            return Err(io::Error::other("cancelled"));
        }
        if self.file.is_none() {
            self.file = Some(File::open(self.path)?);
        }
        let n = self.file.as_mut().map_or(Ok(0), |f| f.read(buf))?;
        self.ctl.done.fetch_add(n as u64, Ordering::Relaxed);
        if n == 0 {
            // Done with it: closed now, not when the whole block is.
            self.file = None;
        }
        Ok(n)
    }
}

fn write_archive(items: &[Item], file: File, part: &Path, format: Format, level: Level, ctl: &Ctl) -> Result<(), Error> {
    let threads = pardeflate::threads() as u32;
    let lvl = |fast: u32, normal: u32, best: u32| match level {
        Level::Fast => fast,
        Level::Normal => normal,
        Level::Best => best,
    };
    let fail = |e: io::Error| if ctl.cancelled() { Error::Cancelled } else { Error::write(e) };
    match format {
        Format::Zip => zipw::write(items, file, lvl(1, 6, 9), ctl),
        Format::TarGz => {
            let gz = pardeflate::ParGz::new(BufWriter::with_capacity(1 << 20, file), lvl(1, 6, 9)).map_err(fail)?;
            let gz = write_tar(items, gz, ctl)?;
            let w = gz.finish().map_err(fail)?;
            w.into_inner().map_err(|e| fail(e.into_error()))?.sync_all().map_err(fail)
        }
        Format::TarZst => {
            let mut z = zstd::Encoder::new(BufWriter::with_capacity(1 << 20, file), lvl(1, 6, 19) as i32).map_err(fail)?;
            z.multithread(threads).map_err(fail)?;
            let z = write_tar(items, z, ctl)?;
            let w = z.finish().map_err(fail)?;
            w.into_inner().map_err(|e| fail(e.into_error()))?.sync_all().map_err(fail)
        }
        Format::TarXz => {
            let mut opts = lzma_rust2::XzOptions::with_preset(lvl(1, 6, 9));
            // Blocks of a few dictionaries each, compressed in parallel.
            let block = (u64::from(opts.lzma_options.dict_size) * 3).max(4 << 20);
            opts.set_block_size(std::num::NonZeroU64::new(block));
            let xz = lzma_rust2::XzWriterMt::new(BufWriter::with_capacity(1 << 20, file), opts, threads).map_err(fail)?;
            let xz = write_tar(items, xz, ctl)?;
            let w = xz.finish().map_err(fail)?;
            w.into_inner().map_err(|e| fail(e.into_error()))?.sync_all().map_err(fail)
        }
        Format::SevenZ => write_7z(items, file, lvl(1, 6, 9), threads, ctl).map_err(|e| match e {
            Error::Io(m) => Error::Io(format!("{m} ({})", part.display())),
            e => e,
        }),
    }
}

fn write_tar<W: Write>(items: &[Item], w: W, ctl: &Ctl) -> Result<W, Error> {
    let fail = |e: io::Error| if ctl.cancelled() { Error::Cancelled } else { Error::write(e) };
    let mut b = tar::Builder::new(w);
    b.follow_symlinks(false);
    for item in items {
        if ctl.cancelled() {
            return Err(Error::Cancelled);
        }
        let mut h = tar::Header::new_gnu();
        h.set_mode(item.mode);
        h.set_mtime(item.mtime.and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs()));
        if item.is_dir {
            h.set_entry_type(tar::EntryType::Directory);
            h.set_size(0);
            b.append_data(&mut h, format!("{}/", item.name), io::empty()).map_err(fail)?;
        } else if let Some(target) = &item.link {
            h.set_entry_type(tar::EntryType::Symlink);
            h.set_size(0);
            b.append_link(&mut h, &item.name, target).map_err(fail)?;
        } else {
            h.set_entry_type(tar::EntryType::Regular);
            h.set_size(item.size);
            // A file that changes while it is read must still match the size in its header.
            let feed = Feed { file: None, path: &item.path, ctl }.chain(io::repeat(0)).take(item.size);
            b.append_data(&mut h, &item.name, feed).map_err(fail)?;
        }
    }
    b.into_inner().map_err(fail)
}

/// Solid blocks up to this much, so a damaged block loses only its own files.
const SOLID_BLOCK: u64 = 1 << 30;

fn write_7z(items: &[Item], file: File, level: u32, threads: u32, ctl: &Ctl) -> Result<(), Error> {
    use sevenz_rust2::encoder_options::{EncoderOptions, Lzma2Options};
    use sevenz_rust2::{ArchiveEntry, ArchiveWriter, EncoderConfiguration, EncoderMethod, SourceReader};
    let fail = |e: sevenz_rust2::Error| if ctl.cancelled() { Error::Cancelled } else { Error::Io(e.to_string()) };
    let mut w = ArchiveWriter::new(BufWriter::with_capacity(1 << 20, file)).map_err(fail)?;
    // Chunks of a few dictionaries let every thread work on its own part.
    let opts = if threads > 1 { Lzma2Options::from_level_mt(level, threads, 16 << 20) } else { Lzma2Options::from_level(level) };
    w.set_content_methods(vec![EncoderConfiguration::new(EncoderMethod::LZMA2).with_options(EncoderOptions::Lzma2(opts))]);
    for item in items.iter().filter(|i| i.is_dir) {
        let mut e = ArchiveEntry::new_directory(&item.name);
        if let Some(t) = item.mtime {
            e.last_modified_date = t.try_into().unwrap_or_default();
            e.has_last_modified_date = true;
        }
        w.push_archive_entry::<File>(e, None).map_err(fail)?;
    }
    // Links can't be kept in a 7z from here; they are left out, as 7-Zip does without -snl.
    let files: Vec<&Item> = items.iter().filter(|i| !i.is_dir && i.link.is_none()).collect();
    let mut start = 0;
    while start < files.len() {
        let mut end = start;
        let mut bytes = 0;
        while end < files.len() && (end == start || bytes + files[end].size <= SOLID_BLOCK) {
            bytes += files[end].size;
            end += 1;
        }
        let mut entries = Vec::new();
        let mut readers = Vec::new();
        for item in &files[start..end] {
            let mut e = ArchiveEntry::new_file(&item.name);
            if let Some(t) = item.mtime {
                e.last_modified_date = t.try_into().unwrap_or_default();
                e.has_last_modified_date = true;
            }
            entries.push(e);
            readers.push(SourceReader::new(Feed { file: None, path: &item.path, ctl }));
        }
        w.push_archive_entries(entries, readers).map_err(fail)?;
        start = end;
    }
    let out = w.finish().map_err(|e| if ctl.cancelled() { Error::Cancelled } else { Error::write(e) })?;
    out.into_inner().map_err(|e| Error::write(e.into_error()))?.sync_all().map_err(Error::write)
}

#[cfg(test)]
mod tests;
