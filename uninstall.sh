#!/bin/sh
# Uninstall Weather (GTK 4) for the current user.
# Removes exactly what install.sh put under ~/.local (override with
# PREFIX, same as install.sh): the binary, the icon, and the
# launcher entry.  The project directory itself (source, build
# output) is not touched.  Safe to run more than once.

PREFIX="${PREFIX:-$HOME/.local}"
BIN_DIR="$PREFIX/bin"
ICON_THEME_DIR="$PREFIX/share/icons/hicolor"
APPS_DIR="$PREFIX/share/applications"

cd "$(dirname "$0")"

# --- Remove, reporting only what was actually there ----------------------
remove_one () {
   if [ -e "$1" ]; then
      rm -f "$1" && echo "Removed: $1"
   fi
}

remove_one "$BIN_DIR/weather-gtk"
remove_one "$ICON_THEME_DIR/512x512/apps/weather-gtk.png"

# The current launcher name (the application ID) and the legacy
# binary-derived name an earlier version used; remove either.
remove_one "$APPS_DIR/com.andrewkordula.weather.gtk.desktop"
remove_one "$APPS_DIR/weather-gtk.desktop"

# --- Best-effort cache refreshes (never fail the uninstall) --------------
if command -v gtk-update-icon-cache >/dev/null 2>&1 \
   && [ -f "$ICON_THEME_DIR/index.theme" ]; then
   gtk-update-icon-cache -q "$ICON_THEME_DIR" || true
fi

if command -v update-desktop-database >/dev/null 2>&1; then
   update-desktop-database "$APPS_DIR" || true
fi

echo "Uninstall complete."
