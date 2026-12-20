# Ferrox — Testing

## Automated (runs in CI)

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

| Crate | What the tests cover |
|---|---|
| `ferrox-core` | natural sort (incl. huge numbers), folders-first and column clicks, glob/substring filter, history, size/date/permission formatting, name validation and conflict-free names, bulk-rename rules and conflict detection, `.trashinfo` round trip and tolerant parsing, percent-encoding round trip (non-UTF-8 safe), undo journal, settings round trip, partial files and broken-file quarantine |
| `ferrox-fs` | listing of files, folders, links and broken links; `/proc/self/mountinfo` parsing (escapes, snaps, network mounts); `RENAME_NOREPLACE` never overwrites; `statvfs`; user names via NSS; the Trash (trash twice under one name, restore never overwrites, erase, refuse to trash the Trash); the job engine (copy tree with links, keep-both, merge-replace without leftovers, paste-in-place makes a copy, move and its undo, folder into itself refused, create never replaces, delete); `.desktop` parsing; `Exec` expansion is injection-safe; MIME lookup with fallbacks; recursive search skips hidden; thumbnail PNG text chunks and the spec's MD5 naming; text preview binary detection; folder totals and chmod; updates (versions, the package for each install, checksums); the default file manager (`mimeapps.list` keys, desktop lists, entries and the "Show in folder" activation file, only our own removed); "Show in folder" takes only local `file://` URIs, refuses `..` and caps a flood |
| `ferrox-core` (`pin`) / `ferrox-fs` (`vault`) | PIN rules (length, ASCII digits only, repeated digits and runs refused, never printed); lock/unlock round trip of a file (multi-segment) and of a folder with links and empty folders; neither name, content nor tar markers appear in the locked bytes; a wrong PIN changes nothing; a flipped bit, a cut at a segment boundary, a weakened header and a memory-bomb header are all refused with nothing unpacked; device key needed, other device refused, key file mode 600; cancel leaves the original and no partial file; unlock never replaces an existing item; refusals (already locked, home folder, not a locked file); the Lock and Unlock jobs end to end with the real Argon2 costs; opening for a while decrypts into RAM, keeps the locked file while open, seals changes back and wipes RAM, leaves an unchanged item byte-for-byte alone, refuses a wrong PIN, picks up a session left by a crash (after the PIN), and sees a file held open by another process |
| `ferrox` | every action listed once and no shortcut bound twice; selection with Ctrl/Shift; filter deselects hidden-away items; type-ahead; address resolution (`~`, relative, `file://`); breadcrumbs; palette fuzzy match |

Tests use their own temporary folders and never touch the user's Trash, settings or files.

`cargo test --release -p ferrox-fs kdf_cost -- --ignored --nocapture` prints how long one PIN guess takes on
this machine (about 0.8 s here); keep it near a second when changing `KdfParams::DEFAULT`.

## Visual checks

`FERROX_SCREENSHOT=out.png` saves the window after it has settled and quits, so a layout can be checked
without clicking. `FERROX_SCREENSHOT_ACTIONS=SelectAll,Settings` runs actions first (names as in
`actions.rs`), to show a selection, a dialog or dual pane. `FERROX_SCREENSHOT_INPUT` plays input first, one
step a frame: `click@x,y`, `right@x,y`, `move@x,y`, `press@x,y` / `release@x,y`, `scroll@-200` (points),
`wheel@-1` (notches), `type@text`, `key@Enter` or `key@ctrl+shift+N`, `wait@ms` (for example
`"right@300,216; move@330,300"` shows the context menu). Combine with `FERROX_CONFIG_DIR` and a
hand-written `settings.toml` for a given state (grid view, light theme, preview pane). The README's
screenshot is made this way, in a throwaway `HOME` so no real paths show, with a `gio` on `PATH` that
reports no devices so no phone or drive names show either.

Measured on the development machine (release build, 12 threads, NVMe): a folder of 100,000 files is listed,
sorted and drawn, from a cold start of the process to the saved screenshot, in **0.64 s**. Left alone, the
window draws only when something changes: about 1% of one core while idle (it was about 40% before the
window title stopped being re-sent every frame).

## Manual checklist (before a release)

Run with `FERROX_CONFIG_DIR=$(mktemp -d)` so your own settings stay untouched.

- [ ] Open, navigate by double-click, Backspace, Alt+arrows, breadcrumb, typed path with `~`.
- [ ] Ctrl+H toggles hidden files; the status bar counts hidden ones.
- [ ] Copy/paste a folder into the same folder → "name (2)". Paste over an existing one → conflict dialog; Merge, Keep both, Skip, "for all".
- [ ] Cut/paste moves; Ctrl+Z moves it back; Ctrl+Y again.
- [ ] Delete → item in the Trash (also visible in Nautilus/Dolphin's Trash); restore puts it back; Ctrl+Z after Delete restores.
- [ ] Shift+Delete asks, then deletes.
- [ ] Copy a large file (several GB): progress moves, cancel leaves no partial file.
- [ ] F2 renames in place (extension not selected); F2 with several items opens bulk rename; conflicts shown red.
- [ ] Drag items onto a folder, a tab, a sidebar place (Ctrl copies); drop files from another app into the window.
- [ ] Create a file from a terminal in the open folder → it appears within a fraction of a second.
- [ ] Insert a USB stick → it appears under Devices with its free space.
- [ ] Open with… lists the apps for the type; the default is first. F4 opens a terminal in the folder.
- [ ] Grid view shows thumbnails; Ctrl+=/- resizes tiles. Space opens Quick Look; arrows move.
- [ ] Ctrl+F filter, Enter searches subfolders, Esc returns.
- [ ] Properties: folder size counts up; toggling a permission changes the file (check with `ls -l`).
- [ ] Settings: theme, accent, interface size apply immediately and survive a restart; tabs reopen.
- [ ] Lock a folder with a PIN: `ls -la`, `file`, `strings` and `tar -tf` on the `.ferrox-lock` show nothing of it; a wrong PIN says so and changes nothing; the right PIN brings it back with its dates; "Lock to this computer only" creates `~/.local/share/ferrox/device.key` (mode 600).
- [ ] Open a locked folder with its PIN: it shows under its own name with *Lock now*; nothing appears in the
      folder holding the locked file; edit a file in it, go elsewhere, and after the set minutes it locks
      itself ("… is locked again"); open it again and the edit is there. Same for a locked file opened in its
      app: it stays open while the app has it. Quit Ferrox with an item open: `$XDG_RUNTIME_DIR/ferrox-unlocked`
      is empty afterwards.
- [ ] Archives: double-click a `.zip`, `.7z`, `.rar` and `.tar.gz`; folders open, breadcrumbs show
      `Archive.zip › folder`, Up from the top selects the archive. Open a file inside (it opens from
      `~/.cache/ferrox/from-archives`); Space shows it. Drag an item out, and copy/paste one: it arrives with
      its date. *Extract Here* twice: the second gives `name (2)`; an archive of loose files gets a folder.
      Rename, Delete, New and Paste inside an archive say it is read-only. A 7z with encrypted names asks for
      the password; a wrong one says so. *Compress…* in each format; `unzip -t`, `7z t`, `tar -tf` accept
      them. Cancel a big extract: nothing is left, hidden or not.
- [ ] Storage: open it from the sidebar and from a drive's free-space bar. The categories add up to the
      total; *Last 7 days* names the folders that grew. In *Clean up*, untick one cache and delete the rest:
      only the ticked go, and the header counts what was freed. Move a duplicate to the Trash: the kept copy
      stays. Back, Esc or any place in the sidebar leaves the page; F5 scans again.
- [ ] Paste a path into the address bar and the search box (`Ctrl+V`); *Copy path* then paste it in
      another app. Start typing in a folder: the search box takes the letters.
- [ ] Scroll a long folder with two fingers on a touchpad: it follows at once and a flick glides on.
- [ ] Type in the search box without pressing Enter: matches from subfolders appear after a short pause.
- [ ] Wayland and X11 sessions (`WAYLAND_DISPLAY= ferrox` forces X11/XWayland).
- [ ] Own title bar: drag the window by the empty title bar, double-click maximises, resize from every edge and corner, the three buttons work; with "Use the system title bar" and a restart, the window manager's bar is used instead.
- [ ] Change GNOME's accent colour and dark/light style, restart Ferrox: it follows; with "Follow the desktop's accent" off, the chosen colour is used.
