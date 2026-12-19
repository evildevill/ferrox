//! "Show in folder" for other apps: the freedesktop `org.freedesktop.FileManager1` D-Bus service,
//! which browsers (their downloads), Electron apps, and the desktop portal for sandboxed apps call
//! to show a file in its folder. Ferrox answers it only while it is the default file manager:
//! [`default_app::make_default`](crate::default_app::make_default) installs the activation file
//! that starts Ferrox for it, and `restore` takes it away again.
//!
//! The calls come from programs the user runs, but they are still input from elsewhere: only
//! local `file://` URIs are taken, at most [`MAX_ITEMS`] of them, and all that is done with them
//! is showing them.

use std::path::PathBuf;

use zbus::fdo::RequestNameFlags;

pub const NAME: &str = "org.freedesktop.FileManager1";
pub const PATH: &str = "/org/freedesktop/FileManager1";
/// More than this in one call is not someone clicking "Show in folder".
pub const MAX_ITEMS: usize = 256;

/// What another app asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// Open these folders.
    Folders(Vec<PathBuf>),
    /// Show these items selected in their folders.
    Items(Vec<PathBuf>),
    /// Show these items' properties.
    Properties(Vec<PathBuf>),
}

impl Request {
    pub fn paths(&self) -> &[PathBuf] {
        match self {
            Request::Folders(p) | Request::Items(p) | Request::Properties(p) => p,
        }
    }
}

/// Local paths from `file://` URIs (`file:///a` or `file://localhost/a`); anything else is left
/// out. Plain absolute paths are taken too: some apps send them.
pub fn paths(uris: &[String]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for uri in uris.iter().take(MAX_ITEMS) {
        let raw = match uri.strip_prefix("file://") {
            Some(rest) if rest.starts_with('/') => ferrox_core::uri::unescape_path(rest),
            Some(rest) => match rest.strip_prefix("localhost/") {
                Some(r) => ferrox_core::uri::unescape_path(&format!("/{r}")),
                None => continue,
            },
            None if uri.starts_with('/') => PathBuf::from(uri),
            None => continue,
        };
        // `..` would show a different place than the one named; the path is made plain.
        let clean: PathBuf = raw.components().filter(|c| !matches!(c, std::path::Component::CurDir)).collect();
        if clean.components().any(|c| matches!(c, std::path::Component::ParentDir)) || !clean.is_absolute() {
            continue;
        }
        if !out.contains(&clean) {
            out.push(clean);
        }
    }
    out
}

type Sink = Box<dyn Fn(Request) + Send + Sync>;

struct Service {
    sink: Sink,
}

impl Service {
    fn take(&self, uris: Vec<String>, startup_id: &str, make: fn(Vec<PathBuf>) -> Request) {
        let paths = paths(&uris);
        log::info!("FileManager1: {} item(s) asked for (startup id {startup_id:?})", paths.len());
        if !paths.is_empty() {
            (self.sink)(make(paths));
        }
    }
}

#[zbus::interface(name = "org.freedesktop.FileManager1")]
impl Service {
    fn show_folders(&self, uris: Vec<String>, startup_id: String) {
        self.take(uris, &startup_id, Request::Folders);
    }

    fn show_items(&self, uris: Vec<String>, startup_id: String) {
        self.take(uris, &startup_id, Request::Items);
    }

    fn show_item_properties(&self, uris: Vec<String>, startup_id: String) {
        self.take(uris, &startup_id, Request::Properties);
    }
}

/// Ferrox on the bus. The name is given up when this is dropped.
pub struct Handle {
    conn: zbus::blocking::Connection,
    /// Whether Ferrox has the name now; otherwise it waits in line behind its owner (a file
    /// manager already running) and gets it when that one quits.
    pub owner: bool,
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = self.conn.release_name(NAME);
    }
}

/// Answers the service's calls with `sink`, from the bus's own thread. Waits in line for the name
/// when another program has it.
pub fn serve(sink: impl Fn(Request) + Send + Sync + 'static) -> Result<Handle, String> {
    let service = Service { sink: Box::new(sink) };
    // Served before the name is asked for, so a call that started Ferrox finds it ready.
    let conn = zbus::blocking::connection::Builder::session()
        .and_then(|b| b.serve_at(PATH, service))
        .and_then(|b| b.build())
        .map_err(|e| format!("Can't reach the session bus: {e}"))?;
    let reply =
        conn.request_name_with_flags(NAME, RequestNameFlags::AllowReplacement.into()).map_err(|e| format!("Can't ask for {NAME}: {e}"))?;
    let owner = matches!(reply, zbus::fdo::RequestNameReply::PrimaryOwner | zbus::fdo::RequestNameReply::AlreadyOwner);
    Ok(Handle { conn, owner })
}

/// Asks the bus to read its service files again (dbus-daemon notices on its own; dbus-broker
/// needs telling).
pub fn reload_bus() {
    let reload = || -> zbus::Result<()> {
        let conn = zbus::blocking::Connection::session()?;
        Ok(zbus::blocking::fdo::DBusProxy::new(&conn)?.reload_config()?)
    };
    if let Err(e) = reload() {
        log::debug!("Couldn't ask the bus to reload: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn only_local_files_are_taken() {
        let got = paths(&s(&[
            "file:///home/me/Downloads/a%20b.pdf",
            "file://localhost/tmp/x",
            "file:///home/me/./c",
            "/abs/plain",
            "file:///home/me/Downloads/a%20b.pdf",
            "sftp://host/etc/passwd",
            "file://otherhost/etc/passwd",
            "file:///home/me/../../etc/shadow",
            "relative/path",
            "trash:///",
            "",
        ]));
        let want: Vec<PathBuf> = ["/home/me/Downloads/a b.pdf", "/tmp/x", "/home/me/c", "/abs/plain"].iter().map(PathBuf::from).collect();
        assert_eq!(got, want);
    }

    #[test]
    fn a_flood_is_cut_short() {
        let many: Vec<String> = (0..10_000).map(|i| format!("file:///tmp/{i}")).collect();
        assert_eq!(paths(&many).len(), MAX_ITEMS);
    }
}
