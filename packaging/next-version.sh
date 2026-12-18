#!/usr/bin/env bash
# Prints the version the next release from main gets.
#   packaging/next-version.sh <version in Cargo.toml> [released tags…]
# One patch above the newest released vX.Y.Z tag (v0.1.4 → 0.1.5), or the Cargo.toml version when
# that is higher: raising it by hand (to 0.2.0, 1.0.0…) is how a minor or major release is made.
# With no release yet, the Cargo.toml version. Pre-release tags (v1.0.0-rc1) are not counted.
set -euo pipefail

base="${1:?usage: $0 <cargo-version> [tags…]}"
shift
latest="$(printf '%s\n' "$@" | sed -n 's/^v\([0-9][0-9]*\.[0-9][0-9]*\.[0-9][0-9]*\)$/\1/p' | sort -V | tail -n1)"
if [ -z "$latest" ]; then
    echo "$base"
    exit 0
fi
IFS=. read -r major minor patch <<<"$latest"
next="$major.$minor.$((patch + 1))"
# The Cargo.toml version wins when it is ahead of everything released.
if [ "$base" != "$latest" ] && [ "$(printf '%s\n%s\n' "$base" "$latest" | sort -V | tail -n1)" = "$base" ]; then
    echo "$base"
else
    echo "$next"
fi
