//! A recording of a voice: where the voice is in it, and whether it will do.

use std::path::Path;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

use crate::analysis::stats::CLIP_THRESHOLD;
use crate::edit::Edit;

/// What is left around the voice. More after than before: a voice starts at
/// once and fades out.
const BEFORE_SECS: f64 = 0.06;
const AFTER_SECS: f64 = 0.12;
/// So that the ends don't click.
const EDGE_FADE: f64 = 0.005;
/// How far under its loudest instant a voice still counts as one. Further
/// down there are breaths, chairs and the key being pressed.
const VOICE_RANGE_DB: f32 = 25.0;

/// When a recording is worth a warning. Nothing here stops a person from
/// keeping it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Checks {
    pub min_peak_dbfs: f32,
    /// The voice's level over the room's.
    pub min_voice_over_noise_db: f32,
}

impl Default for Checks {
    fn default() -> Self {
        Self {
            min_peak_dbfs: -24.0,
            min_voice_over_noise_db: 20.0,
        }
    }
}

/// How long it should last, silence around it not counted.
pub type Limits = (Option<f64>, Option<f64>);

pub(crate) fn check_id(id: &str) -> Result<()> {
    let part_ok = |p: &str| {
        !p.is_empty()
            && !p.starts_with('.')
            && p.chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
    };
    if !id.split('/').all(part_ok) {
        bail!("“{id}” can't be a file name: letters, digits, _ - . and / for folders");
    }
    Ok(())
}

/// How long the voice in a sound lasts, the silence around it not counted.
pub fn voice_length(path: &Path) -> Option<f64> {
    let audio = crate::audio::decode_file(path, &|_| {})
        .inspect_err(|e| log::warn!("reference {}: {e:#}", path.display()))
        .ok()?;
    let m = Measure::of(audio.channels.first()?, audio.sample_rate());
    let secs = if m.voice_secs > 0.0 {
        m.voice_secs
    } else {
        audio.info.duration_secs()
    };
    (secs > 0.0).then_some(secs)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Problem {
    /// Nothing was said.
    Silent,
    Clipped,
    TooQuiet,
    Noisy,
    TooShort,
    TooLong,
    /// The voice was already there at the first instant, or still at the last.
    CutStart,
    CutEnd,
}

/// What a recording measures.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Measure {
    /// The whole recording.
    pub recorded_secs: f64,
    /// From the first sound to the last; 0: there is no voice.
    pub voice_secs: f64,
    pub voice_start_secs: f64,
    pub peak_dbfs: f32,
    pub noise_dbfs: f32,
    pub loudest_dbfs: f32,
    pub clipped_samples: usize,
    /// The voice was already there at the first instant, or still at the last.
    pub starts_cut: bool,
    pub ends_cut: bool,
}

/// The samples of the channel the voice is in. An interface with two inputs
/// records two channels, and the microphone is on one of them.
pub fn voice_channel(interleaved: &[f32], channels: usize) -> Vec<f32> {
    let channels = channels.max(1);
    let energy = |c: usize| -> f64 {
        interleaved
            .iter()
            .skip(c)
            .step_by(channels)
            .map(|s| f64::from(*s) * f64::from(*s))
            .sum()
    };
    let best = (0..channels)
        .map(|c| (c, energy(c)))
        // The first of equals: a mono microphone shown as stereo.
        .fold(
            (0, -1.0),
            |best, now| if now.1 > best.1 { now } else { best },
        )
        .0;
    interleaved
        .iter()
        .skip(best)
        .step_by(channels)
        .copied()
        .collect()
}

const FRAME_SECS: f64 = 0.01;

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-6).log10()
}

/// Without what is under a voice: a knock on the table, a hand on the
/// microphone. Two first-order high-passes; only for measuring.
fn without_thumps(samples: &[f32], rate: u32) -> Vec<f32> {
    const HZ: f32 = 200.0;
    let k = 1.0 / (1.0 + std::f32::consts::TAU * HZ / rate.max(1) as f32);
    let mut out = samples.to_vec();
    for _ in 0..2 {
        let (mut before, mut last) = (0.0, 0.0);
        for s in &mut out {
            last = k * (last + *s - before);
            before = std::mem::replace(s, last);
        }
    }
    out
}

impl Measure {
    pub fn of(samples: &[f32], rate: u32) -> Self {
        let secs = |n: usize| n as f64 / f64::from(rate.max(1));
        let peak = samples.iter().fold(0.0f32, |p, s| p.max(s.abs()));
        let size = ((f64::from(rate) * FRAME_SECS) as usize).max(1);
        let frames: Vec<f32> = without_thumps(samples, rate)
            .chunks(size)
            .map(|f| db((f.iter().map(|s| s * s).sum::<f32>() / f.len() as f32).sqrt()))
            .collect();
        let mut sorted = frames.clone();
        sorted.sort_by(f32::total_cmp);
        let at = |k: f64| {
            sorted
                .get(((sorted.len().max(1) - 1) as f64 * k) as usize)
                .copied()
                .unwrap_or(-120.0)
        };
        let (noise, loud) = (at(0.1), at(1.0));
        let mut out = Self {
            recorded_secs: secs(samples.len()),
            peak_dbfs: db(peak),
            noise_dbfs: noise,
            loudest_dbfs: loud,
            clipped_samples: samples.iter().filter(|s| s.abs() >= CLIP_THRESHOLD).count(),
            ..Self::default()
        };
        if db(peak) < -50.0 || loud - noise < 6.0 {
            return out;
        }
        // Voice is what stands out of the room, and is not a rustle beside it.
        let threshold = (noise + 10.0).max(loud - VOICE_RANGE_DB);
        // One frame alone is a click of the keyboard, not a voice.
        let on = |i: usize| frames[i] >= threshold;
        let pair = |i: &usize| on(*i) && on(*i + 1);
        let last = frames.len().saturating_sub(1);
        let ends = ((0..last).find(pair), (0..last).rev().find(pair));
        let (Some(first), Some(end)) = ends else {
            return out;
        };
        let to = ((end + 2) * size).min(samples.len());
        out.voice_start_secs = secs(first * size);
        out.voice_secs = secs(to - first * size);
        out.starts_cut = first == 0;
        out.ends_cut = end + 2 >= frames.len();
        out
    }

    /// What is wrong with it for a line this long.
    pub fn problems(&self, (min, max): Limits, checks: &Checks) -> Vec<Problem> {
        if self.voice_secs <= 0.0 {
            return vec![Problem::Silent];
        }
        let over_noise = self.loudest_dbfs - self.noise_dbfs;
        [
            (self.clipped_samples > 0, Problem::Clipped),
            (self.peak_dbfs < checks.min_peak_dbfs, Problem::TooQuiet),
            (over_noise < checks.min_voice_over_noise_db, Problem::Noisy),
            (min.is_some_and(|m| self.voice_secs < m), Problem::TooShort),
            (max.is_some_and(|m| self.voice_secs > m), Problem::TooLong),
            (self.starts_cut, Problem::CutStart),
            (self.ends_cut, Problem::CutEnd),
        ]
        .into_iter()
        .filter_map(|(yes, p)| yes.then_some(p))
        .collect()
    }

    /// The voice alone, with a little air around it and no click at the ends:
    /// how a recording is cut until somebody edits it.
    pub fn cut(&self) -> Edit {
        if self.voice_secs <= 0.0 {
            return Edit::span(0.0, self.recorded_secs, 0.0);
        }
        let from = (self.voice_start_secs - BEFORE_SECS).max(0.0);
        let to = (self.voice_start_secs + self.voice_secs + AFTER_SECS).min(self.recorded_secs);
        Edit::span(from, to, EDGE_FADE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    /// A room with a voice in it, from `from` for `secs`.
    fn take(total: f64, from: f64, secs: f64, level: f32) -> Vec<f32> {
        let mut dice = 1u32;
        (0..(total * f64::from(RATE)) as usize)
            .map(|i| {
                dice = dice.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let room = (dice as f32 / u32::MAX as f32 - 0.5) * 0.002;
                let t = i as f64 / f64::from(RATE);
                let voice = t >= from && t < from + secs;
                room + if voice {
                    (t * 1400.0).sin() as f32 * level
                } else {
                    0.0
                }
            })
            .collect()
    }

    #[test]
    fn a_good_take_has_no_problems_and_bad_ones_say_why() {
        let checks = Checks::default();
        let limits = (Some(0.52), Some(1.08));
        let m = Measure::of(&take(2.0, 0.5, 0.8, 0.5), RATE);
        assert_eq!(m.problems(limits, &checks), []);
        assert!((m.voice_secs - 0.8).abs() < 0.03, "{}", m.voice_secs);
        assert!((m.voice_start_secs - 0.5).abs() < 0.02);
        let problems = |v: &[f32]| Measure::of(v, RATE).problems(limits, &checks);
        assert_eq!(problems(&take(3.0, 0.5, 2.0, 0.5)), [Problem::TooLong]);
        assert_eq!(problems(&take(2.0, 0.5, 0.2, 0.5)), [Problem::TooShort]);
        assert_eq!(problems(&take(2.0, 0.5, 0.8, 0.03)), [Problem::TooQuiet]);
        assert_eq!(problems(&take(1.6, 0.8, 0.8, 0.5)), [Problem::CutEnd]);
        assert_eq!(problems(&take(2.0, 0.0, 0.8, 0.5)), [Problem::CutStart]);
        assert_eq!(problems(&take(2.0, 0.0, 0.0, 0.5)), [Problem::Silent]);
        assert_eq!(problems(&[]), [Problem::Silent]);
        let loud: Vec<f32> = take(2.0, 0.5, 0.8, 3.0)
            .iter()
            .map(|s| s.clamp(-1.0, 1.0))
            .collect();
        assert_eq!(problems(&loud), [Problem::Clipped]);
    }

    /// From the first real session: a rustle and a key, well over the room but
    /// far under the voice, made every take "too long".
    #[test]
    fn small_noises_around_the_voice_are_not_voice() {
        let mut v = take(2.5, 1.0, 0.8, 0.4);
        for (from, secs) in [(0.1, 0.15), (2.1, 0.1)] {
            let rustle = take(2.5, from, secs, 0.012);
            v.iter_mut().zip(rustle).for_each(|(a, b)| *a += b);
        }
        for (i, s) in v.iter_mut().enumerate().skip(RATE as usize * 22 / 10) {
            *s += (i as f32 / RATE as f32 * std::f32::consts::TAU * 25.0).sin() * 0.03;
        }
        let m = Measure::of(&v, RATE);
        assert_eq!(m.problems((None, Some(1.08)), &Checks::default()), []);
        assert!((m.voice_secs - 0.8).abs() < 0.03, "{}", m.voice_secs);
    }

    #[test]
    fn the_channel_with_the_voice_is_the_one_used() {
        let voice = take(1.0, 0.2, 0.5, 0.5);
        let both: Vec<f32> = voice.iter().flat_map(|v| [0.0001, *v]).collect();
        assert_eq!(voice_channel(&both, 2), voice);
        assert_eq!(voice_channel(&voice, 1), voice);
    }
}
