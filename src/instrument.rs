//! Instruments: VST3 plugins that play the notes of a track.
//!
//! A plugin is never in this process. The program starts itself again with
//! [`ASKED`], the plugin plays all of a clip there, faster than it is heard, and
//! what it played is read from a file. One that breaks takes nothing with it.

use std::fmt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use vst3_host::midi::{MidiChannel, MidiEvent};
use vst3_host::transport::TransportState;
use vst3_host::{AudioBuffers, Plugin, ProcessMode, Vst3Host};

use crate::midi::Score;

const ASKED: &str = "--play-instrument";
const BLOCK: usize = 512;
/// A plugin that takes longer has stopped.
const PATIENCE: Duration = Duration::from_secs(120);
/// At the end of a clip, or what is cut there clicks.
const FADE: f64 = 0.005;
/// The plugin that plays `.sfz` files.
const PLAYER: &str = "sfizz";

/// What plays the notes of a track.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Instrument {
    /// The `.vst3`.
    pub plugin: PathBuf,
    /// The `.sfz` it plays, when it is a player of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<PathBuf>,
}

impl fmt::Display for Instrument {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let of = self.sound.as_ref().unwrap_or(&self.plugin);
        f.write_str(&of.file_stem().unwrap_or_default().to_string_lossy())
    }
}

fn ends(path: &Path, with: &str) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(with))
}

/// What is directly in a folder, by name.
fn inside(folder: &Path) -> Vec<PathBuf> {
    let all = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut all: Vec<_> = all.map(|e| e.path()).collect();
    all.sort();
    all
}

/// The `.sfz` files of a library: those nearest to its folder. Deeper ones are
/// parts of them.
fn sfz(folder: &Path, deep: usize) -> Vec<PathBuf> {
    let all = inside(folder);
    let own: Vec<_> = all.iter().filter(|p| ends(p, "sfz")).cloned().collect();
    if !own.is_empty() || deep == 0 {
        return own;
    }
    let folders = all.iter().filter(|p| p.is_dir());
    folders.flat_map(|p| sfz(p, deep - 1)).collect()
}

/// All there are in a folder: the plugins in `plugins`, and the sounds in `sounds`.
pub fn all(folder: &Path) -> Vec<Instrument> {
    let plugins = inside(&folder.join("plugins"));
    let plugins: Vec<_> = plugins.into_iter().filter(|p| ends(p, "vst3")).collect();
    let is_player = |p: &&PathBuf| p.file_stem().is_some_and(|n| n == PLAYER);
    let player = plugins.iter().find(is_player).cloned();
    let sounds = player.iter().flat_map(|player| {
        let sounds = sfz(&folder.join("sounds"), 5).into_iter();
        sounds.map(|s| Instrument {
            plugin: player.clone(),
            sound: Some(s),
        })
    });
    let own = plugins.iter().filter(|p| !is_player(p));
    let own = own.map(|p| Instrument {
        plugin: p.clone(),
        sound: None,
    });
    sounds.chain(own).collect()
}

/// By its name or a part of it, or by its file.
pub fn find(folder: &Path, name: &str) -> Result<Instrument> {
    let (all, path) = (all(folder), Path::new(name));
    if path.is_absolute() {
        if !path.exists() {
            bail!("{name} is not there");
        }
        if ends(path, "vst3") {
            return Ok(Instrument {
                plugin: path.into(),
                sound: None,
            });
        }
        let player = all.into_iter().find(|i| i.sound.is_some());
        let player = player.with_context(|| {
            format!(
                "{PLAYER}.vst3 plays .sfz files, and is not in {}",
                folder.display()
            )
        })?;
        return Ok(Instrument {
            sound: Some(path.into()),
            ..player
        });
    }
    let name = name.to_lowercase();
    let is = |i: &&Instrument| i.to_string().to_lowercase() == name;
    let has = |i: &&Instrument| i.to_string().to_lowercase().contains(&name);
    let found = all.iter().find(is).or_else(|| all.iter().find(has));
    found
        .cloned()
        .with_context(|| format!("no instrument in {} is called “{name}”", folder.display()))
}

#[derive(Serialize, Deserialize)]
struct Request {
    instrument: Instrument,
    /// The notes, and where what is played goes.
    score: PathBuf,
    to: PathBuf,
    bpm: f64,
    rate: u32,
}

/// The notes of a `.mid` file, played at this tempo and rate: two channels.
pub fn play(instrument: &Instrument, score: &Path, bpm: f64, rate: u32) -> Result<Vec<Vec<f32>>> {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let n = COUNT.fetch_add(1, Ordering::Relaxed);
    let own = format!("auriscope-play-{}-{n}", std::process::id());
    let to = std::env::temp_dir().join(own);
    let request = serde_json::to_string(&Request {
        instrument: instrument.clone(),
        score: score.into(),
        to: to.clone(),
        bpm,
        rate,
    })?;
    // The file of the program may be a newer one by now.
    let own = match cfg!(target_os = "linux") {
        true => PathBuf::from("/proc/self/exe"),
        false => std::env::current_exe()?,
    };
    let played = run(Command::new(own).arg(ASKED).arg(request)).and_then(|()| {
        let bytes = std::fs::read(&to).context("it played nothing")?;
        let samples = bytes.as_chunks::<4>().0.iter();
        let samples: Vec<f32> = samples.map(|b| f32::from_le_bytes(*b)).collect();
        let (left, right) = samples.split_at(samples.len() / 2);
        Ok(vec![left.to_vec(), right.to_vec()])
    });
    std::fs::remove_file(&to).ok();
    played.with_context(|| instrument.to_string())
}

/// What it says when it fails is its last line.
fn run(command: &mut Command) -> Result<()> {
    let log = std::env::temp_dir().join(format!(
        "auriscope-play-{}-{:?}.log",
        std::process::id(),
        std::thread::current().id()
    ));
    let out = std::fs::File::create(&log)?;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(out)
        .spawn()?;
    let since = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break Some(status);
        }
        if since.elapsed() > PATIENCE {
            child.kill().ok();
            child.wait().ok();
            break None;
        }
        std::thread::sleep(Duration::from_millis(3));
    };
    let said = std::fs::read(&log).unwrap_or_default();
    std::fs::remove_file(&log).ok();
    match status {
        Some(s) if s.success() => Ok(()),
        None => bail!("the plugin did not answer"),
        Some(_) => {
            let said = String::from_utf8_lossy(&said);
            let why = said.lines().rev().find_map(|l| l.strip_prefix(ASKED));
            bail!("{}", why.map_or("the plugin crashed", str::trim))
        }
    }
}

/// The other side: when this program was started to play, it does, and that is
/// all. To be asked first of all in `main`.
pub fn serve() {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() != Some(ASKED) {
        return;
    }
    let request = args.next().unwrap_or_default();
    let done = serde_json::from_str(&request)
        .map_err(Into::into)
        .and_then(|r| perform(&r));
    if let Err(e) = &done {
        eprintln!("\n{ASKED} {}", format!("{e:#}").replace('\n', " "));
    }
    std::process::exit(i32::from(done.is_err()));
}

fn perform(r: &Request) -> Result<()> {
    let score = Score::open(&r.score)?;
    let rate = f64::from(r.rate);
    let beat = 60.0 / r.bpm * rate;
    let mut host = Vst3Host::builder()
        .sample_rate(rate)
        .block_size(BLOCK)
        .tempo(r.bpm)
        .probe_editor_on_load(false)
        .build()?;
    let mut plugin = host.load_plugin(&r.instrument.plugin)?;
    plugin.set_process_mode(ProcessMode::Offline)?;
    if let Some(sound) = &r.instrument.sound {
        open_sound(&mut plugin, sound)?;
    }
    plugin.start_processing()?;
    let channel = MidiChannel::Ch1;
    let mut events = Vec::new();
    for n in &score.notes {
        let at = |beats: f64| (beats * beat).round() as usize;
        let (key, on, off) = (n.key, at(n.at), at(n.at + n.long).max(at(n.at) + 1));
        let start = MidiEvent::NoteOn {
            channel,
            note: key,
            velocity: n.hard,
        };
        let end = MidiEvent::NoteOff {
            channel,
            note: key,
            velocity: 0,
        };
        events.push((on, 1, start));
        events.push((off, 0, end));
    }
    events.sort_by_key(|e| (e.0, e.1));
    // Some answer later than they are asked: that much is left out at the start.
    let late = plugin.latency_samples() as usize;
    let long = (score.long * beat).ceil() as usize + 1;
    let mut out = [(); 2].map(|()| Vec::with_capacity(long + late + BLOCK));
    let mut buffers = AudioBuffers::new(0, 2, BLOCK, rate);
    let mut next = 0;
    for at in (0..long + late).step_by(BLOCK) {
        plugin.set_transport_state(
            TransportState::new()
                .with_playing(true)
                .with_project_time_samples(at as i64)
                .with_project_time_music(Some(at as f64 / beat))
                .with_tempo(Some(r.bpm)),
        )?;
        while let Some((when, _, event)) = events.get(next).filter(|e| e.0 < at + BLOCK) {
            plugin.send_midi_event_at(*event, (when - at) as i32)?;
            next += 1;
        }
        buffers.clear();
        plugin.process_audio(&mut buffers)?;
        for (o, b) in out.iter_mut().zip(&buffers.outputs) {
            o.extend_from_slice(b);
        }
    }
    let fade = (FADE * rate) as usize;
    let mut bytes = Vec::with_capacity(long * 8);
    for ch in &out {
        for (i, s) in ch.iter().skip(late).take(long).enumerate() {
            let s = s * ((long - i) as f32 / fade as f32).min(1.0);
            bytes.extend_from_slice(&if s.is_finite() { s } else { 0.0 }.to_le_bytes());
        }
    }
    std::fs::write(&r.to, bytes)?;
    Ok(())
}

/// Has the player open an `.sfz`. That is not something every plugin can be asked: it
/// is told by what it remembers, where the file is written after the number of
/// its version.
fn open_sound(plugin: &mut Plugin, sound: &Path) -> Result<()> {
    // The host's own: 16 bytes, its version, how long the plugin's part is, and
    // how long the one of its window.
    const LONG: usize = 20;
    const OWN: usize = 28;
    // Of the plugin's: its version, then an empty name, that is one zero.
    const NAME: usize = OWN + 8;
    let state = plugin.save_state()?;
    let long = state.get(NAME..NAME + 5);
    if plugin.info().name != PLAYER || long != Some([1, 0, 0, 0, 0].as_slice()) {
        bail!("only {PLAYER} plays .sfz files, a version of it that is known");
    }
    if !sound.is_file() {
        bail!("{} is not there", sound.display());
    }
    let name = sound.to_str().context("the name of the file")?.as_bytes();
    let mut new = state[OWN..NAME].to_vec();
    new.extend((name.len() as u32 + 1).to_le_bytes());
    new.extend(name);
    new.extend(&state[NAME + 4..]);
    let mut all = state[..LONG].to_vec();
    all.extend((new.len() as u32).to_le_bytes());
    all.extend(&state[LONG + 4..OWN]);
    all.extend(new);
    Ok(plugin.load_state(&all)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_has_plugins_and_sounds() {
        let dir = std::env::temp_dir().join(format!("auriscope-inst-{}", std::process::id()));
        for f in [
            "sounds/bass/Fingers/Programs/01 soft.sfz",
            "sounds/bass/Fingers/Programs/maps/a.sfz",
            "sounds/drums/Rock.sfz",
            "plugins/Synth.vst3/x",
        ] {
            let f = dir.join(f);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, "").unwrap();
        }
        let names = |d: &Path| all(d).iter().map(ToString::to_string).collect::<Vec<_>>();
        assert_eq!(names(&dir), ["Synth"], "nothing plays the sounds");
        std::fs::create_dir_all(dir.join("plugins/sfizz.vst3")).unwrap();
        let there = names(&dir);
        assert_eq!(there, ["01 soft", "Rock", "Synth"]);
        assert_eq!(find(&dir, "soft").unwrap().to_string(), "01 soft");
        assert!(find(&dir, "piano").is_err());
        let own = dir.join("sounds/bass/Fingers/Programs/maps/a.sfz");
        assert_eq!(find(&dir, own.to_str().unwrap()).unwrap().sound, Some(own));
        std::fs::remove_dir_all(&dir).ok();
    }
}
