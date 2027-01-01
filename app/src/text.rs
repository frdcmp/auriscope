//! Every word the window shows, in one place, so that translating it later is
//! a matter of this file and not of the views.

pub const APP: &str = "Auriscope";
pub const PLAYER: &str = "Player";
pub const STUDIO: &str = "Studio";

pub const OPEN: &str = "Open";
pub const EMPTY_TITLE: &str = "Drop a sound here";
pub const OPEN_SCRIPT: &str = "Open…";
pub const SAVE_TEMPLATE: &str = "Save a script template…";
pub const RECENT: &str = "Recent";
pub const RECENT_HINT: &str = "The projects that were open last";

/// Its name, and where it is.
pub fn project_in(file: &std::path::Path) -> String {
    let name = file.file_stem().unwrap_or_default().to_string_lossy();
    let folder = file.parent().and_then(|p| p.parent());
    let folder = folder.map(|p| p.display().to_string());
    format!("{name}   {}", folder.unwrap_or_default())
}
pub const TEMPLATE_NAME: &str = "Voice lines.xlsx";

pub const OPENING: &str = "Opening";
pub const PLAYING_NOTES: &str = "Rendering";
pub const OPENING_INSTRUMENT: &str = "Opening instrument";
pub const INSTRUMENT_ENDED: &str = "The instrument stopped before its window opened";
pub const INSTRUMENT: &str = "Instrument";
pub const FIND_INSTRUMENT: &str = "Find an instrument";
pub const NO_SUCH_INSTRUMENT: &str = "No instrument like that";
pub const OTHER: &str = "Other";
pub const SCAN: &str = "Scan again";
pub const SCANNING: &str = "Scanning…";
pub const REMOVE_INSTRUMENT: &str = "Remove instrument";
pub const EDIT_INSTRUMENT: &str = "Edit instrument";
pub const PRESETS: &str = "Presets";
pub const NO_PRESETS: &str = "No presets";
pub const PARAMETERS: &str = "Parameters";
pub const SAVE_AS: &str = "Save as…";
pub const SAVE: &str = "Save";
#[cfg(target_os = "linux")]
pub const NEEDS_X11: &str = "The window of an instrument needs X11 or Xwayland";
pub const NO_INSTRUMENT: &str = "The track has no instrument";
pub const NO_NOTES: &str = "The clip has no notes";
pub const NO_RECORDING: &str = "Nothing is recorded here yet";
pub const NO_PAUSES: &str = "No long pauses in it";
pub const MIC_GONE: &str = "The microphone was unplugged";
pub const NOTHING_OPEN: &str = "nothing is open in the Studio";
pub const NO_DIALOG: &str = "The window to choose a file did not open";
pub const NO_MIC: &str = "No microphone";
pub const RECORDING_NOW: &str = "it is recording: stop first";
pub const ONLY_PLAYER: &str = "only the Player does this: `show player` first";
pub const ONLY_STUDIO: &str = "only the Studio does this: `show studio` first";

pub const MOVE: &str = "Move";
pub const SELECT: &str = "Select";
pub const SPLIT: &str = "Split";
pub const PAUSES: &str = "Remove pauses";
pub const SNAP_HINT: &str = "Snap: to the edges of what is near, or to the grid";
pub const GRID: &str = "Grid";
pub const NO_GRID: &str = "No grid";
pub const GRID_BAR: &str = "Bar";
pub const RULER: &str = "Ruler";
pub const RULER_TIME: &str = "Time";
pub const RULER_BARS: &str = "Bars";
pub const METRONOME: &str = "Metronome";
pub const BPM: &str = "BPM";
pub const PERFORMANCE: &str = "Performance";
pub const PERFORMANCE_HINT: &str = "How much of its time the sound takes. At 100% it breaks";
pub const LOAD_PLAYBACK: &str = "Playback";
pub const LOAD_LIVE: &str = "Live input";
pub const LATENCY: &str = "Live latency";
pub const NOT_LIVE: &str = "Press the loudspeaker of a track to hear its input";
pub const DROPOUTS: &str = "Dropouts";
pub const NO_DROPOUTS: &str = "None";
pub const CLEAR: &str = "Clear";
pub const LOAD_TRACKS: &str = "Tracks";
pub const LOAD_NOTHING: &str = "Nothing plays";
pub fn latency_parts([input, own, output]: [f64; 3]) -> String {
    format!("Input {input:.1} + Auriscope {own:.1} + output {output:.1} ms")
}
pub fn latency_hint(parts: [f64; 3]) -> String {
    let all: f64 = parts.iter().sum();
    format!(
        "Heard {all:.1} ms after it is played. {}",
        latency_parts(parts)
    )
}
pub const SIGNATURE: &str = "Time signature";
pub const COUNT_IN: &str = "Count-in";
pub fn bars(n: u32) -> String {
    match n {
        0 => OFF.into(),
        1 => "1 bar".into(),
        n => format!("{n} bars"),
    }
}
pub const PAUSES_HINT: &str = "Remove pauses: shortens the long silences inside the clip";
pub const IMPORT_HINT: &str = "Import audio files, or the lines of a script";
pub const UNDO: &str = "Undo";
pub const REDO: &str = "Redo";
pub const CLOSER: &str = "Zoom in";
pub const FURTHER: &str = "Zoom out";
pub const TRIM_HINT: &str = "Trim silence: cuts what is before and after the voice";
pub const INSPECTOR: &str = "Inspector";
pub const RECORDER: &str = "Script Recorder";
pub const REFERENCE_FIRST: &str = "Play the reference first";
pub const COUNTDOWN: &str = "Countdown";
pub const BEEP: &str = "Beep";
pub const STOP_RECORDING: &str = "Stop recording";
pub const ON_SILENCE: &str = "On silence";
pub const ON_KEY: &str = "On key";
pub const THEN: &str = "Then";
pub const NEXT_LINE: &str = "Next line";
pub const WAIT: &str = "Wait";
pub const NO_SCRIPT: &str = "No script yet";
pub const NO_SCRIPT_HINT: &str = "Its lines come here, to read and record one after the other";
pub const IMPORT_SCRIPT: &str = "Import a script…";
pub const WRITE_LINE: &str = "Write a line";
/// What the file of a line written here is called.
pub const LINE: &str = "Line";
/// The references of a track, and the one of a line.
pub const REF: &str = "REF";
pub const PLAY_REFERENCE: &str = "Play the reference";
pub const NO_LINE: &str = "Choose a line";
pub const CLOSE: &str = "Close";
pub const STOP: &str = "Stop";
pub const RECORD_AGAIN: &str = "Record again";
pub const PREVIOUS_TAKE: &str = "Previous take";
pub const NEXT_TAKE: &str = "Next take";
pub const SYSTEM_MIC: &str = "System microphone";
pub const VOICE_INPUT: &str = "Automatic";
pub const TESTING: &str = "Speak now";

pub fn mic_input(n: usize) -> String {
    format!("Input {n}")
}

pub fn recording(name: &str) -> String {
    format!("Recording {name}")
}

pub fn take(n: usize, of: usize) -> String {
    format!("Take {n} of {of}")
}

pub const EVERYBODY: &str = "All";

pub fn done(n: usize, of: usize) -> String {
    format!("{n} of {of}")
}

pub fn template_saved(name: &str) -> String {
    format!("{name}: fill it in, save it, then open it here")
}

/// `1.2-2.4 s`; `~` when nobody asked for it.
pub fn length(min: Option<f64>, max: Option<f64>, guess: Option<f64>) -> Option<String> {
    Some(match (min, max, guess) {
        (Some(a), Some(b), _) => format!("{a:.1}-{b:.1} s"),
        (Some(a), None, _) => format!("min {a:.1} s"),
        (None, Some(b), _) => format!("max {b:.1} s"),
        (None, None, Some(g)) => format!("~{g:.1} s"),
        _ => return None,
    })
}

pub const EFFECTS: &str = "Effects";
pub const EFFECTS_ON: &str = "On";
pub const EFFECTS_OFF: &str = "Original";
pub const NONE: &str = "None";
pub const CHAINS: &str = "FX chain presets";
pub const LOAD_CHAIN: &str = "Load FX chain preset";
pub const SAVE_CHAIN: &str = "Save FX chain preset…";
pub const NO_CHAIN: &str = "Remove all effects";
pub const OWN_CHAINS: &str = "Your presets";
pub const FACTORY_CHAINS: &str = "Factory";
pub const CHAIN_NAME: &str = "Name, or Folder/Name";
pub const IMPORT_CHAIN: &str = "Import FX chain preset…";
pub const CHAINS_FOLDER: &str = "Open the presets folder";

pub fn preset_added(name: &str) -> String {
    format!("FX chain preset added: {name}")
}

pub fn preset_saved(name: &str, again: bool) -> String {
    match again {
        true => format!("FX chain preset replaced: {name}"),
        false => format!("FX chain preset saved: {name}"),
    }
}

pub const ADD_EFFECT: &str = "Add an effect";
pub const REMOVE_EFFECT: &str = "Remove";
pub const SAVE_SOUND: &str = "Save sound…";
pub const PICTURE: &str = "Save a picture of the view";
pub const LISTEN_TO: &str = "Listen to";
pub const ALL_CHANNELS: &str = "All";
pub const SAVED: &str = "Saved";

pub fn newer(version: &str) -> String {
    format!("Auriscope {version} is out")
}
pub fn getting(version: &str) -> String {
    format!("Getting Auriscope {version}…")
}
pub fn restart_for(version: &str) -> String {
    format!("Restart for Auriscope {version}")
}
pub fn no_archive(version: &str) -> String {
    format!("Auriscope {version} has no download for this system")
}

pub const TO_START: &str = "Back to the start (Home)";
pub const PLAY: &str = "Play or pause";
pub const LOOP: &str = "Loop";
pub const FIT: &str = "Show everything";
pub const SPECTRUM: &str = "Live spectrum";
pub const VOLUME: &str = "Volume";

pub const OVERVIEW: &str = "Overview";
pub const LEVELS: &str = "Levels";
pub const FILE: &str = "File";
pub const VIEW: &str = "View";

pub const LOUDNESS: &str = "Integrated loudness";
pub const TRUE_PEAK: &str = "True peak";
pub const MEASURING: &str = "Measuring…";
pub const CHECKS: &str = "Checks";
pub const NO_CLIPPING: &str = "No clipping";
pub const DC_FINE: &str = "No DC offset";
pub const DC_BAD: &str = "DC offset";
pub const PEAK_FINE: &str = "Peaks under −1 dBTP";
pub const PEAK_BAD: &str = "Peaks over −1 dBTP";
pub const DYNAMICS: &str = "Dynamics";
pub const RANGE: &str = "Loudness range";
pub const MOMENTARY: &str = "Loudest moment";
pub const SHORT_TERM: &str = "Loudest 3 seconds";
pub const CORRELATION: &str = "Stereo correlation";
pub const SAMPLE_PEAK: &str = "Peak";
pub const RMS: &str = "RMS";
pub const FLOOR: &str = "Noise floor";
pub const CLIPPED: &str = "Clipped samples";

pub const FORMAT: &str = "Format";
pub const CONTAINER: &str = "Container";
pub const CODEC: &str = "Codec";
pub const SAMPLE_RATE: &str = "Sample rate";
pub const CHANNELS: &str = "Channels";
pub const BIT_DEPTH: &str = "Bit depth";
pub const DURATION: &str = "Duration";
pub const SIZE: &str = "Size";
pub const BIT_RATE: &str = "Bit rate";
pub const TAGS: &str = "Tags";

pub const LAYOUT: &str = "Views";
pub const SEPARATE: &str = "Separate";
pub const MERGED: &str = "One over the other";
pub const WAVEFORM: &str = "Waveform";
pub const SPECTROGRAM: &str = "Spectrogram";
pub const LEVELS_SHOWN: &str = "Levels and contrast";
pub const CONTRAST: &str = "Contrast";
pub const QUIETEST: &str = "Quietest shown";
pub const LOUDEST: &str = "Loudest shown";
pub const OVERLAP: &str = "Overlap";
pub const WINDOW_FUNCTION: &str = "Window function";
pub const QUIET: &str = "Quiet";
pub const MEDIUM: &str = "Medium";
pub const LOUD: &str = "Loud";
pub const WAVE_COLOUR: &str = "Waveform colour";
pub const RESET: &str = "Reset";
pub const NO_FILE: &str = "None";
pub const FROM_FILE: &str = "File…";
pub const FREQUENCY: &str = "frequency";
pub const ADD_BAND: &str = "Add a band";
pub const REMOVE_BAND: &str = "Remove the band";
pub const EQ_HINT: &str = "Drag a point; the wheel makes it narrower; double-click adds one";

pub const MARKERS: &str = "Markers";
pub const BROADCAST: &str = "Broadcast Wave";
pub const ORIGINATOR: &str = "Originator";
pub const REFERENCE_NO: &str = "Reference";
pub const ORIGINATED: &str = "Recorded";
pub const TIME_REFERENCE: &str = "Time reference";
pub const UMID: &str = "UMID";
pub const STORED_LOUDNESS: &str = "Loudness it says";
pub const STORED_RANGE: &str = "Range it says";
pub const STORED_PEAK: &str = "True peak it says";
pub const CODING_HISTORY: &str = "Coding history";
pub const WAVE_HEADER: &str = "WAVE header";
pub const BLOCK_ALIGN: &str = "Block align";
pub const VALID_BITS: &str = "Valid bits";
pub const CHANNEL_MASK: &str = "Channel mask";
pub const CHUNKS: &str = "Chunks";

pub fn marker(id: u32) -> String {
    format!("Marker {id}")
}

pub const PALETTE: &str = "Palette";
pub const WINDOW: &str = "Window";
pub const SCALE: &str = "Frequency scale";
pub const LOG: &str = "Log";
pub const LINEAR: &str = "Linear";
pub const SHARP: &str = "Sharp lines";
pub const SHARP_HINT: &str = "Reassignment: puts energy where it really is";
pub const OUTPUT: &str = "Output";

pub fn clipped_runs(n: usize) -> String {
    match n {
        1 => "Clipped in 1 place".into(),
        n => format!("Clipped in {n} places"),
    }
}

pub fn channel(i: usize, of: usize) -> String {
    match (of, i) {
        (1, _) => "Mono".into(),
        (2, 0) => "Left".into(),
        (2, 1) => "Right".into(),
        _ => format!("Channel {}", i + 1),
    }
}

pub const STUDIO_TITLE: &str = "Record, edit and mix";
pub const STUDIO_HINT: &str =
    "Open a script (.xlsx, .csv), a project (.auri) or a sound; or start an empty project";
pub const NEW_PROJECT: &str = "New project";
pub const NEW_PROJECT_NAME: &str = "Project";
pub const PROJECT_CHANGED: &str =
    "The project was changed outside: this is what it says now. Undo goes back";
pub const NO_CLIP: &str = "No clip is chosen";
pub const PLACES_FROM_ONE: &str = "places are counted from 1";
pub const NOT_MASTER: &str = "the master can't do this: name a track";
pub const NOT_NOW: &str = "Stop first";
pub const ARM_FIRST: &str = "Arm a track first";
pub const NO_UNDO: &str = "nothing to undo";
pub const NO_REDO: &str = "nothing to redo";
pub const NO_SELECTION: &str = "nothing is selected";
pub const NOTHING_LEFT: &str = "nothing would be left of it";

pub fn effects_there(of: usize) -> String {
    match of {
        0 => "there are no effects".into(),
        1 => "there is 1 effect".into(),
        n => format!("there are {n} effects"),
    }
}

pub const TRACK: &str = "Track";
pub const TRACKS: &str = "Tracks";
pub const CLIP: &str = "Clip";
pub const REMOVE_TRACK: &str = "Remove the track";
pub fn remove_track(name: &str) -> String {
    format!("Remove “{name}”?")
}
/// What is on a track, that goes when it does.
pub fn goes_with_it((clips, markers): (usize, usize)) -> String {
    let some = |n: usize, one: &str| match n {
        1 => format!("1 {one}"),
        n => format!("{n} {one}s"),
    };
    match (clips, markers) {
        (0, 0) => "It is empty.".into(),
        _ => format!(
            "Its {} and {} go too. Undo brings them back.",
            some(clips, "clip"),
            some(markers, "marker")
        ),
    }
}
pub const PAN: &str = "Pan";
pub const PEAK: &str = "Peak";
pub const INSERTS: &str = "Inserts";
pub const FIND_EFFECT: &str = "Find an effect";
pub const NO_SUCH_EFFECT: &str = "No effect like that";
pub const NOT_ON_MASTER: &str = "Only on an audio track or a clip: it needs the whole sound";
pub const ADD_INSERT: &str = "+ Add an effect";
pub const PEAK_HINT: &str = "The loudest since it plays; click to start again";

/// `C`, `L 30`, `R 100`
pub fn panned(to: f32) -> String {
    match (to * 100.0).round() as i32 {
        0 => "C".into(),
        v if v < 0 => format!("L {}", -v),
        v => format!("R {v}"),
    }
}

/// A volume or a level, `−∞` under what a fader can say.
pub fn decibels(db: f32) -> String {
    match db {
        db if db <= auriscope::project::VOLUME.0 => "−∞".into(),
        db => format!("{db:.1}").replace('-', "−"),
    }
}
pub fn signed(db: f32) -> String {
    format!("{db:+.1}").replace('-', "−")
}
pub const ON: &str = "On";
pub const OFF: &str = "Off";
pub const EARLIER: &str = "Earlier in the list";
pub const STARTS: &str = "Starts at";
pub const MUTED: &str = "Mute";
pub const DUPLICATE: &str = "Duplicate";
pub const WHOLE: &str = "Whole recording";
pub const REMOVE: &str = "Remove";
pub const REMOVE_CLIP: &str = "Its recordings stay in the audio folder";
pub const RIPPLE_HINT: &str = "Ripple: a clip that gets longer moves the ones after it";
pub const IMPORT: &str = "Import";
pub const PLAY_CLIP: &str = "Play the clip";

pub const EXPORT: &str = "Export…";
pub const EXPORT_HINT: &str = "The tracks and markers you choose, in any format";
pub const EXPORT_TITLE: &str = "Export";
pub const EXPORT_GO: &str = "Export";
pub const EXPORTING_NOW: &str = "an export is still going";
pub const SHOW_FOLDER: &str = "Show folder";
pub const CHANNELS_OF: &str = "Channels";
pub const IS_MUTED: &str = "muted";
pub const APART: &str = "A file each";
pub const TOGETHER: &str = "Mixed in one";
pub const EXPORT_RANGE: &str = "Range";
pub const WHOLE_PROJECT: &str = "Whole project";
pub const FILES: &str = "Files";
pub const BY_ITSELF: &str = "Automatic";
pub const CHANNELS_HINT: &str = "Automatic: mono when left and right are the same, else stereo";
pub const NAME_HINT: &str = "With {marker}, {track} and {project} in it. Empty: by itself";
pub const ALL: &str = "All";
pub const BY_NAME: &str = "As each name says";
pub const QUALITY: &str = "Quality";
pub const BEST: &str = "Best";
pub const GOOD: &str = "Good";
pub const SMALL: &str = "Small files";
pub const AS_IS: &str = "As it is";
pub const LEVEL: &str = "Level";
pub const TO_LUFS: &str = "To a loudness";
pub const TO_PEAK: &str = "To a peak";
pub const LOUDNESS_TO: &str = "Loudness";
pub const PEAK_TO: &str = "Highest true peak";
pub const FADERS: &str = "Volume and pan";
pub const TAILS: &str = "Echo tails";
pub const NAME: &str = "Name";
pub const FOLDER: &str = "Folder";
pub const CHOOSE: &str = "Choose…";

pub const NEW_RATE: &str = "Sample rate of a new project";

/// At the top: the microphone and the sample rate.
pub fn audio(mic: &str, rate: u32) -> String {
    format!("{mic}  ·  {}", khz(rate))
}

/// 44100 is `44.1 kHz`.
pub fn khz(hz: u32) -> String {
    format!("{} kHz", f64::from(hz) / 1000.0)
}

/// Of a clip that is not at the project's rate.
pub fn own_rate(hz: u32) -> String {
    format!("{}k", f64::from(hz) / 1000.0)
}

pub fn project_rate(hz: u32) -> String {
    format!("Project ({hz})")
}

pub fn only(name: &str) -> String {
    format!("Only {name}")
}

pub fn and_more(n: usize) -> String {
    format!("and {n} more")
}

pub fn twice(name: &str) -> String {
    format!("Two files would be called {name}: put {{marker}} or {{track}} in the name")
}

pub fn files(n: usize) -> String {
    match n {
        0 => "Nothing to export yet".into(),
        1 => "1 file".into(),
        n => format!("{n} files"),
    }
}

pub fn exported(n: usize) -> String {
    format!("Exported: {}", files(n))
}

pub const MARKER: &str = "marker";
pub const ADD_MARKER: &str = "Marker";
pub const ADD_MARKER_HINT: &str =
    "Marks the selection, or the clip, with the name of a file: it is what gets exported";
pub const NOTHING_TO_TAKE: &str = "no lines are waiting to be imported";
pub const NO_MARKER: &str = "no marker is chosen";
pub const NO_SECTION: &str = "no section is chosen";
pub const SECTION_HERE: &str = "Add a section here";
pub const SECTION_LOOP: &str = "Loop the section";
pub const DELETE_SECTION: &str = "Delete the section";
pub const IN_SELECTION: &str = "In the selection";

pub const SETTINGS: &str = "Settings";
pub const OF_PROGRAM: &str = "Auriscope";
pub const OF_PROJECT: &str = "This project";
pub const AUDIO: &str = "Audio";
pub const AUDIO_SETTINGS: &str = "Audio settings";
pub const PLAYBACK: &str = "Playback and recording";
pub const NEW_PROJECTS: &str = "New projects";
pub const VERSION: &str = "Version";
pub const OUTPUT_DEVICE: &str = "Output";
pub const SYSTEM_OUTPUT: &str = "System output";
pub const TEST_OUTPUT_HINT: &str = "Plays a tone left, then right";
pub const MICROPHONE: &str = "Microphone";
pub const MIC_CHANNEL: &str = "Default input";
pub const MIC_LEVEL: &str = "Input level";
pub const MIC_LEVEL_HINT: &str = "Records 3 seconds and plays them back";
pub const TEST: &str = "Test";
pub const ON_STOP: &str = "On stop, the playhead";
pub const SOLO_SELECTED: &str = "Solo the selected track";
pub const HEAR: &str = "Hear other tracks while recording";
pub const PROJECTS_FOLDER: &str = "Folder";
pub const INSTRUMENTS_FOLDER: &str = "Instruments folder";
pub const CHANGE: &str = "Change…";
pub const USUAL: &str = "Default";
pub const PROJECT_RATE: &str = "Sample rate";
pub const PROJECT_RATE_AUDIO: &str = "Sample rate";
pub const PLACE: &str = "Location";
pub const PROJECT_OUT: &str = "Master output";
pub const OUT_STEREO: &str = "Stereo";
pub const OUT_MONO: &str = "Mono";
pub const PROJECT_RIPPLE: &str = "Ripple";
pub const LOOK_FOR_NEWER: &str = "Check for updates";
pub const THIS_VERSION: &str = "Version";
pub const OWN_FILES: &str = "Settings and presets";
pub const STOP_RETURNS: &str = "Returns";
pub const STOP_STAYS: &str = "Stays";
pub const STOP_RETURNS_HINT: &str = "On stop, the playhead returns to where it started";
pub const KEYS: &str = "Key commands";
pub const KEYS_HINT: &str = "Click a key to remove it, + to add one";
pub const KEYS_RESET: &str = "Reset all";
pub const KEY_RESET: &str = "Reset";
pub const FIND_KEY: &str = "Search";
pub const PRESS_KEYS: &str = "Press the keys… (Esc cancels)";
pub const ADD_KEY: &str = "Add a key";
pub const NO_TRACK: &str = "there is no track";
pub const NOTHING_COPIED: &str = "nothing was copied";

pub fn key_was(whose: &str) -> String {
    format!("That key was of “{whose}”")
}

pub fn with_key(what: &str, key: &str) -> String {
    format!("{what} ({key})")
}

pub fn or_open(key: &str) -> String {
    format!("or open one with {key}")
}
pub const TRACK_EDGE: &str = "Drag: taller or lower. Ctrl: all of them. Twice: as at first";

pub const MONO: &str = "Mono: it records one channel. Press for stereo";
pub const STEREO: &str = "Stereo: it records two channels. Press for mono";
pub const MASTER_MONO: &str = "What comes out is mono: left and right together. Press for stereo";
pub const MASTER_STEREO: &str = "What comes out is stereo. Press for mono";
pub const ADD_AUDIO: &str = "Audio track";
pub const ADD_SCRIPT: &str = "Lines from a script…";
pub const SCRIPT: &str = "Script";
pub const ADD_KIND: &str = "Add a track, or the lines of a script";
pub const ADD_GROUP: &str = "Group track";
pub const ADD_FOLDER: &str = "Folder";
pub const ADD_TRACK: &str = "Add track";
pub const RENAME: &str = "Rename";
pub const MAKE_MONO: &str = "Make it mono";
pub const MAKE_STEREO: &str = "Make it stereo";
pub const REFERENCES: &str = "Show references";
pub const MOVE_UP: &str = "Move up";
pub const MOVE_DOWN: &str = "Move down";
pub const REMOVE_ASKS: &str = "Remove…";
pub const SWITCHED_ON: &str = "On";
pub const CUT: &str = "Cut";
pub const COPY: &str = "Copy";
pub const SPLIT_HERE: &str = "Split here";
pub const MARKER_AROUND: &str = "Add a marker around it";
pub const DELETE: &str = "Delete";
pub const RECORD_HERE: &str = "Record here";
pub const TO_TRACK: &str = "Move to track";
pub const DELETE_MARKER: &str = "Delete the marker";
pub const PASTE_HERE: &str = "Paste here";
pub const MARKER_HERE: &str = "Add a marker here";
pub const MARKER_SELECTION: &str = "Add a marker around the selection";
pub const IMPORT_HERE: &str = "Import audio here…";
pub const GROUP: &str = "Group";
pub const INPUT: &str = "Input";
pub const INPUTS_FROM_ONE: &str = "The inputs are counted from 1";

/// `1 + 2`
fn numbers(inputs: &[usize]) -> String {
    let all: Vec<_> = inputs.iter().map(usize::to_string).collect();
    all.join(" + ")
}

pub fn inputs(all: &[usize]) -> String {
    match all {
        [one] => mic_input(*one),
        all => format!("Inputs {}", numbers(all)),
    }
}

/// `None`: the one the voice is in.
pub fn usual_inputs(all: Option<&[usize]>) -> String {
    match all {
        Some(all) => format!("Default: {}", numbers(all)),
        None => VOICE_INPUT.into(),
    }
}

pub fn no_such_input(track: &str, all: &[usize], has: usize) -> String {
    let has = match has {
        1 => "1 input".to_owned(),
        n => format!("{n} inputs"),
    };
    format!(
        "{track} records from {}, and the microphone has {has}",
        inputs(all).to_lowercase()
    )
}
pub const NEW_GROUP: &str = "New group";
pub const NEW_FOLDER: &str = "New folder";
pub const NO_FOLDER: &str = "In no folder";
pub const FOLDER_EMPTY: &str = "None yet. Drag tracks or sounds into it.";
pub const OPEN_FOLDER: &str = "Show the tracks in it";
pub const CLOSE_FOLDER: &str = "Hide the tracks in it";
pub const REMOVE_FOLDER_IS: &str = "The tracks in it stay. Undo brings it back.";
pub const NO_INPUT: &str = "Nothing yet. Choose this group as the output of a track.";
pub const REMOVE_GROUP_IS: &str =
    "Its tracks stay, and go to the group's own output instead. Undo brings it back.";
/// What became of a script that was imported.
pub fn lines_taken(of: &auriscope::project::Outcome) -> String {
    let count = |n: usize, what: &str| (n > 0).then(|| format!("{n} {what}"));
    let all = [
        count(of.new.len(), "new"),
        count(of.changed.len(), "changed"),
        count(of.same, "as before"),
        count(of.lost.len(), "with no reference where it says"),
    ];
    let all: Vec<_> = all.into_iter().flatten().collect();
    format!("Lines: {}", all.join(", "))
}

pub fn take_lines(name: &str) -> String {
    format!("Import {name}?")
}

pub fn script_written(name: &str) -> String {
    format!("Written: {name}")
}

pub const LINES_NEW: &str = "New";
pub const LINES_CHANGED: &str = "Changed: text, direction, seconds, reference or track";
pub const LINES_GONE: &str = "Not in this script. They stay";
pub const REFERENCES_LOST: &str = "References that are not where it says";
pub const LINES_KEPT: &str = "Recordings and names stay as they are. Undo puts it all back.";
pub const EXPORT_SCRIPT: &str = "Export";
pub const NO_TEXT: &str = "Write the line";
pub const NO_DIRECTION: &str = "Direction";
pub const NO_SECONDS: &str = "Seconds";

pub fn heard_as_one(track: &str) -> String {
    format!("{track} is mono: the two channels are heard as one")
}

pub fn records_here(key: &str) -> String {
    format!("{key} records here")
}

pub const HISTORY: &str = "History";
pub const HISTORY_TIP: &str = "Versions and backups of the project";
pub const HISTORY_HINT: &str = "Versions stay for good. Backups are made by themselves while you work, and the older ones are thinned out. Going back can be undone.";
pub const SAVE_VERSION: &str = "Save version";
pub const VERSION_NOTE: &str = "A note, if you like: before the client's changes";
pub const GO_BACK: &str = "Go back to it";
pub const AS_OPENED: &str = "As it was opened";
pub const WHILE_WORKING: &str = "While working";
pub const BEFORE_LINES: &str = "Before the lines of a script";
pub const BEFORE_REMOVING: &str = "Before a track was removed";
pub const BEFORE_BACK: &str = "Before going back";
pub const NOT_MINE: &str = "Here, when another program changed the project";

pub fn version_kept(name: &str) -> String {
    format!("Kept: {name}")
}

pub const CANCEL: &str = "Cancel";

pub fn cannot_open(why: &str) -> String {
    format!("Can't be opened: {why}")
}

pub fn no_plugins(folder: &std::path::Path) -> String {
    format!(
        "No instruments yet. VST3 plugins go in {}",
        folder.display()
    )
}
