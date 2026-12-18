# Contributing to Ferrox

## Rules of the code

1. **Nothing waits on the UI thread.** Disk, process and network calls run on a worker (`worker::spawn`, the
   job engine, the thumbnail pool). The UI reads results from channels. If you need the disk in a dialog,
   load it in the background or use what the pane already listed.
2. **One source of truth.** A new command is a new `Action` (label + shortcut); menus, keys and the palette pick
   it up. Don't add a second way to name or bind it.
3. **Pure logic goes in `ferrox-core`**, with tests. Anything that touches Linux goes in `ferrox-fs`. The app
   crate only draws and dispatches.
4. **Never through a shell.** Spawn processes with argument vectors; file names are untrusted.
5. **Reversible by default.** Deleting means the Trash, conflicts always ask, and a reversible job returns a
   `Done` record for the undo journal.
6. **`unsafe` lives only in `ferrox-fs/src/sys.rs`**, one small checked wrapper per system call.
7. **Comments say why**, not what.

## Before a pull request

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Try the change in the real window with `FERROX_CONFIG_DIR=$(mktemp -d) cargo run`, and add a screenshot for
anything visible (`FERROX_SCREENSHOT=shot.png` can take it). Say what you did not try. The manual checklist is
in [docs/testing.md](docs/testing.md).

Commit titles say what changed for the person using Ferrox ("Quick Look moves with the arrow keys"),
in under 72 characters.
