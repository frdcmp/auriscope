//! The two parts together. A command goes to the one in front, and what is
//! opened decides which one that is.

use std::path::Path;

use auriscope::sheet;
use gpui_kit::{App, AppContext as _, Entity};

use crate::control::{Command, Part, State};
use crate::model::Player;
use crate::prefs::Drawing;
use crate::studio::{self, Studio};
use crate::{keys, text};

#[derive(Clone)]
pub struct Suite {
    pub player: Entity<Player>,
    pub studio: Entity<Studio>,
}

impl Suite {
    pub fn new(cx: &mut App) -> Self {
        let studio = cx.new(|_| Studio::new());
        let speakers = studio.read(cx).prefs.speakers.clone();
        let mut player = Player::new(Drawing::load());
        player.speakers = speakers;
        Self {
            player: cx.new(|_| player),
            studio,
        }
    }

    pub fn part(&self, cx: &App) -> Part {
        self.player.read(cx).part
    }

    pub fn state(&self, cx: &App) -> State {
        State {
            studio: self.studio.read(cx).state(),
            ..self.player.read(cx).state()
        }
    }

    pub fn run(&self, command: Command, cx: &mut App) -> Result<(), String> {
        match &command {
            Command::Open { path } if studio::opens(path) => {
                self.show(Part::Studio, cx)?;
            }
            Command::Open { path } if path.is_file() => self.show(Part::Player, cx)?,
            Command::NewProject { .. } => self.show(Part::Studio, cx)?,
            Command::Show { part } => return self.show(*part, cx),
            Command::Template { path } => return self.template(path, cx),
            Command::Key { id, keys } => return keys::written(id, keys, cx),
            Command::Settings { page } => {
                self.player.update(cx, |p, cx| {
                    p.settings = *page;
                    cx.notify();
                });
                return Ok(());
            }
            Command::StopReturns { on } => {
                self.studio.update(cx, |s, cx| {
                    s.prefs.stop_returns = *on;
                    s.prefs.save();
                    cx.notify();
                });
                return Ok(());
            }
            // Of the whole program, whichever part is in front.
            Command::Speakers { name } => {
                self.player.update(cx, |p, _| {
                    p.set_speakers(name.clone().filter(|n| !n.is_empty()))
                });
                return self.studio.update(cx, |s, cx| s.run(command, cx));
            }
            Command::SpeakersTest
            | Command::Mic { .. }
            | Command::MicChannel { .. }
            | Command::HearOthers { .. }
            | Command::SoloSelected { .. }
            | Command::CountIn { .. }
            | Command::ProjectsFolder { .. }
            | Command::InstrumentsFolder { .. }
            | Command::NewRate { .. }
            | Command::LookForNewer { .. } => {
                return self.studio.update(cx, |s, cx| s.run(command, cx));
            }
            // One loudness for the whole program.
            Command::Gain { .. } => {
                self.player.update(cx, |p, cx| p.run(command.clone(), cx))?;
                let db = self.player.read(cx).gain_db;
                self.studio.update(cx, |s, _| s.set_gain(db));
                return Ok(());
            }
            _ => {}
        }
        match self.part(cx) {
            Part::Player => self.player.update(cx, |p, cx| p.run(command, cx)),
            Part::Studio => self.studio.update(cx, |s, cx| {
                let done = s.run(command, cx);
                cx.notify();
                done
            }),
        }
    }

    /// From a key or a button: what is wrong is said in the window.
    pub fn press(&self, command: Command, cx: &mut App) {
        if let Err(e) = self.run(command, cx) {
            self.complain(&e, cx);
        }
    }

    /// Says in the window what went wrong.
    pub fn complain(&self, e: &str, cx: &mut App) {
        let mut letters = e.chars();
        let first = letters.next().into_iter().flat_map(char::to_uppercase);
        let e: String = first.chain(letters).collect();
        match self.part(cx) {
            Part::Player => self.player.update(cx, |p, cx| {
                p.said = Some(e);
                cx.notify();
            }),
            Part::Studio => self.studio.update(cx, |s, cx| {
                s.say(e);
                cx.notify();
            }),
        }
    }

    fn show(&self, part: Part, cx: &mut App) -> Result<(), String> {
        if part == self.part(cx) {
            return Ok(());
        }
        if self.studio.read(cx).recording() {
            return Err(text::RECORDING_NOW.into());
        }
        self.player.update(cx, |p, cx| {
            p.run(Command::Pause, cx).ok();
            p.run(Command::Show { part }, cx)
        })?;
        self.studio.update(cx, |s, cx| {
            match part {
                Part::Studio => s.wake(),
                Part::Player => s.rest(),
            }
            cx.notify();
        });
        Ok(())
    }

    fn template(&self, path: &Path, cx: &mut App) -> Result<(), String> {
        let path = match sheet::is_sheet(path) {
            true => path.to_path_buf(),
            false => path.with_extension("xlsx"),
        };
        sheet::template(&path).map_err(|e| format!("{e:#}"))?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        self.studio.update(cx, |s, cx| {
            s.say(text::template_saved(&name));
            cx.notify();
        });
        cx.reveal_path(&path);
        Ok(())
    }

    /// Before the window goes.
    pub fn leave(&self, cx: &mut App) {
        self.player.read(cx).drawing.save();
        self.studio.update(cx, |s, _| s.leave());
    }
}
