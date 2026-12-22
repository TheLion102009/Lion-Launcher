#!/usr/bin/env bash
# Installiert die Tauri CLI v2 nur, wenn sie fehlt oder keine v2 ist.
#
# actions/cache und rust-cache (sichert ~/.cargo/bin mit) legen cargo-tauri oft schon zurück,
# aber ohne Cargos Installations-Metadaten. Ein normales "cargo install" bricht dann mit
# "binary `cargo-tauri` already exists in destination" ab – deshalb erst prüfen, sonst --force.
set -euo pipefail

if version=$(cargo tauri --version 2>/dev/null) && [[ "$version" =~ ^tauri-cli\ 2\. ]]; then
  echo "Tauri CLI schon vorhanden: $version"
  exit 0
fi

cargo install tauri-cli --version "^2" --locked --force
cargo tauri --version
