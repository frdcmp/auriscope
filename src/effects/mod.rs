//! Effects, and presets of them.
//!
//! A preset is a TOML file: a name and a list of effects, applied in order.
//! Every value has a name, a range and a default, all in one place
//! ([`TABLE`]): the file is checked against it, and the window draws
//! its knobs from it. The original samples are never changed; [`Preset::apply`]
//! gives new ones, as many channels as there were.

pub mod dsp;
mod live;

pub use live::Live;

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

/// One step of a preset. In a file it is a table with its `type`, `on` when it
/// is off, and its values.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(try_from = "toml::Table", into = "toml::Table")]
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

    pub fn get(&self, key: &str) -> f64 {
        let i = self.kind.params.iter().position(|p| p.key == key);
        i.map_or(0.0, |i| self.values[i])
    }

    pub fn param(&self, key: &str) -> Option<&'static Param> {
        self.kind.params.iter().find(|p| p.key == key)
    }

    /// It needs the sound from the beginning to the end: how loud its loudest
    /// instant is, or what comes after. The others are [`Live`].
    pub fn whole(&self) -> bool {
        matches!(
            self.kind.key,
            "normalize" | "drive" | "pitch" | "speed" | "stretch" | "double" | "reverse"
        )
    }

    /// How long it goes on after the sound.
    pub fn tail_secs(&self) -> f64 {
        match self.kind.key {
            "reverb" => self.get("pre_ms") / 1000.0 + self.get("tail_secs"),
            "delay" => {
                let back = self.get("feedback");
                // Until it has died by 40 dB, or by thirty seconds.
                let times = if back > 0.01 {
                    (0.01f64.ln() / back.ln()).ceil()
                } else {
                    1.0
                };
                (self.get("time_ms") / 1000.0 * (times + 1.0)).min(30.0)
            }
            _ => 0.0,
        }
    }

    /// How much longer it makes a sound, without its tail.
    pub fn times(&self) -> f64 {
        match self.kind.key {
            "speed" => 1.0 / self.get("times"),
            "stretch" => self.get("times"),
            _ => 1.0,
        }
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

    fn apply(&self, mut ch: Vec<Vec<f32>>, rate: f64) -> Vec<Vec<f32>> {
        if let Some(mut live) = Live::new(self, rate, ch.len()) {
            let n = ch[0].len() + (self.tail_secs() * rate) as usize;
            ch.iter_mut().for_each(|c| c.resize(n, 0.0));
            live.run(&mut ch, n);
            return ch;
        }
        let v = |key: &str| self.get(key);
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
            "normalize" => {
                let by = amp(v("peak_db")) / peak;
                ch.iter_mut().flatten().for_each(|s| *s *= by);
                ch
            }
            "pitch" => dsp::pitch(&ch, v("semitones"), rate),
            "speed" => each(ch, &|x| dsp::resample(x, v("times"), rate)),
            "stretch" => dsp::stretch(&ch, v("times"), rate),
            "double" => {
                let second = dsp::pitch(&ch, v("semitones"), rate);
                let late = (v("delay_ms") / 1000.0 * rate) as usize;
                let gain = amp(v("db"));
                for (a, b) in ch.iter_mut().zip(&second) {
                    a.resize(n + late, 0.0);
                    let late = a[late..].iter_mut().zip(b);
                    late.for_each(|(o, s)| *o += s * gain);
                }
                ch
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
            "reverse" => each(ch, &|x| x.iter().rev().copied().collect()),
            _ => ch,
        }
    }
}

impl TryFrom<toml::Table> for Effect {
    type Error = anyhow::Error;

    fn try_from(t: toml::Table) -> Result<Self> {
        Self::from_table(t)
    }
}

impl From<Effect> for toml::Table {
    fn from(e: Effect) -> Self {
        e.to_table()
    }
}

/// How long a chain goes on after a sound.
pub fn tail_secs(chain: &[Effect]) -> f64 {
    let on = chain.iter().filter(|e| e.on);
    on.map(Effect::tail_secs).sum()
}

/// How much longer a chain makes a sound, without its tail.
pub fn times(chain: &[Effect]) -> f64 {
    chain.iter().filter(|e| e.on).map(Effect::times).product()
}

/// The sound with the effects on it, one after the other. Echoes and rooms
/// make it longer.
pub fn apply(chain: &[Effect], channels: Vec<Vec<f32>>, rate: u32) -> Result<Vec<Vec<f32>>> {
    let mut ch = channels;
    if ch.first().is_none_or(Vec::is_empty) {
        bail!("there is no sound in it");
    }
    for e in chain.iter().filter(|e| e.on) {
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

fn names() -> String {
    TABLE.iter().map(|k| k.key).collect::<Vec<_>>().join(", ")
}

fn amp(db: f64) -> f32 {
    10f64.powf(db / 20.0) as f32
}

fn mix(dry: &[f32], wet: &[f32], k: f64) -> Vec<f32> {
    let k = k as f32;
    dry.iter()
        .zip(wet)
        .map(|(d, w)| d * (1.0 - k) + w * k)
        .collect()
}

/// A named list of effects.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preset {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default, rename = "effect")]
    pub effects: Vec<Effect>,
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

/// A preset there is.
pub struct Known {
    /// What finds it: the name of its file.
    pub key: String,
    pub name: String,
    /// Saved by the person; else it comes with Auriscope.
    pub own: bool,
    /// One of its effects needs the whole sound: not for the master.
    pub whole: bool,
}

/// Every preset there is, the person's own first. One of theirs with the name of
/// a built-in one is in its place.
pub fn known() -> Vec<Known> {
    let own = user_dir().map(|d| in_folder(&d)).unwrap_or_default();
    let whole = |p: &Preset| p.effects.iter().any(Effect::whole);
    let mut all: Vec<_> = own
        .into_iter()
        .map(|(key, file)| Known {
            name: key.clone(),
            key,
            own: true,
            whole: Preset::load(&file).is_ok_and(|p| whole(&p)),
        })
        .collect();
    for (key, text) in BUILT_IN {
        if all.iter().all(|k| !k.key.eq_ignore_ascii_case(key))
            && let Ok(p) = Preset::parse(text)
        {
            all.push(Known {
                key: (*key).into(),
                whole: whole(&p),
                name: p.name,
                own: false,
            });
        }
    }
    all
}

/// Saves effects as one of the person's own presets, or as the file when the name
/// ends in `.toml`. Its name, and whether it took the place of another.
pub fn keep(name: &str, effects: Vec<Effect>) -> Result<(String, bool)> {
    let name = name.trim();
    if name.ends_with(".toml") {
        let path = Path::new(name);
        let folder = path.parent().unwrap_or(Path::new(""));
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        return keep_in(folder, &stem, effects);
    }
    keep_in(&user_dir().context("no folder for presets")?, name, effects)
}

fn keep_in(folder: &Path, name: &str, effects: Vec<Effect>) -> Result<(String, bool)> {
    let bad = |c: char| c.is_control() || "/\\:*?\"<>|".contains(c);
    if name.is_empty() || name.contains(bad) || name.starts_with('.') || name.ends_with('.') {
        bail!("“{name}” can't be the name of a preset");
    }
    if effects.is_empty() {
        bail!("there are no effects to save");
    }
    let old = in_folder(folder);
    let old = old.into_iter().find(|(k, _)| k.eq_ignore_ascii_case(name));
    let replaced = old.is_some();
    let path = old.map_or_else(|| folder.join(format!("{name}.toml")), |o| o.1);
    let preset = Preset {
        name: name.into(),
        effects,
        ..Preset::default()
    };
    preset.save(&path)?;
    Ok((name.into(), replaced))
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
        Ok(toml::from_str(text)?)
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
        for dir in [Some(folder.join("effects")), user_dir()]
            .into_iter()
            .flatten()
        {
            let all = in_folder(&dir);
            if let Some((_, file)) = all.iter().find(|f| f.0.eq_ignore_ascii_case(wanted)) {
                return Self::load(file);
            }
        }
        match BUILT_IN
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(&wanted.replace(' ', "-")))
        {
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
        Ok(toml::to_string_pretty(self)?)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
        }
        std::fs::write(path, self.to_toml()?).with_context(|| format!("write {}", path.display()))
    }

    pub fn apply(&self, channels: &[Vec<f32>], rate: u32) -> Result<Vec<Vec<f32>>> {
        apply(&self.effects, channels.to_vec(), rate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    fn wave(hz: f64, i: usize, rate: f64) -> f32 {
        (std::f64::consts::TAU * hz * i as f64 / rate).sin() as f32
    }

    /// Whatever the size of the blocks, and with the knobs touched but not
    /// moved, it is the same sound.
    #[test]
    fn a_block_at_a_time_is_the_same_as_all_at_once() {
        let x = tone(330.0, 0.4);
        for kind in TABLE {
            let mut e = Effect::new(kind);
            if kind.key == "eq" {
                e.bands = vec![Band {
                    kind: BandKind::Bell,
                    hz: 400.0,
                    db: 6.0,
                    q: 1.0,
                }];
            }
            let Some(mut live) = Live::new(&e, f64::from(RATE), 2) else {
                assert!(e.whole());
                continue;
            };
            let both = vec![x.clone(), x.iter().map(|s| s * 0.5).collect()];
            let all = apply(std::slice::from_ref(&e), both.clone(), RATE).unwrap();
            for size in [1, 7, 256] {
                live.clear();
                let mut out = vec![Vec::new(); 2];
                for at in (0..x.len()).step_by(size) {
                    let mut block: Vec<Vec<f32>> = both
                        .iter()
                        .map(|c| c[at..(at + size).min(c.len())].to_vec())
                        .collect();
                    let n = block[0].len();
                    assert!(live.turn(&e));
                    live.run(&mut block, n);
                    out.iter_mut().zip(block).for_each(|(o, b)| o.extend(b));
                }
                for (a, b) in all.iter().zip(&out) {
                    let far = a.iter().zip(b).map(|(a, b)| (a - b).abs());
                    let far = far.fold(0f32, f32::max);
                    assert!(far < 1e-4, "{} in blocks of {size}: {far}", kind.key);
                }
            }
        }
    }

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
    fn a_preset_is_saved_and_found_again() {
        let dir = std::env::temp_dir().join(format!("auriscope-chain-{}", std::process::id()));
        let folder = dir.join("effects");
        let orc = Preset::find("Orc", &dir).unwrap().effects;
        let keep = |name: &str, e: &[Effect]| keep_in(&folder, name, e.to_vec());
        assert_eq!(keep("My guard", &orc).unwrap(), ("My guard".into(), false));
        assert_eq!(Preset::find("my guard", &dir).unwrap().effects, orc);
        assert!(keep("my guard", &orc[..1]).unwrap().1);
        assert_eq!(in_folder(&folder).len(), 1);
        assert_eq!(Preset::find("My guard", &dir).unwrap().effects.len(), 1);
        assert!(keep("a/b", &orc).is_err() && keep("", &orc).is_err() && keep("c", &[]).is_err());
        std::fs::remove_dir_all(&dir).ok();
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
        // As the menu writes it, too.
        assert!(Preset::find("Clean voice", Path::new(".")).is_ok());
        assert!(Preset::find("../x", Path::new(".")).is_err());
        assert!(format!("{:#}", Preset::find("nope", Path::new(".")).unwrap_err()).contains("orc"));
        assert_eq!(Preset::find("orc", Path::new(".")).unwrap().name, "Orc");
    }
}
