#!/usr/bin/env bash
# Berechnet die Version des nächsten Builds. Sie steigt bei jedem Build:
#
#   Clippy ohne Warnungen und Fehler  -> Minor  (0.4.3 -> 0.5.0)
#   nur Warnungen                     -> Patch  (0.5.0 -> 0.5.1)
#   Clippy-Fehler, Build läuft aber   -> Patch  (0.5.1 -> 0.5.2)
#   "[major]" in einer Commit-Nachricht seit dem letzten Nightly -> Major (0.5.2 -> 1.0.0)
#
# Steht in Cargo.toml eine höhere Version als beim letzten Nightly (von Hand gesetzt),
# wird genau diese verwendet. Tag-Builds (v1.2.3) nutzen die Version aus dem Tag.
#
# Eingaben (Umgebung): PREV_VERSION, CARGO_VERSION, WARNINGS, ERRORS, MAJOR_REQUESTED (true/false),
#                      TAG_VERSION (leer außer bei Tags), OVERRIDE_VERSION (manueller Lauf)
# Ausgabe: version=…, bump=…, quality=…
set -euo pipefail

is_semver() { [[ "$1" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; }
# true, wenn $1 > $2
version_gt() { [ "$1" != "$2" ] && [ "$(printf '%s\n%s\n' "$1" "$2" | sort -V | tail -n1)" = "$1" ]; }

warnings="${WARNINGS:-0}"
errors="${ERRORS:-0}"

if [ "$errors" -gt 0 ] && [ "$warnings" -gt 0 ]; then
  quality="🛠️ $errors Clippy-Fehler, $warnings Warnung(en)"
elif [ "$errors" -gt 0 ]; then
  quality="🛠️ $errors Clippy-Fehler"
elif [ "$warnings" -gt 0 ]; then
  quality="⚠️ $warnings Warnung(en)"
else
  quality="✅ Sauber"
fi

if [ -n "${TAG_VERSION:-}" ]; then
  version="$TAG_VERSION"
  bump="tag"
elif [ -n "${OVERRIDE_VERSION:-}" ]; then
  version="$OVERRIDE_VERSION"
  bump="manuell"
else
  prev="${PREV_VERSION:-}"
  cargo_version="${CARGO_VERSION:-0.1.0}"
  if ! is_semver "$prev"; then
    # Noch kein Nightly mit Versionsnummer: mit der Version aus Cargo.toml starten
    version="$cargo_version"
    bump="start"
  elif version_gt "$cargo_version" "$prev"; then
    version="$cargo_version"
    bump="Cargo.toml"
  else
    IFS=. read -r major minor patch <<< "$prev"
    if [ "${MAJOR_REQUESTED:-false}" = "true" ]; then
      version="$((major + 1)).0.0"
      bump="major"
    elif [ "$errors" -eq 0 ] && [ "$warnings" -eq 0 ]; then
      version="$major.$((minor + 1)).0"
      bump="minor"
    else
      version="$major.$minor.$((patch + 1))"
      bump="patch"
    fi
  fi
fi

if ! is_semver "$version"; then
  echo "Ungültige Version: '$version' (erwartet X.Y.Z)" >&2
  exit 1
fi

echo "version=$version"
echo "bump=$bump"
echo "quality=$quality"
