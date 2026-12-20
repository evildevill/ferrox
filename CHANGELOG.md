# Changelog

## 0.1.0 — 2026-12-18

First release.

- **Archives as folders**: `.zip` (and `.jar`, `.cbz`), `.7z`, `.rar` (and `.cbr`), `.tar` with gzip, bzip2,
  xz or zstd, and single `.gz`/`.bz2`/`.xz`/`.zst` files open like a folder, read-only, with breadcrumbs
  through them. Drag items out or copy and paste them to extract; open or Quick Look a file inside. *Extract
  Here* (right-click, or *Extract* in the command bar) never overwrites: one top folder lands as it is, loose
  files get a folder named after the archive. *Compress…* makes `.zip`, `.tar.gz`, `.tar.xz`, `.tar.zst` or
  `.7z` at three levels, using every core (`.zip` and `.tar.gz` are about 8 times faster than `zip` and
  `gzip`). Encrypted archives ask for the password and keep it in memory only. Turn it off with *Settings →
  Files → Open archives like folders*.
- Fixed: pressing Enter in the New folder and Lock dialogs did nothing.
- **Storage** (in the sidebar, or click a drive's free-space bar): what fills your home folder or a drive,
  by kind (images, videos, apps and games, caches, build files, app data…) and by folder; what was added
  in the last 7 days and where it went; and what can be cleaned up: the Trash, app caches, `node_modules`
  and other build folders, installers already used, archives already extracted, duplicate files (compared
  by content) and big files untouched for months. Review, tick and remove from there. 2.4 million files are
  counted in about 8 seconds, on every core, staying on one disk and never following links.
- **Typing searches**: start typing anywhere in a folder and the search box takes the letters.
- **Faster, smoother touchpad scrolling**, with momentum after a flick, and a *Scrolling speed* setting.
- Fixed: copying and pasting text (paths in the address bar or the search box, *Copy path*, copying files
  to other apps) did nothing: Ferrox was built without the system clipboard.

- **Quick Look plays and reads**: videos play with a glass control bar (play, scrubber with the time
  under the pointer, sound), music plays with its album art and a waveform you can click to seek,
  PDFs scroll page by page (pages are drawn as they come into view and freed when far away), and
  code is highlighted with line numbers that stay put. `K`, `J`, `L` and `M` control playback.
  Pictures are decoded by `ffmpeg` at the size shown and follow `ffplay`'s sound clock; both stop
  when Quick Look closes, and die with Ferrox.
- **Preview on hover** (off by default; turn it on in Settings): resting the pointer on a file
  shows a card with its preview and facts; `Space` then opens it in Quick Look.
- **Drag and drop that works everywhere**: drop files on a folder, a tab, a breadcrumb or a place
  in the sidebar. Files move within a disk and are copied to another one; `Ctrl` copies, `Shift`
  moves. A card follows the pointer and says what letting go will do ("Move to Photos"). Hold the
  files over a folder and it opens, over a tab and it comes forward, so they can go deeper. A
  folder can't be dropped into itself, and `Esc` cancels a drag.
- **Select with a box**: drag from empty space (or the blank part of a row) to select everything
  the box touches; `Ctrl` or `Shift` adds to the selection. The view scrolls when the box reaches
  its edge, and so it does while dragging files.
- The window title is the folder's name, and a drive's tooltip no longer shows device paths.
- **Updates**: Ferrox looks for a newer release once a day (off in *Settings → About*) and offers it in a
  corner card. It downloads the package that matches the install (`.deb`, `.rpm`, Arch, snap, AppImage or
  tarball), checks it against `SHA256SUMS`, installs it through `pkexec` (an AppImage replaces itself) and
  restarts. You can choose Later or Skip this version.
- **Default file manager**: *Settings → Files* makes Ferrox open folders (from the desktop, other apps and
  `xdg-open`) and hands them back to the previous file manager on request.
- **Show in folder**: as the default, Ferrox answers other apps' "Show in folder" (browser downloads,
  Electron and portal apps) through `org.freedesktop.FileManager1`. It opens the folder in a tab, or reuses
  the tab already showing it, then selects and scrolls to the files. The bus starts Ferrox when it isn't running.
- A file named on the command line now opens its folder with the file selected.
- Fixed: a new tab asked to show a file far down a folder now scrolls to it.
- **A plainer About page**: the icon, the version, updates and links, in the same rows as the other pages.
- **Faster with big selections**: the status line counts a selection again only when it changes,
  so dragging or box-selecting in a folder of 100,000 files keeps a frame under 7 ms.
- **Highlighted code in the preview pane**, with the language named.
- **Smooth scrolling**: the file views glide to where the wheel (or the keyboard) sends them instead of
  jumping, at any frame rate; a click on a row after scrolling no longer jumps the view.
- **Previews for every kind of file** in the grid and the preview pane: PDFs (first page), videos
  (a frame, with a play mark), album covers, fonts, SVG/HEIC and anything else the desktop's
  thumbnailers handle, with `pdftoppm` and `ffmpeg` as fallbacks. Text, code and office documents
  show as a page of their opening lines, labelled with their type. Thumbnails are shared with other
  file managers through the freedesktop cache; failures are remembered so nothing is retried.
- **Faster wheel scrolling**: each notch goes twice as far, and a fast spin speeds up further.
- **Shortcuts with Shift or Alt work**: Ctrl+Shift+N made a new window instead of a folder,
  Ctrl+Shift+T opened a new tab instead of reopening one, Ctrl+Alt+D bookmarked instead of
  duplicating, Ctrl+Shift+L focused the address bar instead of locking. Every shortcut is now
  tested to run only its own action.
- **Faster start and steadier frames**: Wayland skips drawing a window icon it never shows (about
  20 ms); finished thumbnails are uploaded a few milliseconds' worth a frame, and the thumbnail
  memory is capped at 96 MB however big the folder.
- **Paths under your home folder read `~/Pictures`** in the preview pane and in Properties.
- **Theme switch** at the right of the title bar: a sun and moon pill whose knob slides to the theme in
  effect; switching dissolves the old look into the new one.
- Releases: every push to `main` publishes the next version automatically (patch +1, or the version set in
  `Cargo.toml` when that is higher), with the commits since the last release as its notes.
- Settings rows: a long description wraps beside its switch instead of running under it, and an off
  switch keeps a visible edge.
- **About** in Settings: Ferrox's version and licence, its creator (GitHub, hackerwasii.com, wasii.dev) and
  a link to support its development on Patreon.
- **Path suggestions**: typing in the location bar lists the matching folders and files of the
  folder being typed (absolute, `~/` or relative to the open folder), folders first, the matched
  part in bold; before any `/` the sidebar's places, bookmarks and devices are offered too. The
  best match shows greyed after the cursor: Tab or → takes it (a folder keeps its `/`, so Tab, Tab
  walks down a tree), ↑ ↓ choose, Enter opens, Escape closes the list. Folders are read in the
  background, so a slow phone or share never holds up typing.
- Text fields: text sits centred in every field (it hugged the top edge of rename, dialogs and the
  location bar), and New folder / New file select the suggested name so typing replaces it.
- **Phones, cameras and USB drives in the sidebar**: a new *Devices* section lists what is connected, as
  the desktop sees it (Android phones, iPhones, cameras, USB sticks, memory cards, discs, network shares),
  mounted or not. Click to open (mounting first if needed), browse, copy, rename and delete as anywhere
  else; drop files on a device to copy them there (Shift moves). The eject button unmounts it, or makes a
  USB drive safe to unplug; it waits while a copy is still running on it. Tabs show the device's name
  instead of GVfs's internal path, a tab on a device that is pulled out goes Home, deleting on a phone is
  permanent (they keep no Trash; the dialog says so), and pictures over 16 MB on a phone keep their icon
  instead of being pulled over USB for a thumbnail.
- **Transparency you choose**: Settings → Window turns the see-through window off (fully solid) or sets how
  much of the desktop shows through, from 0 to 60% (`opacity` in settings.toml).
- **Settings, redesigned**: a compact two-pane window, the categories (Appearance, Window, Files, Locked
  items, Advanced) in a sidebar and one page of grouped rows at a time, with switches, segmented choices
  and a short note under each option. It shrinks with a small window or a large interface size.
- **Properties, redesigned**: the item's icon, name and kind on top, a Details card, and permissions as
  Read / Write / Execute chips per Owner, Group and Others with the symbolic and octal mode; the size spinner
  is now small and sits beside the summary.
- **Drives show their space**: each drive in the sidebar reads "56 GB free of 500 GB" above its usage bar.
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
- **Lock with a PIN** (`Ctrl+Shift+L`, `Ctrl+Shift+U` or open to unlock): any file or folder is sealed under a
  6–8 digit PIN into one `<name>.ferrox-lock` file (shown under its own name with a lock; *Hide names of
  locked items* gives random `Locked-xxxxxx` names instead); its contents can't be read from a terminal. Argon2id (512 MiB, 2 passes) and XChaCha20-Poly1305 in the STREAM construction; "Lock to this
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
- Settings: "Follow the desktop's accent", "Transparent window", "Use the desktop's font", "Use the
  system title bar".
- Tabs with session restore, dual pane, details and grid views, natural sort, hidden files toggle.
- Background listing, live updates through inotify, virtualised views (100,000 files in ~0.6 s from cold start).
- Copy, move, duplicate, trash, delete with progress, cancel and conflict questions; undo and redo.
- freedesktop.org Trash with a Trash view (restore, delete, empty), shared with other file managers.
- Inline rename, bulk rename with live preview, new folder/file, drag and drop.
- Open with the default app or any installed app (Desktop Entry, shared-mime-info, mimeapps.list); terminal here.
- Filter as you type, recursive search, preview pane, Quick Look, properties with editable permissions.
- Sidebar with XDG folders, bookmarks and mounted devices with free space.
- Command palette, settings (theme, accent, interface size, behaviour), freedesktop thumbnail cache.
