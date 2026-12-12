#!/bin/sh
# Weather (Tauri) — user install.
# Copies the binary to ~/.local/bin, the icon into the hicolor theme
# and the launcher into ~/.local/share/applications. No root needed.
#
# Runtime requirements: GTK 3 and WebKitGTK 4.1 (present on any
# GNOME system). On Arch, if missing:  sudo pacman -S gtk3 webkit2gtk-4.1
set -eu
cd "$(dirname "$0")"

# The release zip ships the binary beside this script; from a source
# clone, build.sh leaves it in src-tauri/target/release instead.
BIN=weather
if [ ! -f "$BIN" ]; then
  BIN=src-tauri/target/release/weather
fi
install -Dm755 "$BIN" "$HOME/.local/bin/weather"
install -Dm644 icon.png "$HOME/.local/share/icons/hicolor/512x512/apps/weather.png"
install -Dm644 weather.desktop "$HOME/.local/share/applications/weather.desktop"
update-desktop-database "$HOME/.local/share/applications" 2>/dev/null || true

echo "Installed. Run it with:  weather"
echo "Make sure ~/.local/bin is on your PATH (it is by default on Arch/GNOME)."
