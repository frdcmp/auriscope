//! The Amp Simulator: an amp or a pedal as somebody captured it, a Neural Amp
//! Modeler file (`.nam`). It is one channel: left and right go in together, and
//! come out the same. Its cabinet is the effect after it, the Cabinet Simulator;
//! what is between the two is in the amp's effects loop.
//!
//! ```text
//! amp/
//!   mod.rs       what it is, its file, and the sound through it
//!   rates.rs     to the rate a model was made at, and back
//! ```
//!
//! The models are played by `nam-rs`, a port of NAM's own player. As NAM's plugin
//! does, a model that says how loud it is comes out at -18 dB, and what is under
//! 5 Hz is taken away after it.

mod rates;

use std::path::Path;
use std::sync::Arc;

use nam_rs::{Model, NamModel};

use super::dsp::{Biquad, Shape};
use super::files::{Shelf, kept, ours};
use super::{Effect, Group, Kind, Run, Slot, Work, amp, gear, p};
use rates::Rates;

pub const KIND: Kind = Kind {
    key: "amp",
    label: "Amp Simulator",
    group: Group::Distortion,
    about: "An amp or pedal from a NAM model",
    params: &[
        p("input_db", 0.0, -24.0, 24.0, "dB"),
        p("output_db", 0.0, -24.0, 24.0, "dB"),
    ],
    files: &[Slot {
        key: MODEL,
        ending: "nam",
    }],
    work: Work::Live(|e, rate, _| Box::new(Amp::new(e, rate))),
    tail: None,
    times: None,
    trouble: Some(trouble),
};

const MODEL: &str = "model";
/// How loud a model comes out, when it says how loud it is.
const LOUD_DB: f64 = -18.0;
/// The longest stretch that is done at once.
const BLOCK: usize = 256;

static MODELS: Shelf<NamModel> = Shelf::new(Default::default);

fn model(file: &str) -> Result<Arc<NamModel>, String> {
    if let Some(one) = gear::named(gear::AMPS, file) {
        let one = one?;
        return ours(&MODELS, file, || {
            NamModel::from_reader(one.model()).map_err(|e| e.to_string())
        });
    }
    kept(&MODELS, Path::new(file), |path| {
        let read = NamModel::from_file(path).map_err(|e| e.to_string())?;
        // One that can't be played is known now, not when it plays.
        Model::from_nam_without_prewarm(&read).map_err(|e| e.to_string())?;
        Ok(read)
    })
}

/// What makes a model as loud as all of them are: one of ours says so itself,
/// another when its file says how loud it is.
fn level(file: &str, model: &Model) -> f32 {
    let ours = gear::named(gear::AMPS, file).and_then(Result::ok);
    let theirs = || model.loudness().map(|l| LOUD_DB - f64::from(l));
    amp(ours.map(|g| g.db).or_else(theirs).unwrap_or(0.0))
}

/// Why it can't work, if it can't.
fn trouble(effect: &Effect) -> Option<String> {
    effect.file(MODEL).and_then(|f| model(f).err())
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
    fn new(file: &str, read: &NamModel, rate: f64) -> Option<Self> {
        let model = Model::from_nam(read).ok()?;
        let theirs = model.expected_sample_rate();
        let other = (theirs - rate).abs() > 0.5;
        Some(Self {
            rates: other.then(|| Rates::new(rate, theirs, BLOCK)),
            level: level(file, &model),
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
    file: String,
    one: Vec<f32>,
}

impl Amp {
    /// A file that can't be used is left out: [`trouble`] says why.
    fn new(effect: &Effect, rate: f64) -> Self {
        let file = effect.file(MODEL);
        let read = file.and_then(|f| Some((f, model(f).ok()?)));
        Self {
            tone: read.and_then(|(f, m)| Tone::new(f, &m, rate)),
            file: effect.files[0].clone(),
            one: vec![0.0; BLOCK],
        }
    }
}

impl Run for Amp {
    /// Another model: it begins again with it.
    fn turn(&mut self, effect: &Effect) -> bool {
        self.file == effect.files[0]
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
            for c in ch.iter_mut() {
                let each = c[at..to].iter_mut().zip(one.iter());
                each.for_each(|(s, o)| *s = o * output);
            }
            at = to;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::{Preset, apply};

    /// A small model of NAM's own examples (MIT, Steven Atkinson).
    const MODEL_FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/effects/amp/test/lstm.nam");

    fn tone(rate: u32) -> Vec<Vec<f32>> {
        let at = |i: usize| (std::f64::consts::TAU * 220.0 * i as f64 / f64::from(rate)).sin();
        vec![(0..rate as usize / 2).map(|i| at(i) as f32 * 0.5).collect()]
    }

    fn preset(model: &str) -> Vec<Effect> {
        let model = match model {
            "" => String::new(),
            _ => format!("{MODEL} = {model:?}\n"),
        };
        let text = format!("[[effect]]\ntype = \"amp\"\n{model}output_db = -6\n");
        Preset::parse(&text).unwrap().effects
    }

    #[test]
    fn a_model_is_named_in_a_preset_and_heard() {
        // With none it is only its two knobs.
        let plain = apply(&preset(""), tone(48_000), 48_000).unwrap();
        let dry = tone(48_000);
        let half = dry[0].iter().map(|s| s * amp(-6.0));
        assert!(plain[0].iter().zip(half).all(|(a, b)| (a - b).abs() < 1e-6));

        // The model: another sound, at the rate it was made at and at another.
        let with = preset(MODEL_FILE);
        assert_eq!(with[0].trouble(), None);
        let written = toml::to_string(&Preset {
            description: String::new(),
            effects: with.clone(),
        });
        assert_eq!(Preset::parse(&written.unwrap()).unwrap().effects, with);
        for rate in [48_000, 44_100] {
            let out = apply(&with, tone(rate), rate).unwrap();
            assert_eq!(out[0].len(), rate as usize / 2);
            let loud = out[0].iter().fold(0f32, |m, s| m.max(s.abs()));
            assert!(loud > 0.001 && loud < 4.0, "{rate}: {loud}");
        }
        // Two channels go in together, and come out the same.
        let two = vec![tone(48_000).remove(0), vec![0.0; 24_000]];
        let out = apply(&with, two, 48_000).unwrap();
        assert_eq!(out[0], out[1]);

        // What is not there, or is not a model, is said; nothing is made of it.
        let gone = preset("/nowhere/no.nam");
        assert_eq!(gone[0].trouble().unwrap(), "no.nam is missing");
        assert!(apply(&gone, tone(48_000), 48_000).is_err());
        let other = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
        assert!(preset(other)[0].trouble().is_some());
        // Named from a folder, as a project does.
        let home = preset("m/a.nam")[0].at_home(Path::new("/p"));
        assert_eq!(home.file(MODEL), Some("/p/m/a.nam"));
    }

    /// As it was before there was a Cabinet Simulator: the cabinet in the amp.
    #[test]
    fn an_amp_with_its_cabinet_in_it_is_read_as_the_two() {
        let text = "[[effect]]\ntype = 'amp'\non = false\nmodel = 'a.nam'\ncabinet = 'c.wav'\ninput_db = 3\n\n[[effect]]\ntype = 'gain'";
        let read = Preset::parse(text).unwrap().effects;
        let keys: Vec<_> = read.iter().map(|e| e.kind.key).collect();
        assert_eq!(keys, ["amp", "cabinet", "gain"]);
        assert_eq!(
            (read[0].file(MODEL), read[0].get("input_db")),
            (Some("a.nam"), 3.0)
        );
        assert_eq!(
            (read[1].file("cabinet"), read[1].on),
            (Some("c.wav"), false)
        );
    }
}
