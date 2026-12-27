//! What the Player knows: the file, where it is being heard, what is in view.
//! It takes [`Command`]s and draws nothing.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::Context as _;
use auriscope::analysis::colormap::ColorMap;
use auriscope::analysis::db_to_amp;
use auriscope::analysis::pyramid::WaveformPyramid;
use auriscope::analysis::spectrum::LiveSpectrum;
use auriscope::analysis::stats::{FileStats, compute_stats};
use auriscope::analysis::stft::{DetailTile, Spectrogram, StftParams, ViewParams, render_view};
use auriscope::audio::{DecodedAudio, Engine, decode_file, decoder::write_wav_i16, encode};
use auriscope::effects::{Band, BandKind, Effect, Preset, TABLE};
use gpui_kit::{App, AppContext as _, Context, RenderImage};

use crate::control::{Command, Panel, Part, State};
use crate::text;

/// How long the view holds still before the visible part is worked out finely.
const SETTLE: Duration = Duration::from_millis(80);
/// The closest zoom: this many samples across the view.
const CLOSEST: f64 = 32.0;
/// How long the knobs have to be still before the sound is made again.
const KNOBS: Duration = Duration::from_millis(250);
const SPECTRUM_SIZE: usize = 4096;
/// Quieter than this the meter is empty.
pub const METER_DB: f32 = -60.0;
pub const MIN_HZ: f32 = 20.0;

/// Visible frames.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub start: f64,
    pub end: f64,
}

impl View {
    pub fn len(&self) -> f64 {
        self.end - self.start
    }

    /// Of this length or what fits, inside the file.
    pub fn placed(start: f64, len: f64, total: f64) -> Self {
        let len = len.clamp(CLOSEST.min(total), total);
        let start = start.clamp(0.0, total - len);
        Self {
            start,
            end: start + len,
        }
    }

    /// Closer or further, with the point at `at` (0 to 1) staying where it is.
    pub fn zoomed(self, by: f64, at: f64, total: f64) -> Self {
        let len = (self.len() * by).clamp(CLOSEST.min(total), total);
        let fixed = self.start + self.len() * at;
        Self::placed(fixed - len * at, len, total)
    }

    pub fn moved(self, by: f64, total: f64) -> Self {
        Self::placed(self.start + by, self.len(), total)
    }
}

/// Everything a picture of the spectrogram depends on.
#[derive(Clone, PartialEq)]
struct PictureKey {
    view: View,
    size: (usize, usize),
    look: Look,
    /// Which whole-file pass, and which fine one, it was made from.
    pass: u64,
    detail: u64,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Look {
    pub palette: ColorMap,
    pub log: bool,
    pub db: (f32, f32),
}

pub struct Picture {
    key: PictureKey,
    pub image: Arc<RenderImage>,
}

impl Picture {
    pub fn view(&self) -> View {
        self.key.view
    }
}

#[derive(Default)]
pub struct Channel {
    pub spec: Option<Arc<Spectrogram>>,
    detail: Option<Arc<DetailTile>>,
    /// Counts the fine passes, so a picture knows it is out of date.
    detail_no: u64,
    pub picture: Option<Picture>,
    drawing: bool,
}

enum Msg {
    Stage(&'static str),
    Decoded(Arc<DecodedAudio>),
    /// The same file with other effects on.
    Swapped(Arc<DecodedAudio>),
    Said(String),
    Pyramid(WaveformPyramid),
    Spec(usize, Spectrogram),
    Stats(FileStats),
    Failed(String),
    Done,
}

pub struct Player {
    pub part: Part,
    pub panel: Panel,
    pub audio: Option<Arc<DecodedAudio>>,
    pub engine: Option<Engine>,
    pub pyramid: Option<WaveformPyramid>,
    pub channels: Vec<Channel>,
    pub stats: Option<FileStats>,
    pub live: Option<LiveSpectrum>,
    pub meter: [f32; 2],
    pub view: View,
    pub selection: Option<(f64, f64)>,
    pub looping: bool,
    pub gain_db: f32,
    pub stft: StftParams,
    pub look: Look,
    pub spectrum: bool,
    pub busy: Option<&'static str>,
    pub error: Option<String>,
    pub said: Option<String>,
    /// The one channel that is heard, from 0.
    pub channel: Option<usize>,
    /// The file as it is on disk; `audio` has the effects on.
    original: Option<Arc<DecodedAudio>>,
    pub preset: Preset,
    pub effects_on: bool,
    /// Counts the changes to the effects.
    touched: u64,
    /// The effects are being worked out: nothing else may take their place.
    wearing: bool,
    /// Frame playback started from: stopping at the end goes back there.
    started: u64,
    cancel: Arc<AtomicBool>,
    /// Which whole-file pass is wanted; answers of older ones are dropped.
    pass: u64,
    detail_cancel: Arc<AtomicBool>,
    detail_for: Option<(View, StftParams, usize)>,
    ticked: Instant,
}

impl Player {
    pub fn new() -> Self {
        Self {
            part: Part::Player,
            panel: Panel::Overview,
            audio: None,
            engine: None,
            pyramid: None,
            channels: Vec::new(),
            stats: None,
            live: None,
            meter: [0.0; 2],
            view: View {
                start: 0.0,
                end: 1.0,
            },
            selection: None,
            looping: false,
            gain_db: 0.0,
            stft: StftParams::default(),
            look: Look {
                palette: ColorMap::Inferno,
                log: true,
                db: (-95.0, -5.0),
            },
            spectrum: true,
            busy: None,
            error: None,
            said: None,
            channel: None,
            original: None,
            preset: Preset::default(),
            effects_on: false,
            touched: 0,
            wearing: false,
            started: 0,
            cancel: Default::default(),
            pass: 0,
            detail_cancel: Default::default(),
            detail_for: None,
            ticked: Instant::now(),
        }
    }

    pub fn total(&self) -> f64 {
        self.audio
            .as_ref()
            .map_or(1.0, |a| a.frames().max(1) as f64)
    }

    pub fn rate(&self) -> f64 {
        self.audio
            .as_ref()
            .map_or(48_000.0, |a| a.sample_rate().max(1) as f64)
    }

    pub fn playing(&self) -> bool {
        self.engine.as_ref().is_some_and(Engine::is_playing)
    }

    pub fn head(&self) -> f64 {
        self.engine.as_ref().map_or(0.0, |e| e.playhead() as f64)
    }

    // ---- commands --------------------------------------------------------

    pub fn run(&mut self, command: Command, cx: &mut Context<Self>) -> Result<(), String> {
        use Command::*;
        // Of a file, and there is none.
        let needs_file = !matches!(
            command,
            Open { .. }
                | State
                | Show { .. }
                | Command::Panel { .. }
                | Gain { .. }
                | Palette { .. }
                | Window { .. }
                | LogScale { .. }
                | Sharp { .. }
                | Spectrum { .. }
        );
        if needs_file && self.audio.is_none() {
            return Err("no file is open".into());
        }
        let (rate, total) = (self.rate(), self.total());
        match command {
            Open { path } => self.open(path, cx),
            Play => self.play()?,
            Pause => self.pause(),
            Toggle if self.playing() => self.pause(),
            Toggle => self.play()?,
            Seek { at } => self.seek(at * rate),
            Nudge { by } => self.seek(self.head() + by * rate),
            Select { from, to } => self.select(from * rate, to * rate),
            Unselect => {
                self.selection = None;
                self.set_loop();
            }
            Loop { on } => {
                self.looping = on;
                self.set_loop();
            }
            View { from, to } => {
                if to <= from {
                    return Err("the end is before the start".into());
                }
                self.view = self::View::placed(from * rate, (to - from) * rate, total);
            }
            Zoom { by } => {
                if by <= 0.0 {
                    return Err("zoom: more than 0".into());
                }
                let head = (self.head() - self.view.start) / self.view.len();
                let at = if (0.0..=1.0).contains(&head) {
                    head
                } else {
                    0.5
                };
                self.view = self.view.zoomed(by, at, total);
            }
            Fit => {
                self.view = self::View {
                    start: 0.0,
                    end: total,
                }
            }
            Gain { db } => {
                self.gain_db = db.clamp(-60.0, 12.0);
                self.set_gain();
            }
            Palette { name } => {
                self.look.palette = ColorMap::ALL
                    .into_iter()
                    .find(|m| m.name().eq_ignore_ascii_case(&name))
                    .ok_or_else(|| {
                        let names: Vec<_> = ColorMap::ALL.iter().map(|m| m.name()).collect();
                        format!("{name}: one of {}", names.join(", "))
                    })?;
            }
            Window { size } => {
                if !StftParams::SIZES.contains(&size) {
                    return Err(format!("{size}: one of {:?}", StftParams::SIZES));
                }
                self.stft.window_size = size;
                self.analyse_again(cx);
            }
            Sharp { on } => {
                self.stft.reassign = on;
                self.analyse_again(cx);
            }
            LogScale { on } => self.look.log = on,
            Spectrum { on } => self.spectrum = on,
            Channel { number } => {
                let of = self.channels.len();
                self.channel = match number {
                    None => None,
                    Some(n) if (1..=of).contains(&n) => Some(n - 1),
                    Some(_) => return Err(format!("there are {of} channels")),
                };
                self.set_channel();
            }
            Command::Preset { name } => {
                self.preset = match name.as_str() {
                    "" => self::Preset::default(),
                    _ => self::Preset::find(&name, Path::new("")).map_err(|e| format!("{e:#}"))?,
                };
                self.effects_on = !self.preset.effects.is_empty();
                self.touch(cx);
            }
            EffectsOn { on } => {
                self.effects_on = on;
                self.touch(cx);
            }
            AddEffect { kind } => {
                let found = TABLE.iter().find(|k| k.key == kind).ok_or_else(|| {
                    let all: Vec<_> = TABLE.iter().map(|k| k.key).collect();
                    format!("{kind}: one of {}", all.join(", "))
                })?;
                let mut new = self::Effect::new(found);
                if found.key == "eq" {
                    new.bands = starting_bands();
                }
                // The first of an empty chain is meant to be heard.
                self.effects_on |= self.preset.effects.is_empty();
                self.preset.effects.push(new);
                self.touch(cx);
            }
            RemoveEffect { number } => {
                self.effect(number)?;
                self.preset.effects.remove(number - 1);
                self.touch(cx);
            }
            SwitchEffect { number, on } => {
                self.effect(number)?.on = on;
                self.touch(cx);
            }
            Command::Knob { number, key, value } => {
                let effect = self.effect(number)?;
                let found = knobs(effect).into_iter().find(|k| k.key == key);
                let knob = found.ok_or_else(|| {
                    let all: Vec<_> = knobs(effect).into_iter().map(|k| k.key).collect();
                    format!("{key}: one of {}", all.join(", "))
                })?;
                turn(effect, &key, value.clamp(knob.min, knob.max));
                self.touch(cx);
            }
            SavePreset { path } => {
                let mut own = self.preset.clone();
                own.name = path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into();
                own.save(&path.with_extension("toml"))
                    .map_err(|e| format!("{e:#}"))?;
                self.said = Some(format!("{}: {}", text::SAVED, own.name));
            }
            SaveSound { path } => self.save_sound(path, cx)?,
            Command::Picture { path } => self.picture(path, cx)?,
            Show { part } => self.part = part,
            Command::Panel { show } => self.panel = show,
            State => return Ok(()),
            _ => return Err(text::ONLY_STUDIO.into()),
        }
        cx.notify();
        Ok(())
    }

    // ---- effects -----------------------------------------------------------

    fn effect(&mut self, number: usize) -> Result<&mut Effect, String> {
        let of = self.preset.effects.len();
        let i = number.checked_sub(1).filter(|i| *i < of);
        i.map(|i| &mut self.preset.effects[i])
            .ok_or_else(|| format!("there are {of} effects"))
    }

    /// Puts them on a moment after the last change: a knob that is being
    /// turned changes all the time.
    fn touch(&mut self, cx: &mut Context<Self>) {
        self.said = None;
        self.touched += 1;
        let touched = self.touched;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(KNOBS).await;
            this.update(cx, |p, cx| {
                if p.touched == touched {
                    p.wear(cx);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn wear(&mut self, cx: &mut Context<Self>) {
        let Some(original) = self.original.clone() else {
            return;
        };
        self.cancel.store(true, Ordering::Relaxed);
        self.detail_cancel.store(true, Ordering::Relaxed);
        self.detail_for = None;
        self.wearing = true;
        let preset = self.effects_on.then(|| self.preset.clone());
        let params = self.stft;
        self.work("Effects", cx, move |tx, stop| {
            let audio = match preset {
                Some(p) if !p.effects.is_empty() => match processed(&original, &p) {
                    Ok(a) => a,
                    Err(e) => return tx(Msg::Failed(format!("{e:#}"))),
                },
                _ => original,
            };
            if stop() {
                return;
            }
            tx(Msg::Swapped(audio.clone()));
            analyse(&audio, params, tx, stop);
        });
    }

    fn save_sound(&mut self, path: PathBuf, cx: &mut Context<Self>) -> Result<(), String> {
        let original = self.original.clone().ok_or("no file is open")?;
        let same = |a: &Path, b: &Path| a.canonicalize().ok() == b.canonicalize().ok();
        if path.exists() && same(&path, &original.info.path) {
            return Err("that is the original: choose another name".into());
        }
        let preset = self.effects_on.then(|| self.preset.clone());
        self.beside(cx, move || {
            let a = match preset {
                Some(p) => processed(&original, &p)?,
                None => original,
            };
            encode::write(&path, a.sample_rate(), &a.channels)?;
            Ok(format!("{}: {}", text::SAVED, path.display()))
        });
        Ok(())
    }

    /// The command line's picture of what is in view: with its axes, and as
    /// good on paper as on the screen.
    fn picture(&mut self, path: PathBuf, cx: &mut Context<Self>) -> Result<(), String> {
        let audio = self.audio.clone().ok_or("no file is open")?;
        let rate = self.rate();
        let mut cli = std::env::current_exe().map_err(|e| e.to_string())?;
        cli.set_file_name(format!("auriscope-cli{}", std::env::consts::EXE_SUFFIX));
        let (from, to) = (self.view.start / rate, self.view.end / rate);
        let (effects, palette) = (self.effects_on, self.look.palette.name());
        let (window, log) = (self.stft.window_size, self.look.log);
        self.beside(cx, move || {
            // With effects on, the sound is in no file yet.
            let mut heard = audio.info.path.clone();
            let copy = std::env::temp_dir().join(format!("auriscope-{}.wav", std::process::id()));
            if effects {
                write_wav_i16(&copy, audio.sample_rate(), &audio.channels)?;
                heard = copy.clone();
            }
            let mut command = std::process::Command::new(&cli);
            command.arg("render").arg(&heard).arg("--quiet");
            command.args(["--start", &from.to_string(), "--end", &to.to_string()]);
            command.args(["--colormap", palette, "--window", &window.to_string()]);
            command.args(log.then_some("--log"));
            command.arg("-o").arg(&path);
            #[cfg(windows)]
            std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
            let out = command.output();
            std::fs::remove_file(&copy).ok();
            let out = out.with_context(|| format!("run {}", cli.display()))?;
            if !out.status.success() {
                anyhow::bail!("{}", String::from_utf8_lossy(&out.stderr).trim());
            }
            Ok(format!("{}: {}", text::SAVED, path.display()))
        });
        Ok(())
    }

    /// Something slow that changes nothing here but the message at the end.
    fn beside(
        &mut self,
        cx: &mut Context<Self>,
        job: impl FnOnce() -> anyhow::Result<String> + Send + 'static,
    ) {
        self.said = None;
        let work = cx.background_spawn(async move { job() });
        cx.spawn(async move |this, cx| {
            let done = work.await;
            this.update(cx, |p, cx| {
                p.take(match done {
                    Ok(s) => Msg::Said(s),
                    Err(e) => Msg::Failed(format!("{e:#}")),
                });
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn state(&self) -> State {
        let rate = self.rate();
        let finite = |v: f32| v.is_finite().then_some(v);
        State {
            part: self.part,
            panel: self.panel,
            file: self.audio.as_ref().map(|a| a.info.path.clone()),
            duration: self.audio.as_ref().map_or(0.0, |a| a.info.duration_secs()),
            sample_rate: self.audio.as_ref().map_or(0, |a| a.sample_rate()),
            channels: self.channels.len(),
            playing: self.playing(),
            at: self.head() / rate,
            selection: self.selection.map(|(a, b)| (a / rate, b / rate)),
            looping: self.looping,
            view: match self.audio {
                Some(_) => (self.view.start / rate, self.view.end / rate),
                None => (0.0, 0.0),
            },
            gain_db: self.gain_db,
            palette: self.look.palette.name(),
            window: self.stft.window_size,
            log_scale: self.look.log,
            sharp: self.stft.reassign,
            spectrum: self.spectrum,
            busy: self.busy.map(Into::into),
            integrated_lufs: self.stats.as_ref().and_then(|s| finite(s.integrated_lufs)),
            true_peak_dbtp: self.stats.as_ref().and_then(|s| finite(true_peak(s))),
            underruns: self
                .engine
                .as_ref()
                .map_or(0, |e| e.shared.underruns.load(Ordering::Relaxed)),
            channel: self.channel.map(|c| c + 1),
            preset: self.preset.name.clone(),
            effects_on: self.effects_on,
            error: self.error.clone(),
            studio: None,
        }
    }

    fn play(&mut self) -> Result<(), String> {
        let (total, head) = (self.total(), self.head());
        let Some(engine) = &self.engine else {
            return Err("there is no sound output".into());
        };
        let from = match self.selection {
            Some((a, b)) if head < a || head >= b - 1.0 => a,
            None if head >= total - 1.0 => 0.0,
            _ => head,
        };
        if from != head {
            engine.seek(from as u64);
        }
        self.started = from as u64;
        engine.play();
        Ok(())
    }

    fn pause(&mut self) {
        if let Some(e) = &self.engine {
            e.pause();
        }
    }

    pub fn seek(&mut self, frame: f64) {
        let frame = frame.clamp(0.0, self.total()) as u64;
        self.started = frame;
        if let Some(e) = &self.engine {
            e.seek(frame);
        }
    }

    pub fn select(&mut self, a: f64, b: f64) {
        let total = self.total();
        let (a, b) = (a.min(b).clamp(0.0, total), a.max(b).clamp(0.0, total));
        self.selection = (b - a >= 1.0).then_some((a, b));
        self.set_loop();
    }

    fn set_loop(&self) {
        let region = self.looping.then(|| {
            let (a, b) = self.selection.unwrap_or((0.0, self.total()));
            (a as u64, b as u64)
        });
        if let Some(e) = &self.engine {
            e.shared.set_loop(region);
        }
    }

    fn set_channel(&self) {
        if let Some(e) = &self.engine {
            e.shared.set_mono_source(self.channel);
        }
    }

    fn set_gain(&self) {
        if let Some(e) = &self.engine {
            let gain = match self.gain_db {
                db if db <= -60.0 => 0.0,
                db => db_to_amp(db),
            };
            e.shared.set_gain(gain);
        }
    }

    // ---- loading ---------------------------------------------------------

    fn open(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.cancel.store(true, Ordering::Relaxed);
        self.detail_cancel.store(true, Ordering::Relaxed);
        self.forget_pictures(cx);
        let kept = (
            self.panel,
            self.gain_db,
            self.stft,
            self.look,
            self.spectrum,
        );
        let pass = self.pass;
        *self = Self::new();
        (
            self.panel,
            self.gain_db,
            self.stft,
            self.look,
            self.spectrum,
        ) = kept;
        self.pass = pass;
        let params = self.stft;
        self.work("Decoding", cx, move |tx, stop| {
            let audio = match decode_file(&path, &|_| {}) {
                Ok(a) if a.frames() > 0 => a,
                Ok(_) => return tx(Msg::Failed(format!("{}: no sound in it", path.display()))),
                Err(e) => return tx(Msg::Failed(format!("{}: {e:#}", path.display()))),
            };
            tx(Msg::Decoded(audio.clone()));
            analyse(&audio, params, tx, stop);
        });
    }

    /// The same sound, with other settings.
    fn analyse_again(&mut self, cx: &mut Context<Self>) {
        if self.wearing {
            return self.wear(cx);
        }
        let Some(audio) = self.audio.clone() else {
            return;
        };
        self.cancel.store(true, Ordering::Relaxed);
        self.detail_cancel.store(true, Ordering::Relaxed);
        self.detail_for = None;
        let params = self.stft;
        let (measured, drawn) = (self.stats.is_some(), self.pyramid.is_some());
        self.work("Spectrogram", cx, move |tx, stop| {
            // Whatever the pass this one replaces had not got to yet.
            if !drawn {
                tx(Msg::Pyramid(WaveformPyramid::build(&audio.channels)));
            }
            spectrograms(&audio, params, tx, stop);
            if !measured && !stop() {
                let planes: Vec<&[f32]> = audio.channels.iter().map(Vec::as_slice).collect();
                if let Ok(s) = compute_stats(&planes, audio.sample_rate()) {
                    tx(Msg::Stats(s));
                }
            }
        });
    }

    fn work(
        &mut self,
        stage: &'static str,
        cx: &mut Context<Self>,
        job: impl FnOnce(&dyn Fn(Msg), &(dyn Fn() -> bool + Sync)) + Send + 'static,
    ) {
        self.cancel = Default::default();
        self.pass += 1;
        self.busy = Some(stage);
        let (cancel, pass) = (self.cancel.clone(), self.pass);
        let (tx, rx) = async_channel::unbounded();
        std::thread::Builder::new()
            .name("auriscope-analysis".into())
            .spawn(move || {
                job(
                    &|msg| {
                        tx.send_blocking(msg).ok();
                    },
                    &|| cancel.load(Ordering::Relaxed),
                );
                tx.send_blocking(Msg::Done).ok();
            })
            .ok();
        cx.spawn(async move |this, cx| {
            while let Ok(msg) = rx.recv().await {
                let wanted = this.update(cx, |p, cx| {
                    let wanted = p.pass == pass;
                    if wanted {
                        p.take(msg);
                        cx.notify();
                    }
                    wanted
                });
                if !matches!(wanted, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    fn take(&mut self, msg: Msg) {
        match msg {
            Msg::Stage(s) => self.busy = Some(s),
            Msg::Decoded(audio) => {
                self.view = View {
                    start: 0.0,
                    end: audio.frames() as f64,
                };
                self.channels = audio.channels.iter().map(|_| Channel::default()).collect();
                match Engine::new(audio.clone()) {
                    Ok(e) => {
                        self.live = Some(LiveSpectrum::new(SPECTRUM_SIZE, e.device_rate));
                        self.engine = Some(e);
                        self.set_gain();
                    }
                    Err(e) => self.error = Some(format!("Sound output: {e:#}")),
                }
                self.original = Some(audio.clone());
                self.audio = Some(audio);
            }
            Msg::Swapped(audio) => {
                self.wearing = false;
                self.error = None;
                let (head, playing) = (self.head(), self.playing());
                // The effects may have changed how long it is.
                let k = audio.frames() as f64 / self.total();
                if (k - 1.0).abs() > 1e-9 {
                    let total = audio.frames().max(1) as f64;
                    self.view = View::placed(self.view.start * k, self.view.len() * k, total);
                    self.selection = self.selection.map(|(a, b)| (a * k, b * k));
                }
                self.pyramid = None;
                self.stats = None;
                self.audio = Some(audio.clone());
                match Engine::new(audio) {
                    Ok(e) => {
                        e.seek((head * k) as u64);
                        self.engine = Some(e);
                        self.set_gain();
                        self.set_channel();
                        self.set_loop();
                        if let Some(e) = self.engine.as_ref().filter(|_| playing) {
                            e.play();
                        }
                    }
                    Err(e) => self.error = Some(format!("Sound output: {e:#}")),
                }
            }
            Msg::Said(s) => {
                self.error = None;
                self.said = Some(s);
            }
            Msg::Pyramid(p) => self.pyramid = Some(p),
            Msg::Spec(i, spec) => {
                if let Some(c) = self.channels.get_mut(i) {
                    c.spec = Some(Arc::new(spec));
                    c.detail = None;
                    c.detail_no += 1;
                }
            }
            Msg::Stats(s) => self.stats = Some(s),
            Msg::Failed(e) => self.error = Some(e),
            Msg::Done => {
                self.busy = None;
                self.wearing = false;
            }
        }
    }

    // ---- pictures of the spectrogram --------------------------------------

    /// Called while drawing: this much room is there for channel `ch`. Starts
    /// what is missing; the last picture stays up meanwhile.
    pub fn want_picture(&mut self, ch: usize, size: (usize, usize), cx: &mut Context<Self>) {
        self.want_detail(size.0, cx);
        let (view, look, pass) = (self.view, self.look, self.pass);
        let Some(c) = self.channels.get_mut(ch) else {
            return;
        };
        let Some(spec) = c.spec.clone() else {
            return;
        };
        let key = PictureKey {
            view,
            size,
            look,
            pass,
            detail: c.detail_no,
        };
        if c.drawing || c.picture.as_ref().is_some_and(|p| p.key == key) {
            return;
        }
        c.drawing = true;
        let detail = c.detail.clone();
        let params = ViewParams {
            start_frame: view.start,
            end_frame: view.end,
            min_hz: if look.log { MIN_HZ } else { 0.0 },
            max_hz: spec.nyquist(),
            log_frequency: look.log,
            db_min: look.db.0,
            db_max: look.db.1,
        };
        let draw = cx.background_executor().spawn(async move {
            let lut = look.palette.lut(1.0);
            let img = render_view(&spec, detail.as_deref(), &params, size.0, size.1, &lut);
            let mut bytes = Vec::with_capacity(img.pixels.len() * 4);
            for p in &img.pixels {
                bytes.extend_from_slice(&[p.b(), p.g(), p.r(), 255]);
            }
            let buffer = image::RgbaImage::from_raw(size.0 as u32, size.1 as u32, bytes)?;
            Some(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
        });
        cx.spawn(async move |this, cx| {
            let image = draw.await;
            this.update(cx, |p, cx| {
                // Another file since.
                let Some(c) = p.channels.get_mut(ch).filter(|c| c.drawing) else {
                    if let Some(i) = image {
                        cx.drop_image(i, None);
                    }
                    return;
                };
                c.drawing = false;
                if let Some(image) = image
                    && let Some(old) = c.picture.replace(Picture { key, image })
                {
                    cx.drop_image(old.image, None);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Zoomed in past what the whole-file pass can show: work out what is in
    /// view again, finely, once it holds still.
    fn want_detail(&mut self, width: usize, cx: &mut Context<Self>) {
        let Some(audio) = self.audio.clone() else {
            return;
        };
        let per_px = self.view.len() / width.max(1) as f64;
        if per_px >= self.stft.hop() as f64 {
            return;
        }
        let wanted = (self.view, self.stft, width);
        if self.detail_for == Some(wanted) {
            return;
        }
        self.detail_for = Some(wanted);
        self.detail_cancel.store(true, Ordering::Relaxed);
        self.detail_cancel = Default::default();
        let (cancel, pass, params) = (self.detail_cancel.clone(), self.pass, self.stft);
        // A little more than the view, so that small moves stay covered.
        let pad = self.view.len() * 0.2;
        let start = (self.view.start - pad).max(0.0);
        let end = (self.view.end + pad).min(self.total());
        let columns = ((end - start) / per_px).ceil() as usize;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLE).await;
            for ch in 0..audio.channels.len() {
                let (audio, stop) = (audio.clone(), cancel.clone());
                let tile = cx
                    .background_executor()
                    .spawn(async move {
                        let stop = || stop.load(Ordering::Relaxed);
                        let rate = audio.sample_rate();
                        let samples = &audio.channels[ch];
                        DetailTile::compute(samples, rate, params, start, end, columns, &stop)
                    })
                    .await;
                let Some(tile) = tile else { return };
                let going = this.update(cx, |p, cx| {
                    if p.pass != pass || cancel.load(Ordering::Relaxed) {
                        return false;
                    }
                    if let Some(c) = p.channels.get_mut(ch) {
                        c.detail = Some(Arc::new(tile));
                        c.detail_no += 1;
                        cx.notify();
                    }
                    true
                });
                if !matches!(going, Ok(true)) {
                    return;
                }
            }
        })
        .detach();
    }

    fn forget_pictures(&mut self, cx: &mut App) {
        for c in &mut self.channels {
            if let Some(p) = c.picture.take() {
                cx.drop_image(p.image, None);
            }
        }
    }

    // ---- every frame -------------------------------------------------------

    /// Moves the meters on. True while there is something still moving.
    pub fn tick(&mut self) -> bool {
        let dt = self.ticked.elapsed().as_secs_f32().min(0.1);
        self.ticked = Instant::now();
        let Some(engine) = &mut self.engine else {
            return false;
        };
        let (l, r) = engine.shared.take_out_peak();
        // 24 dB a second down, at once up.
        let fall = 10f32.powf(-24.0 * dt / 20.0);
        for (m, now) in self.meter.iter_mut().zip([l, r]) {
            *m = (*m * fall).max(now);
        }
        if let Some(live) = &mut self.live {
            engine.drain_tap(|s| live.push(s));
            live.update(dt);
        }
        let playing = engine.is_playing();
        // The view follows the playhead over its edge, a page at a time.
        let head = engine.playhead() as f64;
        if playing
            && self.selection.is_none()
            && head > self.view.end
            && self.view.end < self.total()
        {
            self.view = View::placed(head, self.view.len(), self.total());
        }
        playing || self.meter.iter().any(|m| *m > db_to_amp(METER_DB))
    }
}

pub fn true_peak(s: &FileStats) -> f32 {
    s.channels
        .iter()
        .map(|c| c.true_peak_dbtp)
        .fold(f32::NEG_INFINITY, f32::max)
}

fn processed(original: &DecodedAudio, preset: &Preset) -> anyhow::Result<Arc<DecodedAudio>> {
    let channels = preset.apply(&original.channels, original.sample_rate())?;
    let mut info = original.info.clone();
    info.frames = channels[0].len();
    Ok(Arc::new(DecodedAudio { info, channels }))
}

/// A new equaliser: one band for each thing one usually wants from it, all
/// flat but the rumble.
fn starting_bands() -> Vec<Band> {
    let band = |kind, hz| Band {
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
            r if r > 500.0 => 0,
            r if r > 20.0 => 1,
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
        add("hz", name, (20.0, 20_000.0), b.hz, "Hz");
        if !matches!(b.kind, BandKind::LowCut | BandKind::HighCut) {
            add("db", "up or down".into(), (-18.0, 18.0), b.db, "dB");
        }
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
            *(if key == "hz" { &mut b.hz } else { &mut b.db }) = value;
        }
    } else if let Some(i) = effect.kind.params.iter().position(|p| p.key == key) {
        effect.values[i] = value;
    }
}

/// Everything the views and the panel want to know of a sound.
fn analyse(
    audio: &DecodedAudio,
    params: StftParams,
    tx: &dyn Fn(Msg),
    stop: &(dyn Fn() -> bool + Sync),
) {
    tx(Msg::Pyramid(WaveformPyramid::build(&audio.channels)));
    tx(Msg::Stage("Spectrogram"));
    spectrograms(audio, params, tx, stop);
    if stop() {
        return;
    }
    tx(Msg::Stage("Loudness"));
    let planes: Vec<&[f32]> = audio.channels.iter().map(Vec::as_slice).collect();
    match compute_stats(&planes, audio.sample_rate()) {
        Ok(s) => tx(Msg::Stats(s)),
        Err(e) => log::warn!("loudness: {e}"),
    }
}

fn spectrograms(
    audio: &DecodedAudio,
    params: StftParams,
    tx: &dyn Fn(Msg),
    stop: &(dyn Fn() -> bool + Sync),
) {
    for (i, samples) in audio.channels.iter().enumerate() {
        match Spectrogram::compute(samples, audio.sample_rate(), params, &|_| {}, stop) {
            Some(s) => tx(Msg::Spec(i, s)),
            None => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_view_stays_in_the_file() {
        let all = View {
            start: 0.0,
            end: 1000.0,
        };
        assert_eq!(all.zoomed(2.0, 0.5, 1000.0), all);
        let near = all.zoomed(0.1, 0.0, 1000.0);
        assert_eq!((near.start, near.end), (0.0, 100.0));
        assert_eq!(near.moved(-50.0, 1000.0), near);
        assert_eq!(near.moved(5000.0, 1000.0).end, 1000.0);
        assert_eq!(all.zoomed(1e-9, 0.5, 1000.0).len(), CLOSEST);
        // Shorter than the closest zoom.
        assert_eq!(all.zoomed(0.1, 0.5, 10.0).len(), 10.0);
    }

    #[test]
    fn zoom_holds_the_point_under_the_pointer() {
        let v = View {
            start: 200.0,
            end: 600.0,
        };
        let z = v.zoomed(0.5, 0.25, 1000.0);
        assert_eq!(z.start + z.len() * 0.25, 300.0);
    }
}
