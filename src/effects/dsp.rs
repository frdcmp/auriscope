//! The signal processing the effects are made of. Everything works on one
//! channel at a time and at any sample rate.

use std::f64::consts::TAU;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    LowPass,
    HighPass,
    Bell(f64),
    LowShelf(f64),
    HighShelf(f64),
}

/// The coefficients of a two-pole filter (the well-known "cookbook" ones).
fn coefficients(shape: Shape, hz: f64, q: f64, rate: f64) -> [f64; 5] {
    let w = TAU * hz.clamp(10.0, rate * 0.45) / rate;
    let (s, c) = w.sin_cos();
    let l = s / 2.0 / q.max(0.05);
    let (b0, b1, b2, a0, a1, a2) = match shape {
        Shape::LowPass => {
            let b = (1.0 - c) / 2.0;
            (b, 2.0 * b, b, 1.0 + l, -2.0 * c, 1.0 - l)
        }
        Shape::HighPass => {
            let b = (1.0 + c) / 2.0;
            (b, -2.0 * b, b, 1.0 + l, -2.0 * c, 1.0 - l)
        }
        Shape::Bell(db) => {
            let a = 10f64.powf(db / 40.0);
            (
                1.0 + l * a,
                -2.0 * c,
                1.0 - l * a,
                1.0 + l / a,
                -2.0 * c,
                1.0 - l / a,
            )
        }
        Shape::LowShelf(db) | Shape::HighShelf(db) => {
            let a = 10f64.powf(db / 40.0);
            // The high shelf is the low one with the cosine turned over.
            let (c, sign) = match shape {
                Shape::LowShelf(_) => (c, 1.0),
                _ => (-c, -1.0),
            };
            let k = 2.0 * a.sqrt() * l;
            let (up, down) = (a + 1.0, a - 1.0);
            (
                a * (up - down * c + k),
                sign * 2.0 * a * (down - up * c),
                a * (up - down * c - k),
                up + down * c + k,
                sign * -2.0 * (down + up * c),
                up + down * c - k,
            )
        }
    };
    [b0 / a0, b1 / a0, b2 / a0, a1 / a0, a2 / a0]
}

/// A two-pole filter at work.
#[derive(Debug, Clone)]
pub struct Biquad {
    pub k: [f64; 5],
    z: [f64; 4],
}

impl Biquad {
    pub fn new(shape: Shape, hz: f64, q: f64, rate: f64) -> Self {
        Self {
            k: coefficients(shape, hz, q, rate),
            z: [0.0; 4],
        }
    }

    /// Another filter from here on, with what it has heard so far.
    pub fn turn(&mut self, shape: Shape, hz: f64, q: f64, rate: f64) {
        self.k = coefficients(shape, hz, q, rate);
    }

    /// As if it had heard nothing.
    pub fn clear(&mut self) {
        self.z = [0.0; 4];
    }

    pub fn run(&mut self, x: &mut [f32]) {
        let k = self.k;
        let [mut x1, mut x2, mut y1, mut y2] = self.z;
        for s in x {
            let v = f64::from(*s);
            let y = k[0] * v + k[1] * x1 + k[2] * x2 - k[3] * y1 - k[4] * y2;
            (x2, x1, y2, y1) = (x1, v, y1, y);
            *s = y as f32;
        }
        self.z = [x1, x2, y1, y2];
    }
}

pub fn filter(x: &[f32], shape: Shape, hz: f64, q: f64, rate: f64) -> Vec<f32> {
    let mut out = x.to_vec();
    Biquad::new(shape, hz, q, rate).run(&mut out);
    out
}

/// What a filter does to one frequency, in dB. For drawing an EQ's curve.
pub fn response_db(shape: Shape, hz: f64, q: f64, rate: f64, at_hz: f64) -> f64 {
    let k = coefficients(shape, hz, q, rate);
    let w = TAU * at_hz / rate;
    let part = |a: f64, b: f64, c: f64| {
        let re = a + b * w.cos() + c * (2.0 * w).cos();
        let im = b * w.sin() + c * (2.0 * w).sin();
        re * re + im * im
    };
    10.0 * (part(k[0], k[1], k[2]) / part(1.0, k[3], k[4]))
        .max(1e-12)
        .log10()
}

/// The value at a place between two samples (cubic).
pub fn at(x: &[f32], p: f64) -> f32 {
    if p < 0.0 {
        return 0.0;
    }
    let i = p as usize;
    let g = |k: usize| x.get(k).copied().unwrap_or(0.0);
    let (a, b, c, d) = (g(i.saturating_sub(1)), g(i), g(i + 1), g(i + 2));
    let t = (p - i as f64) as f32;
    b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
}

/// Faster or slower, like a tape: the pitch goes with it.
pub fn resample(x: &[f32], by: f64, rate: f64) -> Vec<f32> {
    let low;
    // Speeding up is filtered first, or the highs would fold back.
    let x = if by > 1.02 {
        let hz = rate * 0.45 / by;
        low = filter(
            &filter(x, Shape::LowPass, hz, 0.54, rate),
            Shape::LowPass,
            hz,
            1.3,
            rate,
        );
        &low[..]
    } else {
        x
    };
    (0..(x.len() as f64 / by) as usize)
        .map(|i| at(x, i as f64 * by))
        .collect()
}

/// Longer or shorter at the same pitch (WSOLA). The channels go together, or
/// the stereo picture would wander.
pub fn stretch(channels: &[Vec<f32>], by: f64, rate: f64) -> Vec<Vec<f32>> {
    // 43 ms: two or three periods of a deep voice.
    let win = ((rate * 0.043) as usize / 2 * 2).max(64);
    let (hop, seek) = (win / 2, (win / 4) as isize);
    let n = channels[0].len();
    if (by - 1.0).abs() < 1e-4 {
        return channels.to_vec();
    }
    if n < win * 2 {
        // Too short to be cut in pieces.
        return channels
            .iter()
            .map(|c| resample(c, 1.0 / by, rate))
            .collect();
    }
    let mid: Vec<f32> = (0..n)
        .map(|i| channels.iter().map(|c| c[i]).sum())
        .collect();
    let w: Vec<f32> = (0..win)
        .map(|i| (0.5 - 0.5 * (TAU * i as f64 / win as f64).cos()) as f32)
        .collect();
    let total = (n as f64 * by) as usize;
    let mut out = vec![vec![0f32; total + win]; channels.len()];
    let mut norm = vec![0f32; total + win];
    let (mut o, mut last) = (0usize, 0usize);
    while o < total {
        let want = (o as f64 / by) as isize;
        let mut best = (f32::MIN, want.clamp(0, (n - win) as isize) as usize);
        // What would have come next is what the new piece must look like.
        let next = last + hop;
        if o > 0 && next + hop <= n {
            for d in (-seek..=seek).step_by(4) {
                let c = want + d;
                if c < 0 || c as usize + win > n {
                    continue;
                }
                let c = c as usize;
                let (mut dot, mut energy) = (0f32, 1e-6f32);
                for k in (0..hop).step_by(4) {
                    dot += mid[next + k] * mid[c + k];
                    energy += mid[c + k] * mid[c + k];
                }
                let score = dot / energy.sqrt();
                if score > best.0 {
                    best = (score, c);
                }
            }
        }
        last = best.1;
        for (to, from) in out.iter_mut().zip(channels) {
            for k in 0..win {
                to[o + k] += from[last + k] * w[k];
            }
        }
        for k in 0..win {
            norm[o + k] += w[k];
        }
        o += hop;
    }
    for c in &mut out {
        for (v, k) in c.iter_mut().zip(&norm) {
            if *k > 0.05 {
                *v /= k;
            }
        }
        c.truncate(total);
    }
    out
}

/// Another pitch, the same length.
pub fn pitch(channels: &[Vec<f32>], semitones: f64, rate: f64) -> Vec<Vec<f32>> {
    let by = 2f64.powf(semitones / 12.0);
    let n = channels[0].len();
    stretch(channels, by, rate)
        .iter()
        .map(|c| {
            let mut c = resample(c, by, rate);
            c.resize(n, 0.0);
            c
        })
        .collect()
}

/// One of a reverb's eight echoes that feed themselves. `spread` moves their
/// lengths a little, so that two channels hear two sides of the same room.
pub struct Comb {
    line: Vec<f32>,
    k: usize,
    low: f32,
    back: f32,
}

impl Comb {
    pub fn all(size: f64, spread: usize, rate: f64) -> Vec<Self> {
        let scale = rate / 44_100.0 * (0.45 + 0.75 * size);
        [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617]
            .map(|d| Self {
                line: vec![0.0; (((d + spread) as f64 * scale) as usize).max(1)],
                k: 0,
                low: 0.0,
                back: 0.0,
            })
            .into()
    }

    /// Each keeps what makes it die by 60 dB in about this long.
    pub fn last(&mut self, tail: f64, rate: f64) {
        let turns = self.line.len() as f64 / rate / (tail * 1.1).max(0.15);
        self.back = 10f64.powf(-3.0 * turns) as f32;
    }

    pub fn step(&mut self, dry: f32, dark: f32) -> f32 {
        let y = self.line[self.k];
        self.low = y * (1.0 - dark) + self.low * dark;
        self.line[self.k] = dry + self.low * self.back;
        self.k = (self.k + 1) % self.line.len();
        y * 0.16
    }
}

/// And one of its three all-passes, that blur them.
pub struct Pass {
    line: Vec<f32>,
    k: usize,
}

impl Pass {
    pub fn all(spread: usize, rate: f64) -> Vec<Self> {
        [556, 341, 225]
            .map(|d| Self {
                line: vec![0.0; (((d + spread) as f64 * rate / 44_100.0) as usize).max(1)],
                k: 0,
            })
            .into()
    }

    pub fn step(&mut self, x: f32) -> f32 {
        let y = self.line[self.k];
        let z = x + y * 0.5;
        self.line[self.k] = z;
        self.k = (self.k + 1) % self.line.len();
        y - z * 0.5
    }
}

/// The last samples of a channel, read at places between them.
#[derive(Clone)]
pub struct Past {
    line: Vec<f32>,
    /// Where the next one goes.
    k: usize,
}

impl Past {
    pub fn new(long: usize) -> Self {
        Self {
            line: vec![0.0; long.max(8)],
            k: 0,
        }
    }

    pub fn push(&mut self, v: f32) {
        self.line[self.k] = v;
        self.k = (self.k + 1) % self.line.len();
    }

    /// `back` samples ago; 1 is the last that was put in.
    pub fn ago(&self, back: usize) -> f32 {
        let n = self.line.len();
        self.line[(self.k + n - back.clamp(1, n)) % n]
    }

    /// Cubic, `late` samples behind the one that is about to be put in.
    pub fn at(&self, late: f64) -> f32 {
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

/// The longest a delayed sound of vibrato, chorus or flanger goes back.
pub const BACK_SECS: f64 = 0.06;

/// What goes round and round, as a wobble does: where it is, in turns.
#[derive(Clone, Copy, Default)]
pub struct Wobble {
    at: f64,
}

impl Wobble {
    /// For a block of `n` samples at `hz`: where each of them is, in turns.
    /// The next block goes on from there.
    pub fn block(&mut self, hz: f64, rate: f64, n: usize) -> impl Fn(usize) -> f64 + use<> {
        let (from, step) = (self.at, hz / rate);
        self.at = (from + step * n as f64).fract();
        move |i| from + step * i as f64
    }
}

/// A sine at a place, in turns.
pub fn sine(turn: f64) -> f32 {
    (TAU * turn).sin() as f32
}
