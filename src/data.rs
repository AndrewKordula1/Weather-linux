// Weather data layer: models, Open-Meteo access and settings storage.
//
// Ported from the Tauri version's backend. Talks to Open-Meteo (free,
// no API key):
//   Geocoding (city search): https://geocoding-api.open-meteo.com/v1/search
//   Forecast:                https://api.open-meteo.com/v1/forecast
// Forecast times come back in the place's own timezone as plain local
// times (no offset), so they are handled as naive date-times.
//
// Settings and saved places live in weather-state.json in the app's
// data directory (~/.local/share/com.andrewkordula.weather/), using
// exactly the same JSON schema as the Tauri version, so the two apps
// can share the file.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;

use chrono::{Duration as ChronoDuration, NaiveDateTime, Timelike};
use serde::{Deserialize, Serialize};
use serde_json::Value;

// ---------------------------------------------------------------- models

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Place {
    pub id: i64,
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
    pub country: Option<String>,
    pub admin1: Option<String>,
    pub timezone: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CurrentConditions {
    pub time: String,
    pub temperature: f64,
    pub apparent_temperature: f64,
    pub humidity: i64,
    pub is_day: bool,
    pub precipitation: f64,
    pub weather_code: i64,
    pub pressure: f64,
    pub wind_speed: f64,
    pub wind_direction: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HourlyPoint {
    pub time: String,
    pub temperature: f64,
    pub weather_code: i64,
    pub is_day: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DailyPoint {
    pub date: String,
    pub weather_code: i64,
    pub temp_max: f64,
    pub temp_min: f64,
    pub precipitation_probability_max: Option<i64>,
}

/// One quarter of a day in the daily forecast — the same four buckets
/// GNOME Weather uses: Night, Morning, Afternoon, Evening. Aggregated
/// from the day's hourly points (see `day_parts_for`).
#[derive(Debug, Clone)]
pub struct DayPart {
    pub label: &'static str,
    /// Mean of the part's hourly temperatures, in the requested unit.
    pub temperature: f64,
    /// The part's most significant weather code (see
    /// `weather::code_severity`).
    pub weather_code: i64,
    /// Day/night flag of the hour that supplied `weather_code`, so the
    /// glyph matches that hour (moon for a clear night, and so on).
    pub is_day: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Forecast {
    pub current: CurrentConditions,
    pub hourly: Vec<HourlyPoint>,
    /// Every hourly point of the 7-day response, unfiltered — the raw
    /// material for the day-part breakdown. (`hourly` above is the
    /// subset shown in the hourly strip.)
    #[serde(default)]
    pub hourly_full: Vec<HourlyPoint>,
    pub daily: Vec<DailyPoint>,
    pub timezone: String,
}

/// Just the fields the sidebar needs next to each saved place.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaceCurrent {
    pub temperature: f64,
    pub weather_code: i64,
    pub is_day: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppState {
    /// "F" or "C".
    pub unit: String,
    pub effects: bool,
    pub places: Vec<Place>,
    pub selected_id: Option<i64>,
}

impl Default for AppState {
    fn default() -> Self {
        // First run: Surprise, Arizona (geocoding id 5316428).
        let surprise = Place {
            id: 5316428,
            name: "Surprise".to_string(),
            latitude: 33.63059,
            longitude: -112.33322,
            country: Some("United States".to_string()),
            admin1: Some("Arizona".to_string()),
            timezone: Some("America/Phoenix".to_string()),
        };
        AppState {
            unit: "F".to_string(),
            effects: true,
            selected_id: Some(surprise.id),
            places: vec![surprise],
        }
    }
}

// ---------------------------------------------------------------- http

const GEO_BASE: &str = "https://geocoding-api.open-meteo.com/v1/search";
const FORECAST_BASE: &str = "https://api.open-meteo.com/v1/forecast";

fn env_first(keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|k| std::env::var(k).ok())
        .filter(|v| !v.is_empty())
}

fn http() -> &'static reqwest::blocking::Client {
    static CLIENT: OnceLock<reqwest::blocking::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        let mut builder = reqwest::blocking::Client::builder().timeout(Duration::from_secs(30));
        // Honour the standard proxy environment variables when they are
        // set (some networks require a proxy; on a normal desktop they
        // are unset and connections go direct).
        if let Some(u) = env_first(&["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"]) {
            if let Ok(p) = reqwest::Proxy::https(&u) {
                builder = builder.proxy(p);
            }
        }
        if let Some(u) = env_first(&["HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"]) {
            if let Ok(p) = reqwest::Proxy::http(&u) {
                builder = builder.proxy(p);
            }
        }
        builder.build().expect("failed to build HTTP client")
    })
}

/// An error plus its whole source chain, so a failure message names
/// the actual cause (DNS, TLS, proxy…) instead of just the top level.
fn err_text(e: &reqwest::Error) -> String {
    let mut msg = e.to_string();
    let mut src = std::error::Error::source(e);
    while let Some(s) = src {
        msg.push_str(": ");
        msg.push_str(&s.to_string());
        src = s.source();
    }
    msg
}

/// GET a URL as JSON, retrying transient failures up to 5 times with
/// exponential backoff (1s, 2s, 4s, 8s). Timeouts are not retried
/// (they already waited 30s).
fn get_json(url: &str) -> Result<Value, String> {
    let mut attempt = 1u32;
    loop {
        match http().get(url).send() {
            Ok(resp) => {
                return resp
                    .json::<Value>()
                    .map_err(|e| format!("Bad response from Open-Meteo: {e}"));
            }
            Err(e) => {
                if attempt >= 5 || e.is_timeout() {
                    return Err(format!("Could not reach Open-Meteo: {}", err_text(&e)));
                }
                std::thread::sleep(Duration::from_secs(1u64 << (attempt - 1)));
                attempt += 1;
            }
        }
    }
}

fn units_params(fahrenheit: bool) -> &'static str {
    if fahrenheit {
        "temperature_unit=fahrenheit&wind_speed_unit=mph&precipitation_unit=inch"
    } else {
        "temperature_unit=celsius&wind_speed_unit=kmh&precipitation_unit=mm"
    }
}

fn fnum(v: &Value) -> f64 {
    v.as_f64().unwrap_or(0.0)
}

fn inum(v: &Value) -> i64 {
    v.as_i64().unwrap_or_else(|| v.as_f64().unwrap_or(0.0) as i64)
}

fn parse_time(s: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M").ok()
}

// ---------------------------------------------------------------- queries

pub fn search_places(query: &str) -> Result<Vec<Place>, String> {
    let url = format!(
        "{}?name={}&count=10&language=en&format=json",
        GEO_BASE,
        urlencoding(query)
    );
    let json = get_json(&url)?;
    let mut places = Vec::new();
    if let Some(results) = json.get("results").and_then(|r| r.as_array()) {
        for r in results {
            places.push(Place {
                id: inum(&r["id"]),
                name: r["name"].as_str().unwrap_or("").to_string(),
                latitude: fnum(&r["latitude"]),
                longitude: fnum(&r["longitude"]),
                country: r["country"].as_str().map(|s| s.to_string()),
                admin1: r["admin1"].as_str().map(|s| s.to_string()),
                timezone: r["timezone"].as_str().map(|s| s.to_string()),
            });
        }
    }
    Ok(places)
}

pub fn get_forecast(place: &Place, fahrenheit: bool) -> Result<Forecast, String> {
    let url = format!(
        "{}?latitude={}&longitude={}\
         &current=temperature_2m,relative_humidity_2m,apparent_temperature,is_day,precipitation,weather_code,pressure_msl,wind_speed_10m,wind_direction_10m\
         &hourly=temperature_2m,weather_code,is_day\
         &daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max\
         &{}&timezone=auto&forecast_days=7",
        FORECAST_BASE,
        place.latitude,
        place.longitude,
        units_params(fahrenheit)
    );
    let json = get_json(&url)?;

    let c = json
        .get("current")
        .ok_or("Forecast has no current conditions.")?;
    let current = CurrentConditions {
        time: c["time"].as_str().unwrap_or("").to_string(),
        temperature: fnum(&c["temperature_2m"]),
        apparent_temperature: fnum(&c["apparent_temperature"]),
        humidity: inum(&c["relative_humidity_2m"]),
        is_day: inum(&c["is_day"]) != 0,
        precipitation: fnum(&c["precipitation"]),
        weather_code: inum(&c["weather_code"]),
        pressure: fnum(&c["pressure_msl"]),
        wind_speed: fnum(&c["wind_speed_10m"]),
        wind_direction: inum(&c["wind_direction_10m"]),
    };

    // Hourly. The response already carries all 7 days (forecast_days=7
    // above); keep the whole series in `hourly_full` for the day-part
    // breakdown, and filter a subset — the current hour through the
    // end of tomorrow — into `hourly` for the hourly strip and chart.
    let mut hourly = Vec::new();
    let mut hourly_full = Vec::new();
    if let (Some(cur_time), Some(h)) = (parse_time(&current.time), json.get("hourly")) {
        let start = cur_time
            .date()
            .and_hms_opt(cur_time.hour(), 0, 0)
            .unwrap_or(cur_time);
        let end = start.date().and_hms_opt(0, 0, 0).unwrap_or(start) + ChronoDuration::days(2);
        let times = h["time"].as_array().cloned().unwrap_or_default();
        let temps = h["temperature_2m"].as_array().cloned().unwrap_or_default();
        let codes = h["weather_code"].as_array().cloned().unwrap_or_default();
        let days = h["is_day"].as_array().cloned().unwrap_or_default();
        let n = *[times.len(), temps.len(), codes.len(), days.len()]
            .iter()
            .min()
            .unwrap_or(&0);
        for i in 0..n {
            let Some(t) = times[i].as_str().and_then(parse_time) else {
                continue;
            };
            let point = HourlyPoint {
                time: times[i].as_str().unwrap_or("").to_string(),
                temperature: fnum(&temps[i]),
                weather_code: inum(&codes[i]),
                is_day: inum(&days[i]) != 0,
            };
            hourly_full.push(point.clone());
            if t < start || t >= end {
                continue;
            }
            hourly.push(point);
        }
    }

    let mut daily = Vec::new();
    if let Some(d) = json.get("daily") {
        let times = d["time"].as_array().cloned().unwrap_or_default();
        let codes = d["weather_code"].as_array().cloned().unwrap_or_default();
        let maxs = d["temperature_2m_max"].as_array().cloned().unwrap_or_default();
        let mins = d["temperature_2m_min"].as_array().cloned().unwrap_or_default();
        let probs = d["precipitation_probability_max"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let n = *[times.len(), codes.len(), maxs.len(), mins.len()]
            .iter()
            .min()
            .unwrap_or(&0);
        for i in 0..n {
            daily.push(DailyPoint {
                date: times[i].as_str().unwrap_or("").to_string(),
                weather_code: inum(&codes[i]),
                temp_max: fnum(&maxs[i]),
                temp_min: fnum(&mins[i]),
                precipitation_probability_max: probs.get(i).and_then(|v| {
                    if v.is_null() {
                        None
                    } else {
                        Some(inum(v))
                    }
                }),
            });
        }
    }

    Ok(Forecast {
        timezone: json["timezone"]
            .as_str()
            .unwrap_or(place.timezone.as_deref().unwrap_or(""))
            .to_string(),
        current,
        hourly,
        hourly_full,
        daily,
    })
}

/// Break one day of the forecast into GNOME Weather's four parts —
/// Night (00:00–05:59), Morning (06:00–11:59), Afternoon (12:00–17:59)
/// and Evening (18:00–23:59), by the place's local (naive) times. A
/// part's temperature is the mean of its hourly temperatures; its
/// condition is the most significant weather code among its hours
/// (see `weather::code_severity`). Parts with no hourly data are
/// omitted, so the result has 0–4 entries.
pub fn day_parts_for(date: &str, hourly: &[HourlyPoint]) -> Vec<DayPart> {
    const PARTS: [(&str, u32, u32); 4] = [
        ("Night", 0, 6),
        ("Morning", 6, 12),
        ("Afternoon", 12, 18),
        ("Evening", 18, 24),
    ];
    let mut out = Vec::new();
    for (label, from, to) in PARTS {
        let mut sum = 0.0f64;
        let mut count = 0u32;
        let mut best: Option<&HourlyPoint> = None;
        for p in hourly {
            if !p.time.starts_with(date) {
                continue;
            }
            let Some(t) = parse_time(&p.time) else {
                continue;
            };
            let hour = t.hour();
            if hour < from || hour >= to {
                continue;
            }
            sum += p.temperature;
            count += 1;
            let more_significant = match best {
                None => true,
                Some(b) => {
                    crate::weather::code_severity(p.weather_code)
                        > crate::weather::code_severity(b.weather_code)
                }
            };
            if more_significant {
                best = Some(p);
            }
        }
        if let (Some(b), true) = (best, count > 0) {
            out.push(DayPart {
                label,
                temperature: sum / count as f64,
                weather_code: b.weather_code,
                is_day: b.is_day,
            });
        }
    }
    out
}

/// Current conditions only — fills the temperature next to each saved
/// place without fetching a full forecast for every place.
pub fn get_current(place: &Place, fahrenheit: bool) -> Result<PlaceCurrent, String> {
    let unit = if fahrenheit {
        "temperature_unit=fahrenheit"
    } else {
        "temperature_unit=celsius"
    };
    let url = format!(
        "{}?latitude={}&longitude={}&current=temperature_2m,weather_code,is_day&{}&timezone=auto&forecast_days=1",
        FORECAST_BASE, place.latitude, place.longitude, unit
    );
    let json = get_json(&url)?;
    let c = json.get("current").ok_or("No current conditions.")?;
    Ok(PlaceCurrent {
        temperature: fnum(&c["temperature_2m"]),
        weather_code: inum(&c["weather_code"]),
        is_day: inum(&c["is_day"]) != 0,
    })
}

// ---------------------------------------------------------------- state

fn state_path() -> Result<PathBuf, String> {
    let base = gtk4::glib::user_data_dir();
    let dir = base.join("com.andrewkordula.weather");
    std::fs::create_dir_all(&dir).map_err(|e| format!("Could not create data directory: {e}"))?;
    Ok(dir.join("weather-state.json"))
}

pub fn load_state() -> AppState {
    // A missing or corrupt state file just means "use the defaults" —
    // never fail, exactly like the Tauri version's settings loader.
    let Ok(path) = state_path() else {
        return AppState::default();
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return AppState::default();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

pub fn save_state(state: &AppState) -> Result<(), String> {
    let path = state_path()?;
    let text = serde_json::to_string_pretty(state).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| format!("Could not save settings: {e}"))
}

/// Minimal percent-encoding for the geocoding query (avoids a crate).
fn urlencoding(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}
