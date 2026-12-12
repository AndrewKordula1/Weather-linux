#!/bin/sh
# Build Weather (Tauri) from source.
#
# Needs: Rust (cargo), Node.js + npm (only for the Tauri CLI), and the
# Linux build dependencies. On Debian/Ubuntu:
#   sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev \
#                    librsvg2-dev build-essential pkg-config
# On Arch:
#   sudo pacman -S webkit2gtk-4.1 gtk3 libsoup3 librsvg base-devel
set -eu
cd "$(dirname "$0")"

if [ ! -d node_modules ]; then
  npm install
fi

# --no-bundle: produces the plain release binary; packaging is just
# the binary + install.sh (see README).
npx tauri build --no-bundle

echo
echo "Built: src-tauri/target/release/weather"
