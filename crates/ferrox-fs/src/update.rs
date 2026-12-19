//! Updates from GitHub Releases: whether a newer Ferrox is out, which of its packages matches how
//! this one was installed (an AppImage, a .deb, an .rpm, an Arch package, a snap, or the plain
//! binary), downloading that package, and installing it.
//!
//! Only HTTPS is used, and nothing about the user is sent: a request names Ferrox and its version,
//! nothing more. A download is checked against the release's `SHA256SUMS` before it is kept, and a
//! file that doesn't match (or a release without a checksum for it) is thrown away. Installing a
//! system package asks for the user's password through `pkexec`, as the desktop's own software
//! tools do.

use std::fmt;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use sha2::{Digest, Sha256};

/// Where releases are published.
pub const REPO: &str = "evildevill/ferrox";
/// The latest release's page, for anything this module can't do itself.
pub const RELEASES_PAGE: &str = "https://github.com/evildevill/ferrox/releases/latest";
const LATEST_API: &str = "https://api.github.com/repos/evildevill/ferrox/releases/latest";
/// No package of Ferrox comes near this; a download that grows past it is not one.
const MAX_DOWNLOAD: u64 = 512 << 20;

/// A release version: `0.1.3`, read from tags like `v0.1.3`. Pre-release and build suffixes are
/// left off: releases without them are the only ones `latest` returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u64, pub u64, pub u64);

impl Version {
    pub fn parse(s: &str) -> Option<Version> {
        let s = s.trim().trim_start_matches(['v', 'V']);
        let core = s.split(['-', '+']).next()?;
        let mut parts = core.split('.').map(|p| p.parse::<u64>());
        let v = Version(parts.next()?.ok()?, parts.next().unwrap_or(Ok(0)).ok()?, parts.next().unwrap_or(Ok(0)).ok()?);
        parts.next().is_none().then_some(v)
    }

    /// The version running now.
    pub fn current() -> Version {
        Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Version(0, 0, 0))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub version: Version,
    /// The release's web page.
    pub page: String,
    /// Its notes, in Markdown.
    pub notes: String,
    pub assets: Vec<Asset>,
}

fn agent(global: Option<Duration>) -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_per_read(Some(Duration::from_secs(30)))
        .timeout_global(global)
        .user_agent(format!("Ferrox/{} (+https://github.com/{REPO})", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

fn http_error(e: ureq::Error) -> String {
    match e {
        ureq::Error::StatusCode(404) => "No release has been published yet".into(),
        ureq::Error::StatusCode(403 | 429) => "GitHub is limiting checks right now; try again in an hour".into(),
        ureq::Error::StatusCode(code) => format!("GitHub answered {code}"),
        ureq::Error::Timeout(_) => "GitHub didn't answer in time".into(),
        ureq::Error::HostNotFound | ureq::Error::Io(_) | ureq::Error::ConnectionFailed => "Can't reach GitHub: are you online?".into(),
        e => format!("Couldn't reach GitHub: {e}"),
    }
}

/// The newest release (drafts and pre-releases aside).
pub fn latest() -> Result<Release, String> {
    let mut res = agent(Some(Duration::from_secs(20)))
        .get(LATEST_API)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .call()
        .map_err(http_error)?;
    let text = res.body_mut().with_config().limit(2 << 20).read_to_string().map_err(http_error)?;
    parse_release(&text)
}

/// A release from GitHub's JSON for one.
pub fn parse_release(json: &str) -> Result<Release, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("GitHub sent something unexpected: {e}"))?;
    let tag = v["tag_name"].as_str().ok_or("The release has no version")?;
    let version = Version::parse(tag).ok_or_else(|| format!("The release's version ({tag}) can't be read"))?;
    let assets = v["assets"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|a| {
                    Some(Asset {
                        name: a["name"].as_str()?.to_string(),
                        url: a["browser_download_url"].as_str()?.to_string(),
                        size: a["size"].as_u64().unwrap_or(0),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(Release {
        version,
        page: v["html_url"].as_str().unwrap_or(RELEASES_PAGE).to_string(),
        notes: v["body"].as_str().unwrap_or_default().to_string(),
        assets,
    })
}

// ── how this copy was installed ──────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub enum Install {
    /// An AppImage: the file itself, which an update replaces.
    AppImage(PathBuf),
    Deb,
    Rpm,
    /// The Arch Linux package.
    Arch,
    Snap,
    /// The binary from the tarball, or one built from source.
    Portable,
}

impl Install {
    /// How the package is named to the user: ".deb package".
    pub fn label(&self) -> &'static str {
        match self {
            Install::AppImage(_) => "AppImage",
            Install::Deb => ".deb package",
            Install::Rpm => ".rpm package",
            Install::Arch => "Arch package",
            Install::Snap => "snap",
            Install::Portable => "portable download",
        }
    }
}

/// This program's own file, without the " (deleted)" Linux adds once a package update has
/// replaced it.
pub fn own_exe() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let s = exe.to_string_lossy();
    Some(match s.strip_suffix(" (deleted)") {
        Some(s) => PathBuf::from(s),
        None => exe,
    })
}

fn succeeds(program: &str, args: &[&std::ffi::OsStr]) -> bool {
    Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// A build run from a Cargo `target` folder: a developer's, whose version isn't a release's.
pub fn is_dev_build() -> bool {
    own_exe().is_some_and(|p| {
        p.components().any(|c| c.as_os_str() == "target") && (p.parent().is_some_and(|d| d.ends_with("debug") || d.ends_with("release")))
    })
}

/// How this copy was installed: an AppImage and a snap say so in the environment; a system package
/// is found by asking the package managers which package owns this program's file.
pub fn detect() -> Install {
    if let Some(image) = std::env::var_os("APPIMAGE").map(PathBuf::from).filter(|p| p.is_file()) {
        return Install::AppImage(image);
    }
    if std::env::var_os("SNAP").is_some() && std::env::var("SNAP_NAME").is_ok_and(|n| n == "ferrox") {
        return Install::Snap;
    }
    let Some(exe) = own_exe() else { return Install::Portable };
    if exe.starts_with("/usr") || exe.starts_with("/opt") {
        let path = exe.as_os_str();
        if succeeds("dpkg-query", &["-S".as_ref(), path]) {
            return Install::Deb;
        }
        if succeeds("rpm", &["-qf".as_ref(), path]) {
            return Install::Rpm;
        }
        if succeeds("pacman", &["-Qqo".as_ref(), path]) {
            return Install::Arch;
        }
    }
    Install::Portable
}

/// The release's package for this kind of install, built for this machine.
pub fn asset_for<'a>(install: &Install, release: &'a Release) -> Option<&'a Asset> {
    let (arch, debian_arch) = match std::env::consts::ARCH {
        "x86_64" => ("x86_64", "amd64"),
        "aarch64" => ("aarch64", "arm64"),
        _ => return None,
    };
    let ends = |suffix: String| release.assets.iter().find(move |a| a.name.ends_with(&suffix));
    match install {
        Install::AppImage(_) => ends(format!("-{arch}.AppImage")),
        Install::Deb => ends(format!("_{debian_arch}.deb")),
        Install::Rpm => ends(format!(".{arch}.rpm")),
        Install::Arch => release.assets.iter().find(|a| a.name.contains(&format!("-{arch}.pkg.tar"))),
        Install::Snap => ends(format!("_{debian_arch}.snap")),
        Install::Portable => ends(format!("-{arch}-linux.tar.gz")),
    }
}

// ── downloading ──────────────────────────────────────────────────────────────────────────────

/// How far a download is; set `cancel` to stop it.
#[derive(Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub total: AtomicU64,
    pub cancel: AtomicBool,
}

/// The checksum `SHA256SUMS` gives for `name` (lines of `<hex>  <name>`, or `<hex> *<name>`).
pub fn checksum_for(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let (hex, file) = line.trim().split_once(char::is_whitespace)?;
        let file = file.trim_start().trim_start_matches('*');
        (file == name && hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit())).then(|| hex.to_ascii_lowercase())
    })
}

/// Where a download goes: an AppImage next to the one running (so it can take its place), if
/// that folder can be written; the plain binary's tarball to Downloads; a system package to the
/// cache, from where the package manager installs it.
pub fn download_dir(install: &Install) -> PathBuf {
    let downloads = || {
        dirs::download_dir()
            .or_else(|| dirs::home_dir().map(|h| h.join("Downloads")).filter(|d| d.is_dir()))
            .or_else(dirs::home_dir)
            .unwrap_or_else(std::env::temp_dir)
    };
    match install {
        Install::AppImage(image) => image.parent().filter(|d| crate::sys::writable(d)).map(Path::to_path_buf).unwrap_or_else(downloads),
        Install::Portable => downloads(),
        _ => dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("ferrox").join("updates"),
    }
}

/// Downloads `asset` into `dir`, checking it against the release's `SHA256SUMS`; returns the file.
/// Nothing is left behind when it fails or is cancelled.
pub fn download(release: &Release, asset: &Asset, dir: &Path, progress: &Progress) -> Result<PathBuf, String> {
    let sums = release.assets.iter().find(|a| a.name == "SHA256SUMS").ok_or("The release has no checksums, so nothing was downloaded")?;
    let agent = agent(None);
    let sums =
        agent.get(&sums.url).call().map_err(http_error)?.body_mut().with_config().limit(1 << 20).read_to_string().map_err(http_error)?;
    let want = checksum_for(&sums, &asset.name).ok_or("The release has no checksum for this package, so it was not downloaded")?;

    // A name from the release is used as a file name: only its last part, and never a hidden one.
    let name = Path::new(&asset.name)
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.starts_with('.'))
        .ok_or("The package's name is not usable")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("Can't create {}: {e}", dir.display()))?;
    let part = dir.join(format!(".{name}.part"));
    let fin = dir.join(name);
    let result = (|| {
        let res = agent.get(&asset.url).call().map_err(http_error)?;
        let total = res.body().content_length().unwrap_or(asset.size);
        if total > MAX_DOWNLOAD {
            return Err("The package is unexpectedly large".to_string());
        }
        progress.total.store(total, Ordering::Relaxed);
        let mut reader = res.into_body().into_reader();
        let mut file = std::fs::File::create(&part).map_err(|e| format!("Can't write {}: {e}", part.display()))?;
        let mut hash = Sha256::new();
        let mut buf = vec![0u8; 64 << 10];
        let mut done = 0u64;
        loop {
            if progress.cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".to_string());
            }
            let n = reader.read(&mut buf).map_err(|e| format!("The download broke off: {e}"))?;
            if n == 0 {
                break;
            }
            done += n as u64;
            if done > MAX_DOWNLOAD {
                return Err("The package is unexpectedly large".to_string());
            }
            hash.update(&buf[..n]);
            file.write_all(&buf[..n]).map_err(|e| format!("Can't write the download: {e}"))?;
            progress.done.store(done, Ordering::Relaxed);
        }
        file.sync_all().map_err(|e| format!("Can't write the download: {e}"))?;
        let got: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if got != want {
            return Err("The download doesn't match the release's checksum, so it was thrown away".to_string());
        }
        std::fs::rename(&part, &fin).map_err(|e| format!("Can't save the download: {e}"))?;
        Ok(fin.clone())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

// ── installing ───────────────────────────────────────────────────────────────────────────────

fn on_path(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|paths| std::env::split_paths(&paths).any(|d| d.join(program).is_file()))
}

/// Runs a package manager as root, asking for the password through polkit.
fn as_root(args: &[&std::ffi::OsStr]) -> Result<(), String> {
    if !on_path("pkexec") {
        return Err("Installing needs pkexec (polkit), which isn't here: open the downloaded file to install it".into());
    }
    let out = Command::new("pkexec")
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("Couldn't start the installer: {e}"))?;
    match out.status.code() {
        Some(0) => Ok(()),
        // pkexec: the password dialog was dismissed, or the user isn't allowed.
        Some(126 | 127) => Err("Cancelled".into()),
        _ => {
            let err = String::from_utf8_lossy(&out.stderr);
            let last = err.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("it failed");
            Err(format!("Installing failed: {last}"))
        }
    }
}

/// Installs a downloaded package. Returns the program to start for the new version, or `None` when
/// there is nothing to install (the portable tarball: the user unpacks it where they keep it).
pub fn install(install: &Install, file: &Path) -> Result<Option<PathBuf>, String> {
    let f = file.as_os_str();
    let system = || PathBuf::from("/usr/bin/ferrox");
    match install {
        Install::AppImage(current) => {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o755)).map_err(|e| format!("Can't make it runnable: {e}"))?;
            // Next to the old one: take its place (the running copy keeps its file until it quits).
            if file.parent() == current.parent() && file != current.as_path() {
                std::fs::rename(file, current).map_err(|e| format!("Can't replace {}: {e}", current.display()))?;
                return Ok(Some(current.clone()));
            }
            Ok(Some(file.to_path_buf()))
        }
        Install::Deb => {
            if on_path("apt-get") {
                as_root(&["apt-get".as_ref(), "install".as_ref(), "-y".as_ref(), f])?;
            } else {
                as_root(&["dpkg".as_ref(), "-i".as_ref(), f])?;
            }
            Ok(Some(system()))
        }
        Install::Rpm => {
            if on_path("dnf") {
                as_root(&["dnf".as_ref(), "install".as_ref(), "-y".as_ref(), f])?;
            } else if on_path("zypper") {
                as_root(&["zypper".as_ref(), "--non-interactive".as_ref(), "install".as_ref(), "--allow-unsigned-rpm".as_ref(), f])?;
            } else {
                as_root(&["rpm".as_ref(), "-U".as_ref(), f])?;
            }
            Ok(Some(system()))
        }
        Install::Arch => {
            as_root(&["pacman".as_ref(), "-U".as_ref(), "--noconfirm".as_ref(), f])?;
            Ok(Some(system()))
        }
        Install::Snap => {
            as_root(&["snap".as_ref(), "install".as_ref(), "--classic".as_ref(), "--dangerous".as_ref(), f])?;
            Ok(Some(PathBuf::from("/snap/bin/ferrox")))
        }
        Install::Portable => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_read_and_order() {
        assert_eq!(Version::parse("v0.1.3"), Some(Version(0, 1, 3)));
        assert_eq!(Version::parse("1.2"), Some(Version(1, 2, 0)));
        assert_eq!(Version::parse("0.2.0-beta.1"), Some(Version(0, 2, 0)));
        assert_eq!(Version::parse("dev"), None);
        assert_eq!(Version::parse("1.2.3.4"), None);
        assert!(Version(0, 1, 10) > Version(0, 1, 9));
        assert!(Version(0, 2, 0) > Version(0, 1, 99));
        assert_eq!(Version(1, 0, 2).to_string(), "1.0.2");
    }

    fn release() -> Release {
        let json = r#"{"tag_name":"v0.1.4","html_url":"https://github.com/evildevill/ferrox/releases/tag/v0.1.4","body":"Notes",
          "assets":[
            {"name":"ferrox-0.1.4-1.x86_64.rpm","browser_download_url":"https://github.com/x/1","size":1},
            {"name":"ferrox-0.1.4-x86_64-linux.tar.gz","browser_download_url":"https://github.com/x/2","size":2},
            {"name":"Ferrox-0.1.4-x86_64.AppImage","browser_download_url":"https://github.com/x/3","size":3},
            {"name":"ferrox-bin-0.1.4-1-x86_64.pkg.tar.zst","browser_download_url":"https://github.com/x/4","size":4},
            {"name":"ferrox_0.1.4-1_amd64.deb","browser_download_url":"https://github.com/x/5","size":5},
            {"name":"ferrox_0.1.4_amd64.snap","browser_download_url":"https://github.com/x/6","size":6},
            {"name":"SHA256SUMS","browser_download_url":"https://github.com/x/7","size":7}]}"#;
        parse_release(json).unwrap()
    }

    #[test]
    fn each_install_gets_its_own_package() {
        if std::env::consts::ARCH != "x86_64" {
            return;
        }
        let r = release();
        assert_eq!(r.version, Version(0, 1, 4));
        assert_eq!(r.notes, "Notes");
        let pick = |i: Install| asset_for(&i, &r).map(|a| a.name.clone()).unwrap_or_default();
        assert_eq!(pick(Install::AppImage("/x".into())), "Ferrox-0.1.4-x86_64.AppImage");
        assert_eq!(pick(Install::Deb), "ferrox_0.1.4-1_amd64.deb");
        assert_eq!(pick(Install::Rpm), "ferrox-0.1.4-1.x86_64.rpm");
        assert_eq!(pick(Install::Arch), "ferrox-bin-0.1.4-1-x86_64.pkg.tar.zst");
        assert_eq!(pick(Install::Snap), "ferrox_0.1.4_amd64.snap");
        assert_eq!(pick(Install::Portable), "ferrox-0.1.4-x86_64-linux.tar.gz");
    }

    /// Asks GitHub for real: `cargo test -p ferrox-fs -- --ignored live`.
    #[test]
    #[ignore = "needs the network"]
    fn live_latest_release_has_a_package_for_each_install() {
        let r = latest().unwrap();
        assert!(r.version >= Version(0, 1, 2));
        for i in [Install::AppImage("/x".into()), Install::Deb, Install::Rpm, Install::Arch, Install::Snap, Install::Portable] {
            let a = asset_for(&i, &r).unwrap_or_else(|| panic!("no package for {i:?}"));
            assert!(a.url.starts_with("https://github.com/"), "{}", a.url);
        }
        assert!(r.assets.iter().any(|a| a.name == "SHA256SUMS"));
        eprintln!("latest: {} with {} files; this is {} ({})", r.version, r.assets.len(), Version::current(), detect().label());
    }

    /// Downloads the latest portable package for real and checks it: `-- --ignored live`.
    #[test]
    #[ignore = "needs the network"]
    fn live_download_is_checked() {
        let r = latest().unwrap();
        let asset = asset_for(&Install::Portable, &r).unwrap();
        let dir = std::env::temp_dir().join(format!("ferrox-update-{}", std::process::id()));
        let progress = Progress::default();
        let file = download(&r, asset, &dir, &progress).unwrap();
        assert_eq!(std::fs::metadata(&file).unwrap().len(), asset.size);
        assert_eq!(progress.done.load(Ordering::Relaxed), asset.size);
        assert!(std::fs::read_dir(&dir).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().ends_with(".part")));
        // A cancelled one leaves nothing behind.
        let stop = Progress::default();
        stop.cancel.store(true, Ordering::Relaxed);
        std::fs::remove_file(&file).unwrap();
        assert_eq!(download(&r, asset, &dir, &stop).unwrap_err(), "Cancelled");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn checksums_are_found_by_exact_name() {
        let a = "a".repeat(64);
        let b = "B".repeat(64);
        let sums = format!("{a}  ferrox_0.1.4-1_amd64.deb\n{b} *Ferrox-0.1.4-x86_64.AppImage\nshort  other\n");
        assert_eq!(checksum_for(&sums, "ferrox_0.1.4-1_amd64.deb"), Some(a));
        assert_eq!(checksum_for(&sums, "Ferrox-0.1.4-x86_64.AppImage"), Some("b".repeat(64)));
        assert_eq!(checksum_for(&sums, "ferrox_0.1.4-1_amd64"), None);
        assert_eq!(checksum_for(&sums, "other"), None);
        assert!(parse_release("{}").is_err());
    }
}
