//! The key commands. What each does and the keys it has at first, which are
//! Cubase's where Cubase has the same thing, are in one table here. In the
//! person's `keys.json` there is only what they changed: a newer version can
//! bring other keys, and theirs stay.

use std::collections::BTreeMap;
use std::sync::{LazyLock, RwLock};

use gpui_kit::OperatingSystem;
use gpui_kit::{
    Action, App, Global, KeyBinding, KeyBindingContextPredicate, Keystroke, SharedString,
};

use auriscope::project::{self, MASTER};

use crate::control::{self, Command, Page, Part};
use crate::suite::Suite;
use crate::window::CONTEXT;
use crate::{prefs, stage, text};

/// A key was pressed that has this command, by its `id`.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = auriscope, no_json)]
pub struct Press {
    pub id: &'static str,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Group {
    Transport,
    Markers,
    Edit,
    Tracks,
    Zoom,
    Tools,
    File,
}

impl Group {
    pub const ALL: [Self; 7] = [
        Self::Transport,
        Self::Markers,
        Self::Edit,
        Self::Tracks,
        Self::Zoom,
        Self::Tools,
        Self::File,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Transport => "Transport",
            Self::Markers => "Markers and lines",
            Self::Edit => "Edit",
            Self::Tracks => "Tracks",
            Self::Zoom => "Zoom",
            Self::Tools => "Tools",
            Self::File => "File",
        }
    }
}

/// What a key asks for.
pub enum Does {
    Run(Command),
    /// Asks which file.
    Open,
    /// Asks which sounds.
    Import,
    Nothing,
}

pub struct Shortcut {
    /// In the file and on the command line.
    pub id: &'static str,
    pub group: Group,
    pub name: &'static str,
    /// `secondary` is Ctrl, and Cmd on a Mac.
    keys: &'static [&'static str],
}

const fn key(
    group: Group,
    id: &'static str,
    name: &'static str,
    keys: &'static [&'static str],
) -> Shortcut {
    Shortcut {
        id,
        group,
        name,
        keys,
    }
}

pub const ALL: &[Shortcut] = {
    use Group::*;
    &[
        key(Transport, "play", "Play, stop", &["space"]),
        key(Transport, "stop", "Stop", &["0"]),
        key(Transport, "record", "Record, stop recording", &["r", "*"]),
        key(Transport, "record_again", "Record another take", &[]),
        key(
            Transport,
            "play_clip",
            "Play the clip by itself",
            &["shift-space"],
        ),
        key(
            Transport,
            "play_dry",
            "Play the clip without effects",
            &["o"],
        ),
        key(
            Transport,
            "play_reference",
            "Play the reference of the line",
            &["shift-r"],
        ),
        key(Transport, "loop", "Loop", &["/"]),
        key(Transport, "metronome", "Metronome", &["c"]),
        key(
            Transport,
            "stop_returns",
            "On stop: back to where it started, or stay",
            &[],
        ),
        key(
            Tracks,
            "solo_selected",
            "Solo the selected track, always",
            &[],
        ),
        key(Transport, "to_start", "To the start", &["home", ","]),
        key(Transport, "to_end", "To the end", &["end"]),
        key(
            Transport,
            "to_selection",
            "To the start of the selection or clip",
            &["l"],
        ),
        key(Transport, "back", "Back a little", &["left", "-"]),
        key(Transport, "forward", "Forward a little", &["right", "+"]),
        key(
            Transport,
            "escape",
            "Drop the selection, close what is open",
            &["escape"],
        ),
        key(Markers, "add_marker", "Add a marker", &["insert"]),
        key(Markers, "add_section", "Add a section", &[]),
        key(Markers, "previous_section", "The section before", &[]),
        key(Markers, "next_section", "The next section", &[]),
        key(
            Markers,
            "previous_marker",
            "The marker or line before",
            &["up", "shift-b"],
        ),
        key(
            Markers,
            "next_marker",
            "The marker or line after",
            &["down", "shift-n"],
        ),
        key(Markers, "script_window", "Script Recorder", &[]),
        key(Edit, "undo", "Undo", &["secondary-z"]),
        key(Edit, "redo", "Redo", &["secondary-shift-z", "secondary-y"]),
        key(Edit, "cut", "Cut", &["secondary-x"]),
        key(Edit, "copy", "Copy", &["secondary-c"]),
        key(Edit, "paste", "Paste at the playhead", &["secondary-v"]),
        key(Edit, "delete", "Delete", &["delete", "backspace"]),
        key(
            Edit,
            "delete_time",
            "Delete, and close the gap",
            &["shift-delete"],
        ),
        key(Edit, "duplicate", "Duplicate the clip", &["secondary-d"]),
        key(Edit, "split", "Split at the playhead", &["alt-x"]),
        key(Edit, "join", "Join the pieces", &[]),
        key(Edit, "crop", "Keep only the selection", &[]),
        key(Edit, "trim", "Trim silence", &[]),
        key(Edit, "pauses", "Remove pauses", &[]),
        key(Edit, "mute_clip", "Mute the clip", &["shift-m"]),
        key(Edit, "previous_clip", "The clip before", &["b"]),
        key(Edit, "next_clip", "The clip after", &["n"]),
        key(Edit, "snap", "Snap", &["j"]),
        key(Edit, "ripple", "Ripple", &[]),
        key(Tracks, "add_track", "Add a track", &["t"]),
        key(Tracks, "add_folder", "Add a folder", &[]),
        key(Tracks, "mute_track", "Mute the track", &["m"]),
        key(Tracks, "solo_track", "Solo the track", &["s"]),
        key(Tracks, "track_effects", "The track's effects on, off", &[]),
        key(Zoom, "zoom_in", "Closer", &["h"]),
        key(Zoom, "zoom_out", "Further", &["g"]),
        key(Zoom, "zoom_all", "Everything", &["shift-f", "f"]),
        key(Zoom, "zoom_selection", "The selection", &["alt-s"]),
        key(Zoom, "zoom_clip", "The clip", &["shift-e"]),
        key(
            Zoom,
            "tracks_taller",
            "Taller tracks",
            &["shift-h", "secondary-down"],
        ),
        key(
            Zoom,
            "tracks_lower",
            "Lower tracks",
            &["shift-g", "secondary-up"],
        ),
        key(
            Zoom,
            "track_alone",
            "The chosen track tall, the others low",
            &["z"],
        ),
        key(Tools, "inspector", "Inspector", &[]),
        key(Tools, "tool_move", "Move", &["1"]),
        key(Tools, "tool_select", "Select", &["2"]),
        key(Tools, "tool_split", "Split", &["3"]),
        key(File, "open", "Open", &["secondary-o"]),
        key(File, "save", "Save now", &["secondary-s"]),
        key(File, "save_version", "Save a version", &["secondary-alt-s"]),
        key(File, "history", "History", &[]),
        key(Transport, "performance", "Performance", &[]),
        key(File, "close", "Close the project", &["secondary-w"]),
        key(File, "import", "Import sounds", &[]),
        key(File, "export", "Export", &["secondary-e"]),
        key(File, "settings", "Settings", &["secondary-,"]),
    ]
};

/// What there is to do for one, as things are now.
pub fn does(id: &str, suite: &Suite, cx: &App) -> Does {
    use Command::*;
    let (p, s) = (suite.player.read(cx), suite.studio.read(cx));
    let studio = p.part == Part::Studio;
    let line = |which: &str| Marker {
        which: which.into(),
    };
    let clip = |which: &str| Clip {
        which: which.into(),
    };
    let show = |(from, to): (f64, f64)| View { from, to };
    let by = if studio { 0.1 } else { 1.0 };
    let bounds = s.clip().map(|c| (c.start(), c.end()));
    let chosen = match studio {
        true => s.selection.or(bounds),
        false => p.selection.map(|(a, b)| (a / p.rate(), b / p.rate())),
    };
    // With the master chosen it is the one these are about.
    let master = s.rack == project::Rack::Master;
    let channel = match master {
        true => s.project().map(|p| &p.master),
        false => s.track_now(),
    };
    let command = match id {
        // Of both parts.
        "open" => return Does::Open,
        "play" => Some(Toggle),
        "stop" => Some(Pause),
        "loop" => Some(Loop {
            on: if studio { s.loop_next() } else { !p.looping },
        }),
        "to_start" => Some(Seek { at: 0.0 }),
        "to_end" => Some(Seek {
            at: if studio {
                s.total
            } else {
                p.total() / p.rate()
            },
        }),
        "to_selection" => chosen.map(|(at, _)| Seek { at }),
        "back" | "forward" if studio && s.snaps().is_some() => s.snaps().map(|tempo| Seek {
            at: match id {
                "back" => tempo.previous(s.head).max(0.0),
                _ => tempo.next(s.head),
            },
        }),
        "back" => Some(Nudge { by: -by }),
        "forward" => Some(Nudge { by }),
        "escape" if p.settings.is_some() => Some(Settings { page: None }),
        "escape" => Some(if studio { Escape } else { Unselect }),
        "zoom_in" => Some(Zoom { by: 1.0 / 1.4 }),
        "zoom_out" => Some(Zoom { by: 1.4 }),
        "zoom_all" => Some(Fit),
        "zoom_selection" => chosen.map(show),
        "settings" => Some(Settings {
            page: p.settings.is_none().then_some(Page::Audio),
        }),
        // The Player has none of the others: there the keys do nothing.
        _ if !studio => None,
        "import" => return Does::Import,
        "record" => Some(stage::start_or_stop(s.recording())),
        "record_again" => Some(Record { again: true }),
        "play_clip" => Some(PlayClip { which: None }),
        "play_dry" => Some(PlayDry),
        "play_reference" => {
            let of = s.project().zip(s.mark).and_then(|(p, m)| p.reference(m));
            of.map(|name| PlayClip { which: Some(name) })
        }
        "solo_selected" => Some(SoloSelected {
            on: !s.prefs.solo_selected,
        }),
        "stop_returns" => Some(StopReturns {
            on: !s.prefs.stop_returns,
        }),
        "add_marker" => Some(AddMarker { name: None }),
        "add_section" => Some(AddSection {
            name: None,
            at: None,
        }),
        "previous_section" => Some(Section {
            which: "previous".into(),
        }),
        "next_section" => Some(Section {
            which: "next".into(),
        }),
        "previous_marker" => Some(line("previous")),
        "next_marker" => Some(line("next")),
        "inspector" => Some(Inspector { on: !s.inspects() }),
        "script_window" => Some(ScriptPanel { on: !s.script_open }),
        "undo" => Some(Undo),
        "redo" => Some(Redo),
        "cut" => Some(Copy { cut: true }),
        "copy" => Some(Copy { cut: false }),
        "paste" => Some(Paste),
        "delete" => Some(Silence),
        "delete_time" => Some(Cut),
        "duplicate" => Some(Duplicate),
        "split" => Some(Split),
        "join" => Some(Join),
        "crop" => Some(Crop),
        "trim" => Some(Trim),
        "pauses" => Some(Pauses),
        "mute_clip" => s.sheet().map(|c| MuteClip { on: !c.mute }),
        "previous_clip" => Some(clip("previous")),
        "next_clip" => Some(clip("next")),
        "snap" => Some(Snap { on: !s.snap }),
        "metronome" => Some(Metronome { on: !s.metronome }),
        "ripple" => s.project().map(|p| Ripple { on: !p.ripple }),
        "add_track" => Some(AddTrack {
            name: None,
            stereo: false,
        }),
        "add_folder" => Some(AddFolder {
            name: None,
            of: None,
        }),
        "mute_track" => channel.map(|t| MuteTrack {
            on: !t.mute,
            track: master.then(|| MASTER.into()),
        }),
        "solo_track" => channel.map(|t| Solo {
            on: !t.solo,
            track: master.then(|| MASTER.into()),
        }),
        "track_effects" => channel.map(|t| TrackEffects {
            on: !t.effects_on,
            track: master.then(|| MASTER.into()),
        }),
        "zoom_clip" => bounds.map(show),
        "tracks_taller" => Some(TracksTaller { by: 1.25 }),
        "tracks_lower" => Some(TracksTaller { by: 0.8 }),
        "track_alone" => Some(TrackAlone),
        "tool_move" => Some(Tool {
            name: control::Tool::Move,
        }),
        "tool_select" => Some(Tool {
            name: control::Tool::Select,
        }),
        "tool_split" => Some(Tool {
            name: control::Tool::Split,
        }),
        "save" => Some(Save),
        "save_version" => Some(SaveVersion {
            note: String::new(),
        }),
        "performance" => Some(LoadPanel { on: !s.load_open }),
        "history" => Some(HistoryPanel {
            on: !s.history_open,
        }),
        "close" => Some(Close),
        "export" => Some(ExportPanel { on: !s.export_open }),
        _ => None,
    };
    command.map_or(Does::Nothing, Does::Run)
}

/// Whether it works from the window of an effect or of the script too: there
/// nothing is cut or deleted that is not in sight.
pub fn beside(id: &str) -> bool {
    find(id).is_some_and(|s| matches!(s.group, Group::Transport | Group::Markers))
        || matches!(id, "undo" | "redo" | "save")
}

fn find(id: &str) -> Option<&'static Shortcut> {
    ALL.iter().find(|s| s.id == id)
}

// ---- whose keys -----------------------------------------------------------------

const OS: OperatingSystem = if cfg!(target_os = "macos") {
    OperatingSystem::Mac
} else if cfg!(windows) {
    OperatingSystem::Windows
} else {
    OperatingSystem::Linux
};

const FILE: &str = "keys.json";

/// What the person changed: a command, and all the keys it has now.
#[derive(Debug, Clone, Default, PartialEq)]
struct Mine(BTreeMap<String, Vec<String>>);

static MINE: LazyLock<RwLock<Mine>> = LazyLock::new(|| {
    let read: BTreeMap<String, Vec<String>> = prefs::read(FILE);
    let good = |keys: Vec<String>| keys.iter().filter_map(|k| plain(k)).collect();
    RwLock::new(Mine(
        read.into_iter().map(|(id, k)| (id, good(k))).collect(),
    ))
});

/// One way to write a key, whoever wrote it. `None`: it is not one.
fn plain(key: &str) -> Option<String> {
    let k = Keystroke::parse_with_os(key.trim(), OS).ok()?;
    (!k.is_modifier_key()).then(|| k.unparse(OS))
}

impl Mine {
    /// The keys of one: the person's; else the usual ones, but those that the
    /// person gave to another.
    fn of(&self, s: &Shortcut) -> Vec<String> {
        if let Some(keys) = self.0.get(s.id) {
            return keys.clone();
        }
        let taken = |k: &String| self.0.values().any(|all| all.contains(k));
        let usual = s.keys.iter().filter_map(|k| plain(k));
        usual.filter(|k| !taken(k)).collect()
    }

    fn whose(&self, key: &str) -> Option<&'static Shortcut> {
        let has = |s: &&Shortcut| self.of(s).iter().any(|k| k == key);
        ALL.iter().find(has)
    }

    /// Gives a command its keys, and takes them from the others. The names of
    /// those that had them.
    fn set(&mut self, id: &'static str, keys: Vec<String>) -> Vec<&'static str> {
        let had = keys.iter().filter_map(|k| self.whose(k));
        let mut had: Vec<_> = had.filter(|s| s.id != id).map(|s| s.name).collect();
        had.dedup();
        for (of, all) in &mut self.0 {
            if of != id {
                all.retain(|k| !keys.contains(k));
            }
        }
        self.0.remove(id);
        if find(id).is_some_and(|s| self.of(s) != keys) {
            self.0.insert(id.into(), keys);
        }
        had
    }
}

fn mine() -> Mine {
    MINE.read().unwrap_or_else(|e| e.into_inner()).clone()
}

fn change<T>(cx: &mut App, how: impl FnOnce(&mut Mine) -> T) -> T {
    let mut mine = mine();
    let done = how(&mut mine);
    prefs::write(FILE, &mine.0);
    *MINE.write().unwrap_or_else(|e| e.into_inner()) = mine;
    bind(cx);
    cx.refresh_windows();
    done
}

pub fn of(id: &str) -> Vec<String> {
    find(id).map(|s| mine().of(s)).unwrap_or_default()
}

/// Every command with its keys.
pub fn all() -> BTreeMap<&'static str, Vec<String>> {
    let mine = mine();
    ALL.iter().map(|s| (s.id, mine.of(s))).collect()
}

pub fn changed(id: &str) -> bool {
    mine().0.contains_key(id)
}

pub fn any_changed() -> bool {
    !mine().0.is_empty()
}

/// Another key for a command. The names of those that had it.
pub fn add(id: &'static str, key: &Keystroke, cx: &mut App) -> Vec<&'static str> {
    let Some(key) = plain(&key.unparse(OS)) else {
        return Vec::new();
    };
    let mut keys = of(id);
    if !keys.contains(&key) {
        keys.push(key);
    }
    change(cx, |m| m.set(id, keys))
}

pub fn take_away(id: &'static str, key: &str, cx: &mut App) {
    let mut keys = of(id);
    keys.retain(|k| k != key);
    change(cx, |m| m.set(id, keys));
}

/// As they were at first: of one, or all of them.
pub fn reset(id: Option<&str>, cx: &mut App) {
    change(cx, |m| match id {
        Some(id) => drop(m.0.remove(id)),
        None => m.0.clear(),
    });
}

/// From the command line: `h,ctrl-+`, `none` or `default`.
pub fn written(id: &str, keys: &str, cx: &mut App) -> Result<(), String> {
    if id == "all" && keys == "default" {
        reset(None, cx);
        return Ok(());
    }
    let s = find(id).ok_or_else(|| format!("{id}: no command is called that"))?;
    if keys == "default" {
        reset(Some(id), cx);
        return Ok(());
    }
    // A comma by itself is a key too.
    let words = match keys {
        "none" => Vec::new(),
        "," => vec![","],
        _ => keys.split_whitespace().collect(),
    };
    let read = |k: &str| plain(k).ok_or_else(|| format!("{k}: not a key"));
    let keys = words.into_iter().map(read).collect::<Result<Vec<_>, _>>()?;
    change(cx, |m| m.set(s.id, keys));
    Ok(())
}

// ---- in the program -------------------------------------------------------------

/// Those of the lists, menus and text fields, which are not ours to change.
struct Others(Vec<KeyBinding>);

impl Global for Others {}

pub fn bind(cx: &mut App) {
    if !cx.has_global::<Others>() {
        let all = cx.key_bindings().borrow().bindings().cloned().collect();
        cx.set_global(Others(all));
    }
    let others = cx.global::<Others>().0.clone();
    cx.clear_key_bindings();
    cx.bind_keys(others);
    // Not while a name is being typed.
    let place = format!("{CONTEXT} && !Input");
    let Ok(place) = KeyBindingContextPredicate::parse(&place) else {
        return;
    };
    let place = std::rc::Rc::new(place);
    let mine = mine();
    let mut ours = Vec::new();
    for s in ALL {
        for key in mine.of(s) {
            let press = Box::new(Press { id: s.id });
            match KeyBinding::load(&key, press, Some(place.clone()), false, None, cx) {
                Ok(b) => ours.push(b),
                Err(e) => log::warn!("{}: {e}", s.id),
            }
        }
    }
    cx.bind_keys(ours);
}

/// As it is written on a button: `Ctrl+Shift+Z`.
pub fn shown(key: &str) -> String {
    let Ok(k) = Keystroke::parse_with_os(key, OS) else {
        return key.to_owned();
    };
    let mac = cfg!(target_os = "macos");
    let m = k.modifiers;
    let held = [
        (m.control, "Ctrl"),
        (m.alt, if mac { "Option" } else { "Alt" }),
        (m.shift, "Shift"),
        (m.platform, if mac { "Cmd" } else { "Super" }),
    ];
    let name = match k.key.as_str() {
        "left" => "←".into(),
        "right" => "→".into(),
        "up" => "↑".into(),
        "down" => "↓".into(),
        "delete" => "Del".into(),
        "escape" => "Esc".into(),
        "pageup" => "Page Up".into(),
        "pagedown" => "Page Down".into(),
        other => {
            let mut letters = other.chars();
            let first = letters.next().into_iter().flat_map(char::to_uppercase);
            first.chain(letters).collect::<String>()
        }
    };
    let held = held.into_iter().filter(|h| h.0).map(|h| h.1.to_owned());
    held.chain([name]).collect::<Vec<_>>().join("+")
}

/// The first key of a command, to put on its button.
pub fn first(id: &str) -> Option<SharedString> {
    of(id).first().map(|k| shown(k).into())
}

/// What a button does, with its key.
pub fn tip(what: &str, id: &str) -> SharedString {
    match first(id) {
        Some(key) => text::with_key(what, &key).into(),
        None => what.to_owned().into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(all: &[&str]) -> Vec<String> {
        all.iter().filter_map(|k| plain(k)).collect()
    }

    #[test]
    fn no_key_is_of_two() {
        let mut seen = BTreeMap::new();
        for s in ALL {
            assert_eq!(keys(s.keys).len(), s.keys.len(), "{}", s.id);
            for k in keys(s.keys) {
                assert_eq!(seen.insert(k.clone(), s.id), None, "{k}");
            }
        }
        let ids: std::collections::BTreeSet<_> = ALL.iter().map(|s| s.id).collect();
        assert_eq!(ids.len(), ALL.len());
    }

    #[test]
    fn a_key_goes_from_one_to_the_other_and_back() {
        let (split, solo) = (find("split").unwrap(), find("solo_track").unwrap());
        let mut m = Mine::default();
        assert_eq!(m.set("split", keys(&["s", "alt-x"])), [solo.name]);
        assert_eq!(m.of(split), keys(&["s", "alt-x"]));
        assert!(m.of(solo).is_empty());
        // Only what is different is kept.
        assert_eq!(m.0.len(), 1);
        // Away from one the person had given it to.
        m.set("join", keys(&["s"]));
        assert_eq!(m.of(split), keys(&["alt-x"]));
        m.set("join", Vec::new());
        assert_eq!(m.of(solo), keys(&["s"]));
        m.set("split", keys(&["alt-x"]));
        assert_eq!(m, Mine::default());
    }

    #[test]
    fn as_it_is_written() {
        assert_eq!(shown("ctrl-shift-z"), "Ctrl+Shift+Z");
        assert_eq!(shown("shift-space"), "Shift+Space");
        assert_eq!(shown("-"), "-");
        assert_eq!(plain("Shift-Ctrl-Z"), plain("ctrl-shift-z"));
        assert_eq!(plain("ctrl"), None);
    }
}
