// Weather — a GTK 4 / libadwaita weather app.
//
// Current conditions and a 7-day forecast for your saved places,
// from Open-Meteo. Layout mirrors the Tauri version: a places
// sidebar with search on the left; current conditions, a details
// card, an hourly strip and the daily forecast on the right; an
// animated, condition-driven backdrop (see fx.rs) behind it all.

mod data;
mod fx;
mod weather;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use gtk4::glib;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::{AdwApplicationWindowExt, AdwDialogExt};

use data::{AppState, Forecast, Place};
use weather::Family;

// ------------------------------------------------------------ async glue

/// Run blocking work (network fetches) on a worker thread and deliver
/// the result back on the main context.
fn run<T, F, D>(work: F, done: D)
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
    D: FnOnce(T) + 'static,
{
    let (tx, rx) = async_channel::bounded::<T>(1);
    std::thread::spawn(move || {
        let v = work();
        let _ = tx.send_blocking(v);
    });
    glib::MainContext::default().spawn_local(async move {
        if let Ok(v) = rx.recv().await {
            done(v);
        }
    });
}

// ------------------------------------------------------------ ui state

struct PlaceRowWidgets {
    id: i64,
    glyph: gtk4::Label,
    temp: gtk4::Label,
}

struct Ui {
    state: AppState,
    forecast: Option<Forecast>,
    force_fx: Option<Family>,
    search_results: Vec<Place>,
    last_query: String,

    search_entry: gtk4::SearchEntry,
    results_revealer: gtk4::Revealer,
    results_box: gtk4::ListBox,
    places_box: gtk4::ListBox,
    place_rows: Vec<PlaceRowWidgets>,

    name_label: gtk4::Label,
    sub_label: gtk4::Label,
    glyph_label: gtk4::Label,
    temp_label: gtk4::Label,
    desc_label: gtk4::Label,
    feels_label: gtk4::Label,
    details_box: gtk4::Box,
    hourly_box: gtk4::Box,
    hourly_chart: gtk4::DrawingArea,
    /// Temperatures behind `hourly_chart`, in the display unit,
    /// index-aligned with the hourly strip's columns.
    chart_temps: Rc<RefCell<Vec<f64>>>,
    daily_box: gtk4::Box,
    status_label: gtk4::Label,
    updated_label: gtk4::Label,
    /// When each place's forecast was last fetched successfully.
    /// In-memory only — the state file keeps its existing schema.
    fetched_at: HashMap<i64, Instant>,
    /// Last-known sidebar (glyph, temp) text per place id. Rebuilt rows
    /// are pre-filled from this so a click doesn't blank the temps until
    /// the next refresh lands. In-memory only, like `fetched_at`.
    sidebar_cache: HashMap<i64, (String, String)>,

    fx: fx::FxWidget,
}

type Shared = Rc<RefCell<Ui>>;

impl Ui {
    fn fahrenheit(&self) -> bool {
        self.state.unit == "F"
    }
    fn selected_place(&self) -> Option<Place> {
        self.state
            .places
            .iter()
            .find(|p| Some(p.id) == self.state.selected_id)
            .cloned()
    }
    fn set_status(&self, msg: &str) {
        self.status_label.set_text(msg);
    }
    fn save(&self) {
        if let Err(e) = data::save_state(&self.state) {
            self.set_status(&e);
        }
    }
}

fn clear_box(b: &gtk4::Box) {
    while let Some(child) = b.first_child() {
        b.remove(&child);
    }
}

fn clear_list(b: &gtk4::ListBox) {
    while let Some(child) = b.first_child() {
        b.remove(&child);
    }
}

/// True when `widget` is `ancestor` or one of its descendants.
fn is_within(widget: &gtk4::Widget, ancestor: &gtk4::Widget) -> bool {
    let mut cur = Some(widget.clone());
    while let Some(w) = cur {
        if w == *ancestor {
            return true;
        }
        cur = w.parent();
    }
    false
}

// ------------------------------------------------------------ effects

/// Point the backdrop at the current condition family (or the forced
/// family from the WEATHER_FORCE_FX test hook).
fn apply_fx(ui: &Ui) {
    if let Some(fam) = ui.force_fx {
        ui.fx.set_weather(fam, true, true);
        return;
    }
    if let Some(f) = &ui.forecast {
        let fam = weather::family_of(f.current.weather_code);
        ui.fx
            .set_weather(fam, f.current.is_day, ui.state.effects);
    }
}

// ------------------------------------------------------------ places

fn render_places(shared: &Shared) {
    let mut ui = shared.borrow_mut();
    clear_list(&ui.places_box);
    ui.place_rows.clear();
    let places = ui.state.places.clone();
    let selected_id = ui.state.selected_id;
    for p in &places {
        let row_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        row_box.set_margin_start(10);
        row_box.set_margin_end(6);
        row_box.set_margin_top(6);
        row_box.set_margin_bottom(6);

        let info = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        info.set_hexpand(true);
        let name = gtk4::Label::new(Some(&p.name));
        name.set_xalign(0.0);
        name.add_css_class("heading");
        let sub = gtk4::Label::new(Some(&weather::place_sub(p)));
        sub.set_xalign(0.0);
        sub.add_css_class("dim-label");
        sub.add_css_class("caption");
        info.append(&name);
        info.append(&sub);
        row_box.append(&info);

        let glyph = gtk4::Label::new(None);
        glyph.add_css_class("glyph-small");
        row_box.append(&glyph);

        let temp = gtk4::Label::new(None);
        temp.add_css_class("heading");
        row_box.append(&temp);

        if let Some((g, t)) = ui.sidebar_cache.get(&p.id) {
            glyph.set_text(g);
            temp.set_text(t);
        }

        let remove = gtk4::Button::with_label("✕");
        remove.add_css_class("flat");
        remove.add_css_class("circular");
        remove.set_tooltip_text(Some("Remove place"));
        remove.set_valign(gtk4::Align::Center);
        {
            let shared = shared.clone();
            let id = p.id;
            remove.connect_clicked(move |_| remove_place(&shared, id));
        }
        row_box.append(&remove);

        let row = gtk4::ListBoxRow::new();
        row.set_child(Some(&row_box));
        ui.places_box.append(&row);
        if Some(p.id) == selected_id {
            ui.places_box.select_row(Some(&row));
        }
        ui.place_rows.push(PlaceRowWidgets {
            id: p.id,
            glyph,
            temp,
        });
    }
}

fn refresh_sidebar_temps(shared: &Shared) {
    let (places, fahrenheit) = {
        let ui = shared.borrow();
        (ui.state.places.clone(), ui.fahrenheit())
    };
    if places.is_empty() {
        return;
    }
    let shared2 = shared.clone();
    run(
        move || {
            places
                .iter()
                .map(|p| (p.id, data::get_current(p, fahrenheit)))
                .collect::<Vec<_>>()
        },
        move |results| {
            let mut ui = shared2.borrow_mut();
            for (id, res) in results {
                if let Ok(c) = res {
                    let temp_text = weather::deg(c.temperature);
                    let glyph_text = weather::wmo_glyph(c.weather_code, c.is_day);
                    if let Some(row) = ui.place_rows.iter().find(|r| r.id == id) {
                        row.temp.set_text(&temp_text);
                        row.glyph.set_text(glyph_text);
                    }
                    ui.sidebar_cache
                        .insert(id, (glyph_text.to_string(), temp_text));
                }
            }
        },
    );
}

fn select_place(shared: &Shared, id: i64) {
    {
        let mut ui = shared.borrow_mut();
        ui.state.selected_id = Some(id);
        ui.save();
    }
    render_places(shared);
    load_forecast(shared);
}

fn remove_place(shared: &Shared, id: i64) {
    let had_selection;
    {
        let mut ui = shared.borrow_mut();
        ui.state.places.retain(|p| p.id != id);
        ui.sidebar_cache.remove(&id);
        if ui.state.selected_id == Some(id) {
            ui.state.selected_id = ui.state.places.first().map(|p| p.id);
        }
        had_selection = ui.state.selected_id.is_some();
        ui.save();
    }
    render_places(shared);
    refresh_sidebar_temps(shared);
    if had_selection {
        load_forecast(shared);
    } else {
        let mut ui = shared.borrow_mut();
        show_empty(&mut ui);
    }
}

fn add_place(shared: &Shared, place: Place) {
    {
        let mut ui = shared.borrow_mut();
        if !ui.state.places.iter().any(|x| x.id == place.id) {
            ui.state.places.push(place.clone());
        }
        ui.state.selected_id = Some(place.id);
        ui.save();
    }
    render_places(shared);
    refresh_sidebar_temps(shared);
    load_forecast(shared);
}

// ------------------------------------------------------------ forecast

// Hourly strip geometry: each hour is a fixed-width column with a
// gap between columns. The temperature chart above the strip uses
// the same pitch so its points stay centred over their hours.
const HOUR_COL_W: f64 = 58.0;
const HOUR_COL_GAP: f64 = 6.0;

/// "Updated just now" / "Updated N minute(s) ago" / … for a fetch
/// that happened at `fetched`.
fn updated_stamp_text(fetched: Instant) -> String {
    let secs = fetched.elapsed().as_secs();
    if secs < 60 {
        "Updated just now".to_string()
    } else if secs < 3600 {
        let m = secs / 60;
        format!("Updated {m} minute{} ago", if m == 1 { "" } else { "s" })
    } else if secs < 86_400 {
        let h = secs / 3600;
        format!("Updated {h} hour{} ago", if h == 1 { "" } else { "s" })
    } else {
        let d = secs / 86_400;
        format!("Updated {d} day{} ago", if d == 1 { "" } else { "s" })
    }
}

/// Point the "Updated … ago" label at the selected place's last
/// successful fetch (blank when it has not been fetched yet).
fn update_stamp(ui: &Ui) {
    let text = ui
        .state
        .selected_id
        .and_then(|id| ui.fetched_at.get(&id))
        .map(|t| updated_stamp_text(*t))
        .unwrap_or_default();
    ui.updated_label.set_text(&text);
}

/// Paint the hourly temperature curve. Point `i` is drawn over the
/// centre of hourly-strip column `i`, so curve and strip stay aligned
/// as they scroll together. The line uses the theme's accent colour;
/// the series' min and max points are dotted and labelled.
///
/// The foreground colour comes from the widget itself
/// (`Widget::color`, the current API). The accent still goes
/// through the widget's style context: `lookup_color` resolves the
/// active theme's named `@accent_bg_color`, and there is still no
/// non-deprecated API for resolving a named theme colour from code
/// — libadwaita's StyleManager accent API reports the accent
/// *preference*, which under a custom theme is not necessarily the
/// colour the theme actually paints with. So the deprecation
/// warning is allowed for that one lookup rather than hard-coding
/// a colour that would ignore the user's theme.
#[allow(deprecated)]
fn draw_temp_chart(
    area: &gtk4::DrawingArea,
    cr: &gtk4::cairo::Context,
    width: i32,
    height: i32,
    temps: &[f64],
) {
    let n = temps.len();
    if n < 2 || width <= 0 || height <= 0 {
        return;
    }
    let w = width as f64;
    let h = height as f64;

    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut i_lo, mut i_hi) = (0usize, 0usize);
    for (i, t) in temps.iter().enumerate() {
        if *t < lo {
            lo = *t;
            i_lo = i;
        }
        if *t > hi {
            hi = *t;
            i_hi = i;
        }
    }
    // Vertical headroom so the curve and its labels stay off the edges.
    let pad = 18.0;
    let span = (hi - lo).max(1.0);
    let top = hi + span * 0.12;
    let bottom = lo - span * 0.12;
    let x = |i: usize| i as f64 * (HOUR_COL_W + HOUR_COL_GAP) + HOUR_COL_W / 2.0;
    let y = |t: f64| pad + (top - t) / (top - bottom) * (h - 2.0 * pad);

    let style = area.style_context();
    let accent = style
        .lookup_color("accent_bg_color")
        .unwrap_or_else(|| gtk4::gdk::RGBA::new(0.2, 0.45, 0.85, 1.0));
    let (ar, ag, ab) = (
        accent.red() as f64,
        accent.green() as f64,
        accent.blue() as f64,
    );
    let fg = area.color();

    // Trace the smoothed curve (Catmull-Rom splines as cubic Béziers).
    let trace = |cr: &gtk4::cairo::Context| {
        let pt = |j: isize| {
            let j = j.clamp(0, n as isize - 1) as usize;
            (x(j), y(temps[j]))
        };
        cr.move_to(x(0), y(temps[0]));
        for i in 0..n - 1 {
            let (x0, y0) = pt(i as isize - 1);
            let (x1, y1) = pt(i as isize);
            let (x2, y2) = pt(i as isize + 1);
            let (x3, y3) = pt(i as isize + 2);
            cr.curve_to(
                x1 + (x2 - x0) / 6.0,
                y1 + (y2 - y0) / 6.0,
                x2 - (x3 - x1) / 6.0,
                y2 - (y3 - y1) / 6.0,
                x2,
                y2,
            );
        }
    };

    // Soft fill under the curve.
    trace(cr);
    cr.line_to(x(n - 1), h);
    cr.line_to(x(0), h);
    cr.close_path();
    cr.set_source_rgba(ar, ag, ab, 0.15);
    let _ = cr.fill();

    // The curve itself.
    trace(cr);
    cr.set_source_rgba(ar, ag, ab, 0.9);
    cr.set_line_width(2.0);
    cr.set_line_cap(gtk4::cairo::LineCap::Round);
    cr.set_line_join(gtk4::cairo::LineJoin::Round);
    let _ = cr.stroke();

    // Min/max markers with value labels (max above its point, min below).
    cr.select_font_face(
        "Sans",
        gtk4::cairo::FontSlant::Normal,
        gtk4::cairo::FontWeight::Normal,
    );
    cr.set_font_size(11.0);
    for (idx, val, above) in [(i_hi, hi, true), (i_lo, lo, false)] {
        let (px, py) = (x(idx), y(val));
        cr.arc(px, py, 3.5, 0.0, std::f64::consts::TAU);
        cr.set_source_rgba(ar, ag, ab, 1.0);
        let _ = cr.fill();
        let text = weather::deg(val);
        if let Ok(ext) = cr.text_extents(&text) {
            let tx = (px - ext.width() / 2.0).clamp(0.0, (w - ext.width()).max(0.0));
            let ty = if above { py - 9.0 } else { py + 16.0 };
            cr.move_to(tx - ext.x_bearing(), ty);
            cr.set_source_rgba(
                fg.red() as f64,
                fg.green() as f64,
                fg.blue() as f64,
                fg.alpha() as f64,
            );
            let _ = cr.show_text(&text);
        }
    }
}

fn load_forecast(shared: &Shared) {
    let place = {
        let ui = shared.borrow();
        ui.selected_place()
    };
    let Some(place) = place else {
        let mut ui = shared.borrow_mut();
        show_empty(&mut ui);
        return;
    };
    let fahrenheit = shared.borrow().fahrenheit();
    shared.borrow().set_status("Loading…");
    let shared2 = shared.clone();
    let place_id = place.id;
    run(
        move || data::get_forecast(&place, fahrenheit),
        move |result| {
            let mut ui = shared2.borrow_mut();
            // Ignore the result if the user has moved on to another place.
            if ui.state.selected_id != Some(place_id) {
                return;
            }
            match result {
                Ok(f) => {
                    let place = ui.selected_place();
                    if let Some(place) = place {
                        render_forecast(&mut ui, &place, f);
                    }
                }
                Err(e) => ui.set_status(&e),
            }
        },
    );
}

fn detail_block(label: &str, value: &str) -> gtk4::Box {
    let b = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    b.set_hexpand(true);
    let l = gtk4::Label::new(Some(label));
    l.set_xalign(0.0);
    l.add_css_class("caption");
    l.add_css_class("dim-label");
    let v = gtk4::Label::new(Some(value));
    v.set_xalign(0.0);
    v.add_css_class("heading");
    b.append(&l);
    b.append(&v);
    b
}

fn render_forecast(ui: &mut Ui, place: &Place, f: Forecast) {
    let c = &f.current;
    ui.name_label.set_text(&place.name);
    ui.sub_label.set_text(&weather::place_sub(place));
    ui.glyph_label
        .set_text(weather::wmo_glyph(c.weather_code, c.is_day));
    ui.temp_label.set_text(&weather::deg(c.temperature));
    ui.desc_label.set_text(weather::wmo_desc(c.weather_code));
    ui.feels_label
        .set_text(&format!("Feels like {}", weather::deg(c.apparent_temperature)));

    let fahrenheit = ui.fahrenheit();
    let wind_unit = if fahrenheit { "mph" } else { "km/h" };
    let precip_unit = if fahrenheit { "in" } else { "mm" };
    let precip = if fahrenheit {
        format!("{:.2}", c.precipitation)
    } else {
        format!("{:.1}", c.precipitation)
    };
    clear_box(&ui.details_box);
    for (label, value) in [
        ("Humidity", format!("{}%", c.humidity)),
        (
            "Wind",
            format!(
                "{} {} {}",
                c.wind_speed.round() as i64,
                wind_unit,
                weather::compass(c.wind_direction)
            ),
        ),
        ("Pressure", format!("{} hPa", c.pressure.round() as i64)),
        ("Precipitation", format!("{precip} {precip_unit}")),
    ] {
        ui.details_box.append(&detail_block(label, &value));
    }

    clear_box(&ui.hourly_box);
    for (i, h) in f.hourly.iter().enumerate() {
        let col = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
        col.set_size_request(HOUR_COL_W as i32, -1);
        let t = gtk4::Label::new(Some(&weather::hour_label(&h.time, i == 0)));
        t.add_css_class("caption");
        let g = gtk4::Label::new(Some(weather::wmo_glyph(h.weather_code, h.is_day)));
        g.add_css_class("glyph-med");
        let v = gtk4::Label::new(Some(&weather::deg(h.temperature)));
        v.add_css_class("heading");
        col.append(&t);
        col.append(&g);
        col.append(&v);
        ui.hourly_box.append(&col);
    }

    // Feed the chart the same points the strip shows, and size it to
    // the strip's exact width so the two stay aligned while scrolling.
    let temps: Vec<f64> = f.hourly.iter().map(|h| h.temperature).collect();
    let chart_w = (temps.len() as f64 * (HOUR_COL_W + HOUR_COL_GAP) - HOUR_COL_GAP).max(0.0);
    ui.hourly_chart.set_content_width(chart_w as i32);
    *ui.chart_temps.borrow_mut() = temps;
    ui.hourly_chart.queue_draw();

    clear_box(&ui.daily_box);
    if !f.daily.is_empty() {
        let week_min = f
            .daily
            .iter()
            .map(|d| d.temp_min)
            .fold(f64::INFINITY, f64::min);
        let week_max = f
            .daily
            .iter()
            .map(|d| d.temp_max)
            .fold(f64::NEG_INFINITY, f64::max);
        for (i, d) in f.daily.iter().enumerate() {
            let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
            row.set_margin_top(4);
            row.set_margin_bottom(4);
            let name = gtk4::Label::new(Some(&weather::weekday_label(&d.date, i == 0)));
            name.set_xalign(0.0);
            name.set_width_chars(10);
            let g = gtk4::Label::new(Some(weather::wmo_glyph(d.weather_code, true)));
            g.add_css_class("glyph-small");
            let pop = gtk4::Label::new(Some(
                &d.precipitation_probability_max
                    .map(|p| format!("💧 {p}%"))
                    .unwrap_or_default(),
            ));
            pop.set_width_chars(7);
            pop.set_xalign(1.0);
            pop.add_css_class("dim-label");
            pop.add_css_class("caption");
            let bar = fx::RangeBar::new(d.temp_min, d.temp_max, week_min, week_max);
            bar.set_valign(gtk4::Align::Center);
            let temps = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
            let lo = gtk4::Label::new(Some(&weather::deg(d.temp_min)));
            lo.add_css_class("dim-label");
            let sep = gtk4::Label::new(Some(" / "));
            let hi = gtk4::Label::new(Some(&weather::deg(d.temp_max)));
            temps.append(&lo);
            temps.append(&sep);
            temps.append(&hi);
            row.append(&name);
            row.append(&g);
            row.append(&pop);
            row.append(&bar);
            row.append(&temps);

            // Under the day's summary row, its four parts (Night,
            // Morning, Afternoon, Evening), each with the condition
            // glyph and mean temperature for that part of the day.
            let day_box = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
            day_box.append(&row);
            let parts = data::day_parts_for(&d.date, &f.hourly_full);
            if !parts.is_empty() {
                let prow = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
                prow.set_margin_start(2);
                prow.set_margin_bottom(4);
                for part in parts {
                    let cell = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
                    cell.set_hexpand(true);
                    let l = gtk4::Label::new(Some(part.label));
                    l.add_css_class("caption");
                    l.add_css_class("dim-label");
                    let g = gtk4::Label::new(Some(weather::wmo_glyph(
                        part.weather_code,
                        part.is_day,
                    )));
                    g.add_css_class("glyph-small");
                    let v = gtk4::Label::new(Some(&weather::deg(part.temperature)));
                    cell.append(&l);
                    cell.append(&g);
                    cell.append(&v);
                    prow.append(&cell);
                }
                day_box.append(&prow);
            }
            ui.daily_box.append(&day_box);
        }
    }

    let t = f.current.time.get(11..16).unwrap_or("").to_string();
    let tz = f.timezone.replace('_', " ");
    ui.set_status(&format!("Updated {t} local time · {tz}"));
    ui.fetched_at.insert(place.id, Instant::now());
    update_stamp(ui);
    ui.forecast = Some(f);
    apply_fx(ui);
}

fn show_empty(ui: &mut Ui) {
    ui.name_label.set_text("No place selected");
    ui.sub_label.set_text("");
    ui.glyph_label.set_text("");
    ui.temp_label.set_text("––°");
    ui.desc_label.set_text("Search for a place to get started.");
    ui.feels_label.set_text("");
    clear_box(&ui.details_box);
    clear_box(&ui.hourly_box);
    clear_box(&ui.daily_box);
    ui.chart_temps.borrow_mut().clear();
    ui.hourly_chart.set_content_width(0);
    ui.hourly_chart.queue_draw();
    update_stamp(ui);
    ui.forecast = None;
    apply_fx(ui);
}

// ------------------------------------------------------------ search

fn run_search(shared: &Shared, query: String) {
    shared.borrow_mut().last_query = query.clone();
    let shared2 = shared.clone();
    let work_query = query.clone();
    run(
        move || data::search_places(&work_query),
        move |result| {
            let mut ui = shared2.borrow_mut();
            if ui.last_query != query {
                return; // a newer query has superseded this one
            }
            match result {
                Ok(places) => {
                    clear_list(&ui.results_box);
                    if places.is_empty() {
                        let row = gtk4::ListBoxRow::new();
                        row.set_activatable(false);
                        row.set_focusable(false);
                        let l = gtk4::Label::new(Some("No places found."));
                        l.set_margin_top(8);
                        l.set_margin_bottom(8);
                        row.set_child(Some(&l));
                        ui.results_box.append(&row);
                    }
                    for p in &places {
                        let b = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                        b.set_margin_start(8);
                        b.set_margin_end(8);
                        b.set_margin_top(6);
                        b.set_margin_bottom(6);
                        let name = gtk4::Label::new(Some(&p.name));
                        name.add_css_class("heading");
                        // Ellipsize so a long place name cannot widen
                        // the dropdown past the sidebar.
                        name.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                        let sub = gtk4::Label::new(Some(&weather::place_sub(p)));
                        sub.add_css_class("dim-label");
                        sub.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                        b.append(&name);
                        b.append(&sub);
                        let row = gtk4::ListBoxRow::new();
                        row.set_focusable(false);
                        row.set_child(Some(&b));
                        ui.results_box.append(&row);
                    }
                    ui.search_results = places;
                    ui.results_revealer.set_reveal_child(true);
                }
                Err(e) => ui.set_status(&e),
            }
        },
    );
}

// ------------------------------------------------------------ ui build

fn build_ui(app: &adw::Application) {
    let css = gtk4::CssProvider::new();
    css.load_from_string(
        "\
.sidebar { background-color: alpha(@window_bg_color, 0.45); }
.card { background-color: alpha(@window_bg_color, 0.55); border-radius: 12px; padding: 14px; }
.glyph-big { font-family: \"Noto Sans Symbols 2\", \"DejaVu Sans\", sans-serif; font-size: 84px; }
.glyph-med { font-family: \"Noto Sans Symbols 2\", \"DejaVu Sans\", sans-serif; font-size: 22px; }
.glyph-small { font-family: \"Noto Sans Symbols 2\", \"DejaVu Sans\", sans-serif; font-size: 16px; }
.temp-big { font-size: 46px; font-weight: 300; }
.results-panel { background-color: @popover_bg_color; border: 1px solid alpha(@window_fg_color, 0.16); border-radius: 10px; box-shadow: 0 6px 18px alpha(black, 0.28); }
.results-list { background-color: transparent; }
",
    );
    if let Some(display) = gtk4::gdk::Display::default() {
        gtk4::style_context_add_provider_for_display(
            &display,
            &css,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }

    // ---- sidebar
    let search_entry = gtk4::SearchEntry::new();
    search_entry.set_placeholder_text(Some("Search for a place…"));
    search_entry.set_property("search-delay", 350u32);
    search_entry.set_margin_start(12);
    search_entry.set_margin_end(12);
    search_entry.set_margin_top(12);

    let results_box = gtk4::ListBox::new();
    results_box.set_selection_mode(gtk4::SelectionMode::None);
    results_box.add_css_class("results-list");
    // The results are an in-window dropdown, display-and-mouse only:
    // nothing inside it may take keyboard focus away from the entry.
    // There is deliberately no popup widget here — a separate popup
    // surface takes a compositor-level grab on Wayland and blocks
    // typing even when its contents are not focusable.
    results_box.set_focusable(false);
    let results_scroll = gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .vscrollbar_policy(gtk4::PolicyType::Automatic)
        .max_content_height(320)
        .propagate_natural_height(true)
        .child(&results_box)
        .build();
    results_scroll.set_focusable(false);
    let results_revealer = gtk4::Revealer::builder()
        .transition_type(gtk4::RevealerTransitionType::SlideDown)
        .transition_duration(200)
        .reveal_child(false)
        .child(&results_scroll)
        .build();
    // A revealer in an overlay can leave its (empty) panel drawn while
    // unrevealed; park it invisible and let the reveal state drive the
    // widget visibility instead — hidden means not drawn, not
    // allocated, not clickable.
    results_revealer.set_visible(false);
    results_revealer.connect_notify_local(Some("reveal-child"), |r, _| {
        if r.reveals_child() {
            r.set_visible(true);
        }
    });
    results_revealer.connect_notify_local(Some("child-revealed"), |r, _| {
        if !r.reveals_child() && !r.is_child_revealed() {
            r.set_visible(false);
        }
    });
    results_revealer.add_css_class("results-panel");
    results_revealer.set_halign(gtk4::Align::Fill);
    results_revealer.set_valign(gtk4::Align::Start);
    results_revealer.set_margin_start(12);
    results_revealer.set_margin_end(12);
    // Clear the search entry above: its top margin (12) + its height
    // + a small gap.
    results_revealer.set_margin_top(56);

    let places_box = gtk4::ListBox::new();
    places_box.set_selection_mode(gtk4::SelectionMode::Single);
    let places_scroll = gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .vscrollbar_policy(gtk4::PolicyType::Automatic)
        .vexpand(true)
        .child(&places_box)
        .build();

    let side_foot = gtk4::Label::new(Some("Data from Open-Meteo"));
    side_foot.add_css_class("dim-label");
    side_foot.add_css_class("caption");
    side_foot.set_margin_start(12);
    side_foot.set_margin_bottom(12);

    let sidebar = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    sidebar.add_css_class("sidebar");
    sidebar.set_size_request(300, -1);
    sidebar.append(&search_entry);
    sidebar.append(&places_scroll);
    sidebar.append(&side_foot);

    // The results dropdown floats over the sidebar in its own overlay,
    // anchored under the search entry.
    let sidebar_overlay = gtk4::Overlay::new();
    sidebar_overlay.set_child(Some(&sidebar));
    sidebar_overlay.add_overlay(&results_revealer);

    // ---- main column
    let name_label = gtk4::Label::new(Some("Weather"));
    name_label.set_xalign(0.0);
    name_label.add_css_class("title-1");
    let sub_label = gtk4::Label::new(None);
    sub_label.set_xalign(0.0);
    sub_label.add_css_class("dim-label");
    let place_head = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    place_head.set_hexpand(true);
    place_head.append(&name_label);
    place_head.append(&sub_label);

    let fx_toggle = gtk4::ToggleButton::with_label("Effects");
    fx_toggle.set_tooltip_text(Some("Toggle animated weather effects"));
    let unit_f = gtk4::ToggleButton::with_label("°F");
    let unit_c = gtk4::ToggleButton::with_label("°C");
    unit_c.set_group(Some(&unit_f));
    let unit_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    unit_box.add_css_class("linked");
    unit_box.append(&unit_f);
    unit_box.append(&unit_c);
    let refresh = gtk4::Button::builder()
        .icon_name("view-refresh-symbolic")
        .tooltip_text("Refresh forecast")
        .build();
    let controls = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    controls.set_valign(gtk4::Align::Start);
    controls.append(&fx_toggle);
    controls.append(&unit_box);
    controls.append(&refresh);

    let topbar = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
    topbar.set_margin_start(18);
    topbar.set_margin_end(18);
    topbar.set_margin_top(14);
    topbar.append(&place_head);
    topbar.append(&controls);

    // current conditions
    let glyph_label = gtk4::Label::new(None);
    glyph_label.add_css_class("glyph-big");
    let temp_label = gtk4::Label::new(Some("––°"));
    temp_label.add_css_class("temp-big");
    temp_label.set_xalign(0.0);
    let desc_label = gtk4::Label::new(None);
    desc_label.add_css_class("title-3");
    desc_label.set_xalign(0.0);
    let feels_label = gtk4::Label::new(None);
    feels_label.add_css_class("dim-label");
    feels_label.set_xalign(0.0);
    let updated_label = gtk4::Label::new(None);
    updated_label.add_css_class("dim-label");
    updated_label.add_css_class("caption");
    updated_label.set_xalign(0.0);
    let cur_text = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    cur_text.append(&temp_label);
    cur_text.append(&desc_label);
    cur_text.append(&feels_label);
    cur_text.append(&updated_label);
    let current_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 18);
    current_box.append(&glyph_label);
    current_box.append(&cur_text);

    let details_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
    details_box.set_homogeneous(true);
    details_box.add_css_class("card");

    let hourly_title = gtk4::Label::new(Some("Hourly"));
    hourly_title.set_xalign(0.0);
    hourly_title.add_css_class("heading");
    let hourly_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    // The temperature chart rides in the same scrolled content as the
    // hourly strip, directly above it, so the two scroll together and
    // the curve stays aligned with the hours underneath.
    let chart_temps: Rc<RefCell<Vec<f64>>> = Rc::new(RefCell::new(Vec::new()));
    let hourly_chart = gtk4::DrawingArea::new();
    hourly_chart.set_content_height(96);
    hourly_chart.set_hexpand(true);
    {
        let temps = chart_temps.clone();
        hourly_chart.set_draw_func(move |area, cr, w, h| {
            draw_temp_chart(area, cr, w, h, &temps.borrow());
        });
    }
    let hourly_content = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    hourly_content.append(&hourly_chart);
    hourly_content.append(&hourly_box);
    let hourly_scroll = gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Automatic)
        .vscrollbar_policy(gtk4::PolicyType::Never)
        .child(&hourly_content)
        .build();

    let daily_title = gtk4::Label::new(Some("7-Day Forecast"));
    daily_title.set_xalign(0.0);
    daily_title.add_css_class("heading");
    let daily_box = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    daily_box.add_css_class("card");

    let status_label = gtk4::Label::new(None);
    status_label.set_xalign(0.0);
    status_label.add_css_class("dim-label");
    status_label.add_css_class("caption");

    let content = gtk4::Box::new(gtk4::Orientation::Vertical, 14);
    content.set_margin_start(18);
    content.set_margin_end(18);
    content.set_margin_top(10);
    content.set_margin_bottom(14);
    content.append(&current_box);
    content.append(&details_box);
    content.append(&hourly_title);
    content.append(&hourly_scroll);
    content.append(&daily_title);
    content.append(&daily_box);
    content.append(&status_label);

    let main_scroll = gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .vscrollbar_policy(gtk4::PolicyType::Automatic)
        .vexpand(true)
        .child(&content)
        .build();

    let main_box = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    main_box.set_hexpand(true);
    main_box.append(&topbar);
    main_box.append(&main_scroll);

    let root = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    root.append(&sidebar_overlay);
    root.append(&main_box);

    let fx_widget = fx::FxWidget::new();
    let overlay = gtk4::Overlay::new();
    overlay.set_child(Some(&fx_widget));
    overlay.add_overlay(&root);

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Weather")
        .default_width(1100)
        .default_height(720)
        .build();

    // ---- header bar: "..." menu with About, like the Ada Task Manager.
    // AdwApplicationWindow does not support gtk_window_set_titlebar, so
    // the header bar rides in an AdwToolbarView above the content.
    let about_action = gtk4::gio::SimpleAction::new("about", None);
    {
        let win = window.clone();
        about_action.connect_activate(move |_, _| {
            let dialog = adw::AboutDialog::builder()
                .application_name("Weather")
                .application_icon("weather-gtk")
                .developer_name("Andrew Kordula")
                .copyright("Copyright (C) 2026 Andrew Kordula")
                .license_type(gtk4::License::Gpl30)
                .version(env!("CARGO_PKG_VERSION"))
                .comments("Current conditions and forecasts, from Open-Meteo")
                .build();
            dialog.present(Some(&win));
        });
    }
    app.add_action(&about_action);

    let menu = gtk4::gio::Menu::new();
    menu.append(Some("About Weather"), Some("app.about"));
    let menu_button = gtk4::MenuButton::builder()
        .icon_name("view-more-horizontal-symbolic")
        .menu_model(&menu)
        .build();
    let header_bar = adw::HeaderBar::new();
    header_bar.pack_end(&menu_button);
    let toolbar_view = adw::ToolbarView::new();
    toolbar_view.add_top_bar(&header_bar);
    toolbar_view.set_content(Some(&overlay));
    window.set_content(Some(&toolbar_view));

    // ---- state + wiring
    let state = data::load_state();
    let force_fx = std::env::var("WEATHER_FORCE_FX")
        .ok()
        .and_then(|s| Family::from_hook(s.trim()));
    fx_toggle.set_active(state.effects);
    if state.unit == "F" {
        unit_f.set_active(true);
    } else {
        unit_c.set_active(true);
    }
    fx_widget.set_dark(adw::StyleManager::default().is_dark());

    let shared: Shared = Rc::new(RefCell::new(Ui {
        state,
        forecast: None,
        force_fx,
        search_results: Vec::new(),
        last_query: String::new(),
        search_entry: search_entry.clone(),
        results_revealer,
        results_box,
        places_box,
        place_rows: Vec::new(),
        name_label,
        sub_label,
        glyph_label,
        temp_label,
        desc_label,
        feels_label,
        details_box,
        hourly_box,
        hourly_chart,
        chart_temps,
        daily_box,
        status_label,
        updated_label,
        fetched_at: HashMap::new(),
        sidebar_cache: HashMap::new(),
        fx: fx_widget,
    }));

    {
        let shared2 = shared.clone();
        shared.borrow().places_box.connect_row_activated(move |_, row| {
            let idx = row.index();
            let id = {
                let ui = shared2.borrow();
                ui.state.places.get(idx as usize).map(|p| p.id)
            };
            if let Some(id) = id {
                select_place(&shared2, id);
            }
        });
    }
    {
        let shared2 = shared.clone();
        shared
            .borrow()
            .results_box
            .connect_row_activated(move |_, row| {
                let idx = row.index();
                let place = {
                    let ui = shared2.borrow();
                    ui.search_results.get(idx as usize).cloned()
                };
                if let Some(place) = place {
                    let ui = shared2.borrow();
                    ui.results_revealer.set_reveal_child(false);
                    ui.search_entry.set_text("");
                    drop(ui);
                    add_place(&shared2, place);
                }
            });
    }
    {
        let shared2 = shared.clone();
        search_entry.connect_search_changed(move |e| {
            let q = e.text().to_string();
            if q.trim().len() < 2 {
                shared2.borrow().results_revealer.set_reveal_child(false);
                return;
            }
            run_search(&shared2, q);
        });
        let shared3 = shared.clone();
        search_entry.connect_stop_search(move |e| {
            e.set_text("");
            shared3.borrow().results_revealer.set_reveal_child(false);
        });
    }
    {
        // Outside-click dismissal for the results dropdown (the one
        // popover behavior worth keeping): a capture-phase observer on
        // the window hides the panel when a click lands outside both
        // the search entry and the panel itself. The gesture is never
        // claimed, so every click also reaches its real target.
        let shared2 = shared.clone();
        let win = window.clone();
        let outside_click = gtk4::GestureClick::new();
        outside_click.set_propagation_phase(gtk4::PropagationPhase::Capture);
        outside_click.connect_pressed(move |_, _, x, y| {
            let ui = shared2.borrow();
            if !ui.results_revealer.reveals_child() {
                return;
            }
            let inside = win
                .pick(x, y, gtk4::PickFlags::DEFAULT)
                .map(|target| {
                    is_within(&target, ui.search_entry.upcast_ref())
                        || is_within(&target, ui.results_revealer.upcast_ref())
                })
                .unwrap_or(false);
            if !inside {
                ui.results_revealer.set_reveal_child(false);
            }
        });
        window.add_controller(outside_click);
    }
    {
        let shared2 = shared.clone();
        unit_f.connect_toggled(move |b| {
            if b.is_active() {
                set_unit(&shared2, "F");
            }
        });
        let shared3 = shared.clone();
        unit_c.connect_toggled(move |b| {
            if b.is_active() {
                set_unit(&shared3, "C");
            }
        });
    }
    {
        let shared2 = shared.clone();
        fx_toggle.connect_toggled(move |b| {
            let active = b.is_active();
            let mut ui = shared2.borrow_mut();
            ui.state.effects = active;
            ui.save();
            apply_fx(&ui);
        });
    }
    {
        let shared2 = shared.clone();
        refresh.connect_clicked(move |_| {
            refresh_sidebar_temps(&shared2);
            load_forecast(&shared2);
        });
    }
    {
        let shared2 = shared.clone();
        adw::StyleManager::default().connect_notify_local(
            Some("dark"),
            move |sm: &adw::StyleManager, _| {
                shared2.borrow().fx.set_dark(sm.is_dark());
            },
        );
    }
    {
        // Refresh the forecast every 15 minutes, like the Tauri version.
        let shared2 = shared.clone();
        glib::timeout_add_seconds_local(15 * 60, move || {
            if shared2.borrow().state.selected_id.is_some() {
                refresh_sidebar_temps(&shared2);
                load_forecast(&shared2);
            }
            glib::ControlFlow::Continue
        });
    }
    {
        // Keep the "Updated … ago" stamp honest between refreshes.
        let shared2 = shared.clone();
        glib::timeout_add_seconds_local(60, move || {
            update_stamp(&shared2.borrow());
            glib::ControlFlow::Continue
        });
    }

    window.present();

    render_places(&shared);
    refresh_sidebar_temps(&shared);
    if shared.borrow().state.selected_id.is_some() {
        load_forecast(&shared);
    } else {
        let mut ui = shared.borrow_mut();
        show_empty(&mut ui);
    }

    // Verification hook: start on a named place instead of the saved
    // selection (see README).
    if let Ok(name) = std::env::var("WEATHER_START_PLACE") {
        let name = name.trim().to_string();
        if !name.is_empty() {
            let shared2 = shared.clone();
            run(
                move || data::search_places(&name),
                move |result| {
                    if let Ok(places) = result {
                        if let Some(place) = places.into_iter().next() {
                            add_place(&shared2, place);
                        }
                    }
                },
            );
        }
    }
}

fn set_unit(shared: &Shared, unit: &str) {
    {
        let mut ui = shared.borrow_mut();
        if ui.state.unit == unit {
            return;
        }
        ui.state.unit = unit.to_string();
        ui.save();
    }
    refresh_sidebar_temps(shared);
    load_forecast(shared);
}

fn main() -> glib::ExitCode {
    let app = adw::Application::builder()
        .application_id("com.andrewkordula.weather.gtk")
        .build();
    app.connect_activate(build_ui);
    app.run()
}
