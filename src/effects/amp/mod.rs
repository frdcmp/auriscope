//! The Amp Simulator: an amp or a pedal as somebody captured it, a Neural Amp
//! Modeler file (`.nam`), and after it a cabinet, as what it answers to a click
//! (`.wav`). Either can be left out. It is one channel: left and right go in
//! together, and come out the same.
//!
//! ```text
//! amp/
//!   mod.rs       what it is, its files, and the sound through all of it
//!   rates.rs     to the rate a model was made at, and back
//!   cabinet.rs   the cabinet
//! ```
//!
//! The models are played by `nam-rs`, a port of NAM's own player. As NAM's plugin
//! does, a model that says how loud it is comes out at -18 dB, what is under 5 Hz
//! is taken away after it, and a cabinet is 18 dB quieter than its file.

mod cabinet;
mod rates;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::SystemTime;

use nam_rs::{Model, NamModel};

use super::dsp::{Biquad, Shape};
use super::{Effect, Group, Kind, Run, Slot, Work, amp, p};
use crate::audio::{at_rate, decode_file};
use cabinet::{Cabinet, LONGEST_SECS};
use rates::Rates;

pub const KIND: Kind = Kind {
    key: "amp",
    label: "Amp Simulator",
    group: Group::Distortion,
    about: "An amp or pedal from a NAM model, and a cabinet",
    params: &[
        p("input_db", 0.0, -24.0, 24.0, "dB"),
        p("output_db", 0.0, -24.0, 24.0, "dB"),
    ],
    files: &[
        Slot {
            key: MODEL,
            ending: "nam",
        },
        Slot {
            key: CABINET,
            ending: "wav",
        },
    ],
    work: Work::Live(|e, rate, _| Box::new(Amp::new(e, rate))),
    tail: Some(tail_secs),
    times: None,
    trouble: Some(trouble),
};

const MODEL: &str = "model";
const CABINET: &str = "cabinet";
/// How loud a model comes out, when it says how loud it is.
const LOUD_DB: f64 = -18.0;
/// The longest stretch that is done at once.
const BLOCK: usize = 256;

/// A cabinet as its file has it: the first channel.
struct Click {
    taps: Vec<f32>,
    rate: u32,
}

/// A file that was read, and how it was then: one that changed is read again.
struct Kept<T> {
    as_of: (Option<SystemTime>, u64),
    what: Result<Arc<T>, String>,
}

type Shelf<T> = LazyLock<Mutex<HashMap<PathBuf, Kept<T>>>>;
static MODELS: Shelf<NamModel> = LazyLock::new(Default::default);
static CABINETS: Shelf<Click> = LazyLock::new(Default::default);

/// A file is read once, and not while the sound waits for it.
fn kept<T>(
    shelf: &Shelf<T>,
    path: &Path,
    read: impl FnOnce(&Path) -> Result<T, String>,
) -> Result<Arc<T>, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let about = std::fs::metadata(path).map_err(|_| format!("{name} is missing"))?;
    let as_of = (about.modified().ok(), about.len());
    let mut all = shelf.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(k) = all.get(path).filter(|k| k.as_of == as_of) {
        return k.what.clone();
    }
    let what = read(path).map(Arc::new).map_err(|e| format!("{name}: {e}"));
    let kept = Kept {
        as_of,
        what: what.clone(),
    };
    all.insert(path.to_path_buf(), kept);
    what
}

fn model(file: &str) -> Result<Arc<NamModel>, String> {
    kept(&MODELS, Path::new(file), |path| {
        let read = NamModel::from_file(path).map_err(|e| e.to_string())?;
        // One that can't be played is known now, not when it plays.
        Model::from_nam_without_prewarm(&read).map_err(|e| e.to_string())?;
        Ok(read)
    })
}

fn click(file: &str) -> Result<Arc<Click>, String> {
    kept(&CABINETS, Path::new(file), |path| {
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
    let model = effect.file(MODEL).and_then(|f| model(f).err());
    model.or_else(|| effect.file(CABINET).and_then(|f| click(f).err()))
}

/// What a cabinet rings on after the sound.
fn tail_secs(effect: &Effect) -> f64 {
    let click = effect.file(CABINET).and_then(|f| click(f).ok());
    let long = click.map_or(0.0, |c| c.taps.len() as f64 / f64::from(c.rate));
    long.min(LONGEST_SECS)
}

/// A model at work.
struct Tone {
    model: Model,
    /// When it was made at another rate than the sound has.
    rates: Option<Rates>,
    /// What brings it to how loud all of them are.
    level: f32,
    /// Takes away what does not move the air.
    still: Biquad,
}

impl Tone {
    fn new(read: &NamModel, rate: f64) -> Option<Self> {
        let model = Model::from_nam(read).ok()?;
        let theirs = model.expected_sample_rate();
        let other = (theirs - rate).abs() > 0.5;
        Some(Self {
            rates: other.then(|| Rates::new(rate, theirs, BLOCK)),
            level: model
                .loudness()
                .map_or(1.0, |l| amp(LOUD_DB - f64::from(l))),
            still: Biquad::new(Shape::HighPass, 5.0, 0.707, rate),
            model,
        })
    }

    fn run(&mut self, x: &mut [f32]) {
        let model = &mut self.model;
        match &mut self.rates {
            Some(rates) => rates.run(x, |x| model.process_buffer(x)),
            None => model.process_buffer(x),
        }
        x.iter_mut().for_each(|s| *s *= self.level);
        self.still.run(x);
    }
}

/// The effect at work.
struct Amp {
    tone: Option<Tone>,
    cabinet: Option<Cabinet>,
    files: Vec<String>,
    one: Vec<f32>,
}

impl Amp {
    /// A file that can't be used is left out: [`trouble`] says why.
    fn new(effect: &Effect, rate: f64) -> Self {
        let read = effect.file(MODEL).and_then(|f| model(f).ok());
        let click = effect.file(CABINET).and_then(|f| click(f).ok());
        Self {
            tone: read.and_then(|m| Tone::new(&m, rate)),
            cabinet: click.and_then(|c| taps(&c, rate)).map(|t| Cabinet::new(&t)),
            files: effect.files.clone(),
            one: vec![0.0; BLOCK],
        }
    }
}

impl Run for Amp {
    /// Other files: it begins again with them.
    fn turn(&mut self, effect: &Effect) -> bool {
        self.files == effect.files
    }

    fn run(&mut self, effect: &Effect, ch: &mut [Vec<f32>], n: usize) {
        let (input, output) = (amp(effect.get("input_db")), amp(effect.get("output_db")));
        let by = input / ch.len().max(1) as f32;
        let mut at = 0;
        while at < n {
            let to = (at + BLOCK).min(n);
            let one = &mut self.one[..to - at];
            one.fill(0.0);
            for c in ch.iter() {
                one.iter_mut()
                    .zip(&c[at..to])
                    .for_each(|(o, s)| *o += s * by);
            }
            if let Some(tone) = &mut self.tone {
                tone.run(one);
            }
            if let Some(cabinet) = &mut self.cabinet {
                cabinet.run(one);
            }
            for c in ch.iter_mut() {
                let each = c[at..to].iter_mut().zip(one.iter());
                each.for_each(|(s, o)| *s = o * output);
            }
            at = to;
        }
    }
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
    let by = amp(LOUD_DB) * (48000.0 / rate) as f32;
    taps.iter_mut().for_each(|t| *t *= by);
    Some(taps)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::decoder::write_wav_i24;
    use crate::effects::{Preset, apply};

    /// A small model of NAM's own examples (MIT, Steven Atkinson).
    const MODEL_FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/effects/amp/test/lstm.nam");

    fn tone(rate: u32) -> Vec<Vec<f32>> {
        let at = |i: usize| (std::f64::consts::TAU * 220.0 * i as f64 / f64::from(rate)).sin();
        vec![(0..rate as usize / 2).map(|i| at(i) as f32 * 0.5).collect()]
    }

    fn preset(model: &str, cabinet: &str) -> Vec<Effect> {
        let file = |key: &str, file: &str| match file {
            "" => String::new(),
            _ => format!("{key} = {file:?}\n"),
        };
        let (model, cabinet) = (file(MODEL, model), file(CABINET, cabinet));
        let text = format!("[[effect]]\ntype = \"amp\"\n{model}{cabinet}output_db = -6\n");
        Preset::parse(&text).unwrap().effects
    }

    #[test]
    fn a_model_and_a_cabinet_are_named_in_a_preset_and_heard() {
        let dir = std::env::temp_dir().join(format!("auriscope-amp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // A click, and the same again later and quieter.
        let mut click = vec![0.0; 2400];
        (click[0], click[1200]) = (0.5, 0.25);
        let cabinet = dir.join("cab.wav");
        write_wav_i24(&cabinet, 48_000, &[click]).unwrap();
        let cabinet = cabinet.to_string_lossy();

        // With neither it is only its two knobs.
        let plain = apply(&preset("", ""), tone(48_000), 48_000).unwrap();
        let dry = tone(48_000);
        let half = dry[0].iter().map(|s| s * amp(-6.0));
        assert!(plain[0].iter().zip(half).all(|(a, b)| (a - b).abs() < 1e-6));

        // The cabinet alone: the sound, and again 25 ms later, 18 dB down.
        let with = preset("", &cabinet);
        assert_eq!(tail_secs(&with[0]), 0.05);
        let rung = apply(&with, tone(48_000), 48_000).unwrap();
        let by = amp(-6.0) * amp(LOUD_DB);
        let wanted = |i: usize| (0.5 * dry[0][i] + 0.25 * dry[0][i - 1200]) * by;
        assert!((2000..20_000).all(|i| (rung[0][i] - wanted(i)).abs() < 1e-3));
        assert_eq!(rung[0].len(), 24_000 + 2400);

        // The model: another sound, at the rate it was made at and at another.
        let both = preset(MODEL_FILE, &cabinet);
        assert_eq!(both[0].trouble(), None);
        assert_eq!(
            Preset::parse(
                &toml::to_string(&Preset {
                    description: String::new(),
                    effects: both.clone(),
                })
                .unwrap()
            )
            .unwrap()
            .effects,
            both
        );
        for rate in [48_000, 44_100] {
            let out = apply(&both, tone(rate), rate).unwrap();
            let loud = out[0].iter().fold(0f32, |m, s| m.max(s.abs()));
            assert!(loud > 0.001 && loud < 4.0, "{rate}: {loud}");
        }
        // Two channels go in together, and come out the same.
        let two = vec![tone(48_000).remove(0), vec![0.0; 24_000]];
        let out = apply(&preset(MODEL_FILE, ""), two, 48_000).unwrap();
        assert_eq!(out[0], out[1]);

        // What is not there, or is not a model, is said; nothing is made of it.
        let gone = preset(&dir.join("no.nam").to_string_lossy(), "");
        assert_eq!(gone[0].trouble().unwrap(), "no.nam is missing");
        assert!(apply(&gone, tone(48_000), 48_000).is_err());
        assert!(preset(&cabinet, "")[0].trouble().is_some());
        // Named from a folder, as a project does.
        let home = preset("m/a.nam", "")[0].at_home(Path::new("/p"));
        assert_eq!(home.file(MODEL), Some("/p/m/a.nam"));
        std::fs::remove_dir_all(&dir).ok();
    }
}
