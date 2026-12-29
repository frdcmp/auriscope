//! The amps, pedals and cabinets that come with Auriscope. An effect names one as
//! `auriscope:Fender Twin Reverb`: it is in the program, so no project and no
//! saved chain has a copy of it.
//!
//! ```text
//! assets/gear/
//!   amps/       Neural Amp Modeler files, gzipped
//!   cabinets/   what each answers to a click: 32-bit floats, one channel, 48 kHz
//!   CREDITS.md  who made each, and under which licence
//! ```
//!
//! The amps are as loud as each other with the same guitar: `db` is what that
//! takes. The cabinets were made as loud as each other when their files were.

use std::io::Read;

/// What the name of one of them begins with, where a file would be named.
pub const OURS: &str = "auriscope:";
/// The rate the cabinets are at.
pub const CABINET_RATE: u32 = 48_000;

/// An amp, a pedal or a cabinet.
pub struct Gear {
    pub name: &'static str,
    /// Where it is listed: `Clean`, `Pedals`.
    pub group: &'static str,
    /// What brings an amp to how loud all of them are.
    pub db: f64,
    file: &'static [u8],
}

macro_rules! amps {
    ($(($group:literal, $name:literal, $db:literal)),* $(,)?) => {
        pub static AMPS: &[Gear] = &[$(Gear {
            name: $name,
            group: $group,
            db: $db,
            file: include_bytes!(concat!("../../assets/gear/amps/", $name, ".nam.gz")),
        }),*];
    };
}

macro_rules! cabinets {
    ($($name:literal),* $(,)?) => {
        pub static CABINETS: &[Gear] = &[$(Gear {
            name: $name,
            group: "",
            db: 0.0,
            file: include_bytes!(concat!("../../assets/gear/cabinets/", $name, ".f32")),
        }),*];
    };
}

include!("../../assets/gear/list.rs");

/// The one a file's name means. `None`: it is a file. An error: no such one.
pub fn named(all: &'static [Gear], file: &str) -> Option<Result<&'static Gear, String>> {
    let name = file.strip_prefix(OURS)?;
    let found = all.iter().find(|g| g.name == name);
    Some(found.ok_or_else(|| format!("{name} does not come with this Auriscope")))
}

/// How a file is called where it is shown: one of ours by its name.
pub fn shown(file: &str) -> String {
    let stem = || std::path::Path::new(file).file_stem();
    match file.strip_prefix(OURS) {
        Some(name) => name.into(),
        None => stem().map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
    }
}

impl Gear {
    /// What an effect names it as.
    pub fn file(&self) -> String {
        format!("{OURS}{}", self.name)
    }

    /// An amp's model, as its `.nam` file has it.
    pub fn model(&self) -> impl Read {
        flate2::read::GzDecoder::new(self.file)
    }

    /// A cabinet's answer to a click.
    pub fn click(&self) -> Vec<f32> {
        let (each, _) = self.file.as_chunks::<4>();
        each.iter().map(|b| f32::from_le_bytes(*b)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::{Preset, apply};
    use std::path::Path;

    #[test]
    fn every_one_of_them_is_what_it_is_to_be() {
        for g in AMPS {
            let read = nam_rs::NamModel::from_reader(g.model());
            let read = read.unwrap_or_else(|e| panic!("{}: {e}", g.name));
            nam_rs::Model::from_nam_without_prewarm(&read)
                .unwrap_or_else(|e| panic!("{}: {e}", g.name));
            assert!(g.db.abs() < 40.0 && !g.group.is_empty(), "{}", g.name);
        }
        for g in CABINETS {
            let click = g.click();
            let most = (0.5 * f64::from(CABINET_RATE)) as usize;
            assert!(!click.is_empty() && click.len() <= most, "{}", g.name);
            assert!(click.iter().all(|t| t.is_finite()), "{}", g.name);
        }
        // No two with one name: an effect names them by it.
        for all in [AMPS, CABINETS] {
            let mut names: Vec<_> = all.iter().map(|g| g.name).collect();
            names.sort_unstable();
            names.dedup();
            assert_eq!(names.len(), all.len());
        }
    }

    #[test]
    fn an_effect_names_one_and_no_file_is_looked_for() {
        let text = "[[effect]]\ntype = 'amp'\nmodel = 'auriscope:Vox AC15'\n\n\
                    [[effect]]\ntype = 'cabinet'\ncabinet = 'auriscope:AC30'\n";
        let chain = Preset::parse(text).unwrap().effects;
        assert!(chain.iter().all(|e| e.trouble().is_none()));
        // In a project, and beside a saved chain, it is still only its name.
        let home = chain[0].at_home(Path::new("/a/project"));
        assert_eq!(home.file("model"), Some("auriscope:Vox AC15"));
        let dir = std::env::temp_dir().join(format!("auriscope-gear-{}", std::process::id()));
        let preset = Preset {
            description: String::new(),
            effects: chain.clone(),
        };
        preset.save(&dir.join("ours.aurifx")).unwrap();
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        assert_eq!(Preset::load(&dir.join("ours.aurifx")).unwrap(), preset);
        std::fs::remove_dir_all(&dir).ok();

        // It is heard, and about as loud as what went in.
        let at = |i: usize| (std::f64::consts::TAU * 220.0 * i as f64 / 48_000.0).sin();
        let tone: Vec<f32> = (0..12_000).map(|i| at(i) as f32 * 0.1).collect();
        let out = apply(&chain, vec![tone], 48_000).unwrap();
        let loud = out[0].iter().fold(0f32, |m, s| m.max(s.abs()));
        assert!(loud > 0.01 && loud < 4.0, "{loud}");

        // One that is not there says so.
        let gone = Preset::parse("[[effect]]\ntype = 'amp'\nmodel = 'auriscope:No amp'\n");
        let why = gone.unwrap().effects[0].trouble().unwrap();
        assert_eq!(why, "No amp does not come with this Auriscope");
        assert_eq!(shown("auriscope:Vox AC15"), "Vox AC15");
        assert_eq!(shown("/a/b/Own amp.nam"), "Own amp");
    }
}
