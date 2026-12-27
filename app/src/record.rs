//! `auriscope record`: a session asked for by another program. It opens the
//! Studio, waits until the window closes, and prints what came of it.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use auriscope::audio::input;
use auriscope::project::{self, Start};
use auriscope::session::{Script, Session};
use auriscope::sheet;

use crate::prefs::Prefs;
use crate::studio::opens;

pub const HELP: &str = "\
Record and edit, line by line

Usage: auriscope record                    open the Studio
       auriscope record SCRIPT.xlsx        record a script (.xlsx, .csv)
       auriscope record PROJECT.auri       go on with a project
       auriscope record SCRIPT.toml        record a script into its own folder
       auriscope record SOUND              edit an audio file, in a new project
       auriscope record --new NAME [FILE]  make a project without a window, and print it
       auriscope record FILE --check       what is left to record, without a window
       auriscope record --mics             list the microphones

  --mic NAME   part of the microphone's name
  --in FOLDER  where --new makes the project; left out, the folder of projects

`auriscope-cli script template LINES.xlsx` writes a script to fill in. Its
project is made beside it: audio/ has the recordings, never changed; export/
the finished files; NAME.auri the edits. When the window closes, a report is
printed. Exit code: 0 everything recorded, 3 something is left, 1 it did not
work. Opened again, it goes on from where it was.";

/// What is left to do after reading the words.
pub enum Next {
    /// Done, and whether everything is recorded.
    Done(bool),
    Window {
        file: Option<PathBuf>,
        mic: Option<String>,
    },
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

fn session(path: &Path) -> Result<Session> {
    let file = match sheet::is_sheet(path) {
        true => project::of_sheet(path)?,
        false => path.to_path_buf(),
    };
    Session::open(Script::load(&file)?)
}

/// Prints the session as it is on disk. `true`: it is complete.
pub fn report(path: &Path) -> Result<bool> {
    let session = session(path)?;
    println!("{}", serde_json::to_string_pretty(&session.report)?);
    Ok(session.report.complete)
}

pub fn run(args: &[String]) -> Result<Next> {
    let o = parse(args)?;
    if o.mics {
        input::devices()?.iter().for_each(|d| println!("{d}"));
        return Ok(Next::Done(true));
    }
    if let Some(name) = &o.new {
        let folder = o.folder.unwrap_or_else(|| Prefs::load().projects());
        let start = match o.file.as_deref() {
            None => Start::Empty,
            Some(f) if opens(f) => Start::Script(f),
            Some(f) => Start::Audio(f),
        };
        let file = project::create(&folder, name, start)?;
        println!("{}", file.display());
        return Ok(Next::Done(true));
    }
    let known = o.file.as_deref().filter(|f| opens(f));
    if o.check {
        let session = session(known.context("--check: a script or a project")?)?;
        for (slot, entry) in session.slots.iter().zip(&session.report.lines) {
            let status = format!("{:?}", entry.status).to_lowercase();
            println!("{status:<8} {}  {}", slot.id, slot.text);
        }
        return Ok(Next::Done(session.report.complete));
    }
    if let Some(path) = known {
        // Said here, where it can be read, rather than in the window.
        let session = session(path)?;
        if session.report.complete && session.script.project.is_none() {
            return report(path).map(Next::Done);
        }
    } else if let Some(sound) = o.file.as_ref().filter(|f| !f.exists()) {
        bail!("{} is not there", sound.display());
    }
    Ok(Next::Window {
        file: o.file.map(std::path::absolute).transpose()?,
        mic: o.mic,
    })
}
