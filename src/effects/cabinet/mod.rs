//! The Cabinet Simulator: a speaker cabinet and its microphone, as what they
//! answer to a click (an impulse response, `.wav`). After an Amp Simulator it is
//! the amp's cabinet; what is between the two is in the amp's effects loop.
//!
//! ```text
//! cabinet/
//!   mod.rs        what it is, its file, and the sound through it
//!   convolve.rs   every sample rings as the click did
//! ```
//!
//! Each channel goes through its own. As NAM's plugin does, a cabinet is 18 dB
//! quieter than its file, and only its first half second is used.

mod convolve;

use std::path::Path;
use std::sync::Arc;

use super::files::{Shelf, kept, ours};
use super::{Effect, Group, Kind, Run, Slot, Work, amp, gear};
use crate::audio::{at_rate, decode_file};
use convolve::{Cabinet, LONGEST_SECS};

pub const KIND: Kind = Kind {
    key: "cabinet",
    label: "Cabinet Simulator",
    group: Group::Distortion,
    about: "A speaker cabinet from an impulse response",
    params: &[],
    files: &[Slot {
        key: FILE,
        ending: "wav",
    }],
    work: Work::Live(|e, rate, channels| Box::new(Sim::new(e, rate, channels))),
    tail: Some(tail_secs),
    times: None,
    trouble: Some(trouble),
    ready: None,
};

const FILE: &str = "cabinet";
/// How much quieter than its file a cabinet is.
const QUIET_DB: f64 = -18.0;

/// A cabinet as its file has it: the first channel.
struct Click {
    taps: Vec<f32>,
    rate: u32,
}

static CLICKS: Shelf<Click> = Shelf::new(Default::default);

fn click(file: &str) -> Result<Arc<Click>, String> {
    if let Some(one) = gear::named(gear::CABINETS, file) {
        let one = one?;
        let (taps, rate) = (one.click(), gear::CABINET_RATE);
        return ours(&CLICKS, file, || Ok(Click { taps, rate }));
    }
    kept(&CLICKS, Path::new(file), |path| {
        let sound = decode_file(path, &|_| {}).map_err(|e| format!("{e:#}"))?;
        let taps = sound.channels.first().cloned().unwrap_or_default();
        if taps.is_empty() || taps.iter().any(|t| !t.is_finite()) {
            return Err("there is no sound in it".into());
        }
        let rate = sound.sample_rate();
        Ok(Click { taps, rate })
    })
}

/// Why it can't work, if it can't.
fn trouble(effect: &Effect) -> Option<String> {
    effect.file(FILE).and_then(|f| click(f).err())
}

/// What a cabinet rings on after the sound.
fn tail_secs(effect: &Effect) -> f64 {
    let click = effect.file(FILE).and_then(|f| click(f).ok());
    let long = click.map_or(0.0, |c| c.taps.len() as f64 / f64::from(c.rate));
    long.min(LONGEST_SECS)
}

/// The cabinet at the rate of the sound, and as loud as NAM's plugin has it.
fn taps(click: &Click, rate: f64) -> Option<Vec<f32>> {
    let ours = rate.round() as u32;
    let mut taps = at_rate(std::slice::from_ref(&click.taps), click.rate, ours).ok()?;
    let mut taps = taps.pop()?;
    let most = (LONGEST_SECS * rate) as usize;
    if taps.len() > most {
        taps.truncate(most);
        // Not cut off: it fades.
        let fade = (0.01 * rate) as usize;
        for (i, t) in taps.iter_mut().rev().take(fade).enumerate() {
            *t *= i as f32 / fade as f32;
        }
    }
    let by = amp(QUIET_DB) * (48000.0 / rate) as f32;
    taps.iter_mut().for_each(|t| *t *= by);
    Some(taps)
}

/// The effect at work.
struct Sim {
    /// One for each channel; none when there is no file, or it can't be used:
    /// [`trouble`] says why.
    sides: Vec<Cabinet>,
    /// The channels were the same so far, as after an amp: the first cabinet
    /// has worked for them all.
    one: bool,
    file: String,
}

impl Sim {
    fn new(effect: &Effect, rate: f64, channels: usize) -> Self {
        let click = effect.file(FILE).and_then(|f| click(f).ok());
        let taps = click.and_then(|c| taps(&c, rate));
        let sides = taps.map(|t| vec![Cabinet::new(&t); channels]);
        Self {
            sides: sides.unwrap_or_default(),
            one: true,
            file: effect.files[0].clone(),
        }
    }
}

impl Run for Sim {
    /// Another file: it begins again with it.
    fn turn(&mut self, effect: &Effect) -> bool {
        self.file == effect.files[0]
    }

    fn clear(&mut self) -> bool {
        self.sides.iter_mut().for_each(Cabinet::clear);
        self.one = true;
        true
    }

    fn run(&mut self, _: &Effect, ch: &mut [Vec<f32>], n: usize) {
        let Some((first, others)) = self.sides.split_first_mut() else {
            return;
        };
        let Some((x, more)) = ch.split_first_mut() else {
            return;
        };
        if self.one && more.iter().any(|c| c[..n] != x[..n]) {
            // From here they go their own ways, with what the first heard.
            self.one = false;
            others.iter_mut().for_each(|o| o.clone_from(first));
        }
        first.run(&mut x[..n]);
        for (c, side) in more.iter_mut().zip(others) {
            match self.one {
                true => c[..n].copy_from_slice(&x[..n]),
                false => side.run(&mut c[..n]),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::decoder::write_wav_i24;
    use crate::effects::{Preset, apply};

    fn tone(hz: f64) -> Vec<f32> {
        let at = |i: usize| (std::f64::consts::TAU * hz * i as f64 / 48_000.0).sin();
        (0..24_000).map(|i| at(i) as f32 * 0.5).collect()
    }

    fn preset(cabinet: &str) -> Vec<Effect> {
        let text = format!("[[effect]]\ntype = \"cabinet\"\ncabinet = {cabinet:?}\n");
        Preset::parse(&text).unwrap().effects
    }

    #[test]
    fn a_cabinet_is_named_in_a_preset_and_heard_on_each_side() {
        let dir = std::env::temp_dir().join(format!("auriscope-cabinet-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // A click, and the same again later and quieter.
        let mut click = vec![0.0; 2400];
        (click[0], click[1200]) = (0.5, 0.25);
        let cabinet = dir.join("cab.wav");
        write_wav_i24(&cabinet, 48_000, &[click]).unwrap();
        let with = preset(&cabinet.to_string_lossy());
        assert_eq!((with[0].trouble(), tail_secs(&with[0])), (None, 0.05));

        // The sound, and again 25 ms later, 18 dB down: each side its own.
        let (left, right) = (tone(220.0), tone(330.0));
        let wanted = |dry: &[f32], i: usize| (0.5 * dry[i] + 0.25 * dry[i - 1200]) * amp(QUIET_DB);
        let near = |rung: &[f32], dry: &[f32]| {
            (2000..20_000).all(|i| (rung[i] - wanted(dry, i)).abs() < 1e-3)
        };
        let rung = apply(&with, vec![left.clone(), right.clone()], 48_000).unwrap();
        assert!(near(&rung[0], &left) && near(&rung[1], &right));
        assert_eq!(rung[0].len(), 24_000 + 2400);
        // The same on both sides, as after an amp, and then not: nothing is lost.
        let mut live = crate::effects::Live::new(&with[0], 48_000.0, 2).unwrap();
        let mut both = vec![left.clone(), left.clone()];
        both[1][12_000..].copy_from_slice(&right[12_000..]);
        let dry = both.clone();
        for at in (0..24_000).step_by(1000) {
            let mut block: Vec<Vec<f32>> = both.iter().map(|c| c[at..at + 1000].to_vec()).collect();
            live.run(&mut block, 1000);
            for (c, b) in both.iter_mut().zip(block) {
                c[at..at + 1000].copy_from_slice(&b);
            }
        }
        assert!(near(&both[0], &dry[0]) && near(&both[1], &dry[1]));

        // With none it does nothing; what is not there, or is no sound, is said.
        let plain = apply(&preset(""), vec![left.clone()], 48_000).unwrap();
        assert_eq!(plain[0], left);
        let gone = preset(&dir.join("no.wav").to_string_lossy());
        assert_eq!(gone[0].trouble().unwrap(), "no.wav is missing");
        assert!(apply(&gone, vec![left], 48_000).is_err());
        std::fs::remove_dir_all(&dir).ok();
    }
}
