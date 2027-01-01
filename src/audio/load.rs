//! How much of its time the sound takes to be made: when that is all of it, there
//! is not enough sound, and it breaks.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A part of the graph, in seconds of sound.
const BIN_SECS: f64 = 0.1;
/// What is kept of it: 10 seconds.
const BINS: usize = 100;
/// The least that the highest is taken of: a block of three samples says nothing.
const PIECE_SECS: f64 = 0.0025;
/// With nothing new for so long, nothing is being made.
const STILL: Duration = Duration::from_millis(600);

/// A tenth of a second of sound. Loads are parts of its time: 1 is all of it.
#[derive(Debug, Clone)]
pub struct Bin {
    /// When it was made.
    pub when: Instant,
    pub mean: f64,
    /// The highest in it.
    pub most: f64,
}

/// How it is now.
#[derive(Debug, Clone, Default)]
pub struct Now {
    /// Over the last second.
    pub mean: f64,
    /// The highest of what is kept.
    pub most: f64,
    /// Of each part, over the last second.
    pub parts: Vec<f64>,
}

#[derive(Default)]
struct Sum {
    secs: f64,
    took: f64,
    parts: Vec<f64>,
}

impl Sum {
    fn add(&mut self, secs: f64, took: f64, parts: &[f64]) {
        self.secs += secs;
        self.took += took;
        self.parts.resize(parts.len(), 0.0);
        self.parts.iter_mut().zip(parts).for_each(|(a, b)| *a += b);
    }

    fn load(&self) -> f64 {
        self.took / self.secs.max(1e-9)
    }
}

#[derive(Default)]
struct Book {
    bins: VecDeque<(Bin, Sum)>,
    bin: Sum,
    most: f64,
    piece: Sum,
}

/// Whoever makes the sound writes in it, and whoever shows it reads. Not for a
/// callback: it has a lock.
#[derive(Clone, Default)]
pub struct Load(Arc<Mutex<Book>>);

impl Load {
    fn book(&self) -> std::sync::MutexGuard<'_, Book> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// So much sound was made, in so long, and each part of it: all in seconds.
    pub fn note(&self, secs: f64, took: f64, parts: &[f64]) {
        let mut b = self.book();
        b.piece.add(secs, took, &[]);
        if b.piece.secs >= PIECE_SECS {
            b.most = b.most.max(b.piece.load());
            b.piece = Sum::default();
        }
        b.bin.add(secs, took, parts);
        if b.bin.secs < BIN_SECS {
            return;
        }
        let sum = std::mem::take(&mut b.bin);
        let bin = Bin {
            when: Instant::now(),
            mean: sum.load(),
            most: std::mem::take(&mut b.most).max(sum.load()),
        };
        if b.bins.len() == BINS {
            b.bins.pop_front();
        }
        b.bins.push_back((bin, sum));
    }

    /// The last ones, the newest last.
    pub fn bins(&self) -> Vec<Bin> {
        self.book().bins.iter().map(|b| b.0.clone()).collect()
    }

    /// `None`: nothing is being made.
    pub fn now(&self) -> Option<Now> {
        let b = self.book();
        b.bins.back().filter(|l| l.0.when.elapsed() < STILL)?;
        let mut all = Sum::default();
        // Parts that are as many as now: tracks come and go.
        let many = b.bins.back().map_or(0, |l| l.1.parts.len());
        let last = b.bins.iter().rev().take((1.0 / BIN_SECS) as usize);
        for (_, s) in last.filter(|l| l.1.parts.len() == many) {
            all.add(s.secs, s.took, &s.parts);
        }
        Some(Now {
            mean: all.load(),
            most: b.bins.iter().map(|l| l.0.most).fold(0.0, f64::max),
            parts: all.parts.iter().map(|p| p / all.secs.max(1e-9)).collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_load_is_the_part_of_the_time_that_was_taken() {
        let load = Load::default();
        assert!(load.now().is_none());
        // 5 ms of sound at a time, half of that to make it; one takes longer.
        for i in 0..200 {
            let took = if i == 150 { 0.006 } else { 0.0025 };
            load.note(0.005, took, &[took * 0.8, took * 0.2]);
        }
        let now = load.now().unwrap();
        assert!((now.mean - 0.5035).abs() < 0.01, "{now:?}");
        assert!((now.most - 1.2).abs() < 0.01, "{now:?}");
        assert!((now.parts[0] / now.parts[1] - 4.0).abs() < 0.01);
        // No more than is shown is kept.
        (0..5000).for_each(|_| load.note(0.005, 0.001, &[0.001]));
        assert_eq!(load.bins().len(), BINS);
        let now = load.now().unwrap();
        assert!((now.most - 0.2).abs() < 0.01 && now.parts.len() == 1);
    }

    #[test]
    fn a_few_samples_by_themselves_are_no_peak() {
        let load = Load::default();
        for _ in 0..30_000 {
            // Three samples that took long, then many that did not.
            load.note(3.0 / 48_000.0, 0.0001, &[]);
            load.note(125.0 / 48_000.0, 0.0001, &[]);
        }
        assert!(load.now().unwrap().most < 0.12);
    }
}
