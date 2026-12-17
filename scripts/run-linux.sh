#!/usr/bin/env bash
# Builds and runs Aster on Linux (WebKitGTK). Extra arguments are passed to Aster, e.g.
#   scripts/run-linux.sh https://example.com
#
# System packages needed to build (Debian / Ubuntu 22.04+):
#   sudo apt install build-essential pkg-config libwebkit2gtk-4.1-dev libgtk-3-dev libxdo-dev
# Fedora:
#   sudo dnf install gcc pkgconf-pkg-config webkit2gtk4.1-devel gtk3-devel libxdo-devel
# Arch:
#   sudo pacman -S base-devel webkit2gtk-4.1 gtk3 xdotool
# Rust: https://rustup.rs
#
# Environment:
#   CARGO_TARGET_DIR   build output folder (default: <repo>/target)
#   ASTER_DEBUG=1      log IPC traffic and lifecycle events to stderr
#   ASTER_UI_DIR=dir   serve the UI files from disk (e.g. assets/ui) to edit them without rebuilding
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

command -v cargo >/dev/null || { echo "error: cargo not found (install Rust from https://rustup.rs)" >&2; exit 1; }
if command -v pkg-config >/dev/null && ! pkg-config --exists webkit2gtk-4.1; then
  echo "error: webkit2gtk-4.1 development files not found." >&2
  echo "       Debian/Ubuntu: sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev libxdo-dev" >&2
  exit 1
fi

exec cargo run --release --manifest-path "$ROOT/Cargo.toml" -- "$@"
