# Changelog

## Unreleased

- New look, modelled on rustyfiles' Fluent design: Ferrox draws its own title bar with the tabs and
  window buttons, the files sit on a rounded card with a command bar (New, cut, copy, paste, rename,
  delete, properties, terminal, sort, view, panes), and the breadcrumb and search sit in rounded fields.
- Follows the desktop: its dark/light style, its accent colour and its interface font.
- Selection is a soft fill with an accent pill; folders are drawn in warm yellow; empty folders and
  failed searches explain themselves.
- The preview pane shows a large preview with the file's type, size, date and location.
- Dates read "Today, 12:03" and "Yesterday, 09:10".
- Settings: "Follow the desktop's accent", "Use the system title bar".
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
