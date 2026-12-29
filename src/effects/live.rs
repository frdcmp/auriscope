//! The effects that work on a sound as it goes by, a block at a time. Playing
//! and exporting run the same ones, so the file is what was heard.

use std::f64::consts::TAU;

use super::amp::Amp;
use super::dsp::{Biquad, Comb, Pass};
use super::{Effect, amp};

/// The longest a delayed sound of vibrato, chorus or flanger goes back.
const BACK_SECS: f64 = 0.06;

/// The last samples of a channel, read at places between them.
#[derive(Clone)]
struct Past {
    line: Vec<f32>,
    /// Where the next one goes.
    k: usize,
}

impl Past {
    fn new(long: usize) -> Self {
        Self {
            line: vec![0.0; long.max(8)],
            k: 0,
        }
    }

    fn push(&mut self, v: f32) {
        self.line[self.k] = v;
        self.k = (self.k + 1) % self.line.len();
    }

    /// `back` samples ago; 1 is the last that was put in.
    fn ago(&self, back: usize) -> f32 {
        let n = self.line.len();
        self.line[(self.k + n - back.clamp(1, n)) % n]
    }

    /// Cubic, `late` samples behind the one that is about to be put in.
    fn at(&self, late: f64) -> f32 {
        let late = late.clamp(3.0, self.line.len() as f64 - 3.0);
        let i = late.ceil() as usize;
        let t = (i as f64 - late) as f32;
        let (a, b, c, d) = (
            self.ago(i + 1),
            self.ago(i),
            self.ago(i - 1),
            self.ago(i - 2),
        );
        b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
    }
}

struct Room {
    size: f64,
    combs: Vec<Comb>,
    passes: Vec<Pass>,
    pre: Past,
}

enum State {
    /// Nothing to remember.
    Plain,
    /// For each band, one for each channel.
    Eq(Vec<Vec<Biquad>>),
    Dynamics {
        level: f32,
        gain: f32,
    },
    /// The phase and the value that is held, for each channel.
    Crush(Vec<(f64, f32)>),
    Lines(Vec<Past>),
    /// And the highs that were taken away so far.
    Echo(Vec<(Past, f32)>),
    Room(Vec<Room>),
    Amp(Box<Amp>),
}

/// An effect at work.
pub struct Live {
    effect: Effect,
    rate: f64,
    channels: usize,
    /// Of what shakes, in turns.
    phase: f64,
    state: State,
}

impl Live {
    /// `None` for an effect that needs the whole sound, see [`Effect::whole`].
    pub fn new(effect: &Effect, rate: f64, channels: usize) -> Option<Self> {
        if effect.whole() {
            return None;
        }
        let mut new = Self {
            effect: effect.clone(),
            rate,
            channels,
            phase: 0.0,
            state: State::Plain,
        };
        new.clear();
        Some(new)
    }

    /// Forgets what went by.
    pub fn clear(&mut self) {
        let (rate, n) = (self.rate, self.channels);
        self.phase = 0.0;
        self.state = match self.effect.kind.key {
            "eq" => State::Eq(self.filters()),
            "gate" => State::Dynamics {
                level: 0.0,
                gain: 0.0,
            },
            "compressor" => State::Dynamics {
                level: 0.0,
                gain: 1.0,
            },
            "crush" => State::Crush(vec![(1.0, 0.0); n]),
            "vibrato" | "chorus" | "flanger" => {
                State::Lines(vec![Past::new((rate * BACK_SECS) as usize); n])
            }
            "delay" => {
                let longest = self.effect.param("time_ms").map_or(3000.0, |p| p.max);
                let line = Past::new((longest / 1000.0 * rate) as usize + 2);
                State::Echo(vec![(line, 0.0); n])
            }
            "reverb" => State::Room((0..n).map(|side| self.room(side)).collect()),
            "amp" => State::Amp(Box::new(Amp::new(&self.effect, rate))),
            _ => State::Plain,
        };
    }

    fn filters(&self) -> Vec<Vec<Biquad>> {
        let bands = self.effect.bands.iter();
        bands
            .map(|b| vec![Biquad::new(b.shape(), b.hz, b.q, self.rate); self.channels])
            .collect()
    }

    fn room(&self, side: usize) -> Room {
        let size = self.effect.get("size");
        let longest = self.effect.param("pre_ms").map_or(500.0, |p| p.max);
        Room {
            size,
            combs: Comb::all(size, side * 23, self.rate),
            passes: Pass::all(side * 23, self.rate),
            pre: Past::new((longest / 1000.0 * self.rate) as usize + 2),
        }
    }

    /// The same effect with its knobs moved: what rings goes on ringing.
    /// `false`: it is another effect.
    pub fn turn(&mut self, effect: &Effect) -> bool {
        if effect.kind.key != self.effect.kind.key {
            return false;
        }
        if *effect == self.effect {
            return true;
        }
        self.effect = effect.clone();
        let fresh = self.filters();
        match &mut self.state {
            State::Eq(bands) => {
                bands.truncate(fresh.len());
                for (i, new) in fresh.into_iter().enumerate() {
                    match bands.get_mut(i) {
                        Some(old) => {
                            for (o, n) in old.iter_mut().zip(new) {
                                o.k = n.k;
                            }
                        }
                        None => bands.push(new),
                    }
                }
            }
            State::Room(rooms) if rooms.iter().any(|r| r.size != effect.get("size")) => {
                self.clear();
            }
            State::Amp(amp) if !amp.is_of(effect) => self.clear(),
            _ => {}
        }
        true
    }

    /// Works on the first `n` samples of each channel, in place.
    pub fn run(&mut self, ch: &mut [Vec<f32>], n: usize) {
        let rate = self.rate;
        let e = &self.effect;
        let v = |key: &str| e.get(key);
        let ms = |key: &str| e.get(key) / 1000.0 * rate;
        let from = self.phase;
        let step = if e.param("hz").is_some() {
            v("hz")
        } else {
            0.0
        } / rate;
        let turn = |i: usize| from + step * i as f64;
        let wave = |i: usize| (TAU * turn(i)).sin() as f32;
        match (&mut self.state, e.kind.key) {
            (State::Eq(bands), _) => {
                for band in bands {
                    for (f, x) in band.iter_mut().zip(ch.iter_mut()) {
                        f.run(&mut x[..n]);
                    }
                }
            }
            (State::Dynamics { level, gain }, key) => {
                let gate = key == "gate";
                let threshold = v(if gate { "under_db" } else { "over_db" }) as f32;
                let (ratio, makeup) = (v("ratio").max(1.0) as f32, amp(v("makeup_db")));
                let release = (-1.0 / (rate * 0.05)).exp() as f32;
                let speed = |secs: f64| 1.0 - (-1.0 / (rate * secs)).exp() as f32;
                // A gate opens at once and closes slowly; a compressor grips
                // at once and lets go slowly.
                let (fast, slow) = (speed(0.005), speed(0.035));
                for i in 0..n {
                    let now = ch.iter().fold(0f32, |m, c| m.max(c[i].abs()));
                    *level = now.max(*level * release);
                    let db = 20.0 * level.max(1e-6).log10();
                    let want = match gate {
                        true if db < threshold => 0.0,
                        true => 1.0,
                        false if db > threshold => {
                            amp(f64::from((threshold - db) * (1.0 - 1.0 / ratio)))
                        }
                        false => 1.0,
                    };
                    *gain += (want - *gain) * if (want < *gain) != gate { fast } else { slow };
                    let by = if gate { *gain } else { *gain * makeup };
                    ch.iter_mut().for_each(|c| c[i] *= by);
                }
            }
            (State::Crush(held), _) => {
                let (steps, step) = (2f64.powf(v("bits") - 1.0) as f32, v("rate_hz") / rate);
                for ((phase, held), x) in held.iter_mut().zip(ch) {
                    for s in &mut x[..n] {
                        *phase += step;
                        if *phase >= 1.0 {
                            *phase = phase.fract();
                            *held = (*s * steps).round() / steps;
                        }
                        *s = *held;
                    }
                }
            }
            (State::Lines(lines), "vibrato") => {
                let depth = ms("depth_ms");
                for (line, x) in lines.iter_mut().zip(ch) {
                    for (i, s) in x[..n].iter_mut().enumerate() {
                        let y = line.at(3.0 + depth * (1.0 + f64::from(wave(i))));
                        line.push(*s);
                        *s = y;
                    }
                }
            }
            (State::Lines(lines), key) => {
                let flanger = key == "flanger";
                let base = rate * if flanger { 0.0005 } else { 0.008 };
                let back = if flanger { v("feedback") as f32 } else { 0.0 };
                let (depth, wet) = (ms("depth_ms"), v("wet") as f32);
                for (side, (line, x)) in lines.iter_mut().zip(ch).enumerate() {
                    for (i, s) in x[..n].iter_mut().enumerate() {
                        let turn = turn(i) + side as f64 * 0.25;
                        let late = base + depth * (0.5 + 0.5 * (TAU * turn).sin());
                        let y = line.at(late);
                        line.push(*s + y * back);
                        *s = *s * (1.0 - wet) + y * wet;
                    }
                }
            }
            (State::Echo(lines), _) => {
                let late = (ms("time_ms") as usize).max(1);
                let (back, dark) = (v("feedback") as f32, v("dark") as f32);
                let wet = v("wet") as f32;
                for ((line, low), x) in lines.iter_mut().zip(ch) {
                    for s in &mut x[..n] {
                        *low = line.ago(late) * (1.0 - dark) + *low * dark;
                        line.push(*s + *low * back);
                        *s += *low * wet;
                    }
                }
            }
            (State::Room(rooms), _) => {
                let (tail, wet) = (v("tail_secs"), v("wet") as f32);
                let (dark, pre) = (v("dark") as f32, ms("pre_ms") as usize);
                for (room, x) in rooms.iter_mut().zip(ch) {
                    room.combs.iter_mut().for_each(|c| c.last(tail, rate));
                    for s in &mut x[..n] {
                        room.pre.push(*s);
                        let dry = room.pre.ago(pre + 1);
                        let y = room.combs.iter_mut().map(|c| c.step(dry, dark)).sum();
                        let y = room.passes.iter_mut().fold(y, |y, p| p.step(y));
                        *s = y * wet * 1.5 + *s * (1.0 - wet * 0.5);
                    }
                }
            }
            (State::Amp(amp), _) => amp.run(e, ch, n),
            (State::Plain, "gain") => {
                let by = amp(v("db"));
                ch.iter_mut()
                    .flat_map(|c| &mut c[..n])
                    .for_each(|s| *s *= by);
            }
            (State::Plain, "ring") => {
                let wet = v("wet") as f32;
                for x in ch {
                    for (i, s) in x[..n].iter_mut().enumerate() {
                        *s = *s * (1.0 - wet) + *s * wave(i) * wet;
                    }
                }
            }
            (State::Plain, "tremolo") => {
                let d = v("depth") as f32;
                for x in ch {
                    for (i, s) in x[..n].iter_mut().enumerate() {
                        *s *= 1.0 - d * (0.5 + 0.5 * wave(i));
                    }
                }
            }
            _ => {}
        }
        self.phase = turn(n).fract();
    }
}
