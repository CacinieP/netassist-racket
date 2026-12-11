#!/usr/bin/env bash
set -euo pipefail
script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
if [[ -x "$script_dir/netassist-racket" || -f "$script_dir/lib/live-main.rkt" ]]; then
  root="$script_dir"
else
  root="$(cd "$script_dir/.." && pwd)"
fi
cd "$root"
if [[ -z "${NETASSIST_SIDECAR:-}" ]]; then
  for candidate in netassist-sidecar build/netassist-sidecar sidecar/target/release/netassist-sidecar sidecar/target/debug/netassist-sidecar; do
    if [[ -x "$candidate" ]]; then
      export NETASSIST_SIDECAR="$root/$candidate"
      break
    fi
  done
fi
case "${1:-}" in
  snapshot|diagnose|capabilities|repair)
    if [[ -x "$root/netassist-cli" ]]; then
      exec "$root/netassist-cli" "$@"
    fi
    exec "${RACKET:-racket}" "$root/lib/live-main.rkt" "$@"
    ;;
esac
if [[ -x "$root/netassist-racket" ]]; then
  exec "$root/netassist-racket" "$@"
fi
if [[ -f "$root/gui/main.rkt" ]]; then
  exec "${RACKET:-racket}" "$root/gui/main.rkt" "$@"
fi
exec "${RACKET:-racket}" "$root/lib/live-main.rkt" "$@"
