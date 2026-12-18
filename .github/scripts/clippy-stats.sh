#!/usr/bin/env bash
# Führt Clippy aus und zählt Warnungen und Fehler, ohne den Build daran scheitern zu lassen.
# Die Zahlen bestimmen die nächste Version (siehe next-version.sh). Echte Compile-Fehler lassen
# danach ohnehin die Tests scheitern, dann gibt es kein Release.
#
# Ausgabe: "warnings=N" und "errors=N" (für $GITHUB_OUTPUT), die Meldungen selbst im Log.
set -uo pipefail

raw=$(mktemp)
unique=$(mktemp)
cargo clippy --all-targets --all-features --message-format=json > "$raw"
status=$?

# bin- und Test-Target melden dieselbe Stelle doppelt -> pro Stelle nur einmal zählen
jq -s '[.[] | select(.reason == "compiler-message") | .message
        | select((.level == "warning" or .level == "error") and (.spans | length > 0))
        | {level, rendered,
           key: [(.code.code // ""), .spans[0].file_name, .spans[0].line_start,
                 .spans[0].column_start, .message]}]
       | unique_by(.key)' "$raw" > "$unique"

warnings=$(jq '[.[] | select(.level == "warning")] | length' "$unique")
errors=$(jq '[.[] | select(.level == "error")] | length' "$unique")

# Clippy ist ohne erkennbare Meldung abgebrochen: als Fehler werten
if [ "$status" -ne 0 ] && [ "$errors" -eq 0 ]; then
  errors=1
fi

jq -r '.[].rendered' "$unique" >&2
echo "Clippy: $warnings Warnung(en), $errors Fehler" >&2

echo "warnings=$warnings"
echo "errors=$errors"
