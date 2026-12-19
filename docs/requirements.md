# Ferrox — Requirements (v0.1)

Ferrox is a file manager for Linux desktops, written in Rust. Its model is rustyfiles (Windows/macOS):
a file manager that **never waits on the disk**, with tabs, dual panes and a keyboard-first workflow.
This document fixes what v0.1 must do; later versions are in [ROADMAP.md](../ROADMAP.md).

## 1. Goals

| # | Goal | Measured by |
|---|------|-------------|
| G1 | The window never freezes | No disk, process or network call on the UI thread |
| G2 | Fast on huge folders | 100,000 entries list, sort and scroll smoothly (virtualised rows) |
| G3 | Runs on any distro | One binary for Wayland and X11; no GTK/Qt needed at build or run time |
| G4 | Plays well with the desktop | freedesktop Trash, thumbnails, `.desktop` apps, XDG user folders, `xdg-open` |
| G5 | Nothing is lost | Trash by default, undo for every reversible operation, no silent overwrite |

## 2. Users

Linux desktop users (GNOME, KDE, XFCE, tiling WMs) who want a faster, keyboard-friendly alternative to
Nautilus/Dolphin/Thunar, and rustyfiles users who move to Linux and expect the same model.

## 3. Functional requirements

### Browsing
- **FR-1** Tabs: new, close, reopen closed, switch, middle-click close; the open tabs are restored at start.
- **FR-2** Dual pane per tab, with a switch-pane key and copy/move to the other pane.
- **FR-3** History: back, forward, up; an address bar that shows a clickable breadcrumb and can be edited (`~` expands).
- **FR-4** Sidebar: Home, XDG user folders, Trash, File system, bookmarks (add/remove), mounted devices with free space.
- **FR-4a** Connected devices (phones over MTP/AFC, cameras, USB drives, memory cards, discs, network shares) appear in the sidebar whether mounted or not; clicking one mounts it if needed and opens it; it can be unmounted or ejected (refused while a file operation uses it); a pane on a device that disappears goes Home. Deleting on a phone, camera or share is permanent and the confirmation says so.
- **FR-5** Views: Details (sortable columns: name, size, modified, kind, permissions) and Grid (thumbnails).
- **FR-6** Sorting is natural (`file2` before `file10`), folders first (setting), click a heading to sort or reverse.
- **FR-7** Hidden files toggle (`Ctrl+H`), remembered.
- **FR-8** Live updates: a folder that changes on disk updates itself (inotify), keeping selection.

### Selection and keyboard
- **FR-9** Click, `Ctrl`+click, `Shift`+click ranges, `Ctrl+A`, arrows/Home/End/PageUp/PageDown, type-ahead jump.
- **FR-10** Every command is an *action* with a default shortcut; a command palette (`Ctrl+Shift+P`/`F1`) lists them all.

### File operations
- **FR-11** Copy, cut, paste (internal clipboard); copy paths as text.
- **FR-12** Copy/move/trash/delete run as background jobs with progress (items, bytes), cancel, and a jobs panel.
- **FR-13** Name conflicts ask: Replace, Skip, Keep both — once or for all.
- **FR-14** Move to Trash (freedesktop spec, `Delete`); permanent delete (`Shift+Delete`) asks first.
- **FR-15** Trash view: list, restore, delete for good, empty.
- **FR-16** New folder, new empty file, rename (`F2`), bulk rename for a multi-selection (find/replace, numbering, case), duplicate.
- **FR-17** Undo/redo (`Ctrl+Z`/`Ctrl+Y`) for rename, move, trash, new folder, copy.
- **FR-18** Drag and drop: inside the app (folders, sidebar, other pane; `Ctrl` copies) and files dropped in from other apps.
- **FR-25** Lock any file or folder with a 6–8 digit PIN so that its contents can't be read outside Ferrox (terminal included); the locked file keeps the item's name unless the user chooses to hide names too. Opening it with the PIN makes it usable for a while, decrypted in memory only, and it locks itself again when unused (configurable), on demand and when Ferrox closes, keeping changes; unlocking permanently is a separate, explicit action. Strongest available primitives (Argon2id, XChaCha20-Poly1305), an optional key tied to the computer, no data loss on failure or cancel, and honest guidance on what a short PIN can and can't protect against.

### Opening
- **FR-19** Open with the default application; *Open with…* lists the installed applications for the file's type.
- **FR-20** Open a terminal in the current folder (detects the installed terminal; overridable).

### Search and preview
- **FR-21** Live search (`Ctrl+F`): the view narrows as you type, and subfolders are searched in the background once typing pauses (`Enter` at once), streaming results.
- **FR-22** Preview pane (`Alt+P`): image, text/code, folder summary, metadata. `Space` opens a quick preview.
- **FR-23** Properties: size (folders counted in the background), dates, owner, permissions (editable).

### Settings
- **FR-24** Settings saved to `$XDG_CONFIG_HOME/ferrox/settings.toml`: theme (system/dark/light), accent colour, folders first,
  hidden files, default view, confirm trash, single-click open, terminal command, show preview.

## 4. Non-functional requirements
- **NFR-1** Rust stable, edition 2024, `#![forbid(unsafe_code)]` everywhere except the small, reviewed `libc` calls in `ferrox-fs`.
- **NFR-2** Settings writes are atomic (temp file + rename); a broken file is kept aside, never overwritten.
- **NFR-3** Pure logic lives in `ferrox-core` and is unit-tested; `ferrox-fs` is tested against temporary folders.
- **NFR-4** `cargo clippy -- -D warnings` and `cargo test --workspace` pass in CI.
- **NFR-5** Untrusted file names are never passed through a shell; processes are spawned with argument vectors.

## 5. Out of scope for v0.1
Archives as folders, network locations (SFTP/SMB), cross-app file clipboard, git status column, disk usage
treemap, i18n. See [ROADMAP.md](../ROADMAP.md).
