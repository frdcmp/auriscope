//! Effects, and presets of them.
//!
//! A preset is a TOML file: a name and a list of effects, applied in order.
//! Every value has a name, a range and a default, all in one place
//! ([`TABLE`]): the file is checked against it, and the window draws
//! its knobs from it. The original samples are never changed; [`Preset::apply`]
//! gives new ones, as many channels as there were.

pub mod dsp;

use std::f64::consts::TAU;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use dsp::Shape;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BandKind {
    Bell,
    LowShelf,
    HighShelf,
    /// Takes away what is under `hz`.
    LowCut,
    /// Takes away what is over `hz`.
    HighCut,
}

impl BandKind {
    pub const ALL: [BandKind; 5] = [
        BandKind::LowCut,
        BandKind::LowShelf,
        BandKind::Bell,
        BandKind::HighShelf,
        BandKind::HighCut,
    ];

    pub fn label(self) -> &'static str {
        match self {
            BandKind::Bell => "Bell",
            BandKind::LowShelf => "Low shelf",
            BandKind::HighShelf => "High shelf",
            BandKind::LowCut => "Low cut",
            BandKind::HighCut => "High cut",
        }
    }
}

/// One band of an equaliser.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Band {
    pub kind: BandKind,
    pub hz: f64,
    /// How much up or down; the cuts have none.
    #[serde(default)]
    pub db: f64,
    #[serde(default = "band_q")]
    pub q: f64,
}

fn band_q() -> f64 {
    0.7
}

impl Band {
    pub fn shape(&self) -> Shape {
        match self.kind {
            BandKind::Bell => Shape::Bell(self.db),
            BandKind::LowShelf => Shape::LowShelf(self.db),
            BandKind::HighShelf => Shape::HighShelf(self.db),
            BandKind::LowCut => Shape::HighPass,
            BandKind::HighCut => Shape::LowPass,
        }
    }
}

/// What a whole equaliser does to one frequency, in dB.
pub fn eq_response_db(bands: &[Band], rate: f64, at_hz: f64) -> f64 {
    bands
        .iter()
        .map(|b| dsp::response_db(b.shape(), b.hz, b.q, rate, at_hz))
        .sum()
}

/// A value of an effect: what it is called in a file, and its limits.
#[derive(Debug, Clone, Copy)]
pub struct Param {
    pub key: &'static str,
    pub default: f64,
    pub min: f64,
    pub max: f64,
    pub unit: &'static str,
}

/// A kind of effect. The first word is its `type` in a file.
#[derive(Debug)]
pub struct Kind {
    pub key: &'static str,
    pub label: &'static str,
    pub about: &'static str,
    pub params: &'static [Param],
}

const fn p(key: &'static str, default: f64, min: f64, max: f64, unit: &'static str) -> Param {
    Param {
        key,
        default,
        min,
        max,
        unit,
    }
}

const WET: Param = p("wet", 0.3, 0.0, 1.0, "");

/// Every effect there is.
pub static TABLE: &[Kind] = &[
    Kind {
        key: "eq",
        label: "Equaliser",
        about: "as many bands as wanted: [[effect.band]] with kind, hz, db, q",
        params: &[],
    },
    Kind {
        key: "gain",
        label: "Gain",
        about: "louder or quieter",
        params: &[p("db", 0.0, -60.0, 40.0, "dB")],
    },
    Kind {
        key: "normalize",
        label: "Normalise",
        about: "as loud as it can be, up to this peak",
        params: &[p("peak_db", -1.0, -40.0, 0.0, "dB")],
    },
    Kind {
        key: "gate",
        label: "Gate",
        about: "what is quieter than this goes",
        params: &[p("under_db", -45.0, -90.0, 0.0, "dB")],
    },
    Kind {
        key: "compressor",
        label: "Compressor",
        about: "brings loud and quiet closer",
        params: &[
            p("over_db", -20.0, -60.0, 0.0, "dB"),
            p("ratio", 4.0, 1.0, 20.0, ""),
            p("makeup_db", 0.0, 0.0, 30.0, "dB"),
        ],
    },
    Kind {
        key: "pitch",
        label: "Pitch",
        about: "higher or lower, as long as before",
        params: &[p("semitones", -4.0, -24.0, 24.0, "st")],
    },
    Kind {
        key: "speed",
        label: "Speed",
        about: "like a tape: slower is also lower",
        params: &[p("times", 0.8, 0.25, 4.0, "x")],
    },
    Kind {
        key: "stretch",
        label: "Stretch",
        about: "longer at the same pitch",
        params: &[p("times", 1.3, 0.25, 4.0, "x")],
    },
    Kind {
        key: "double",
        label: "Double",
        about: "a second voice under the first, at another pitch",
        params: &[
            p("semitones", -12.0, -24.0, 24.0, "st"),
            p("delay_ms", 12.0, 0.0, 200.0, "ms"),
            p("db", -6.0, -40.0, 12.0, "dB"),
        ],
    },
    Kind {
        key: "drive",
        label: "Drive",
        about: "warm distortion, a rough throat",
        params: &[p("amount", 3.0, 0.1, 30.0, ""), p("wet", 1.0, 0.0, 1.0, "")],
    },
    Kind {
        key: "crush",
        label: "Bit crusher",
        about: "an old console",
        params: &[
            p("bits", 8.0, 1.0, 16.0, "bit"),
            p("rate_hz", 11025.0, 500.0, 48000.0, "Hz"),
        ],
    },
    Kind {
        key: "ring",
        label: "Ring modulator",
        about: "a robot",
        params: &[
            p("hz", 60.0, 1.0, 4000.0, "Hz"),
            p("wet", 1.0, 0.0, 1.0, ""),
        ],
    },
    Kind {
        key: "tremolo",
        label: "Tremolo",
        about: "the loudness shakes",
        params: &[p("hz", 5.0, 0.1, 60.0, "Hz"), p("depth", 0.6, 0.0, 1.0, "")],
    },
    Kind {
        key: "vibrato",
        label: "Vibrato",
        about: "the pitch shakes",
        params: &[
            p("hz", 5.0, 0.1, 20.0, "Hz"),
            p("depth_ms", 2.0, 0.0, 10.0, "ms"),
        ],
    },
    Kind {
        key: "chorus",
        label: "Chorus",
        about: "many at once",
        params: &[
            p("depth_ms", 3.0, 0.0, 20.0, "ms"),
            p("hz", 0.6, 0.05, 10.0, "Hz"),
            p("wet", 0.5, 0.0, 1.0, ""),
        ],
    },
    Kind {
        key: "flanger",
        label: "Flanger",
        about: "metal, turning",
        params: &[
            p("depth_ms", 2.0, 0.0, 10.0, "ms"),
            p("hz", 0.25, 0.05, 10.0, "Hz"),
            p("feedback", 0.5, 0.0, 0.95, ""),
            p("wet", 0.5, 0.0, 1.0, ""),
        ],
    },
    Kind {
        key: "delay",
        label: "Delay / echo",
        about: "it comes back, each time weaker",
        params: &[
            p("time_ms", 300.0, 1.0, 3000.0, "ms"),
            p("feedback", 0.4, 0.0, 0.95, ""),
            p("dark", 0.3, 0.0, 0.98, ""),
            p("wet", 0.35, 0.0, 1.0, ""),
        ],
    },
    Kind {
        key: "reverb",
        label: "Reverb",
        about: "a room, a hall, a cave",
        params: &[
            p("size", 0.5, 0.0, 1.0, ""),
            p("tail_secs", 1.2, 0.1, 15.0, "s"),
            p("dark", 0.4, 0.0, 0.98, ""),
            p("pre_ms", 0.0, 0.0, 500.0, "ms"),
            WET,
        ],
    },
    Kind {
        key: "reverse",
        label: "Reverse",
        about: "from the end to the beginning",
        params: &[],
    },
];

/// One step of a preset.
#[derive(Debug, Clone)]
pub struct Effect {
    pub kind: &'static Kind,
    /// As many as the kind's `params`, in the same order.
    pub values: Vec<f64>,
    /// An equaliser's.
    pub bands: Vec<Band>,
    /// Off: it stays in the preset, and does nothing.
    pub on: bool,
}

impl PartialEq for Effect {
    fn eq(&self, o: &Self) -> bool {
        (self.kind.key, &self.values, &self.bands, self.on)
            == (o.kind.key, &o.values, &o.bands, o.on)
    }
}

impl Effect {
    pub fn new(kind: &'static Kind) -> Self {
        Self {
            kind,
            values: kind.params.iter().map(|p| p.default).collect(),
            bands: Vec::new(),
            on: true,
        }
    }

    fn get(&self, key: &str) -> f64 {
        let i = self.kind.params.iter().position(|p| p.key == key);
        i.map_or(0.0, |i| self.values[i])
    }

    fn from_table(mut t: toml::Table) -> Result<Self> {
        let key = match t.remove("type") {
            Some(toml::Value::String(k)) => k,
            _ => bail!("an [[effect]] needs its type: {}", names()),
        };
        let kind = TABLE.iter().find(|k| k.key == key);
        let kind =
            kind.with_context(|| format!("no effect is called “{key}”; there are: {}", names()))?;
        let mut new = Self::new(kind);
        if let Some(on) = t.remove("on") {
            new.on = on.as_bool().context("on: true or false")?;
        }
        if key == "eq"
            && let Some(bands) = t.remove("band")
        {
            new.bands = bands.try_into().context("in the eq's bands")?;
        }
        for (k, v) in t {
            let at = kind.params.iter().position(|p| p.key == k);
            let Some(at) = at else {
                let known: Vec<_> = kind.params.iter().map(|p| p.key).collect();
                bail!("{key} has no “{k}”; it has: {}", known.join(", "));
            };
            let v = v.as_float().or(v.as_integer().map(|i| i as f64));
            new.values[at] = v.with_context(|| format!("{key}: {k} is a number"))?;
        }
        new.check()?;
        Ok(new)
    }

    fn check(&self) -> Result<()> {
        let inside = |what: &str, v: f64, min: f64, max: f64| {
            if !(min..=max).contains(&v) {
                bail!(
                    "{}: {what} goes from {min} to {max}, not {v}",
                    self.kind.key
                );
            }
            Ok(())
        };
        for (p, v) in self.kind.params.iter().zip(&self.values) {
            inside(p.key, *v, p.min, p.max)?;
        }
        for b in &self.bands {
            inside("hz", b.hz, 20.0, 20_000.0)?;
            inside("db", b.db, -40.0, 40.0)?;
            inside("q", b.q, 0.1, 30.0)?;
        }
        Ok(())
    }

    fn to_table(&self) -> toml::Table {
        let mut t = toml::Table::new();
        t.insert("type".into(), self.kind.key.into());
        if !self.on {
            t.insert("on".into(), false.into());
        }
        for (p, v) in self.kind.params.iter().zip(&self.values) {
            // What a knob gives has too many digits to be read by a person.
            t.insert(p.key.into(), ((v * 1000.0).round() / 1000.0).into());
        }
        if !self.bands.is_empty()
            && let Ok(bands) = toml::Value::try_from(&self.bands)
        {
            t.insert("band".into(), bands);
        }
        t
    }

    fn apply(&self, ch: Vec<Vec<f32>>, rate: f64) -> Vec<Vec<f32>> {
        let v = |key: &str| self.get(key);
        let ms = |key: &str| v(key) / 1000.0 * rate;
        let each = |ch: Vec<Vec<f32>>, f: &dyn Fn(&[f32]) -> Vec<f32>| -> Vec<Vec<f32>> {
            ch.iter().map(|c| f(c)).collect()
        };
        let peak = ch
            .iter()
            .flatten()
            .fold(0f32, |p, s| p.max(s.abs()))
            .max(1e-6);
        let n = ch[0].len();
        match self.kind.key {
            "eq" => each(ch, &|x| {
                self.bands.iter().fold(x.to_vec(), |x, b| {
                    dsp::filter(&x, b.shape(), b.hz, b.q, rate)
                })
            }),
            "gain" => scaled(ch, amp(v("db"))),
            "normalize" => scaled(ch, amp(v("peak_db")) / peak),
            "gate" | "compressor" => {
                let gains = self.dynamics(&ch, rate);
                each(ch, &|x| x.iter().zip(&gains).map(|(s, g)| s * g).collect())
            }
            "pitch" => dsp::pitch(&ch, v("semitones"), rate),
            "speed" => each(ch, &|x| dsp::resample(x, v("times"), rate)),
            "stretch" => dsp::stretch(&ch, v("times"), rate),
            "double" => {
                let second = dsp::pitch(&ch, v("semitones"), rate);
                let (late, gain) = (ms("delay_ms") as usize, amp(v("db")));
                ch.iter()
                    .zip(&second)
                    .map(|(a, b)| {
                        let mut out = a.clone();
                        out.resize(n + late, 0.0);
                        out[late..]
                            .iter_mut()
                            .zip(b)
                            .for_each(|(o, s)| *o += s * gain);
                        out
                    })
                    .collect()
            }
            "drive" => each(ch, &|x| {
                let k = v("amount") as f32;
                // Leaning to one side is what makes it warm; then the lean is
                // taken away again.
                let lean = 0.1f32.tanh();
                let y: Vec<f32> = x
                    .iter()
                    .map(|s| (s / peak * k + 0.1).tanh() - lean)
                    .collect();
                let y = dsp::filter(&y, Shape::HighPass, 20.0, 0.7, rate);
                let y: Vec<f32> = y.iter().map(|s| s / k.tanh() * peak).collect();
                mix(x, &y, v("wet"))
            }),
            "crush" => each(ch, &|x| {
                let (steps, step) = (2f64.powf(v("bits") - 1.0) as f32, v("rate_hz") / rate);
                let (mut phase, mut held) = (1.0, 0.0);
                x.iter()
                    .map(|s| {
                        phase += step;
                        if phase >= 1.0 {
                            phase = phase.fract();
                            held = (s * steps).round() / steps;
                        }
                        held
                    })
                    .collect()
            }),
            "ring" => each(ch, &|x| {
                let y: Vec<f32> = x
                    .iter()
                    .enumerate()
                    .map(|(i, s)| s * wave(v("hz"), i, rate))
                    .collect();
                mix(x, &y, v("wet"))
            }),
            "tremolo" => each(ch, &|x| {
                let d = v("depth") as f32;
                x.iter()
                    .enumerate()
                    .map(|(i, s)| s * (1.0 - d * (0.5 + 0.5 * wave(v("hz"), i, rate))))
                    .collect()
            }),
            "vibrato" => each(ch, &|x| {
                let d = ms("depth_ms");
                (0..n)
                    .map(|i| dsp::at(x, i as f64 - d * (1.0 + f64::from(wave(v("hz"), i, rate)))))
                    .collect()
            }),
            "chorus" | "flanger" => {
                let flanger = self.kind.key == "flanger";
                let base = rate * if flanger { 0.0005 } else { 0.008 };
                let back = if flanger { v("feedback") as f32 } else { 0.0 };
                ch.iter()
                    .enumerate()
                    .map(|(side, x)| {
                        let mut line = x.clone();
                        let y: Vec<f32> = (0..n)
                            .map(|i| {
                                let turn = v("hz") * i as f64 / rate + side as f64 * 0.25;
                                let late = base + ms("depth_ms") * (0.5 + 0.5 * (TAU * turn).sin());
                                let s = dsp::at(&line, i as f64 - late.max(3.0));
                                line[i] += s * back;
                                s
                            })
                            .collect();
                        mix(x, &y, v("wet"))
                    })
                    .collect()
            }
            "delay" => {
                let (late, back) = ((ms("time_ms") as usize).max(1), v("feedback"));
                let (dark, wet) = (v("dark") as f32, v("wet") as f32);
                // Until it has died by 40 dB, or by thirty seconds.
                let times = if back > 0.01 {
                    (0.01f64.ln() / back.ln()).ceil()
                } else {
                    1.0
                };
                let more = (late as f64 * (times + 1.0)).min(rate * 30.0) as usize;
                each(ch, &|x| {
                    let mut line = vec![0f32; n + more];
                    let mut low = 0f32;
                    for i in late..line.len() {
                        let s =
                            x.get(i - late).copied().unwrap_or(0.0) + line[i - late] * back as f32;
                        low = s * (1.0 - dark) + low * dark;
                        line[i] = low;
                    }
                    line.iter()
                        .enumerate()
                        .map(|(i, w)| w * wet + x.get(i).copied().unwrap_or(0.0))
                        .collect()
                })
            }
            "reverb" => {
                let (tail, wet, pre) = (v("tail_secs"), v("wet") as f32, ms("pre_ms") as usize);
                let len = n + pre + (tail * rate) as usize;
                let fade = (rate * 0.06) as f32;
                ch.iter()
                    .enumerate()
                    .map(|(side, x)| {
                        let y = dsp::reverb(
                            x,
                            len,
                            v("size"),
                            tail,
                            v("dark") as f32,
                            pre,
                            side * 23,
                            rate,
                        );
                        y.iter()
                            .enumerate()
                            .map(|(i, w)| {
                                let dry = x.get(i).copied().unwrap_or(0.0) * (1.0 - wet * 0.5);
                                (w * wet * 1.5 + dry) * ((len - i) as f32 / fade).min(1.0)
                            })
                            .collect()
                    })
                    .collect()
            }
            "reverse" => each(ch, &|x| x.iter().rev().copied().collect()),
            _ => ch,
        }
    }

    /// The gain at every sample, the same for all channels.
    fn dynamics(&self, ch: &[Vec<f32>], rate: f64) -> Vec<f32> {
        let gate = self.kind.key == "gate";
        let threshold = self.get(if gate { "under_db" } else { "over_db" }) as f32;
        let (ratio, makeup) = (
            self.get("ratio").max(1.0) as f32,
            amp(self.get("makeup_db")),
        );
        let release = (-1.0 / (rate * 0.05)).exp() as f32;
        let speed = |secs: f64| 1.0 - (-1.0 / (rate * secs)).exp() as f32;
        // A gate opens at once and closes slowly; a compressor grips at once
        // and lets go slowly.
        let (fast, slow) = (speed(0.005), speed(0.035));
        let (mut level, mut gain) = (0f32, if gate { 0f32 } else { 1.0 });
        (0..ch[0].len())
            .map(|i| {
                let now = ch.iter().fold(0f32, |m, c| m.max(c[i].abs()));
                level = now.max(level * release);
                let db = 20.0 * level.max(1e-6).log10();
                let want = match gate {
                    true if db < threshold => 0.0,
                    true => 1.0,
                    false if db > threshold => {
                        amp(f64::from((threshold - db) * (1.0 - 1.0 / ratio)))
                    }
                    false => 1.0,
                };
                gain += (want - gain) * if (want < gain) != gate { fast } else { slow };
                if gate { gain } else { gain * makeup }
            })
            .collect()
    }
}

fn names() -> String {
    TABLE.iter().map(|k| k.key).collect::<Vec<_>>().join(", ")
}

fn amp(db: f64) -> f32 {
    10f64.powf(db / 20.0) as f32
}

fn wave(hz: f64, i: usize, rate: f64) -> f32 {
    (TAU * hz * i as f64 / rate).sin() as f32
}

fn scaled(mut ch: Vec<Vec<f32>>, k: f32) -> Vec<Vec<f32>> {
    ch.iter_mut().flatten().for_each(|s| *s *= k);
    ch
}

fn mix(dry: &[f32], wet: &[f32], k: f64) -> Vec<f32> {
    let k = k as f32;
    dry.iter()
        .zip(wet)
        .map(|(d, w)| d * (1.0 - k) + w * k)
        .collect()
}

/// A named list of effects.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Preset {
    pub name: String,
    pub description: String,
    pub effects: Vec<Effect>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PresetFile {
    #[serde(default)]
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default, rename = "effect")]
    effects: Vec<toml::Table>,
}

macro_rules! built_in {
    ($($key:literal),* $(,)?) => {
        /// The presets that come with Auriscope: the name of the file, and what is in it.
        pub static BUILT_IN: &[(&str, &str)] = &[$(($key, include_str!(concat!("../../assets/effects/", $key, ".toml")))),*];
    };
}
built_in!(
    "orc",
    "guardian",
    "demon",
    "giant",
    "goblin",
    "ghost",
    "robot",
    "radio",
    "room",
    "hall",
    "cave",
    "echo",
    "clean-voice",
);

/// Every preset there is, with what it does: the built-in ones, then the
/// person's own.
pub fn known() -> Vec<(String, String)> {
    let built_in = BUILT_IN
        .iter()
        .filter_map(|(k, text)| Some((k.to_string(), Preset::parse(text).ok()?.description)));
    let mut all: Vec<_> = built_in.collect();
    for (key, path) in user_dir().map(|d| in_folder(&d)).unwrap_or_default() {
        if let Ok(p) = Preset::load(&path)
            && all.iter().all(|(k, _)| *k != key)
        {
            all.push((key, p.description));
        }
    }
    all
}

/// Where a person's own presets are.
pub fn user_dir() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .filter(|d| !d.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    };
    base.map(|b| b.join("auriscope").join("effects"))
}

/// The presets of a folder, by the names of their files.
pub fn in_folder(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut found: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "toml"))
        .filter_map(|p| Some((p.file_stem()?.to_str()?.to_string(), p.clone())))
        .collect();
    found.sort();
    found
}

impl Preset {
    pub fn parse(text: &str) -> Result<Self> {
        let file: PresetFile = toml::from_str(text)?;
        let effects = file.effects.into_iter().enumerate();
        Ok(Self {
            name: file.name,
            description: file.description,
            effects: effects
                .map(|(i, t)| Effect::from_table(t).with_context(|| format!("effect {}", i + 1)))
                .collect::<Result<_>>()?,
        })
    }

    pub fn load(path: &Path) -> Result<Self> {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
        Self::parse(&text).with_context(|| format!("in {}", path.display()))
    }

    /// By name or by file. `orc` is looked for in `folder/effects`, among the
    /// person's own, and among the built-in ones; `x/orc.toml` is that file,
    /// from `folder`.
    pub fn find(wanted: &str, folder: &Path) -> Result<Self> {
        if wanted.ends_with(".toml") {
            return Self::load(&folder.join(wanted));
        }
        if wanted.is_empty() || wanted.contains(['/', '\\']) {
            bail!("“{wanted}” is not a preset's name; a file ends in .toml");
        }
        let file = format!("{wanted}.toml");
        for dir in [Some(folder.join("effects")), user_dir()]
            .into_iter()
            .flatten()
        {
            if dir.join(&file).exists() {
                return Self::load(&dir.join(&file));
            }
        }
        match BUILT_IN.iter().find(|(name, _)| *name == wanted) {
            Some((_, text)) => Self::parse(text),
            None => {
                let all: Vec<_> = BUILT_IN.iter().map(|b| b.0).collect();
                bail!(
                    "no preset is called “{wanted}”; the built-in ones are: {}",
                    all.join(", ")
                )
            }
        }
    }

    pub fn to_toml(&self) -> Result<String> {
        Ok(toml::to_string_pretty(&PresetFile {
            name: self.name.clone(),
            description: self.description.clone(),
            effects: self.effects.iter().map(Effect::to_table).collect(),
        })?)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
        }
        std::fs::write(path, self.to_toml()?).with_context(|| format!("write {}", path.display()))
    }

    /// The sound with the effects on it. Echoes and rooms make it longer.
    pub fn apply(&self, channels: &[Vec<f32>], rate: u32) -> Result<Vec<Vec<f32>>> {
        let mut ch = channels.to_vec();
        if ch.first().is_none_or(Vec::is_empty) {
            bail!("there is no sound in it");
        }
        for e in self.effects.iter().filter(|e| e.on) {
            ch = e.apply(ch, f64::from(rate));
            if ch.iter().flatten().any(|s| !s.is_finite()) {
                bail!("{}: it ran away; use gentler values", e.kind.key);
            }
            if ch[0].is_empty() {
                bail!("{}: nothing is left of the sound", e.kind.key);
            }
        }
        Ok(ch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    fn tone(hz: f64, secs: f64) -> Vec<f32> {
        (0..(secs * f64::from(RATE)) as usize)
            .map(|i| 0.5 * wave(hz, i, f64::from(RATE)))
            .collect()
    }

    fn run(toml: &str, x: &[f32]) -> Vec<f32> {
        Preset::parse(toml)
            .unwrap()
            .apply(&[x.to_vec()], RATE)
            .unwrap()
            .remove(0)
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|s| s * s).sum::<f32>() / x.len() as f32).sqrt()
    }

    /// How often it crosses zero going up, in a second.
    fn hz(x: &[f32]) -> f64 {
        let mid = &x[x.len() / 4..x.len() * 3 / 4];
        let ups = mid.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        ups as f64 / (mid.len() as f64 / f64::from(RATE))
    }

    #[test]
    fn every_built_in_preset_works_and_survives_a_file() {
        let voice: Vec<f32> = tone(160.0, 0.8)
            .iter()
            .zip(tone(700.0, 0.8))
            .map(|(a, b)| a + b * 0.4)
            .collect();
        for (key, text) in BUILT_IN {
            let preset = Preset::parse(text).unwrap_or_else(|e| panic!("{key}: {e:#}"));
            assert!(
                !preset.name.is_empty() && !preset.effects.is_empty(),
                "{key}"
            );
            assert_eq!(
                Preset::parse(&preset.to_toml().unwrap()).unwrap(),
                preset,
                "{key}"
            );
            let out = preset.apply(&[voice.clone(), voice.clone()], RATE).unwrap();
            assert_eq!(out.len(), 2);
            let peak = out[0].iter().fold(0f32, |p, s| p.max(s.abs()));
            assert!(peak > 0.1 && peak <= 1.0, "{key}: peak {peak}");
        }
    }

    #[test]
    fn every_effect_works_as_it_comes_and_at_its_limits() {
        let x = tone(220.0, 0.3);
        for kind in TABLE {
            for pick in 0..3 {
                let mut e = Effect::new(kind);
                for (v, p) in e.values.iter_mut().zip(kind.params) {
                    *v = [p.default, p.min, p.max][pick];
                }
                e.check().unwrap();
                let preset = Preset {
                    effects: vec![e],
                    ..Default::default()
                };
                let out = preset.apply(std::slice::from_ref(&x), RATE);
                assert!(out.is_ok(), "{} {pick}: {out:?}", kind.key);
            }
        }
        // Shorter than a piece of the stretch, and a single sample.
        for x in [&x[..500], &x[..1]] {
            for kind in TABLE {
                Preset {
                    effects: vec![Effect::new(kind)],
                    ..Default::default()
                }
                .apply(&[x.to_vec()], RATE)
                .ok();
            }
        }
    }

    #[test]
    fn pitch_keeps_the_length_and_speed_does_not() {
        let x = tone(440.0, 1.0);
        let low = run("[[effect]]\ntype='pitch'\nsemitones=-12", &x);
        assert_eq!(low.len(), x.len());
        assert!((hz(&low) - 220.0).abs() < 6.0, "{}", hz(&low));
        let slow = run("[[effect]]\ntype='speed'\ntimes=0.5", &x);
        assert_eq!(slow.len(), x.len() * 2);
        assert!((hz(&slow) - 220.0).abs() < 4.0);
        let long = run("[[effect]]\ntype='stretch'\ntimes=2", &x);
        assert!((hz(&long) - 440.0).abs() < 8.0 && long.len() == x.len() * 2);
    }

    #[test]
    fn an_eq_does_what_its_curve_says() {
        let text = "[[effect]]\ntype='eq'\n[[effect.band]]\nkind='bell'\nhz=1000\ndb=9\nq=1\n[[effect.band]]\nkind='low_cut'\nhz=120\n[[effect.band]]\nkind='high_shelf'\nhz=5000\ndb=-6";
        let bands = Preset::parse(text).unwrap().effects[0].bands.clone();
        for at in [60.0, 120.0, 400.0, 1000.0, 3000.0, 9000.0] {
            let x = tone(at, 1.0);
            let y = run(text, &x);
            let half = x.len() / 2;
            let measured = 20.0 * (rms(&y[half..]) / rms(&x[half..])).log10();
            let drawn = eq_response_db(&bands, f64::from(RATE), at) as f32;
            assert!(
                (measured - drawn).abs() < 0.2,
                "{at} Hz: {measured} against {drawn}"
            );
        }
        assert!((eq_response_db(&bands, f64::from(RATE), 1000.0) - 9.0).abs() < 0.5);
    }

    #[test]
    fn dynamics_do_what_they_say() {
        let gated = run(
            "[[effect]]\ntype='gate'\nunder_db=-20",
            &tone(300.0, 1.0)
                .iter()
                .map(|s| s * 0.05)
                .collect::<Vec<_>>(),
        );
        assert!(rms(&gated) < 1e-4);
        // -6 dB of peak, 14 over the threshold: 4 to 1 leaves 3.5 of them.
        let x = tone(300.0, 1.0);
        let y = run("[[effect]]\ntype='compressor'\nover_db=-20\nratio=4", &x);
        let half = x.len() / 2;
        let down = 20.0 * (rms(&y[half..]) / rms(&x[half..])).log10();
        assert!((down + 10.5).abs() < 1.0, "{down}");
    }

    #[test]
    fn an_echo_comes_when_it_should() {
        let mut x = vec![0f32; 100];
        x[0] = 1.0;
        let y = run(
            "[[effect]]\ntype='delay'\ntime_ms=100\nfeedback=0.5\ndark=0\nwet=0.5",
            &x,
        );
        assert_eq!((y[0], y[4800], y[9600]), (1.0, 0.5, 0.25));
        assert_eq!(y[2400], 0.0);
    }

    #[test]
    fn mistakes_in_a_file_are_named() {
        let says = |t: &str| format!("{:#}", Preset::parse(t).unwrap_err());
        assert!(says("[[effect]]\ntype='revreb'").contains("revreb"));
        assert!(says("[[effect]]\ntype='pitch'\nsemitone=2").contains("semitones"));
        assert!(says("[[effect]]\ntype='pitch'\nsemitones=90").contains("-24 to 24"));
        assert!(says("[[effect]]\nsize=1").contains("type"));
        assert!(
            says("[[effect]]\ntype='eq'\n[[effect.band]]\nkind='bell'\nhz=5\ndb=1").contains("20")
        );
        assert!(Preset::find("../x", Path::new(".")).is_err());
        assert!(format!("{:#}", Preset::find("nope", Path::new(".")).unwrap_err()).contains("orc"));
        assert_eq!(Preset::find("orc", Path::new(".")).unwrap().name, "Orc");
    }
}
