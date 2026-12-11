#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
racket_bin="${RACKET:-racket}"

if ! command -v "$racket_bin" >/dev/null 2>&1; then
  echo "Racket not found. Set RACKET=/path/to/racket." >&2
  exit 127
fi

cd "$root"
"$racket_bin" test/diagnostics-test.rkt
"$racket_bin" test/integration-test.rkt
"$racket_bin" test/probe-test.rkt
"$racket_bin" test/settings-test.rkt
"$racket_bin" test/traffic-test.rkt
if [[ "${NETASSIST_LIVE_PROBE:-0}" == "1" ]]; then
  "$racket_bin" test/probe-live-test.rkt
fi
"$racket_bin" lib/main.rkt --demo >/dev/null

if printf '%s' '{bad json' | "$racket_bin" lib/main.rkt >/dev/null; then
  echo "Malformed JSON unexpectedly succeeded." >&2
  exit 1
else
  status=$?
  if [[ "$status" -ne 2 ]]; then
    echo "Malformed JSON returned $status instead of 2." >&2
    exit 1
  fi
fi

echo "All NetAssist Racket checks passed."
