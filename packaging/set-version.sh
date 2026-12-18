#!/usr/bin/env bash
# Writes <version> into the workspace's Cargo.toml and Cargo.lock, so the build (and
# `ferrox --version`) carries it. The release workflow runs it; nothing is committed.
#   packaging/set-version.sh 0.1.5
set -euo pipefail

version="${1:?usage: $0 <version>}"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]] || { echo "Not a version: $version" >&2; exit 1; }
python3 - "$version" <<'PY'
import re, sys
version = sys.argv[1]

with open("Cargo.toml", encoding="utf-8") as f:
    toml = f.read()
# Only the version under [workspace.package].
new, n = re.subn(r'(\[workspace\.package\][^\[]*?\nversion = ")[^"]*(")', rf"\g<1>{version}\g<2>", toml, count=1)
if n != 1:
    sys.exit("No version under [workspace.package] in Cargo.toml")
with open("Cargo.toml", "w", encoding="utf-8") as f:
    f.write(new)

with open("Cargo.lock", encoding="utf-8") as f:
    lock = f.read()
for crate in ("ferrox", "ferrox-core", "ferrox-fs"):
    lock, n = re.subn(rf'(\[\[package\]\]\nname = "{re.escape(crate)}"\nversion = ")[^"]*(")', rf"\g<1>{version}\g<2>", lock, count=1)
    if n != 1:
        sys.exit(f"{crate} not found in Cargo.lock")
with open("Cargo.lock", "w", encoding="utf-8") as f:
    f.write(lock)
print(f"Version set to {version}")
PY
