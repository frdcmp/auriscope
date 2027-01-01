//! The Studio's timeline, drawn: the ruler, the markers, a lane for each track, the clips
//! with their names and their sound, and what is being recorded.

use auriscope::analysis::pyramid::Bin;
use auriscope::project::{GAP, Loop, MASTER, Project, Rack, Track};
use auriscope::tempo::{Ruler, Tempo};
use gpui_kit::{
    App, Bounds, ContentMask, Entity, Hsla, IntoElement, PathBuilder, Pixels, Point, Styled,
    Window, canvas, fill, point, px,
};

use crate::control::rgb;
use crate::model::View;
use crate::studio::{BIN_SECS, Clip, Grip, Phase, RATE, Studio};
use crate::views::{GUTTER, Lane, SMALL, beats, flat, frame_x, label, rect, times, x_frame};

use crate::{keys, text, theme};

/// The name of a reference, over its sound.
const TITLE: f32 = 16.0;
pub const RULER: f32 = 36.0;
/// Over them, the parts of the song, if it has any.
pub const SECTIONS: f32 = 18.0;
/// The upper part of the times, where the loop is.
pub const LOOP: f32 = 11.0;
/// The strip of a track's markers, over its clips.
const FLAGS: f32 = 20.0;
/// What its lines are to sound like, under them: a part of the track, between
/// these two.
const REFERS: (f32, f32, f32) = (0.28, 40.0, 72.0);
/// How low a track with its references may be, and one with its markers.
const REFERRED: f32 = 128.0;
const FLAGGED: f32 = 60.0;
/// What its clips keep, however many rows of markers there are.
const KEPT: f32 = 40.0;
/// Markers that share less than this only touch.
const TOUCH: f64 = 1e-3;
/// Of a clip, over its sound: it is taken by it.
pub const NAME: f32 = 20.0;
/// Between a lane's edge and its clips.
const AIR: f32 = 3.0;
/// How tall a lane may be.
const LANE: (f32, f32) = (92.0, 240.0);
/// From under the name to the dots of the fades.
const DOTS: f32 = 8.0;
/// Of a file that does not say how long it is.
const UNSAID: f32 = 140.0;
/// How wide a letter of a label is.
const LETTER: f32 = 6.8;
/// How near to an edge is on it.
const NEAR: f32 = 7.0;

/// What is in a lane, each from its top on, and how tall. What there is no room
/// for, or is not there, is not tall at all.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Parts {
    pub flags: (f32, f32),
    /// How tall each row of the markers is.
    row: f32,
    pub clips: (f32, f32),
    pub refers: (f32, f32),
}

impl Parts {
    /// `rows`: of markers.
    fn new(high: f32, rows: usize, refers: bool) -> Self {
        let of = |yes: bool, tall: f32| if yes { tall } else { 0.0 };
        let (part, low, most) = REFERS;
        let under = (high * part).clamp(low, most);
        let under = of(refers && high >= REFERRED, under);
        let all = (rows as f32 * FLAGS).min(high - under - KEPT).max(FLAGS);
        let above = of(rows > 0 && high >= FLAGGED, all);
        Self {
            flags: (0.0, above),
            row: above / rows.max(1) as f32,
            clips: (above + AIR, high - above - under - AIR * 2.0),
            refers: (high - under, under),
        }
    }
}

/// Of a track.
pub fn parts(s: &Studio, lanes: &Lanes, lane: usize) -> Parts {
    let rows = lanes.rows.many.get(lane).copied().unwrap_or(0);
    Parts::new(lanes.high(lane), rows, refers(s, lane))
}

/// Markers over the same seconds of a track are one above the other: the first row
/// is next to the clips, and the chosen one is always on it.
#[derive(Default)]
struct Rows {
    /// Of each marker.
    of: Vec<usize>,
    /// How many each lane has.
    many: Vec<usize>,
}

impl Rows {
    fn new(p: &Project, chosen: Option<usize>) -> Self {
        let mut all: Vec<_> = p.markers.iter().enumerate().collect();
        all.sort_by(|a, b| a.1.start.total_cmp(&b.1.start));
        let mut of = vec![0; all.len()];
        // Where each row of a lane is free again.
        let mut ends: Vec<Vec<f64>> = vec![Vec::new(); p.tracks.len()];
        for (i, m) in all {
            let Some(lane) = p.track(&m.track) else {
                continue;
            };
            let ends = &mut ends[lane];
            let free = ends.iter().position(|end| *end <= m.start + TOUCH);
            of[i] = free.unwrap_or(ends.len());
            match free {
                Some(row) => ends[row] = m.end,
                None => ends.push(m.end),
            }
        }
        let many = ends.iter().map(Vec::len).collect();
        let mut rows = Self { of, many };
        if let Some(chosen) = chosen.filter(|c| *c < p.markers.len()) {
            rows.lower(p, chosen);
        }
        rows
    }

    /// To the first row: it changes places with those that are there, and they
    /// with those they would be over. There are as many rows as before.
    fn lower(&mut self, p: &Project, chosen: usize) {
        let row = self.of[chosen];
        if row == 0 {
            return;
        }
        let lane = p.track(&p.markers[chosen].track);
        let over = |a: usize, b: usize| {
            let (a, b) = (&p.markers[a], &p.markers[b]);
            a.start + TOUCH < b.end && b.start + TOUCH < a.end
        };
        let of = &self.of;
        let both = |i: &usize| of[*i] == 0 || of[*i] == row;
        let mut left: Vec<usize> = (0..of.len())
            .filter(|i| *i != chosen && both(i) && p.track(&p.markers[*i].track) == lane)
            .collect();
        let mut turned = vec![chosen];
        let mut next = 0;
        while let Some(&now) = turned.get(next) {
            next += 1;
            let (met, rest) = left.into_iter().partition(|i| over(now, *i));
            left = rest;
            turned.extend::<Vec<usize>>(met);
        }
        for i in turned {
            self.of[i] = row - self.of[i];
        }
    }
}

/// Where a marker is in its lane: from its top on, and how tall.
pub fn flag_row(lanes: &Lanes, parts: Parts, marker: usize) -> (f32, f32) {
    let row = lanes.rows.of.get(marker).copied().unwrap_or(0);
    let (from, all) = parts.flags;
    (from + all - (row + 1) as f32 * parts.row, parts.row)
}

/// Its references are there to be seen.
fn refers(s: &Studio, lane: usize) -> bool {
    let track = s.project().and_then(|p| p.tracks.get(lane));
    track.is_some_and(|t| !t.references_folded) && s.references.iter().any(|r| r.1.lane == lane)
}

/// Where each lane is, from the top of the first.
pub struct Lanes {
    /// The top and the height of each track, and of the master, the last.
    all: Vec<(f32, f32)>,
    /// Their numbers as they are listed.
    listed: Vec<usize>,
    /// All of them together.
    long: f32,
    /// The one that is over the others, and how high: 1 while it is held.
    pub lifted: Option<(usize, f32)>,
    /// The place that is free for it.
    pub free: Option<(f32, f32)>,
    room: f32,
    rows: Rows,
}

/// How tall a group is at first: there is nothing on it.
pub const GROUP: f32 = 62.0;
/// And a folder.
pub const FOLDER: f32 = 36.0;

impl Lanes {
    /// In this much room. Those nobody gave a height to share it, as if all of
    /// them did: one that is pulled does not move the others' edges but down.
    /// Those that have `more` in them take what they need, and each row of markers
    /// after the first makes its lane taller.
    /// `chosen`: of the markers.
    pub fn new(
        p: &Project,
        chosen: Option<usize>,
        more: impl Fn(usize) -> bool,
        room: f32,
    ) -> Self {
        let (tracks, rows) = (&p.tracks, Rows::new(p, chosen));
        let further = |i: usize| rows.many[i].saturating_sub(1) as f32 * FLAGS;
        let room = room.max(1.0);
        // What is in a folder that is closed is not there.
        let seen: Vec<_> = (0..tracks.len()).filter(|i| !p.hidden(*i)).collect();
        let many = |is: fn(&Track) -> bool| seen.iter().filter(|i| is(&tracks[**i])).count();
        let (groups, folders) = (many(|t| t.group), many(|t| t.folder));
        let own = seen.iter().copied();
        let own = own.filter(|i| tracks[*i].height.is_none());
        let master = p.master.height.unwrap_or(GROUP);
        let low = groups as f32 * GROUP + folders as f32 * FOLDER;
        let left = room - master - low - own.map(further).sum::<f32>();
        let audio = (seen.len() - groups - folders).max(1) as f32;
        let usual = (left / audio).clamp(LANE.0, LANE.1);
        let tall = |i: usize| {
            let Some(t) = tracks.get(i) else {
                return master;
            };
            if !seen.contains(&i) {
                return 0.0;
            }
            let usual = match () {
                () if t.group => GROUP,
                () if t.folder => FOLDER,
                () if more(i) => usual.max(REFERRED),
                () => usual,
            };
            t.height.unwrap_or_else(|| usual + further(i))
        };
        let listed = p.listed();
        let all = (0..listed.len()).map(|i| (0.0, tall(i))).collect();
        let new = Self {
            all,
            listed,
            long: 0.0,
            lifted: None,
            free: None,
            room,
            rows,
        };
        new.stacked()
    }

    /// One under the other, as they are listed.
    fn stacked(mut self) -> Self {
        let mut at = 0.0;
        for &i in &self.listed {
            self.all[i].0 = at;
            at += self.all[i].1;
        }
        self.long = at;
        self
    }

    /// With one of them at another place of the list, from 0.
    fn moved(mut self, lane: usize, to: usize) -> Self {
        self.listed.retain(|i| *i != lane);
        self.listed.insert(to.min(self.listed.len()), lane);
        self.stacked()
    }

    /// The place in the list of one that is held with its top here. It takes the
    /// place of another when its edge is over the middle of it.
    pub fn goes(&self, lane: usize, top: f32) -> usize {
        let (own, low) = (self.top(lane), top + self.high(lane));
        let over = |i: &&usize| {
            let mid = self.top(**i) + self.high(**i) / 2.0;
            **i != lane && mid <= if self.top(**i) < own { top } else { low }
        };
        self.listed.iter().filter(over).count()
    }

    /// Their numbers, as they are listed.
    pub fn order(&self) -> &[usize] {
        &self.listed
    }

    /// How many tracks there are. The lane of this number is the master's,
    /// wherever it is among them.
    pub fn len(&self) -> usize {
        self.all.len() - 1
    }

    /// Its place in the list.
    pub fn listed(&self, lane: usize) -> usize {
        self.listed.iter().position(|i| *i == lane).unwrap_or(0)
    }

    /// Where the last one ends.
    pub fn end(&self) -> f32 {
        self.long
    }

    pub fn top(&self, lane: usize) -> f32 {
        self.all.get(lane).map_or(self.end(), |l| l.0)
    }

    pub fn high(&self, lane: usize) -> f32 {
        self.all.get(lane).map_or(0.0, |l| l.1)
    }

    fn is_at(&self, lane: usize, down: f32) -> bool {
        (self.top(lane)..self.top(lane) + self.high(lane)).contains(&down)
    }

    fn at(&self, down: f32) -> Option<usize> {
        (0..self.len()).find(|i| self.is_at(*i, down))
    }

    /// How much of them there is to scroll.
    pub fn over(&self) -> f32 {
        (self.end() - self.room).max(0.0)
    }

    /// For the tracks that are left when `but` are this tall together.
    pub fn rest(&self, but: f32) -> f32 {
        (self.room - but).max(LANE.1)
    }
}

/// As they are seen: one that is held is where the pointer has it, and the others
/// make room for it.
pub fn lanes(s: &Studio, space: f32) -> Lanes {
    let mut all = resting(s, space);
    let held = s.carrying.filter(|c| c.lane <= all.len());
    if let Some(c) = held {
        all = all.moved(c.lane, c.to);
        all.free = Some(all.all[c.lane]);
        all.lifted = Some((c.lane, 1.0));
    }
    if let (Some(slide), Some(p)) = (&s.slide, s.project())
        && let Some(done) = slide.done()
    {
        for (i, lane) in all.all.iter_mut().enumerate() {
            let name = p.tracks.get(i).map_or(MASTER, |t| &t.name);
            if held.is_none() && slide.over.as_deref() == Some(name) {
                all.free = Some(*lane);
                all.lifted = Some((i, 1.0 - done));
            }
            if let Some((_, from)) = slide.from.iter().find(|f| f.0 == name) {
                lane.0 = from + (lane.0 - from) * done;
            }
        }
    }
    if let Some(c) = held {
        all.all[c.lane].0 = c.top;
    }
    all
}

/// As they are in the project.
pub fn resting(s: &Studio, space: f32) -> Lanes {
    match s.project() {
        Some(p) => {
            // A folder that is held has all of it with it.
            let held = s.carrying.map(|c| c.lane);
            let held = held.filter(|l| p.tracks.get(*l).is_some_and(|t| t.folder));
            let closed = held.map(|l| {
                let mut p = p.clone();
                p.tracks[l].closed = true;
                p
            });
            let p = closed.as_ref().unwrap_or(p);
            Lanes::new(p, s.mark, |i| refers(s, i), space - ruler(s))
        }
        None => Lanes {
            all: vec![(0.0, 0.0)],
            listed: vec![0],
            long: 0.0,
            lifted: None,
            free: None,
            room: 1.0,
            rows: Rows::default(),
        },
    }
}

/// From the top of the timeline to a lane.
pub fn lane_top(s: &Studio, b: Bounds<Pixels>, lane: usize) -> f32 {
    ruler(s) + lanes(s, f32::from(b.size.height)).top(lane) - s.scroll
}

/// From its left edge to a time, in pixels.
pub fn x_of(view: View, b: Bounds<Pixels>, t: f64) -> f32 {
    let (x, _, w, _) = flat(b);
    frame_x(view, x, w - GUTTER, t * RATE) - x
}

/// The track under the pointer.
pub fn lane_at(s: &Studio, b: Bounds<Pixels>, y: Pixels) -> Option<usize> {
    let down = f32::from(y - b.origin.y) - ruler(s);
    let lanes = lanes(s, f32::from(b.size.height));
    (down >= 0.0).then(|| lanes.at(down + s.scroll))?
}

/// Whether the master is under the pointer.
pub fn on_master(s: &Studio, b: Bounds<Pixels>, y: Pixels) -> bool {
    let down = f32::from(y - b.origin.y) - ruler(s);
    let lanes = lanes(s, f32::from(b.size.height));
    s.project().is_some() && down >= 0.0 && lanes.is_at(lanes.len(), down + s.scroll)
}

/// What the pointer would take hold of, of a marker.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Edge {
    From,
    To,
    /// All of it, this far from its start.
    Body(f64),
}

/// How tall is what is over the tracks.
pub fn ruler(s: &Studio) -> f32 {
    RULER + sections_high(s)
}

fn sections_high(s: &Studio) -> f32 {
    let any = s.project().is_some_and(|p| !p.sections.is_empty());
    if any { SECTIONS } else { 0.0 }
}

/// The part of the song under the pointer, and whether that is where it starts.
pub fn section_at(s: &Studio, b: Bounds<Pixels>, at: Point<Pixels>) -> Option<(usize, bool)> {
    let (x, y, w, _) = flat(b);
    let (px_x, px_y) = (f32::from(at.x), f32::from(at.y));
    if !(y..y + sections_high(s)).contains(&px_y) || !(x..=x + w).contains(&px_x) {
        return None;
    }
    let project = s.project()?;
    let place = |t: f64| frame_x(s.view, x, w - GUTTER, t * RATE);
    let all = 0..project.sections.len();
    let near = |i: usize| (px_x - place(project.sections[i].start)).abs() <= NEAR;
    let over = |i: &usize| {
        let on = project.section(*i);
        on.is_some_and(|(a, z)| (place(a)..place(z)).contains(&px_x))
    };
    let edge = all.clone().rev().find(|i| near(*i)).map(|i| (i, true));
    edge.or_else(|| all.clone().find(over).map(|i| (i, false)))
}

/// Whether it is on the strip of the loop, and what of the loop is there.
pub fn loop_at(s: &Studio, b: Bounds<Pixels>, at: Point<Pixels>) -> Option<Option<Edge>> {
    let (x, y, w, _) = flat(b);
    let (px_x, px_y) = (f32::from(at.x), f32::from(at.y));
    let y = y + sections_high(s);
    if !(y..y + LOOP).contains(&px_y) || !(x..=x + w).contains(&px_x) {
        return None;
    }
    let of = |l: Loop| {
        let place = |t: f64| frame_x(s.view, x, w - GUTTER, t * RATE);
        let (from, to) = (place(l.from), place(l.to));
        let near = NEAR.min((to - from) / 4.0);
        match px_x {
            at if (at - from).abs() <= near => Some(Edge::From),
            at if (at - to).abs() <= near => Some(Edge::To),
            at if at > from && at < to => Some(Edge::Body(time_at(s.view, b, px(at)) - l.from)),
            _ => None,
        }
    };
    Some(s.loop_now().and_then(of))
}

/// The marker under the pointer, on the strip of its track. `again`: at the second
/// press the first has chosen it, and it may have gone to another row.
pub fn flag_at(
    s: &Studio,
    b: Bounds<Pixels>,
    at: Point<Pixels>,
    again: bool,
) -> Option<(usize, Edge)> {
    let lane = lane_at(s, b, at.y)?;
    let (x, _, w, h) = flat(b);
    let lanes = lanes(s, h);
    let parts = parts(s, &lanes, lane);
    let px_x = f32::from(at.x);
    let down = f32::from(at.y - b.origin.y) - lane_top(s, b, lane);
    let project = s.project()?;
    let place = |t: f64| frame_x(s.view, x, w - GUTTER, t * RATE);
    let on = |(i, m): (usize, &auriscope::project::Marker)| {
        let (from, tall) = match again && s.mark == Some(i) {
            true => parts.flags,
            false => flag_row(&lanes, parts, i),
        };
        let on = (from..from + tall).contains(&down);
        if !on || project.track(&m.track) != Some(lane) {
            return None;
        }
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
    let hits = project.markers.iter().enumerate().filter_map(on);
    hits.max_by_key(|(i, _)| (Some(*i) == s.mark, *i))
}

/// The marker whose reference has its name under the pointer.
pub fn reference_at(s: &Studio, b: Bounds<Pixels>, at: Point<Pixels>) -> Option<usize> {
    let lane = lane_at(s, b, at.y)?;
    let (from, tall) = parts(s, &lanes(s, flat(b).3), lane).refers;
    let down = f32::from(at.y - b.origin.y) - lane_top(s, b, lane);
    let (x, _, w, _) = flat(b);
    let place = |t: f64| frame_x(s.view, x, w - GUTTER, t * RATE);
    let on = |(marker, c): &&(usize, Clip)| {
        let m = s.project().and_then(|p| p.markers.get(*marker));
        let letters = m.map_or(0, |m| refers_to(m).chars().count());
        // As wide as it is written, and cut where the sound is.
        let from = place(c.start()).max(x);
        let to = place(c.end()).min(from + 14.0 + letters as f32 * SMALL * 0.6);
        c.lane == lane && (from..to).contains(&f32::from(at.x))
    };
    let named = tall > 0.0 && (from..from + AIR + TITLE).contains(&down);
    let mut all = s.references.iter().rev();
    all.find(|r| named && on(r)).map(|r| r.0)
}

/// The name of its reference's file.
fn refers_to(m: &auriscope::project::Marker) -> String {
    m.reference.as_ref().map_or(String::new(), |r| {
        let name = r.file.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    })
}

/// A marker on its strip.
struct Flag {
    /// Its place in the list of them.
    of: usize,
    from: f32,
    to: f32,
    name: String,
    /// What is said in it, or how long it is.
    says: String,
    lane: Option<usize>,
    colour: Hsla,
    status: Option<Hsla>,
    current: bool,
    /// What is recorded next goes here.
    next: bool,
    /// Nothing is recorded for it yet.
    empty: bool,
    /// What it is to sound like, and whether that is what plays.
    reference: Vec<Drawn>,
    /// The file it is.
    refers_to: String,
    /// It is being played by itself.
    plays: bool,
}

/// A clip, ready to be painted.
/// From, to, how high from 0 to 1, and how hard.
type Tone = (f32, f32, f32, f32);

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
    midi: bool,
    notes: Vec<Tone>,
    /// How many keys they are over.
    keys: f32,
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

/// A folder: where there is something on the tracks in it, each in its own row.
struct Kept {
    lane: usize,
    colour: Hsla,
    rows: usize,
    /// The row, from, to.
    clips: Vec<(usize, f32, f32, Hsla)>,
}

/// A part of the song, as it is drawn.
struct Part {
    from: f32,
    to: f32,
    name: String,
    colour: Hsla,
    current: bool,
}

struct Scene {
    view: View,
    tempo: Tempo,
    lanes: Lanes,
    parts: Vec<Parts>,
    scroll: f32,
    /// The chosen one; the number after the last is the master.
    track: usize,
    flags: Vec<Flag>,
    marks: Vec<Mark>,
    live: Vec<Live>,
    landing: Vec<Landed>,
    selection: Option<(f32, f32)>,
    /// And whether it is on.
    around: Option<(f32, f32, bool)>,
    sections: Vec<Part>,
    folders: Vec<Kept>,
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
    let lanes = lanes(s, h);
    let (from, tall) = parts(s, &lanes, track).clips;
    let down = px_y - (y + ruler(s) + lanes.top(track) - s.scroll) - from;
    if !(0.0..=tall).contains(&down) {
        return None;
    }
    let t = time_at(s.view, b, at.x);
    let on = |c: &Clip| -> Option<Hold> {
        let place = |t: f64| frame_x(s.view, x, w, c.place(t) * RATE);
        let near = |t: f64, by: f32| (place(t) - px_x).abs() <= by;
        let inside = t >= c.start() && t <= c.end();
        if down < NAME {
            return inside.then_some(Hold::Clip);
        }
        let pieces = &c.edit.pieces;
        if s.clip_chosen(c.of)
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
    hits.max_by_key(|(i, _)| (s.clip_chosen(s.clips[*i].of), *i))
}

/// As the project says it, or the program's own.
pub fn colour(track: Option<&Track>) -> Hsla {
    let own = track.and_then(|t| rgb(&t.colour));
    own.map_or(theme::accent(), theme::of)
}

pub fn rgb_of(track: &Track) -> crate::control::Rgb {
    rgb(&track.colour).unwrap_or(crate::prefs::WAVE)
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

/// The notes of a clip where they are seen, and over how many keys they are.
fn notes(clip: &Clip, quarter: f64, view: View, (x, w): (f32, f32)) -> (Vec<Tone>, f32) {
    let Some(score) = &clip.sound.score else {
        return (Vec::new(), 1.0);
    };
    let all = || score.notes.iter().map(|n| n.key);
    let (low, high) = (all().min().unwrap_or(0), all().max().unwrap_or(0));
    // A few at least, or one alone would be a wall.
    let keys = f32::from(high - low + 1).max(8.0);
    let under = (keys - f32::from(high - low + 1)) / 2.0;
    let mut seen = Vec::new();
    for p in &clip.edit.pieces {
        let place = |t: f64| {
            let t = p.at + t.clamp(p.from, p.to) - p.from;
            frame_x(view, x, w, clip.place(t) * RATE).clamp(x, x + w)
        };
        for n in &score.notes {
            let (from, to) = (n.at * quarter, (n.at + n.long) * quarter);
            let (a, b) = (place(from), place(to));
            if to > p.from && from < p.to && b > a {
                let up = (f32::from(n.key - low) + under) / keys;
                seen.push((a, b, up, f32::from(n.hard) / 127.0));
            }
        }
    }
    (seen, keys)
}

fn scene(s: &Studio, b: Bounds<Pixels>) -> Option<Scene> {
    let project = s.project()?;
    let (x, _, w, h) = flat(b);
    let w = w - GUTTER;
    let view = s.view;
    let place = |t: f64| frame_x(view, x, w, t * RATE);
    let seen = |from: f32, to: f32| to > x && from < x + w;
    let lanes = lanes(s, h);
    let parts: Vec<_> = (0..lanes.len()).map(|i| parts(s, &lanes, i)).collect();
    let audible = auriscope::mix::audible(project);
    let mark = |c: &Clip| {
        let (from, to) = (place(c.start()), place(c.end()));
        if !seen(from, to) {
            return None;
        }
        let (sheet, track) = (&project.clips[c.of], &project.tracks[c.lane]);
        let current = s.clip_chosen(c.of);
        let own = c.sound.audio.sample_rate();
        let (notes, keys) = notes(c, project.tempo.secs(1.0), view, (x, w));
        Some(Mark {
            lane: c.lane,
            from,
            to,
            name: sheet.shown(),
            rate: (own != project.sample_rate && !sheet.is_midi()).then(|| text::own_rate(own)),
            colour: colour(Some(track)),
            current,
            quiet: sheet.mute || !audible.contains(&c.lane),
            pieces: sound(c, view, (x, w), current.then_some(s.piece)),
            midi: sheet.is_midi(),
            notes,
            keys,
        })
    };
    // The one that is being recorded again is not there meanwhile.
    let recording = !matches!(s.phase, Phase::Idle | Phase::Testing(_));
    let redone = s.room.filter(|_| recording).and_then(|r| r.of);
    let there = s.clips.iter().filter(|c| Some(c.of) != redone);
    let (top, under): (Vec<_>, Vec<_>) = there.partition(|c| s.clip_chosen(c.of));
    let marks = under.into_iter().chain(top).filter_map(mark).collect();
    // What is being said, on each track it goes on.
    let on = s.room.iter().map(|r| r.lane);
    let on = on.chain(s.with.iter().copied().filter(|_| recording));
    let live = s.room.map_or(Vec::new(), |r| {
        let long = match recording {
            true => s.live_secs().max(0.0),
            false => r.long,
        };
        let (from, to) = (place(r.at), place(r.at + long));
        let columns = (to.min(x + w) - from).max(0.0) as usize;
        let per = view.len() / RATE / f64::from(w.max(1.0)) / BIN_SECS;
        // What was heard while it counted in is not kept.
        let counted = s.lead / BIN_SECS;
        let one = |lane: usize| {
            let t = s.project()?.tracks.get(lane)?;
            // Of its own inputs; of all of them when the voice is looked for.
            let from_all = t.inputs().or_else(|| s.usual_inputs(t.stereo));
            let heard: Vec<&Vec<(f32, f32)>> = match &from_all {
                Some(all) => all.iter().filter_map(|n| s.live_of.get(n - 1)).collect(),
                None => vec![&s.live],
            };
            let bins = (0..columns).map(|i| {
                let a = (counted + i as f64 * per) as usize;
                let b = (counted + (i + 1) as f64 * per).ceil() as usize;
                let of = |all: &&Vec<(f32, f32)>| {
                    let of = all.get(a..b.clamp(a + 1, all.len().max(a + 1)));
                    of.unwrap_or_default().to_vec()
                };
                heard
                    .iter()
                    .flat_map(of)
                    .fold((0.0f32, 0.0f32), |(l, h), v| (l.min(v.0), h.max(v.1)))
            });
            let name = match (&s.phase, lane == r.lane) {
                (Phase::Recording { name, .. }, true) => name.clone(),
                (Phase::Recording { .. }, false) => t.name.clone(),
                _ => String::new(),
            };
            Some(Live {
                lane,
                from,
                to,
                bins: bins.collect(),
                recording,
                name,
            })
        };
        on.filter_map(one).collect()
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
        let empty = project.clip_of(i).is_none();
        let refers = s.references.iter().find(|r| r.0 == i);
        let reference = || refers.map_or(Vec::new(), |r| sound(&r.1, view, (x, w), None));
        seen(from, to).then(|| Flag {
            of: i,
            empty,
            reference: reference(),
            refers_to: refers_to(m),
            plays: refers.is_some_and(|r| s.plays_alone(r.1.of)),
            from,
            to,
            name: short(m).to_owned(),
            says: match m.text.as_str() {
                "" => format!("{:.1} s", m.end - m.start),
                text => text.to_owned(),
            },
            lane: project.track(&m.track),
            colour: colour(project.track(&m.track).map(|t| &project.tracks[t])),
            status: m.is_line().then(|| recorded(!empty)),
            current: Some(i) == s.mark && s.marker_chosen(),
            next: Some(i) == s.mark,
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
    let folders = (0..project.tracks.len())
        .filter(|i| project.tracks[*i].folder && lanes.high(*i) > 0.0)
        .map(|lane| {
            let mut own = project.within(lane);
            own.retain(|i| project.tracks[*i].holds());
            let clips = s.clips.iter().filter_map(|c| {
                let row = own.iter().position(|i| *i == c.lane)?;
                let (from, to) = (place(c.start()), place(c.end()));
                let ink = colour(project.tracks.get(c.lane));
                seen(from, to).then_some((row, from, to, ink))
            });
            Kept {
                lane,
                colour: colour(project.tracks.get(lane)),
                rows: own.len().max(1),
                clips: clips.collect(),
            }
        })
        .collect();
    Some(Scene {
        flags,
        view,
        tempo: s.project().map(|p| p.tempo).unwrap_or_default(),
        lanes,
        parts,
        scroll: s.scroll,
        track: match s.rack {
            Rack::Master => project.tracks.len(),
            _ => s.track,
        },
        marks,
        live,
        landing,
        selection: s.selection.map(|(a, b)| (place(a), place(b))),
        around: s.loop_now().map(|l| (place(l.from), place(l.to), l.on)),
        folders,
        sections: (0..project.sections.len())
            .filter_map(|i| {
                let (a, b) = project.section(i)?;
                Some(Part {
                    from: place(a),
                    to: place(b),
                    name: project.sections[i].name.clone(),
                    colour: rgb(project.section_colour(i)).map_or(theme::accent(), theme::of),
                    current: s.section == Some(i),
                })
            })
            .collect(),
        head: place(s.head),
    })
}

impl Scene {
    /// The ruler, or the lines under it: those things go on, when there is a grid.
    fn times(&self, b: Bounds<Pixels>, ruler: bool, window: &mut Window, cx: &mut App) {
        let bars = self.tempo.ruler == Ruler::Bars || (!ruler && self.tempo.grid.is_some());
        match bars {
            true => beats(self.view, RATE, &self.tempo, b, ruler, window, cx),
            false => times(self.view, RATE, b, ruler, window, cx),
        }
    }
}

/// The file it becomes, without the folder when that is its track's name.
fn short(m: &auriscope::project::Marker) -> &str {
    auriscope::project::bare(&m.track, &m.file)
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
            let (x, mut y, w, mut h) = flat(b);
            let w = w - GUTTER;
            if !scene.sections.is_empty() {
                window.paint_quad(fill(rect(x, y, w + GUTTER, SECTIONS), theme::back()));
                for s in &scene.sections {
                    section(s, (x, w), (y, h), window, cx);
                }
                (y, h) = (y + SECTIONS, h - SECTIONS);
            }
            window.paint_quad(fill(rect(x, y, w + GUTTER, RULER), theme::panel()));
            let of = |y: f32, h: f32| rect(x, y, w + GUTTER, h);
            window.paint_quad(fill(of(y, LOOP), theme::back()));
            scene.times(of(y + LOOP, RULER - LOOP), true, window, cx);
            let above = RULER;
            let area = of(y + above, (h - above).max(0.0));
            window.with_content_mask(Some(ContentMask { bounds: area }), |window| {
                let top = |lane: usize| y + above + scene.lanes.top(lane) - scene.scroll;
                let high = |lane: usize| scene.lanes.high(lane);
                let inner = |lane: usize| {
                    let (from, tall) = scene.parts[lane].clips;
                    (top(lane) + from, tall)
                };
                let lifted = scene.lanes.lifted.map(|l| l.0);
                // First those that lie, then the one that is over them.
                let paint = |over: bool, window: &mut Window, cx: &mut App| {
                    let on = |l: usize| (Some(l) == lifted) == over && high(l) > 0.0;
                    let all = of(top(scene.track), high(scene.track));
                    if on(scene.track) {
                        window.paint_quad(fill(all, theme::ink().opacity(0.025)));
                    }
                    for lane in (0..=scene.lanes.len()).filter(|l| on(*l)) {
                        let line = of(top(lane) + high(lane) - 1.0, 1.0);
                        window.paint_quad(fill(line, theme::line()));
                    }
                    for (lane, parts) in scene.parts.iter().enumerate().filter(|p| on(p.0)) {
                        let (from, tall) = parts.flags;
                        let all = of(top(lane) + from, tall);
                        window.paint_quad(fill(all, theme::card()));
                        let (from, tall) = parts.refers;
                        let all = of(top(lane) + from, tall);
                        window.paint_quad(fill(all, theme::card().opacity(0.6)));
                    }
                    for f in scene.folders.iter().filter(|f| on(f.lane)) {
                        kept(f, (x, w), (top(f.lane), high(f.lane)), window);
                    }
                    for f in &scene.flags {
                        let Some(lane) = f.lane.filter(|l| on(*l)) else {
                            continue;
                        };
                        let parts = scene.parts[lane];
                        if f.current {
                            // Where it is recorded.
                            let all = bar(f.from, f.to, (x, w), top(lane), high(lane));
                            window.paint_quad(fill(all, f.colour.opacity(0.04)));
                        }
                        let (from, tall) = parts.refers;
                        if tall > 0.0 {
                            reference(f, (x, w), (top(lane) + from, tall), window, cx);
                        }
                        let (from, tall) = flag_row(&scene.lanes, parts, f.of);
                        let named = tall > 0.0;
                        if named {
                            flag(f, (x, w), (top(lane) + from, tall), window, cx);
                        }
                        // That one is drawn as the place that is recorded next.
                        if f.empty && !f.next {
                            waiting(f, !named, (x, w), inner(lane), window, cx);
                        }
                    }
                    for m in scene.marks.iter().filter(|m| on(m.lane)) {
                        clip(m, (x, w), inner(m.lane), window, cx);
                    }
                    for l in scene.landing.iter().filter(|l| on(l.lane)) {
                        landed(l, (x, w), inner(l.lane), window, cx);
                    }
                    // Before the start there is only room.
                    let start = frame_x(scene.view, x, w, 0.0) - x;
                    if start > 0.0 {
                        let before = rect(x, y + above, start, h - above);
                        window.paint_quad(fill(before, theme::back().opacity(0.8)));
                    }
                    for l in scene.live.iter().filter(|l| on(l.lane)) {
                        live(l, (x, w), inner(l.lane), window, cx);
                    }
                };
                scene.times(area, false, window, cx);
                if let Some((from, tall)) = scene.lanes.free {
                    let free = of(y + above + from - scene.scroll, tall);
                    window.paint_quad(fill(free, theme::shade(0.4)));
                }
                paint(false, window, cx);
                if let Some(lane) = lifted {
                    let bounds = of(top(lane), high(lane));
                    window.with_content_mask(Some(ContentMask { bounds }), |window| {
                        window.paint_quad(fill(bounds, theme::card()));
                        scene.times(bounds, false, window, cx);
                        paint(true, window, cx);
                    });
                }
            });
            if let Some(l) = scene.around {
                around(l, (x, w), (y, h), window);
            }
            if let Some((a, b)) = scene.selection {
                let (top, tall) = (y + above, h - above);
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
                // What it is taken by, on the times.
                let (at, low) = (scene.head, y + RULER);
                let mut cap = PathBuilder::fill();
                cap.move_to(point(px(at - 6.0), px(low - 13.0)));
                for (x, y) in [(6.0, -13.0), (6.0, -6.0), (0.0, 0.0), (-6.0, -6.0)] {
                    cap.line_to(point(px(at + x), px(low + y)));
                }
                cap.close();
                if let Ok(cap) = cap.build() {
                    window.paint_path(cap, theme::red());
                }
            }
        },
    )
    .size_full()
}

/// What is in a folder, small.
fn kept(f: &Kept, lane: (f32, f32), (y, h): (f32, f32), window: &mut Window) {
    let all = rect(lane.0, y, lane.1 + GUTTER, h - 1.0);
    window.paint_quad(fill(all, f.colour.opacity(0.07)));
    let row = (h - 10.0) / f.rows as f32;
    for (i, from, to, ink) in &f.clips {
        let at = y + 5.0 + *i as f32 * row;
        let one = bar(from + 0.5, to - 0.5, lane, at, (row - 1.0).max(1.0));
        window.paint_quad(fill(one, ink.opacity(0.7)).corner_radii(px(1.5)));
    }
}

/// A part of the song: its name over everything, and a line where it starts.
fn section(s: &Part, lane: (f32, f32), (y, h): (f32, f32), window: &mut Window, cx: &mut App) {
    let all = bar(s.from + 0.5, s.to - 0.5, lane, y + 1.0, SECTIONS - 2.0);
    let much = if s.current { 1.0 } else { 0.32 };
    window.paint_quad(fill(all, s.colour.opacity(much)).corner_radii(px(3.0)));
    let ink = match s.current {
        true => theme::on_accent(),
        false => theme::ink(),
    };
    name_tag(&s.name, ink, all, window, cx);
    if (lane.0..=lane.0 + lane.1).contains(&s.from) {
        let line = rect(s.from.round(), y + SECTIONS, 1.0, h - SECTIONS);
        window.paint_quad(fill(line, s.colour.opacity(0.4)));
    }
}

/// The loop: its bar over the times, and where it is on all of the tracks.
fn around(
    (from, to, on): (f32, f32, bool),
    (x, w): (f32, f32),
    (y, h): (f32, f32),
    window: &mut Window,
) {
    let ink = if on { theme::accent() } else { theme::dim() };
    let part = |y: f32, h: f32| bar(from, to, (x, w), y, h);
    let much = if on { 0.9 } else { 0.35 };
    window.paint_quad(fill(part(y + 2.0, LOOP - 4.0), ink.opacity(much)));
    if on {
        window.paint_quad(fill(part(y + LOOP, RULER - LOOP), ink.opacity(0.16)));
        window.paint_quad(fill(part(y + RULER, h - RULER), ink.opacity(0.05)));
    }
    let long = if on { h } else { RULER };
    for (at, wide) in [(from, 0.0), (to, -3.0)] {
        if (x..=x + w).contains(&at) {
            let line = rect((at + wide / 3.0).round(), y, 1.0, long);
            window.paint_quad(fill(line, ink.opacity(0.7)));
            // What it is pulled by.
            let grip = rect((at + wide).round(), y, 3.0, LOOP);
            window.paint_quad(fill(grip, ink));
        }
    }
}

/// The marker over what is recorded for it: its name, and what is said.
fn flag(f: &Flag, lane: (f32, f32), (y, h): (f32, f32), window: &mut Window, cx: &mut App) {
    let all = bar(f.from + 0.5, f.to - 0.5, lane, y + 1.5, h - 2.0);
    let back = f.colour.opacity(if f.current { 1.0 } else { 0.28 });
    window.paint_quad(fill(all, theme::card()).corner_radii(px(4.0)));
    window.paint_quad(fill(all, back).corner_radii(px(4.0)));
    let ink = match f.current {
        true => theme::on_accent(),
        false => theme::ink(),
    };
    let (mut l, top, mut wide, tall) = flat(all);
    if let Some(status) = f.status.filter(|_| wide > 16.0) {
        let mid = top + tall / 2.0;
        if f.current {
            let around = rect(l + 4.0, mid - 4.5, 9.0, 9.0);
            window.paint_quad(fill(around, theme::back()).corner_radii(px(4.5)));
        }
        let dot = rect(l + 5.0, mid - 3.5, 7.0, 7.0);
        window.paint_quad(fill(dot, status).corner_radii(px(3.5)));
        (l, wide) = (l + 9.0, wide - 9.0);
    }
    name_tag(&f.name, ink, rect(l, top, wide, tall), window, cx);
    let long = f.name.chars().count() as f32 * LETTER + 8.0;
    if wide > long + LETTER * 4.0 {
        let says = rect(l + long, top, wide - long, tall);
        name_tag(&f.says, ink.opacity(0.65), says, window, cx);
    }
}

/// What a line is to sound like, faint until it plays.
fn reference(f: &Flag, lane: (f32, f32), (y, h): (f32, f32), window: &mut Window, cx: &mut App) {
    let much = if f.plays { 1.0 } else { 0.45 };
    // The one that is played is in the colour of its track.
    let (behind, wave, title) = match f.plays {
        true => (0.30, f.colour, theme::ink()),
        false => (0.10, theme::soft().opacity(0.8), theme::dim()),
    };
    let (top, tall) = (y + AIR, h - AIR * 2.0);
    // Its name, and the sound under it.
    let half = (tall - TITLE) / 2.0;
    let mid = top + TITLE + half - 1.0;
    for p in &f.reference {
        let all = bar(p.from, p.to, lane, top, tall);
        window.paint_quad(fill(all, f.colour.opacity(behind * much)).corner_radii(px(4.0)));
        let name = bar(p.from, p.to, lane, top, TITLE);
        name_tag(&f.refers_to, title, name, window, cx);
        for (i, (min, max, _)) in p.bins.iter().enumerate() {
            let (up, down) = (max.min(1.0) * half, min.max(-1.0) * half);
            let all = rect(p.at + i as f32, mid - up, 1.0, (up - down).max(1.0));
            window.paint_quad(fill(all, wave.opacity(much)));
        }
    }
}

/// Where a line will be, on its track; with its name when nothing else says it.
fn waiting(
    f: &Flag,
    named: bool,
    lane: (f32, f32),
    (y, h): (f32, f32),
    window: &mut Window,
    cx: &mut App,
) {
    let all = bar(f.from, f.to, lane, y, h);
    // Hardly there, and of no colour: it is not a clip.
    let edge = gpui_kit::outline(all, theme::line(), gpui_kit::BorderStyle::Dashed);
    window.paint_quad(edge.corner_radii(px(5.0)));
    if named {
        let name = bar(f.from, f.to, lane, y, NAME);
        name_tag(&f.name, theme::dim(), name, window, cx);
    }
}

fn clip(m: &Mark, lane: (f32, f32), (y, h): (f32, f32), window: &mut Window, cx: &mut App) {
    let faint = if m.quiet { 0.35 } else { 1.0 };
    let colour = m.colour.opacity(faint);
    let (mid, half) = (y + h / 2.0, (h / 2.0 - 4.0).max(h / 3.0));
    let all = bar(m.from, m.to, lane, y, h);
    window.paint_quad(fill(all, theme::card()).corner_radii(px(5.0)));
    for p in &m.pieces {
        let shade = if p.chosen { 0.16 } else { 0.09 };
        let area = bar(p.from, p.to, lane, y, h);
        let back = fill(area, m.colour.opacity(shade * faint));
        window.paint_quad(back.corner_radii(px(5.0)));
        if m.midi {
            continue;
        }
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
    let room = (h - NAME - 6.0).max(1.0);
    let tall = room / m.keys;
    for (from, to, up, hard) in &m.notes {
        let at = y + h - 3.0 - up * room - tall;
        let all = rect(*from, at, (to - from - 1.0).max(1.0), (tall - 1.0).max(1.0));
        let ink = colour.opacity(0.4 + 0.6 * hard);
        window.paint_quad(fill(all, ink).corner_radii(px(1.5)));
    }
    // Over the sound: its name and, at the right when there is room, its own rate.
    let ink = theme::ink().opacity(faint);
    let head = bar(m.from, m.to, lane, y, NAME);
    let mut names = head;
    if let Some(rate) = &m.rate {
        let (l, _, wide, _) = flat(head);
        let long = rate.chars().count() as f32 * LETTER + 14.0;
        if wide > long + 30.0 {
            let at = rect(l + wide - long, y, long, NAME);
            name_tag(rate, ink.opacity(0.6 * faint), at, window, cx);
            names = rect(l, y, wide - long, NAME);
        }
    }
    name_tag(&m.name, ink, names, window, cx);
    if m.current {
        let edge = gpui_kit::outline(all, theme::ink(), gpui_kit::BorderStyle::Solid);
        window.paint_quad(edge.corner_radii(px(5.0)));
        handles(m, lane, (y, h), window);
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
            path.line_to(point(px(high), px(top + NAME + DOTS)));
            if let Ok(path) = path.build() {
                window.paint_path(path, theme::warn());
            }
            let dot = rect(high - 5.0, top + NAME + DOTS - 5.0, 10.0, 10.0);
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
    let (mid, half) = (y + h / 2.0, (h / 2.0 - 4.0).max(h / 3.0));
    let head = bar(l.from, l.to, lane, y, NAME);
    if l.recording {
        let area = bar(l.from, l.to, lane, y, h);
        window.paint_quad(fill(area, theme::red().opacity(0.14)).corner_radii(px(5.0)));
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
        name_tag(&l.name, theme::ink(), head, window, cx);
    } else {
        let all = bar(l.from, l.to, lane, y, h);
        let edge = gpui_kit::outline(
            all,
            theme::dim().opacity(0.45),
            gpui_kit::BorderStyle::Dashed,
        );
        window.paint_quad(edge.corner_radii(px(5.0)));
        let says = keys::first("record").map(|k| text::records_here(&k));
        name_tag(&says.unwrap_or_default(), theme::dim(), head, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_low_lane_keeps_its_clips_first() {
        let tall = |high, flags, refers| {
            let p = Parts::new(high, usize::from(flags), refers);
            (p.flags.1, p.clips.1, p.refers.1)
        };
        assert_eq!(tall(200.0, true, true), (20.0, 118.0, 56.0));
        assert_eq!(tall(200.0, false, false), (0.0, 194.0, 0.0));
        assert_eq!(tall(100.0, true, true), (20.0, 74.0, 0.0));
        assert_eq!(tall(34.0, true, true), (0.0, 28.0, 0.0));
    }

    #[test]
    fn each_lane_is_as_tall_as_it_was_made() {
        let mut p = Project::default();
        for name in ["a", "b", "c"] {
            p.add_track(name).unwrap();
        }
        let usual = Lanes::new(&p, None, |_| false, 450.0 + GROUP);
        assert_eq!((usual.len(), usual.high(1), usual.over()), (3, 150.0, 0.0));
        p.tracks[1].height = Some(400.0);
        let l = Lanes::new(&p, None, |_| false, 450.0 + GROUP);
        // The one above stays, the one under goes down.
        assert_eq!([l.top(0), l.top(1), l.top(2)], [0.0, 150.0, 550.0]);
        assert_eq!([l.high(0), l.high(1), l.high(2)], [150.0, 400.0, 150.0]);
        assert_eq!(l.over(), 250.0);
        let at = [0.0, 149.0, 150.0, 549.0, 550.0, 700.0];
        let at = at.map(|y| l.at(y));
        assert_eq!(at, [Some(0), Some(0), Some(1), Some(1), Some(2), None]);
        // A group is low, and the others share the rest.
        p.tracks[1].height = None;
        p.add_group("g").unwrap();
        let l = Lanes::new(&p, None, |_| false, 450.0 + 2.0 * GROUP);
        assert_eq!([l.high(0), l.high(3), l.over()], [150.0, GROUP, 0.0]);
        // The master comes after them, and is none of them.
        assert_eq!([l.top(4), l.high(4)], [450.0 + GROUP, GROUP]);
        assert_eq!((l.len(), l.at(450.0 + GROUP)), (4, None));
        p.master.height = Some(100.0);
        let l = Lanes::new(&p, None, |_| false, 450.0 + GROUP + 100.0);
        assert_eq!([l.high(0), l.high(4), l.over()], [150.0, 100.0, 0.0]);
        // Or among them.
        p.move_track(4, 1).unwrap();
        let l = Lanes::new(&p, None, |_| false, 450.0 + GROUP + 100.0);
        assert_eq!([l.top(0), l.top(4), l.top(1)], [0.0, 150.0, 250.0]);
        assert_eq!(
            (l.at(149.0), l.at(200.0), l.at(251.0)),
            (Some(0), None, Some(1))
        );
        assert_eq!((l.listed(4), l.listed(1)), (1, 2));
        // Held by its name: it takes a place when its edge is over the middle.
        let at = |top| l.goes(4, top);
        assert_eq!([at(150.0), at(76.0), at(74.0), at(0.0)], [1, 1, 0, 0]);
        assert_eq!([at(224.0), at(226.0), at(l.end() - 100.0)], [1, 2, 4]);
        let l = l.moved(0, 4);
        assert_eq!(l.order(), [4, 1, 2, 3, 0]);
        assert_eq!([l.top(4), l.top(1), l.top(0)], [0.0, 100.0, 400.0 + GROUP]);
    }

    #[test]
    fn markers_over_the_same_seconds_are_one_above_the_other() {
        let mut p = Project::default();
        for name in ["a", "b"] {
            p.add_track(name).unwrap();
        }
        // The last touches the first, and is over the second.
        let all = [
            ("a", 0.0, 3.0),
            ("a", 2.0, 5.0),
            ("b", 0.0, 9.0),
            ("a", 3.0, 4.0),
        ];
        for (track, from, to) in all {
            p.add_marker("m", track, (from, to)).unwrap();
        }
        let l = Lanes::new(&p, None, |_| false, 300.0 + GROUP);
        assert_eq!(
            (&l.rows.of[..], &l.rows.many[..]),
            (&[0, 1, 0, 0][..], &[2, 1][..])
        );
        assert_eq!([l.high(0), l.high(1)], [140.0 + FLAGS, 140.0]);
        let parts = Parts::new(l.high(0), 2, false);
        assert_eq!(flag_row(&l, parts, 0), (FLAGS, FLAGS));
        assert_eq!(flag_row(&l, parts, 1), (0.0, FLAGS));
        // The chosen one changes places with those under it, and with theirs.
        let l = Lanes::new(&p, Some(1), |_| false, 300.0 + GROUP);
        assert_eq!(
            (&l.rows.of[..], &l.rows.many[..]),
            (&[1, 0, 0, 1][..], &[2, 1][..])
        );
        let l = Lanes::new(&p, Some(3), |_| false, 300.0 + GROUP);
        assert_eq!(l.rows.of, [0, 1, 0, 0]);
        // In a low lane the clips keep their room.
        let low = Parts::new(70.0, 3, false);
        assert_eq!((low.flags.1, low.row), (30.0, 10.0));
    }
}
