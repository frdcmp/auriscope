//! The script recorder's flow, line after line: the reference, the count, the
//! recording, and on to the next that has none.

use std::time::{Duration, Instant};

use auriscope::audio::Engine;
use serde::{Deserialize, Serialize};

/// What the person chose for it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Flow {
    /// The reference is heard first.
    pub reference: bool,
    /// Seconds counted down; 0: none.
    pub count: u32,
    pub beep: bool,
    /// The recording ends by itself, after the voice.
    pub silence: bool,
    /// On to the next line; else it waits.
    pub next: bool,
}

impl Default for Flow {
    fn default() -> Self {
        Self {
            reference: true,
            count: 3,
            beep: true,
            silence: true,
            next: true,
        }
    }
}

pub const COUNTS: [u32; 6] = [0, 1, 2, 3, 4, 5];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    /// The line is there to be read, a moment before it begins.
    Rest,
    Reference,
    Count,
    Record,
}

impl Step {
    pub fn name(self) -> &'static str {
        match self {
            Self::Rest => "rest",
            Self::Reference => "reference",
            Self::Count => "count",
            Self::Record => "record",
        }
    }
}

pub const REST: Duration = Duration::from_millis(900);
/// It records from a little before the count is over: some speak early.
const EARLY: f64 = 0.2;

pub struct Run {
    pub step: Step,
    pub since: Instant,
    /// How many are counted, and what beeps.
    count: u32,
    beeps: Option<Engine>,
}

impl Run {
    pub fn at(step: Step) -> Self {
        Self {
            step,
            since: Instant::now(),
            count: 0,
            beeps: None,
        }
    }

    pub fn counting(count: u32, beeps: Option<Engine>) -> Self {
        Self {
            count,
            beeps,
            ..Self::at(Step::Count)
        }
    }

    /// Seconds of the count so far: with beeps, as they are heard.
    fn counted(&self) -> f64 {
        match &self.beeps {
            Some(e) if e.is_playing() => e.playhead() as f64 / f64::from(HZ),
            Some(_) => f64::from(self.count),
            None => self.since.elapsed().as_secs_f64(),
        }
    }

    pub fn counted_down(&self) -> bool {
        self.counted() >= f64::from(self.count) - EARLY
    }

    /// The number to show, and how much of the count is over.
    pub fn number(&self) -> (u32, f32) {
        let (all, now) = (f64::from(self.count), self.counted());
        let left = (all - now).ceil().clamp(1.0, all.max(1.0));
        (left as u32, (now / all.max(1.0)).min(1.0) as f32)
    }
}

pub const HZ: u32 = 48_000;

/// A tone, soft at both ends or it clicks.
pub fn tone(hz: f32, long: usize) -> impl Iterator<Item = f32> {
    (0..long).map(move |i| {
        let edge = i.min(long - 1 - i) as f32 / 960.0;
        (std::f32::consts::TAU * hz * i as f32 / HZ as f32).sin() * 0.1 * edge.min(1.0)
    })
}

/// One at each second. The voice begins where the next would be.
pub fn count(n: u32) -> Vec<f32> {
    let second = HZ as usize;
    let beep = second / 10;
    let one = || tone(1000.0, beep).chain(std::iter::repeat_n(0.0, second - beep));
    (0..n).flat_map(|_| one()).collect()
}

/// How much voice there is before its end is looked for, and how long the silence
/// after it is.
const VOICE: f64 = 0.12;
const AFTER: f64 = 1.2;

/// Somebody spoke, and has been silent since. `bins`: the lowest and the highest
/// of each `long` seconds.
pub fn has_said(bins: &[(f32, f32)], long: f64) -> bool {
    let tail = (AFTER / long) as usize;
    if bins.len() <= tail {
        return false;
    }
    let loud: Vec<f32> = bins.iter().map(|(a, b)| b.max(-a)).collect();
    // The room: the quieter part of what was heard.
    let mut all = loud.clone();
    let tenth = all.len() / 10;
    let room = *all.select_nth_unstable_by(tenth, f32::total_cmp).1;
    let voice = (room * 3.0).clamp(0.006, 0.05);
    let (said, after) = loud.split_at(loud.len() - tail);
    let spoken = said.iter().filter(|p| **p > voice).count();
    // A click is not a word.
    let still = after.iter().filter(|p| **p > voice).count();
    spoken as f64 * long >= VOICE && still as f64 * long < 0.02
}

/// The line after this one that has no recording, or the first from the start.
pub fn next(lines: &[usize], now: usize, has: impl Fn(usize) -> bool) -> Option<usize> {
    let after = lines.iter().filter(|l| **l > now);
    let before = lines.iter().filter(|l| **l < now);
    after.chain(before).copied().find(|l| !has(*l))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: f64 = 0.004;

    fn heard(parts: &[(f64, f32)]) -> Vec<(f32, f32)> {
        let bins = parts.iter().flat_map(|(secs, level)| {
            // It goes up and down, as voices and rooms do.
            let of = move |i: usize| level * (0.6 + 0.4 * ((i * 7 % 10) as f32 / 10.0));
            (0..(secs / LONG).round() as usize).map(move |i| (-of(i), of(i)))
        });
        bins.collect()
    }

    #[test]
    fn it_ends_after_the_voice() {
        let room = 0.002;
        assert!(!has_said(&heard(&[(6.0, room)]), LONG), "nobody spoke");
        assert!(!has_said(&heard(&[(0.5, room), (2.0, 0.3)]), LONG));
        let pause = [(0.5, room), (1.0, 0.3), (0.8, room)];
        assert!(!has_said(&heard(&pause), LONG), "a pause in the line");
        let over = [(0.5, room), (1.0, 0.3), (1.3, room)];
        assert!(has_said(&heard(&over), LONG));
        // A loud room, and a quiet voice in a quiet one.
        let fan = [(0.5, 0.012), (1.0, 0.3), (1.3, 0.012)];
        assert!(has_said(&heard(&fan), LONG));
        let whisper = [(0.5, 0.0005), (1.0, 0.02), (1.3, 0.0005)];
        assert!(has_said(&heard(&whisper), LONG));
        let click = [(0.5, room), (0.01, 0.5), (2.0, room)];
        assert!(!has_said(&heard(&click), LONG));
    }

    #[test]
    fn it_goes_to_the_next_that_waits() {
        let has = |l: usize| [1, 4].contains(&l);
        assert_eq!(next(&[0, 1, 2, 4], 0, has), Some(2));
        assert_eq!(next(&[0, 1, 2, 4], 2, has), Some(0));
        assert_eq!(next(&[1, 2, 4], 2, has), None);
    }

    #[test]
    fn a_beep_for_each_second() {
        let all = count(3);
        assert_eq!(all.len(), 3 * HZ as usize);
        let peak = |from: f64, to: f64| {
            let at = |t: f64| (t * f64::from(HZ)) as usize;
            all[at(from)..at(to)].iter().fold(0.0f32, |a, s| a.max(*s))
        };
        assert!(peak(1.0, 1.1) > 0.09 && peak(2.0, 2.1) > 0.09);
        assert!(peak(1.2, 1.9) == 0.0 && peak(2.2, 3.0) == 0.0);
    }
}
