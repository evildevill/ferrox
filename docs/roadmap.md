# Ferrox — Roadmap

Features of rustyfiles (the reference) mapped to Ferrox releases.

## v0.1 — the everyday file manager (this release)
Tabs, dual pane, details and grid views, sidebar with devices and bookmarks, background listing and
live updates, copy/move/trash with progress and conflicts, Trash view, undo/redo, bulk rename,
drag and drop, Open with, terminal here, filter and recursive search, preview pane and quick preview,
properties with permissions, command palette, settings, session restore.

## v0.2 — archives and interop
- Archives open like folders (ZIP, tar.*, 7z), extract and compress.
- File clipboard shared with other apps (`x-special/gnome-copied-files`, `text/uri-list` via wl-clipboard / X11).
- Icon themes (freedesktop icon spec) as an option beside the built-in icons.
- Column view and list view.

## v0.3 — power tools
- Name index of local drives for instant search.
- Disk usage with a treemap and duplicate finder.
- Compare two panes (Shift+F2).
- Git status column.
- Folder rules (organize).

## v0.4 — network and sharing
- SFTP/FTP/SMB locations (via gvfs/FUSE mounts first, native later).
- Ferry: device-to-device transfers, compatible with rustyfiles' published protocol.

## Later
Translations, Flatpak and AUR packages, Open/Save portal backend (xdg-desktop-portal FileChooser).
