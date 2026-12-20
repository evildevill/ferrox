<h1 align="center">Ferrox</h1>

<p align="center">
  <b>A file manager for Linux that never waits on the disk.</b><br>
  Opens a folder of 20,000 files in a second, where GNOME Files takes 2.6, using a quarter of its memory.<br>
  Written from scratch in Rust. One binary for every distribution, Wayland and X11.
</p>

<p align="center">
  <a href="https://github.com/evildevill/ferrox/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/evildevill/ferrox?color=e8692a&label=release"></a>
  <a href="https://github.com/evildevill/ferrox/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/evildevill/ferrox/actions/workflows/ci.yml/badge.svg"></a>
  <a href="https://github.com/evildevill/ferrox/releases"><img alt="Downloads" src="https://img.shields.io/github/downloads/evildevill/ferrox/total?color=4c8bf5"></a>
  <a href="LICENSE"><img alt="MIT License" src="https://img.shields.io/badge/license-MIT-2ea44f"></a>
  <a href="https://www.rust-lang.org"><img alt="Rust 1.95+" src="https://img.shields.io/badge/rust-1.95%2B-b7410e?logo=rust"></a>
  <img alt="Linux: Wayland and X11" src="https://img.shields.io/badge/linux-Wayland%20%7C%20X11-333?logo=linux&logoColor=white">
  <a href="https://www.patreon.com/hackerwasii"><img alt="Support on Patreon" src="https://img.shields.io/badge/Patreon-support-F96854?logo=patreon&logoColor=white"></a>
</p>

<p align="center">
  <a href="#install">Install</a> ·
  <a href="#features">Features</a> ·
  <a href="#benchmarks">Benchmarks</a> ·
  <a href="#keyboard">Keyboard</a> ·
  <a href="CONTRIBUTING.md">Contributing</a>
</p>

<p align="center">
  <img src="docs/screenshots/hero.png" alt="Ferrox in light mode showing previews of photos, a PDF, a video, a font and text files in grid view, in front of Ferrox in dark mode showing a details list with the preview pane" width="100%">
</p>

Everything that touches the disk runs off the window's thread, so a slow USB stick or a folder of 100,000 files
never freezes the window. It speaks the desktop's own standards: its Trash, thumbnails and "Open with" are the
same ones Nautilus, Dolphin and Thunar use, so you can switch without losing anything.

<a id="features"></a>

## ✨ Features

- 🗂️ **Tabs and dual pane.** Reopen closed tabs, drag files onto a tab to move them there, and pick up where you
  left off: your tabs come back at the next start.
- ⚡ **Never freezes.** Listing, thumbnails, searches, folder sizes and every copy run in the background. Only
  the rows on screen are drawn, so 100,000 files scroll like 100.
- 🖼️ **Previews of almost everything.** Photos, the first page of a PDF, a frame of a video, album covers,
  fonts, SVG and HEIC, through the same thumbnailers your desktop uses. Text, code and Word or OpenDocument
  files show as a page of their opening lines.
- 🔄 **Live folders.** Changes made by other programs appear as they happen (inotify).
- 📋 **Every file operation.** Copy, cut, paste, duplicate, rename in place (`F2`), bulk rename with a live
  preview (find and replace, numbering, case), new folder or file, drag and drop to and from other apps. Every
  operation shows progress and can be cancelled.
- ↩️ **Nothing lost.** `Delete` moves to the Trash. Undo and redo (`Ctrl+Z` / `Ctrl+Y`) cover renames, moves,
  copies, trashing and new items. Name conflicts always ask, and a replaced file is swapped out only after its
  replacement was copied completely.
- 📦 **Archives open like folders.** Browse `.zip`, `.7z`, `.rar` and `.tar.gz`/`.xz`/`.zst`/`.bz2` without
  unpacking them. Drag items out, copy and paste them, or open one straight from the archive. *Extract Here*
  never overwrites anything, and an archive with loose files gets its own folder. *Compress…* makes `.zip`,
  `.tar.gz`, `.tar.xz`, `.tar.zst` or `.7z` on every core. Password-protected archives ask once and the
  password stays in memory only. [Numbers below](#archive-speed).
- 🧮 **Storage analyzer and cleaner.** See what fills your home folder or any drive, by kind and by folder,
  what was added in the last 7 days and where it went, and what can go: caches, build folders, installers
  already used, archives already extracted, duplicate files and big files untouched for months.
- 🗑️ **The shared Trash.** The freedesktop.org Trash every other app uses: restore, delete for good, empty.
- 🔒 **Lock with a PIN.** `Ctrl+Shift+L` seals any file or folder into one encrypted file (Argon2id and
  XChaCha20-Poly1305) that nothing in a terminal can read. Open it with the PIN to work on it in memory; it
  locks itself again after 5 minutes unused. [How locking works](docs/locking.md).
- 🔎 **Live search.** What is shown narrows with every key (`*.rs` works). Pause typing and every subfolder is
  searched in the background, with results streaming in.
- 📱 **Phones, USB drives and cards.** They appear in the sidebar when plugged in, with their free space;
  mount, browse and eject them from there.
- 👁️ **Preview on hover.** Turn it on in Settings, then rest the pointer on a file: a card shows what
  is inside it (the picture, a PDF's first page, a video frame, album art or the opening lines of code).
- ✋ **Drag, drop and box select.** Drop files on any folder, tab, breadcrumb or sidebar place; hold
  them over a folder and it opens. Drag across empty space to select with a box.
- 🎬 **Quick Look plays and reads.** `Space` opens a file large: videos and music play (with a waveform and
  album art), PDFs scroll page by page, and code is highlighted with line numbers. The arrow keys move
  through the folder; `K` plays or pauses, `J`/`L` skip 10 seconds, `M` mutes. `Alt+P` shows a preview
  pane beside the list.
- 🚀 **Open with anything.** The default app, *Open with…* from your installed apps, or a terminal in the
  current folder (`F4`; GNOME Terminal, Ptyxis, Konsole, kitty, Alacritty, WezTerm, foot and more).
- ⌨️ **A key for everything.** `Ctrl+Shift+P` opens a palette of every command with its shortcut, and jumps to
  places. The address bar (`Ctrl+L`) suggests folders as you type.
- 📊 **Properties.** Folder sizes counted in the background, owner, and editable permissions.
- 🔗 **Clipboard that works both ways.** Copied files also go on the system clipboard as paths, and paths copied
  in another program paste into Ferrox as files.
- 🌗 **Light and dark.** Follows your desktop's style and accent colour, or switch with the sun and moon at the
  top right. A translucent window, Lucide icons coloured by file type, and your window manager's title bar if
  you prefer it.

<a id="benchmarks"></a>

## 📊 Benchmarks

Ferrox against GNOME Files (Nautilus 50.2) opening the same folders, both in grid view with thumbnails on.
Each figure is the average of two runs after a warm-up run, which is how they behave day to day.

| Folder | Time to settle | CPU used | Own memory | Total memory (PSS) |
|---|---:|---:|---:|---:|
| Home folder | **0.9 s** vs 1.4 s | **0.25 s** vs 0.8 s | **21 MB** vs 45 MB | **67 MB** vs 95 MB |
| `/usr/bin`, 2,781 files | **0.95 s** vs 2.7 s | **0.3 s** vs 2.2 s | **22 MB** vs 81 MB | **70 MB** vs 131 MB |
| 20,000 files | **1.0 s** vs 2.6 s | **0.37 s** vs 2.4 s | **25 MB** vs 103 MB | **73 MB** vs 151 MB |
| 189 photos | **0.95 s** vs 1.9 s | **0.3 s** vs 1.5 s | **29 MB** vs 55 MB | **77 MB** vs 111 MB |
| 2,000 pictures | **1.0 s** vs 1.9 s | **0.4 s** vs 2.7 s | **29 MB** vs 80 MB | **78 MB** vs 137 MB |

<sub>Ferrox first, GNOME Files second. <i>Own memory</i> is what the program allocated itself; <i>PSS</i> adds
its fair share of shared libraries and the graphics driver. For Ferrox on 2,000 pictures, one run was disturbed
by the mouse resting on the window and was left out.</sub>

- 🧵 **9 threads** where GNOME Files uses 19 to 25 (44 while making thumbnails).
- 🧊 **Idle means idle.** With nothing changing, Ferrox draws no frames and uses no CPU.
- 🎞️ **Smooth while scrolling.** A frame takes about 1 ms to build and draw (3 ms at the 99th percentile)
  while scrolling through 2,000 pictures. A 60 Hz screen allows 16 ms.
- 🖼️ **The first time through a big photo folder,** before any thumbnail exists, Ferrox settled in about a
  second. GNOME Files kept more than one core busy for the whole 9-second run and reached 350 MB.
- 📏 **Bounded memory.** Thumbnails are capped at 96 MB however large the folder.

Measured on an Intel Core i7-9750H (12 threads), NVMe SSD, NVIDIA RTX 2060 Mobile, Ubuntu 26.04 with GNOME on
Wayland, Ferrox 0.1 release build. Your numbers will differ; the script is in the repository, so you can run
the same comparison on your machine:

```sh
cargo build --release
bench/measure.py 8 "ferrox /usr/bin"   -- target/release/ferrox /usr/bin
bench/measure.py 8 "nautilus /usr/bin" -- nautilus /usr/bin
```

<a id="archive-speed"></a>

### 📦 Archive speed

The same 353 MB folder (1,179 files of source code, build output and logs), packed and unpacked at the normal
level. Ferrox uses all 12 threads; the usual command-line tools are shown for comparison.

| Format | Ferrox packs | Tools pack | Ferrox unpacks | Tools unpack | Size (Ferrox) |
|---|---:|---:|---:|---:|---:|
| `.zip` | **1.5 s** | 12.5 s (`zip -6`) | **0.8 s** | 2.9 s (`unzip`) | 145 MB |
| `.tar.gz` | **1.2 s** | 11.5 s (`gzip`), 1.8 s (`pigz`) | **1.0 s** | 2.3 s (`tar xzf`) | 145 MB |
| `.tar.zst` | 5.6 s | 5.4 s (`zstd -6 -T0`) | **0.46 s** | — | 81 MB |
| `.tar.xz` | **50 s** | 61 s (`xz -6 -T0`) | 0.72 s | 0.61 s (`tar xJf`) | 74 MB |
| `.7z` | **42 s** | 65 s (`7z a -mx5`) | **0.86 s** | 1.5 s (`7z x`) | 74 MB |

<sub>Every archive Ferrox made was checked with `unzip -t`, `7z t`, `tar`, `pigz -t`, `xz -t` and `zstd -t`, and
the ones those tools made open in Ferrox byte for byte. `.zip` and `.tar.gz` are compressed in 1 MB blocks on
every core, the way `pigz` does it, so any unzip reads them. RAR archives can be opened and extracted but not
made: the format is closed.</sub>

<a id="install"></a>

## 📦 Install

Download a package from [Releases](https://github.com/evildevill/ferrox/releases) (x86_64):

| Distribution | File | Command |
|---|---|---|
| Debian, Ubuntu, Mint, Pop!_OS | `.deb` | `sudo apt install ./ferrox_*.deb` |
| Fedora, RHEL, openSUSE | `.rpm` | `sudo dnf install ./ferrox-*.rpm` (openSUSE: `sudo zypper install ./ferrox-*.rpm`) |
| Arch, Manjaro, EndeavourOS | `.pkg.tar.zst` | `sudo pacman -U ferrox-bin-*.pkg.tar.zst` |
| Any (snapd) | `.snap` | `sudo snap install --classic --dangerous ferrox_*.snap` |
| Any | `.AppImage` | `chmod +x Ferrox-*.AppImage && ./Ferrox-*.AppImage` |
| Any | `.tar.gz` | unpack, then `./install.sh` (to `~/.local`, no root) |

To open your folders with Ferrox (from the desktop, other apps and `xdg-open`), press **Make default** in
*Settings → Files*. It works on GNOME, KDE, Xfce, Cinnamon, MATE and others, and the same row hands folders back
to your previous file manager. From a terminal:

```sh
xdg-mime default io.github.ferrox.Ferrox.desktop inode/directory
```

That also makes Ferrox answer **Show in folder** from other apps: a browser's downloads, Electron apps, and
sandboxed (Flatpak, Snap) apps through the desktop portal. Ferrox serves `org.freedesktop.FileManager1` on the
session bus, and the bus starts it when it isn't running. If your previous file manager is open at that moment,
it keeps answering until you close it.

### Updates

Ferrox looks for a new release on GitHub once a day and offers it in a small card. **Download** fetches the
package that matches how you installed it (`.deb`, `.rpm`, Arch package, snap, AppImage or tarball) and checks
it against the release's `SHA256SUMS`. **Install and restart** asks for your password through the desktop, as
its software centre does. An AppImage replaces itself, with no password. Turn the daily check off, or check by
hand, in *Settings → About*. The check sends GitHub nothing but Ferrox's version.

### From source

You need Rust 1.95 or newer ([rustup.rs](https://rustup.rs)). No GTK, Qt or `-dev` packages: the window talks to
Wayland or X11 directly.

```sh
git clone https://github.com/evildevill/ferrox && cd ferrox
./packaging/install.sh              # builds, installs to ~/.local (binary, menu entry, icon)
./packaging/install.sh --uninstall
```

Or just run it: `cargo run --release -- ~/Downloads`. Previews of PDFs and videos use your desktop's
thumbnailers, or `pdftoppm` (poppler-utils) and `ffmpeg` when those are installed.

<a id="keyboard"></a>

## ⌨️ Keyboard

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
| `Ctrl+Shift+L` / `Ctrl+Shift+U` | Lock with a PIN / unlock permanently |
| `Ctrl+Z` / `Ctrl+Y` | Undo / redo |
| `Alt+Enter` | Properties |
| `F4` | Terminal here |
| `Ctrl+H` | Hidden files |
| `Ctrl+=` `Ctrl+-` `Ctrl+0` | Zoom (grid: tile size) |
| `Ctrl+D` | Bookmark this folder |
| `Ctrl+,` | Settings |

## ⚙️ Configuration

Settings live in `~/.config/ferrox/settings.toml` (or `$FERROX_CONFIG_DIR`). They are written atomically; a file
that can't be read is kept aside as `settings.toml.broken-<time>`, never overwritten.

| Variable | Effect |
|---|---|
| `FERROX_CONFIG_DIR` | Keep settings in another folder (portable use, testing) |
| `FERROX_NO_UPDATE_CHECK=1` | Never look for updates on its own (for packagers and managed machines) |
| `FERROX_NO_DBUS=1` | Never answer other apps' "Show in folder", even as the default file manager |
| `FERROX_SCREENSHOT=out.png` | Save a screenshot of the window once it has settled, then quit |
| `FERROX_SCREENSHOT_ACTIONS=SelectAll,Settings` | Run these actions before that screenshot |
| `FERROX_SCREENSHOT_INPUT="key@ctrl+L; type@~/Music"` | Play input before that screenshot ([docs/testing.md](docs/testing.md)) |
| `RUST_LOG=ferrox=debug` | More logging |

## 🧭 Project

| | |
|---|---|
| [CONTRIBUTING.md](CONTRIBUTING.md) | How to build, test and send a change |
| [SECURITY.md](SECURITY.md) | How to report a vulnerability privately |
| [docs/architecture.md](docs/architecture.md) | Crates, threading model, data on disk |
| [docs/locking.md](docs/locking.md) | How PIN locking works, and its limits |
| [docs/testing.md](docs/testing.md) | Test strategy and the manual checklist |
| [ROADMAP.md](ROADMAP.md) | What comes next: network places, a name index, column view |
| [CHANGELOG.md](CHANGELOG.md) | What changed in each release |

```
crates/ferrox-core   the model: entries, sorting, filters, rename rules, undo, settings (pure, unit-tested)
crates/ferrox-fs     the Linux layer: listing, inotify, Trash, transfers, apps/MIME, thumbnails, search
crates/ferrox        the egui application
```

Every push to `main` publishes a release built by [release.yml](.github/workflows/release.yml), one patch
version above the last (v0.1.4 → v0.1.5). For a minor or major release, raise the version in `Cargo.toml`
before pushing.

## 💛 Support

Ferrox is made by [evildevill](https://github.com/evildevill) ([hackerwasii.com](https://hackerwasii.com),
[wasii.dev](https://wasii.dev)). If it saves you time, you can
[support its development on Patreon](https://www.patreon.com/hackerwasii). Starring the repository and
reporting bugs help too.

## 📄 License

MIT, see [LICENSE](LICENSE). Bundled assets keep their own licences: the icons are [Lucide](https://lucide.dev)
(ISC, `crates/ferrox/assets/icons/LICENSE`). Reading ZIP, 7z and RAR uses [rarchive](https://crates.io/crates/rarchive)
(MIT), and parts of the archive code are derived from RustyFiles' `rf-archive` (MIT), whose notice is in
[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md). The font is Inal Sans, Cal Sans UI as prepared by rustyfiles
(SIL OFL 1.1, `crates/ferrox/assets/fonts/InalSans-OFL.txt`).
