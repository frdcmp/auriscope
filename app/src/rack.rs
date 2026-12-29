//! A list of effects and what can be done to it: the Player's, a track's, a
//! clip's, the master's.

use auriscope::effects::{self, BandKind, Effect, TABLE};
use auriscope::project::Chain;

use crate::control::Command;
use crate::text;

/// Whether the command is about effects.
pub fn about(command: &Command) -> bool {
    matches!(
        command,
        Command::Preset { .. }
            | Command::EffectsOn { .. }
            | Command::AddEffect { .. }
            | Command::RemoveEffect { .. }
            | Command::MoveEffect { .. }
            | Command::SwitchEffect { .. }
            | Command::Knob { .. }
            | Command::EffectFile { .. }
            | Command::AddBand { .. }
            | Command::RemoveBand { .. }
            | Command::Band { .. }
    )
}

/// Does what the command says to the list. `None`: it is not about effects.
pub fn change(command: &Command, chain: Chain<'_>) -> Option<Result<(), String>> {
    let Chain { on: heard, effects } = chain;
    let mut done = || -> Result<bool, String> {
        match command {
            Command::Preset { name } if name.is_empty() => effects.clear(),
            Command::Preset { name } => {
                let found = effects::Preset::find(name).map_err(|e| format!("{e:#}"))?;
                *effects = found.effects;
                *heard = true;
            }
            Command::EffectsOn { on } => *heard = *on,
            Command::AddEffect { kind } => {
                let found = TABLE.iter().find(|k| k.key == kind).ok_or_else(|| {
                    let all: Vec<_> = TABLE.iter().map(|k| k.key).collect();
                    format!("{kind}: one of {}", all.join(", "))
                })?;
                let mut new = Effect::new(found);
                if found.key == "eq" {
                    new.bands = starting_bands();
                }
                // The first of an empty list is meant to be heard.
                *heard |= effects.is_empty();
                effects.push(new);
            }
            Command::RemoveEffect { number } => {
                effect(effects, *number)?;
                effects.remove(number - 1);
            }
            Command::MoveEffect { number, to } => {
                effect(effects, *number)?;
                effect(effects, *to)?;
                let moved = effects.remove(number - 1);
                effects.insert(to - 1, moved);
            }
            Command::SwitchEffect { number, on } => effect(effects, *number)?.on = *on,
            Command::Knob { number, key, value } => {
                let effect = effect(effects, *number)?;
                let found = knobs(effect).into_iter().find(|k| k.key == *key);
                let knob = found.ok_or_else(|| {
                    let all: Vec<_> = knobs(effect).into_iter().map(|k| k.key).collect();
                    format!("{key}: one of {}", all.join(", "))
                })?;
                turn(effect, key, value.clamp(knob.min, knob.max));
            }
            Command::EffectFile { number, slot, file } => {
                let effect = effect(effects, *number)?;
                let slots = effect.kind.files;
                let at = slots.iter().position(|s| s.key == *slot).ok_or_else(|| {
                    let all: Vec<_> = slots.iter().map(|s| s.key).collect();
                    match all.is_empty() {
                        true => format!("{} works with no file", effect.kind.label),
                        false => format!("{slot}: one of {}", all.join(", ")),
                    }
                })?;
                let ending = slots[at].ending;
                let is = |e: &std::ffi::OsStr| e.eq_ignore_ascii_case(ending);
                // One that comes with Auriscope is a name, not a file.
                let ours = file.starts_with(effects::gear::OURS);
                let other = !std::path::Path::new(file).extension().is_some_and(is);
                if !file.is_empty() && !ours && other {
                    return Err(format!("{slot}: a .{ending} file"));
                }
                // Only this one is looked at: a project names the others from its folder.
                let mut alone = Effect::new(effect.kind);
                alone.files[at] = file.clone();
                if let Some(why) = alone.trouble() {
                    return Err(why);
                }
                effect.files[at] = file.clone();
            }
            Command::AddBand { number, kind } => bands(effects, *number)?.push(effects::Band {
                kind: *kind,
                hz: 1000.0,
                db: 0.0,
                q: 0.7,
            }),
            Command::RemoveBand { number, band } => {
                self::band(effects, *number, *band)?;
                bands(effects, *number)?.remove(band - 1);
            }
            Command::Band { number, band, kind } => {
                self::band(effects, *number, *band)?.kind = *kind;
            }
            _ => return Ok(false),
        }
        Ok(true)
    };
    match done() {
        Ok(true) => Some(Ok(())),
        Ok(false) => None,
        Err(e) => Some(Err(e)),
    }
}

/// A new equaliser: one band for each thing one usually wants from it, all
/// flat but the rumble.
fn starting_bands() -> Vec<effects::Band> {
    let band = |kind, hz| effects::Band {
        kind,
        hz,
        db: 0.0,
        q: 0.7,
    };
    vec![
        band(BandKind::LowCut, 60.0),
        band(BandKind::LowShelf, 160.0),
        band(BandKind::Bell, 1000.0),
        band(BandKind::HighShelf, 6000.0),
    ]
}

fn effect(effects: &mut [Effect], number: usize) -> Result<&mut Effect, String> {
    let of = effects.len();
    let i = number.checked_sub(1);
    i.and_then(|i| effects.get_mut(i))
        .ok_or_else(|| text::effects_there(of))
}

fn bands(effects: &mut [Effect], number: usize) -> Result<&mut Vec<effects::Band>, String> {
    let effect = effect(effects, number)?;
    match effect.kind.key {
        "eq" => Ok(&mut effect.bands),
        _ => Err(format!("{number} is not an equaliser")),
    }
}

fn band(effects: &mut [Effect], number: usize, band: usize) -> Result<&mut effects::Band, String> {
    let all = bands(effects, number)?;
    let of = all.len();
    let i = band.checked_sub(1);
    i.and_then(|i| all.get_mut(i))
        .ok_or_else(|| format!("there are {of} bands"))
}

/// How far up and down an equaliser goes by hand.
pub const EQ_DB: f64 = 18.0;
pub const EQ_HZ: (f64, f64) = (20.0, 20_000.0);
pub const Q: (f64, f64) = (0.1, 30.0);

/// The cuts have no level.
pub fn is_cut(kind: BandKind) -> bool {
    matches!(kind, BandKind::LowCut | BandKind::HighCut)
}

/// One number of an effect, as it is turned.
pub struct Knob {
    /// `time_ms`; of an equaliser's second band, `2.hz`.
    pub key: String,
    pub label: String,
    pub min: f64,
    pub max: f64,
    pub value: f64,
    pub unit: &'static str,
}

impl Knob {
    fn by_ratio(&self) -> bool {
        self.min > 0.0 && self.max / self.min >= 50.0
    }

    /// 0 to 1, along its bar.
    pub fn place(&self) -> f64 {
        if self.by_ratio() {
            (self.value / self.min).ln() / (self.max / self.min).ln()
        } else {
            (self.value - self.min) / (self.max - self.min)
        }
    }

    pub fn at(&self, place: f64) -> f64 {
        let place = place.clamp(0.0, 1.0);
        if self.by_ratio() {
            self.min * (self.max / self.min).powf(place)
        } else {
            self.min + (self.max - self.min) * place
        }
    }

    pub fn shown(&self) -> String {
        let digits = match self.max - self.min {
            _ if self.unit == "dB" => 1,
            r if r > 500.0 => 0,
            r if r > 30.0 => 1,
            _ => 2,
        };
        format!("{:.digits$} {}", self.value, self.unit)
            .trim_end()
            .replace('-', "−")
    }
}

pub fn knobs(effect: &Effect) -> Vec<Knob> {
    let params = effect.kind.params.iter().zip(&effect.values);
    let mut all: Vec<Knob> = params
        .map(|(p, v)| {
            // `time_ms` reads better as `time`: the unit is on the number.
            let words: Vec<_> = p.key.split('_').collect();
            let said = usize::from(words.len() > 1 && !p.unit.is_empty());
            let label = match p.key {
                "wet" => "mix".into(),
                _ => words[..words.len() - said].join(" "),
            };
            Knob {
                key: p.key.into(),
                label,
                min: p.min,
                max: p.max,
                value: *v,
                unit: p.unit,
            }
        })
        .collect();
    for (i, b) in effect.bands.iter().enumerate() {
        let n = i + 1;
        let mut add = |key: &str, label: String, (min, max), value, unit| {
            all.push(Knob {
                key: format!("{n}.{key}"),
                label,
                min,
                max,
                value,
                unit,
            });
        };
        let name = b.kind.label().to_lowercase();
        add("hz", name, EQ_HZ, b.hz, "Hz");
        if !is_cut(b.kind) {
            add("db", "up or down".into(), (-EQ_DB, EQ_DB), b.db, "dB");
        }
        add("q", "narrowness".into(), Q, b.q, "");
    }
    all
}

fn turn(effect: &mut Effect, key: &str, value: f64) {
    if let Some((n, key)) = key.split_once('.') {
        let band = n
            .parse::<usize>()
            .ok()
            .and_then(|n| effect.bands.get_mut(n - 1));
        if let Some(b) = band {
            *match key {
                "hz" => &mut b.hz,
                "db" => &mut b.db,
                _ => &mut b.q,
            } = value;
        }
    } else if let Some(i) = effect.kind.params.iter().position(|p| p.key == key) {
        effect.values[i] = value;
    }
}
