# Weather

A weather app for Linux in the spirit of GNOME Weather: current
conditions, an hourly strip through the end of tomorrow, and a 7-day
forecast for the places you save. Built with Tauri — a small Rust
backend and the system's own WebKitGTK webview — so the whole app is
a single ~10 MB binary instead of a bundled browser.

It is the Linux companion to the Windows (WinUI 3) version: same
Open-Meteo data, same layout, same sky gradients matched to the
current conditions, and the same animated rain, drizzle, snow,
thunderstorm and fog effects.

![Weather](screenshot.png)

## Features

- Search any place worldwide and keep a list of saved places, each
  showing its live temperature in the sidebar
- Current conditions with feels-like, humidity, wind, pressure and
  precipitation
- Hourly forecast from the current hour through the end of tomorrow
- 7-day forecast with temperature range bars and precipitation chance
- Sky gradient and animated effects matched to the weather, day and
  night, in light and dark mode
- °F / °C toggle, effects toggle, auto-refresh every 15 minutes
- Places, unit and effects preferences persist between runs

Data comes from Open-Meteo (https://open-meteo.com) — free, no
account, no API key.

## Install

Unzip, then:

    ./install.sh

From a source clone, run `./build.sh` first (below), then
`./install.sh` — it finds the freshly built binary automatically.

That puts the binary in `~/.local/bin`, plus a launcher and icon, so
Weather shows up in your app grid. Runtime requirements are GTK 3
and WebKitGTK 4.1, which any GNOME system already has; on Arch, if
they are ever missing: `sudo pacman -S gtk3 webkit2gtk-4.1`.

## Build from source

    ./build.sh

Needs Rust, Node.js (for the Tauri CLI only — the app itself has no
JavaScript build step), and the usual Tauri Linux development
packages; build.sh lists them for Debian/Ubuntu and Arch. The
release binary lands in `src-tauri/target/release/weather`.

On Windows, run `install-prerequisites.bat` once — it installs
Rust, Node.js, the MSVC C++ build tools and the WebView2 runtime
through winget — then run `build.bat` in a fresh terminal. The
executable lands in `src-tauri/target/release/weather.exe`. The
Windows build renders in WebView2 rather than WebKitGTK and has
not been tested; the Windows version of the app is the WinUI 3 one.

Settings are stored in
`~/.local/share/com.andrewkordula.weather/weather-state.json`.

Licensed under the GNU General Public License v3.0 (or later).
