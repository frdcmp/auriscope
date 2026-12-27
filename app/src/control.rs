//! What can be asked of the window, and what it answers.
//!
//! Buttons, keys and programs outside all send the same [`Command`]s, so
//! whatever a person can do here an agent can do too. From outside they come
//! by a door only this user can open: `auriscope ctl seek 1.5`.

use std::path::PathBuf;

use anyhow::{Context as _, Result, bail};
use auriscope::session::{Problem, Status};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    Player,
    Studio,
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
    Loop {
        on: bool,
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
    /// Effects on what is open in the Player: a preset's name, or a file.
    /// Empty: none.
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
    SwitchEffect {
        number: usize,
        on: bool,
    },
    Knob {
        number: usize,
        key: String,
        value: f64,
    },
    /// The effects as they are, as a preset of one's own.
    SavePreset {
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
    /// A project without a script, empty.
    NewRecording,
    Close,
    /// A spreadsheet to fill in.
    Template {
        path: PathBuf,
    },
    /// Starts, or stops. `again`: a new take of the same line, also where
    /// there is no script.
    Record {
        #[serde(default)]
        again: bool,
    },
    PlayAll,
    /// Without its effects.
    PlayDry,
    Escape,
    /// Hears the line's reference.
    Reference,
    /// Whether it is heard before each recording.
    ReferenceFirst {
        on: bool,
    },
    /// Keeps the take, and goes to the next line to do.
    Keep,
    Skip,
    /// A line's file, its number from 1, `next` or `previous`.
    Line {
        which: String,
    },
    Take {
        number: usize,
    },
    /// The line's effects, when no script says them.
    Effect {
        name: String,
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
    ScriptPanel {
        on: bool,
    },
    Undo,
    Redo,
    /// Cuts the marker's sound at the playhead.
    Split,
    /// Joins a piece to the next.
    Join,
    /// Takes the selection out, or the chosen piece, and closes the hole.
    Cut,
    /// The same, leaving silence.
    Mute,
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
    /// Makes two markers of one, at the playhead.
    Marker,
    Rename {
        name: String,
    },
    /// Takes the marker out; its recordings stay on disk.
    Remove,
    /// Shows the finished files, one for each marker.
    Export,
    /// Nothing but the answer.
    State,
}

/// A line of the script, and its marker.
#[derive(Debug, Clone, Serialize)]
pub struct LineState {
    pub file: String,
    pub text: String,
    pub status: Status,
    pub takes: usize,
    /// The one on the track, from 1.
    pub take: Option<usize>,
    /// Where it is on the track.
    pub marker: Option<(f64, f64)>,
    pub voice_secs: Option<f64>,
    pub problems: Vec<Problem>,
    /// Its finished file.
    pub exported: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StudioState {
    pub project: PathBuf,
    /// The spreadsheet it follows.
    pub script: Option<PathBuf>,
    pub line: String,
    /// idle, playing, reference, recording or testing.
    pub phase: &'static str,
    pub at: f64,
    pub selection: Option<(f64, f64)>,
    pub view: (f64, f64),
    pub looping: bool,
    pub reference_first: bool,
    pub microphone: Option<String>,
    pub complete: bool,
    pub busy: Option<String>,
    pub error: Option<String>,
    pub lines: Vec<LineState>,
}

#[derive(Debug, Clone, Serialize)]
pub struct State {
    pub part: Part,
    pub panel: Panel,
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
    pub spectrum: bool,
    /// What is being worked out, if anything.
    pub busy: Option<String>,
    pub integrated_lufs: Option<f32>,
    pub true_peak_dbtp: Option<f32>,
    pub underruns: u32,
    pub channel: Option<usize>,
    pub preset: String,
    pub effects_on: bool,
    pub error: Option<String>,
    /// What is open in the Studio.
    pub studio: Option<StudioState>,
}

pub const HELP: &str = "\
Control the open Auriscope window; it answers with its state, as JSON

  open FILE            play | pause | toggle      seek SECONDS
  nudge SECONDS        select FROM TO             unselect
  loop on|off          view FROM TO               zoom FACTOR
  fit                  gain DB                    palette NAME
  window SIZE          log_scale on|off           sharp on|off
  spectrum on|off      show player|studio         channel N|all
  panel overview|levels|file|effects|view         state
  preset NAME|none     effects_on on|off          add_effect KIND
  remove_effect N      switch_effect N on|off     knob N KEY VALUE
  save_preset FILE     save_sound FILE            picture FILE.png

In the Studio (open a .xlsx, .csv or .auri; or `show studio`, then a sound)

  new_recording        close                      template FILE.xlsx
  record [again]       keep                       skip
  play_all             play_dry                   escape
  reference            reference_first on|off     line FILE|N|next|previous
  take N               effect NAME|none           mic NAME|default
  mic_channel N|auto   mic_test                   tool move|select|split
  snap on|off          script_panel on|off        undo | redo
  split | join         cut | mute | crop          pauses | trim | whole
  volume DB            marker                     rename FILE
  remove               export

`record` starts, and stops when it is recording. A picture or a sound that is
being opened is there when `busy` is null again.";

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
    let named = || -> Result<String> {
        Ok(match word(1)? {
            "none" => String::new(),
            name => name.into(),
        })
    };
    let Some(name) = words.first() else {
        bail!("{HELP}");
    };
    Ok(match name.as_str() {
        "open" => Command::Open {
            path: std::path::absolute(word(1)?)?,
        },
        "play" => Command::Play,
        "pause" => Command::Pause,
        "toggle" => Command::Toggle,
        "seek" => Command::Seek { at: num(1)? },
        "nudge" => Command::Nudge { by: num(1)? },
        "select" => Command::Select {
            from: num(1)?,
            to: num(2)?,
        },
        "unselect" => Command::Unselect,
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
        "preset" => Command::Preset { name: named()? },
        "effects_on" => Command::EffectsOn { on: on(1)? },
        "add_effect" => Command::AddEffect {
            kind: word(1)?.into(),
        },
        "remove_effect" => Command::RemoveEffect { number: count(1)? },
        "switch_effect" => Command::SwitchEffect {
            number: count(1)?,
            on: on(2)?,
        },
        "knob" => Command::Knob {
            number: count(1)?,
            key: word(2)?.into(),
            value: num(3)?,
        },
        "save_preset" => Command::SavePreset { path: path(1)? },
        "save_sound" => Command::SaveSound { path: path(1)? },
        "picture" => Command::Picture { path: path(1)? },
        "new_recording" => Command::NewRecording,
        "close" => Command::Close,
        "template" => Command::Template { path: path(1)? },
        "record" => Command::Record {
            again: match words.get(1).map(String::as_str) {
                None => false,
                Some("again") => true,
                Some(other) => bail!("{other}: again, or nothing"),
            },
        },
        "play_all" => Command::PlayAll,
        "play_dry" => Command::PlayDry,
        "escape" => Command::Escape,
        "reference" => Command::Reference,
        "reference_first" => Command::ReferenceFirst { on: on(1)? },
        "keep" => Command::Keep,
        "skip" => Command::Skip,
        "line" => Command::Line {
            which: word(1)?.into(),
        },
        "take" => Command::Take { number: count(1)? },
        "effect" => Command::Effect { name: named()? },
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
        "script_panel" => Command::ScriptPanel { on: on(1)? },
        "undo" => Command::Undo,
        "redo" => Command::Redo,
        "split" => Command::Split,
        "join" => Command::Join,
        "cut" => Command::Cut,
        "mute" => Command::Mute,
        "crop" => Command::Crop,
        "pauses" => Command::Pauses,
        "trim" => Command::Trim,
        "whole" => Command::Whole,
        "volume" => Command::Volume { db: num(1)? as f32 },
        "marker" => Command::Marker,
        "rename" => Command::Rename {
            name: word(1)?.into(),
        },
        "remove" => Command::Remove,
        "export" => Command::Export,
        "state" => Command::State,
        other => bail!("{other}: no such command\n\n{HELP}"),
    })
}

/// One request from outside, and where its answer goes.
pub struct Request {
    pub command: Command,
    pub answer: std::sync::mpsc::Sender<Result<State, String>>,
}

#[cfg(unix)]
mod socket {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::time::Duration;

    use super::*;

    /// In the user's own runtime folder, which nobody else can enter.
    fn path() -> Result<PathBuf> {
        let dir = std::env::var_os("XDG_RUNTIME_DIR").context("no XDG_RUNTIME_DIR")?;
        Ok(PathBuf::from(dir).join("auriscope.sock"))
    }

    pub fn serve(tx: async_channel::Sender<Request>) -> Result<()> {
        let path = path()?;
        // The first window answers; one that comes later leaves it alone.
        if UnixStream::connect(&path).is_ok() {
            bail!("another window already answers");
        }
        std::fs::remove_file(&path).ok();
        let listener = UnixListener::bind(&path)?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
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

#[cfg(unix)]
pub use socket::{ask, serve};

#[cfg(not(unix))]
pub fn serve(_: async_channel::Sender<Request>) -> Result<()> {
    bail!("not on this system yet")
}

#[cfg(not(unix))]
pub fn ask(_: &Command) -> Result<String> {
    bail!("not on this system yet")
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
        assert_eq!(
            cmd("select 0.2 1").unwrap(),
            Command::Select { from: 0.2, to: 1.0 }
        );
        assert_eq!(cmd("record").unwrap(), Command::Record { again: false });
        assert_eq!(
            cmd("channel all").unwrap(),
            Command::Channel { number: None }
        );
        assert_eq!(cmd("mic default").unwrap(), Command::Mic { name: None });
        for bad in [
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
