<p align="center"><img src="weather-gtk.png" width="128" alt="Weather"></p>

# Weather

Current conditions and a 7-day forecast for the places you care about,
in a native GTK 4 window. Data comes from [Open-Meteo](https://open-meteo.com),
which is free and needs no API key or account.

![Weather](screenshot.png)

## Features

- Search for places and keep them in a sidebar, each showing its live
  temperature and conditions glyph
- Current conditions with feels-like temperature, humidity, wind speed
  and direction, pressure and precipitation
- Hourly forecast from the current hour through the end of tomorrow,
  with a temperature chart above the hourly strip that marks the
  warmest and coolest hours
- 7-day forecast with high/low temperatures, precipitation probability
  and a temperature-range bar for each day, plus a breakdown of each
  day into night, morning, afternoon and evening with a condition and
  average temperature for each part
- °F / °C units, a manual refresh button, and automatic refresh every
  15 minutes; an "Updated … ago" note by the current conditions shows
  how fresh the data on screen is
- An animated backdrop that follows the weather: rain, drizzle, snow,
  fog and thunderstorms (with lightning) over a gradient that changes
  with the conditions and the time of day. The animation is drawn with
  GSK render nodes and pauses while the window is hidden; it can be
  turned off with the Effects toggle
- Follows your system light/dark preference
- Settings and saved places are stored in
  `~/.local/share/com.andrewkordula.weather/weather-state.json`

## Building

You need a Rust toolchain and the GTK 4 and libadwaita development
libraries:

- Arch: `sudo pacman -S gtk4 libadwaita`
- Debian/Ubuntu: `sudo apt install libgtk-4-dev libadwaita-1-dev`

Then:

```sh
./build.sh
```

This compiles the app in release mode and leaves the binary at
`./weather-gtk`.

## Installing

```sh
./install.sh
```

Installs the binary to `~/.local/bin`, the launcher to
`~/.local/share/applications` and the icon under
`~/.local/share/icons/hicolor` — no sudo involved. Set `PREFIX` to
install somewhere else.

## Test hooks

Two environment variables exist to make the app easy to verify:

- `WEATHER_FORCE_FX=rain|snow|fog|thunder|clear` forces the animated
  backdrop's effect family regardless of the actual conditions.
- `WEATHER_START_PLACE=<name>` geocodes the given place name at
  startup and selects the first match, instead of restoring the saved
  selection.

## License

GNU General Public License v3.0 or later — see `LICENSE`.
