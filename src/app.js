// Weather — renderer. All data comes from the Rust backend over Tauri
// IPC (window.__TAURI__.core.invoke); the webview never talks to the
// network directly. Behaviour mirrors the Windows version: same
// Open-Meteo data, same hourly window (current hour to end of
// tomorrow), same gradients, same effect families and counts.

"use strict";

const { invoke } = window.__TAURI__.core;

// ------------------------------------------------------------ WMO codes

const WMO_DESC = {
  0: "Clear sky", 1: "Mainly clear", 2: "Partly cloudy", 3: "Overcast",
  45: "Fog", 48: "Depositing rime fog",
  51: "Light drizzle", 53: "Moderate drizzle", 55: "Dense drizzle",
  56: "Light freezing drizzle", 57: "Dense freezing drizzle",
  61: "Slight rain", 63: "Moderate rain", 65: "Heavy rain",
  66: "Light freezing rain", 67: "Heavy freezing rain",
  71: "Slight snow fall", 73: "Moderate snow fall", 75: "Heavy snow fall",
  77: "Snow grains",
  80: "Slight rain showers", 81: "Moderate rain showers", 82: "Violent rain showers",
  85: "Slight snow showers", 86: "Heavy snow showers",
  95: "Thunderstorm", 96: "Thunderstorm with slight hail",
  99: "Thunderstorm with heavy hail",
};

function wmoGlyph(code, isDay) {
  const T = "\uFE0E"; // force text (non-emoji) presentation
  if (code === 0 || code === 1) return (isDay ? "☀" : "☽") + T;
  if (code === 2) return (isDay ? "⛅" : "☁") + T;
  if ([51, 53, 55, 56, 57, 61, 63, 65, 66, 67, 80, 81, 82].includes(code)) return "⛆" + T;
  if ([71, 73, 75, 77, 85, 86].includes(code)) return "❄" + T;
  if ([95, 96, 99].includes(code)) return "⛈" + T;
  return "☁" + T;
}

function familyOf(code) {
  if (code === 0 || code === 1) return "Clear";
  if (code === 2) return "PartlyCloudy";
  if (code === 3) return "Overcast";
  if (code === 45 || code === 48) return "Fog";
  if ([51, 53, 55, 56, 57].includes(code)) return "Drizzle";
  if ([61, 63, 65, 66, 67, 80, 81, 82].includes(code)) return "Rain";
  if ([71, 73, 75, 77, 85, 86].includes(code)) return "Snow";
  if ([95, 96, 99].includes(code)) return "Thunderstorm";
  return "Overcast";
}

// [top, bottom] per family / night / scheme — the Windows version's table.
const GRADIENTS = {
  Clear:        { dayDark: ["#2F6BAE", "#1C4E86"], nightDark: ["#232B4D", "#0E132B"], dayLight: ["#BFE3F7", "#7FB8E8"], nightLight: ["#C7CBDD", "#9AA3C0"] },
  PartlyCloudy: { dayDark: ["#5B7A99", "#2E4A66"], nightDark: ["#2C3A55", "#141B2E"], dayLight: ["#C3D5E6", "#8FA9C4"], nightLight: ["#B9BECD", "#8E93AC"] },
  Overcast:     { dayDark: ["#3F7A7A", "#223F45"], nightDark: ["#3F7A7A", "#223F45"], dayLight: ["#C2DCDC", "#8FB8B8"], nightLight: ["#C2DCDC", "#8FB8B8"] },
  Fog:          { dayDark: ["#5A7A6E", "#2E4238"], nightDark: ["#5A7A6E", "#2E4238"], dayLight: ["#C2DCCB", "#A3B8A9"], nightLight: ["#C2DCCB", "#A3B8A9"] },
  Drizzle:      { dayDark: ["#4A6B8A", "#24394F"], nightDark: ["#4A6B8A", "#24394F"], dayLight: ["#C2D2E2", "#93A9C2"], nightLight: ["#C2D2E2", "#93A9C2"] },
  Rain:         { dayDark: ["#33507A", "#16283F"], nightDark: ["#33507A", "#16283F"], dayLight: ["#B4C8DE", "#7E9CC0"], nightLight: ["#B4C8DE", "#7E9CC0"] },
  Snow:         { dayDark: ["#4E6E90", "#2E4A63"], nightDark: ["#4E6E90", "#2E4A63"], dayLight: ["#E6F0FA", "#C9DCEC"], nightLight: ["#E6F0FA", "#C9DCEC"] },
  Thunderstorm: { dayDark: ["#5B4A7A", "#241A38"], nightDark: ["#5B4A7A", "#241A38"], dayLight: ["#CFC6DE", "#9B8FB8"], nightLight: ["#CFC6DE", "#9B8FB8"] },
};

// ------------------------------------------------------------ state

let state = null;          // { unit, effects, places, selectedId }
let currentForecast = null;
const darkScheme = window.matchMedia("(prefers-color-scheme: dark)");

const $ = (id) => document.getElementById(id);
const fahrenheit = () => state.unit === "F";
const deg = (v) => `${Math.round(v)}°`;
const selectedPlace = () => state.places.find((p) => p.id === state.selectedId) || null;

function setStatus(msg) { $("status").textContent = msg; }

async function saveState() {
  try { await invoke("save_state", { state }); }
  catch (e) { setStatus(String(e)); }
}

// ------------------------------------------------------------ places sidebar

function placeSub(p) {
  return [p.admin1, p.country].filter(Boolean).join(", ");
}

function renderPlaces() {
  const box = $("places");
  box.innerHTML = "";
  for (const p of state.places) {
    const el = document.createElement("div");
    el.className = "place-item" + (p.id === state.selectedId ? " selected" : "");
    el.innerHTML = `
      <div class="p-info">
        <div class="p-name"></div>
        <div class="p-sub"></div>
      </div>
      <div class="p-glyph glyph-font"></div>
      <div class="p-temp"></div>
      <button class="p-remove" title="Remove place">✕</button>`;
    el.querySelector(".p-name").textContent = p.name;
    el.querySelector(".p-sub").textContent = placeSub(p);
    el.addEventListener("click", () => selectPlace(p.id));
    el.querySelector(".p-remove").addEventListener("click", (ev) => {
      ev.stopPropagation();
      removePlace(p.id);
    });
    box.appendChild(el);
    p._el = el;
  }
}

async function refreshSidebarTemps() {
  for (const p of state.places) {
    if (!p._el) continue;
    try {
      const c = await invoke("get_current", { place: p, fahrenheit: fahrenheit() });
      p._el.querySelector(".p-temp").textContent = deg(c.temperature);
      p._el.querySelector(".p-glyph").textContent = wmoGlyph(c.weatherCode, c.isDay);
    } catch { /* leave blank on failure */ }
  }
}

async function selectPlace(id) {
  state.selectedId = id;
  renderPlaces();
  await saveState();
  await loadForecast();
}

async function removePlace(id) {
  state.places = state.places.filter((p) => p.id !== id);
  if (state.selectedId === id) {
    state.selectedId = state.places.length ? state.places[0].id : null;
  }
  renderPlaces();
  await saveState();
  if (selectedPlace()) loadForecast();
  else showEmpty();
}

function showEmpty() {
  $("place-name").textContent = "No place selected";
  $("place-sub").textContent = "";
  $("cur-temp").textContent = "––°";
  $("cur-desc").textContent = "Search for a place to get started.";
  $("cur-feels").textContent = "";
  $("cur-glyph").textContent = "";
  $("details").innerHTML = "";
  $("hourly").innerHTML = "";
  $("daily").innerHTML = "";
  fxSet(null);
}

// ------------------------------------------------------------ forecast

function hourLabel(timeStr, isFirst) {
  if (isFirst) return "Now";
  const h = parseInt(timeStr.slice(11, 13), 10);
  const ampm = h >= 12 ? "PM" : "AM";
  const h12 = h % 12 === 0 ? 12 : h % 12;
  return `${h12} ${ampm}`;
}

function weekdayLabel(dateStr, isFirst) {
  if (isFirst) return "Today";
  const [y, m, d] = dateStr.split("-").map(Number);
  return new Date(y, m - 1, d).toLocaleDateString(undefined, { weekday: "long" });
}

function compass(degVal) {
  const dirs = ["N", "NNE", "NE", "ENE", "E", "ESE", "SE", "SSE",
                "S", "SSW", "SW", "WSW", "W", "WNW", "NW", "NNW"];
  return dirs[Math.round(degVal / 22.5) % 16];
}

async function loadForecast() {
  const place = selectedPlace();
  if (!place) { showEmpty(); return; }
  setStatus("Loading…");
  try {
    const f = await invoke("get_forecast", { place, fahrenheit: fahrenheit() });
    currentForecast = f;
    renderForecast(place, f);
    const t = f.current.time.slice(11, 16);
    setStatus(`Updated ${t} local time · ${f.timezone.replace("_", " ")}`);
  } catch (e) {
    setStatus(String(e));
  }
}

function renderForecast(place, f) {
  const c = f.current;
  $("place-name").textContent = place.name;
  $("place-sub").textContent = placeSub(place);
  $("cur-glyph").textContent = wmoGlyph(c.weatherCode, c.isDay);
  $("cur-temp").textContent = deg(c.temperature);
  $("cur-desc").textContent = WMO_DESC[c.weatherCode] || "Unknown";
  $("cur-feels").textContent = `Feels like ${deg(c.apparentTemperature)}`;

  const windUnit = fahrenheit() ? "mph" : "km/h";
  const precipUnit = fahrenheit() ? "in" : "mm";
  const precip = fahrenheit() ? c.precipitation.toFixed(2) : c.precipitation.toFixed(1);
  const details = [
    ["Humidity", `${c.humidity}%`],
    ["Wind", `${Math.round(c.windSpeed)} ${windUnit} ${compass(c.windDirection)}`],
    ["Pressure", `${Math.round(c.pressure)} hPa`],
    ["Precipitation", `${precip} ${precipUnit}`],
  ];
  $("details").innerHTML = details
    .map(([l, v]) => `<div class="detail"><div class="d-label">${l}</div><div class="d-value">${v}</div></div>`)
    .join("");

  const hourly = $("hourly");
  hourly.innerHTML = "";
  f.hourly.forEach((h, i) => {
    const el = document.createElement("div");
    el.className = "hour";
    el.innerHTML = `<div class="h-time"></div><div class="h-glyph"></div><div class="h-temp"></div>`;
    el.querySelector(".h-time").textContent = hourLabel(h.time, i === 0);
    el.querySelector(".h-glyph").textContent = wmoGlyph(h.weatherCode, h.isDay);
    el.querySelector(".h-temp").textContent = deg(h.temperature);
    hourly.appendChild(el);
  });

  const weekMin = Math.min(...f.daily.map((d) => d.tempMin));
  const weekMax = Math.max(...f.daily.map((d) => d.tempMax));
  const span = Math.max(weekMax - weekMin, 1);
  const daily = $("daily");
  daily.innerHTML = "";
  f.daily.forEach((d, i) => {
    const left = ((d.tempMin - weekMin) / span) * 100;
    const width = Math.max(((d.tempMax - d.tempMin) / span) * 100, 4);
    const el = document.createElement("div");
    el.className = "day";
    el.innerHTML = `
      <div class="d-name"></div>
      <div class="d-glyph"></div>
      <div class="d-pop">${d.precipitationProbabilityMax != null ? "💧 " + d.precipitationProbabilityMax + "%" : ""}</div>
      <div class="d-range"><div class="d-bar" style="left:${left}%;width:${width}%"></div></div>
      <div class="d-temps"><span class="lo">${deg(d.tempMin)}</span> / ${deg(d.tempMax)}</div>`;
    el.querySelector(".d-name").textContent = weekdayLabel(d.date, i === 0);
    el.querySelector(".d-glyph").textContent = wmoGlyph(d.weatherCode, true);
    daily.appendChild(el);
  });

  applyBackground(c.weatherCode, c.isDay);
}

// ------------------------------------------------------------ background + effects hookup

let lastCode = 0, lastIsDay = true;

function applyBackground(code, isDay) {
  lastCode = code; lastIsDay = isDay;
  const fam = familyOf(code);
  const g = GRADIENTS[fam] || GRADIENTS.Overcast;
  const night = !isDay && (fam === "Clear" || fam === "PartlyCloudy");
  const pair = darkScheme.matches
    ? (night ? g.nightDark : g.dayDark)
    : (night ? g.nightLight : g.dayLight);
  document.body.style.background = `linear-gradient(180deg, ${pair[0]}, ${pair[1]})`;
  fxSet(state.effects ? fam : null, darkScheme.matches);
}

darkScheme.addEventListener("change", () => {
  if (currentForecast) applyBackground(lastCode, lastIsDay);
});

// ------------------------------------------------------------ search

let searchTimer = null;

$("search").addEventListener("input", (ev) => {
  clearTimeout(searchTimer);
  const q = ev.target.value.trim();
  if (q.length < 2) { hideResults(); return; }
  searchTimer = setTimeout(() => runSearch(q), 350);
});

$("search").addEventListener("keydown", (ev) => {
  if (ev.key === "Escape") { ev.target.value = ""; hideResults(); }
});

document.addEventListener("click", (ev) => {
  if (!ev.target.closest(".search-wrap")) hideResults();
});

function hideResults() { $("results").classList.add("hidden"); }

async function runSearch(q) {
  let results;
  try {
    results = await invoke("search_places", { query: q });
  } catch (e) {
    setStatus(String(e));
    return;
  }
  const box = $("results");
  box.innerHTML = "";
  if (!results.length) {
    box.innerHTML = `<div class="result-empty">No places found.</div>`;
  }
  for (const p of results) {
    const el = document.createElement("div");
    el.className = "result-item";
    el.innerHTML = `<span class="r-name"></span><span class="sub"></span>`;
    el.querySelector(".r-name").textContent = p.name;
    el.querySelector(".sub").textContent = placeSub(p);
    el.addEventListener("click", () => addPlace(p));
    box.appendChild(el);
  }
  box.classList.remove("hidden");
}

async function addPlace(p) {
  hideResults();
  $("search").value = "";
  if (!state.places.some((x) => x.id === p.id)) {
    state.places.push(p);
  }
  state.selectedId = p.id;
  renderPlaces();
  refreshSidebarTemps();
  await saveState();
  await loadForecast();
}

// ------------------------------------------------------------ controls

function syncUnitButtons() {
  $("unit-f").classList.toggle("active", state.unit === "F");
  $("unit-c").classList.toggle("active", state.unit === "C");
  $("fx-toggle").classList.toggle("off", !state.effects);
}

async function setUnit(u) {
  if (state.unit === u) return;
  state.unit = u;
  syncUnitButtons();
  await saveState();
  refreshSidebarTemps();
  loadForecast();
}

$("unit-f").addEventListener("click", () => setUnit("F"));
$("unit-c").addEventListener("click", () => setUnit("C"));
$("refresh").addEventListener("click", () => { refreshSidebarTemps(); loadForecast(); });
$("fx-toggle").addEventListener("click", async () => {
  state.effects = !state.effects;
  syncUnitButtons();
  await saveState();
  if (currentForecast) applyBackground(lastCode, lastIsDay);
  else fxSet(null);
});

// ------------------------------------------------------------ effects engine
// Canvas particles behind the content. Families and counts mirror the
// Windows version's Win2D renderer: Rain 120, Drizzle 50, Snow 100,
// Thunderstorm 180 + lightning, Fog 6 drifting bands. Clear, partly
// cloudy and overcast have no effect. The loop pauses when the window
// is hidden.

const fxCanvas = $("fx");
const fxCtx = fxCanvas.getContext("2d");
let fxFamily = null;
let fxDark = true;
let fxParts = [];
let fxRaf = 0;
let fxFlashTimeout = null;
let fogSprite = null;

function fxResize() {
  fxCanvas.width = window.innerWidth;
  fxCanvas.height = window.innerHeight;
}
window.addEventListener("resize", fxResize);
fxResize();

function makeFogSprite() {
  const c = document.createElement("canvas");
  c.width = 480; c.height = 160;
  const g = c.getContext("2d");
  const grad = g.createRadialGradient(240, 80, 10, 240, 80, 230);
  const col = fxDark ? "255,255,255" : "240,246,248";
  grad.addColorStop(0, `rgba(${col},0.20)`);
  grad.addColorStop(1, `rgba(${col},0)`);
  g.fillStyle = grad;
  g.save();
  g.translate(240, 80); g.scale(1, 160 / 480); g.translate(-240, -80);
  g.beginPath(); g.arc(240, 80, 230, 0, Math.PI * 2); g.fill();
  g.restore();
  return c;
}

function fxBuild(family) {
  fxParts = [];
  const W = fxCanvas.width, H = fxCanvas.height;
  const rnd = (a, b) => a + Math.random() * (b - a);
  if (family === "Rain" || family === "Drizzle" || family === "Thunderstorm") {
    const n = family === "Rain" ? 120 : family === "Drizzle" ? 50 : 180;
    for (let i = 0; i < n; i++)
      fxParts.push({ x: rnd(0, W), y: rnd(0, H), len: rnd(10, 22), spd: rnd(9, 16) * (family === "Drizzle" ? 0.55 : 1) });
  } else if (family === "Snow") {
    for (let i = 0; i < 100; i++)
      fxParts.push({ x: rnd(0, W), y: rnd(0, H), r: rnd(1, 3.2), spd: rnd(0.5, 1.6), ph: rnd(0, Math.PI * 2) });
  } else if (family === "Fog") {
    fogSprite = makeFogSprite();
    for (let i = 0; i < 6; i++)
      fxParts.push({ x: rnd(-200, W), y: (H / 6) * i + rnd(-20, 30), w: rnd(500, 850), spd: rnd(0.08, 0.3) });
  }
}

function fxSet(family, dark) {
  const EFFECT_FAMILIES = ["Rain", "Drizzle", "Snow", "Thunderstorm", "Fog"];
  fxDark = dark !== undefined ? dark : fxDark;
  fxFamily = family && EFFECT_FAMILIES.includes(family) ? family : null;
  cancelAnimationFrame(fxRaf);
  clearTimeout(fxFlashTimeout);
  $("flash").style.opacity = "0";
  fxCtx.clearRect(0, 0, fxCanvas.width, fxCanvas.height);
  if (!fxFamily) return;
  fxBuild(fxFamily);
  if (fxFamily === "Thunderstorm") scheduleFlash();
  if (!document.hidden) fxLoop();
}

function scheduleFlash() {
  fxFlashTimeout = setTimeout(() => {
    if (fxFamily !== "Thunderstorm") return;
    const fl = $("flash");
    fl.style.transition = "none";
    fl.style.opacity = "0.5";
    setTimeout(() => {
      fl.style.transition = "opacity 0.45s ease-out";
      fl.style.opacity = "0";
    }, 70);
    scheduleFlash();
  }, 3000 + Math.random() * 5500);
}

function fxLoop() {
  fxRaf = requestAnimationFrame(fxLoop);
  const W = fxCanvas.width, H = fxCanvas.height;
  const ctx = fxCtx;
  ctx.clearRect(0, 0, W, H);
  const t = performance.now();

  if (fxFamily === "Rain" || fxFamily === "Drizzle" || fxFamily === "Thunderstorm") {
    ctx.strokeStyle = fxDark ? "rgba(190,215,255,0.55)" : "rgba(50,75,110,0.45)";
    ctx.lineWidth = fxFamily === "Drizzle" ? 1 : 1.4;
    ctx.beginPath();
    for (const p of fxParts) {
      ctx.moveTo(p.x, p.y);
      ctx.lineTo(p.x - p.len * 0.12, p.y + p.len);
      p.y += p.spd;
      p.x -= p.spd * 0.12;
      if (p.y > H) { p.y = -20; p.x = Math.random() * (W + 100); }
    }
    ctx.stroke();
  } else if (fxFamily === "Snow") {
    ctx.fillStyle = fxDark ? "rgba(255,255,255,0.9)" : "rgba(255,255,255,0.95)";
    for (const p of fxParts) {
      const x = p.x + Math.sin(t / 1100 + p.ph) * 18;
      ctx.beginPath();
      ctx.arc(x, p.y, p.r, 0, Math.PI * 2);
      ctx.fill();
      p.y += p.spd;
      if (p.y > H + 4) { p.y = -4; p.x = Math.random() * W; }
    }
  } else if (fxFamily === "Fog") {
    for (const p of fxParts) {
      ctx.drawImage(fogSprite, p.x, p.y, p.w, p.w * (160 / 480));
      p.x += p.spd;
      if (p.x > W) p.x = -p.w;
    }
  }
}

document.addEventListener("visibilitychange", () => {
  if (!fxFamily) return;
  if (document.hidden) cancelAnimationFrame(fxRaf);
  else fxLoop();
});

// ------------------------------------------------------------ init

(async function init() {
  try {
    state = await invoke("load_state");
  } catch {
    state = { unit: "F", effects: true, places: [], selectedId: null };
  }
  syncUnitButtons();
  renderPlaces();
  refreshSidebarTemps();
  if (selectedPlace()) loadForecast();
  else showEmpty();
  setInterval(() => { if (selectedPlace()) loadForecast(); }, 15 * 60 * 1000);
})();
