//! Every word the window shows, in one place, so that translating it later is
//! a matter of this file and not of the views.

pub const APP: &str = "Auriscope";
pub const PLAYER: &str = "Player";
pub const STUDIO: &str = "Studio";

pub const OPEN: &str = "Open";
pub const EMPTY_TITLE: &str = "Drop a sound here";
pub const EMPTY_HINT: &str = "or open one with Ctrl+O";
pub const STUDIO_TITLE: &str = "Record and edit";
pub const STUDIO_HINT: &str =
    "Open a script (.xlsx, .csv), a project (.auri) or a sound; or start recording";
pub const OPEN_SCRIPT: &str = "Open…";
pub const NEW_RECORDING: &str = "New recording";
pub const SAVE_TEMPLATE: &str = "Save a script template…";
pub const RECENT: &str = "Recent";
pub const TEMPLATE_NAME: &str = "Voice lines.xlsx";

pub const OPENING: &str = "Opening";
pub const SCRIPT_CHANGED: &str = "The script changed: the list follows it";
pub const ALL_DONE: &str = "Everything is recorded";
pub const NO_RECORDING: &str = "Nothing is recorded here yet";
pub const NO_PAUSES: &str = "No long pauses in it";
pub const MIC_GONE: &str = "The microphone was unplugged";
pub const NOTHING_OPEN: &str = "nothing is open in the Studio";
pub const NO_DIALOG: &str = "The window to choose a file did not open";
pub const NO_MIC: &str = "No microphone";
pub const NEW_LINE: &str = "New recording";
pub const NO_REFERENCE: &str = "The reference is not there";
pub const EFFECT_IN_SCRIPT: &str = "the effects come from the script: change them there";
pub const NOTHING_KEPT: &str = "nothing is kept yet";
pub const RECORDING_NOW: &str = "it is recording: stop first";
pub const ONLY_PLAYER: &str = "only the Player does this: `show player` first";
pub const ONLY_STUDIO: &str = "only the Studio does this: `show studio` first";

pub const MOVE: &str = "Move";
pub const SELECT: &str = "Select";
pub const SPLIT: &str = "Split";
pub const PAUSES: &str = "Remove pauses";
pub const SNAP: &str = "Snap";
pub const UNDO: &str = "Undo (Ctrl+Z)";
pub const REDO: &str = "Redo (Ctrl+Shift+Z)";
pub const CLOSER: &str = "Closer (+)";
pub const FURTHER: &str = "Further (−)";
pub const TRIM: &str = "Reset the cut";
pub const TRIM_HINT: &str = "Back to the automatic cut around the voice";
pub const SCRIPT: &str = "Script";
pub const EXPORT: &str = "Export markers…";
pub const EXPORT_HINT: &str = "One file for each marker, with its name and effect";
pub const CLOSE: &str = "Close";
pub const REFERENCE: &str = "Reference";
pub const REFERENCE_FIRST: &str = "Before recording";
pub const REFERENCE_FIRST_HINT: &str = "R plays the reference first, then records";
pub const NO_EFFECT: &str = "No effect";
pub const RENAME: &str = "Rename";
pub const REMOVE: &str = "Remove the marker";
pub const RECORD_NOW: &str = "Record now";
pub const STOP: &str = "Stop";
pub const PLAY_ALL: &str = "Play everything from here (Shift+Space)";
pub const LOOP_MARKER: &str = "Loop marker (L)";
pub const SKIP: &str = "Skip";
pub const RECORD_AGAIN: &str = "Record again";
pub const KEEP: &str = "Keep and next";
pub const MARKER: &str = "Add marker";
pub const PREVIOUS_TAKE: &str = "Previous take";
pub const NEXT_TAKE: &str = "Next take";
pub const SYSTEM_MIC: &str = "System microphone";
pub const VOICE_INPUT: &str = "The input the voice is in";
pub const MIC_TEST: &str = "Test: speak for 3 seconds";
pub const TESTING: &str = "Speak: you will hear it in a moment";
pub const LISTEN: &str = "Listen: it records right after";
pub const END_HERE: &str = "End here";

pub fn mic_input(n: usize) -> String {
    format!("Input {n}")
}

pub fn recording(name: &str) -> String {
    format!("Recording {name}")
}

pub fn take(n: usize, of: usize) -> String {
    format!("Take {n} of {of}")
}

pub fn done(n: usize, of: usize) -> String {
    format!("{n} of {of}")
}

pub fn effect(name: &str) -> String {
    format!("Effect: {name}")
}

pub fn exported(done: usize, left: usize) -> String {
    let files = match done {
        1 => "1 file".into(),
        n => format!("{n} files"),
    };
    match left {
        0 => format!("{files} in the export folder"),
        n => format!("{files} in the export folder; {n} recorded but not kept yet"),
    }
}

pub fn template_saved(name: &str) -> String {
    format!("{name}: fill it in, save it, then open it here")
}

/// `1.2 to 2.4 s`; `about` when nobody asked for it.
pub fn length(min: Option<f64>, max: Option<f64>, guess: Option<f64>) -> Option<String> {
    Some(match (min, max, guess) {
        (Some(a), Some(b), _) => format!("{a:.1} to {b:.1} s"),
        (Some(a), None, _) => format!("at least {a:.1} s"),
        (None, Some(b), _) => format!("up to {b:.1} s"),
        (None, None, Some(g)) => format!("about {g:.1} s"),
        _ => return None,
    })
}

pub const EFFECTS: &str = "Effects";
pub const EFFECTS_ON: &str = "On";
pub const EFFECTS_OFF: &str = "Original";
pub const PRESETS: &str = "Presets";
pub const NONE: &str = "None";
pub const ADD_EFFECT: &str = "Add an effect";
pub const REMOVE_EFFECT: &str = "Remove";
pub const SAVE_PRESET: &str = "Save preset…";
pub const SAVE_SOUND: &str = "Save sound…";
pub const PICTURE: &str = "Save a picture of the view";
pub const LISTEN_TO: &str = "Listen to";
pub const ALL_CHANNELS: &str = "All";
pub const SAVED: &str = "Saved";

pub fn newer(version: &str) -> String {
    format!("Auriscope {version} is out")
}

pub const TO_START: &str = "Back to the start (Home)";
pub const PLAY: &str = "Play or pause (Space)";
pub const LOOP: &str = "Loop (L)";
pub const FIT: &str = "Show everything (F)";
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
