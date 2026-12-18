# Contributing to Ferrox

Thanks for helping. Bug reports, fixes, features and clearer docs are all welcome.
This page covers how to build Ferrox, the rules the code follows, and what a pull request needs.

By taking part you agree to the [Code of Conduct](CODE_OF_CONDUCT.md). Found a security problem? Don't open an
issue; see [SECURITY.md](SECURITY.md).

## 🐛 Reporting a bug

[Open an issue](https://github.com/evildevill/ferrox/issues/new/choose) with:

- what you did, what you expected, and what happened instead;
- your distribution, desktop (GNOME, KDE…), Wayland or X11, and `ferrox --version`;
- the log, if anything went wrong: run `RUST_LOG=ferrox=debug ferrox` from a terminal.

A screenshot helps for anything visual. Check that nobody reported it already.

## 💡 Suggesting a feature

Open an issue that starts from the problem ("I can't tell which files are hidden") before the solution.
Look at [docs/roadmap.md](docs/roadmap.md) first: it may be planned, and the issue is the place to shape it.

## 🛠️ Building

You need Rust 1.95 or newer ([rustup.rs](https://rustup.rs)). Nothing else: no GTK, Qt or `-dev` packages.

```sh
git clone https://github.com/evildevill/ferrox && cd ferrox
FERROX_CONFIG_DIR=$(mktemp -d) cargo run -- ~/Downloads
```

`FERROX_CONFIG_DIR` keeps your real settings out of your experiments. Use `cargo run --release` to judge speed:
debug builds are several times slower.

The code is three crates; [docs/architecture.md](docs/architecture.md) explains each module.

```
crates/ferrox-core   the model: entries, sorting, filters, rename rules, undo, settings (pure, unit-tested)
crates/ferrox-fs     the Linux layer: listing, inotify, Trash, transfers, apps/MIME, thumbnails, search
crates/ferrox        the egui application
```

## 📐 Rules of the code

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

## ✅ Before a pull request

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

CI runs the same three. Then:

- **Try it in the real window**, and add a screenshot for anything visible. `FERROX_SCREENSHOT=shot.png` can
  take one, and `FERROX_SCREENSHOT_INPUT` can click and type first; see [docs/testing.md](docs/testing.md).
- **Say what you did not try.** "Not tested on X11" is useful; silence isn't.
- **Touching speed?** Measure before and after with [bench/measure.py](bench/measure.py) and put the numbers in
  the pull request.
- **Touching locking (`vault.rs`, `pin.rs`)?** Explain the change to the format or the key derivation, and keep
  old locked files opening.
- **User-visible change?** Add a line to [CHANGELOG.md](CHANGELOG.md).

## ✍️ Commits and pull requests

Commit titles say what changed for the person using Ferrox ("Quick Look moves with the arrow keys"), in under
72 characters. Keep a pull request to one change; two unrelated fixes are two pull requests.

Every merge to `main` is released automatically as the next patch version, so `main` must always build and
pass its tests.

## 📄 License

Ferrox is MIT licensed. By contributing, you agree that your contribution is licensed under the same terms.
