#!/bin/sh
# Install Weather (GTK 4) for the current user — no sudo.
# Installs the binary to ~/.local/bin, the launcher to
# ~/.local/share/applications and the icon to
# ~/.local/share/icons/hicolor. Set PREFIX to install elsewhere.
set -e
cd "$(dirname "$0")"
PREFIX="${PREFIX:-$HOME/.local}"

if ! command -v cargo >/dev/null 2>&1; then
    export PATH="$HOME/.cargo/bin:$PATH"
fi
if ! command -v cargo >/dev/null 2>&1; then
    echo "error: cargo not found. Install Rust from https://rustup.rs/ first." >&2
    exit 1
fi
for lib in gtk4 libadwaita-1; do
    if ! pkg-config --exists "$lib" 2>/dev/null; then
        echo "error: development files for $lib not found." >&2
        echo "  Arch:          sudo pacman -S gtk4 libadwaita" >&2
        echo "  Debian/Ubuntu: sudo apt install libgtk-4-dev libadwaita-1-dev" >&2
        exit 1
    fi
done

./build.sh

mkdir -p "$PREFIX/bin" "$PREFIX/share/applications" \
    "$PREFIX/share/icons/hicolor/512x512/apps"
install -m 755 weather-gtk "$PREFIX/bin/weather-gtk"
install -m 644 com.andrewkordula.weather.gtk.desktop "$PREFIX/share/applications/com.andrewkordula.weather.gtk.desktop"

# Remove a stale launcher an earlier version installed under the old
# binary-derived name. GNOME matches windows to launchers by the
# application ID, so the launcher file carries that name now.
if [ -e "$PREFIX/share/applications/weather-gtk.desktop" ]; then
    rm -f "$PREFIX/share/applications/weather-gtk.desktop"
    echo "Removed stale launcher: $PREFIX/share/applications/weather-gtk.desktop"
fi
install -m 644 weather-gtk.png "$PREFIX/share/icons/hicolor/512x512/apps/weather-gtk.png"

# Refresh caches where the tools exist; never fail the install over them.
gtk-update-icon-cache -q -t "$PREFIX/share/icons/hicolor" 2>/dev/null || true
update-desktop-database "$PREFIX/share/applications" 2>/dev/null || true

echo "Installed weather-gtk to $PREFIX/bin/weather-gtk"
echo "Make sure $PREFIX/bin is on your PATH."
