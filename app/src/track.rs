//! The Studio's track, drawn: the ruler, the markers with their names, the
//! sound of each, and what is being recorded.

use auriscope::analysis::pyramid::Bin;
use auriscope::session::Status;
use gpui_kit::{
    App, Bounds, ContentMask, Entity, Hsla, IntoElement, PathBuilder, Pixels, Point, Styled,
    Window, canvas, fill, point, px,
};

use crate::model::View;
use crate::studio::{BIN_SECS, Clip, Grip, Phase, RATE, Studio};
use crate::views::{GUTTER, Lane, flat, frame_x, label, rect, times, x_frame};
use crate::{text, theme};

pub const RULER: f32 = 26.0;
pub const MARKS: f32 = 30.0;
/// From the top of the sound to the dots of the fades.
const DOTS: f32 = 8.0;
/// As loud as this somebody is speaking.
const ONSET: f32 = 0.03;
/// How near to an edge is on it.
const NEAR: f32 = 7.0;

/// One marker, ready to be painted.
struct Mark {
    from: f32,
    to: f32,
    name: String,
    colour: Hsla,
    current: bool,
    pieces: Vec<Drawn>,
}

struct Drawn {
    from: f32,
    to: f32,
    fade_in: f32,
    fade_out: f32,
    chosen: bool,
    /// One for each pixel, from here on.
    at: f32,
    bins: Vec<(f32, f32, f32)>,
}

struct Live {
    from: f32,
    to: f32,
    bins: Vec<(f32, f32)>,
    min: Option<f32>,
    max: Option<f32>,
    recording: bool,
    name: String,
    limits: (Option<f64>, Option<f64>),
}

struct Scene {
    view: View,
    marks: Vec<Mark>,
    live: Option<Live>,
    selection: Option<(f32, f32)>,
    head: f32,
}

/// Seconds of the track under the pointer.
pub fn time_at(view: View, lane: Bounds<Pixels>, x: Pixels) -> f64 {
    x_frame(view, lane, x) / RATE
}

/// Seconds that this many pixels are.
pub fn secs(view: View, lane: Bounds<Pixels>, pixels: f32) -> f64 {
    let wide = f64::from(f32::from(lane.size.width) - GUTTER).max(1.0);
    view.len() / RATE / wide * f64::from(pixels)
}

/// What the pointer would take hold of: which piece of the current marker, and
/// where.
pub fn grip(s: &Studio, lane: Bounds<Pixels>, at: Point<Pixels>) -> Option<(usize, Grip)> {
    let clip = s.clip()?;
    let (x, y, w, _) = flat(lane);
    let w = w - GUTTER;
    let (px_x, px_y) = (f32::from(at.x), f32::from(at.y));
    if px_y < y + RULER + MARKS || px_x > x + w {
        return None;
    }
    let place = |t: f64| frame_x(s.view, x, w, (clip.base + t) * RATE);
    let near = |t: f64, by: f32| (place(t) - px_x).abs() <= by;
    let pieces = &clip.edit.pieces;
    if let Some(p) = pieces.get(s.piece)
        && px_y < y + RULER + MARKS + DOTS * 2.5
    {
        if near(p.at + p.fade_in, NEAR + 2.0) {
            return Some((s.piece, Grip::FadeIn));
        }
        if near(p.end() - p.fade_out, NEAR + 2.0) {
            return Some((s.piece, Grip::FadeOut));
        }
    }
    let t = time_at(s.view, lane, at.x) - clip.base;
    // The nearer edge, when two pieces touch.
    let edges = pieces.iter().enumerate().flat_map(|(i, p)| {
        let inside = t >= p.at && t <= p.end();
        [
            (i, Grip::From, p.at, inside),
            (i, Grip::To, p.end(), inside),
        ]
    });
    let hit = edges
        .filter(|e| near(e.2, NEAR))
        .max_by_key(|e| e.3)
        .map(|e| (e.0, e.1));
    hit.or_else(|| {
        let i = clip.edit.piece_at(t)?;
        (pieces.len() > 1).then(|| (i, Grip::Body(t - pieces[i].at)))
    })
}

fn sound(clip: &Clip, view: View, (x, w): (f32, f32), chosen: Option<usize>) -> Vec<Drawn> {
    let place = |t: f64| frame_x(view, x, w, (clip.base + t) * RATE);
    let audio = &clip.sound.audio;
    let rate = f64::from(audio.sample_rate());
    let secs = view.len() / RATE / f64::from(w.max(1.0));
    let pieces = clip.edit.pieces.iter().enumerate();
    pieces
        .filter_map(|(i, p)| {
            let (from, to) = (place(p.at), place(p.end()));
            let (l, r) = (from.max(x), to.min(x + w));
            if r <= l {
                return None;
            }
            let columns = (r - l).ceil().max(1.0) as usize;
            // From the pixel back to the time of the recording.
            let into = |px: f32| p.from + f64::from(px - from) * secs;
            let (a, b) = (into(l) * rate, into(l + columns as f32) * rate);
            let mut bins = vec![(0.0f32, 0.0f32, 0.0f32); columns];
            for (ch, samples) in audio.channels.iter().enumerate() {
                let end = b.min(samples.len() as f64);
                let part = ((end - a) / (b - a)).clamp(0.0, 1.0);
                let n = (columns as f64 * part).round().max(1.0) as usize;
                let of: Vec<Bin> = clip
                    .sound
                    .pyramid
                    .query(ch, samples, a, end.max(a + 1.0), n);
                for (o, b) in bins.iter_mut().zip(of) {
                    *o = (o.0.min(b.min), o.1.max(b.max), o.2.max(b.rms));
                }
            }
            for (k, b) in bins.iter_mut().enumerate() {
                let t = p.at + f64::from(l + k as f32 - from) * secs;
                let gain = p.gain() * p.fade(t);
                *b = (b.0 * gain, b.1 * gain, b.2 * gain);
            }
            Some(Drawn {
                from,
                to,
                fade_in: place(p.at + p.fade_in),
                fade_out: place(p.end() - p.fade_out),
                chosen: chosen == Some(i),
                at: l,
                bins,
            })
        })
        .collect()
}

fn scene(s: &Studio, b: Bounds<Pixels>) -> Option<Scene> {
    let session = s.session.as_ref()?;
    let (x, _, w, _) = flat(b);
    let w = w - GUTTER;
    let view = s.view;
    let place = |t: f64| frame_x(view, x, w, t * RATE);
    let seen = |from: f32, to: f32| to > x && from < x + w;
    let marks = s.clips.iter().filter_map(|c| {
        let (from, to) = (place(c.start()), place(c.end()));
        if !seen(from, to) {
            return None;
        }
        let current = c.slot == s.cur;
        let colour = match session.report.lines[c.slot].status {
            _ if current => theme::accent(),
            Status::Kept => theme::good(),
            Status::Waiting if s.led() => theme::warn(),
            Status::Waiting => theme::good(),
            Status::Skipped => theme::dim(),
        };
        Some(Mark {
            from,
            to,
            name: session.slots[c.slot].id.clone(),
            colour,
            current,
            pieces: sound(c, view, (x, w), current.then_some(s.piece)),
        })
    });
    let marks = marks.collect();
    let recording = !matches!(s.phase, Phase::Idle | Phase::Testing(_));
    let live = s.room.map(|r| {
        let slot = &session.slots[s.cur];
        let long = match s.phase {
            Phase::Recording { .. } => s.live_secs(),
            _ => r.long,
        };
        let (from, to) = (place(r.at), place(r.at + long));
        let columns = (to.min(x + w) - from).max(0.0) as usize;
        let per = view.len() / RATE / f64::from(w.max(1.0)) / BIN_SECS;
        let bins = (0..columns).map(|i| {
            let a = (i as f64 * per) as usize;
            let b = ((i + 1) as f64 * per).ceil() as usize;
            let of = s.live.get(a..b.clamp(a + 1, s.live.len().max(a + 1)));
            of.unwrap_or_default()
                .iter()
                .fold((0.0f32, 0.0f32), |(l, h), v| (l.min(v.0), h.max(v.1)))
        });
        // The limits are the voice's: counted from the first sound.
        let onset = s.live.iter().position(|(a, b)| b.max(-a) > ONSET);
        let voice = r.at + onset.map_or(0.0, |i| i as f64 * BIN_SECS);
        Live {
            from,
            to,
            bins: bins.collect(),
            min: slot.min_secs.map(|m| place(voice + m)),
            max: slot.max_secs.map(|m| place(voice + m)),
            recording,
            name: slot.id.clone(),
            limits: (slot.min_secs, slot.max_secs),
        }
    });
    Some(Scene {
        view,
        marks,
        live,
        selection: s.selection.map(|(a, b)| (place(a), place(b))),
        head: place(s.head),
    })
}

/// The part that is inside the lane.
fn bar(l: f32, r: f32, (x, w): (f32, f32), y: f32, h: f32) -> Bounds<Pixels> {
    let (l, r) = (l.clamp(x, x + w), r.clamp(x, x + w));
    rect(l, y, (r - l).max(0.0), h)
}

fn dashed(at: f32, y: f32, h: f32, window: &mut Window) {
    let mut to = 0.0;
    while to < h {
        window.paint_quad(fill(
            rect(at, y + to, 1.0, 4.0f32.min(h - to)),
            theme::good(),
        ));
        to += 8.0;
    }
}

fn name_tag(name: &str, colour: Hsla, area: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let (x, y, _, h) = flat(area);
    window.with_content_mask(Some(ContentMask { bounds: area }), |window| {
        label(name.to_owned(), (x + 7.0, y + h / 2.0), colour, window, cx);
    });
}

pub fn track(studio: &Entity<Studio>, lane: Lane) -> impl IntoElement + use<> {
    let studio = studio.clone();
    canvas(
        move |b, _, cx| {
            lane.set(b);
            scene(studio.read(cx), b)
        },
        |b, scene, window, cx| {
            let Some(scene) = scene else { return };
            let (x, y, w, h) = flat(b);
            let w = w - GUTTER;
            let lane = (x, w);
            let top = y + RULER + MARKS;
            let tall = y + h - top;
            let (mid, half) = (top + tall / 2.0, (tall / 2.0 - 16.0).max(4.0));
            window.paint_quad(fill(rect(x, y, w + GUTTER, RULER + MARKS), theme::panel()));
            let of = |y: f32, h: f32| rect(x, y, w + GUTTER, h);
            times(scene.view, RATE, of(y, RULER), true, window, cx);
            times(scene.view, RATE, of(top, tall), false, window, cx);
            window.paint_quad(fill(rect(x, mid, w, 1.0), theme::grid(true)));

            for m in &scene.marks {
                let head = bar(m.from, m.to, lane, y + RULER + 4.0, 22.0);
                let back = match m.current {
                    true => m.colour,
                    false => m.colour.opacity(0.22),
                };
                window.paint_quad(fill(head, back).corner_radii(px(4.0)));
                let ink = if m.current {
                    theme::on_accent()
                } else {
                    theme::ink()
                };
                name_tag(&m.name, ink, head, window, cx);
                for p in &m.pieces {
                    let shade = if p.chosen { 0.12 } else { 0.07 };
                    let area = bar(p.from, p.to, lane, top, tall);
                    window.paint_quad(fill(area, m.colour.opacity(shade)));
                    for (i, (min, max, rms)) in p.bins.iter().enumerate() {
                        let at = p.at + i as f32;
                        let (up, down) = (max.min(1.0) * half, min.max(-1.0) * half);
                        let all = rect(at, mid - up, 1.0, (up - down).max(1.0));
                        window.paint_quad(fill(all, theme::accent()));
                        let body = rms.min(*max).min(1.0) * half;
                        if body > 0.5 {
                            let all = rect(at, mid - body, 1.0, body * 2.0);
                            window.paint_quad(fill(all, theme::accent_soft()));
                        }
                    }
                }
                if m.current {
                    handles(m, lane, (top, tall), window);
                }
            }
            if let Some(l) = &scene.live {
                live(l, lane, (y, h), (mid, half), window, cx);
            }
            if let Some((a, b)) = scene.selection {
                window.paint_quad(fill(bar(a, b, lane, top, tall), theme::selection()));
                for e in [a, b] {
                    if (x..=x + w).contains(&e) {
                        window.paint_quad(fill(rect(e.round(), top, 1.0, tall), theme::ink()));
                    }
                }
            }
            if (x..=x + w).contains(&scene.head) {
                let line = rect(scene.head - 0.75, y, 1.5, h);
                window.paint_quad(fill(line, theme::red()));
            }
        },
    )
    .size_full()
}

/// The white edges, and the yellow lines of the fades.
fn handles(m: &Mark, (x, w): (f32, f32), (top, tall): (f32, f32), window: &mut Window) {
    let inside = |at: f32| (x..=x + w).contains(&at);
    let mid = top + tall / 2.0;
    for p in &m.pieces {
        for at in [p.from, p.to] {
            if !inside(at) {
                continue;
            }
            let ink = theme::ink().opacity(if p.chosen { 1.0 } else { 0.45 });
            window.paint_quad(fill(rect(at - 1.0, top, 2.0, tall), ink));
            let grip = rect(at - 4.0, mid - 18.0, 8.0, 36.0);
            window.paint_quad(fill(grip, ink).corner_radii(px(4.0)));
        }
        if !p.chosen {
            continue;
        }
        for (low, high) in [(p.from, p.fade_in), (p.to, p.fade_out)] {
            if !inside(high) {
                continue;
            }
            let mut path = PathBuilder::stroke(px(1.5));
            path.move_to(point(px(low.clamp(x, x + w)), px(top + tall)));
            path.line_to(point(px(high), px(top + DOTS)));
            if let Ok(path) = path.build() {
                window.paint_path(path, theme::warn());
            }
            let dot = rect(high - 5.0, top + DOTS - 5.0, 10.0, 10.0);
            window.paint_quad(fill(dot, theme::warn()).corner_radii(px(5.0)));
        }
    }
}

/// The line that has no recording on the track: room for it, or it growing.
fn live(
    l: &Live,
    lane: (f32, f32),
    (y, h): (f32, f32),
    (mid, half): (f32, f32),
    window: &mut Window,
    cx: &mut App,
) {
    let (x, w) = lane;
    let top = y + RULER + MARKS;
    let head = bar(l.from, l.to, lane, y + RULER + 4.0, 22.0);
    if l.recording {
        window.paint_quad(fill(head, theme::red()).corner_radii(px(4.0)));
        let area = bar(l.from, l.to, lane, top, y + h - top);
        window.paint_quad(fill(area, theme::red().opacity(0.08)));
        name_tag(&l.name, theme::on_accent(), head, window, cx);
        for (i, (min, max)) in l.bins.iter().enumerate() {
            let at = l.from + i as f32;
            if at < x {
                continue;
            }
            let (up, down) = (max.min(1.0) * half, min.max(-1.0) * half);
            let all = rect(at, mid - up, 1.0, (up - down).max(1.0));
            window.paint_quad(fill(all, theme::red()));
            let body = rect(at, mid - up * 0.4, 1.0, (up - down) * 0.4);
            window.paint_quad(fill(body, theme::red_soft()));
        }
    } else {
        let edge = gpui_kit::outline(head, theme::dim(), gpui_kit::BorderStyle::Dashed);
        window.paint_quad(edge.corner_radii(px(4.0)));
        name_tag(&l.name, theme::soft(), head, window, cx);
    }
    let end = l.max.or(l.min.map(|_| x + w));
    if let Some(end) = end {
        let from = l.min.unwrap_or(l.from);
        let zone = bar(from, end, lane, y + RULER, h - RULER);
        window.paint_quad(fill(zone, theme::good().opacity(0.10)));
        for at in [l.min, l.max].into_iter().flatten() {
            if (x..=x + w).contains(&at) {
                dashed(at, y + RULER, h - RULER, window);
            }
        }
        if (x..x + w).contains(&from) {
            let mut line = y + h - 38.0;
            let good = theme::good();
            label(text::END_HERE, (from + 8.0, line - 15.0), good, window, cx);
            for (name, v) in [("min", l.limits.0), ("max", l.limits.1)] {
                if let Some(v) = v {
                    let s = format!("{name} {v:.1}");
                    label(s, (from + 8.0, line), good, window, cx);
                    line += 15.0;
                }
            }
        }
    }
}
