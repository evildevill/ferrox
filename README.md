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
- **Lock with a PIN** — `Ctrl+Shift+L` seals any file or folder under a 6–8 digit PIN into one encrypted file
  that keeps its name (`report.pdf` becomes `report.pdf.ferrox-lock`, shown as `report.pdf` with a lock): from a
  terminal (`ls`, `cat`, `strings`, `tar`) nothing inside it can be read. Settings → Locked items → *Hide names of
  locked items* gives random names instead, so not even the name shows. Argon2id + XChaCha20-Poly1305; optionally tied to this computer's key as well. **Open** it with the
  PIN to use it for a while: it is decrypted into memory only, your changes are kept, and it **locks itself
  again** once unused for 5 minutes (adjustable), when you press *Lock now*, and when Ferrox closes.
  *Unlock permanently…* (`Ctrl+Shift+U`) turns it back into a normal item. See
  [How locking works](#how-locking-works).
- **Opening** — default app, *Open with…* (from the installed `.desktop` files and your `mimeapps.list`), and a
  terminal in the current folder (`F4`; detects GNOME Terminal, Ptyxis, Konsole, kitty, Alacritty, WezTerm, foot…).
- **Search** — live: what is shown narrows with every key (`*.rs` works), and once you pause typing all
  subfolders are searched in the background, streaming results (`Enter` searches at once).
- **Preview** — a preview pane (`Alt+P`) and Quick Look (`Space`, arrows move through the folder) for images
  and text/code.
- **Sidebar** — your XDG folders, bookmarks (`Ctrl+D`), and mounted drives with their free space.
- **Properties** — size of folders counted in the background, owner, and editable permissions.
- **Command palette** — `Ctrl+Shift+P` lists every command with its shortcut, and jumps to places.
- **Clipboard interop** — copied files are also placed on the system clipboard as paths; paths copied in another
  program (plain or `file://`) paste into Ferrox as files.
- **Looks** — rustyfiles' look on Linux: a translucent window, files on a darker layer with a command bar,
  tabs in the title bar, Lucide icons coloured by file type, Inal Sans. It follows your desktop's dark/light
  style and accent colour (or your own choices in Settings). Prefer your window manager's title bar? One
  switch in Settings.

## How locking works

- **What you see:** the item is replaced by `<its name>.ferrox-lock` (or a random `Locked-xxxxxx.ferrox-lock`
  with *Hide names of locked items*), readable by you only. Inside is the item (its name, and for a folder every
  name, permission and date in it) encrypted as one stream; unlocking restores the name from there.
- **The key** comes from the PIN through **Argon2id** (512 MiB of memory, 2 passes, a random salt per
  item): one guess costs about 0.8 s and half a gigabyte of RAM, which is what makes guessing on GPUs slow.
- **The encryption** is **XChaCha20-Poly1305** in the STREAM construction over 64 KiB segments: any changed,
  reordered, missing or cut-off part is detected, and a changed file is refused rather than half-restored.
- **Nothing is lost on the way:** the original is deleted only after the locked file was written, flushed and
  read back completely; unlocking unpacks into a private hidden folder and moves the item into place only
  once everything checked out. A wrong PIN changes nothing. Ferrox also clears cached thumbnails of what it
  locks.
- **Opening for a while** checks the PIN and decrypts into a private folder in memory
  (`$XDG_RUNTIME_DIR/ferrox-unlocked`, a tmpfs readable by you only): it never touches the disk, and the
  locked file stays as it was until the item locks again. Then any changes are sealed back in (verified
  before the locked file is replaced) and the memory copy is wiped. "Unused" means: not shown in a Ferrox
  pane, not held open by another program, and not changed. Ferrox won't put what is inside into the Trash,
  thumbnails or bookmarks, since those live on the disk. If Ferrox is killed while an item is open, the
  memory copy stays until logout; opening the item again (with its PIN) picks it up, changes included.
- **Lock to this computer only** adds 32 random bytes kept in `~/.local/share/ferrox/device.key` to the key.
  Without that file a copy of the locked item can't be cracked at all, whatever the PIN; but the item then
  unlocks only where that file is, so back it up.

**Know the limits.** A PIN has few values. Someone who copies a PIN-only locked file can try them all: a
strong PC needs about a day for every 6-digit PIN and a few months for every 8-digit one. For what matters
most, use 8 digits *and* lock to this computer. There is no recovery for a forgotten PIN. Deleting the
original can't guarantee that its old blocks are gone from an SSD or a copy-on-write file system: full-disk
encryption covers that. While an item is open, the programs you open its files with can see them, and
some keep their own traces (a "recent files" list, autosave copies); after *Unlock permanently* the item
is an ordinary file or folder again.

## Install

Download a package from [Releases](https://github.com/evildevill/ferrox/releases) (x86_64):

| Distribution | File | Command |
|---|---|---|
| Debian, Ubuntu, Mint, Pop!_OS | `.deb` | `sudo apt install ./ferrox_*.deb` |
| Fedora, RHEL, openSUSE | `.rpm` | `sudo dnf install ./ferrox-*.rpm` (openSUSE: `sudo zypper install ./ferrox-*.rpm`) |
| Arch, Manjaro, EndeavourOS | `.pkg.tar.zst` | `sudo pacman -U ferrox-bin-*.pkg.tar.zst` |
| Any (snapd) | `.snap` | `sudo snap install --classic --dangerous ferrox_*.snap` |
| Any | `.AppImage` | `chmod +x Ferrox-*.AppImage && ./Ferrox-*.AppImage` |
| Any | `.tar.gz` | unpack, then `./install.sh` (to `~/.local`, no root) |

Every push to `main` publishes a new release, built by [.github/workflows/release.yml](.github/workflows/release.yml):
its version is one patch above the last (v0.1.4 → v0.1.5). For a minor or major release, raise the version in
`Cargo.toml` (to 0.2.0, 1.0.0…) before pushing; numbering carries on from there.

### From source

You need Rust 1.95 or newer ([rustup.rs](https://rustup.rs)). No GTK, Qt or `-dev` packages are needed: the
window talks to Wayland or X11 directly.

```sh
git clone https://github.com/evildevill/ferrox && cd ferrox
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
| `Ctrl+F` | Search (live; `Enter` searches at once) |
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
