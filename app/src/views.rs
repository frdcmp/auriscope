//! The drawn parts: overview, ruler, waveform, spectrogram, live spectrum and
//! meter. Each works out what it shows before painting, and only then paints.

use std::cell::Cell;
use std::rc::Rc;

use auriscope::analysis::pyramid::Bin;
use auriscope::analysis::{amp_to_db, db_to_amp};
use gpui_kit::{
    App, Bounds, Entity, Hsla, IntoElement, PathBuilder, Pixels, Point, SharedString, Styled,
    TextAlign, TextRun, Window, canvas, fill, font, point, px, size,
};

use crate::model::{METER_DB, MIN_HZ, Player, View};
use crate::{text, theme};

/// Room for the scales, at the right of every view.
pub const GUTTER: f32 = 48.0;
const SMALL: f32 = 11.0;

/// Where a view was last drawn, for the pointer.
pub type Lane = Rc<Cell<Bounds<Pixels>>>;

pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
}

/// Origin and size, as plain numbers.
pub fn flat(b: Bounds<Pixels>) -> (f32, f32, f32, f32) {
    (
        b.origin.x.into(),
        b.origin.y.into(),
        b.size.width.into(),
        b.size.height.into(),
    )
}

/// A small number or name from `x` on, its middle at `y`.
pub fn label(
    s: impl Into<SharedString>,
    (x, y): (f32, f32),
    colour: Hsla,
    window: &mut Window,
    cx: &mut App,
) {
    let s = s.into();
    let run = TextRun {
        len: s.len(),
        font: font(theme::MONO),
        color: colour,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window.text_system().shape_line(s, px(SMALL), &[run], None);
    let at = point(px(x), px(y - 8.0));
    line.paint(at, px(16.0), TextAlign::Left, None, window, cx)
        .ok();
}

/// `1:02.345`
pub fn clock(secs: f64) -> String {
    let ms = (secs.max(0.0) * 1000.0).round() as u64;
    format!("{}:{:02}.{:03}", ms / 60_000, ms / 1000 % 60, ms % 1000)
}

pub fn hertz(hz: f32) -> String {
    match hz {
        hz if hz >= 10_000.0 => format!("{:.0}k", hz / 1000.0),
        hz if hz >= 1000.0 => format!("{:.1}k", hz / 1000.0).replace(".0k", "k"),
        hz => format!("{hz:.0}"),
    }
}

pub fn frame_x(view: View, x: f32, w: f32, frame: f64) -> f32 {
    x + ((frame - view.start) / view.len()) as f32 * w
}

/// Frame under a pointer that is `at` across a view `lane` wide.
pub fn x_frame(view: View, lane: Bounds<Pixels>, at: Pixels) -> f64 {
    let (x, _, w, _) = flat(lane);
    let t = (f32::from(at) - x) / (w - GUTTER).max(1.0);
    view.start + view.len() * f64::from(t)
}

/// 0 at the lowest frequency, 1 at the highest.
fn hz_place(hz: f32, nyquist: f32, log: bool) -> f32 {
    if log {
        (hz / MIN_HZ).ln() / (nyquist / MIN_HZ).ln()
    } else {
        hz / nyquist
    }
}

pub fn place_hz(at: f32, nyquist: f32, log: bool) -> f32 {
    if log {
        MIN_HZ * (nyquist / MIN_HZ).powf(at)
    } else {
        nyquist * at
    }
}

/// Steps of the ruler, so that its labels stand at least `apart` from
/// one another.
fn time_step(secs_per_px: f64, apart: f64) -> f64 {
    const STEPS: [f64; 19] = [
        0.0001, 0.0002, 0.0005, 0.001, 0.002, 0.005, 0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1.0, 2.0,
        5.0, 10.0, 30.0, 60.0, 300.0,
    ];
    STEPS
        .into_iter()
        .find(|s| s / secs_per_px >= apart)
        .unwrap_or(1800.0)
}

fn step_label(t: f64, step: f64) -> String {
    let digits = match step {
        s if s >= 1.0 => 0,
        s if s >= 0.1 => 1,
        s if s >= 0.01 => 2,
        s if s >= 0.001 => 3,
        _ => 4,
    };
    let m = (t / 60.0).floor();
    let width = if digits == 0 { 2 } else { digits + 3 };
    format!("{m:.0}:{:0width$.digits$}", t - m * 60.0)
}

/// The vertical lines of time; with their labels in the ruler itself.
pub fn times(
    view: View,
    rate: f64,
    b: Bounds<Pixels>,
    ruler: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let (x, y, w, h) = flat(b);
    let w = w - GUTTER;
    let step = time_step(view.len() / rate / f64::from(w.max(1.0)), 90.0);
    let fifth = step / 5.0;
    let mut i = (view.start / rate / fifth).ceil() as i64;
    loop {
        let t = i as f64 * fifth;
        let at = frame_x(view, x, w, t * rate);
        if at > x + w {
            break;
        }
        let strong = i % 5 == 0;
        if ruler {
            let tall = if strong { 8.0 } else { 4.0 };
            window.paint_quad(fill(rect(at, y + h - tall, 1.0, tall), theme::dim()));
            if strong && at < x + w - 50.0 {
                let at = (at + 5.0, y + h / 2.0 - 1.0);
                label(step_label(t, step), at, theme::dim(), window, cx);
            }
        } else {
            window.paint_quad(fill(rect(at, y, 1.0, h), theme::grid(strong)));
        }
        i += 1;
    }
}

/// What lies over a view: the selection, the pointer and the playhead.
struct Over {
    view: View,
    head: f64,
    selection: Option<(f64, f64)>,
    hover: Option<f32>,
}

impl Over {
    fn of(p: &Player, hover: Option<Point<Pixels>>) -> Self {
        Self {
            view: p.view,
            head: p.head(),
            selection: p.selection,
            hover: hover.map(|h| h.x.into()),
        }
    }

    fn paint(&self, b: Bounds<Pixels>, window: &mut Window) {
        let (x, y, w, h) = flat(b);
        let w = w - GUTTER;
        let place = |f| frame_x(self.view, x, w, f);
        if let Some((from, to)) = self.selection {
            let (l, r) = (place(from).max(x), place(to).min(x + w));
            if r > l {
                window.paint_quad(fill(rect(l, y, r - l, h), theme::selection()));
            }
            for e in [place(from), place(to)] {
                if (x..=x + w).contains(&e) {
                    window.paint_quad(fill(rect(e.round(), y, 1.0, h), theme::ink()));
                }
            }
        }
        if let Some(at) = self.hover.filter(|at| (x..=x + w).contains(at)) {
            window.paint_quad(fill(rect(at, y, 1.0, h), theme::grid(true)));
        }
        let at = place(self.head);
        if (x..=x + w).contains(&at) {
            window.paint_quad(fill(rect(at - 0.75, y, 1.5, h), theme::red()));
        }
    }
}

// ---- overview ------------------------------------------------------------------

/// The whole file, and which part of it is in view.
pub fn overview(player: &Entity<Player>, lane: Lane) -> impl IntoElement + use<> {
    let player = player.clone();
    canvas(
        move |b, _, cx| {
            lane.set(b);
            let p = player.read(cx);
            let total = p.total();
            let columns = f32::from(b.size.width).max(1.0) as usize;
            let mut bins: Vec<Bin> = vec![Bin::EMPTY; columns];
            if let (Some(pyramid), Some(audio)) = (&p.pyramid, &p.audio) {
                for (ch, samples) in audio.channels.iter().enumerate() {
                    let of = pyramid.query(ch, samples, 0.0, total, columns);
                    for (b, o) in bins.iter_mut().zip(of) {
                        b.min = b.min.min(o.min);
                        b.max = b.max.max(o.max);
                    }
                }
            }
            (bins, p.view, p.head() / total, total)
        },
        |b, (bins, view, head, total), window, _| {
            let (x, y, w, h) = flat(b);
            let mid = y + h / 2.0;
            for (i, bin) in bins.iter().enumerate() {
                let (up, down) = (bin.max.min(1.0) * h / 2.0, bin.min.max(-1.0) * h / 2.0);
                let bar = rect(x + i as f32, mid - up, 1.0, (up - down).max(1.0));
                window.paint_quad(fill(bar, theme::dim()));
            }
            let l = x + (view.start / total) as f32 * w;
            let wide = ((view.len() / total) as f32 * w).max(2.0);
            window.paint_quad(fill(rect(l, y, wide, h), theme::view_box()));
            for e in [l, l + wide - 1.0] {
                window.paint_quad(fill(rect(e, y, 1.0, h), theme::accent()));
            }
            let at = (x + head as f32 * w).round();
            window.paint_quad(fill(rect(at, y, 1.0, h), theme::red()));
        },
    )
    .size_full()
}

pub fn ruler(player: &Entity<Player>, hover: Option<Point<Pixels>>) -> impl IntoElement + use<> {
    let player = player.clone();
    canvas(
        move |_, _, cx| {
            let p = player.read(cx);
            (Over::of(p, hover), p.rate())
        },
        |b, (over, rate), window, cx| {
            times(over.view, rate, b, true, window, cx);
            over.paint(b, window);
        },
    )
    .size_full()
}

// ---- waveform ------------------------------------------------------------------

enum Wave {
    /// One bar for each pixel of the screen.
    Bars(Vec<Bin>),
    /// So close that the samples themselves show: frame and value.
    Samples(Vec<(f64, f32)>),
}

pub fn waveform(
    player: &Entity<Player>,
    lane: Lane,
    hover: Option<Point<Pixels>>,
) -> impl IntoElement + use<> {
    let player = player.clone();
    canvas(
        move |b, window, cx| {
            lane.set(b);
            let p = player.read(cx);
            let wide = f32::from(b.size.width) - GUTTER;
            let columns = (wide * window.scale_factor()).max(1.0) as usize;
            let mut waves = Vec::new();
            if let (Some(pyramid), Some(audio)) = (&p.pyramid, &p.audio) {
                let v = p.view;
                for (ch, samples) in audio.channels.iter().enumerate() {
                    waves.push(if v.len() / (columns as f64) < 2.0 {
                        let from = v.start.floor().max(0.0) as usize;
                        let to = (v.end.ceil() as usize + 1).min(samples.len());
                        let of = samples[from.min(to)..to].iter().enumerate();
                        Wave::Samples(of.map(|(i, s)| ((from + i) as f64, *s)).collect())
                    } else {
                        Wave::Bars(pyramid.query(ch, samples, v.start, v.end, columns))
                    });
                }
            }
            (Over::of(p, hover), p.rate(), waves)
        },
        |b, (over, rate, waves), window, cx| {
            times(over.view, rate, b, false, window, cx);
            let (x, y, w, h) = flat(b);
            let w = w - GUTTER;
            let of = waves.len();
            let tall = h / of.max(1) as f32;
            for (ch, wave) in waves.iter().enumerate() {
                let top = y + tall * ch as f32;
                let (mid, half) = (top + tall / 2.0, (tall / 2.0 - 6.0).max(1.0));
                if ch > 0 {
                    window.paint_quad(fill(rect(x, top, w, 1.0), theme::line()));
                }
                window.paint_quad(fill(rect(x, mid, w, 1.0), theme::grid(true)));
                match wave {
                    Wave::Bars(bins) => bars(bins, (x, w), (mid, half), window),
                    Wave::Samples(s) => line(s, over.view, (x, w), (mid, half), window),
                }
                if of > 1 {
                    let at = (x + 8.0, top + 12.0);
                    label(text::channel(ch, of), at, theme::soft(), window, cx);
                }
                scale_db(x + w, mid, half, window, cx);
            }
            over.paint(b, window);
        },
    )
    .size_full()
}

/// A knob of an effect: how far it is turned.
pub fn knob(place: f64, lane: Lane) -> impl IntoElement {
    canvas(
        move |b, _, _| lane.set(b),
        move |b, (), window, _| {
            let (x, y, w, h) = flat(b);
            let mid = y + h / 2.0;
            let at = w * place.clamp(0.0, 1.0) as f32;
            let bar = |x, w, colour, window: &mut Window| {
                window.paint_quad(fill(rect(x, mid - 2.0, w, 4.0), colour).corner_radii(px(2.0)));
            };
            bar(x, w, theme::raised(), window);
            bar(x, at, theme::accent(), window);
            let dot = rect((x + at - 6.0).max(x), mid - 6.0, 12.0, 12.0);
            window.paint_quad(fill(dot, theme::ink()).corner_radii(px(6.0)));
        },
    )
    .size_full()
}

fn bars(bins: &[Bin], (x, w): (f32, f32), (mid, half): (f32, f32), window: &mut Window) {
    let wide = w / bins.len().max(1) as f32;
    let hair = 1.0 / window.scale_factor();
    for (i, b) in bins.iter().enumerate() {
        let (up, down) = (b.max.min(1.0) * half, b.min.max(-1.0) * half);
        let bar = rect(x + i as f32 * wide, mid - up, wide, (up - down).max(hair));
        let clipped = b.max.max(-b.min) >= auriscope::analysis::stats::CLIP_THRESHOLD;
        let colour = if clipped {
            theme::red()
        } else {
            theme::accent()
        };
        window.paint_quad(fill(bar, colour));
    }
    // The body of the sound, lighter, on top.
    for (i, b) in bins.iter().enumerate() {
        let (up, down) = (b.rms.min(b.max) * half, (-b.rms).max(b.min) * half);
        if up > down {
            let bar = rect(x + i as f32 * wide, mid - up, wide, up - down);
            window.paint_quad(fill(bar, theme::accent_soft()));
        }
    }
}

fn line(
    samples: &[(f64, f32)],
    view: View,
    (x, w): (f32, f32),
    (mid, half): (f32, f32),
    window: &mut Window,
) {
    let place = |&(f, v): &(f64, f32)| (frame_x(view, x, w, f), mid - v.clamp(-1.0, 1.0) * half);
    let mut path = PathBuilder::stroke(px(1.5));
    for (i, s) in samples.iter().enumerate() {
        let (sx, sy) = place(s);
        let at = point(px(sx.clamp(x, x + w)), px(sy));
        if i == 0 {
            path.move_to(at);
        } else {
            path.line_to(at);
        }
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, theme::accent());
    }
    // Far enough apart to see each one.
    if view.len() < f64::from(w) / 8.0 {
        for s in samples {
            let (sx, sy) = place(s);
            if (x..=x + w).contains(&sx) {
                let dot = rect(sx - 2.0, sy - 2.0, 4.0, 4.0);
                window.paint_quad(fill(dot, theme::accent_soft()).corner_radii(px(2.0)));
            }
        }
    }
}

fn scale_db(x: f32, mid: f32, half: f32, window: &mut Window, cx: &mut App) {
    let mut last = f32::INFINITY;
    for db in [0.0, -3.0, -6.0, -12.0, -24.0] {
        let up = db_to_amp(db) * half;
        if last - up < 14.0 || up < 10.0 {
            continue;
        }
        last = up;
        for y in [mid - up, mid + up] {
            window.paint_quad(fill(rect(x, y, 4.0, 1.0), theme::dim()));
            let s = format!("{db:.0}").replace('-', "−");
            label(s, (x + 9.0, y), theme::dim(), window, cx);
        }
    }
}

// ---- spectrogram ---------------------------------------------------------------

pub fn spectrogram(
    player: &Entity<Player>,
    lane: Lane,
    hover: Option<Point<Pixels>>,
) -> impl IntoElement + use<> {
    let player = player.clone();
    canvas(
        move |b, window, cx| {
            lane.set(b);
            let (_, _, w, h) = flat(b);
            let scale = window.scale_factor();
            player.update(cx, |p, cx| {
                let of = p.channels.len();
                let size = (
                    ((w - GUTTER) * scale).max(1.0) as usize,
                    (h / of.max(1) as f32 * scale).max(1.0) as usize,
                );
                for ch in 0..of {
                    p.want_picture(ch, size, cx);
                }
                let pictures: Vec<_> = p
                    .channels
                    .iter()
                    .map(|c| c.picture.as_ref().map(|p| (p.view(), p.image.clone())))
                    .collect();
                let nyquist = p.rate() as f32 / 2.0;
                (Over::of(p, hover), pictures, nyquist, p.look.log)
            })
        },
        |b, (over, pictures, nyquist, log), window, cx| {
            let (x, y, w, h) = flat(b);
            let w = w - GUTTER;
            let of = pictures.len();
            let tall = h / of.max(1) as f32;
            for (ch, picture) in pictures.into_iter().enumerate() {
                let top = y + tall * ch as f32;
                let lane = rect(x, top, w, tall);
                if let Some((view, image)) = picture {
                    // Made for another view, it is stretched to this one until
                    // the right one is there.
                    let l = frame_x(over.view, x, w, view.start);
                    let r = frame_x(over.view, x, w, view.end);
                    let all = rect(l, top, r - l, tall);
                    window
                        .paint_image(lane, all, px(0.0).into(), image, 0, false)
                        .ok();
                }
                if ch > 0 {
                    window.paint_quad(fill(rect(x, top, w, 1.0), theme::line()));
                }
                if of > 1 {
                    let at = (x + 8.0, top + 12.0);
                    label(text::channel(ch, of), at, theme::soft(), window, cx);
                }
                scale_hz((x + w, top, tall), nyquist, log, window, cx);
            }
            over.paint(b, window);
        },
    )
    .size_full()
}

const TICKS: [f32; 12] = [
    50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10_000.0, 15_000.0, 20_000.0, 30_000.0,
    40_000.0,
];

fn scale_hz(
    (x, top, tall): (f32, f32, f32),
    nyquist: f32,
    log: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let mut last = f32::INFINITY;
    for hz in TICKS.into_iter().filter(|hz| *hz < nyquist) {
        let y = top + tall * (1.0 - hz_place(hz, nyquist, log));
        if last - y < 16.0 || y < top + 8.0 {
            continue;
        }
        last = y;
        window.paint_quad(fill(rect(x, y, 4.0, 1.0), theme::dim()));
        label(hertz(hz), (x + 9.0, y), theme::dim(), window, cx);
    }
}

// ---- live spectrum ---------------------------------------------------------------

/// Top and bottom of the live spectrum.
const LIVE_DB: (f32, f32) = (-100.0, 0.0);

pub fn spectrum(player: &Entity<Player>) -> impl IntoElement + use<> {
    let player = player.clone();
    canvas(
        move |b, _, cx| {
            let p = player.read(cx);
            let w = (f32::from(b.size.width) - GUTTER).max(1.0);
            let Some(live) = &p.live else {
                return (Vec::new(), 24_000.0);
            };
            let nyquist = live.sample_rate() as f32 / 2.0;
            let bin = live.bin_hz(1).max(1e-3);
            // The strongest of the bins under each point: a lone tone must not
            // vanish between two of them.
            let at = |values: &[f32], a: f32, b: f32| {
                let (i, j) = (a / bin, b / bin);
                if j - i < 1.0 {
                    let k = (i.floor() as usize).min(values.len() - 2);
                    let t = (i - k as f32).clamp(0.0, 1.0);
                    return values[k] * (1.0 - t) + values[k + 1] * t;
                }
                let j = (j.ceil() as usize).min(values.len());
                values[(i as usize).min(j - 1)..j]
                    .iter()
                    .fold(f32::MIN, |m, v| m.max(*v))
            };
            let steps = (w / 2.0) as usize;
            let points: Vec<_> = (0..=steps)
                .map(|i| {
                    let a = place_hz(i as f32 / steps as f32, nyquist, true);
                    let b = place_hz(((i + 1) as f32 / steps as f32).min(1.0), nyquist, true);
                    let now = at(&live.db, a, b);
                    // Paused, the peaks go on falling and the rest stands still.
                    (now, at(&live.peak, a, b).max(now))
                })
                .collect();
            (points, nyquist)
        },
        |b, (points, nyquist), window, cx| {
            let (x, y, w, h) = flat(b);
            let w = w - GUTTER;
            let level = |db: f32| {
                let t = (db - LIVE_DB.0) / (LIVE_DB.1 - LIVE_DB.0);
                y + h * (1.0 - t.clamp(0.0, 1.0))
            };
            for db in [-20.0, -40.0, -60.0, -80.0] {
                window.paint_quad(fill(rect(x, level(db), w, 1.0), theme::grid(true)));
                let s = format!("{db:.0}").replace('-', "−");
                let at = (x + w + 9.0, level(db));
                label(s, at, theme::dim(), window, cx);
            }
            for hz in TICKS.into_iter().filter(|hz| *hz < nyquist) {
                let at = x + w * hz_place(hz, nyquist, true);
                window.paint_quad(fill(rect(at, y, 1.0, h), theme::grid(false)));
                if hz != 15_000.0 && hz != 30_000.0 {
                    let at = (at + 4.0, y + h - 9.0);
                    label(hertz(hz), at, theme::dim(), window, cx);
                }
            }
            if points.len() < 2 {
                return;
            }
            let step = w / (points.len() - 1) as f32;
            let place = |i: usize, db: f32| point(px(x + i as f32 * step), px(level(db)));
            let mut body = PathBuilder::fill();
            let mut edge = PathBuilder::stroke(px(1.5));
            let mut peak = PathBuilder::stroke(px(1.0));
            body.move_to(point(px(x), px(y + h)));
            for (i, (db, top)) in points.iter().enumerate() {
                body.line_to(place(i, *db));
                if i == 0 {
                    edge.move_to(place(i, *db));
                    peak.move_to(place(i, *top));
                } else {
                    edge.line_to(place(i, *db));
                    peak.line_to(place(i, *top));
                }
            }
            body.line_to(point(px(x + w), px(y + h)));
            body.close();
            for (path, colour) in [
                (body, theme::accent().opacity(0.25)),
                (peak, theme::dim()),
                (edge, theme::accent()),
            ] {
                if let Ok(path) = path.build() {
                    window.paint_path(path, colour);
                }
            }
        },
    )
    .size_full()
}

// ---- meter ---------------------------------------------------------------------

/// What goes to the loudspeakers, left over right.
pub fn meter(levels: [f32; 2]) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let (x, y, w, h) = flat(b);
            let tall = (h - 3.0) / 2.0;
            for (i, amp) in levels.into_iter().enumerate() {
                let y = y + i as f32 * (tall + 3.0);
                let all = rect(x, y, w, tall);
                window.paint_quad(fill(all, theme::raised()).corner_radii(px(2.0)));
                let db = amp_to_db(amp);
                let place = |db: f32| w * ((db - METER_DB) / -METER_DB).clamp(0.0, 1.0);
                for (from, to, colour) in [
                    (METER_DB, -12.0, theme::good()),
                    (-12.0, -3.0, theme::warn()),
                    (-3.0, 0.0, theme::red()),
                ] {
                    let (l, r) = (place(from), place(db.min(to)));
                    if r > l {
                        window.paint_quad(fill(rect(x + l, y, r - l, tall), colour));
                    }
                }
            }
        },
    )
    .size_full()
}

/// A level from −60 to 0 dB, as a bar.
pub fn bar(db: f32, colour: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let (x, y, w, h) = flat(b);
            window.paint_quad(fill(b, theme::raised()).corner_radii(px(3.0)));
            let wide = w * ((db - METER_DB) / -METER_DB).clamp(0.0, 1.0);
            if wide > 0.0 {
                window.paint_quad(fill(rect(x, y, wide, h), colour).corner_radii(px(3.0)));
            }
        },
    )
    .size_full()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_written_as_people_read_them() {
        assert_eq!(clock(62.3456), "1:02.346");
        assert_eq!(clock(-1.0), "0:00.000");
        assert_eq!(clock(59.9999), "1:00.000");
        assert_eq!(step_label(62.5, 0.5), "1:02.5");
        assert_eq!(step_label(5.0, 1.0), "0:05");
    }

    #[test]
    fn frequencies_come_back_from_their_place() {
        for log in [true, false] {
            for hz in [50.0, 1000.0, 20_000.0] {
                let back = place_hz(hz_place(hz, 24_000.0, log), 24_000.0, log);
                assert!((back - hz).abs() < hz * 0.001, "{hz} {back}");
            }
        }
        assert_eq!(hertz(1000.0), "1k");
        assert_eq!(hertz(1500.0), "1.5k");
    }
}
