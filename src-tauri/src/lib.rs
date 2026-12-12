// Weather for Linux — Tauri backend.
//
// Talks to Open-Meteo (free, no API key), mirroring the Windows
// version's service layer:
//   Geocoding (city search): https://geocoding-api.open-meteo.com/v1/search
//   Forecast:                https://api.open-meteo.com/v1/forecast
// Forecast times come back in the place's own timezone as plain local
// times (no offset), so they are handled as naive date-times, exactly
// like the C# version does.
//
// Settings and saved places live in weather-state.json in the app's
// data directory (~/.local/share/com.andrewkordula.weather/).

use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;

use chrono::{Duration as ChronoDuration, NaiveDateTime, Timelike};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::Manager;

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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Forecast {
    pub current: CurrentConditions,
    pub hourly: Vec<HourlyPoint>,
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

fn http() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        let mut builder = reqwest::Client::builder().timeout(Duration::from_secs(30));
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
/// exponential backoff (1s, 2s, 4s, 8s) — same policy as the Windows
/// version. Timeouts are not retried (they already waited 30s).
async fn get_json(url: &str) -> Result<Value, String> {
    let mut attempt = 1u32;
    loop {
        match http().get(url).send().await {
            Ok(resp) => {
                return resp
                    .json::<Value>()
                    .await
                    .map_err(|e| format!("Bad response from Open-Meteo: {e}"));
            }
            Err(e) => {
                if attempt >= 5 || e.is_timeout() {
                    return Err(format!("Could not reach Open-Meteo: {}", err_text(&e)));
                }
                tokio::time::sleep(Duration::from_secs(1u64 << (attempt - 1))).await;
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

// ---------------------------------------------------------------- commands

#[tauri::command]
async fn search_places(query: String) -> Result<Vec<Place>, String> {
    let url = format!(
        "{}?name={}&count=10&language=en&format=json",
        GEO_BASE,
        urlencoding(&query)
    );
    let json = get_json(&url).await?;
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

#[tauri::command]
async fn get_forecast(place: Place, fahrenheit: bool) -> Result<Forecast, String> {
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
    let json = get_json(&url).await?;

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

    // Hourly: from the current hour through the end of tomorrow.
    let mut hourly = Vec::new();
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
            if t < start || t >= end {
                continue;
            }
            hourly.push(HourlyPoint {
                time: times[i].as_str().unwrap_or("").to_string(),
                temperature: fnum(&temps[i]),
                weather_code: inum(&codes[i]),
                is_day: inum(&days[i]) != 0,
            });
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
        daily,
    })
}

/// Current conditions only — fills the temperature next to each saved
/// place without fetching a full forecast for every place.
#[tauri::command]
async fn get_current(place: Place, fahrenheit: bool) -> Result<PlaceCurrent, String> {
    let unit = if fahrenheit {
        "temperature_unit=fahrenheit"
    } else {
        "temperature_unit=celsius"
    };
    let url = format!(
        "{}?latitude={}&longitude={}&current=temperature_2m,weather_code,is_day&{}&timezone=auto&forecast_days=1",
        FORECAST_BASE, place.latitude, place.longitude, unit
    );
    let json = get_json(&url).await?;
    let c = json.get("current").ok_or("No current conditions.")?;
    Ok(PlaceCurrent {
        temperature: fnum(&c["temperature_2m"]),
        weather_code: inum(&c["weather_code"]),
        is_day: inum(&c["is_day"]) != 0,
    })
}

// ---------------------------------------------------------------- state

fn state_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("No app data directory: {e}"))?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("Could not create data directory: {e}"))?;
    Ok(dir.join("weather-state.json"))
}

#[tauri::command]
fn load_state(app: tauri::AppHandle) -> AppState {
    // A missing or corrupt state file just means "use the defaults" —
    // never fail, exactly like the Windows version's settings loader.
    let Ok(path) = state_path(&app) else {
        return AppState::default();
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return AppState::default();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

#[tauri::command]
fn save_state(app: tauri::AppHandle, state: AppState) -> Result<(), String> {
    let path = state_path(&app)?;
    let text = serde_json::to_string_pretty(&state).map_err(|e| e.to_string())?;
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

// ---------------------------------------------------------------- run

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            search_places,
            get_forecast,
            get_current,
            load_state,
            save_state
        ])
        .run(tauri::generate_context!())
        .expect("error while running Weather");
}
