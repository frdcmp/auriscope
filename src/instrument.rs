//! Instruments: VST3 plugins that play the notes of a track.
//!
//! A plugin is never in this process. The program starts itself again with
//! [`ASKED`], the plugin plays all of a clip there, faster than it is heard, and
//! what it played is read from a file. One that breaks takes nothing with it.

use std::fmt;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use vst3_host::host::ConnectionPolicy;
use vst3_host::midi::{MidiChannel, MidiEvent};
use vst3_host::transport::TransportState;
use vst3_host::{AudioBuffers, Plugin, ProcessMode, Vst3Host};

use crate::audio::Source;
use crate::midi::Score;

pub use vst3_host;

const ASKED: &str = "--play-instrument";
/// How long one may read its sounds before it is taken as it is, and between two looks.
const READING: Duration = Duration::from_secs(10);
const REST: Duration = Duration::from_millis(700);
/// Nobody hears less: -80 dB.
const SILENT: f32 = 1e-4;
/// What stands before the reason, when one of these fails.
pub(crate) const WHY: &str = "auriscope says:";
const BLOCK: usize = 512;
/// A plugin that takes longer has stopped.
const PATIENCE: Duration = Duration::from_secs(120);
/// At the end of a clip, or what is cut there clicks.
const FADE: f64 = 0.005;
/// The settings of a plugin, in the format every VST3 program has.
pub const PRESET: &str = "vstpreset";

fn yes() -> bool {
    true
}

fn is_true(b: &bool) -> bool {
    *b
}

/// What plays the notes of a track.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Instrument {
    /// The `.vst3`.
    pub plugin: PathBuf,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub on: bool,
    /// How it is set, from the project's folder; none: as it begins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<PathBuf>,
    /// The name of the preset it was set by last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
}

impl Instrument {
    /// As it begins.
    pub fn new(plugin: PathBuf) -> Self {
        Self {
            plugin,
            on: true,
            state: None,
            preset: None,
        }
    }
}

impl fmt::Display for Instrument {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&stem(&self.plugin))
    }
}

pub(crate) fn stem(file: &Path) -> String {
    let stem = file.file_stem().unwrap_or_default();
    stem.to_string_lossy().into_owned()
}

fn ends(path: &Path, with: &str) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(with))
}

/// The files that end like this in a folder and those in it, by name. A plugin is
/// often a folder itself, and is not looked into.
fn inside(folder: &Path, ending: &str, deep: usize) -> Vec<PathBuf> {
    let all = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut all: Vec<_> = all.map(|e| e.path()).collect();
    all.sort();
    let mut found = Vec::new();
    for path in all {
        if ends(&path, ending) {
            found.push(path);
        } else if deep > 0 && path.is_dir() {
            found.extend(inside(&path, ending, deep - 1));
        }
    }
    found
}

/// By its name, or by a part of it.
fn called<'a, T>(all: &'a [T], name: &str, of: impl Fn(&T) -> String) -> Option<&'a T> {
    let name = name.to_lowercase();
    let is = |i: &&T| of(i).to_lowercase() == name;
    let has = |i: &&T| of(i).to_lowercase().contains(&name);
    all.iter().find(is).or_else(|| all.iter().find(has))
}

/// The files of the plugins: in the `plugins` of a folder, and where the system has
/// them. One that is in more places is taken from the first.
pub fn files(folder: &Path) -> Vec<PathBuf> {
    files_in(folder, vst3_host::discovery::scan_standard_paths())
}

fn files_in(folder: &Path, more: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = Vec::new();
    for folder in std::iter::once(folder.join("plugins")).chain(more) {
        for file in inside(&folder, "vst3", 2) {
            if !all.iter().any(|a| a.file_name() == file.file_name()) {
                all.push(file);
            }
        }
    }
    all
}

/// All there are.
pub fn all(folder: &Path) -> Vec<Instrument> {
    let plugins = files(folder);
    plugins.into_iter().map(Instrument::new).collect()
}

/// By its name or a part of it, or by its file.
pub fn find(folder: &Path, name: &str) -> Result<Instrument> {
    let path = Path::new(name);
    if path.is_absolute() {
        if !path.exists() || !ends(path, "vst3") {
            bail!("{name} is no VST3 plugin");
        }
        return Ok(Instrument::new(path.into()));
    }
    let found = called(&all(folder), name, ToString::to_string).cloned();
    found.with_context(|| {
        let folder = folder.join("plugins");
        format!(
            "there is no plugin called “{name}”; they go in {}",
            folder.display()
        )
    })
}

/// Where the presets of a plugin are.
pub fn presets_of(folder: &Path, plugin: &Path) -> PathBuf {
    folder.join("presets").join(stem(plugin))
}

/// Each with its name, that has the folders it is in: `Bass/Warm`. Those in none are
/// the first.
pub fn presets(folder: &Path, plugin: &Path) -> Vec<(String, PathBuf)> {
    let own = presets_of(folder, plugin);
    let all = inside(&own, PRESET, 3).into_iter();
    let all = all.map(|file| {
        let name = file.strip_prefix(&own).unwrap_or(&file).with_extension("");
        (name.to_string_lossy().replace('\\', "/"), file)
    });
    let mut all: Vec<_> = all.collect();
    all.sort_by_cached_key(|(name, _)| {
        let (folder, name) = parts(name);
        (folder.to_lowercase(), name.to_lowercase())
    });
    all
}

/// The folder of a preset, and its own name.
pub fn parts(name: &str) -> (&str, &str) {
    name.rsplit_once('/').unwrap_or(("", name))
}

pub fn preset(folder: &Path, plugin: &Path, name: &str) -> Result<(String, PathBuf)> {
    let found = called(&presets(folder, plugin), name, |p| p.0.clone()).cloned();
    found.with_context(|| format!("{} has no preset called “{name}”", stem(plugin)))
}

/// One for Windows, that Linux opens through yabridge.
fn bridged(plugin: &Path) -> bool {
    cfg!(target_os = "linux") && plugin.join("Contents/x86_64-win").is_dir()
}

/// A plugin that is there, to be played or, with its `screen`, to be looked at.
pub fn load(plugin: &Path, rate: f64, bpm: f64, screen: bool) -> Result<(Vst3Host, Plugin)> {
    // yabridge breaks when something of the host is between the two parts of a plugin.
    let parts = match bridged(plugin) {
        true => ConnectionPolicy::Direct,
        false => ConnectionPolicy::Proxy,
    };
    let mut host = Vst3Host::builder()
        .sample_rate(rate)
        .block_size(BLOCK)
        .tempo(bpm)
        .probe_editor_on_load(screen)
        .connection_policy(parts)
        .build()?;
    let plugin = host.load_plugin(plugin)?;
    Ok((host, plugin))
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

/// A file for what a process like this one makes.
pub(crate) fn aside(what: &str) -> PathBuf {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let n = COUNT.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("auriscope-{what}-{}-{n}", std::process::id()))
}

/// The notes of a `.mid` file, played at this tempo and rate: two channels.
pub fn play(instrument: &Instrument, score: &Path, bpm: f64, rate: u32) -> Result<Vec<Vec<f32>>> {
    let to = aside("play");
    let request = serde_json::to_string(&Request {
        instrument: instrument.clone(),
        score: score.into(),
        to: to.clone(),
        bpm,
        rate,
    })?;
    let mut command = Command::new(own_program()?);
    let played = run(command.arg(ASKED).arg(request), PATIENCE).and_then(|()| {
        let bytes = std::fs::read(&to).context("it played nothing")?;
        let samples = bytes.as_chunks::<4>().0.iter();
        let samples: Vec<f32> = samples.map(|b| f32::from_le_bytes(*b)).collect();
        let (left, right) = samples.split_at(samples.len() / 2);
        Ok(vec![left.to_vec(), right.to_vec()])
    });
    std::fs::remove_file(&to).ok();
    played.with_context(|| instrument.to_string())
}

/// This program, to be started again. Its file may be a newer one by now.
pub fn own_program() -> Result<PathBuf> {
    match cfg!(target_os = "linux") {
        true => Ok("/proc/self/exe".into()),
        false => Ok(std::env::current_exe()?),
    }
}

/// What it says when it fails is its last line.
pub(crate) fn run(command: &mut Command, patience: Duration) -> Result<()> {
    let log = aside("log");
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
        if since.elapsed() > patience {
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
            let why = said.lines().rev().find_map(|l| l.strip_prefix(WHY));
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
        eprintln!("\n{WHY} {}", format!("{e:#}").replace('\n', " "));
    }
    std::process::exit(i32::from(done.is_err()));
}

fn perform(r: &Request) -> Result<()> {
    let score = Score::open(&r.score)?;
    let rate = f64::from(r.rate);
    let beat = 60.0 / r.bpm * rate;
    let (_host, mut plugin) = load(&r.instrument.plugin, rate, r.bpm, false)?;
    plugin.set_process_mode(ProcessMode::Offline)?;
    if let Some(state) = &r.instrument.state {
        plugin.load_vstpreset(state)?;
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
    let long = (score.long * beat).ceil() as usize + 1;
    let at = |beats: f64| (beats * beat).round() as usize;
    let spans = score.notes.iter();
    let spans = spans.map(|n| at(n.at).min(long)..at(n.at + n.long).min(long));
    let spans: Vec<_> = spans.collect();
    let since = Instant::now();
    let mut heard = None;
    let out = loop {
        let out = take(&mut plugin, &events, (long, beat, rate, r.bpm))?;
        let now = sounding(&out, &spans);
        // Many read their sounds after they are open, and are silent until then. No one
        // says when it is done. A note may also have no sound at all.
        let same = heard.replace(now) == Some(now) && now > 0;
        if now == spans.len() || same || since.elapsed() > READING {
            break out;
        }
        rest(&mut plugin, rate)?;
    };
    let fade = (FADE * rate) as usize;
    let mut bytes = Vec::with_capacity(long * 8);
    for ch in &out {
        for (i, s) in ch.iter().enumerate() {
            let s = s * ((long - i) as f32 / fade as f32).min(1.0);
            bytes.extend_from_slice(&if s.is_finite() { s } else { 0.0 }.to_le_bytes());
        }
    }
    std::fs::write(&r.to, bytes)?;
    Ok(())
}

/// How many of the notes are heard, by where each is.
fn sounding(out: &[Vec<f32>; 2], spans: &[Range<usize>]) -> usize {
    let heard = |ch: &Vec<f32>, span: &Range<usize>| {
        let part = ch.get(span.clone()).unwrap_or_default();
        part.iter().any(|s| s.abs() > SILENT)
    };
    let one = |span: &&Range<usize>| out.iter().any(|ch| heard(ch, span));
    spans.iter().filter(one).count()
}

/// Nothing is played for a while, as long as it takes.
fn rest(plugin: &mut Plugin, rate: f64) -> Result<()> {
    let since = Instant::now();
    let mut buffers = AudioBuffers::new(0, 2, BLOCK, rate);
    while since.elapsed() < REST {
        buffers.clear();
        plugin.process_audio(&mut buffers)?;
        std::thread::sleep(Duration::from_secs_f64(BLOCK as f64 / rate));
    }
    // Nothing of the last time is heard in the next.
    Ok(plugin.reset_processing()?)
}

/// All of the notes, played once from the start.
fn take(
    plugin: &mut Plugin,
    events: &[(usize, u8, MidiEvent)],
    (long, beat, rate, bpm): (usize, f64, f64, f64),
) -> Result<[Vec<f32>; 2]> {
    // Some answer later than they are asked: that much is left out at the start.
    let late = plugin.latency_samples() as usize;
    let mut out = [(); 2].map(|()| Vec::with_capacity(long + late + BLOCK));
    let mut buffers = AudioBuffers::new(0, 2, BLOCK, rate);
    let mut next = 0;
    for at in (0..long + late).step_by(BLOCK) {
        plugin.set_transport_state(
            TransportState::new()
                .with_playing(true)
                .with_project_time_samples(at as i64)
                .with_project_time_music(Some(at as f64 / beat))
                .with_tempo(Some(bpm)),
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
    for o in &mut out {
        o.drain(..late);
        o.truncate(long);
    }
    Ok(out)
}

/// A plugin that is heard as it is played, for its window.
pub struct Live(pub Arc<Mutex<Plugin>>, pub u32);

impl Source for Live {
    fn rate(&self) -> u32 {
        self.1
    }

    fn channels(&self) -> usize {
        2
    }

    fn frames(&self) -> u64 {
        // It has no end.
        u64::MAX / 4
    }

    fn read(&mut self, _: u64, out: &mut [Vec<f32>], n: usize) {
        out.iter_mut().for_each(|o| o[..n].fill(0.0));
        let Ok(mut plugin) = self.0.lock() else {
            return;
        };
        for at in (0..n).step_by(BLOCK) {
            let long = BLOCK.min(n - at);
            let mut buffers = AudioBuffers::new(0, 2, long, f64::from(self.1));
            if plugin.process_audio(&mut buffers).is_err() {
                return;
            }
            for (o, b) in out.iter_mut().zip(&buffers.outputs) {
                o[at..at + long].copy_from_slice(&b[..long]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_that_are_silent_are_noticed() {
        let mut out = [vec![0.0; 100], vec![0.0; 100]];
        let spans = [0..40, 40..80, 80..200];
        assert_eq!(sounding(&out, &spans), 0);
        out[1][50] = -0.2;
        out[0][10] = 0.00001;
        assert_eq!(sounding(&out, &spans), 1);
        assert_eq!(sounding(&out, &[0..100, 50..51]), 2);
    }

    #[test]
    fn a_folder_has_plugins_and_their_presets() {
        let dir = std::env::temp_dir().join(format!("auriscope-inst-{}", std::process::id()));
        for f in [
            "plugins/Synth.vst3/x",
            "plugins/Maker/Drums.vst3/Contents/inner.vst3",
            "presets/Synth/Bass/Warm.vstpreset",
            "presets/Synth/Bass/Warm, old.vstpreset",
            "presets/Synth/Init.vstpreset",
            "presets/Drums/Rock.vstpreset",
        ] {
            let f = dir.join(f);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, "").unwrap();
        }
        // And elsewhere: the same is not there twice.
        let more = dir.join("system");
        for f in ["Synth.vst3", "Other.vst3"] {
            std::fs::create_dir_all(more.join(f)).unwrap();
        }
        let files = files_in(&dir, vec![more, dir.join("nowhere")]);
        let names: Vec<_> = files.iter().map(|f| stem(f)).collect();
        assert_eq!(names, ["Drums", "Synth", "Other"]);
        assert!(files[1].starts_with(dir.join("plugins")));
        assert!(!bridged(&files[0]));
        std::fs::create_dir_all(files[0].join("Contents/x86_64-win")).unwrap();
        assert_eq!(bridged(&files[0]), cfg!(target_os = "linux"));
        let synth = find(&dir, "syn").unwrap().plugin;
        assert!(find(&dir, "piano").is_err() && find(&dir, "/nowhere.vst3").is_err());
        let names: Vec<_> = presets(&dir, &synth).into_iter().map(|p| p.0).collect();
        assert_eq!(names, ["Init", "Bass/Warm", "Bass/Warm, old"]);
        assert_eq!(preset(&dir, &synth, "warm").unwrap().0, "Bass/Warm");
        assert!(preset(&dir, &synth, "rock").is_err());
        std::fs::remove_dir_all(&dir).ok();
    }
}
