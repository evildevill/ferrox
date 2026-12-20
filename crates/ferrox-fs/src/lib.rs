//! ferrox-fs: everything in Ferrox that touches the disk, other processes or the desktop.
//!
//! Every function here may block; the app only calls them from worker threads.
//! `unsafe` is confined to [`sys`]. See `docs/architecture.md`.

#![deny(unsafe_code)]

pub mod apps;
pub mod archive;
pub mod default_app;
pub mod desktop;
pub mod devices;
pub mod file_manager1;
pub mod jobs;
pub mod launch;
pub mod listing;
pub mod media;
pub mod pdf;
pub mod places;
pub mod preview;
pub mod props;
pub mod search;
pub mod storage;
#[allow(unsafe_code)]
mod sys;
pub mod thumbnailers;
pub mod thumbs;
pub mod trash;
pub mod update;
pub mod vault;
pub mod watch;

#[cfg(test)]
mod testutil;

pub use sys::{die_with_parent, rename_noreplace};

/// Whether `program` is an executable in `$PATH` (or an existing absolute path).
pub fn on_path(program: &str) -> bool {
    let p = std::path::Path::new(program);
    if p.is_absolute() {
        return p.is_file();
    }
    std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|d| d.join(program).is_file()))
}
