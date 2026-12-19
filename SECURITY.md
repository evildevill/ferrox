# Security Policy

Ferrox reads every file name on your disk, runs other programs to open and preview files, and encrypts what you
lock with a PIN. A flaw in any of those can hurt real people, so reports are taken seriously and handled
privately.

## 🔐 Reporting a vulnerability

**Please don't open a public issue for a security problem.** Report it privately instead:

1. Go to the repository's **Security** tab and choose
   [**Report a vulnerability**](https://github.com/evildevill/ferrox/security/advisories/new).
2. Describe the problem, the version (`ferrox --version`), and the steps or a file that shows it.

If you can't use GitHub's private reporting, contact the maintainer, [@evildevill](https://github.com/evildevill),
through the links on that profile and ask for a private channel before sending details.

## ⏱️ What happens next

- You get a first reply within **7 days**.
- We confirm the problem, agree on its severity with you, and work on a fix in a private fork.
- The fix ships as a normal release; the advisory is published once it is out, with credit to you unless you
  prefer otherwise.

Please give us a reasonable time to fix the problem before you disclose it publicly.

## ✅ Supported versions

Every push to `main` is released as a new patch version, so fixes go into the **latest release** only.
Update to it before reporting, and check that the problem is still there.

| Version | Supported |
|---|---|
| Latest release | ✅ |
| Anything older | ❌ |

## 🎯 What counts

Reports we especially want:

- **Locked items** (`ferrox-fs/src/vault.rs`, `ferrox-core/src/pin.rs`): reading anything inside a locked item
  without its PIN, weakening the key derivation, tampering that goes undetected, or plaintext left on disk where
  [docs/locking.md](docs/locking.md) says it isn't.
- **Untrusted file names and contents:** a crafted name, `.desktop` file, archive or document that makes Ferrox
  run a command, write outside the folder it should, or overwrite a file without asking.
- **Running other programs:** injection through *Open with*, the terminal launcher, or the thumbnailers Ferrox
  runs for previews.
- **Archives** (`ferrox-fs/src/archive/`): an archive whose names climb out of the destination (`../`, absolute
  paths, links), that overwrites an existing file when extracted, or that leaves a half-written file behind.
  Ferrox unpacks into a hidden folder first, refuses such names, skips links and device files in tar archives,
  and moves the result into place without replacing anything. Archive passwords are kept in memory only.
- **Show in folder** (`ferrox-fs/src/file_manager1.rs`): a D-Bus call to `org.freedesktop.FileManager1` that
  makes Ferrox do more than show local files, or that opens a place other than the one named.
- **Updates** (`ferrox-fs/src/update.rs`): installing a package that isn't the release's (the download is
  checked against the release's `SHA256SUMS` over HTTPS), or making the update check send anything about you.
- **Privacy:** thumbnails, logs or the Trash keeping traces of locked items.

Not vulnerabilities on their own, because they are documented limits:

- A short PIN can be guessed offline by someone who copies a locked file; see the limits in
  [docs/locking.md](docs/locking.md).
- Programs you open a file with can see it and may keep their own copies.
- Anything that needs root, or an attacker already running code as you.

## 🙏 Thanks

To everyone who reports a problem responsibly: thank you for keeping Ferrox's users safe.
