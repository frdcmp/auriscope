//! Editing a recording without touching it.
//!
//! An edit is a list of pieces: which part of the recording, where it goes,
//! how loud, and how it fades. The recording itself stays as it came from the
//! microphone; the finished sound is made from it and the pieces, any time.

use std::f64::consts::FRAC_PI_2;

use serde::{Deserialize, Serialize};

/// Nothing shorter than this is a piece.
pub const SHORTEST: f64 = 0.002;
/// Fades where two pieces meet that were not neighbours: too short to hear,
/// long enough not to click.
const JOIN_FADE: f64 = 0.005;

pub const MIN_GAIN: f32 = -36.0;
pub const MAX_GAIN: f32 = 24.0;

/// A part of the recording. All in seconds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Piece {
    /// The part of the recording.
    pub from: f64,
    pub to: f64,
    /// Where it starts in the edit.
    pub at: f64,
    #[serde(default)]
    pub gain_db: f32,
    #[serde(default)]
    pub fade_in: f64,
    #[serde(default)]
    pub fade_out: f64,
}

impl Piece {
    pub fn secs(&self) -> f64 {
        self.to - self.from
    }

    pub fn end(&self) -> f64 {
        self.at + self.secs()
    }

    pub fn gain(&self) -> f32 {
        10.0f32.powf(self.gain_db / 20.0)
    }

    /// The fades alone, 0 to 1, at a time of the edit. Equal power.
    pub fn fade(&self, t: f64) -> f32 {
        let part = |x: f64, long: f64| {
            if x < long {
                (x.max(0.0) / long * FRAC_PI_2).sin()
            } else {
                1.0
            }
        };
        (part(t - self.at, self.fade_in) * part(self.end() - t, self.fade_out)) as f32
    }

    pub fn tidy(&mut self) {
        self.fade_in = self.fade_in.clamp(0.0, self.secs());
        self.fade_out = self.fade_out.clamp(0.0, self.secs() - self.fade_in);
    }
}

/// The pieces, in order, never one over another.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Edit {
    pub pieces: Vec<Piece>,
}

impl Edit {
    /// One piece, left where it is in the recording.
    pub fn span(from: f64, to: f64, fade: f64) -> Self {
        let mut p = Piece {
            from,
            to,
            at: from,
            gain_db: 0.0,
            fade_in: fade,
            fade_out: fade,
        };
        p.tidy();
        Self { pieces: vec![p] }
    }

    /// Pieces that somebody wrote by hand, made to fit a recording this long.
    pub fn checked(mut pieces: Vec<Piece>, long: f64) -> Self {
        pieces.retain_mut(|p| {
            let all = [p.from, p.to, p.at, p.fade_in, p.fade_out];
            if all.iter().any(|v| !v.is_finite()) || !p.gain_db.is_finite() {
                return false;
            }
            if p.from < 0.0 {
                p.at -= p.from;
                p.from = 0.0;
            }
            p.at = p.at.max(0.0);
            p.to = p.to.min(long);
            p.gain_db = p.gain_db.clamp(MIN_GAIN, MAX_GAIN);
            let fine = p.secs() >= SHORTEST;
            if fine {
                p.tidy();
            }
            fine
        });
        pieces.sort_by(|a, b| a.at.total_cmp(&b.at));
        for i in 1..pieces.len() {
            pieces[i].at = pieces[i].at.max(pieces[i - 1].end());
        }
        Self { pieces }
    }

    pub fn start(&self) -> f64 {
        self.pieces.first().map_or(0.0, |p| p.at)
    }

    pub fn end(&self) -> f64 {
        self.pieces.last().map_or(0.0, Piece::end)
    }

    pub fn piece_at(&self, t: f64) -> Option<usize> {
        self.pieces.iter().position(|p| t >= p.at && t < p.end())
    }

    /// Cuts the piece under `t` in two. The second one's number.
    pub fn split(&mut self, t: f64) -> Option<usize> {
        let i = self
            .pieces
            .iter()
            .position(|p| t > p.at + SHORTEST && t < p.end() - SHORTEST)?;
        let left = &mut self.pieces[i];
        let mut right = *left;
        right.from = left.from + (t - left.at);
        right.at = t;
        right.fade_in = 0.0;
        left.to = right.from;
        left.fade_out = 0.0;
        left.tidy();
        right.tidy();
        self.pieces.insert(i + 1, right);
        Some(i + 1)
    }

    /// Takes a stretch out: what follows moves up against what came before,
    /// or stays where it was and leaves silence.
    pub fn cut(&mut self, a: f64, b: f64, close: bool) {
        self.split(a);
        self.split(b);
        self.pieces.retain(|p| !inside(p, a, b));
        // The new ends don't click.
        for p in &mut self.pieces {
            if (p.end() - a).abs() < SHORTEST && p.fade_out == 0.0 {
                p.fade_out = JOIN_FADE;
            }
            if (p.at - b).abs() < SHORTEST && p.fade_in == 0.0 {
                p.fade_in = JOIN_FADE;
            }
            p.tidy();
        }
        if close {
            for p in self.pieces.iter_mut().filter(|p| p.at >= b - SHORTEST) {
                p.at = (p.at - (b - a)).max(0.0);
            }
        }
        self.settle();
    }

    /// Leaves only a stretch.
    pub fn keep(&mut self, a: f64, b: f64) {
        self.split(a);
        self.split(b);
        self.pieces.retain(|p| inside(p, a, b));
    }

    /// Takes a piece out.
    pub fn remove(&mut self, i: usize, close: bool) {
        let gone = self.pieces.remove(i);
        if close {
            for p in &mut self.pieces[i..] {
                p.at -= gone.secs();
            }
        }
    }

    /// Brings the next piece up against this one. Two halves of one cut
    /// become one piece again; others stay two, with a fade too short to hear.
    pub fn join(&mut self, i: usize) {
        if i + 1 >= self.pieces.len() {
            return;
        }
        let gap = self.pieces[i + 1].at - self.pieces[i].end();
        for p in &mut self.pieces[i + 1..] {
            p.at -= gap;
        }
        let next = self.pieces[i + 1];
        let this = &mut self.pieces[i];
        if (next.from - this.to).abs() < 1e-6 && next.gain_db == this.gain_db {
            this.to = next.to;
            this.fade_out = next.fade_out;
            this.tidy();
            self.pieces.remove(i + 1);
        } else {
            this.fade_out = JOIN_FADE;
            this.tidy();
            self.pieces[i + 1].fade_in = JOIN_FADE;
            self.pieces[i + 1].tidy();
        }
    }

    /// Shortens every pause longer than `longest` seconds to about that, as
    /// one step. `quiet` says whether the recording is silent from a time, for
    /// `STEP` seconds.
    pub fn strip(&mut self, longest: f64, quiet: impl Fn(f64) -> bool) -> bool {
        const STEP: f64 = STRIP_STEP;
        let mut out: Vec<Piece> = Vec::new();
        let mut gone = 0.0;
        for p in &self.pieces {
            let steps = (p.secs() / STEP) as usize;
            let (mut holes, mut since) = (Vec::new(), None);
            for i in 0..=steps {
                let t = p.from + i as f64 * STEP;
                if i < steps && quiet(t) {
                    since.get_or_insert(t);
                } else if let Some(s) = since.take()
                    && t - s > longest
                {
                    // Silence at an end of the piece is not a pause.
                    if s > p.from && i < steps {
                        holes.push((s + longest / 2.0, t - longest / 2.0));
                    }
                }
            }
            let mut rest = *p;
            rest.at -= gone;
            for (a, b) in holes {
                let mut left = rest;
                left.to = a;
                left.fade_out = JOIN_FADE;
                left.tidy();
                rest.at = left.end();
                rest.from = b;
                rest.fade_in = JOIN_FADE;
                gone += b - a;
                out.push(left);
            }
            rest.tidy();
            out.push(rest);
        }
        let changed = out.len() != self.pieces.len();
        self.pieces = out;
        changed
    }

    /// Rounding never leaves one piece over another.
    fn settle(&mut self) {
        for i in 1..self.pieces.len() {
            self.pieces[i].at = self.pieces[i].at.max(self.pieces[i - 1].end());
        }
    }

    /// The finished sound, from the first piece's start to the last one's end.
    pub fn render(&self, channels: &[Vec<f32>], rate: u32) -> Vec<Vec<f32>> {
        let rate = f64::from(rate);
        let start = self.start();
        let frame = |s: f64| (s * rate).round().max(0.0) as usize;
        let long = frame(self.end() - start);
        channels
            .iter()
            .map(|src| {
                let mut out = vec![0.0f32; long];
                for p in &self.pieces {
                    let (from, at) = (frame(p.from), frame(p.at - start));
                    let gain = p.gain();
                    for i in 0..frame(p.secs()) {
                        let (Some(o), Some(s)) = (out.get_mut(at + i), src.get(from + i)) else {
                            break;
                        };
                        *o = s * gain * p.fade(p.at + (i as f64 + 0.5) / rate);
                    }
                }
                out
            })
            .collect()
    }
}

/// How finely [`Edit::strip`] looks for silence.
pub const STRIP_STEP: f64 = 0.01;

fn inside(p: &Piece, a: f64, b: f64) -> bool {
    p.at >= a - SHORTEST && p.end() <= b + SHORTEST
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(e: &Edit) -> Vec<(f64, f64, f64)> {
        let r = |x: f64| (x * 1000.0).round() / 1000.0;
        e.pieces
            .iter()
            .map(|p| (r(p.from), r(p.to), r(p.at)))
            .collect()
    }

    #[test]
    fn a_cut_closes_up_or_leaves_silence() {
        let whole = Edit::span(1.0, 5.0, 0.0);
        let mut e = whole.clone();
        e.cut(2.0, 3.0, true);
        assert_eq!(secs(&e), [(1.0, 2.0, 1.0), (3.0, 5.0, 2.0)]);
        assert!((e.end() - 4.0).abs() < 1e-9);
        let mut e = whole.clone();
        e.cut(2.0, 3.0, false);
        assert_eq!(secs(&e), [(1.0, 2.0, 1.0), (3.0, 5.0, 3.0)]);
        let mut e = whole.clone();
        e.cut(0.0, 9.0, true);
        assert!(e.pieces.is_empty());
        let mut e = whole;
        e.keep(2.0, 3.0);
        assert_eq!(secs(&e), [(2.0, 3.0, 2.0)]);
    }

    #[test]
    fn two_halves_join_into_one_and_strangers_meet() {
        let whole = Edit::span(1.0, 5.0, 0.1);
        let mut e = whole.clone();
        assert_eq!(e.split(2.5), Some(1));
        assert_eq!(e.split(9.0), None);
        e.pieces[1].at += 0.7;
        e.join(0);
        assert_eq!(e, whole);
        e.cut(2.0, 3.0, false);
        e.join(0);
        assert_eq!(secs(&e), [(1.0, 2.0, 1.0), (3.0, 5.0, 2.0)]);
        assert!(e.pieces[0].fade_out > 0.0);
        e.join(1);
        e.remove(0, true);
        assert_eq!(secs(&e), [(3.0, 5.0, 1.0)]);
    }

    #[test]
    fn long_pauses_get_short_and_the_ends_stay() {
        let mut e = Edit::span(0.0, 6.0, 0.0);
        // Silent before 1, from 2 to 3, and after 5.
        let quiet = |t: f64| !(0.999..1.999).contains(&t) && !(2.999..4.999).contains(&t);
        assert!(e.strip(0.1, quiet));
        assert_eq!(secs(&e), [(0.0, 2.05, 0.0), (2.95, 6.0, 2.05)]);
        assert!(!e.strip(0.11, quiet), "nothing more to do");
    }

    #[test]
    fn the_sound_is_the_pieces_and_nothing_else() {
        let src = vec![vec![1.0f32; 1000]];
        let mut e = Edit::span(0.1, 0.9, 0.0);
        e.cut(0.4, 0.6, false);
        e.pieces[1].gain_db = -6.0206;
        e.pieces[0].fade_in = 0.1;
        let out = &e.render(&src, 1000)[0];
        assert_eq!(out.len(), 800);
        assert!(out[0] < 0.02 && (out[150] - 1.0).abs() < 1e-6);
        assert_eq!(out[400], 0.0);
        assert!((out[700] - 0.5).abs() < 1e-3);
        assert_eq!(src[0][100], 1.0);
    }

    #[test]
    fn pieces_written_by_hand_are_made_to_fit() {
        let p = |from, to, at| Piece {
            from,
            to,
            at,
            gain_db: 99.0,
            fade_in: 9.0,
            fade_out: 9.0,
        };
        let e = Edit::checked(
            vec![
                p(1.0, 9.0, 0.5),
                p(0.0, 1.0, 0.0),
                p(3.0, 2.0, 0.0),
                p(f64::NAN, 2.0, 0.0),
            ],
            2.0,
        );
        assert_eq!(secs(&e), [(0.0, 1.0, 0.0), (1.0, 2.0, 1.0)]);
        assert_eq!(e.pieces[0].gain_db, MAX_GAIN);
        assert!(e.pieces[0].fade_in + e.pieces[0].fade_out <= 1.0 + 1e-9);
    }
}
