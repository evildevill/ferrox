# Ferrox — Architecture

## Crates

```
crates/
  ferrox-core   pure model: no UI, no OS calls beyond std. Unit-tested.
  ferrox-fs     the Linux layer: everything that touches the disk, processes or the desktop.
  ferrox        the egui application.
```

Dependencies point one way: `ferrox → ferrox-fs → ferrox-core`. Nothing in `core` knows about egui;
nothing in `fs` knows about the window.

### ferrox-core
| Module | Holds |
|---|---|
| `entry` | `Entry` (one item of a folder) and `EntryKind` |
| `kind` | file type families from extensions (image, code, archive…) for icons and the Kind column |
| `sort` | `SortSpec`, natural comparison, folders first |
| `filter` | the as-you-type filter (substring or `*`/`?` glob) |
| `history` | back/forward stack |
| `format` | sizes, dates, permission strings |
| `rename` | bulk rename rules and validation |
| `names` | conflict-free names (`a (2).txt`) and name validation |
| `uri` | `file://` URIs and percent-encoding (shared by Trash and thumbnails) |
| `trashinfo` | the `.trashinfo` format |
| `undo` | the undo/redo journal |
| `settings` | `Settings` with atomic load/save |
| `pin` | the locking PIN: 6–8 ASCII digits, easy guesses refused, wiped from memory on drop, hidden from `Debug` |

### ferrox-fs
| Module | Holds |
|---|---|
| `listing` | read a folder into `Vec<Entry>` |
| `watch` | inotify watch of the open folders (via `notify`) |
| `places` | XDG user folders, mounted devices (`/proc/self/mountinfo`) and free space (`statvfs`) |
| `devices` | Phones, cameras, USB drives, cards, discs and shares from the desktop's volume monitor (`gio mount -li`); mount, unmount, eject with `gio mount`; browsed through their local path (mount point or GVfs FUSE) |
| `trash` | the freedesktop.org home Trash: trash, list, restore, delete, empty |
| `jobs` | the transfer engine: copy, move, trash, delete, with progress, cancel and conflict questions |
| `apps` | `.desktop` applications, MIME types from shared-mime-info globs, defaults from `mimeapps.list` |
| `launch` | open with default app, launch an app, open a terminal; always detached, never through a shell |
| `search` | recursive name search, streaming and cancellable |
| `thumbs` | thumbnails, sharing the freedesktop cache (`~/.cache/thumbnails`) with other file managers |
| `desktop` | the desktop's dark/light preference and accent colour (GNOME settings), read in the background |
| `props` | recursive folder size, owner names, permission changes |
| `vault` | locking: Argon2id key, XChaCha20-Poly1305 STREAM over a tar of the item, verify-then-delete, the optional device key; `Session`, an item opened for a while in RAM and sealed back; `in_use` (other programs' open files, from `/proc`) |

### ferrox (the app)
| Module | Holds |
|---|---|
| `app` | `FerroxApp`: settings, tabs, clipboard, jobs, undo, dialogs; the frame loop |
| `pane` | one folder view: location, entries, visible order, selection, filter, search, watcher |
| `tab` | one or two panes |
| `actions` | the `Action` enum: label, shortcut, and `run` — shared by keys, menus and the palette |
| `worker` | background pools: listing, thumbnails, one-shot tasks; results come back over channels |
| `opened` | locked items opened for a while: opening off the UI thread, deciding when each is unused, locking again |
| `integrate` | the window icon, and a launcher entry for the user when Ferrox isn't installed (so the dock shows the icon) |
| `shot` | scripted screenshots and input playback (`FERROX_SCREENSHOT*`), for docs and visual checks |
| `ui/mod` | the layout: title bar, address row, sidebar, and the card holding command bar, panes, preview and status |
| `ui/theme` | the palette (dark and light, Fluent-style values), the desktop's font in two weights, widget styling, the selection pill |
| `ui/window` | Ferrox's own window frame: rounded background, edge resizing, dragging, macOS-style close/minimise/zoom buttons |
| `ui/icons` | file icons and interface glyphs: bundled Lucide SVGs rendered by resvg into cached textures, tinted when drawn |
| `ui/menus` | the context menus, and the one menu row (`item`, `separator`) every menu and popup is drawn with |
| `ui/tabs`, `toolbar`, `commandbar`, `sidebar`, `files`, `preview`, `status`, `menus`, `dialogs` | one part of the window each |

### The look

Modelled on rustyfiles' Fluent design as it draws on Linux: a see-through window whose shell (title bar,
address row, sidebar) is tinted 84 % opaque, so the desktop shows faintly as Mica shows the wallpaper,
around a darker translucent layer that holds the files. What is chosen in a strip (the open tab, the
current place) is a raised "lens" pill; selected rows are a neutral fill with a 3 px accent pill, and a run
of them joins into one block; hover is a faint fill; rows are 30 px. The accent and dark/light mode
follow the desktop (GNOME's `accent-color` and `color-scheme`) unless Settings says otherwise. Every
colour comes from `theme::Palette`: no part picks its own.

Icons are Lucide's SVGs (`crates/ferrox/assets/icons`, ISC), rendered by resvg once per glyph, style and
pixel size into a white texture that is tinted when drawn; strokes thin out above 32 px so big icons stay
light. Text is Inal Sans (`assets/fonts`, OFL), or with "Use the desktop's font" the system's own variable
font (Inter, Adwaita Sans, Ubuntu Sans, Cantarell) or Noto Sans.

## Threading: the window never waits

```
 UI thread (egui frame)                    background threads
 ─────────────────────                     ───────────────────
 Pane::navigate ──── ListRequest ────────▶ lister ── Vec<Entry> ──┐
 frame start  ◀────────────────────────────────────────────────────┘ (channel, generation-tagged)
 ThumbCache::get ─── path ───────────────▶ thumb pool (N threads) ── ColorImage ─▶ texture
 JobManager::start ─ JobSpec ────────────▶ job thread ── Progress / Question / Done ─▶ jobs panel
 watcher (inotify) ─────────────────────── "changed" ─▶ debounced re-list
```

* Each request carries a **generation** number; a late answer for a folder the pane has already left is dropped.
* Workers call `egui::Context::request_repaint` when they post a result, so the UI wakes only when needed.
* A job that meets a name conflict sends a question and blocks *its own* thread on the answer; the UI never blocks.

## Data on disk

| What | Where |
|---|---|
| Settings, bookmarks, session | `$XDG_CONFIG_HOME/ferrox/settings.toml` (`FERROX_CONFIG_DIR` overrides) |
| Thumbnails | `$XDG_CACHE_HOME/thumbnails/{normal,large}/<md5(uri)>.png` (shared, freedesktop spec) |
| Trash | `$XDG_DATA_HOME/Trash/{files,info}` (shared, freedesktop spec) |
| Device key (only once "Lock to this computer only" was used) | `$XDG_DATA_HOME/ferrox/device.key` (mode 600) |

## Locking

`ferrox_fs::vault` seals an item into `<name>.ferrox-lock` (`<name> (2).ferrox-lock`… when taken; `Locked-<random>.ferrox-lock` when names are hidden or too long):

```
header (73 bytes, plain)   "FERROXLK" · version 1 · flags · Argon2 memory/passes/lanes · salt 16 · device key id 16 · nonce 19
segments                   XChaCha20-Poly1305 STREAM-BE32, 64 KiB plaintext + 16-byte tag each, header as associated data
plaintext                  a tar stream of the item (names, modes, dates, links), so nothing about it shows outside
```

Key: `Argon2id(PIN, salt, secret = device key if tied)`, 32 bytes. Lock writes to a hidden `.part` file
(mode 600), fsyncs, reads every segment back, renames it into place, and only then deletes the original and
its thumbnails. Unlock checks the first segment (a wrong PIN fails there, before anything is written),
unpacks into a hidden 700 folder, authenticates the stream to its last segment, then moves the item into
place under its own name (or "name (2)") and deletes the locked file. Headers asking for absurd Argon2 costs
are refused before allocating. The PIN lives in zeroized buffers; egui's undo history of the PIN fields is
dropped every frame. Locking `/`, the home folder, a mount point or the folder holding the device key is
refused.

**Opening for a while** (`vault::Session`, driven by `opened`): the PIN is checked on the first segment, then
the item is unpacked into `$XDG_RUNTIME_DIR/ferrox-unlocked/<salt prefix>/` (refused unless that is tmpfs or
ramfs), with a `<id>.pid` file naming the Ferrox that owns it. The session keeps the derived cipher and header
in memory, so locking again needs no PIN. A fingerprint (names, sizes, times, modes) taken when opened tells
whether anything changed: if not, the locked file is left byte-for-byte as it was; if so, the item is sealed
with the same key and a fresh stream nonce into a `.part` file, verified, and renamed over the locked file.
Then the RAM folder is wiped. A session found left over (Ferrox killed) is picked up again after the PIN and
always sealed back; one owned by another running Ferrox is left to it.

`opened` locks an item again once it has been unused for `relock_minutes`: no pane shows a folder inside
it, no other process has a file inside it open or named on its command line (`/proc/*/fd`, `/proc/*/cmdline`,
scanned every 5 s on a worker thread), and nothing in it changed. Closing the window locks everything,
waiting for locks already under way. What is inside is never sent to the disk by Ferrox: Trash becomes
delete, thumbnails aren't cached, bookmarks are refused, and saved tabs point at the locked file's folder.

## Design rules
1. **One source of truth per concept.** Shortcuts, menu items and palette entries all come from `Action`.
2. **Never through a shell.** File names are untrusted; processes get argument vectors.
3. **Reversible by default.** Delete means Trash; every reversible job records an undo entry.
4. **Pure first.** Anything that can be decided without the disk lives in `ferrox-core` with tests.
