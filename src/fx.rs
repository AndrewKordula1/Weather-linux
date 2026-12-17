// Custom drawn widgets.
//
// FxWidget paints the animated weather backdrop the GTK 4 way: its
// snapshot() appends GSK render nodes — a linear gradient node for
// the condition background, texture nodes (sprites uploaded to the
// GPU once as GdkTextures) moved with transform nodes for rain, snow
// and fog, and an opacity node over a color node for lightning
// flashes. Animation is driven by the frame clock through a tick
// callback, and only runs while the widget is mapped, so a hidden
// window costs nothing. No Cairo painting happens per frame; Cairo
// is used once at startup to rasterize the sprites.
//
// Particle families and counts mirror the Tauri version: Rain 120,
// Drizzle 50, Snow 100, Thunderstorm 180 + lightning, Fog 6 drifting
// bands. Clear, partly cloudy and overcast have no particles.

use std::cell::RefCell;
use std::time::{SystemTime, UNIX_EPOCH};

use gtk4::glib;
use gtk4::prelude::*;
use gtk4::subclass::prelude::*;

use crate::weather::{self, Family};

// ------------------------------------------------------------ rng

/// Tiny xorshift RNG (avoids a crate for a handful of random values).
#[derive(Clone, Copy)]
pub struct Rng(u64);

impl Rng {
    fn new() -> Self {
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E37_79B9_7F4A_7C15);
        Rng(seed | 1)
    }
    fn next_f64(&mut self) -> f64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        (x >> 11) as f64 / (1u64 << 53) as f64
    }
    fn range(&mut self, a: f32, b: f32) -> f32 {
        a + self.next_f64() as f32 * (b - a)
    }
}

// ------------------------------------------------------------ sprites

pub struct Sprites {
    rain_dark: gtk4::gdk::Texture,
    rain_light: gtk4::gdk::Texture,
    snow: gtk4::gdk::Texture,
    fog_dark: gtk4::gdk::Texture,
    fog_light: gtk4::gdk::Texture,
}

/// Rasterize a small sprite once with Cairo and upload it as a
/// GdkTexture. Cairo's ARGB32 surface layout in memory is
/// premultiplied BGRA on little-endian machines.
fn make_texture(
    w: i32,
    h: i32,
    draw: impl Fn(&gtk4::cairo::Context, f64, f64),
) -> gtk4::gdk::Texture {
    let mut surf = gtk4::cairo::ImageSurface::create(gtk4::cairo::Format::ARgb32, w, h)
        .expect("sprite surface");
    {
        let ctx = gtk4::cairo::Context::new(&surf).expect("sprite context");
        draw(&ctx, w as f64, h as f64);
    }
    surf.flush();
    let stride = surf.stride() as usize;
    let bytes = surf.data().expect("sprite data").to_vec();
    gtk4::gdk::MemoryTexture::new(
        w,
        h,
        gtk4::gdk::MemoryFormat::B8g8r8a8Premultiplied,
        &glib::Bytes::from(&bytes),
        stride,
    )
    .upcast::<gtk4::gdk::Texture>()
}

fn make_sprites() -> Sprites {
    // Rain streak: a slightly slanted line, 8x24 (drawn for length 24,
    // scaled per drop). Dark scheme uses the pale blue of the web
    // version; light scheme a deeper slate.
    let rain = |r: f64, g: f64, b: f64, a: f64| {
        make_texture(8, 24, move |ctx, _w, _h| {
            ctx.set_source_rgba(r, g, b, a);
            ctx.set_line_width(1.6);
            ctx.move_to(6.4, 0.5);
            ctx.line_to(3.6, 23.5);
            let _ = ctx.stroke();
        })
    };
    let rain_dark = rain(190.0 / 255.0, 215.0 / 255.0, 1.0, 0.55);
    let rain_light = rain(50.0 / 255.0, 75.0 / 255.0, 110.0 / 255.0, 0.45);

    // Snowflake: a soft white disc.
    let snow = make_texture(16, 16, |ctx, _w, _h| {
        let grad = gtk4::cairo::RadialGradient::new(8.0, 8.0, 0.5, 8.0, 8.0, 8.0);
        grad.add_color_stop_rgba(0.0, 1.0, 1.0, 1.0, 0.95);
        grad.add_color_stop_rgba(0.7, 1.0, 1.0, 1.0, 0.85);
        grad.add_color_stop_rgba(1.0, 1.0, 1.0, 1.0, 0.0);
        ctx.set_source(&grad).expect("snow gradient");
        ctx.arc(8.0, 8.0, 8.0, 0.0, std::f64::consts::TAU);
        let _ = ctx.fill();
    });

    // Fog band: a wide, soft radial-gradient blob, 480x160, drawn the
    // same way the web version generates its fog sprite on a canvas.
    let fog = |r: f64, g: f64, b: f64| {
        make_texture(480, 160, move |ctx, _w, _h| {
            let grad = gtk4::cairo::RadialGradient::new(240.0, 80.0, 10.0, 240.0, 80.0, 230.0);
            grad.add_color_stop_rgba(0.0, r, g, b, 0.20);
            grad.add_color_stop_rgba(1.0, r, g, b, 0.0);
            ctx.set_source(&grad).expect("fog gradient");
            let _ = ctx.save();
            ctx.translate(240.0, 80.0);
            ctx.scale(1.0, 160.0 / 480.0);
            ctx.translate(-240.0, -80.0);
            ctx.arc(240.0, 80.0, 230.0, 0.0, std::f64::consts::TAU);
            let _ = ctx.fill();
            let _ = ctx.restore();
        })
    };
    let fog_dark = fog(1.0, 1.0, 1.0);
    let fog_light = fog(240.0 / 255.0, 246.0 / 255.0, 248.0 / 255.0);

    Sprites {
        rain_dark,
        rain_light,
        snow,
        fog_dark,
        fog_light,
    }
}

// ------------------------------------------------------------ FxWidget

#[derive(Clone, Copy, Default)]
pub struct Particle {
    x: f32,
    y: f32,
    /// Rain: streak length. Fog: band width.
    len: f32,
    spd: f32,
    /// Snow: radius.
    r: f32,
    /// Snow: sway phase.
    ph: f32,
}

#[derive(Default)]
pub struct FxState {
    bg_family: Option<Family>,
    fx_family: Option<Family>,
    is_day: bool,
    dark: bool,
    particles: Vec<Particle>,
    built_size: (f32, f32),
    rng: Option<Rng>,
    last_secs: Option<f64>,
    flash_start: Option<f64>,
    next_flash: f64,
}

impl FxState {
    fn rng(&mut self) -> &mut Rng {
        self.rng.get_or_insert_with(Rng::new)
    }

    fn build_particles(&mut self, w: f32, h: f32) {
        self.particles.clear();
        self.built_size = (w, h);
        let fam = match self.fx_family {
            Some(f) => f,
            None => return,
        };
        match fam {
            Family::Rain | Family::Drizzle | Family::Thunderstorm => {
                let n = match fam {
                    Family::Rain => 120,
                    Family::Drizzle => 50,
                    _ => 180,
                };
                let speed_scale = if fam == Family::Drizzle { 0.55 } else { 1.0 };
                for _ in 0..n {
                    let (x, y, len, spd) = {
                        let rng = self.rng();
                        (
                            rng.range(0.0, w),
                            rng.range(0.0, h),
                            rng.range(10.0, 22.0),
                            rng.range(9.0, 16.0) * speed_scale,
                        )
                    };
                    self.particles.push(Particle {
                        x,
                        y,
                        len,
                        spd,
                        ..Default::default()
                    });
                }
            }
            Family::Snow => {
                for _ in 0..100 {
                    let (x, y, r, spd, ph) = {
                        let rng = self.rng();
                        (
                            rng.range(0.0, w),
                            rng.range(0.0, h),
                            rng.range(1.0, 3.2),
                            rng.range(0.5, 1.6),
                            rng.range(0.0, std::f32::consts::TAU),
                        )
                    };
                    self.particles.push(Particle {
                        x,
                        y,
                        r,
                        spd,
                        ph,
                        ..Default::default()
                    });
                }
            }
            Family::Fog => {
                for i in 0..6 {
                    let (x, jitter, band_w, spd) = {
                        let rng = self.rng();
                        (
                            rng.range(-200.0, w),
                            rng.range(-20.0, 30.0),
                            rng.range(500.0, 850.0),
                            rng.range(0.08, 0.3),
                        )
                    };
                    self.particles.push(Particle {
                        x,
                        y: (h / 6.0) * i as f32 + jitter,
                        len: band_w,
                        spd,
                        ..Default::default()
                    });
                }
            }
            _ => {}
        }
    }
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct FxWidget {
        pub state: RefCell<FxState>,
        pub sprites: RefCell<Option<Sprites>>,
        pub tick_id: RefCell<Option<gtk4::TickCallbackId>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for FxWidget {
        const NAME: &'static str = "WeatherFxWidget";
        type Type = super::FxWidget;
        type ParentType = gtk4::Widget;
    }

    impl ObjectImpl for FxWidget {}

    impl WidgetImpl for FxWidget {
        fn map(&self) {
            self.parent_map();
            let obj = self.obj();
            if self.tick_id.borrow().is_none() {
                let id = obj.add_tick_callback(|w, clock| w.tick(clock));
                *self.tick_id.borrow_mut() = Some(id);
            }
        }

        fn unmap(&self) {
            if let Some(id) = self.tick_id.borrow_mut().take() {
                id.remove();
            }
            self.parent_unmap();
        }

        fn snapshot(&self, snapshot: &gtk4::Snapshot) {
            let obj = self.obj();
            let w = obj.width() as f32;
            let h = obj.height() as f32;
            if w <= 0.0 || h <= 0.0 {
                return;
            }
            let bounds = gtk4::graphene::Rect::new(0.0, 0.0, w, h);
            let st = self.state.borrow();

            // Condition background: a linear gradient node.
            let bg = st.bg_family.unwrap_or(Family::Overcast);
            let night = !st.is_day
                && matches!(bg, Family::Clear | Family::PartlyCloudy);
            let (top_hex, bottom_hex) = weather::gradient(bg, night, st.dark);
            let top = gtk4::gdk::RGBA::parse(top_hex).unwrap_or(gtk4::gdk::RGBA::BLACK);
            let bottom =
                gtk4::gdk::RGBA::parse(bottom_hex).unwrap_or(gtk4::gdk::RGBA::BLACK);
            snapshot.append_linear_gradient(
                &bounds,
                &gtk4::graphene::Point::new(0.0, 0.0),
                &gtk4::graphene::Point::new(0.0, h),
                &[
                    gtk4::gsk::ColorStop::new(0.0, top),
                    gtk4::gsk::ColorStop::new(1.0, bottom),
                ],
            );

            if st.fx_family.is_none() {
                return;
            }
            let sprites = self.sprites();
            match st.fx_family {
                Some(Family::Rain) | Some(Family::Drizzle) | Some(Family::Thunderstorm) => {
                    let tex = if st.dark {
                        &sprites.rain_dark
                    } else {
                        &sprites.rain_light
                    };
                    for p in &st.particles {
                        snapshot.save();
                        snapshot.translate(&gtk4::graphene::Point::new(p.x, p.y));
                        snapshot.append_texture(
                            tex,
                            &gtk4::graphene::Rect::new(
                                0.0,
                                0.0,
                                8.0 * p.len / 24.0,
                                p.len,
                            ),
                        );
                        snapshot.restore();
                    }
                }
                Some(Family::Snow) => {
                    let now_ms = st.last_secs.unwrap_or(0.0) * 1000.0;
                    for p in &st.particles {
                        let x = p.x + ((now_ms / 1100.0 + p.ph as f64).sin() * 18.0) as f32;
                        snapshot.save();
                        snapshot.translate(&gtk4::graphene::Point::new(x, p.y));
                        snapshot.append_texture(
                            &sprites.snow,
                            &gtk4::graphene::Rect::new(-p.r, -p.r, p.r * 2.0, p.r * 2.0),
                        );
                        snapshot.restore();
                    }
                }
                Some(Family::Fog) => {
                    let tex = if st.dark {
                        &sprites.fog_dark
                    } else {
                        &sprites.fog_light
                    };
                    snapshot.push_opacity(0.9);
                    for p in &st.particles {
                        snapshot.save();
                        snapshot.translate(&gtk4::graphene::Point::new(p.x, p.y));
                        snapshot.append_texture(
                            tex,
                            &gtk4::graphene::Rect::new(0.0, 0.0, p.len, p.len * (160.0 / 480.0)),
                        );
                        snapshot.restore();
                    }
                    snapshot.pop();
                }
                _ => {}
            }

            // Lightning flash: an opacity node over a white color node.
            if let Some(opacity) = st.flash_opacity() {
                if opacity > 0.0 {
                    snapshot.push_opacity(opacity as f64);
                    snapshot.append_color(&gtk4::gdk::RGBA::WHITE, &bounds);
                    snapshot.pop();
                }
            }
        }
    }

    impl FxWidget {
        fn sprites(&self) -> std::cell::Ref<'_, Sprites> {
            let mut slot = self.sprites.borrow_mut();
            if slot.is_none() {
                *slot = Some(make_sprites());
            }
            drop(slot);
            std::cell::Ref::map(self.sprites.borrow(), |s| s.as_ref().unwrap())
        }
    }
}

impl FxState {
    fn flash_opacity(&self) -> Option<f32> {
        let start = self.flash_start?;
        let now = self.last_secs?;
        let e = now - start;
        if e < 0.07 {
            Some(0.5)
        } else if e < 0.52 {
            Some(0.5 * (1.0 - (e - 0.07) / 0.45) as f32)
        } else {
            Some(0.0)
        }
    }
}

glib::wrapper! {
    pub struct FxWidget(ObjectSubclass<imp::FxWidget>)
        @extends gtk4::Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

impl FxWidget {
    pub fn new() -> Self {
        let obj: Self = glib::Object::new();
        obj.set_can_target(false);
        obj.set_hexpand(true);
        obj.set_vexpand(true);
        obj
    }

    /// Point the backdrop at a weather family. `effects` decides
    /// whether the family's particles animate; the gradient always
    /// follows the family.
    pub fn set_weather(&self, family: Family, is_day: bool, effects: bool) {
        let imp = self.imp();
        let mut st = imp.state.borrow_mut();
        st.bg_family = Some(family);
        st.is_day = is_day;
        let fx = if effects && family.has_effect() {
            Some(family)
        } else {
            None
        };
        if st.fx_family != fx {
            st.fx_family = fx;
            st.particles.clear();
            st.built_size = (0.0, 0.0);
            st.flash_start = None;
            st.next_flash = 0.0;
        }
        drop(st);
        self.queue_draw();
    }

    pub fn set_dark(&self, dark: bool) {
        let imp = self.imp();
        let mut st = imp.state.borrow_mut();
        if st.dark != dark {
            st.dark = dark;
            drop(st);
            self.queue_draw();
        }
    }

    /// Frame-clock tick: advance particles, manage lightning, and
    /// request a redraw only when something is actually animating.
    fn tick(&self, clock: &gtk4::gdk::FrameClock) -> glib::ControlFlow {
        let imp = self.imp();
        let now = clock.frame_time() as f64 / 1_000_000.0;
        let w = self.width() as f32;
        let h = self.height() as f32;
        let mut st = imp.state.borrow_mut();
        let dt = st.last_secs.map(|t| (now - t).clamp(0.0, 0.1)).unwrap_or(0.0);
        st.last_secs = Some(now);
        let fam = match st.fx_family {
            Some(f) => f,
            None => return glib::ControlFlow::Continue,
        };
        if w <= 0.0 || h <= 0.0 {
            return glib::ControlFlow::Continue;
        }
        if st.built_size != (w, h) {
            st.build_particles(w, h);
        }
        // Movement is specified per 60 fps frame in the web version;
        // scale by elapsed time so speed is frame-rate independent.
        let step = (dt * 60.0) as f32;
        let mut rng = *st.rng();
        match fam {
            Family::Rain | Family::Drizzle | Family::Thunderstorm => {
                for p in &mut st.particles {
                    p.y += p.spd * step;
                    p.x -= p.spd * 0.12 * step;
                    if p.y > h {
                        p.y = -20.0;
                        p.x = rng.range(0.0, w + 100.0);
                    }
                }
            }
            Family::Snow => {
                for p in &mut st.particles {
                    p.y += p.spd * step;
                    if p.y > h + 4.0 {
                        p.y = -4.0;
                        p.x = rng.range(0.0, w);
                    }
                }
            }
            Family::Fog => {
                for p in &mut st.particles {
                    p.x += p.spd * step;
                    if p.x > w {
                        p.x = -p.len;
                    }
                }
            }
            _ => {}
        }
        *st.rng() = rng;
        if fam == Family::Thunderstorm {
            if st.flash_start.is_none() && now >= st.next_flash {
                st.flash_start = Some(now);
                let wait = 3.0 + st.rng().next_f64() * 5.5;
                st.next_flash = now + wait;
            }
            if let Some(s) = st.flash_start {
                if now - s >= 0.52 {
                    st.flash_start = None;
                }
            }
        }
        drop(st);
        self.queue_draw();
        glib::ControlFlow::Continue
    }
}

impl Default for FxWidget {
    fn default() -> Self {
        Self::new()
    }
}

// ------------------------------------------------------------ RangeBar

/// The daily temperature-range bar: a grey track with a coloured
/// segment showing where the day's low–high sits within the week,
/// drawn with GSK rounded-rect clips and a linear gradient node.
mod range_imp {
    use super::*;

    #[derive(Default)]
    pub struct RangeBar {
        /// (day low, day high, week low, week high)
        pub range: RefCell<(f64, f64, f64, f64)>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for RangeBar {
        const NAME: &'static str = "WeatherRangeBar";
        type Type = super::RangeBar;
        type ParentType = gtk4::Widget;
    }

    impl ObjectImpl for RangeBar {}

    impl WidgetImpl for RangeBar {
        fn measure(
            &self,
            orientation: gtk4::Orientation,
            _for_size: i32,
        ) -> (i32, i32, i32, i32) {
            if orientation == gtk4::Orientation::Vertical {
                (6, 6, -1, -1)
            } else {
                (40, 140, -1, -1)
            }
        }

        fn snapshot(&self, snapshot: &gtk4::Snapshot) {
            let obj = self.obj();
            let w = obj.width() as f32;
            let h = obj.height() as f32;
            if w <= 0.0 || h <= 0.0 {
                return;
            }
            let (lo, hi, wlo, whi) = *self.range.borrow();
            let span = (whi - wlo).max(1.0);
            let bar_h = 5.0f32;
            let y = (h - bar_h) / 2.0;
            let track = gtk4::graphene::Rect::new(0.0, y, w, bar_h);
            let left = ((lo - wlo) / span) as f32 * w;
            let seg_w = (((hi - lo) / span) as f32 * w).max(4.0);
            let seg = gtk4::graphene::Rect::new(left, y, seg_w.min(w - left), bar_h);

            let track_color = gtk4::gdk::RGBA::new(0.5, 0.5, 0.5, 0.35);
            snapshot.push_rounded_clip(&gtk4::gsk::RoundedRect::from_rect(track, 2.5));
            snapshot.append_color(&track_color, &track);
            snapshot.pop();

            let from = gtk4::gdk::RGBA::parse("#6db3f2").unwrap_or(gtk4::gdk::RGBA::BLACK);
            let to = gtk4::gdk::RGBA::parse("#f2c14e").unwrap_or(gtk4::gdk::RGBA::BLACK);
            snapshot.push_rounded_clip(&gtk4::gsk::RoundedRect::from_rect(seg, 2.5));
            snapshot.append_linear_gradient(
                &seg,
                &gtk4::graphene::Point::new(left, 0.0),
                &gtk4::graphene::Point::new(left + seg.width(), 0.0),
                &[
                    gtk4::gsk::ColorStop::new(0.0, from),
                    gtk4::gsk::ColorStop::new(1.0, to),
                ],
            );
            snapshot.pop();
        }
    }
}

glib::wrapper! {
    pub struct RangeBar(ObjectSubclass<range_imp::RangeBar>)
        @extends gtk4::Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

impl RangeBar {
    pub fn new(lo: f64, hi: f64, week_lo: f64, week_hi: f64) -> Self {
        let obj: Self = glib::Object::new();
        obj.set_hexpand(true);
        obj.imp().range.replace((lo, hi, week_lo, week_hi));
        obj
    }
}
