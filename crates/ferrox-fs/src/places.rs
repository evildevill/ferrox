//! The sidebar's places: XDG user folders and mounted devices with their free space.

use std::path::{Path, PathBuf};

use crate::sys;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserFolder {
    pub name: &'static str,
    pub path: PathBuf,
}

/// Home and the XDG user folders that exist (`dirs` reads `user-dirs.dirs`, so localized names work).
pub fn user_folders() -> Vec<UserFolder> {
    let mut v = Vec::new();
    let home = dirs::home_dir();
    if let Some(h) = &home {
        v.push(UserFolder { name: "Home", path: h.clone() });
    }
    let candidates: [(&'static str, Option<PathBuf>); 6] = [
        ("Desktop", dirs::desktop_dir()),
        ("Documents", dirs::document_dir()),
        ("Downloads", dirs::download_dir()),
        ("Music", dirs::audio_dir()),
        ("Pictures", dirs::picture_dir()),
        ("Videos", dirs::video_dir()),
    ];
    for (name, path) in candidates {
        // xdg-user-dirs points unset folders at $HOME itself; don't list Home twice.
        if let Some(p) = path.filter(|p| p.is_dir() && Some(p) != home.as_ref()) {
            v.push(UserFolder { name, path: p });
        }
    }
    v
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mount {
    pub label: String,
    pub mount_point: PathBuf,
    pub device: String,
    pub fs_type: String,
    pub removable: bool,
    pub network: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Space {
    pub total: u64,
    pub free: u64,
}

/// Mounts worth showing: the root, and real or network file systems mounted for the user
/// (`/media`, `/run/media`, `/mnt`, `/home` on its own partition…). Snaps, containers, `/boot`
/// and the kernel's pseudo file systems are left out.
pub fn mounts() -> Vec<Mount> {
    let text = std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
    parse_mountinfo(&text)
}

pub fn space(path: &Path) -> Option<Space> {
    sys::statvfs(path)
}

const NETWORK_FS: [&str; 6] = ["nfs", "nfs4", "cifs", "smb3", "fuse.sshfs", "fuse.rclone"];

pub(crate) fn parse_mountinfo(text: &str) -> Vec<Mount> {
    let mut out: Vec<Mount> = Vec::new();
    for line in text.lines() {
        // id parent major:minor root mount-point options [optional...] - fstype source super-options
        let Some((left, right)) = line.split_once(" - ") else { continue };
        let lf: Vec<&str> = left.split(' ').collect();
        let rf: Vec<&str> = right.split(' ').collect();
        if lf.len() < 5 || rf.len() < 2 {
            continue;
        }
        let mount_point = PathBuf::from(unescape_octal(lf[4]));
        let (fs_type, device) = (rf[0].to_string(), unescape_octal(rf[1]));
        let network = NETWORK_FS.contains(&fs_type.as_str());
        let mp = mount_point.to_string_lossy();
        let interesting = mp == "/"
            || network
            || (device.starts_with("/dev/")
                && !device.starts_with("/dev/loop")
                && !mp.starts_with("/boot")
                && !mp.starts_with("/snap")
                && !mp.starts_with("/var/")
                && (!mp.starts_with("/run/") || mp.starts_with("/run/media/")));
        if !interesting || out.iter().any(|m| m.mount_point == mount_point) {
            continue;
        }
        let removable = mp.starts_with("/media/") || mp.starts_with("/run/media/");
        let label = if mp == "/" {
            "File System".to_string()
        } else {
            mount_point.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| mp.to_string())
        };
        out.push(Mount { label, mount_point, device, fs_type, removable, network });
    }
    out
}

/// mountinfo writes space, tab, newline and backslash as `\040`-style octal escapes.
fn unescape_octal(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 3 < b.len() && b[i + 1..i + 4].iter().all(|c| (b'0'..=b'7').contains(c)) {
            out.push((b[i + 1] - b'0') * 64 + (b[i + 2] - b'0') * 8 + (b[i + 3] - b'0'));
            i += 4;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
22 1 259:2 / / rw,relatime shared:1 - ext4 /dev/nvme0n1p2 rw
23 22 0:5 / /proc rw - proc proc rw
24 22 259:1 / /boot/efi rw - vfat /dev/nvme0n1p1 rw
25 22 7:0 / /snap/core/1 ro - squashfs /dev/loop0 ro
26 22 8:17 / /media/me/My\\040Disk rw - exfat /dev/sdb1 rw
27 22 0:50 / /mnt/nas rw - nfs4 nas:/export rw
28 22 259:3 / /home rw - ext4 /dev/nvme0n1p3 rw
29 22 0:30 / /run/user/1000 rw - tmpfs tmpfs rw
30 22 8:18 / /run/media/me/USB rw - vfat /dev/sdc1 rw";

    #[test]
    fn picks_user_visible_mounts() {
        let m = parse_mountinfo(SAMPLE);
        let points: Vec<String> = m.iter().map(|m| m.mount_point.to_string_lossy().into_owned()).collect();
        assert_eq!(points, ["/", "/media/me/My Disk", "/mnt/nas", "/home", "/run/media/me/USB"]);
        assert_eq!(m[1].label, "My Disk");
        assert!(m[1].removable && !m[1].network);
        assert!(m[2].network);
        assert_eq!(m[0].label, "File System");
    }
}
