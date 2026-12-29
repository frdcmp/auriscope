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

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};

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
        p("bass_db", 0.0, -12.0, 12.0, "dB"),
        p("middle_db", 0.0, -12.0, 12.0, "dB"),
        p("treble_db", 0.0, -12.0, 12.0, "dB"),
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
    ready: Some(ready),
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

/// A model that is made already, for each file, and what it was made of: making
/// one takes too long for where the sound is made.
type Spares = HashMap<String, (Arc<NamModel>, Model)>;
static SPARES: LazyLock<Mutex<Spares>> = LazyLock::new(Default::default);

/// Makes a model ahead, for the next that is asked for: one that is chosen
/// while it plays is there at once.
fn ready(effect: &Effect) {
    let Some((file, read)) = effect.file(MODEL).and_then(|f| Some((f, model(f).ok()?))) else {
        return;
    };
    let spares = || SPARES.lock().unwrap_or_else(|e| e.into_inner());
    if spares().get(file).is_some_and(|s| Arc::ptr_eq(&s.0, &read)) {
        return;
    }
    // Not while the others wait.
    if let Ok(made) = Model::from_nam(&read) {
        spares().insert(file.to_owned(), (read, made));
    }
}

/// The one that was made ahead, or one made now.
fn made(file: &str, read: &Arc<NamModel>) -> Option<Model> {
    let spare = SPARES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(file);
    let spare = spare.filter(|s| Arc::ptr_eq(&s.0, read)).map(|s| s.1);
    spare.or_else(|| Model::from_nam(read).ok())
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
    /// Of the sound.
    rate: f64,
}

impl Tone {
    fn new(file: &str, read: &Arc<NamModel>, rate: f64) -> Option<Self> {
        let model = made(file, read)?;
        let mut new = Self {
            rates: None,
            level: level(file, &model),
            still: Biquad::new(Shape::HighPass, 5.0, 0.707, rate),
            model,
            rate,
        };
        new.clear();
        Some(new)
    }

    /// As it was when it was made, with the same model: that is not made again.
    fn clear(&mut self) {
        self.model.reset();
        let (ours, theirs) = (self.rate, self.model.expected_sample_rate());
        let other = (theirs - ours).abs() > 0.5;
        self.rates = other.then(|| Rates::new(ours, theirs, BLOCK));
        self.still = Biquad::new(Shape::HighPass, 5.0, 0.707, ours);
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

/// The three tone knobs, after the model, where NAM's plugin has them: a
/// model is an amp with its own knobs as they stood, and those can't be turned.
struct Stack {
    filters: [Biquad; 3],
    /// What each is set to, in dB.
    at: [f64; 3],
    rate: f64,
}

/// Each knob, and where it works.
const STACK: [(&str, f64); 3] = [
    ("bass_db", 150.0),
    ("middle_db", 425.0),
    ("treble_db", 1800.0),
];

impl Stack {
    fn new(rate: f64) -> Self {
        let flat = Biquad::new(Shape::Bell(0.0), 1000.0, 0.707, rate);
        Self {
            filters: [flat.clone(), flat.clone(), flat],
            at: [0.0; 3],
            rate,
        }
    }

    fn clear(&mut self) {
        self.filters.iter_mut().for_each(Biquad::clear);
    }

    fn run(&mut self, effect: &Effect, x: &mut [f32]) {
        let shapes = [Shape::LowShelf, Shape::Bell, Shape::HighShelf];
        for (i, (key, hz)) in STACK.into_iter().enumerate() {
            let db = effect.get(key);
            if db != self.at[i] {
                self.at[i] = db;
                self.filters[i].turn(shapes[i](db), hz, 0.707, self.rate);
            }
            match db == 0.0 {
                true => self.filters[i].clear(),
                false => self.filters[i].run(x),
            }
        }
    }
}

/// The effect at work.
struct Amp {
    tone: Option<Tone>,
    stack: Stack,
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
            stack: Stack::new(rate),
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

    fn clear(&mut self) -> bool {
        self.tone.iter_mut().for_each(Tone::clear);
        self.stack.clear();
        true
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
            self.stack.run(effect, one);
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
        // Forgotten and played again, it is the same: the model is not made again.
        for rate in [48_000.0, 44_100.0] {
            let mut live = crate::effects::Live::new(&with[0], rate, 1).unwrap();
            let mut play = || {
                let mut x = tone(48_000);
                live.run(&mut x, 24_000);
                live.clear();
                x
            };
            assert_eq!(play(), play(), "{rate}");
        }
        // One made ahead is the one that is played with, once.
        let read = model(MODEL_FILE).unwrap();
        ready(&with[0]);
        let spare = || SPARES.lock().unwrap().contains_key(MODEL_FILE);
        assert!(spare());
        let ahead = apply(&with, tone(48_000), 48_000).unwrap();
        assert!(!spare());
        assert_eq!(ahead, apply(&with, tone(48_000), 48_000).unwrap());
        assert!(made(MODEL_FILE, &read).is_some());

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

    #[test]
    fn the_tone_knobs_turn_what_they_say() {
        let sine = |hz: f64| {
            let at = |i: usize| (std::f64::consts::TAU * hz * i as f64 / 48_000.0).sin();
            vec![(0..24_000).map(|i| at(i) as f32 * 0.1).collect::<Vec<_>>()]
        };
        // How much louder a tone is with a knob at +12 dB, with no model, in dB.
        let lift = |knob: &str, hz: f64| {
            let text = format!("[[effect]]\ntype = \"amp\"\n{knob} = 12\n");
            let with = Preset::parse(&text).unwrap().effects;
            let out = apply(&with, sine(hz), 48_000).unwrap();
            let loud = |x: &[f32]| x[12_000..].iter().map(|s| s * s).sum::<f32>().sqrt();
            f64::from(20.0 * (loud(&out[0]) / loud(&sine(hz)[0])).log10())
        };
        let near = |db: f64, wanted: f64| (db - wanted).abs() < 1.0;
        assert!(near(lift("bass_db", 40.0), 12.0) && near(lift("bass_db", 5000.0), 0.0));
        assert!(near(lift("middle_db", 425.0), 12.0) && near(lift("middle_db", 40.0), 0.0));
        assert!(near(lift("treble_db", 12_000.0), 12.0) && near(lift("treble_db", 60.0), 0.0));
    }
}
