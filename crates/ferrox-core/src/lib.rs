//! ferrox-core: the platform-independent model of Ferrox.
//!
//! No UI and no operating-system calls beyond `std`: everything here can be decided without the
//! disk, so it is unit-tested in isolation. See `docs/architecture.md`.

#![forbid(unsafe_code)]

pub mod entry;
pub mod filter;
pub mod format;
pub mod highlight;
pub mod history;
pub mod kind;
pub mod names;
pub mod pin;
pub mod rename;
pub mod settings;
pub mod sort;
pub mod trashinfo;
pub mod undo;
pub mod uri;

pub use entry::{Entry, EntryKind};
pub use history::{History, Location};
pub use kind::FileKind;
pub use settings::{Settings, Theme, ViewMode};
pub use sort::{SortKey, SortSpec};
