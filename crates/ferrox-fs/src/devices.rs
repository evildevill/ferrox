//! Connected devices — phones, cameras, USB drives, memory cards, discs, network shares — as the
//! desktop's volume monitor (GIO/GVfs, which the desktop's own file manager uses) sees them, and
//! mounting, unmounting and ejecting them.
//!
//! The list comes from `gio mount -li`. A mounted device is browsed through a local path: its mount
//! point for a drive (`/media/…`), or the GVfs FUSE path (`$XDG_RUNTIME_DIR/gvfs/mtp:host=…`) for a
//! phone or camera, so every other part of Ferrox works on it unchanged. Without `gio`, the list is
//! empty and drives still show from the mount table (see `places`).

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DeviceKind {
    Phone,
    Camera,
    Usb,
    Optical,
    Network,
    Disk,
}

impl DeviceKind {
    pub fn label(self) -> &'static str {
        match self {
            DeviceKind::Phone => "Phone",
            DeviceKind::Camera => "Camera",
            DeviceKind::Usb => "Removable drive",
            DeviceKind::Optical => "Disc",
            DeviceKind::Network => "Network share",
            DeviceKind::Disk => "Drive",
        }
    }
}

/// What `gio mount` is handed to mount a device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MountTarget {
    /// A volume's activation root, e.g. `mtp://SAMSUNG_Android_R58M/`.
    Uri(String),
    /// A block device, e.g. `/dev/sdb1` (`gio mount -d`).
    DeviceFile(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub name: String,
    pub kind: DeviceKind,
    /// Stays the same across refreshes and mounts; identifies the device in the UI.
    pub key: String,
    pub target: Option<MountTarget>,
    /// The mount's URI, when mounted.
    pub mount_uri: Option<String>,
    /// Where it is browsed, when mounted and reachable as a local path.
    pub path: Option<PathBuf>,
    pub can_mount: bool,
    pub can_unmount: bool,
    pub can_eject: bool,
}

impl Device {
    pub fn mounted(&self) -> bool {
        self.mount_uri.is_some()
    }

    /// Whether `p` is on this device.
    pub fn contains(&self, p: &Path) -> bool {
        self.path.as_deref().is_some_and(|root| p.starts_with(root))
    }
}

/// The devices connected now. Blocks for a moment (runs `gio`); call from a worker.
pub fn list() -> Vec<Device> {
    if !crate::on_path("gio") {
        return Vec::new();
    }
    let text = match run(&["mount", "-li"], Duration::from_secs(5)) {
        Ok(t) => t,
        Err(e) => {
            log::warn!("listing devices: {e}");
            return Vec::new();
        }
    };
    let mut devices = parse(&text);
    for d in &mut devices {
        d.path = d.mount_uri.as_deref().and_then(local_path);
    }
    devices
}

/// Mounts `dev`. Phones may refuse until they are unlocked or set to file transfer; the error then
/// says so in the desktop's words.
pub fn mount(dev: &Device) -> Result<(), String> {
    match &dev.target {
        Some(MountTarget::Uri(u)) => run(&["mount", u], Duration::from_secs(60)).map(drop),
        Some(MountTarget::DeviceFile(f)) => run(&["mount", "-d", f], Duration::from_secs(60)).map(drop),
        None => Err(format!("{} can't be mounted", dev.name)),
    }
}

/// Unmounts `dev`, and with `eject` also ejects it (a USB drive is then powered off, safe to pull).
pub fn unmount(dev: &Device, eject: bool) -> Result<(), String> {
    let Some(uri) = &dev.mount_uri else { return Ok(()) };
    let flag = if eject && dev.can_eject { "-e" } else { "-u" };
    run(&["mount", flag, uri], Duration::from_secs(60)).map(drop)
}

/// Whether `p` is reached through GVfs's FUSE bridge (a phone, camera or network share), where a
/// Trash can't be kept and reading is slow.
pub fn is_gvfs_path(p: &Path) -> bool {
    gvfs_root().is_some_and(|root| p.starts_with(root))
}

fn gvfs_root() -> Option<&'static Path> {
    static ROOT: OnceLock<Option<PathBuf>> = OnceLock::new();
    ROOT.get_or_init(|| {
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|p| p.is_absolute())?;
        Some(runtime.join("gvfs"))
    })
    .as_deref()
}

/// The local path of a mount's URI: the path itself for `file://`, otherwise asked of GVfs
/// (`gio info` reports the FUSE path). Remembered, since it doesn't change while mounted.
fn local_path(uri: &str) -> Option<PathBuf> {
    if let Some(rest) = uri.strip_prefix("file://") {
        return Some(ferrox_core::uri::unescape_path(rest));
    }
    static CACHE: OnceLock<Mutex<HashMap<String, PathBuf>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(p) = cache.lock().unwrap().get(uri).filter(|p| p.exists()) {
        return Some(p.clone());
    }
    let info = run(&["info", uri], Duration::from_secs(5)).ok()?;
    let path = info.lines().find_map(|l| l.strip_prefix("local path: ")).map(|p| PathBuf::from(p.trim()))?;
    if !path.exists() {
        return None;
    }
    cache.lock().unwrap().insert(uri.to_string(), path.clone());
    Some(path)
}

/// Runs `gio` with `args`; its output, or what it printed on failure.
fn run(args: &[&str], timeout: Duration) -> Result<String, String> {
    let mut child = Command::new("gio")
        .args(args)
        .stdin(Stdio::null()) // never wait on a password prompt
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("gio could not start: {e}"))?;
    // Read both pipes on threads, so a chatty child can't fill one and stall.
    let pipe = |mut r: Box<dyn Read + Send>| {
        std::thread::spawn(move || {
            let mut s = String::new();
            let _ = r.read_to_string(&mut s);
            s
        })
    };
    let out = pipe(Box::new(child.stdout.take().expect("piped")));
    let err = pipe(Box::new(child.stderr.take().expect("piped")));
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if start.elapsed() > timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("The device didn't answer in time".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(25)),
            Err(e) => return Err(e.to_string()),
        }
    };
    let (out, err) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
    if status.success() { Ok(out) } else { Err(clean_error(&err)) }
}

/// `gio: mtp://X/: Unable to open MTP device` → `Unable to open MTP device`.
fn clean_error(stderr: &str) -> String {
    let line = stderr.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or("The device refused");
    let line = line.strip_prefix("gio: ").unwrap_or(line);
    // Drop a leading "uri: " or "/dev/sdb1: ".
    let line = match line.split_once(": ") {
        Some((head, rest)) if head.contains("://") || head.starts_with('/') => rest,
        _ => line,
    };
    let mut s = line.trim().to_string();
    if let Some(c) = s.get(..1) {
        s.replace_range(..1, &c.to_uppercase());
    }
    s
}

// ── parsing `gio mount -li` ─────────────────────────────────────────────────────────────────

#[derive(Default)]
struct Obj {
    indent: usize,
    name: String,
    uri: Option<String>,
    activation_root: Option<String>,
    default_location: Option<String>,
    unix_device: Option<String>,
    uuid: Option<String>,
    icons: Vec<String>,
    removable: bool,
    can_mount: bool,
    can_unmount: bool,
    can_eject: bool,
    shadowed: bool,
}

impl Obj {
    fn set(&mut self, line: &str) {
        let flag = |v: &str| v.trim() == "1";
        if let Some(v) = line.strip_prefix("activation_root=") {
            self.activation_root = Some(v.trim().to_string());
        } else if let Some(v) = line.strip_prefix("default_location=") {
            self.default_location = Some(v.trim().to_string());
        } else if let Some(v) = line.strip_prefix("unix-device:") {
            self.unix_device = Some(v.trim().trim_matches('\'').to_string());
        } else if let Some(v) = line.strip_prefix("uuid=") {
            self.uuid = Some(v.trim().to_string());
        } else if let Some(v) = line.strip_prefix("themed icons:") {
            self.icons = v.split(['[', ']']).map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect();
        } else if let Some(v) = line.strip_prefix("is_removable=") {
            self.removable = flag(v);
        } else if let Some(v) = line.strip_prefix("can_mount=") {
            self.can_mount = flag(v);
        } else if let Some(v) = line.strip_prefix("can_unmount=") {
            self.can_unmount = flag(v);
        } else if let Some(v) = line.strip_prefix("can_eject=") {
            self.can_eject = flag(v);
        } else if let Some(v) = line.strip_prefix("is_shadowed=") {
            self.shadowed = flag(v);
        }
    }

    fn kind(&self, drive_removable: bool) -> DeviceKind {
        let has = |prefixes: &[&str]| self.icons.iter().any(|i| prefixes.iter().any(|p| i.starts_with(p)));
        if has(&["phone", "multimedia-player"]) {
            DeviceKind::Phone
        } else if has(&["camera"]) {
            DeviceKind::Camera
        } else if has(&["media-optical", "drive-optical"]) {
            DeviceKind::Optical
        } else if has(&["network", "folder-remote"]) {
            DeviceKind::Network
        } else if drive_removable || self.removable || has(&["media-removable", "drive-removable", "media-flash", "media-memory"]) {
            DeviceKind::Usb
        } else {
            DeviceKind::Disk
        }
    }

    fn mount_uri(&self) -> Option<String> {
        self.default_location.clone().or_else(|| self.uri.clone())
    }
}

/// A volume with the drive it is on and its mount, if mounted.
struct Vol {
    obj: Obj,
    drive_removable: bool,
    mount: Option<Obj>,
}

fn header(line: &str, kind: &str) -> Option<String> {
    let rest = line.strip_prefix(kind)?.strip_prefix('(')?;
    let (_, rest) = rest.split_once("): ")?;
    Some(rest.to_string())
}

pub(crate) fn parse(text: &str) -> Vec<Device> {
    let mut vols: Vec<Vol> = Vec::new();
    let mut lone: Vec<Obj> = Vec::new(); // mounts without a volume (network shares…)
    let mut drive: Option<Obj> = None;
    // Which object property lines belong to: 0 drive, 1 volume (last in `vols`), 2 its mount,
    // 3 a lone mount (last in `lone`).
    let mut open: Option<u8> = None;

    for raw in text.lines() {
        let indent = raw.len() - raw.trim_start().len();
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(name) = header(line, "Drive") {
            drive = Some(Obj { indent, name, ..Default::default() });
            open = Some(0);
        } else if let Some(name) = header(line, "Volume") {
            let under_drive = drive.as_ref().is_some_and(|d| indent > d.indent);
            if !under_drive {
                drive = None;
            }
            let drive_removable = drive.as_ref().is_some_and(|d| d.removable);
            vols.push(Vol { obj: Obj { indent, name, ..Default::default() }, drive_removable, mount: None });
            open = Some(1);
        } else if let Some(rest) = header(line, "Mount") {
            let (name, uri) = match rest.split_once(" -> ") {
                Some((n, u)) => (n.to_string(), Some(u.trim().to_string())),
                None => (rest, None),
            };
            let m = Obj { indent, name, uri, ..Default::default() };
            match vols.last_mut() {
                Some(v) if indent > v.obj.indent && open.is_some_and(|o| o == 1 || o == 2) => {
                    v.mount = Some(m);
                    open = Some(2);
                }
                _ => {
                    if indent == 0 {
                        drive = None;
                    }
                    lone.push(m);
                    open = Some(3);
                }
            }
        } else {
            let target = match open {
                Some(0) => drive.as_mut(),
                Some(1) => vols.last_mut().map(|v| &mut v.obj),
                Some(2) => vols.last_mut().and_then(|v| v.mount.as_mut()),
                Some(3) => lone.last_mut(),
                _ => None,
            };
            if let Some(o) = target {
                o.set(line);
            }
        }
    }

    let mut out = Vec::new();
    for v in vols {
        let kind = v.obj.kind(v.drive_removable);
        let mount = v.mount.filter(|m| !m.shadowed);
        let mount_uri = mount.as_ref().and_then(Obj::mount_uri);
        // Fixed internal partitions are the system's business (they show as drives once mounted).
        if kind == DeviceKind::Disk {
            continue;
        }
        let target = match (&v.obj.activation_root, &v.obj.unix_device) {
            (Some(root), _) => Some(MountTarget::Uri(root.clone())),
            (None, Some(dev)) if dev.starts_with("/dev/") && !dev.starts_with("/dev/bus/") => Some(MountTarget::DeviceFile(dev.clone())),
            _ => None,
        };
        let key = v
            .obj
            .activation_root
            .clone()
            .or_else(|| v.obj.unix_device.clone())
            .or_else(|| v.obj.uuid.clone())
            .unwrap_or_else(|| v.obj.name.clone());
        out.push(Device {
            name: v.obj.name.clone(),
            kind,
            key,
            can_mount: v.obj.can_mount && target.is_some(),
            target,
            can_unmount: mount.as_ref().is_some_and(|m| m.can_unmount),
            can_eject: mount.as_ref().is_some_and(|m| m.can_eject) || v.obj.can_eject,
            mount_uri,
            path: None,
        });
    }
    for m in lone.into_iter().filter(|m| !m.shadowed) {
        let Some(uri) = m.mount_uri() else { continue };
        // Plain local mounts without a volume are in the mount table already.
        if uri.starts_with("file://") || out.iter().any(|d| d.mount_uri.as_deref() == Some(uri.as_str())) {
            continue;
        }
        out.push(Device {
            name: m.name.clone(),
            kind: match m.kind(false) {
                DeviceKind::Disk | DeviceKind::Usb => DeviceKind::Network,
                k => k,
            },
            key: uri.clone(),
            target: Some(MountTarget::Uri(uri.clone())),
            mount_uri: Some(uri),
            path: None,
            can_mount: false,
            can_unmount: m.can_unmount,
            can_eject: m.can_eject,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // Trimmed `gio mount -li` from a machine with an internal SSD, a mounted USB stick, an
    // unmounted SD card, an iPhone (files and photos), an Android phone not yet mounted and an
    // SMB share.
    const SAMPLE: &str = "\
Drive(0): SAMSUNG SSD
  Type: GProxyDrive (GProxyVolumeMonitorUDisks2)
  ids:
   unix-device: '/dev/nvme0n1'
  themed icons:  [drive-harddisk-solidstate]  [drive-harddisk]
  is_removable=0
  can_eject=0
  Volume(0): Data
    Type: GProxyVolume (GProxyVolumeMonitorUDisks2)
    ids:
     unix-device: '/dev/nvme0n1p4'
    themed icons:  [drive-harddisk]
    can_mount=1
    can_eject=0
Drive(1): Kingston DataTraveler 3.0
  Type: GProxyDrive (GProxyVolumeMonitorUDisks2)
  ids:
   unix-device: '/dev/sdb'
  themed icons:  [drive-removable-media-usb]  [drive-removable-media]
  is_removable=1
  can_eject=1
  Volume(0): KINGSTON
    Type: GProxyVolume (GProxyVolumeMonitorUDisks2)
    ids:
     unix-device: '/dev/sdb1'
     uuid: '1234-ABCD'
    uuid=1234-ABCD
    themed icons:  [drive-removable-media-usb]  [drive-removable-media]
    can_mount=1
    can_eject=1
    should_automount=1
    Mount(0): KINGSTON -> file:///media/me/KINGSTON%20USB
      Type: GProxyMount (GProxyVolumeMonitorUDisks2)
      default_location=file:///media/me/KINGSTON%20USB
      can_unmount=1
      can_eject=1
      is_shadowed=0
Drive(2): SD Card Reader
  Type: GProxyDrive (GProxyVolumeMonitorUDisks2)
  is_removable=1
  Volume(0): 32 GB Volume
    Type: GProxyVolume (GProxyVolumeMonitorUDisks2)
    ids:
     unix-device: '/dev/mmcblk0p1'
    themed icons:  [media-flash-sd]  [media-flash]
    can_mount=1
    can_eject=1
Volume(0): Documents on Test iPhone
  Type: GProxyVolume (GProxyVolumeMonitorAfc)
  ids:
   uuid: '0000-AAAA'
  activation_root=afc://0000-AAAA:3/
  themed icons:  [phone-apple-iphone]  [phone-apple]  [phone]
  can_mount=1
  can_eject=0
  Mount(0): Documents on Test iPhone -> afc://0000-AAAA:3/
    Type: GProxyShadowMount (GProxyVolumeMonitorAfc)
    default_location=afc://0000-AAAA:3/
    can_unmount=1
    can_eject=0
    is_shadowed=0
Volume(1): iPhone
  Type: GProxyVolume (GProxyVolumeMonitorGPhoto2)
  ids:
   unix-device: '/dev/bus/usb/001/035'
  activation_root=gphoto2://Apple_Inc._iPhone_0000/
  themed icons:  [camera-photo]
  can_mount=1
  can_eject=0
  Mount(0): iPhone -> gphoto2://Apple_Inc._iPhone_0000/
    default_location=gphoto2://Apple_Inc._iPhone_0000/
    can_unmount=1
    is_shadowed=0
Volume(2): Pixel 8
  Type: GProxyVolume (GProxyVolumeMonitorMTP)
  ids:
   unix-device: '/dev/bus/usb/001/040'
  activation_root=mtp://Google_Pixel_8_ABC/
  themed icons:  [phone-google-pixel]  [phone]
  can_mount=1
  can_eject=0
Mount(2): iPhone -> gphoto2://Apple_Inc._iPhone_0000/
  Type: GDaemonMount
  default_location=gphoto2://Apple_Inc._iPhone_0000/
  can_unmount=1
  is_shadowed=1
Mount(3): share on nas -> smb://nas/share/
  Type: GDaemonMount
  default_location=smb://nas/share/
  themed icons:  [folder-remote]  [folder]
  can_unmount=1
  can_eject=0
  is_shadowed=0
";

    #[test]
    fn devices_from_gio() {
        let d = parse(SAMPLE);
        let names: Vec<&str> = d.iter().map(|d| d.name.as_str()).collect();
        // The internal partition is left out; the shadowed duplicate of the iPhone mount too.
        assert_eq!(names, ["KINGSTON", "32 GB Volume", "Documents on Test iPhone", "iPhone", "Pixel 8", "share on nas"]);

        let usb = &d[0];
        assert_eq!(usb.kind, DeviceKind::Usb);
        assert_eq!(usb.target, Some(MountTarget::DeviceFile("/dev/sdb1".into())));
        assert_eq!(usb.mount_uri.as_deref(), Some("file:///media/me/KINGSTON%20USB"));
        assert!(usb.can_unmount && usb.can_eject);
        assert_eq!(local_path(usb.mount_uri.as_deref().unwrap()), Some(PathBuf::from("/media/me/KINGSTON USB")));

        let sd = &d[1];
        assert_eq!(sd.kind, DeviceKind::Usb);
        assert!(!sd.mounted() && sd.can_mount);

        let iphone = &d[2];
        assert_eq!(iphone.kind, DeviceKind::Phone);
        assert_eq!(iphone.target, Some(MountTarget::Uri("afc://0000-AAAA:3/".into())));
        assert!(iphone.mounted() && iphone.can_unmount && !iphone.can_eject);

        assert_eq!(d[3].kind, DeviceKind::Camera);
        assert!(d[3].mounted());

        let pixel = &d[4];
        assert_eq!(pixel.kind, DeviceKind::Phone);
        assert!(!pixel.mounted() && pixel.can_mount);
        assert_eq!(pixel.key, "mtp://Google_Pixel_8_ABC/");

        let nas = &d[5];
        assert_eq!(nas.kind, DeviceKind::Network);
        assert_eq!(nas.mount_uri.as_deref(), Some("smb://nas/share/"));
    }

    #[test]
    fn nothing_from_nothing() {
        assert!(parse("").is_empty());
        assert!(parse("garbage\n  more garbage=1\n").is_empty());
    }

    #[test]
    fn readable_errors() {
        assert_eq!(clean_error("gio: mtp://Pixel/: Unable to open MTP device\n"), "Unable to open MTP device");
        assert_eq!(clean_error("gio: /dev/sdb1: error mounting: wrong fs type\n"), "Error mounting: wrong fs type");
        assert_eq!(clean_error(""), "The device refused");
    }

    #[test]
    fn device_contains() {
        let mut d = parse(SAMPLE).remove(0);
        d.path = Some(PathBuf::from("/media/me/KINGSTON USB"));
        assert!(d.contains(Path::new("/media/me/KINGSTON USB/photos/a.jpg")));
        assert!(!d.contains(Path::new("/media/me/KINGSTON")));
    }
}

#[cfg(test)]
mod live {
    #[test]
    #[ignore = "reads this machine's devices"]
    fn print_live_devices() {
        for d in super::list() {
            println!("{d:?}  space={:?}", d.path.as_deref().and_then(crate::places::space));
        }
    }
}
