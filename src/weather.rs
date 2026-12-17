// Weather-code tables and small formatting helpers, mirroring the
// Tauri version's renderer: WMO descriptions and glyphs, condition
// families, background gradients, compass and label formatting.

use chrono::{Datelike, NaiveDate};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Clear,
    PartlyCloudy,
    Overcast,
    Fog,
    Drizzle,
    Rain,
    Snow,
    Thunderstorm,
}

impl Family {
    /// Families that get an animated effect.
    pub fn has_effect(self) -> bool {
        matches!(
            self,
            Family::Rain | Family::Drizzle | Family::Snow | Family::Thunderstorm | Family::Fog
        )
    }

    /// Parse a WEATHER_FORCE_FX value (rain|snow|fog|thunder|clear).
    pub fn from_hook(s: &str) -> Option<Family> {
        match s {
            "rain" => Some(Family::Rain),
            "snow" => Some(Family::Snow),
            "fog" => Some(Family::Fog),
            "thunder" => Some(Family::Thunderstorm),
            "clear" => Some(Family::Clear),
            _ => None,
        }
    }
}

pub fn wmo_desc(code: i64) -> &'static str {
    match code {
        0 => "Clear sky",
        1 => "Mainly clear",
        2 => "Partly cloudy",
        3 => "Overcast",
        45 => "Fog",
        48 => "Depositing rime fog",
        51 => "Light drizzle",
        53 => "Moderate drizzle",
        55 => "Dense drizzle",
        56 => "Light freezing drizzle",
        57 => "Dense freezing drizzle",
        61 => "Slight rain",
        63 => "Moderate rain",
        65 => "Heavy rain",
        66 => "Light freezing rain",
        67 => "Heavy freezing rain",
        71 => "Slight snow fall",
        73 => "Moderate snow fall",
        75 => "Heavy snow fall",
        77 => "Snow grains",
        80 => "Slight rain showers",
        81 => "Moderate rain showers",
        82 => "Violent rain showers",
        85 => "Slight snow showers",
        86 => "Heavy snow showers",
        95 => "Thunderstorm",
        96 => "Thunderstorm with slight hail",
        99 => "Thunderstorm with heavy hail",
        _ => "Unknown",
    }
}

pub fn wmo_glyph(code: i64, is_day: bool) -> &'static str {
    // Each glyph carries U+FE0E to force text (non-emoji) presentation.
    match code {
        0 | 1 => {
            if is_day {
                "☀\u{FE0E}"
            } else {
                "☽\u{FE0E}"
            }
        }
        2 => {
            if is_day {
                "⛅\u{FE0E}"
            } else {
                "☁\u{FE0E}"
            }
        }
        51 | 53 | 55 | 56 | 57 | 61 | 63 | 65 | 66 | 67 | 80 | 81 | 82 => "⛆\u{FE0E}",
        71 | 73 | 75 | 77 | 85 | 86 => "❄\u{FE0E}",
        95 | 96 | 99 => "⛈\u{FE0E}",
        _ => "☁\u{FE0E}",
    }
}

/// How "significant" a weather code is, for picking the one code that
/// represents a span of hours (a day-part, below). The ranking follows
/// impact on someone planning around the weather: thunderstorms —
/// especially with hail — outrank everything; then heavy precipitation
/// (rain, freezing rain, snow, showers at their strongest); then the
/// moderate and slight forms; then drizzle; then fog; then plain cloud
/// cover; clear skies last. Within a family the more intense WMO
/// variant always ranks above the lighter one. Codes not listed (and
/// the gap values Open-Meteo never emits) rank below clear.
pub fn code_severity(code: i64) -> u32 {
    match code {
        99 => 100, // thunderstorm with heavy hail
        96 => 99,  // thunderstorm with slight hail
        95 => 98,  // thunderstorm
        82 => 90,  // violent rain showers
        67 => 89,  // heavy freezing rain
        65 => 88,  // heavy rain
        75 => 87,  // heavy snow fall
        86 => 86,  // heavy snow showers
        66 => 80,  // light freezing rain
        57 => 79,  // dense freezing drizzle
        56 => 78,  // light freezing drizzle
        63 => 77,  // moderate rain
        81 => 76,  // moderate rain showers
        73 => 75,  // moderate snow fall
        85 => 74,  // slight snow showers
        77 => 73,  // snow grains
        61 => 72,  // slight rain
        80 => 71,  // slight rain showers
        71 => 70,  // slight snow fall
        55 => 60,  // dense drizzle
        53 => 59,  // moderate drizzle
        51 => 58,  // light drizzle
        48 => 50,  // depositing rime fog
        45 => 49,  // fog
        3 => 40,   // overcast
        2 => 30,   // partly cloudy
        1 => 20,   // mainly clear
        0 => 10,   // clear sky
        _ => 0,
    }
}

pub fn family_of(code: i64) -> Family {
    match code {
        0 | 1 => Family::Clear,
        2 => Family::PartlyCloudy,
        3 => Family::Overcast,
        45 | 48 => Family::Fog,
        51 | 53 | 55 | 56 | 57 => Family::Drizzle,
        61 | 63 | 65 | 66 | 67 | 80 | 81 | 82 => Family::Rain,
        71 | 73 | 75 | 77 | 85 | 86 => Family::Snow,
        95 | 96 | 99 => Family::Thunderstorm,
        _ => Family::Overcast,
    }
}

/// [top, bottom] gradient pair for a family, split by day/night and
/// light/dark scheme — the same table the Tauri version uses.
pub fn gradient(family: Family, night: bool, dark: bool) -> (&'static str, &'static str) {
    type Pair = (&'static str, &'static str);
    // (dayDark, nightDark, dayLight, nightLight)
    let (day_dark, night_dark, day_light, night_light): (Pair, Pair, Pair, Pair) = match family {
        Family::Clear => (
            ("#2F6BAE", "#1C4E86"),
            ("#232B4D", "#0E132B"),
            ("#BFE3F7", "#7FB8E8"),
            ("#C7CBDD", "#9AA3C0"),
        ),
        Family::PartlyCloudy => (
            ("#5B7A99", "#2E4A66"),
            ("#2C3A55", "#141B2E"),
            ("#C3D5E6", "#8FA9C4"),
            ("#B9BECD", "#8E93AC"),
        ),
        Family::Overcast => (
            ("#3F7A7A", "#223F45"),
            ("#3F7A7A", "#223F45"),
            ("#C2DCDC", "#8FB8B8"),
            ("#C2DCDC", "#8FB8B8"),
        ),
        Family::Fog => (
            ("#5A7A6E", "#2E4238"),
            ("#5A7A6E", "#2E4238"),
            ("#C2DCCB", "#A3B8A9"),
            ("#C2DCCB", "#A3B8A9"),
        ),
        Family::Drizzle => (
            ("#4A6B8A", "#24394F"),
            ("#4A6B8A", "#24394F"),
            ("#C2D2E2", "#93A9C2"),
            ("#C2D2E2", "#93A9C2"),
        ),
        Family::Rain => (
            ("#33507A", "#16283F"),
            ("#33507A", "#16283F"),
            ("#B4C8DE", "#7E9CC0"),
            ("#B4C8DE", "#7E9CC0"),
        ),
        Family::Snow => (
            ("#4E6E90", "#2E4A63"),
            ("#4E6E90", "#2E4A63"),
            ("#E6F0FA", "#C9DCEC"),
            ("#E6F0FA", "#C9DCEC"),
        ),
        Family::Thunderstorm => (
            ("#5B4A7A", "#241A38"),
            ("#5B4A7A", "#241A38"),
            ("#CFC6DE", "#9B8FB8"),
            ("#CFC6DE", "#9B8FB8"),
        ),
    };
    match (dark, night) {
        (true, true) => night_dark,
        (true, false) => day_dark,
        (false, true) => night_light,
        (false, false) => day_light,
    }
}

pub fn compass(deg: i64) -> &'static str {
    const DIRS: [&str; 16] = [
        "N", "NNE", "NE", "ENE", "E", "ESE", "SE", "SSE", "S", "SSW", "SW", "WSW", "W", "WNW",
        "NW", "NNW",
    ];
    let idx = ((deg as f64 / 22.5).round() as i64).rem_euclid(16);
    DIRS[idx as usize]
}

pub fn deg(v: f64) -> String {
    format!("{}°", v.round() as i64)
}

/// "Now" for the first entry, otherwise a 12-hour clock label.
pub fn hour_label(time: &str, is_first: bool) -> String {
    if is_first {
        return "Now".to_string();
    }
    let h: i64 = time.get(11..13).and_then(|s| s.parse().ok()).unwrap_or(0);
    let ampm = if h >= 12 { "PM" } else { "AM" };
    let h12 = if h % 12 == 0 { 12 } else { h % 12 };
    format!("{h12} {ampm}")
}

/// "Today" for the first entry, otherwise the full weekday name.
pub fn weekday_label(date: &str, is_first: bool) -> String {
    if is_first {
        return "Today".to_string();
    }
    match NaiveDate::parse_from_str(date, "%Y-%m-%d") {
        Ok(d) => d.weekday().to_string(),
        Err(_) => date.to_string(),
    }
}

/// "Admin1, Country" subtitle for a place (either part may be absent).
pub fn place_sub(place: &crate::data::Place) -> String {
    [place.admin1.as_deref(), place.country.as_deref()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(", ")
}
