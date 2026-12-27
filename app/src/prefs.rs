//! What is remembered of the person: the microphone, where projects go, which
//! ones were open.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const RECENT: usize = 12;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// `None`: the system's.
    pub mic: Option<String>,
    /// Which of its channels, from 0. `None`: the one the voice is in.
    pub channel: Option<usize>,
    pub folder: Option<PathBuf>,
    pub recent: Vec<PathBuf>,
    /// The reference is heard before each recording.
    pub reference_first: bool,
    /// When a newer version was last looked for, in seconds.
    pub update_checked: u64,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            mic: None,
            channel: None,
            folder: None,
            recent: Vec::new(),
            reference_first: true,
            update_checked: 0,
        }
    }
}

fn file() -> Option<PathBuf> {
    // A test has no business with the person's own.
    if cfg!(test) {
        return None;
    }
    Some(
        auriscope::effects::user_dir()?
            .parent()?
            .join("record.json"),
    )
}

impl Prefs {
    pub fn load() -> Self {
        file()
            .and_then(|f| std::fs::read(f).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// Not worth a message when it fails: it is only a convenience.
    pub fn save(&self) {
        let Some(file) = file() else { return };
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).ok();
        }
        if let Ok(text) = serde_json::to_vec_pretty(self) {
            std::fs::write(file, text).ok();
        }
    }

    pub fn opened(&mut self, path: &Path) {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        self.recent.retain(|p| *p != path);
        self.recent.insert(0, path);
        self.recent.truncate(RECENT);
        self.save();
    }

    /// Where new projects go.
    pub fn projects(&self) -> PathBuf {
        self.folder.clone().unwrap_or_else(|| {
            let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
            let home = PathBuf::from(home.unwrap_or_default());
            music(&home).join("Auriscope")
        })
    }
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
