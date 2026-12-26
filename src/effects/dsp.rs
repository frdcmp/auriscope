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

pub fn filter(x: &[f32], shape: Shape, hz: f64, q: f64, rate: f64) -> Vec<f32> {
    let k = coefficients(shape, hz, q, rate);
    let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
    x.iter()
        .map(|v| {
            let v = f64::from(*v);
            let y = k[0] * v + k[1] * x1 + k[2] * x2 - k[3] * y1 - k[4] * y2;
            (x2, x1, y2, y1) = (x1, v, y1, y);
            y as f32
        })
        .collect()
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

/// Eight combs and three all-passes. `spread` moves their lengths a little,
/// so that two channels hear two sides of the same room.
#[allow(clippy::too_many_arguments)]
pub fn reverb(
    x: &[f32],
    out_len: usize,
    size: f64,
    tail: f64,
    dark: f32,
    pre: usize,
    spread: usize,
    rate: f64,
) -> Vec<f32> {
    let scale = rate / 44_100.0;
    let mut out = vec![0f32; out_len];
    for d in [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617] {
        let len = (((d + spread) as f64) * scale * (0.45 + 0.75 * size)) as usize;
        // Each keeps what makes it die by 60 dB in about the tail's length.
        let back = 10f64.powf(-3.0 * len as f64 / rate / (tail * 1.1).max(0.15)) as f32;
        let (mut line, mut k, mut low) = (vec![0f32; len.max(1)], 0, 0f32);
        for (i, v) in out.iter_mut().enumerate() {
            let y = line[k];
            low = y * (1.0 - dark) + low * dark;
            let dry = i
                .checked_sub(pre)
                .and_then(|i| x.get(i))
                .copied()
                .unwrap_or(0.0);
            line[k] = dry + low * back;
            k = (k + 1) % line.len();
            *v += y * 0.16;
        }
    }
    for d in [556, 341, 225] {
        let len = (((d + spread) as f64) * scale) as usize;
        let (mut line, mut k) = (vec![0f32; len.max(1)], 0);
        for v in &mut out {
            let y = line[k];
            let z = *v + y * 0.5;
            line[k] = z;
            *v = y - z * 0.5;
            k = (k + 1) % line.len();
        }
    }
    out
}
