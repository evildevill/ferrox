# Changelog

## Unreleased

- **Open locked items for a while**: opening a locked file or folder asks for the PIN and decrypts it into
  memory only (tmpfs); changes are kept, and it locks itself again once unused for 5 minutes (Settings →
  Locked items), with *Lock now*, and when Ferrox closes. *Unlock permanently…* stays for turning it back.
- **Live search**: results narrow as you type and all subfolders are searched once typing pauses.
- **macOS-style window buttons** (close, minimise, zoom) at the top left of the title bar.
- **Menus with room**: every menu row has its icon, the label and the dimmed shortcut lined up, with even
  spacing and rounded highlights.
- **App icon**: a new icon, set on the window; when Ferrox isn't installed it adds its own launcher entry
  for the user, so the dock shows the icon instead of a gear.
- **Faster when idle**: Ferrox redrew its window continuously (the title was re-sent every frame), using
  about 40% of a CPU core doing nothing; now it is about 1%.
- Fixed: the saved tabs could hold a path inside an opened locked item.
- **Lock with a PIN** (`Ctrl+Shift+L`, `Ctrl+Shift+U` or open to unlock): any file or folder is sealed under a
  6–8 digit PIN into one `Locked-xxxxxx.ferrox-lock` file; its name and contents can't be read from a
  terminal. Argon2id (512 MiB, 2 passes) and XChaCha20-Poly1305 in the STREAM construction; "Lock to this
  computer only" adds a device key. Repeated digits and runs like 123456 are refused; the original is
  deleted only after the locked file verified; cached thumbnails of locked files are cleared.
- New look, modelled on rustyfiles' Fluent design: Ferrox draws its own title bar with the tabs and
  window buttons, the files sit on a rounded card with a command bar (New, cut, copy, paste, rename,
  delete, properties, terminal, sort, view, panes), and the breadcrumb and search sit in rounded fields.
- Follows the desktop: its dark/light style and its accent colour.
- A translucent window (the desktop shows faintly through it, blurred where the compositor blurs), a
  darker layer under the files, and raised "lens" pills for the open tab and the current place.
- Icons are Lucide's outline symbols (bundled, rendered by resvg): files in a colour per kind, folders
  solid in the accent colour, sidebar places in the accent.
- Text is set in Inal Sans (bundled); "Use the desktop's font" switches to the system's own.
- Selection is a soft fill with an accent pill, and a run of selected rows reads as one block; empty
  folders and failed searches explain themselves.
- The preview pane shows a large preview with the file's type, size, date and location.
- Dates read "Just now", "5 min ago", "3 h ago", "2 d ago", then "08.11.2026 12:41".
- Settings: "Follow the desktop's accent", "Translucent window", "Use the desktop's font", "Use the
  system title bar".
- Fixed: in dual pane, the column headers of both panes shared their ids, so a click could act on the
  wrong pane.

## 0.1.0 — 2026-12-18

First release.

- Tabs with session restore, dual pane, details and grid views, natural sort, hidden files toggle.
- Background listing, live updates through inotify, virtualised views (100,000 files in ~0.6 s from cold start).
- Copy, move, duplicate, trash, delete with progress, cancel and conflict questions; undo and redo.
- freedesktop.org Trash with a Trash view (restore, delete, empty), shared with other file managers.
- Inline rename, bulk rename with live preview, new folder/file, drag and drop.
- Open with the default app or any installed app (Desktop Entry, shared-mime-info, mimeapps.list); terminal here.
- Filter as you type, recursive search, preview pane, Quick Look, properties with editable permissions.
- Sidebar with XDG folders, bookmarks and mounted devices with free space.
- Command palette, settings (theme, accent, interface size, behaviour), freedesktop thumbnail cache.
