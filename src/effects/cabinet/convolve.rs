//! A cabinet, as what it answers to a click: every sample that goes by rings as
//! the click did. The beginning is done sample by sample, so nothing is late; the
//! rest in blocks, as spectra, or it would cost too much.

use std::sync::Arc;

use realfft::num_complex::Complex;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};

/// A block of the rest. The beginning is as long.
const PART: usize = 128;
/// What is longer than this is not of a cabinet, and is cut.
pub const LONGEST_SECS: f64 = 0.5;

#[derive(Clone)]
pub struct Cabinet {
    /// The first taps, the last of them first.
    head: Vec<f32>,
    /// The last samples that went in, twice over: a stretch of them is whole
    /// wherever it starts.
    recent: Vec<f32>,
    next: usize,
    /// The taps after the first, a block each, as spectra.
    parts: Vec<Vec<Complex<f32>>>,
    /// The spectra of the last blocks that went in, each with the one before it.
    past: Vec<Vec<Complex<f32>>>,
    newest: usize,
    /// The block before, and the one that is going in.
    frame: Vec<f32>,
    filled: usize,
    /// What the rest gives for the block that is going in.
    ready: Vec<f32>,
    sum: Vec<Complex<f32>>,
    time: Vec<f32>,
    scratch: Vec<Complex<f32>>,
    forward: Arc<dyn RealToComplex<f32>>,
    inverse: Arc<dyn ComplexToReal<f32>>,
}

impl Cabinet {
    pub fn new(taps: &[f32]) -> Self {
        let mut planner = RealFftPlanner::<f32>::new();
        let forward = planner.plan_fft_forward(2 * PART);
        let inverse = planner.plan_fft_inverse(2 * PART);
        let mut scratch = forward.make_scratch_vec();
        scratch.resize(
            scratch.len().max(inverse.get_scratch_len()),
            Complex::default(),
        );
        let mut head = vec![0.0; PART];
        for (h, t) in head.iter_mut().rev().zip(taps) {
            *h = *t;
        }
        let rest = taps.get(PART..).unwrap_or_default();
        let parts = rest.chunks(PART).map(|part| {
            let mut time = vec![0.0; 2 * PART];
            time[..part.len()].copy_from_slice(part);
            let mut spectrum = forward.make_output_vec();
            let done = forward.process_with_scratch(&mut time, &mut spectrum, &mut scratch);
            debug_assert!(done.is_ok());
            spectrum
        });
        let parts: Vec<_> = parts.collect();
        Self {
            head,
            recent: vec![0.0; 2 * PART],
            next: 0,
            past: vec![forward.make_output_vec(); parts.len()],
            parts,
            newest: 0,
            frame: vec![0.0; 2 * PART],
            filled: 0,
            ready: vec![0.0; PART],
            sum: forward.make_output_vec(),
            time: vec![0.0; 2 * PART],
            scratch,
            forward,
            inverse,
        }
    }

    /// Forgets what went by.
    pub fn clear(&mut self) {
        self.recent.fill(0.0);
        self.frame.fill(0.0);
        self.ready.fill(0.0);
        let past = self.past.iter_mut();
        past.for_each(|p| p.fill(Complex::default()));
        (self.next, self.newest, self.filled) = (0, 0, 0);
    }

    /// In place.
    pub fn run(&mut self, x: &mut [f32]) {
        for s in x {
            self.recent[self.next] = *s;
            self.recent[self.next + PART] = *s;
            self.next = (self.next + 1) % PART;
            self.frame[PART + self.filled] = *s;
            let last = &self.recent[self.next..self.next + PART];
            let first: f32 = last.iter().zip(&self.head).map(|(x, h)| x * h).sum();
            *s = first + self.ready[self.filled];
            self.filled += 1;
            if self.filled == PART {
                self.block();
            }
        }
    }

    /// A block went in: what the rest gives for the next one.
    fn block(&mut self) {
        self.filled = 0;
        if self.parts.is_empty() {
            return;
        }
        let many = self.parts.len();
        self.newest = (self.newest + 1) % many;
        self.time.copy_from_slice(&self.frame);
        let spectrum = &mut self.past[self.newest];
        let done = (self.forward).process_with_scratch(&mut self.time, spectrum, &mut self.scratch);
        debug_assert!(done.is_ok());
        self.frame.copy_within(PART.., 0);
        self.sum.fill(Complex::default());
        for (back, part) in self.parts.iter().enumerate() {
            let then = &self.past[(self.newest + many - back) % many];
            for ((sum, x), h) in self.sum.iter_mut().zip(then).zip(part) {
                *sum += x * h;
            }
        }
        // What is left of a real sound has no such part.
        self.sum[PART].im = 0.0;
        self.sum[0].im = 0.0;
        let done =
            (self.inverse).process_with_scratch(&mut self.sum, &mut self.time, &mut self.scratch);
        debug_assert!(done.is_ok());
        let by = 1.0 / (2 * PART) as f32;
        for (r, t) in self.ready.iter_mut().zip(&self.time[PART..]) {
            *r = t * by;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_the_same_as_done_sample_by_sample() {
        // Neither a whole number of blocks, nor in the beginning only.
        for long in [1, 100, PART, PART + 1, 5 * PART + 77] {
            let tap = |i: usize| ((i * 7919) % 201) as f32 / 100.0 - 1.0;
            let taps: Vec<f32> = (0..long).map(tap).collect();
            let x: Vec<f32> = (0..2000).map(|i| tap(i * 3 + 1)).collect();
            let slow = |n: usize| -> f32 {
                let each = taps.iter().enumerate().filter(|(j, _)| *j <= n);
                each.map(|(j, h)| h * x[n - j]).sum()
            };
            let mut cabinet = Cabinet::new(&taps);
            let mut y = x.clone();
            // In stretches that are not its blocks.
            for stretch in y.chunks_mut(97) {
                cabinet.run(stretch);
            }
            for (n, y) in y.iter().enumerate() {
                assert!((y - slow(n)).abs() < 2e-3, "{long} taps, at {n}");
            }
        }
    }
}
