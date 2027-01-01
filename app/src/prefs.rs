//! What is remembered of the person: the microphone, where projects go, which
//! ones were open, how a sound is drawn.

use std::path::{Path, PathBuf};

use auriscope::analysis::colormap::{ColorMap, CustomStops, DEFAULT_CUSTOM};
use auriscope::analysis::stft::StftParams;
use serde::{Deserialize, Serialize};

use crate::control::{OVERLAPS, Rgb};
use crate::flow::Flow;

const RECENT: usize = 12;
const RECORD: &str = "record.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// `None`: the system's.
    pub mic: Option<String>,
    /// Which of its channels, from 0. `None`: the one the voice is in.
    pub channel: Option<usize>,
    /// Where it plays. `None`: where the system does.
    pub speakers: Option<String>,
    pub folder: Option<PathBuf>,
    /// The folder with `plugins` and `sounds`; none: the music folder.
    pub instruments: Option<PathBuf>,
    pub recent: Vec<PathBuf>,
    /// The other tracks are heard while recording.
    pub hear_others: bool,
    /// Bars the metronome counts before a recording.
    pub count_in: u32,
    /// On stop the playhead goes back to where it started.
    pub stop_returns: bool,
    /// The track that is chosen is heard alone.
    pub solo_selected: bool,
    /// Of the projects that are made.
    pub rate: u32,
    /// When a newer version was last looked for, in seconds.
    pub update_checked: u64,
    pub look_for_newer: bool,
    /// Of the script recorder.
    pub script: Flow,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            mic: None,
            channel: None,
            speakers: None,
            folder: None,
            instruments: None,
            recent: Vec::new(),
            hear_others: true,
            count_in: 1,
            stop_returns: true,
            solo_selected: false,
            rate: auriscope::project::usual_rate(),
            update_checked: 0,
            look_for_newer: true,
            script: Flow::default(),
        }
    }
}

fn file(name: &str) -> Option<PathBuf> {
    // A test has no business with the person's own.
    if cfg!(test) {
        return None;
    }
    Some(auriscope::effects::config_dir()?.join(name))
}

pub fn read<T: Default + serde::de::DeserializeOwned>(name: &str) -> T {
    file(name)
        .and_then(|f| std::fs::read(f).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Not worth a message when it fails: it is only a convenience.
pub fn write(name: &str, what: &impl Serialize) {
    let Some(file) = file(name) else { return };
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).ok();
    }
    if let Ok(text) = serde_json::to_vec_pretty(what) {
        std::fs::write(file, text).ok();
    }
}

/// What a picture of the spectrogram is coloured by.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub palette: ColorMap,
    /// Quiet, medium and loud, of the person's own palette.
    pub custom: CustomStops,
    pub contrast: f32,
    pub log: bool,
    pub db: (f32, f32),
}

impl Default for Look {
    fn default() -> Self {
        Self {
            palette: ColorMap::Inferno,
            custom: DEFAULT_CUSTOM,
            contrast: 1.0,
            log: true,
            db: (-95.0, -5.0),
        }
    }
}

/// How the Player draws a sound.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Drawing {
    pub look: Look,
    pub stft: StftParams,
    pub spectrum: bool,
    /// The waveform over the spectrogram, in one view.
    pub merged: bool,
    pub wave_opacity: f32,
    pub spec_opacity: f32,
    pub wave: Rgb,
}

impl Default for Drawing {
    fn default() -> Self {
        Self {
            look: Look::default(),
            stft: StftParams::default(),
            spectrum: true,
            merged: false,
            wave_opacity: 0.6,
            spec_opacity: 1.0,
            wave: WAVE,
        }
    }
}

/// The accent colour, so that the waveform goes with the rest.
pub const WAVE: Rgb = [0x6e, 0xaa, 0xfa];
pub const CONTRAST: (f32, f32) = (0.4, 2.5);
pub const FLOOR: (f32, f32) = (-120.0, -20.0);
pub const CEILING: (f32, f32) = (-60.0, 0.0);
/// The least there is between the two.
pub const SPAN: f32 = 6.0;
pub const OPACITY: (f32, f32) = (0.05, 1.0);

const DRAWING: &str = "view.json";

impl Drawing {
    /// Whatever somebody wrote in the file, it can be drawn with.
    pub fn load() -> Self {
        read::<Self>(DRAWING).sane()
    }

    fn sane(mut self) -> Self {
        let was = Self::default();
        let overlap = (self.stft.overlap_num, self.stft.overlap_den);
        if !StftParams::SIZES.contains(&self.stft.window_size)
            || !OVERLAPS.iter().any(|(_, o)| *o == overlap)
        {
            self.stft = was.stft;
        }
        let (from, to) = self.look.db;
        if !(from >= FLOOR.0 && to <= CEILING.1 && to - from >= SPAN) {
            self.look.db = was.look.db;
        }
        self.look.contrast = self.look.contrast.clamp(CONTRAST.0, CONTRAST.1);
        self.wave_opacity = self.wave_opacity.clamp(OPACITY.0, OPACITY.1);
        self.spec_opacity = self.spec_opacity.clamp(OPACITY.0, OPACITY.1);
        self
    }

    pub fn save(&self) {
        write(DRAWING, self);
    }
}

impl Prefs {
    pub fn load() -> Self {
        read(RECORD)
    }

    pub fn save(&self) {
        write(RECORD, self);
    }

    pub fn opened(&mut self, path: &Path) {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        self.recent.retain(|p| *p != path);
        self.recent.insert(0, path);
        self.recent.truncate(RECENT);
        self.save();
    }

    /// Where the plugins and their sounds are.
    pub fn instruments(&self) -> PathBuf {
        self.instruments.clone().unwrap_or_else(|| music(&home()))
    }

    /// Where new projects go.
    pub fn projects(&self) -> PathBuf {
        self.folder
            .clone()
            .unwrap_or_else(|| music(&home()).join("Auriscope"))
    }
}

/// What is known of the plugins.
pub fn plugins() -> Option<PathBuf> {
    file("plugins.json")
}

fn home() -> PathBuf {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    PathBuf::from(home.unwrap_or_default())
}

/// The music folder, whatever it is called in the person's language.
fn music(home: &Path) -> PathBuf {
    let dirs = std::fs::read_to_string(home.join(".config/user-dirs.dirs")).unwrap_or_default();
    dirs.lines()
        .find_map(|l| l.strip_prefix("XDG_MUSIC_DIR="))
        .map(|v| {
            v.trim_matches('"')
                .replace("$HOME", &home.to_string_lossy())
        })
        .map(PathBuf::from)
        // Switched off there, it is the home folder itself.
        .filter(|p| p.is_absolute() && p.components().ne(home.components()))
        .unwrap_or_else(|| home.join("Music"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_broken_file_still_draws() {
        let all = Drawing::default();
        assert_eq!(all.sane(), all);
        let mut bad = all;
        bad.stft.window_size = 0;
        bad.stft.overlap_den = 0;
        bad.look.db = (0.0, -90.0);
        bad.look.contrast = 900.0;
        let good = bad.sane();
        assert_eq!((good.stft, good.look.db), (all.stft, all.look.db));
        assert_eq!(good.look.contrast, CONTRAST.1);
        // One key only: the rest is as it always was.
        let one: Drawing = serde_json::from_str(r#"{"merged": true}"#).unwrap();
        assert!(one.merged && one.look == all.look);
    }
}
