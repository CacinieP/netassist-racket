#!/usr/bin/env bash
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

cargo_bin="$(command -v "${CARGO:-cargo}" 2>/dev/null || true)"
if [[ -z "$cargo_bin" && -z "${CARGO:-}" ]]; then
  if [[ -n "${CARGO_HOME:-}" && -x "$CARGO_HOME/bin/cargo" ]]; then
    cargo_bin="$CARGO_HOME/bin/cargo"
  else
    cargo_bin="$root/../.cargo/bin/cargo"
  fi
fi
if [[ ! -x "$cargo_bin" ]]; then
  echo "Cargo not found. Install Rust or set CARGO=/path/to/cargo." >&2
  exit 127
fi

# Always package a clean staging directory, so --cli-only cannot retain a
# previous GUI executable or stale library modules.
build_dir="$(cd "$root" && pwd -P)/build"
expected_build_dir="$(cd "$root" && pwd -P)/build"
if [[ "$build_dir" != "$expected_build_dir" || "$build_dir" != */build ]]; then
  echo "Refusing to clean unexpected build path: $build_dir" >&2
  exit 1
fi
rm -rf -- "$build_dir"
mkdir -p "$build_dir"

if [[ -z "${CARGO_HOME:-}" && -d "$root/../.cargo" ]]; then
  export CARGO_HOME="$root/../.cargo"
fi
if [[ -z "${RUSTUP_HOME:-}" && -d "$root/../.rustup" ]]; then
  export RUSTUP_HOME="$root/../.rustup"
fi
"$cargo_bin" build --release --manifest-path sidecar/Cargo.toml
cp "sidecar/target/release/netassist-sidecar" build/netassist-sidecar
cp scripts/run.sh build/run.sh
chmod +x build/netassist-sidecar build/run.sh

raco_bin="${RACO:-raco}"
if ! command -v "$raco_bin" >/dev/null 2>&1 && [[ -x "$root/../.racket-install/runtime/racket/bin/raco" ]]; then
  raco_bin="$root/../.racket-install/runtime/racket/bin/raco"
  export PLTUSERHOME="${PLTUSERHOME:-$root/../.racket-user}"
fi
if command -v "$raco_bin" >/dev/null 2>&1; then
  "$raco_bin" exe -o "$root/build/netassist-cli" lib/live-main.rkt
  if [[ "${1:-}" != "--cli-only" ]]; then
    "$raco_bin" exe -o "$root/build/netassist-racket" gui/main.rkt
  fi
elif [[ "${1:-}" != "--cli-only" ]]; then
  echo "Warning: raco not found; producing a sidecar-only CLI bundle." >&2
fi

cp README.md LICENSE build/
cp -R lib build/
if [[ "${1:-}" != "--cli-only" ]]; then
  cp -R gui build/
fi
os="$(uname -s | tr '[:upper:]' '[:lower:]')"
arch="$(uname -m)"
mkdir -p dist
archive="dist/netassist-racket-$os-$arch.tar.gz"
tar -czf "$archive" -C build .
echo "Built $archive"
