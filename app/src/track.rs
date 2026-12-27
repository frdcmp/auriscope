//! The Studio's timeline, drawn: the ruler, the markers, a lane for each track, the clips
//! with their names and their sound, and what is being recorded.

use auriscope::analysis::pyramid::Bin;
use auriscope::project::GAP;
use gpui_kit::{
    App, Bounds, ContentMask, Entity, Hsla, IntoElement, PathBuilder, Pixels, Point, Styled,
    Window, canvas, fill, point, px,
};

use crate::control::rgb;
use crate::model::View;
use crate::studio::{BIN_SECS, Clip, Grip, Phase, RATE, Studio};
use crate::views::{GUTTER, Lane, flat, frame_x, label, rect, times, x_frame};

use crate::{text, theme};

pub const RULER: f32 = 28.0;
/// The track of the markers, under it: always there, over the others.
pub const FLAGS: f32 = 50.0;
/// Its first line, the names; what they say is under them.
const FLAG_NAME: f32 = 20.0;
/// Over the lanes.
const TOP: f32 = RULER + FLAGS;
/// Of a clip, over its sound.
const NAME: f32 = 20.0;
/// Between a lane's edge and its clips.
const AIR: f32 = 3.0;
/// How tall a lane may be.
const LANE: (f32, f32) = (92.0, 240.0);
/// From the top of the sound to the dots of the fades.
const DOTS: f32 = 8.0;
/// Of a file that does not say how long it is.
const UNSAID: f32 = 140.0;
/// How wide a letter of a label is.
const LETTER: f32 = 6.8;
/// How near to an edge is on it.
const NEAR: f32 = 7.0;

/// How tall each lane is in this much room, and how much of them there is to
/// scroll.
pub fn lanes(space: f32, of: usize) -> (f32, f32) {
    let room = (space - TOP).max(1.0);
    let of = of.max(1) as f32;
    let high = (room / of).clamp(LANE.0, LANE.1);
    (high, (high * of - room).max(0.0))
}

/// From the top of the timeline to the names of the markers, and to a lane.
pub fn flag_top() -> f32 {
    RULER
}

pub fn lane_top(s: &Studio, b: Bounds<Pixels>, lane: usize) -> f32 {
    let of = s.project().map_or(1, |p| p.tracks.len());
    let (high, _) = lanes(f32::from(b.size.height), of);
    TOP + high * lane as f32 - s.scroll
}

/// From its left edge to a time, in pixels.
pub fn x_of(view: View, b: Bounds<Pixels>, t: f64) -> f32 {
    let (x, _, w, _) = flat(b);
    frame_x(view, x, w - GUTTER, t * RATE) - x
}

/// The track under the pointer.
pub fn lane_at(s: &Studio, b: Bounds<Pixels>, y: Pixels) -> Option<usize> {
    let of = s.project()?.tracks.len();
    let (high, _) = lanes(f32::from(b.size.height), of);
    let down = f32::from(y - b.origin.y) - TOP;
    let lane = ((down + s.scroll) / high) as usize;
    (down >= 0.0 && lane < of).then_some(lane)
}

/// What the pointer would take hold of, of a marker.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Edge {
    From,
    To,
    /// All of it, this far from its start.
    Body(f64),
}

/// The marker under the pointer, on their strip.
pub fn flag_at(s: &Studio, b: Bounds<Pixels>, at: Point<Pixels>) -> Option<(usize, Edge)> {
    let (x, y, w, _) = flat(b);
    let (px_x, down) = (f32::from(at.x), f32::from(at.y) - y);
    if !(RULER..TOP).contains(&down) {
        return None;
    }
    let place = |t: f64| frame_x(s.view, x, w - GUTTER, t * RATE);
    let markers = &s.project()?.markers;
    let on = |(i, m): (usize, &auriscope::project::Marker)| {
        let (from, to) = (place(m.start), place(m.end));
        // A narrow one can still be moved.
        let near = NEAR.min((to - from) / 4.0);
        let edge = match px_x {
            at if (at - from).abs() <= near => Edge::From,
            at if (at - to).abs() <= near => Edge::To,
            at if at > from && at < to => Edge::Body(time_at(s.view, b, px(at)) - m.start),
            _ => return None,
        };
        Some((i, edge))
    };
    let hits = markers.iter().enumerate().filter_map(on);
    hits.max_by_key(|(i, _)| (Some(*i) == s.mark, *i))
}

/// A marker on its strip.
struct Flag {
    from: f32,
    to: f32,
    name: String,
    /// What is said in it, or how long it is.
    says: String,
    lane: Option<usize>,
    colour: Hsla,
    status: Option<Hsla>,
    current: bool,
}

/// A clip, ready to be painted.
struct Mark {
    lane: usize,
    from: f32,
    to: f32,
    name: String,
    /// Its own rate, when it is not the project's.
    rate: Option<String>,
    colour: Hsla,
    current: bool,
    quiet: bool,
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
    lane: usize,
    from: f32,
    to: f32,
    bins: Vec<(f32, f32)>,
    recording: bool,
    name: String,
}

/// A file that is still held over the tracks.
struct Landed {
    lane: usize,
    from: f32,
    to: f32,
    name: String,
    colour: Hsla,
}

struct Scene {
    view: View,
    of: usize,
    high: f32,
    scroll: f32,
    track: usize,
    flags: Vec<Flag>,
    marks: Vec<Mark>,
    live: Option<Live>,
    landing: Vec<Landed>,
    selection: Option<(f32, f32)>,
    head: f32,
}

/// Seconds of the timeline under the pointer.
pub fn time_at(view: View, lane: Bounds<Pixels>, x: Pixels) -> f64 {
    x_frame(view, lane, x) / RATE
}

/// Seconds that this many pixels are.
pub fn secs(view: View, lane: Bounds<Pixels>, pixels: f32) -> f64 {
    let wide = f64::from(f32::from(lane.size.width) - GUTTER).max(1.0);
    view.len() / RATE / wide * f64::from(pixels)
}

/// What the pointer would take hold of.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Hold {
    /// All of it, by its name or where it is a single piece.
    Clip,
    Piece(usize, Grip),
}

/// A clip, by its place in the list of what is seen, and what of it.
pub fn hold(s: &Studio, b: Bounds<Pixels>, at: Point<Pixels>) -> Option<(usize, Hold)> {
    let track = lane_at(s, b, at.y)?;
    let (x, y, w, h) = flat(b);
    let w = w - GUTTER;
    let (px_x, px_y) = (f32::from(at.x), f32::from(at.y));
    if px_x > x + w {
        return None;
    }
    let (high, _) = lanes(h, s.project()?.tracks.len());
    let down = px_y - (y + TOP + high * track as f32 - s.scroll) - AIR;
    let t = time_at(s.view, b, at.x);
    let on = |c: &Clip| -> Option<Hold> {
        let place = |t: f64| frame_x(s.view, x, w, c.place(t) * RATE);
        let near = |t: f64, by: f32| (place(t) - px_x).abs() <= by;
        let inside = t >= c.start() && t <= c.end();
        if down < NAME {
            return inside.then_some(Hold::Clip);
        }
        let pieces = &c.edit.pieces;
        if Some(c.of) == s.cur
            && let Some(p) = pieces.get(s.piece)
            && down < NAME + DOTS * 2.5
        {
            if near(p.at + p.fade_in, NEAR + 2.0) {
                return Some(Hold::Piece(s.piece, Grip::FadeIn));
            }
            if near(p.end() - p.fade_out, NEAR + 2.0) {
                return Some(Hold::Piece(s.piece, Grip::FadeOut));
            }
        }
        let t = c.within(t);
        // The nearer edge, when two pieces touch.
        let edges = pieces.iter().enumerate().flat_map(|(i, p)| {
            let inside = t >= p.at && t <= p.end();
            [
                (i, Grip::From, p.at, inside),
                (i, Grip::To, p.end(), inside),
            ]
        });
        let edge = edges.filter(|e| near(e.2, NEAR)).max_by_key(|e| e.3);
        if let Some(e) = edge {
            return Some(Hold::Piece(e.0, e.1));
        }
        let i = c.edit.piece_at(t)?;
        Some(match pieces.len() {
            1 => Hold::Clip,
            _ => Hold::Piece(i, Grip::Body(t - pieces[i].at)),
        })
    };
    let here = s.clips.iter().enumerate().filter(|(_, c)| c.lane == track);
    let hits = here.filter_map(|(i, c)| Some((i, on(c)?)));
    // The chosen one is on top.
    hits.max_by_key(|(i, _)| (Some(s.clips[*i].of) == s.cur, *i))
}

/// As the project says it, or the program's own.
pub fn colour(track: Option<&auriscope::project::Track>) -> Hsla {
    let own = track.and_then(|t| rgb(&t.colour));
    own.map_or(theme::accent(), theme::of)
}

fn sound(clip: &Clip, view: View, (x, w): (f32, f32), chosen: Option<usize>) -> Vec<Drawn> {
    let place = |t: f64| frame_x(view, x, w, clip.place(t) * RATE);
    let audio = &clip.sound.audio;
    let rate = f64::from(audio.sample_rate());
    let secs = view.len() / RATE / f64::from(w.max(1.0)) / clip.times;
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
    let project = s.project()?;
    let (x, _, w, h) = flat(b);
    let w = w - GUTTER;
    let view = s.view;
    let place = |t: f64| frame_x(view, x, w, t * RATE);
    let seen = |from: f32, to: f32| to > x && from < x + w;
    let of = project.tracks.len();
    let (high, _) = lanes(h, of);
    let alone = project.tracks.iter().any(|t| t.solo);
    let mark = |c: &Clip| {
        let (from, to) = (place(c.start()), place(c.end()));
        if !seen(from, to) {
            return None;
        }
        let (sheet, track) = (&project.clips[c.of], &project.tracks[c.lane]);
        let current = Some(c.of) == s.cur;
        let own = c.sound.audio.sample_rate();
        Some(Mark {
            lane: c.lane,
            from,
            to,
            name: sheet.name.clone(),
            rate: (own != project.sample_rate).then(|| text::brought(own, project.sample_rate)),
            colour: colour(Some(track)),
            current,
            quiet: sheet.mute || if alone { !track.solo } else { track.mute },
            pieces: sound(c, view, (x, w), current.then_some(s.piece)),
        })
    };
    // The one that is being recorded again is not there meanwhile.
    let recording = !matches!(s.phase, Phase::Idle | Phase::Testing(_));
    let redone = s.room.filter(|_| recording).and_then(|r| r.of);
    let there = s.clips.iter().filter(|c| Some(c.of) != redone);
    let (top, under): (Vec<_>, Vec<_>) = there.partition(|c| Some(c.of) == s.cur);
    let marks = under.into_iter().chain(top).filter_map(mark).collect();
    let live = s.room.map(|r| {
        let sheet = r.marker.and_then(|i| project.markers.get(i));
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
        Live {
            lane: r.lane,
            from,
            to,
            bins: bins.collect(),
            recording,
            name: sheet.map_or(text::NEW_CLIP.into(), |c| c.id().to_owned()),
        }
    });
    let landing = s.landing.as_ref().map_or(Vec::new(), |l| {
        let mut at = l.at;
        let one = |(path, secs): (&std::path::PathBuf, &Option<f64>)| {
            let from = place(at);
            // It does not say how long it is: there is room for its name.
            let to = secs.map_or(from + UNSAID, |s| place(at + s));
            at += secs.unwrap_or(0.0) + GAP;
            Landed {
                lane: l.lane,
                from,
                to: to.max(from + 2.0),
                name: path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into(),
                colour: colour(project.tracks.get(l.lane)),
            }
        };
        l.paths.iter().zip(&l.secs).map(one).collect()
    });
    let flag = |(i, m): (usize, &auriscope::project::Marker)| {
        let (from, to) = (place(m.start), place(m.end));
        seen(from, to).then(|| Flag {
            from,
            to,
            name: m.id().to_owned(),
            says: match m.text.as_str() {
                "" => format!("{:.1} s", m.end - m.start),
                text => text.to_owned(),
            },
            lane: project.track(&m.track),
            colour: colour(project.track(&m.track).map(|t| &project.tracks[t])),
            status: m.is_line().then(|| recorded(project.clip_of(i).is_some())),
            current: Some(i) == s.mark,
        })
    };
    let mut flags: Vec<_> = project
        .markers
        .iter()
        .enumerate()
        .filter_map(flag)
        .collect();
    // The chosen one is on top.
    flags.sort_by_key(|f| f.current);
    Some(Scene {
        flags,
        view,
        of,
        high,
        scroll: s.scroll,
        track: s.track,
        marks,
        live,
        landing,
        selection: s.selection.map(|(a, b)| (place(a), place(b))),
        head: place(s.head),
    })
}

/// Of the dot of a line of the script.
pub fn recorded(yes: bool) -> Hsla {
    if yes { theme::good() } else { theme::dim() }
}

/// The part that is inside the lane.
fn bar(l: f32, r: f32, (x, w): (f32, f32), y: f32, h: f32) -> Bounds<Pixels> {
    let (l, r) = (l.clamp(x, x + w), r.clamp(x, x + w));
    rect(l, y, (r - l).max(0.0), h)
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
            // The names beside it are as tall as its lanes: they follow.
            if lane.get().size != b.size {
                let studio = studio.clone();
                cx.defer(move |cx| studio.update(cx, |_, cx| cx.notify()));
            }
            lane.set(b);
            scene(studio.read(cx), b)
        },
        |b, scene, window, cx| {
            let Some(scene) = scene else { return };
            let (x, y, w, h) = flat(b);
            let w = w - GUTTER;
            window.paint_quad(fill(rect(x, y, w + GUTTER, RULER), theme::panel()));
            let of = |y: f32, h: f32| rect(x, y, w + GUTTER, h);
            times(scene.view, RATE, of(y, RULER), true, window, cx);
            window.paint_quad(fill(of(y + RULER, FLAGS), theme::card()));
            for f in &scene.flags {
                flag(f, (x, w), y + RULER, window, cx);
            }
            let area = of(y + TOP, (h - TOP).max(0.0));
            window.with_content_mask(Some(ContentMask { bounds: area }), |window| {
                times(scene.view, RATE, area, false, window, cx);
                let top = |lane: usize| y + TOP + scene.high * lane as f32 - scene.scroll;
                for lane in 0..scene.of {
                    if lane == scene.track {
                        let all = of(top(lane), scene.high);
                        window.paint_quad(fill(all, theme::ink().opacity(0.025)));
                    }
                    let line = of(top(lane) + scene.high - 1.0, 1.0);
                    window.paint_quad(fill(line, theme::line()));
                }
                // On its own track: where it is to be recorded.
                let now = scene.flags.iter().find(|f| f.current);
                if let Some((f, lane)) = now.and_then(|f| Some((f, f.lane?))) {
                    let all = bar(f.from, f.to, (x, w), top(lane), scene.high);
                    window.paint_quad(fill(all, f.colour.opacity(0.10)));
                }
                let high = scene.high - AIR * 2.0;
                for m in &scene.marks {
                    clip(m, (x, w), (top(m.lane) + AIR, high), window, cx);
                }
                for l in &scene.landing {
                    landed(l, (x, w), (top(l.lane) + AIR, high), window, cx);
                }
                if let Some(l) = &scene.live {
                    live(l, (x, w), (top(l.lane) + AIR, high), window, cx);
                }
            });
            if let Some((a, b)) = scene.selection {
                let (top, tall) = (y + TOP, h - TOP);
                window.paint_quad(fill(bar(a, b, (x, w), top, tall), theme::selection()));
                for e in [a, b] {
                    if (x..=x + w).contains(&e) {
                        let edge = theme::ink().opacity(0.6);
                        window.paint_quad(fill(rect(e.round(), top, 1.0, tall), edge));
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

fn flag(f: &Flag, lane: (f32, f32), y: f32, window: &mut Window, cx: &mut App) {
    let all = bar(f.from + 0.5, f.to - 0.5, lane, y + 3.0, FLAGS - 6.0);
    let back = f.colour.opacity(if f.current { 1.0 } else { 0.28 });
    window.paint_quad(fill(all, theme::card()).corner_radii(px(4.0)));
    window.paint_quad(fill(all, back).corner_radii(px(4.0)));
    let ink = match f.current {
        true => theme::on_accent(),
        false => theme::ink(),
    };
    let (l, top, wide, _) = flat(all);
    let mut names = rect(l, top, wide, FLAG_NAME);
    if let Some(status) = f.status.filter(|_| wide > 16.0) {
        let mid = top + FLAG_NAME / 2.0;
        if f.current {
            let around = rect(l + 4.0, mid - 4.5, 9.0, 9.0);
            window.paint_quad(fill(around, theme::back()).corner_radii(px(4.5)));
        }
        let dot = rect(l + 5.0, mid - 3.5, 7.0, 7.0);
        window.paint_quad(fill(dot, status).corner_radii(px(3.5)));
        names = rect(l + 9.0, top, wide - 9.0, FLAG_NAME);
    }
    name_tag(&f.name, ink, names, window, cx);
    let says = rect(l, top + FLAG_NAME, wide, FLAG_NAME);
    name_tag(&f.says, ink.opacity(0.75), says, window, cx);
}

fn clip(m: &Mark, lane: (f32, f32), (y, h): (f32, f32), window: &mut Window, cx: &mut App) {
    let faint = if m.quiet { 0.35 } else { 1.0 };
    let colour = m.colour.opacity(faint);
    let (top, tall) = (y + NAME, h - NAME);
    let (mid, half) = (top + tall / 2.0, (tall / 2.0 - 4.0).max(4.0));
    let all = bar(m.from, m.to, lane, y, h);
    window.paint_quad(fill(all, theme::card()).corner_radii(px(5.0)));
    let head = bar(m.from, m.to, lane, y, NAME);
    let back = match m.current {
        true => colour,
        false => colour.opacity(0.32 * faint),
    };
    window.paint_quad(fill(head, back).corner_radii(px(5.0)));
    let ink = match m.current {
        true => theme::on_accent(),
        false => theme::ink().opacity(faint),
    };
    // At the right end, when there is room for both.
    let mut names = head;
    if let Some(rate) = &m.rate {
        let (l, _, wide, _) = flat(head);
        let long = rate.chars().count() as f32 * LETTER + 14.0;
        if wide > long + 30.0 {
            let at = rect(l + wide - long, y, long, NAME);
            name_tag(rate, ink.opacity(0.75), at, window, cx);
            names = rect(l, y, wide - long, NAME);
        }
    }
    name_tag(&m.name, ink, names, window, cx);
    for p in &m.pieces {
        let shade = if p.chosen { 0.16 } else { 0.09 };
        let area = bar(p.from, p.to, lane, top, tall);
        window.paint_quad(fill(area, m.colour.opacity(shade * faint)));
        for (i, (min, max, rms)) in p.bins.iter().enumerate() {
            let at = p.at + i as f32;
            let (up, down) = (max.min(1.0) * half, min.max(-1.0) * half);
            let all = rect(at, mid - up, 1.0, (up - down).max(1.0));
            window.paint_quad(fill(all, colour));
            let body = rms.min(*max).min(1.0) * half;
            if body > 0.5 {
                let all = rect(at, mid - body, 1.0, body * 2.0);
                window.paint_quad(fill(all, theme::ink().opacity(0.45 * faint)));
            }
        }
    }
    if m.current {
        let edge = gpui_kit::outline(all, theme::ink(), gpui_kit::BorderStyle::Solid);
        window.paint_quad(edge.corner_radii(px(5.0)));
        handles(m, lane, (top, tall), window);
    }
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
            let tall = (tall * 0.4).min(32.0);
            let grip = rect(at - 3.0, mid - tall / 2.0, 6.0, tall);
            window.paint_quad(fill(grip, ink).corner_radii(px(3.0)));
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

/// Room for a file, and its name.
fn landed(l: &Landed, lane: (f32, f32), (y, h): (f32, f32), window: &mut Window, cx: &mut App) {
    let all = bar(l.from, l.to, lane, y, h);
    window.paint_quad(fill(all, l.colour.opacity(0.18)).corner_radii(px(5.0)));
    let edge = gpui_kit::outline(all, l.colour, gpui_kit::BorderStyle::Dashed);
    window.paint_quad(edge.corner_radii(px(5.0)));
    name_tag(
        &l.name,
        theme::ink(),
        bar(l.from, l.to, lane, y, NAME),
        window,
        cx,
    );
}

/// What has no recording on the track yet: room for it, or it growing.
fn live(l: &Live, lane: (f32, f32), (y, h): (f32, f32), window: &mut Window, cx: &mut App) {
    let (x, _) = lane;
    let (top, tall) = (y + NAME, h - NAME);
    let (mid, half) = (top + tall / 2.0, (tall / 2.0 - 4.0).max(4.0));
    let head = bar(l.from, l.to, lane, y, NAME);
    if l.recording {
        window.paint_quad(fill(head, theme::red()).corner_radii(px(5.0)));
        let area = bar(l.from, l.to, lane, top, tall);
        window.paint_quad(fill(area, theme::red().opacity(0.10)));
        name_tag(&l.name, theme::ink(), head, window, cx);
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
        let all = bar(l.from, l.to, lane, y, h);
        let edge = gpui_kit::outline(all, theme::dim(), gpui_kit::BorderStyle::Dashed);
        window.paint_quad(edge.corner_radii(px(5.0)));
        name_tag(&l.name, theme::soft(), head, window, cx);
    }
}
