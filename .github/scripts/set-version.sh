#!/usr/bin/env bash
# Schreibt die Build-Version in alle Dateien, aus denen die Pakete ihre Version lesen
# (Cargo.toml/-lock für den Launcher selbst, tauri.conf.json für deb/rpm/AppImage/exe/dmg,
# PKGBUILD und Snap). Nutzt perl, damit es auf Linux, macOS und Windows (Git Bash) gleich läuft.
#
# Aufruf: bash .github/scripts/set-version.sh 1.2.3
set -euo pipefail

version="${1:?Version fehlt}"
if [[ ! "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "Ungültige Version: '$version' (erwartet X.Y.Z)" >&2
  exit 1
fi
export LION_VERSION="$version"

# Paket-Version in Cargo.toml (erste Zeile, die mit "version =" beginnt)
perl -0pi -e 's/^version = "[^"]*"/version = "$ENV{LION_VERSION}"/m' Cargo.toml
# Eigener Eintrag im Lockfile, sonst scheitert "cargo build --locked"
perl -0pi -e 's/(name = "Lion-Launcher"\nversion = )"[^"]*"/$1"$ENV{LION_VERSION}"/' Cargo.lock
# Erste "version" in tauri.conf.json ist die der App
perl -0pi -e 's/"version": "[^"]*"/"version": "$ENV{LION_VERSION}"/' tauri.conf.json
[ -f pkg/PKGBUILD ] && perl -pi -e 's/^pkgver=.*$/pkgver=$ENV{LION_VERSION}/' pkg/PKGBUILD
[ -f snap/snapcraft.yaml ] && perl -pi -e 's/^version: .*$/version: \x27$ENV{LION_VERSION}\x27/' snap/snapcraft.yaml

grep -m1 '^version' Cargo.toml
grep -m1 '"version"' tauri.conf.json
echo "Version gesetzt: $version"
