//! The drawn parts: overview, ruler, waveform, spectrogram, live spectrum and
//! meter. Each works out what it shows before painting, and only then paints.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use auriscope::analysis::pyramid::Bin;
use auriscope::analysis::{amp_to_db, db_to_amp};
use auriscope::effects::{Band, eq_response_db};
use auriscope::project::VOLUME;
use auriscope::tempo::Tempo;
use gpui_kit::{
    App, Bounds, Context, Entity, Hsla, IntoElement, PathBuilder, Pixels, Point, RenderImage,
    SharedString, Styled, TextAlign, TextRun, Window, canvas, fill, font, point, px, size,
};

use crate::model::{METER_DB, MIN_HZ, Player, View};
use crate::rack::{EQ_DB, EQ_HZ, is_cut};
use crate::studio::Level;
use crate::{text, theme};

/// Room for the scales, at the right of every view.
pub const GUTTER: f32 = 48.0;
pub const SMALL: f32 = 11.0;
/// How wide one letter of that size is.
const LETTER: f32 = 6.6;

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
                let minus = if i < 0 { "−" } else { "" };
                label(
                    format!("{minus}{}", step_label(t.abs(), step)),
                    at,
                    theme::dim(),
                    window,
                    cx,
                );
            }
        } else {
            window.paint_quad(fill(rect(at, y, 1.0, h), theme::grid(strong)));
        }
        i += 1;
    }
}

/// The same, by the bars and beats of a project: as many of its lines as there is
/// room for.
pub fn beats(
    view: View,
    rate: f64,
    tempo: &Tempo,
    b: Bounds<Pixels>,
    ruler: bool,
    window: &mut Window,
    cx: &mut App,
) {
    const APART: f64 = 8.0;
    const LABELS: f64 = 44.0;
    let (x, y, w, h) = flat(b);
    let w = w - GUTTER;
    let wide = |secs: f64| secs * rate / view.len() * f64::from(w.max(1.0));
    let (bar, beat, step) = (tempo.bar(), tempo.beat(), tempo.step());
    // Bars with a line, and with a number: each, each second, each fourth...
    let each = |apart: f64| {
        let mut n = 1i64;
        while wide(bar) * (n as f64) < apart {
            n *= 2;
        }
        n
    };
    let (lined, numbered) = (each(APART), each(LABELS));
    let inside = [step, beat].into_iter().find(|s| wide(*s) >= APART);
    let named = wide(beat) >= LABELS;
    let mut n = (view.start / rate / bar).floor() as i64;
    n -= n.rem_euclid(lined);
    while n as f64 * bar * rate <= view.end {
        let mut line = |secs: f64, name: Option<String>, first: bool, window: &mut Window| {
            let at = frame_x(view, x, w, (n as f64 * bar + secs) * rate);
            if !(x..=x + w).contains(&at) {
                return;
            }
            if !ruler {
                window.paint_quad(fill(rect(at, y, 1.0, h), theme::grid(first)));
                return;
            }
            let tall = if first { 8.0 } else { 4.0 };
            window.paint_quad(fill(rect(at, y + h - tall, 1.0, tall), theme::dim()));
            if let Some(name) = name.filter(|_| at < x + w - 30.0) {
                let ink = if first { theme::soft() } else { theme::dim() };
                label(name, (at + 5.0, y + h / 2.0 - 1.0), ink, window, cx);
            }
        };
        // Before the start there are none.
        let number = (n >= 0 && n % numbered == 0).then(|| (n + 1).to_string());
        line(0.0, number, true, window);
        if let Some(step) = inside.filter(|_| lined == 1) {
            let last = (bar / step - 1e-6).ceil() as i64;
            for i in 1..last {
                let secs = i as f64 * step;
                let nth = secs / beat;
                let on = (nth - nth.round()).abs() < 1e-6;
                let name =
                    (named && on && n >= 0).then(|| format!("{}.{}", n + 1, nth.round() + 1.0));
                line(secs, name, false, window);
            }
        }
        n += lined;
    }
}

/// What lies over a view: the selection, the pointer and the playhead.
struct Over {
    view: View,
    head: f64,
    selection: Option<(f64, f64)>,
    hover: Option<f32>,
    /// The file's markers, by frame.
    marks: Vec<(f64, String)>,
}

impl Over {
    fn of(p: &Player, hover: Option<Point<Pixels>>) -> Self {
        Self {
            view: p.view,
            head: p.head(),
            selection: p.selection,
            hover: hover.map(|h| h.x.into()),
            marks: p.markers(),
        }
    }

    fn paint(&self, b: Bounds<Pixels>, window: &mut Window) {
        let (x, y, w, h) = flat(b);
        let w = w - GUTTER;
        let place = |f| frame_x(self.view, x, w, f);
        for at in self.marks.iter().map(|(f, _)| place(*f)) {
            if (x..=x + w).contains(&at) {
                let line = rect(at.round(), y, 1.0, h);
                window.paint_quad(fill(line, theme::warn().opacity(0.7)));
            }
        }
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

    /// The markers' names, along the bottom; those with no room are left out.
    fn names(&self, b: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let (x, y, w, h) = flat(b);
        let w = w - GUTTER;
        let mut free = x;
        for (frame, name) in &self.marks {
            let at = frame_x(self.view, x, w, *frame).round();
            let short: String = match name.chars().count() {
                n if n > 24 => name.chars().take(23).chain(['…']).collect(),
                _ => name.clone(),
            };
            let wide = short.chars().count() as f32 * LETTER + 10.0;
            if at < free || at + wide > x + w {
                continue;
            }
            free = at + wide + 4.0;
            let chip = rect(at, y + h - 18.0, wide, 16.0);
            window.paint_quad(fill(chip, theme::back().opacity(0.8)));
            label(short, (at + 5.0, y + h - 10.0), theme::warn(), window, cx);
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

/// What the waveform is drawn with: its colour, its body's, and how solid.
struct Ink {
    edge: Hsla,
    body: Hsla,
}

impl Ink {
    fn of(p: &Player, opacity: f32) -> Self {
        Self {
            edge: theme::of(p.drawing.wave).opacity(opacity),
            body: theme::lighter(p.drawing.wave).opacity(opacity),
        }
    }
}

/// Each channel's, as wide as it will be drawn.
fn waves(p: &Player, b: Bounds<Pixels>, scale: f32) -> Vec<Wave> {
    let (Some(pyramid), Some(audio)) = (&p.pyramid, &p.audio) else {
        return Vec::new();
    };
    let wide = f32::from(b.size.width) - GUTTER;
    let columns = (wide * scale).max(1.0) as usize;
    let v = p.view;
    let all = audio.channels.iter().enumerate();
    all.map(|(ch, samples)| {
        if v.len() / (columns as f64) < 2.0 {
            let from = v.start.floor().max(0.0) as usize;
            let to = (v.end.ceil() as usize + 1).min(samples.len());
            let of = samples[from.min(to)..to].iter().enumerate();
            Wave::Samples(of.map(|(i, s)| ((from + i) as f64, *s)).collect())
        } else {
            Wave::Bars(pyramid.query(ch, samples, v.start, v.end, columns))
        }
    })
    .collect()
}

fn paint_waves(
    waves: &[Wave],
    view: View,
    ink: &Ink,
    b: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let (x, y, w, h) = flat(b);
    let w = w - GUTTER;
    let tall = h / waves.len().max(1) as f32;
    for (ch, wave) in waves.iter().enumerate() {
        let top = y + tall * ch as f32;
        let (mid, half) = (top + tall / 2.0, (tall / 2.0 - 6.0).max(1.0));
        window.paint_quad(fill(rect(x, mid, w, 1.0), theme::grid(true)));
        match wave {
            Wave::Bars(bins) => bars(bins, ink, (x, w), (mid, half), window),
            Wave::Samples(s) => line(s, view, ink, (x, w), (mid, half), window),
        }
        scale_db(x + w, mid, half, window, cx);
    }
}

/// The line between one channel and the next, and their names from `x` on.
fn channels(of: usize, x: f32, b: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    if of < 2 {
        return;
    }
    let (left, y, w, h) = flat(b);
    let tall = h / of as f32;
    for ch in 0..of {
        let top = y + tall * ch as f32;
        if ch > 0 {
            window.paint_quad(fill(rect(left, top, w - GUTTER, 1.0), theme::line()));
        }
        let name = text::channel(ch, of);
        label(name, (x, top + 12.0), theme::soft(), window, cx);
    }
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
            let waves = waves(p, b, window.scale_factor());
            (Over::of(p, hover), p.rate(), waves, Ink::of(p, 1.0))
        },
        |b, (over, rate, waves, ink), window, cx| {
            times(over.view, rate, b, false, window, cx);
            paint_waves(&waves, over.view, &ink, b, window, cx);
            channels(waves.len(), f32::from(b.origin.x) + 8.0, b, window, cx);
            over.paint(b, window);
            over.names(b, window, cx);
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

/// A knob as an amp has them: turned from seven o'clock to five. What is lit
/// is how far it is from where it starts, and that is the middle for one that
/// goes both ways.
pub fn dial(place: f64, from: f64) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, (), window, _| {
            let r = f32::from(b.size.width.min(b.size.height)) / 2.0 - 2.0;
            let at = |place: f32, r: f32| {
                let turn = std::f32::consts::TAU * (0.375 + 0.75 * place.clamp(0.0, 1.0));
                let (y, x) = turn.sin_cos();
                b.center() + point(px(x * r), px(y * r))
            };
            let mut arc = |(a, z): (f32, f32), ink: Hsla| {
                let steps = ((z - a).abs() * 48.0).ceil().max(1.0) as usize;
                let mut path = PathBuilder::stroke(px(3.0));
                path.move_to(at(a, r));
                for i in 1..=steps {
                    path.line_to(at(a + (z - a) * i as f32 / steps as f32, r));
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, ink);
                }
            };
            let (place, from) = (place as f32, from as f32);
            arc((0.0, 1.0), theme::raised());
            arc((from.min(place), from.max(place)), theme::accent());
            // The cap, and the line on it that says where it points.
            let cap = r - 6.0;
            let c = b.center();
            let round = rect(
                f32::from(c.x) - cap,
                f32::from(c.y) - cap,
                cap * 2.0,
                cap * 2.0,
            );
            window.paint_quad(fill(round, theme::raised()).corner_radii(px(cap)));
            let mut line = PathBuilder::stroke(px(2.5));
            line.move_to(at(place, cap * 0.35));
            line.line_to(at(place, cap - 2.0));
            if let Ok(line) = line.build() {
                window.paint_path(line, theme::ink());
            }
        },
    )
    .size_full()
}

fn bars(bins: &[Bin], ink: &Ink, (x, w): (f32, f32), (mid, half): (f32, f32), window: &mut Window) {
    let wide = w / bins.len().max(1) as f32;
    let hair = 1.0 / window.scale_factor();
    for (i, b) in bins.iter().enumerate() {
        let (up, down) = (b.max.min(1.0) * half, b.min.max(-1.0) * half);
        let bar = rect(x + i as f32 * wide, mid - up, wide, (up - down).max(hair));
        let clipped = b.max.max(-b.min) >= auriscope::analysis::stats::CLIP_THRESHOLD;
        let colour = if clipped { theme::red() } else { ink.edge };
        window.paint_quad(fill(bar, colour));
    }
    // The body of the sound, lighter, on top.
    for (i, b) in bins.iter().enumerate() {
        let up = b.rms.min(b.max).min(1.0) * half;
        let down = (-b.rms).max(b.min).max(-1.0) * half;
        if up > down {
            let bar = rect(x + i as f32 * wide, mid - up, wide, up - down);
            window.paint_quad(fill(bar, ink.body));
        }
    }
}

fn line(
    samples: &[(f64, f32)],
    view: View,
    ink: &Ink,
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
        window.paint_path(path, ink.edge);
    }
    // Far enough apart to see each one.
    if view.len() < f64::from(w) / 8.0 {
        for s in samples {
            let (sx, sy) = place(s);
            if (x..=x + w).contains(&sx) {
                let dot = rect(sx - 2.0, sy - 2.0, 4.0, 4.0);
                window.paint_quad(fill(dot, ink.body).corner_radii(px(2.0)));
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

/// A channel's picture, and the view it was made for.
type Shot = Option<(View, Arc<RenderImage>)>;

struct Shots {
    shots: Vec<Shot>,
    nyquist: f32,
    log: bool,
}

/// The pictures there are; those that are missing are started.
fn shots(p: &mut Player, b: Bounds<Pixels>, scale: f32, cx: &mut Context<Player>) -> Shots {
    let (_, _, w, h) = flat(b);
    let of = p.channels.len();
    let size = (
        ((w - GUTTER) * scale).max(1.0) as usize,
        (h / of.max(1) as f32 * scale).max(1.0) as usize,
    );
    for ch in 0..of {
        p.want_picture(ch, size, cx);
    }
    let made = p.channels.iter().map(|c| c.picture.as_ref());
    Shots {
        shots: made
            .map(|p| p.map(|p| (p.view(), p.image.clone())))
            .collect(),
        nyquist: p.rate() as f32 / 2.0,
        log: p.drawing.look.log,
    }
}

fn paint_shots(shots: Vec<Shot>, view: View, b: Bounds<Pixels>, window: &mut Window) {
    let (x, y, w, h) = flat(b);
    let w = w - GUTTER;
    let tall = h / shots.len().max(1) as f32;
    for (ch, shot) in shots.into_iter().enumerate() {
        let Some((made, image)) = shot else { continue };
        let top = y + tall * ch as f32;
        // Made for another view, it is stretched to this one until the right
        // one is there.
        let l = frame_x(view, x, w, made.start);
        let r = frame_x(view, x, w, made.end);
        let all = rect(l, top, r - l, tall);
        window
            .paint_image(rect(x, top, w, tall), all, px(0.0).into(), image, 0, false)
            .ok();
    }
}

pub fn spectrogram(
    player: &Entity<Player>,
    lane: Lane,
    hover: Option<Point<Pixels>>,
) -> impl IntoElement + use<> {
    let player = player.clone();
    canvas(
        move |b, window, cx| {
            lane.set(b);
            let scale = window.scale_factor();
            player.update(cx, |p, cx| (shots(p, b, scale, cx), Over::of(p, hover)))
        },
        |b, (s, over), window, cx| {
            let (x, y, w, h) = flat(b);
            let of = s.shots.len();
            paint_shots(s.shots, over.view, b, window);
            channels(of, x + 8.0, b, window, cx);
            let tall = h / of.max(1) as f32;
            for ch in 0..of {
                let lane = (x + w - GUTTER, y + tall * ch as f32, tall);
                scale_hz(lane, (s.nyquist, s.log), theme::dim(), window, cx);
            }
            over.paint(b, window);
        },
    )
    .size_full()
}

/// The waveform over the spectrogram: frequencies at the left, levels at the
/// right.
pub fn merged(
    player: &Entity<Player>,
    (wave, spec): (Lane, Lane),
    hover: Option<Point<Pixels>>,
) -> impl IntoElement + use<> {
    let player = player.clone();
    canvas(
        move |b, window, cx| {
            wave.set(b);
            spec.set(b);
            let scale = window.scale_factor();
            player.update(cx, |p, cx| {
                let ink = Ink::of(p, p.drawing.wave_opacity);
                let veil = 1.0 - p.drawing.spec_opacity;
                let shots = shots(p, b, scale, cx);
                (shots, waves(p, b, scale), ink, veil, Over::of(p, hover))
            })
        },
        |b, (s, waves, ink, veil, over), window, cx| {
            let (x, y, w, h) = flat(b);
            let of = s.shots.len();
            paint_shots(s.shots, over.view, b, window);
            if veil > 0.0 {
                let all = rect(x, y, w - GUTTER, h);
                window.paint_quad(fill(all, theme::back().opacity(veil)));
            }
            paint_waves(&waves, over.view, &ink, b, window, cx);
            channels(of, x + GUTTER, b, window, cx);
            let tall = h / of.max(1) as f32;
            for ch in 0..of {
                let lane = (x, y + tall * ch as f32, tall);
                scale_hz(lane, (s.nyquist, s.log), theme::ink(), window, cx);
            }
            over.paint(b, window);
            over.names(b, window, cx);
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
    (nyquist, log): (f32, bool),
    colour: Hsla,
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
        window.paint_quad(fill(rect(x, y, 4.0, 1.0), colour));
        label(hertz(hz), (x + 9.0, y), colour, window, cx);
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
            let colour = theme::of(p.drawing.wave);
            let w = (f32::from(b.size.width) - GUTTER).max(1.0);
            let Some(live) = &p.live else {
                return (Vec::new(), 24_000.0, colour);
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
            (points, nyquist, colour)
        },
        |b, (points, nyquist, colour), window, cx| {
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
                (body, colour.opacity(0.25)),
                (peak, theme::dim()),
                (edge, colour),
            ] {
                if let Ok(path) = path.build() {
                    window.paint_path(path, colour);
                }
            }
        },
    )
    .size_full()
}

// ---- equaliser -----------------------------------------------------------------

/// How far from a point it is still taken.
const REACH: f32 = 14.0;

/// Across, 0 to 1.
fn eq_x(hz: f64) -> f32 {
    ((hz / EQ_HZ.0).ln() / (EQ_HZ.1 / EQ_HZ.0).ln()) as f32
}

/// Down, 0 to 1.
fn eq_y(db: f64) -> f32 {
    0.5 - (db.clamp(-EQ_DB, EQ_DB) / EQ_DB) as f32 / 2.0
}

/// Where a band's point is. The cuts stay on the line.
fn point_of(band: &Band, b: Bounds<Pixels>) -> (f32, f32) {
    let (x, y, w, h) = flat(b);
    let db = if is_cut(band.kind) { 0.0 } else { band.db };
    (x + w * eq_x(band.hz), y + h * eq_y(db))
}

/// Frequency and level under the pointer.
pub fn eq_at(b: Bounds<Pixels>, (px, py): (f32, f32)) -> (f64, f64) {
    let (x, y, w, h) = flat(b);
    let across = f64::from(((px - x) / w.max(1.0)).clamp(0.0, 1.0));
    let down = f64::from(((py - y) / h.max(1.0)).clamp(0.0, 1.0));
    let hz = EQ_HZ.0 * (EQ_HZ.1 / EQ_HZ.0).powf(across);
    (hz, (1.0 - down * 2.0) * EQ_DB)
}

/// The band whose point is under the pointer, from 0, and how far from its
/// middle it was taken.
pub fn eq_hit(
    bands: &[Band],
    b: Bounds<Pixels>,
    (px, py): (f32, f32),
) -> Option<(usize, (f32, f32))> {
    let far = |(dx, dy): (f32, f32)| dx.hypot(dy);
    let all = bands.iter().enumerate().map(|(i, band)| {
        let (x, y) = point_of(band, b);
        (i, (px - x, py - y))
    });
    all.filter(|(_, d)| far(*d) <= REACH)
        .min_by(|a, b| far(a.1).total_cmp(&far(b.1)))
}

/// What the equaliser does to each frequency, with a point for each band.
pub fn equaliser(bands: Vec<Band>, chosen: usize, rate: f64, lane: Lane) -> impl IntoElement {
    canvas(
        move |b, _, _| lane.set(b),
        move |b, (), window, cx| {
            let (x, y, w, h) = flat(b);
            window.paint_quad(fill(b, theme::back()).corner_radii(px(6.0)));
            for hz in [100.0, 1000.0, 10_000.0] {
                let at = x + w * eq_x(hz);
                window.paint_quad(fill(rect(at, y, 1.0, h), theme::grid(false)));
                let name = hertz(hz as f32);
                label(name, (at + 3.0, y + h - 9.0), theme::dim(), window, cx);
            }
            for db in [12.0, 0.0, -12.0] {
                let at = y + h * eq_y(db);
                window.paint_quad(fill(rect(x, at, w, 1.0), theme::grid(db == 0.0)));
                if db != 0.0 {
                    let name = format!("{db:+.0}").replace('-', "−");
                    label(name, (x + 4.0, at), theme::dim(), window, cx);
                }
            }
            // Over half the sample rate there is no sound to draw a curve for.
            let end = w * eq_x((rate * 0.48).min(EQ_HZ.1));
            let mid = y + h / 2.0;
            let mut curve = PathBuilder::stroke(px(2.0));
            let mut body = PathBuilder::fill();
            body.move_to(point(px(x), px(mid)));
            for i in 0..=(end / 2.0) as usize {
                let right = i as f32 * 2.0;
                let hz = EQ_HZ.0 * (EQ_HZ.1 / EQ_HZ.0).powf(f64::from(right / w));
                let at = point(
                    px(x + right),
                    px(y + h * eq_y(eq_response_db(&bands, rate, hz))),
                );
                if i == 0 {
                    curve.move_to(at);
                } else {
                    curve.line_to(at);
                }
                body.line_to(at);
            }
            body.line_to(point(px(x + end), px(mid)));
            body.close();
            for (path, colour) in [
                (body, theme::accent().opacity(0.15)),
                (curve, theme::accent()),
            ] {
                if let Ok(path) = path.build() {
                    window.paint_path(path, colour);
                }
            }
            for (i, band) in bands.iter().enumerate() {
                let (at, up) = point_of(band, b);
                let (r, colour) = match i == chosen {
                    true => (9.0, theme::ink()),
                    false => (7.5, theme::accent()),
                };
                let dot = rect(at - r, up - r, r * 2.0, r * 2.0);
                window.paint_quad(fill(dot, colour).corner_radii(px(r)));
                let name = (i + 1).to_string();
                let from = at - name.len() as f32 * LETTER / 2.0;
                label(name, (from, up), theme::on_accent(), window, cx);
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

/// How tall the cap of a fader is.
pub const CAP: f32 = 24.0;

/// From the top of a strip `h` tall, for a level or a volume.
fn strip_y(db: f32, h: f32) -> f32 {
    let (low, high) = VOLUME;
    h * (1.0 - ((db - low) / (high - low)).clamp(0.0, 1.0))
}

/// Where a fader and its meter go: the cap never leaves them.
fn strip(b: Bounds<Pixels>) -> (f32, f32, f32, f32) {
    let (x, y, w, h) = flat(b);
    (x, y + CAP / 2.0, w, (h - CAP).max(1.0))
}

/// A volume, up and down, and the decibels beside it, that are the meter's too.
pub fn fader(db: f32, colour: Hsla, lane: Lane) -> impl IntoElement {
    canvas(
        move |b, _, _| {
            let (x, y, w, h) = strip(b);
            lane.set(rect(x, y, w, h));
        },
        move |b, (), window, cx| {
            let (x, y, w, h) = strip(b);
            let mid = (x + (w - 26.0) / 2.0).round();
            for (at, says) in [
                (12.0, "12"),
                (6.0, "6"),
                (0.0, "0"),
                (-6.0, "6"),
                (-12.0, "12"),
                (-18.0, "18"),
                (-24.0, "24"),
                (-36.0, "36"),
                (-48.0, "48"),
                (-60.0, "∞"),
            ] {
                let y = y + strip_y(at, h);
                let ink = if at == 0.0 {
                    theme::soft()
                } else {
                    theme::dim()
                };
                let tick = theme::ink().opacity(if at == 0.0 { 0.5 } else { 0.16 });
                window.paint_quad(fill(rect(mid - 18.0, y - 0.5, 36.0, 1.0), tick));
                let wide = says.chars().count() as f32 * LETTER;
                label(says, (x + w - 2.0 - wide, y), ink, window, cx);
            }
            let slot = rect(mid - 2.5, y - 4.0, 5.0, h + 8.0);
            window.paint_quad(fill(slot, theme::back()).corner_radii(px(2.5)));
            let at = y + strip_y(db, h);
            let under = rect(mid - 1.0, at, 2.0, y + h - at);
            window.paint_quad(fill(under, colour));
            let cap = rect(mid - 18.0, at - CAP / 2.0, 36.0, CAP);
            window.paint_quad(fill(cap, theme::soft()).corner_radii(px(4.0)));
            let face = rect(mid - 17.0, at - CAP / 2.0 + 1.0, 34.0, CAP - 2.0);
            window.paint_quad(fill(face, theme::hover()).corner_radii(px(3.0)));
            window.paint_quad(fill(rect(mid - 17.0, at - 1.0, 34.0, 2.0), theme::ink()));
        },
    )
    .size_full()
}

/// How loud it is beside its fader, left and right, with a line where it just was.
pub fn levels(l: Level) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let (x, y, w, h) = strip(b);
            let wide = (w - 2.0) / 2.0;
            for (i, (now, held)) in l.now.into_iter().zip(l.held).enumerate() {
                let x = x + i as f32 * (wide + 2.0);
                window.paint_quad(fill(rect(x, y, wide, h), theme::back()));
                for (from, to, colour) in [
                    (VOLUME.0, -12.0, theme::good()),
                    (-12.0, 0.0, theme::warn()),
                    (0.0, VOLUME.1, theme::red()),
                ] {
                    let part = |db: f32| y + strip_y(db.clamp(from, to), h);
                    let (top, low) = (part(amp_to_db(now)), part(from));
                    // Faint, where it could be.
                    let all = rect(x, part(to), wide, low - part(to));
                    window.paint_quad(fill(all, colour.opacity(0.07)));
                    if low > top {
                        window.paint_quad(fill(rect(x, top, wide, low - top), colour));
                    }
                    let held = amp_to_db(held);
                    if held > from && held <= to {
                        let line = rect(x, y + strip_y(held, h), wide, 1.5);
                        window.paint_quad(fill(line, colour));
                    }
                }
            }
        },
    )
    .size_full()
}

/// Between left and right, from the middle.
pub fn pan(to: f32, colour: Hsla, lane: Lane) -> impl IntoElement {
    canvas(
        move |b, _, _| lane.set(b),
        move |b, (), window, _| {
            let (x, y, w, h) = flat(b);
            window.paint_quad(fill(b, theme::back()).corner_radii(px(4.0)));
            let mid = x + w / 2.0;
            let at = (mid + to * w / 2.0).clamp(x + 1.0, x + w - 1.0);
            let from = rect(at.min(mid), y + 1.0, (at - mid).abs(), h - 2.0);
            window.paint_quad(fill(from, colour.opacity(0.35)));
            window.paint_quad(fill(rect(at - 1.0, y + 1.0, 2.0, h - 2.0), colour));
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
    fn a_point_of_the_equaliser_is_where_it_was_put() {
        let b = rect(10.0, 20.0, 260.0, 130.0);
        let (hz, db) = eq_at(b, (100.0, 40.0));
        let band = Band {
            kind: auriscope::effects::BandKind::Bell,
            hz,
            db,
            q: 1.0,
        };
        let (x, y) = point_of(&band, b);
        assert!((x - 100.0).abs() < 0.01 && (y - 40.0).abs() < 0.01);
        let bands = [band];
        let hit = eq_hit(&bands, b, (103.0, 40.0)).unwrap();
        assert!(hit.0 == 0 && (hit.1.0 - 3.0).abs() < 0.01);
        assert!(eq_hit(&bands, b, (130.0, 40.0)).is_none());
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
