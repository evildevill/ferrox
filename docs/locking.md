# How locking works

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
