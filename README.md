<h1 align="center">Ferrox</h1>

<p align="center">
  <b>A file manager for Linux that never waits on the disk.</b><br>
  Tabs, dual panes, a keyboard for everything, and a window that stays responsive on a folder of 100,000 files.<br>
  Written from scratch in Rust. One binary for every distribution, Wayland and X11.
</p>

<p align="center">
  <img src="docs/screenshots/dark.png" alt="Ferrox in dark mode: details view with the preview pane" width="49%">
  <img src="docs/screenshots/light.png" alt="Ferrox in light mode: grid view" width="49%">
</p>

---

Ferrox brings the model of [rustyfiles](https://github.com/gelenmedya/rustyfiles) (Windows and macOS) to Linux:
everything that touches the disk runs off the window's thread, and it speaks the desktop's own standards, so
its Trash, thumbnails and "Open with" are the same ones Nautilus, Dolphin and Thunar use.

## Features

- **Browsing** — tabs (reopen closed, drag files onto a tab), dual pane, details and grid views, natural sort
  (`file2` before `file10`), folders first, hidden files on `Ctrl+H`, breadcrumb bar that turns into a text
  field (`Ctrl+L`, `~` works), back/forward/up, and your tabs reopened at the next start.
- **Never freezes** — listing, thumbnails, searches, folder sizes and every copy run in the background.
  Only the rows on screen are drawn, so 100,000 files scroll like 100.
- **Live** — folders follow changes made by other programs (inotify).
- **Files** — copy, cut, paste, duplicate, rename in place (`F2`), bulk rename with a live preview
  (find/replace, numbering, case), new folder/file, drag and drop (inside the app, and files dropped in from
  other apps). Every operation shows progress and can be cancelled.
- **Nothing lost** — `Delete` moves to the Trash; undo and redo (`Ctrl+Z` / `Ctrl+Y`) for renames, moves,
  copies, trashing and new items; name conflicts always ask (replace / keep both / skip, once or for all), and a
  replaced file is only swapped out after its replacement was copied completely.
- **Trash** — the freedesktop.org Trash shared with every other app: restore, delete for good, empty.
- **Opening** — default app, *Open with…* (from the installed `.desktop` files and your `mimeapps.list`), and a
  terminal in the current folder (`F4`; detects GNOME Terminal, Ptyxis, Konsole, kitty, Alacritty, WezTerm, foot…).
- **Search** — the filter narrows the folder as you type (`*.rs` works); `Enter` searches all subfolders,
  streaming results.
- **Preview** — a preview pane (`Alt+P`) and Quick Look (`Space`, arrows move through the folder) for images
  and text/code.
- **Sidebar** — your XDG folders, bookmarks (`Ctrl+D`), and mounted drives with their free space.
- **Properties** — size of folders counted in the background, owner, and editable permissions.
- **Command palette** — `Ctrl+Shift+P` lists every command with its shortcut, and jumps to places.
- **Clipboard interop** — copied files are also placed on the system clipboard as paths; paths copied in another
  program (plain or `file://`) paste into Ferrox as files.
- **Looks** — a Fluent-style window: files on a rounded card with a command bar, tabs in the title bar,
  a breadcrumb you can click or type into. It follows your desktop's dark/light style and accent colour
  and uses its font (or your own choices in Settings); icons are drawn, not loaded, so they are crisp at
  every zoom and need no icon theme. Prefer your window manager's title bar? One switch in Settings.

## Install

You need Rust 1.95 or newer ([rustup.rs](https://rustup.rs)). No GTK, Qt or `-dev` packages are needed: the
window talks to Wayland or X11 directly.

```sh
git clone <this repository> ferrox && cd ferrox
./packaging/install.sh            # builds, installs to ~/.local (binary, menu entry, icon)
./packaging/install.sh --uninstall
```

Make it the default file manager (folders opened from other apps, "Show in folder"):

```sh
xdg-mime default io.github.ferrox.Ferrox.desktop inode/directory
```

Or just run it: `cargo run --release -- ~/Downloads`.

## Keyboard

| Keys | Action |
|---|---|
| `Ctrl+T` / `Ctrl+W` / `Ctrl+Shift+T` | New tab, close tab, reopen closed tab |
| `Ctrl+Tab`, `Ctrl+PgDn` / `Ctrl+PgUp` | Next / previous tab |
| `Alt+←` `Alt+→` `Alt+↑`, `Backspace` | Back, forward, parent folder |
| `Ctrl+L` | Edit the location |
| `Ctrl+F` | Filter; `Enter` searches subfolders |
| `Ctrl+Shift+P`, `F1` | Command palette |
| `Ctrl+1` / `Ctrl+2` | Details / grid view |
| `Ctrl+Shift+D` or `F3`, `F6` | Dual pane, switch pane |
| `Shift+F5` / `Shift+F6` | Copy / move to the other pane |
| `Ctrl+B`, `Alt+P` | Sidebar, preview pane |
| `Space` | Quick Look |
| `F2` | Rename (bulk rename with several selected) |
| `Ctrl+C` `Ctrl+X` `Ctrl+V`, `Ctrl+Shift+C` | Copy, cut, paste, copy path |
| `Ctrl+Alt+D` | Duplicate |
| `Delete` / `Shift+Delete` | Move to Trash / delete permanently |
| `Ctrl+Shift+N` / `Ctrl+Alt+N` | New folder / new file |
| `Ctrl+Z` / `Ctrl+Y` | Undo / redo |
| `Alt+Enter` | Properties |
| `F4` | Terminal here |
| `Ctrl+H` | Hidden files |
| `Ctrl+=` `Ctrl+-` `Ctrl+0` | Zoom (grid: tile size) |
| `Ctrl+D` | Bookmark this folder |
| `Ctrl+,` | Settings |

## Configuration

Settings live in `~/.config/ferrox/settings.toml` (or `$FERROX_CONFIG_DIR`). They are written atomically; a file
that can't be read is kept aside as `settings.toml.broken-<time>`, never overwritten.

| Variable | Effect |
|---|---|
| `FERROX_CONFIG_DIR` | Keep settings in another folder (portable use, testing) |
| `FERROX_SCREENSHOT=out.png` | Save a screenshot of the window once it has settled, then quit |
| `FERROX_SCREENSHOT_ACTIONS=SelectAll,Settings` | Run these actions before that screenshot |
| `RUST_LOG=ferrox=debug` | More logging |

## Project

| | |
|---|---|
| [docs/requirements.md](docs/requirements.md) | What v0.1 must do |
| [docs/architecture.md](docs/architecture.md) | Crates, threading model, data on disk |
| [docs/testing.md](docs/testing.md) | Test strategy and the manual checklist |
| [docs/roadmap.md](docs/roadmap.md) | What comes next (archives, network places, name index…) |
| [CONTRIBUTING.md](CONTRIBUTING.md) | How to work on Ferrox |

```
crates/ferrox-core   the model: entries, sorting, filters, rename rules, undo, settings (pure, unit-tested)
crates/ferrox-fs     the Linux layer: listing, inotify, Trash, transfers, apps/MIME, thumbnails, search
crates/ferrox        the egui application
```

MIT licensed. Bundled assets keep their own licences: the icons are [Lucide](https://lucide.dev) (ISC,
`crates/ferrox/assets/icons/LICENSE`) and the font is Inal Sans, Cal Sans UI as prepared by rustyfiles
(SIL OFL 1.1, `crates/ferrox/assets/fonts/InalSans-OFL.txt`).
