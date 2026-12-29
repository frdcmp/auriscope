//! A model works at the rate it was made at: the sound goes there and comes back,
//! as it goes by. Twenty samples late or so, and as many come out as went in.

/// How many times the kernel crosses zero on each side.
const LOBES: f64 = 8.0;
/// The kernel is kept at so many places between two samples.
const PHASES: usize = 256;

fn sinc(x: f64) -> f64 {
    let at = std::f64::consts::PI * x;
    if x.abs() < 1e-9 { 1.0 } else { at.sin() / at }
}

/// One way: what goes in at one rate comes out at the other.
struct Turn {
    /// How far the next one is, in samples that went in.
    step: f64,
    /// So many samples before and after are in each one that comes out.
    half: usize,
    /// The kernel at each place, `2 * half` each.
    rows: Vec<f32>,
    /// What went in and is still needed.
    line: Vec<f32>,
    /// Where in it the next one is.
    at: f64,
}

impl Turn {
    /// `ahead`: so many more samples it stays behind.
    fn new(step: f64, ahead: usize, most: usize) -> Self {
        // Going down, what is too high for the new rate is taken away.
        let wide = step.max(1.0);
        let half = (LOBES * wide).ceil() as usize;
        let mut rows = Vec::with_capacity((PHASES + 1) * 2 * half);
        for p in 0..=PHASES {
            let part = p as f64 / PHASES as f64;
            let row = (0..2 * half).map(|k| {
                let x = (part + half as f64 - 1.0 - k as f64) / wide;
                if x.abs() < LOBES {
                    sinc(x) * sinc(x / LOBES)
                } else {
                    0.0
                }
            });
            let row: Vec<f64> = row.collect();
            let all: f64 = row.iter().sum();
            rows.extend(row.iter().map(|w| (w / all) as f32));
        }
        let mut line = Vec::with_capacity(2 * half + ahead + most + 8);
        line.resize(half - 1 + ahead, 0.0);
        Self {
            step,
            half,
            rows,
            line,
            at: (half - 1) as f64,
        }
    }

    /// How late what comes out is, in samples that went in.
    fn late(&self) -> usize {
        self.half
    }

    fn next(&mut self) -> Option<f32> {
        let i = self.at as usize;
        if i + self.half >= self.line.len() {
            return None;
        }
        let taps = 2 * self.half;
        let place = (self.at - i as f64) * PHASES as f64;
        let (row, between) = (place as usize, place.fract() as f32);
        let (a, b) = self.rows[row * taps..].split_at(taps);
        let x = &self.line[i + 1 - self.half..][..taps];
        let each = x.iter().zip(a).zip(b);
        let y = each.map(|((x, a), b)| x * (a + (b - a) * between)).sum();
        self.at += self.step;
        Some(y)
    }

    /// What is behind all that is still to come out goes.
    fn forget(&mut self) {
        let gone = (self.at as usize + 1).saturating_sub(self.half);
        self.line.drain(..gone.min(self.line.len()));
        self.at -= gone as f64;
    }

    /// All that can come out of what went in.
    fn all(&mut self, input: &[f32], out: &mut Vec<f32>) {
        self.line.extend_from_slice(input);
        while let Some(y) = self.next() {
            out.push(y);
        }
        self.forget();
    }

    /// As many as there is room for.
    fn fill(&mut self, input: &[f32], out: &mut [f32]) {
        self.line.extend_from_slice(input);
        for o in out {
            let y = self.next();
            debug_assert!(y.is_some(), "it is behind by enough");
            *o = y.unwrap_or(0.0);
        }
        self.forget();
    }
}

/// There and back.
pub struct Rates {
    there: Turn,
    back: Turn,
    between: Vec<f32>,
}

impl Rates {
    /// `most`: the longest stretch it is given at once.
    pub fn new(ours: f64, theirs: f64, most: usize) -> Self {
        let step = ours / theirs;
        let inside = (most as f64 / step).ceil() as usize + 2;
        let there = Turn::new(step, 0, most);
        // Behind by what the way there can be short of, at any time.
        let half = (LOBES * (1.0 / step).max(1.0)).ceil();
        let ahead = (half + 2.0 + (there.late() as f64 / step).ceil()) as usize;
        Self {
            there,
            back: Turn::new(1.0 / step, ahead, inside),
            between: Vec::with_capacity(inside),
        }
    }

    /// `inside` works on the sound at the other rate, in place.
    pub fn run(&mut self, x: &mut [f32], inside: impl FnOnce(&mut [f32])) {
        self.between.clear();
        self.there.all(x, &mut self.between);
        inside(&mut self.between);
        self.back.fill(&self.between, x);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_goes_there_and_comes_back_as_it_was() {
        for (ours, theirs) in [(44100.0, 48000.0), (96000.0, 48000.0), (48000.0, 44100.0)] {
            let mut rates = Rates::new(ours, theirs, 256);
            let tone = |i: f64| (std::f64::consts::TAU * 1000.0 * i / ours).sin() as f32;
            let was: Vec<f32> = (0..20_000).map(|i| tone(i as f64)).collect();
            let mut now = was.clone();
            // In stretches of every length, as they come when it plays.
            let (mut at, mut long, mut inside) = (0, 1, 0);
            while at < now.len() {
                let to = (at + long).min(now.len());
                rates.run(&mut now[at..to], |x| inside += x.len());
                (at, long) = (to, long % 256 + 37);
            }
            let wanted = now.len() as f64 * theirs / ours;
            assert!(
                (inside as f64 - wanted).abs() < 64.0,
                "{inside} of {wanted}"
            );
            // It is late by the same at any time, and not by whole samples: the
            // one that fits best is found.
            let apart = |late: f64| {
                let each = now[5000..7000].iter().enumerate();
                let each = each.map(|(i, a)| (a - tone((5000 + i) as f64 - late)).abs());
                each.fold(0f32, f32::max)
            };
            let whole = (0..80).map(f64::from);
            let near = whole.min_by(|a, b| apart(*a).total_cmp(&apart(*b)));
            let fine = (-100..100).map(|l| near.unwrap_or(0.0) + f64::from(l) / 100.0);
            let best = fine.map(apart).fold(1f32, f32::min);
            assert!(best < 0.003, "{ours} to {theirs}: {best}");
        }
    }
}
