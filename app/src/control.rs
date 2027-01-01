//! What can be asked of the window, and what it answers.
//!
//! Buttons, keys and programs outside all send the same [`Command`]s, so
//! whatever a person can do here an agent can do too. From outside they come
//! by a door only this user can open: `auriscope ctl seek 1.5`.

use std::path::PathBuf;

use anyhow::{Context as _, Result, bail};
use auriscope::effects::BandKind;
use auriscope::export::Made;
use auriscope::project::{ClipReport, MarkerReport, Rack, Track};
use auriscope::tempo::{self, Tempo};
use serde::{Deserialize, Serialize};

use crate::flow::Flow;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    Player,
    Studio,
}

/// Of the settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Page {
    Audio,
    Playback,
    NewProjects,
    Keys,
    Version,
    /// Of the project that is open.
    Project,
}

/// What the panel at the side shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Panel {
    Overview,
    Levels,
    File,
    Effects,
    View,
}

/// What the pointer does on the track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tool {
    Move,
    Select,
    Split,
}

pub type Rgb = [u8; 3];

/// How much of its window each spectrum shares with the next: per cent, and
/// the fraction it stands for.
pub const OVERLAPS: [(usize, (u8, u8)); 4] =
    [(0, (0, 1)), (50, (1, 2)), (75, (3, 4)), (87, (7, 8))];

/// `6eaafa`, with or without a `#`.
pub fn rgb(s: &str) -> Option<Rgb> {
    let s = s.strip_prefix('#').unwrap_or(s);
    if s.len() != 6 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let part = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).ok();
    Some([part(0)?, part(2)?, part(4)?])
}

pub fn hex([r, g, b]: Rgb) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// `low_shelf`
pub fn band_key(kind: BandKind) -> String {
    kind.label().to_lowercase().replace(' ', "_")
}

/// Times are in seconds, from the start of the file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Command {
    Open {
        path: PathBuf,
    },
    Play,
    Pause,
    Toggle,
    Seek {
        at: f64,
    },
    Nudge {
        by: f64,
    },
    Select {
        from: f64,
        to: f64,
    },
    Unselect,
    /// On: around what was chosen, else where it was.
    Loop {
        on: bool,
    },
    LoopRange {
        from: f64,
        to: f64,
    },
    View {
        from: f64,
        to: f64,
    },
    /// More than 1 shows more time, less than 1 comes closer.
    Zoom {
        by: f64,
    },
    Fit,
    Gain {
        db: f32,
    },
    Palette {
        name: String,
    },
    Window {
        size: usize,
    },
    LogScale {
        on: bool,
    },
    Sharp {
        on: bool,
    },
    /// Per cent of the window: one of [`OVERLAPS`].
    Overlap {
        percent: usize,
    },
    WindowFunction {
        name: String,
    },
    /// Over 1 leaves only what is loud, under 1 brings out what is quiet.
    Contrast {
        by: f32,
    },
    /// The levels, in dB, the palette begins and ends at.
    Range {
        from: f32,
        to: f32,
    },
    /// A palette of one's own.
    Colours {
        quiet: Rgb,
        medium: Rgb,
        loud: Rgb,
    },
    WaveColour {
        colour: Rgb,
    },
    /// The waveform over the spectrogram, in one view.
    Merged {
        on: bool,
    },
    /// Of the two, one over the other: 0.05 to 1.
    Opacity {
        wave: f32,
        spectrogram: f32,
    },
    Spectrum {
        on: bool,
    },
    Show {
        part: Part,
    },
    Panel {
        show: Panel,
    },
    /// Hears one channel alone, from 1; none for all.
    Channel {
        number: Option<usize>,
    },
    /// An FX chain preset in place of the effects: its name, or a file. Empty:
    /// none.
    Preset {
        name: String,
    },
    EffectsOn {
        on: bool,
    },
    AddEffect {
        kind: String,
    },
    /// Counted from 1, as they are heard.
    RemoveEffect {
        number: usize,
    },
    /// To another place of the list.
    MoveEffect {
        number: usize,
        to: usize,
    },
    SwitchEffect {
        number: usize,
        on: bool,
    },
    Knob {
        number: usize,
        key: String,
        value: f64,
    },
    /// What an effect works with: the model of an amp, a cabinet. No file: none.
    EffectFile {
        number: usize,
        slot: String,
        file: String,
    },
    /// A band of an equaliser; both counted from 1.
    AddBand {
        number: usize,
        kind: BandKind,
    },
    RemoveBand {
        number: usize,
        band: usize,
    },
    Band {
        number: usize,
        band: usize,
        kind: BandKind,
    },
    /// The effects as they are, as an FX chain preset of one's own, `Name` or
    /// `Folder/Name`, or a file when it ends in `.aurifx`.
    SavePreset {
        name: String,
    },
    /// A preset somebody gave, among one's own.
    ImportPreset {
        path: PathBuf,
    },
    /// The sound with its effects, as a new WAV file.
    SaveSound {
        path: PathBuf,
    },
    /// What is in view, as an annotated PNG.
    Picture {
        path: PathBuf,
    },

    // From here on, the Studio's.
    /// An empty project, in the folder of projects.
    NewProject {
        name: Option<String>,
        /// Left out: the one that was chosen last.
        rate: Option<u32>,
    },
    /// Of the project; with none open, of those that will be made.
    SampleRate {
        hz: u32,
    },
    Close,
    /// Puts it on disk now; it goes there by itself a moment after a change.
    Save,
    /// A spreadsheet to fill in.
    Template {
        path: PathBuf,
    },
    /// By name, or by its number from 1.
    Track {
        which: String,
    },
    AddTrack {
        name: Option<String>,
        stereo: bool,
    },
    /// For other tracks to go through. `of`: this one goes to it, and stays the
    /// chosen one.
    AddGroup {
        name: Option<String>,
        of: Option<String>,
    },
    /// To keep tracks together. `of`: with this one in it.
    AddFolder {
        name: Option<String>,
        of: Option<String>,
    },
    /// Into a folder; none: out of it.
    ToFolder {
        folder: Option<String>,
        track: Option<String>,
    },
    /// Whether what is in a folder is seen.
    Fold {
        on: bool,
        track: Option<String>,
    },
    /// Where a track goes: a group, or the master.
    Output {
        to: String,
        track: Option<String>,
    },
    /// What plays the notes of a track: by its name, a part of it or its file; none:
    /// nothing.
    Instrument {
        name: Option<String>,
        track: Option<String>,
        /// One of its presets, to begin with.
        preset: Option<String>,
    },
    /// Whether it plays.
    InstrumentOn {
        on: bool,
        track: Option<String>,
    },
    /// By its name, a part of it or its file.
    InstrumentPreset {
        name: String,
        track: Option<String>,
    },
    /// Its window.
    ShowInstrument {
        on: bool,
        track: Option<String>,
    },
    /// Where `plugins` and `presets` are; none: the usual place.
    InstrumentsFolder {
        path: Option<PathBuf>,
    },
    /// Into the clip, or into a new one at the playhead. How long: in quarter notes.
    WriteNotes {
        notes: String,
        long: Option<f64>,
        new: bool,
    },
    /// What a track records from: an input, or with two channels the pair it is in;
    /// none for the usual.
    TrackInput {
        number: Option<usize>,
        track: Option<String>,
    },
    /// Of one channel, or of two.
    TrackStereo {
        on: bool,
        track: Option<String>,
    },
    /// What the lines of a track are to sound like, seen under its clips.
    ShowReferences {
        on: bool,
        track: Option<String>,
    },
    RenameTrack {
        name: String,
    },

    RemoveTrack,
    /// To another place of the list, from 1; the master is in it too.
    MoveTrack {
        to: usize,
    },
    /// Where a command takes a track, none is the selected one, and `master`
    /// the master.
    Fader {
        db: f32,
        track: Option<String>,
    },
    /// From -1, left, to 1.
    Pan {
        to: f32,
        track: Option<String>,
    },
    MuteTrack {
        on: bool,
        track: Option<String>,
    },
    Solo {
        on: bool,
        track: Option<String>,
    },
    TrackEffects {
        on: bool,
        track: Option<String>,
    },
    /// What is recorded goes on it, and on the others that are armed.
    Arm {
        on: bool,
        track: Option<String>,
    },
    /// What a track records from is heard at once, through its effects. One
    /// track at a time.
    Monitor {
        on: bool,
        track: Option<String>,
    },
    /// On the screen, in pixels; `None` as at first.
    TrackHeight {
        to: Option<f32>,
        track: Option<String>,
        all: bool,
    },

    /// All of them, by this much.
    TracksTaller {
        by: f32,
    },
    /// The chosen one tall and the others low, or all as at first.
    TrackAlone,
    TrackColour {
        colour: Rgb,
        track: Option<String>,
    },
    /// Whose effects the commands about effects are for.
    Rack {
        of: Rack,
    },
    /// Opens the window of an effect, or brings it to the front; none closes
    /// them all.
    ShowEffect {
        number: Option<usize>,
    },
    HideEffect {
        number: usize,
    },
    /// A command about effects, for these ones and not those that are shown.
    Of {
        whose: Whose,
        command: Box<Command>,
    },
    /// Starts; `Pause` ends it. `again`: a new take of the same clip.
    Record {
        #[serde(default)]
        again: bool,
    },
    /// A clip by itself, whatever is muted; left out, the chosen one.
    PlayClip {
        #[serde(default)]
        which: Option<String>,
    },
    /// The same, without any effect.
    PlayDry,
    Escape,
    /// Whether the other tracks are heard while recording.
    /// On stop the playhead goes back to where it started, or stays.
    StopReturns {
        on: bool,
    },
    /// One of their pages; none: they are closed.
    Settings {
        page: Option<Page>,
    },
    /// What is played goes there, by a part of its name; none for the system's.
    Speakers {
        name: Option<String>,
    },
    /// A short sound, left and then right.
    SpeakersTest,
    /// Where projects are made; none for the usual place.
    ProjectsFolder {
        path: Option<PathBuf>,
    },
    /// Of the projects that will be made.
    NewRate {
        hz: u32,
    },
    /// Whether a newer version is looked for, once a day.
    LookForNewer {
        on: bool,
    },
    /// The keys of a command, as they are written: `h ctrl-+`, `none`, `default`.
    Key {
        id: String,
        keys: String,
    },
    HearOthers {
        on: bool,
    },
    /// The track that is chosen is soloed, and the one before no more.
    SoloSelected {
        on: bool,
    },
    /// A marker's file, its number from 1, `next` or `previous`.
    Marker {
        which: String,
    },
    /// The part of the song to go to: a name, a number, next or previous.
    Section {
        which: String,
    },
    /// From a time on; none: from the selection or the playhead.
    AddSection {
        name: Option<String>,
        at: Option<f64>,
    },
    RenameSection {
        name: String,
    },
    MoveSection {
        to: f64,
    },
    RemoveSection,
    /// Around the selection, or the clip, or from the playhead on.
    AddMarker {
        name: Option<String>,
    },
    /// The file the marker becomes.
    RenameMarker {
        name: String,
    },
    PlaceMarker {
        from: f64,
        to: f64,
        /// With what is under it.
        carry: bool,
    },
    /// To another track, with what is under it.
    MoveMarker {
        track: String,
    },
    /// What the chosen marker says, or `line`: only what is given.
    Line {
        line: Option<String>,
        what: Said,
    },
    /// Only the marker: what is under it stays.
    RemoveMarker,
    /// A clip's name, its number from 1, `next` or `previous`.
    Clip {
        which: String,
    },
    Take {
        number: usize,
    },
    /// A part of its name; none for the system's.
    Mic {
        name: Option<String>,
    },
    /// One input of it, from 1; none for the one the voice is in.
    MicChannel {
        number: Option<usize>,
    },
    /// Records three seconds and plays them.
    MicTest,
    Tool {
        name: Tool,
    },
    Snap {
        on: bool,
    },
    Metronome {
        on: bool,
    },
    /// Quarter notes in a minute, of the project.
    Bpm {
        bpm: f64,
    },
    Signature {
        of: tempo::Signature,
    },
    Ruler {
        to: tempo::Ruler,
    },
    /// The lines things go on; none: they go anywhere.
    Grid {
        to: Option<tempo::Grid>,
    },
    /// Bars the metronome counts before a recording.
    CountIn {
        bars: u32,
    },
    /// A clip that gets longer moves the ones after it.
    Ripple {
        on: bool,
    },
    ScriptPanel {
        on: bool,
    },
    /// The column at the left.
    Inspector {
        on: bool,
    },
    /// The lines are recorded one after the other, from the chosen one; or it stops,
    /// keeping what was said.
    ScriptRecord {
        on: bool,
    },
    ScriptOption {
        what: ScriptOption,
    },
    /// Only the lines of a track in the script recorder; none: all of them.
    ScriptOf {
        track: Option<String>,
    },
    Undo,
    Redo,
    /// Cuts the clip in two at the playhead.
    Split,
    /// Joins a piece to the next.
    Join,
    /// Takes the selection out, or the chosen piece, and closes the hole.
    Cut,
    /// The same, leaving silence.
    Silence,
    /// Keeps only the selection.
    Crop,
    Pauses,
    /// Back to the automatic cut around the voice.
    Trim,
    /// The whole recording.
    Whole,
    /// Of the chosen piece.
    Volume {
        db: f32,
    },
    /// Where the clip starts.
    MoveClip {
        at: f64,
        /// To another track, by its name.
        track: Option<String>,
    },
    MuteClip {
        on: bool,
    },
    Duplicate,
    /// The selection, else the piece or the clip that is chosen; `cut` takes it
    /// out as well.
    Copy {
        cut: bool,
    },
    /// What was copied, at the playhead on the chosen track.
    Paste,
    /// All the markers one after the other, in the order of the list, with what
    /// is under them.
    Arrange,
    /// A sound file onto a track; left out, the selected one and the playhead.
    Import {
        path: PathBuf,
        track: Option<String>,
        at: Option<f64>,
    },
    /// Whether to take the lines that `Import` has read, when they change some.
    TakeLines {
        yes: bool,
    },
    /// The lines as a spreadsheet, into the project or to a file.
    ExportScript {
        to: Option<PathBuf>,
    },
    /// The clip.
    Rename {
        name: String,
    },
    /// How much of its time the sound takes, and where it broke.
    LoadPanel {
        on: bool,
    },
    /// Forgets where it broke.
    ClearDropouts,
    HistoryPanel {
        on: bool,
    },
    /// Keeps the project as it is now, for good.
    SaveVersion {
        note: String,
    },
    /// To how it was: a version or a backup, by its name.
    GoBack {
        name: String,
    },
    /// Takes the clip out; its recordings stay on disk.
    RemoveClip,
    ExportPanel {
        on: bool,
    },
    /// Changes what to export, without doing it. The words are those of the
    /// command line: `mix`, `lufs=-16`.
    ExportOptions {
        words: Vec<String>,
    },
    /// Changes them, and does it.
    Export {
        words: Vec<String>,
    },
    StopExport,
    /// Nothing but the answer.
    State,
}

/// The export that is being made, or the last one.
#[derive(Debug, Clone, Serialize)]
pub struct ExportState {
    pub running: bool,
    pub done: usize,
    pub of: usize,
    pub files: Vec<Made>,
    pub error: Option<String>,
}

/// What a list of effects is on, by its name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Whose {
    Track(String),
    Clip(String),
    Master,
}

/// What is written of a line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Said {
    Text(String),
    Direction(String),
    Seconds(Option<f64>, Option<f64>),
}

impl Said {
    /// `0.5-2`, `2` and `-2` for no more than that, `0.5-` for no less.
    pub fn seconds(s: &str) -> Result<Self, String> {
        let s = s.replace(',', ".").replace(['s', ' '], "");
        let (a, b) = s.split_once(['-', '–']).unwrap_or(("", &s));
        let one = |s: &str| match s {
            "" => Ok(None),
            s => match s.parse::<f64>() {
                Ok(n) if n > 0.0 && n.is_finite() => Ok(Some(n)),
                _ => Err(format!("{s}: seconds are like 0.5-2, or 2 for no more")),
            },
        };
        let (a, b) = (one(a)?, one(b)?);
        if a.zip(b).is_some_and(|(a, b)| a > b) {
            return Err(format!("{s}: the first is the least it should be"));
        }
        Ok(Self::Seconds(a, b))
    }
}

/// How the script recorder goes on.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScriptOption {
    Reference(bool),
    /// Seconds; 0: no count.
    Count(u32),
    Beep(bool),
    /// It ends by itself after the voice, or with a key.
    Silence(bool),
    /// On to the next line, or it waits.
    Next(bool),
}

/// An effect whose window is open.
#[derive(Debug, Clone, Serialize)]
pub struct Shown {
    pub of: Whose,
    pub number: usize,
    pub kind: &'static str,
}

/// Loads are in percent of the time there is: at 100 the sound breaks.
#[derive(Debug, Clone, Default, Serialize)]
pub struct LoadReport {
    pub playing: Option<[f64; 2]>,
    /// Of what is heard at once. Both: over the last second, and the highest.
    pub live: Option<[f64; 2]>,
    /// From the input to the loudspeakers, in milliseconds: the input, Auriscope,
    /// the output.
    pub latency_ms: Option<[f64; 3]>,
    pub tracks: Vec<(String, f64)>,
    pub dropouts: Vec<Dropout>,
}

/// The sound broke.
#[derive(Debug, Clone, Serialize)]
pub struct Dropout {
    /// Where the playhead was.
    pub at: f64,
    /// It was what is heard at once, and not the mix.
    pub live: bool,
    /// Whose effects took the most then.
    pub track: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StudioState {
    pub project: PathBuf,
    /// The spreadsheets its lines came from, as they came.
    pub scripts: Vec<PathBuf>,
    /// What lines that were read would change: `take_lines yes` takes them.
    pub incoming: Option<auriscope::project::Outcome>,
    /// The spreadsheet that was written last.
    pub script_written: Option<PathBuf>,
    /// The versions and the backups, the last one first.
    pub history: Vec<auriscope::project::Snapshot>,
    /// The file on disk is as it is here.
    pub saved: bool,
    pub marker: Option<String>,
    /// That marker itself is selected, and not the clip under it.
    pub marker_selected: bool,
    pub clip: Option<String>,
    pub track: String,
    pub rack: Rack,
    pub script_window: bool,
    /// Whether the column at the left is there; a narrow window has none by itself.
    pub inspector: bool,
    /// The track whose input is heard at once.
    pub monitor: Option<String>,
    /// How much of its time the sound takes, how late it is heard, and where it broke.
    pub load: LoadReport,
    /// rest, reference, count or record, while the script is recorded.
    pub script_step: Option<&'static str>,
    pub script_options: Flow,
    /// Whose lines are in it, when not everybody's.
    pub script_of: Option<String>,
    /// The windows of effects, the one in front last.
    pub effect_windows: Vec<Shown>,
    /// idle, playing, recording or testing.
    pub phase: &'static str,
    pub at: f64,
    pub end: f64,
    pub selection: Option<(f64, f64)>,
    pub view: (f64, f64),
    pub looping: bool,
    /// Where the loop is, on or off.
    pub loop_range: Option<(f64, f64)>,
    /// The one that was chosen, and all: name, from, to.
    pub section: Option<String>,
    pub sections: Vec<(String, f64, f64)>,
    pub ripple: bool,
    pub tempo: Tempo,
    pub metronome: bool,
    pub count_in: u32,
    pub snap: bool,
    pub hear_others: bool,
    pub solo_selected: bool,
    pub stop_returns: bool,
    pub microphone: Option<String>,
    /// Where it plays, when it is not the system's output.
    pub speakers: Option<String>,
    pub busy: Option<String>,
    /// The tracks whose instrument has its window open.
    pub instrument_windows: Vec<String>,
    /// Of the chosen clip, as `set_notes` takes them.
    pub notes: Option<String>,
    pub error: Option<String>,
    pub master: Track,
    /// How many tracks are over it in the list.
    pub master_at: usize,

    pub tracks: Vec<Track>,
    pub markers: Vec<MarkerReport>,
    pub clips: Vec<ClipReport>,
    pub sample_rate: u32,
    /// What an export would do now.
    pub export_options: auriscope::export::Export,
    pub export: Option<ExportState>,
}

/// A marker the file carries.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Marker {
    pub at: f64,
    pub label: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct State {
    pub part: Part,
    pub panel: Panel,
    /// Of each command, the person's own or the usual ones.
    pub keys: std::collections::BTreeMap<&'static str, Vec<String>>,
    pub file: Option<PathBuf>,
    pub duration: f64,
    pub sample_rate: u32,
    pub channels: usize,
    pub playing: bool,
    pub at: f64,
    pub selection: Option<(f64, f64)>,
    pub looping: bool,
    pub view: (f64, f64),
    pub gain_db: f32,
    pub palette: &'static str,
    pub window: usize,
    pub log_scale: bool,
    pub sharp: bool,
    pub overlap: usize,
    pub window_function: &'static str,
    pub contrast: f32,
    pub range: (f32, f32),
    /// Quiet, medium and loud, of the palette `Custom`.
    pub colours: [String; 3],
    pub wave_colour: String,
    pub merged: bool,
    /// Of the waveform and of the spectrogram, when merged.
    pub opacity: (f32, f32),
    pub spectrum: bool,
    pub markers: Vec<Marker>,
    /// What is being worked out, if anything.
    pub busy: Option<String>,
    pub integrated_lufs: Option<f32>,
    pub true_peak_dbtp: Option<f32>,
    pub underruns: u32,
    pub channel: Option<usize>,
    pub effects: Vec<auriscope::effects::Effect>,
    pub effects_on: bool,
    pub error: Option<String>,
    /// What is open in the Studio.
    pub studio: Option<StudioState>,
}

const COMMANDS: &str = "\
Control the open Auriscope window; it answers with its state, as JSON

  open FILE            play | pause | toggle      seek SECONDS
  nudge SECONDS        select FROM TO             unselect
  loop on|off          view FROM TO               zoom FACTOR
  fit                  gain DB                    palette NAME
  window SIZE          log_scale on|off           sharp on|off
  overlap 0|50|75|87   window_function NAME       contrast FACTOR
  range FLOOR CEILING  merged on|off              opacity WAVE SPECTROGRAM
  wave_colour RRGGBB   colours QUIET MEDIUM LOUD  (three times RRGGBB)
  spectrum on|off      show player|studio         channel N|all
  panel overview|levels|file|effects|view         state
  preset NAME|none     effects_on on|off          add_effect KIND
  remove_effect N      switch_effect N on|off     move_effect N TO
  knob N KEY VALUE     add_band N KIND            remove_band N BAND
  band N BAND KIND     effect_file N model|cabinet FILE|none   (of an Amp or Cabinet Simulator;
                       or one that comes with Auriscope: auriscope:Fender Twin Reverb)
  save_preset [FOLDER/]NAME                       import_preset FILE.aurifx
  save_sound FILE            picture FILE.png

A knob of an equaliser is a band's: `knob 1 3.hz 2500`, `3.db`, `3.q`. The kinds
of band: low_cut, low_shelf, bell, high_shelf, high_cut.

In the Studio (open a .xlsx, .csv or .auri; or `show studio`, then a sound)

Projects  new_project [NAME] [rate=HZ]                close | save
          sample_rate HZ       of the project, at any time: its recordings stay
                               as they are. With none open, of the next ones
          template FILE.xlsx   import FILE [TRACK [SECONDS]]
                               (a sound, or a script: see below)
                    export_script [FILE.xlsx|FILE.csv]          take_lines yes|no
          save_version [NOTE]  go_back NAME           (`history` in the state)
Tracks    track NAME|N         add_track [NAME] [mono|stereo]
          rename_track NAME    track_channels mono|stereo [TRACK]
          input N|default [TRACK]                    (stereo: the pair N is in)
          show_references on|off [TRACK]
          remove_track         move_track N          fader DB [TRACK]
          pan -1..1 [TRACK]    solo on|off [TRACK]   mute_track on|off [TRACK]
          (track_channels mono master: what comes out is one channel;
          the master is muted, alone and moved as a group is)
          add_group [NAME]     output GROUP|master [TRACK]
          add_folder [NAME]    to_folder NAME|none [TRACK]   fold on|off [FOLDER]
                    (what is imported to a folder has a new track in it)
          track_effects on|off [TRACK]               track_colour RRGGBB [TRACK]
          arm on|off [TRACK]          (what is recorded goes on the armed tracks)
          monitor on|off [TRACK]      (what it records from, heard through its effects)
          track_height PIXELS|auto [TRACK|all]       tracks_taller FACTOR
          track_alone          the chosen one tall, the others low; again: as before
Effects   rack track|clip|master, then the commands for effects above
          show_effect N|none   hide_effect N
Markers   marker FILE|N|next|previous                add_marker [FILE]
                    rename_marker FILE   remove_marker         place_marker FROM TO [carry]
          move_marker TRACK    with what is under it
          line text WORDS      line direction WORDS  line seconds MIN-MAX
Clips     clip NAME|N|next|previous                  move_clip SECONDS [TRACK]
          rename NAME          duplicate             remove_clip
          mute_clip on|off     arrange               ripple on|off
                    split | join         cut | silence | crop  pauses | trim | whole
          copy | cut_out       paste                 (cut_out: copy, and leave silence)
          volume DB            take N                undo | redo
Notes     instrument NAME|FILE.vst3|none [TRACK [PRESET]]
          instruments [again]  the plugins there are: `plays` are instruments;
                               again: asks them all anew
          instrument_preset NAME|FILE.vstpreset [TRACK]
          instrument_presets NAME                    (those there are of an instrument)
          instrument_on on|off [TRACK]               show_instrument | hide_instrument [TRACK]
          add_notes [long=BEATS] NOTE...             (a clip with them, at the playhead)
          set_notes [long=BEATS] NOTE...             (instead of those of the clip)
                    (a NOTE is KEY@BEAT+LENGTH:VELOCITY, from beat 0, as E1@0+0.5:100;
                    KEY: a name, C3 is 60, a number, or kick snare rim clap hat open
                    pedal tom1 tom2 tom3 crash ride bell; import FILE.mid too)
          instruments_folder PATH|default
Sections  section NAME|N|next|previous               add_section [NAME [SECONDS]]
          rename_section NAME  move_section SECONDS  remove_section
                    (the parts of a song; each goes on until the next one)
Loop      loop on|off          around the clip or the selection that was chosen, else
                               where it was; loop FROM TO: there, and on
Tempo     bpm N                signature 4/4 | 6/8 ...
          grid off|bar|1/2|1/4|1/8|1/8T|1/16|1/16T|1/32    (with snap on, what is moved,
                    cut, selected and pasted goes on its lines)
          ruler time|bars
          metronome on|off     count_in BARS         (before a recording; 0: none)
Recording record [again]       stop                  wait
                    hear_others on|off   stop_returns on|off   (or stays where it stopped)
                    solo_selected on|off       (the chosen track is soloed, and no other)
          mic NAME|default     mic_channel N|auto    mic_test
          speakers NAME|default                      speakers_test
Listening play | pause         play_clip [NAME]      play_dry | escape
Window    tool move|select|split                     snap on|off
                    script_panel on|off  script_of TRACK|all
          inspector on|off     the column at the left; a narrow window closes it
          script_record on|off           the lines with no recording, one after
                    the other: the reference, the count, the voice, the next
          script_option reference|beep on|off        script_option count SECONDS|off
          script_option stop silence|key             script_option then next|wait
                    export_panel on|off
          settings audio|playback|new_projects|keys|version|project|off
                    history_panel on|off
                    load_panel on|off    clear_dropouts
                    (`load` in the state: percent of the time there is, and the
                    milliseconds from the input to the loudspeakers)
Settings  projects_folder PATH|default               new_rate HZ
          look_for_newer on|off
Keys      key COMMAND KEY...|none|default            key all default
Export    export [OPTIONS]     export_options OPTIONS                stop_export

Markers of two tracks can have the same FILE: TRACK/FILE is one of them.

`import` of a script copies it and its references into the project, and its lines
are the project's from then on. Importing it again adds the new ones and brings
what changed, by the name of the file; when it would change lines that are there it
waits: `state` has what it would do in `incoming`, and `take_lines yes` does it.
`export_script` writes the lines as they are now; it can be imported again.

A track is an audio track, of one channel or two. A marker is a stretch of it with
the name of a file: exporting makes that file of the tracks that are chosen. The lines of a script are markers, with
their text, and `clip` is null until one is recorded. What a line is to
sound like is its `reference`: `play_clip Reference/ORC/Halt` plays it. It is seen
under the clips of its track, and is not in the mix.

A track goes to the master, or to a group (`output`), and a group to another group or
the master. A group is a track with no clips: it has the effects, fader, pan, mute and
solo of a track, by its name, for all that goes to it.

TRACK is a name; left out, the selected one; `master` is the master. OPTIONS:

{WORDS}

`state` has the `keys` of each COMMAND. `key split s alt-x` gives it two, and takes them
from what had them.

`record` starts, at the chosen marker or at the playhead; `stop`, or the person
with R, ends it. `wait` answers when nothing is recorded, played, opened or exported
any more.";

pub fn help() -> String {
    COMMANDS.replace("{WORDS}", auriscope::export::WORDS)
}

/// A command as it is written on a command line.
pub fn parse(words: &[String]) -> Result<Command> {
    let word = |i: usize| {
        words
            .get(i)
            .map(String::as_str)
            .with_context(|| format!("{}: something is missing after it", words[0]))
    };
    let num = |i: usize| -> Result<f64> {
        let w = word(i)?;
        let n: f64 = w.parse().with_context(|| format!("{w}: not a number"))?;
        if !n.is_finite() {
            bail!("{w}: not a number");
        }
        Ok(n)
    };
    let on = |i: usize| match word(i)? {
        "on" => Ok(true),
        "off" => Ok(false),
        other => bail!("{other}: on or off"),
    };
    let path = |i: usize| -> Result<PathBuf> { Ok(std::path::absolute(word(i)?)?) };
    let count = |i: usize| -> Result<usize> {
        let w = word(i)?;
        w.parse().with_context(|| format!("{w}: not a number"))
    };
    // A number, or the word for none.
    let unless = |none: &str| -> Result<Option<usize>> {
        if word(1)? == none {
            Ok(None)
        } else {
            count(1).map(Some)
        }
    };
    let colour = |i: usize| -> Result<Rgb> {
        let w = word(i)?;
        rgb(w).with_context(|| format!("{w}: a colour is six digits, like 6eaafa"))
    };
    let kind = |i: usize| -> Result<BandKind> {
        let w = word(i)?;
        let found = BandKind::ALL.into_iter().find(|k| band_key(*k) == w);
        found.with_context(|| format!("{w}: one of {}", BandKind::ALL.map(band_key).join(", ")))
    };
    // The rest is said or not.
    let more = |i: usize| words.get(i).cloned();
    let Some(name) = words.first() else {
        bail!("{}", help());
    };
    Ok(match name.as_str() {
        "open" => Command::Open {
            path: std::path::absolute(word(1)?)?,
        },
        "play" => Command::Play,
        "pause" | "stop" => Command::Pause,
        "toggle" => Command::Toggle,
        "seek" => Command::Seek { at: num(1)? },
        "nudge" => Command::Nudge { by: num(1)? },
        "select" => Command::Select {
            from: num(1)?,
            to: num(2)?,
        },
        "unselect" => Command::Unselect,
        "loop" if num(1).is_ok() => Command::LoopRange {
            from: num(1)?,
            to: num(2)?,
        },
        "loop" => Command::Loop { on: on(1)? },
        "view" => Command::View {
            from: num(1)?,
            to: num(2)?,
        },
        "zoom" => Command::Zoom { by: num(1)? },
        "fit" => Command::Fit,
        "gain" => Command::Gain { db: num(1)? as f32 },
        "palette" => Command::Palette {
            name: word(1)?.into(),
        },
        "window" => Command::Window {
            size: num(1)? as usize,
        },
        "log_scale" => Command::LogScale { on: on(1)? },
        "sharp" => Command::Sharp { on: on(1)? },
        "overlap" => Command::Overlap { percent: count(1)? },
        "window_function" => Command::WindowFunction {
            name: word(1)?.into(),
        },
        "contrast" => Command::Contrast { by: num(1)? as f32 },
        "range" => Command::Range {
            from: num(1)? as f32,
            to: num(2)? as f32,
        },
        "colours" => Command::Colours {
            quiet: colour(1)?,
            medium: colour(2)?,
            loud: colour(3)?,
        },
        "wave_colour" => Command::WaveColour { colour: colour(1)? },
        "merged" => Command::Merged { on: on(1)? },
        "opacity" => Command::Opacity {
            wave: num(1)? as f32,
            spectrogram: num(2)? as f32,
        },
        "spectrum" => Command::Spectrum { on: on(1)? },
        "show" => Command::Show {
            part: match word(1)? {
                "player" => Part::Player,
                "studio" => Part::Studio,
                other => bail!("{other}: player or studio"),
            },
        },
        "panel" => Command::Panel {
            show: match word(1)? {
                "overview" => Panel::Overview,
                "levels" => Panel::Levels,
                "file" => Panel::File,
                "effects" => Panel::Effects,
                "view" => Panel::View,
                other => bail!("{other}: overview, levels, file, effects or view"),
            },
        },
        "channel" => Command::Channel {
            number: unless("all")?,
        },
        "preset" => Command::Preset {
            name: match words[1..].join(" ") {
                none if none == "none" => String::new(),
                name if name.is_empty() => bail!("which preset?"),
                file if file.ends_with(auriscope::effects::ENDING) => {
                    path(1)?.to_string_lossy().into_owned()
                }
                name => name,
            },
        },
        "effects_on" => Command::EffectsOn { on: on(1)? },
        "add_effect" => Command::AddEffect {
            kind: word(1)?.into(),
        },
        "remove_effect" => Command::RemoveEffect { number: count(1)? },
        "move_effect" => Command::MoveEffect {
            number: count(1)?,
            to: count(2)?,
        },
        "switch_effect" => Command::SwitchEffect {
            number: count(1)?,
            on: on(2)?,
        },
        "knob" => Command::Knob {
            number: count(1)?,
            key: word(2)?.into(),
            value: num(3)?,
        },
        "effect_file" => Command::EffectFile {
            number: count(1)?,
            slot: word(2)?.into(),
            file: match word(3)? {
                "none" => String::new(),
                ours if ours.starts_with(auriscope::effects::gear::OURS) => words[3..].join(" "),
                _ => path(3)?.to_string_lossy().into_owned(),
            },
        },
        "add_band" => Command::AddBand {
            number: count(1)?,
            kind: kind(2)?,
        },
        "remove_band" => Command::RemoveBand {
            number: count(1)?,
            band: count(2)?,
        },
        "band" => Command::Band {
            number: count(1)?,
            band: count(2)?,
            kind: kind(3)?,
        },
        "save_preset" => Command::SavePreset {
            name: match word(1)? {
                file if file.ends_with(auriscope::effects::ENDING) => {
                    path(1)?.to_string_lossy().into_owned()
                }
                _ => words[1..].join(" "),
            },
        },
        "import_preset" => Command::ImportPreset { path: path(1)? },
        "save_sound" => Command::SaveSound { path: path(1)? },
        "picture" => Command::Picture { path: path(1)? },
        "new_project" => {
            let is_rate = |w: &&String| w.starts_with("rate=");
            let rate = words[1..].iter().find(is_rate);
            let hz = rate.map(|w| w["rate=".len()..].parse());
            Command::NewProject {
                name: words[1..].iter().find(|w| !is_rate(w)).cloned(),
                rate: hz.transpose().context("rate: in Hz, like 44100")?,
            }
        }
        "sample_rate" => Command::SampleRate {
            hz: count(1)?.try_into()?,
        },
        "close" => Command::Close,
        "save" => Command::Save,
        "template" => Command::Template { path: path(1)? },
        "track" => Command::Track {
            which: word(1)?.into(),
        },
        // `stereo` or `mono` after the name, or alone.
        "add_track" => {
            let kind = |i: usize| words.get(i).map(String::as_str);
            let last = words.len() - 1;
            let said = last > 0 && matches!(kind(last), Some("mono" | "stereo"));
            Command::AddTrack {
                name: more(1).filter(|_| last > usize::from(said)),
                stereo: said && kind(last) == Some("stereo"),
            }
        }
        "add_group" => Command::AddGroup {
            name: more(1),
            of: None,
        },
        "add_folder" => Command::AddFolder {
            name: more(1),
            of: None,
        },
        "to_folder" => Command::ToFolder {
            folder: Some(word(1)?.to_owned()).filter(|f| f != "none"),
            track: more(2),
        },
        "fold" => Command::Fold {
            on: on(1)?,
            track: more(2),
        },
        "output" => Command::Output {
            to: word(1)?.into(),
            track: more(2),
        },
        "instrument" => Command::Instrument {
            name: match word(1)? {
                "none" => None,
                name => Some(name.into()),
            },
            track: more(2),
            preset: more(3),
        },
        "instrument_on" => Command::InstrumentOn {
            on: on(1)?,
            track: more(2),
        },
        "instrument_preset" => Command::InstrumentPreset {
            name: word(1)?.into(),
            track: more(2),
        },
        "show_instrument" | "hide_instrument" => Command::ShowInstrument {
            on: name == "show_instrument",
            track: more(1),
        },
        "instruments_folder" => Command::InstrumentsFolder {
            path: match word(1)? {
                "default" => None,
                _ => Some(path(1)?),
            },
        },
        "add_notes" | "set_notes" => {
            let long = words.get(1).and_then(|w| w.strip_prefix("long="));
            let from = if long.is_some() { 2 } else { 1 };
            Command::WriteNotes {
                notes: words[from.min(words.len())..].join(" "),
                long: long
                    .map(|l| l.parse().with_context(|| format!("{l}: beats")))
                    .transpose()?,
                new: name == "add_notes",
            }
        }
        "input" => Command::TrackInput {
            number: unless("default")?,
            track: more(2),
        },
        "track_channels" => Command::TrackStereo {
            on: match word(1)? {
                "mono" => false,
                "stereo" => true,
                other => bail!("{other}: mono or stereo"),
            },
            track: more(2),
        },
        "show_references" => Command::ShowReferences {
            on: on(1)?,
            track: more(2),
        },
        "rename_track" => Command::RenameTrack {
            name: word(1)?.into(),
        },

        "remove_track" => Command::RemoveTrack,
        "move_track" => Command::MoveTrack { to: count(1)? },
        "fader" => Command::Fader {
            db: num(1)? as f32,
            track: more(2),
        },
        "pan" => Command::Pan {
            to: num(1)? as f32,
            track: more(2),
        },
        "mute_track" => Command::MuteTrack {
            on: on(1)?,
            track: more(2),
        },
        "solo" => Command::Solo {
            on: on(1)?,
            track: more(2),
        },
        "arm" => Command::Arm {
            on: on(1)?,
            track: more(2),
        },
        "monitor" => Command::Monitor {
            on: on(1)?,
            track: more(2),
        },
        "track_effects" => Command::TrackEffects {
            on: on(1)?,
            track: more(2),
        },
        "track_height" => Command::TrackHeight {
            to: match word(1)? {
                "auto" => None,
                _ => Some(num(1)? as f32),
            },
            all: words.get(2).is_some_and(|w| w == "all"),
            track: more(2),
        },

        "tracks_taller" => Command::TracksTaller { by: num(1)? as f32 },
        "track_alone" => Command::TrackAlone,
        "track_colour" => Command::TrackColour {
            colour: colour(1)?,
            track: more(2),
        },
        "rack" => Command::Rack {
            of: match word(1)? {
                "track" => Rack::Track,
                "clip" => Rack::Clip,

                "master" => Rack::Master,
                other => bail!("{other}: track, clip or master"),
            },
        },
        "hide_effect" => Command::HideEffect { number: count(1)? },
        "show_effect" => Command::ShowEffect {
            number: unless("none")?,
        },
        "record" => Command::Record {
            again: match words.get(1).map(String::as_str) {
                None => false,
                Some("again") => true,
                Some(other) => bail!("{other}: again, or nothing"),
            },
        },
        "play_clip" => Command::PlayClip { which: more(1) },
        "play_dry" => Command::PlayDry,
        "escape" => Command::Escape,
        "solo_selected" => Command::SoloSelected { on: on(1)? },
        "hear_others" => Command::HearOthers { on: on(1)? },
        "stop_returns" => Command::StopReturns { on: on(1)? },
        "settings" => Command::Settings {
            page: match word(1)? {
                "off" => None,
                "on" | "audio" => Some(Page::Audio),
                "playback" => Some(Page::Playback),
                "new_projects" => Some(Page::NewProjects),
                "keys" => Some(Page::Keys),
                "version" => Some(Page::Version),
                "project" => Some(Page::Project),
                other => {
                    bail!("{other}: audio, playback, new_projects, keys, version, project or off")
                }
            },
        },
        "speakers" => Command::Speakers {
            name: Some(word(1)?.to_owned()).filter(|n| n != "default"),
        },
        "speakers_test" => Command::SpeakersTest,
        "projects_folder" => Command::ProjectsFolder {
            path: match word(1)? {
                "default" => None,
                _ => Some(path(1)?),
            },
        },
        "new_rate" => Command::NewRate {
            hz: count(1)?.try_into()?,
        },
        "look_for_newer" => Command::LookForNewer { on: on(1)? },
        "key" => Command::Key {
            id: word(1)?.into(),
            keys: {
                word(2)?;
                words[2..].join(" ")
            },
        },
        "copy" => Command::Copy { cut: false },
        "cut_out" => Command::Copy { cut: true },
        "paste" => Command::Paste,
        "clip" => Command::Clip {
            which: word(1)?.into(),
        },
        "marker" => Command::Marker {
            which: word(1)?.into(),
        },
        "section" => Command::Section {
            which: word(1)?.into(),
        },
        "add_section" => Command::AddSection {
            name: more(1),
            at: more(2).map(|_| num(2)).transpose()?,
        },
        "rename_section" => Command::RenameSection {
            name: word(1)?.into(),
        },
        "move_section" => Command::MoveSection { to: num(1)? },
        "remove_section" => Command::RemoveSection,
        "add_marker" => Command::AddMarker { name: more(1) },
        "rename_marker" => Command::RenameMarker {
            name: word(1)?.into(),
        },
        "place_marker" => Command::PlaceMarker {
            from: num(1)?,
            to: num(2)?,
            carry: match words.get(3).map(String::as_str) {
                None => false,
                Some("carry") => true,
                Some(other) => bail!("{other}: carry, or nothing"),
            },
        },
        "move_marker" => Command::MoveMarker {
            track: word(1)?.into(),
        },
        "remove_marker" => Command::RemoveMarker,
        "take" => Command::Take { number: count(1)? },
        "mic" => Command::Mic {
            name: Some(word(1)?.to_owned()).filter(|n| n != "default"),
        },
        "mic_channel" => Command::MicChannel {
            number: unless("auto")?,
        },
        "mic_test" => Command::MicTest,
        "tool" => Command::Tool {
            name: match word(1)? {
                "move" => Tool::Move,
                "select" => Tool::Select,
                "split" => Tool::Split,
                other => bail!("{other}: move, select or split"),
            },
        },
        "snap" => Command::Snap { on: on(1)? },
        "ripple" => Command::Ripple { on: on(1)? },
        "metronome" => Command::Metronome { on: on(1)? },
        "bpm" => Command::Bpm { bpm: num(1)? },
        "signature" => Command::Signature {
            of: word(1)?.parse()?,
        },
        "ruler" => Command::Ruler {
            to: match word(1)? {
                "time" => tempo::Ruler::Time,
                "bars" => tempo::Ruler::Bars,
                other => bail!("{other}: time or bars"),
            },
        },
        "grid" => Command::Grid {
            to: match word(1)? {
                "off" => None,
                name => Some(tempo::Grid::named(name).with_context(|| {
                    let all = tempo::Grid::ALL.map(tempo::Grid::name).join(", ");
                    format!("{name}: off, or one of {all}")
                })?),
            },
        },
        "count_in" => Command::CountIn {
            bars: match count(1)? {
                n @ 0..=4 => n as u32,
                n => bail!("{n}: from 0 to 4 bars"),
            },
        },
        "script_panel" => Command::ScriptPanel { on: on(1)? },
        "inspector" => Command::Inspector { on: on(1)? },
        "script_record" => Command::ScriptRecord { on: on(1)? },
        "script_option" => Command::ScriptOption {
            what: match word(1)? {
                "reference" => ScriptOption::Reference(on(2)?),
                "count" => match word(2)? {
                    "off" => ScriptOption::Count(0),
                    _ => ScriptOption::Count(count(2)? as u32),
                },
                "beep" => ScriptOption::Beep(on(2)?),
                "stop" => match word(2)? {
                    "silence" => ScriptOption::Silence(true),
                    "key" => ScriptOption::Silence(false),
                    other => bail!("{other}: silence or key"),
                },
                "then" => match word(2)? {
                    "next" => ScriptOption::Next(true),
                    "wait" => ScriptOption::Next(false),
                    other => bail!("{other}: next or wait"),
                },
                other => bail!("{other}: reference, count, beep, stop or then"),
            },
        },
        "script_of" => Command::ScriptOf {
            track: Some(word(1)?.to_owned()).filter(|t| !t.eq_ignore_ascii_case("all")),
        },
        "undo" => Command::Undo,
        "redo" => Command::Redo,
        "split" => Command::Split,
        "join" => Command::Join,
        "cut" => Command::Cut,
        "silence" => Command::Silence,
        "crop" => Command::Crop,
        "pauses" => Command::Pauses,
        "trim" => Command::Trim,
        "whole" => Command::Whole,
        "volume" => Command::Volume { db: num(1)? as f32 },
        "move_clip" => Command::MoveClip {
            at: num(1)?,
            track: more(2),
        },
        "mute_clip" => Command::MuteClip { on: on(1)? },
        "duplicate" => Command::Duplicate,
        "arrange" => Command::Arrange,
        "import" => Command::Import {
            path: path(1)?,
            track: more(2),
            at: words.get(3).map(|_| num(3)).transpose()?,
        },
        "take_lines" => Command::TakeLines {
            yes: match word(1)? {
                "yes" => true,
                "no" => false,
                other => bail!("{other}: yes or no"),
            },
        },
        "export_script" => Command::ExportScript {
            to: words.get(1).map(|_| path(1)).transpose()?,
        },
        "line" => Command::Line {
            line: None,
            what: {
                let said = words[2.min(words.len())..].join(" ");
                match word(1)? {
                    "text" => Said::Text(said),
                    "direction" => Said::Direction(said),
                    "seconds" => Said::seconds(&said).map_err(anyhow::Error::msg)?,
                    other => bail!("{other}: text, direction or seconds"),
                }
            },
        },
        "rename" => Command::Rename {
            name: word(1)?.into(),
        },
        "remove_clip" => Command::RemoveClip,
        "load_panel" => Command::LoadPanel { on: on(1)? },
        "clear_dropouts" => Command::ClearDropouts,
        "history_panel" => Command::HistoryPanel { on: on(1)? },
        "save_version" => Command::SaveVersion {
            note: words[1..].join(" "),
        },
        "go_back" => Command::GoBack {
            name: words[1..].join(" "),
        },
        "export_panel" => Command::ExportPanel { on: on(1)? },
        "export_options" => Command::ExportOptions {
            words: words[1..].to_vec(),
        },
        "export" => Command::Export {
            words: words[1..].to_vec(),
        },
        "stop_export" => Command::StopExport,
        "state" => Command::State,
        other => bail!("{other}: no such command\n\n{}", help()),
    })
}

/// One request from outside, and where its answer goes.
pub struct Request {
    pub command: Command,
    pub answer: std::sync::mpsc::Sender<Result<State, String>>,
}

mod socket {
    use std::io::{BufRead, BufReader, Write};
    #[cfg(unix)]
    use std::os::unix::net::{UnixListener, UnixStream};
    // Windows has had the same sockets since 2018.
    use std::time::Duration;
    #[cfg(windows)]
    use uds_windows::{UnixListener, UnixStream};

    use super::*;

    /// In a folder of the user's own, which other users cannot enter.
    fn path() -> Result<PathBuf> {
        if cfg!(windows) {
            let dir = std::env::var_os("LOCALAPPDATA").context("no LOCALAPPDATA")?;
            let dir = PathBuf::from(dir).join("Auriscope");
            std::fs::create_dir_all(&dir)?;
            return Ok(dir.join("control.sock"));
        }
        // macOS has no runtime folder; its temporary one is the person's own.
        let runtime = if cfg!(target_os = "macos") {
            "TMPDIR"
        } else {
            "XDG_RUNTIME_DIR"
        };
        let dir = std::env::var_os(runtime).with_context(|| format!("no {runtime}"))?;
        Ok(PathBuf::from(dir).join("auriscope.sock"))
    }

    pub fn serve(tx: async_channel::Sender<Request>) -> Result<()> {
        let path = path()?;
        // The first window answers; one that comes later leaves it alone. One
        // that starts as the last one goes, after an update, waits for it.
        let answered = || UnixStream::connect(&path).is_ok();
        let waits = std::env::var_os(crate::update::AFTER).is_some();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while waits && answered() && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        if answered() {
            bail!("another window already answers");
        }
        std::fs::remove_file(&path).ok();
        let listener = UnixListener::bind(&path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        }
        std::thread::Builder::new()
            .name("auriscope-control".into())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    let tx = tx.clone();
                    std::thread::spawn(move || {
                        if let Err(e) = talk(stream, &tx) {
                            log::debug!("control: {e:#}");
                        }
                    });
                }
            })?;
        Ok(())
    }

    fn talk(stream: UnixStream, tx: &async_channel::Sender<Request>) -> Result<()> {
        let mut out = stream.try_clone()?;
        for line in BufReader::new(stream).lines() {
            let answer = match serde_json::from_str::<Command>(&line?) {
                Ok(command) => {
                    let (answer, rx) = std::sync::mpsc::channel();
                    tx.send_blocking(Request { command, answer })?;
                    rx.recv_timeout(Duration::from_secs(5))
                        .unwrap_or_else(|_| Err("the window did not answer".into()))
                }
                Err(e) => Err(e.to_string()),
            };
            let json = match answer {
                Ok(state) => serde_json::to_string(&state)?,
                Err(error) => serde_json::json!({ "failed": error }).to_string(),
            };
            writeln!(out, "{json}")?;
        }
        Ok(())
    }

    pub fn ask(command: &Command) -> Result<String> {
        let mut stream = UnixStream::connect(path()?).context("no Auriscope window is open")?;
        writeln!(stream, "{}", serde_json::to_string(command)?)?;
        let mut line = String::new();
        BufReader::new(stream).read_line(&mut line)?;
        Ok(line.trim_end().to_owned())
    }
}

pub use socket::{ask, serve};

/// The plugins there are, as JSON; `again`: those that are known are asked too.
pub fn instruments(again: bool) -> String {
    let folder = crate::prefs::Prefs::load().instruments();
    let kept = crate::prefs::plugins().unwrap_or_default();
    let all = auriscope::scan::scan(&folder, &kept, again, |_| {});
    serde_json::to_string(&all).unwrap_or_default()
}

/// The presets of an instrument, as JSON.
pub fn presets(name: &str) -> String {
    let folder = crate::prefs::Prefs::load().instruments();
    let of = auriscope::instrument::find(&folder, name);
    let all = of.map(|i| auriscope::instrument::presets(&folder, &i.plugin));
    let all: Vec<_> = all.unwrap_or_default().into_iter().map(|p| p.0).collect();
    serde_json::to_string(&all).unwrap_or_default()
}

/// The state, when nothing goes on by itself any more.
pub fn wait() -> Result<String> {
    loop {
        let answer = ask(&Command::State)?;
        let now: serde_json::Value = serde_json::from_str(&answer)?;
        let studio = &now["studio"];
        let still = now["playing"] == true
            || !now["busy"].is_null()
            || !studio["busy"].is_null()
            || studio["export"]["running"] == true
            || matches!(studio["phase"].as_str(), Some(p) if p != "idle");
        if !still {
            return Ok(answer);
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(s: &str) -> Result<Command> {
        parse(&s.split(' ').map(String::from).collect::<Vec<_>>())
    }

    #[test]
    fn words_become_commands() {
        assert_eq!(cmd("seek 1.5").unwrap(), Command::Seek { at: 1.5 });
        assert_eq!(cmd("loop on").unwrap(), Command::Loop { on: true });
        let range = Command::LoopRange { from: 0.0, to: 2.4 };
        assert_eq!(cmd("loop 0 2.4").unwrap(), range);
        let into = Command::ToFolder {
            folder: Some("Drums".into()),
            track: Some("Kick".into()),
        };
        assert_eq!(cmd("to_folder Drums Kick").unwrap(), into);
        let verse = Command::AddSection {
            name: Some("Verse".into()),
            at: Some(15.0),
        };
        assert_eq!(cmd("add_section Verse 15").unwrap(), verse);
        assert_eq!(
            cmd("select 0.2 1").unwrap(),
            Command::Select { from: 0.2, to: 1.0 }
        );
        assert_eq!(cmd("record").unwrap(), Command::Record { again: false });
        assert_eq!(
            cmd("script_option count off").unwrap(),
            Command::ScriptOption {
                what: ScriptOption::Count(0)
            }
        );
        assert!(cmd("script_option stop now").is_err());
        assert_eq!(
            cmd("channel all").unwrap(),
            Command::Channel { number: None }
        );
        assert_eq!(cmd("mic default").unwrap(), Command::Mic { name: None });
        assert_eq!(
            cmd("colours 000102 #0a0B0c ffffff").unwrap(),
            Command::Colours {
                quiet: [0, 1, 2],
                medium: [10, 11, 12],
                loud: [255; 3]
            }
        );
        assert_eq!(
            cmd("band 1 2 low_shelf").unwrap(),
            Command::Band {
                number: 1,
                band: 2,
                kind: BandKind::LowShelf
            }
        );
        assert_eq!(
            cmd("effect_file 2 model none").unwrap(),
            Command::EffectFile {
                number: 2,
                slot: "model".into(),
                file: String::new()
            }
        );
        let Command::EffectFile { file, .. } = cmd("effect_file 1 cabinet a/cab.wav").unwrap()
        else {
            panic!("it is about the file of an effect");
        };
        assert!(std::path::Path::new(&file).is_absolute() && file.ends_with("cab.wav"));
        // One that comes with Auriscope is its name, with the spaces in it.
        let Command::EffectFile { file, .. } =
            cmd("effect_file 1 model auriscope:Vox AC15").unwrap()
        else {
            panic!("it is about the file of an effect");
        };
        assert_eq!(file, "auriscope:Vox AC15");
        for bad in [
            "effect_file 1 model",
            "wave_colour blue",
            "wave_colour ééé",
            "add_band 1 middle",
            "record x",
            "take",
            "tool saw",
            "seek",
            "seek x",
            "seek NaN",
            "loop maybe",
            "dance",
        ] {
            assert!(cmd(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn commands_survive_the_socket() {
        let c = Command::View { from: 1.0, to: 2.0 };
        let json = serde_json::to_string(&c).unwrap();
        assert_eq!(json, r#"{"do":"view","from":1.0,"to":2.0}"#);
        assert_eq!(serde_json::from_str::<Command>(&json).unwrap(), c);
    }
}
