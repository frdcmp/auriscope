//! `auriscope record` — recording and editing, line by line.
//!
//! A window of its own rather than a mode of the analyser: whoever records is
//! often not whoever runs the analysis, and needs one big text, one meter and
//! a few keys. Everything that is not drawing lives in [`auriscope::session`],
//! [`auriscope::project`] and [`auriscope::edit`].

mod look;
mod prefs;
mod start;
mod studio;
mod wave;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use auriscope::audio::input;
use auriscope::project::{self, EXTENSION};
use auriscope::session::{Script, Session};
use eframe::egui::{self, Ui};

use super::fonts;
use look::BACK;
use prefs::Prefs;
use start::Start;
use studio::{Ask, Studio};

const HELP: &str = "\
Record and edit, line by line

Usage: auriscope record                    make a project, or open one
       auriscope record PROJECT.auri       open a project
       auriscope record SCRIPT.toml        record a script into its own folder
       auriscope record SOUND              edit an audio file, in a new project
       auriscope record --new NAME [FILE]  make a project without a window, and print it
       auriscope record FILE --check       what is left to record, without a window
       auriscope record --mics             list the microphones

  --mic NAME   part of the microphone's name
  --in FOLDER  where --new makes the project; left out, the folder of projects

A project is a folder: audio/ has the recordings, never changed; export/ the
finished files; NAME.auri the lines and the edits. When the window closes, a
report is printed. Exit code: 0 everything recorded, 3 something is left, 1 it
did not work. Opened again, it goes on from where it was.";

enum Page {
    Start(Start),
    Studio(Box<Studio>),
}

struct Window {
    page: Page,
    prefs: Prefs,
    mic: Option<String>,
    /// What was open last, for the report.
    last: Arc<Mutex<Option<PathBuf>>>,
}

impl Window {
    fn open(&mut self, path: &Path) {
        let session = Script::load(path).and_then(Session::open);
        match session {
            Ok(session) => {
                if session.script.project.is_some() {
                    self.prefs.opened(path);
                }
                *self.last.lock().unwrap() = Some(path.to_path_buf());
                let mic = self.mic.clone();
                let studio = Studio::new(session, path.to_path_buf(), self.prefs.clone(), mic);
                self.page = Page::Studio(Box::new(studio));
            }
            Err(e) => {
                let mut start = Start::new(&self.prefs, None);
                start.error = Some(format!("{e:#}"));
                self.page = Page::Start(start);
            }
        }
    }
}

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let dropped = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .find(|p| !p.as_os_str().is_empty())
        });
        let mut open = None;
        match &mut self.page {
            Page::Start(start) => {
                if let Some(path) = dropped {
                    if path.extension().is_some_and(|e| e == EXTENSION) {
                        open = Some(path);
                    } else {
                        *start = Start::new(&self.prefs, Some(path));
                    }
                }
                let page = egui::CentralPanel::default().frame(egui::Frame::NONE.fill(BACK));
                page.show(ui, |ui| {
                    if let Some(path) = start.show(ui, &mut self.prefs) {
                        open = Some(path);
                    }
                });
            }
            Page::Studio(studio) => match studio.show(ui) {
                Some(Ask::Close) => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                Some(Ask::Projects) => {
                    studio.leave();
                    self.prefs = studio.prefs.clone();
                    self.page = Page::Start(Start::new(&self.prefs, None));
                }
                Some(Ask::Again(path)) => {
                    studio.leave();
                    self.prefs = studio.prefs.clone();
                    self.open(&path);
                    if let Page::Studio(s) = &mut self.page {
                        s.go(usize::MAX);
                    }
                }
                None => {}
            },
        }
        if let Some(path) = open {
            self.open(&path);
        }
        // The meter moves all the time.
        ctx.request_repaint_after(Duration::from_millis(16));
    }

    fn on_exit(&mut self) {
        if let Page::Studio(s) = &mut self.page {
            s.leave();
        }
    }
}

#[derive(Default)]
struct Options {
    file: Option<PathBuf>,
    mic: Option<String>,
    new: Option<String>,
    folder: Option<PathBuf>,
    check: bool,
    mics: bool,
}

fn parse(args: &[String]) -> Result<Options> {
    let mut o = Options::default();
    let mut args = args.iter();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--check" => o.check = true,
            "--mics" => o.mics = true,
            "--mic" => o.mic = Some(args.next().context("--mic: which one?")?.clone()),
            "--new" => o.new = Some(args.next().context("--new: called what?")?.clone()),
            "--in" => o.folder = Some(args.next().context("--in: which folder?")?.into()),
            flag if flag.starts_with('-') => bail!("{flag}: no such option\n\n{HELP}"),
            _ if o.file.is_some() => bail!("one file at a time"),
            path => o.file = Some(path.into()),
        }
    }
    Ok(o)
}

/// The session as it is on disk, and whether it is complete.
fn report(path: &Path) -> Result<bool> {
    let session = Session::open(Script::load(path)?)?;
    println!("{}", serde_json::to_string_pretty(&session.report)?);
    Ok(session.report.complete)
}

fn run(args: &[String]) -> Result<bool> {
    let o = parse(args)?;
    if o.mics {
        input::devices()?.iter().for_each(|d| println!("{d}"));
        return Ok(true);
    }
    let prefs = Prefs::load();
    if let Some(name) = &o.new {
        let folder = o.folder.unwrap_or_else(|| prefs.projects());
        let file = project::create(&folder, name, start::with(o.file.as_deref()))?;
        println!("{}", file.display());
        return Ok(true);
    }
    let session_file = |p: &PathBuf| {
        let project = p.extension().is_some_and(|e| e == EXTENSION);
        project || start::is_script(p)
    };
    let known = o.file.clone().filter(session_file);
    if o.check {
        let path = known.context("--check: a script or a project")?;
        let session = Session::open(Script::load(&path)?)?;
        for (slot, entry) in session.slots.iter().zip(&session.report.lines) {
            let status = format!("{:?}", entry.status).to_lowercase();
            println!("{status:<8} {}  {}", slot.id, slot.text);
        }
        return Ok(session.report.complete);
    }
    if let Some(path) = &known {
        // Said here, where it can be read, rather than in the window.
        let session = Session::open(Script::load(path)?)?;
        if session.report.complete && session.script.project.is_none() {
            return report(path);
        }
    } else if let Some(sound) = &o.file
        && !sound.exists()
    {
        bail!("{} is not there", sound.display());
    }

    let last = Arc::new(Mutex::new(None));
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Auriscope · Record")
            .with_app_id("io.github.frdcmp.Auriscope")
            .with_icon(super::icon::window_icon())
            .with_inner_size([1360.0, 820.0])
            .with_min_inner_size([1000.0, 600.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    let shared = last.clone();
    eframe::run_native(
        "Auriscope Record",
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_theme(egui::ThemePreference::Dark);
            fonts::install(&cc.egui_ctx);
            let start = Start::new(&prefs, o.file.filter(|p| !session_file(p)));
            let mut window = Window {
                page: Page::Start(start),
                prefs,
                mic: o.mic,
                last: shared,
            };
            if let Some(path) = known {
                window.open(&path);
            }
            Ok(Box::new(window))
        }),
    )
    .map_err(|e| anyhow::anyhow!("the window: {e}"))?;
    match last.lock().unwrap().take() {
        Some(path) => report(&path),
        None => Ok(true),
    }
}

pub fn main(args: &[String]) -> ExitCode {
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{HELP}");
        return ExitCode::SUCCESS;
    }
    match run(args) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(3),
        Err(e) => {
            eprintln!("{e:#}");
            ExitCode::FAILURE
        }
    }
}

/// Opens this window from the analyser: another process, because a program has
/// one event loop.
pub fn launch(file: Option<&Path>) -> std::io::Result<()> {
    let mut command = std::process::Command::new(std::env::current_exe()?);
    command.arg("record").args(file);
    command.stdout(std::process::Stdio::null());
    let mut child = command.spawn()?;
    // Waited for elsewhere, or it would stay behind as a zombie.
    std::thread::spawn(move || child.wait());
    Ok(())
}
