# 🗺️ Ferrox Roadmap

Where Ferrox is going, in the order we plan to build it. Plans change as people use Ferrox and tell us what
gets in their way: if something here matters to you, or is missing,
[open a feature request](https://github.com/evildevill/ferrox/issues/new/choose) or comment on an existing one.

Want to build one of these? Say so in its issue first, so two people don't do the same work, then see
[CONTRIBUTING.md](CONTRIBUTING.md).

**Legend:** ✅ done · 🚧 in progress · 📝 planned

---

## ✅ v0.1: the everyday file manager (released)

Tabs and dual pane, details and grid views, a sidebar with devices, drives and bookmarks, background listing
and live updates, copy, move and trash with progress and conflict questions, the shared Trash, undo and redo,
bulk rename, drag and drop, *Open with*, a terminal here, live and recursive search, previews of almost every
file type, a preview pane, previews on hover, a Quick Look that plays video and music, scrolls PDFs and
highlights code, properties with permissions, a command palette, PIN-locked items,
light and dark themes, settings, and your tabs restored at the next start.

---

## 📝 v0.2: close the everyday gaps

What people still open another app for.

- ✅ 📦 **Archives as folders.** Open `.zip`, `.tar.*`, `.7z` and `.rar` like a folder and browse inside;
  extract by drag and drop or *Extract Here*; *Compress…* from the right-click menu. *(Done.)*
- 📋 **Copy and paste with other apps.** Files copied in Ferrox paste as files in Nautilus, Dolphin, or a
  browser's upload dialog, and the other way round (`x-special/gnome-copied-files` and `text/uri-list`, on
  Wayland and X11).
- 🖌️ **Icon themes.** Use your system icon theme (Papirus, Adwaita…) as an option beside the built-in icons.
- 🧱 **Column view and list view.** Miller columns for deep folder trees, and a compact list.

## 📝 v0.3: find and tidy

Tools for people with a lot of files.

- ⚡ **Instant search across the disk.** A background index of file names on local drives, so typing finds a
  file anywhere in milliseconds instead of walking folders.
- ✅ 🧮 **Disk usage.** What fills a drive or folder, by kind and by folder, and what grew this week. *(Done:
  the Storage page.)*
- ✅ 👯 **Duplicate finder.** Find identical files by content and choose which copies to keep. *(Done: in
  Storage → Clean up.)*
- 🔀 **Compare two panes** (`Shift+F2`). In dual pane, highlight files missing or newer on one side, then copy
  the differences across.
- 🌿 **Git status column.** Modified, new and ignored badges on files inside a git repository.
- 🏷️ **Tags and colour labels.** Mark files ("Invoices", "Urgent") and filter by tag from the sidebar.
- 🧹 **Folder rules.** Tidy a folder automatically: move old downloads, sort screenshots by month.

## 📝 v0.4: network and sharing

- 🌐 **Network places.** SFTP, SMB (Windows shares) and FTP in the sidebar, through the desktop's GVfs
  connections first, native later.
- 📡 **Ferry.** Send files from one device to another on the same network, compatible with rustyfiles'
  published protocol.

## 📝 v0.5: polish and reach

- 🌍 **Translations.** A translatable interface, so Ferrox speaks your language.
- 📦 **Flathub and AUR packages,** the two places Linux users look first when installing an app.
- 🪟 **Open and Save dialogs.** Ferrox as the file chooser other apps show, through the xdg-desktop-portal
  FileChooser backend.

---

## 💬 Suggest something

The order above is a plan, not a promise. Features that many people ask for, or that someone volunteers to
build, move up. [Open an issue](https://github.com/evildevill/ferrox/issues/new/choose) starting from the problem
you have, and support development on [Patreon](https://www.patreon.com/hackerwasii) if you'd like to speed
things up.
