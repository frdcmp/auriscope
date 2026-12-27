//! Projects: a folder with everything of a recording in it.
//!
//! ```text
//! Orc voices/
//!   Orc voices.auri     the lines, and under them how each take was edited
//!   audio/              the recordings, as they came from the microphone
//!   export/             the finished files, made again from the project
//! ```
//!
//! The `.auri` file is TOML, and is a script (see [`crate::session`]) with its
//! results in it. The upper part belongs to whoever wrote it, comments
//! included; under [`MARK`] Auriscope writes.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::edit::Piece;
use crate::session::{Entry, Line, Measure, Report, Script, Status, Take};

pub const EXTENSION: &str = "auri";
pub const AUDIO: &str = "audio";
pub const EXPORT: &str = "export";

const MARK: &str = "# ---- From here on Auriscope writes. Add lines above. ----";
const STATE: &str = "[[recording]]";

/// What a project remembers of one line.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recording {
    pub id: String,
    /// What was asked for when it was recorded: another text is another
    /// recording. Left out: the line's.
    #[serde(default)]
    pub text: String,
    pub status: Status,
    /// Which take was kept, counting from 0.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kept_take: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    /// The effects its finished file was made with.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub made_with: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retake_done: Option<String>,
    #[serde(rename = "take", default, skip_serializing_if = "Vec::is_empty")]
    pub takes: Vec<Recorded>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recorded {
    pub file: PathBuf,
    #[serde(rename = "piece", default, skip_serializing_if = "Option::is_none")]
    pub pieces: Option<Vec<Piece>>,
}

impl Recording {
    /// The same for a session, which measures the takes when it opens.
    pub(crate) fn entry(&self) -> Entry {
        let takes = self.takes.iter().map(|t| Take {
            file: t.file.clone(),
            pieces: t.pieces.clone(),
            measure: Measure::default(),
        });
        Entry {
            id: self.id.clone(),
            text: self.text.clone(),
            status: self.status,
            file: self.file.clone(),
            processed: None,
            kept_take: self.kept_take,
            takes: takes.collect(),
            preset: self.preset.clone(),
            made_with: self.made_with.clone(),
            retake_done: self.retake_done.clone(),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct State {
    #[serde(default)]
    recording: Vec<Recording>,
}

#[derive(Serialize)]
struct Head {
    title: String,
    script: PathBuf,
}

#[derive(Serialize)]
struct Lines {
    line: Vec<Line>,
}

/// A project made on Windows opens elsewhere too: `/` works everywhere.
fn portable(path: &Path) -> PathBuf {
    path.to_string_lossy().replace('\\', "/").into()
}

/// A person's own preset comes to live in the project, so that the folder can
/// go anywhere by itself.
pub(crate) fn bring_preset(folder: &Path, name: &str) -> Result<()> {
    if name.is_empty() || name.contains(['/', '\\']) || name.ends_with(".toml") {
        return Ok(());
    }
    let file = format!("{name}.toml");
    let here = folder.join("effects").join(&file);
    let Some(own) = crate::effects::user_dir().map(|d| d.join(&file)) else {
        return Ok(());
    };
    if here.exists() || !own.exists() {
        return Ok(());
    }
    std::fs::create_dir_all(folder.join("effects"))
        .and_then(|()| std::fs::copy(&own, &here))
        .with_context(|| format!("copy {} into the project", own.display()))?;
    Ok(())
}

/// The spreadsheet of a project, where it was or, when the folder went
/// somewhere without it, the copy that is kept inside. Presets beside it come
/// along too.
pub(crate) fn bring_sheet(folder: &Path, source: &Path) -> Result<PathBuf> {
    let from = folder.join(source);
    let ext = source.extension().unwrap_or_default();
    let copy = folder.join("script").with_extension(ext);
    if !from.is_file() {
        if copy.is_file() {
            return Ok(copy);
        }
        bail!("the script is not there any more: {}", from.display());
    }
    let bytes = std::fs::read(&from).with_context(|| format!("read {}", from.display()))?;
    if from != copy && std::fs::read(&copy).ok().as_ref() != Some(&bytes) {
        std::fs::write(&copy, &bytes).with_context(|| format!("write {}", copy.display()))?;
    }
    let beside = from.parent().unwrap_or(Path::new("")).join("effects");
    for (_, preset) in crate::effects::in_folder(&beside) {
        let to = folder
            .join("effects")
            .join(preset.file_name().unwrap_or_default());
        if !to.exists() {
            std::fs::create_dir_all(folder.join("effects"))?;
            std::fs::copy(&preset, &to).with_context(|| format!("copy {}", preset.display()))?;
        }
    }
    Ok(from)
}

/// The project of a spreadsheet: the folder beside it with the same name, made
/// the first time.
pub fn of_sheet(sheet: &Path) -> Result<PathBuf> {
    let sheet = std::path::absolute(sheet)?;
    let read = crate::sheet::read(&sheet)?;
    let name = sheet.file_stem().unwrap_or_default().to_string_lossy();
    let folder = sheet.parent().unwrap_or(Path::new(""));
    let name = name.trim();
    for name in [name.to_owned(), format!("{name} recordings")] {
        let home = folder.join(&name);
        let file = home.join(format!("{name}.{EXTENSION}"));
        if file.is_file() {
            return Ok(file);
        }
        if !home.exists() {
            read.sound()?;
            return create(folder, &name, Start::Script(&sheet));
        }
    }
    bail!(
        "there is already a folder called “{name}” beside the script, and it is not a project: rename one of the two"
    );
}

/// The part that is not Auriscope's, and the rest.
fn halves(text: &str) -> (&str, &str) {
    let state = |l: &str| l.trim() == MARK || l.trim() == STATE;
    let mut at = 0;
    for l in text.split_inclusive('\n') {
        if state(l) {
            return text.split_at(at);
        }
        at += l.len();
    }
    (text, "")
}

/// Writes the results into the project's file. What is above the mark stays as
/// it is on disk now: somebody may have added lines since it was opened.
pub fn save(file: &Path, report: &Report) -> Result<()> {
    let text = std::fs::read_to_string(file).with_context(|| format!("read {}", file.display()))?;
    let (head, tail) = halves(&text);
    let mut out = head.trim_end().to_owned();
    // Lines added at the very end, under the mark, are moved up, not lost.
    let below = toml::from_str::<Script>(tail).map(|s| s.lines);
    let below = below.unwrap_or_default();
    if !below.is_empty() {
        out += "\n\n";
        out += toml::to_string(&Lines { line: below })?.trim_end();
    }
    let recording = report
        .lines
        .iter()
        .filter(|e| !e.takes.is_empty() || e.status != Status::Waiting || e.preset.is_some())
        .map(|e| Recording {
            id: e.id.clone(),
            text: e.text.clone(),
            status: e.status,
            kept_take: e.kept_take,
            file: e.file.as_deref().map(portable),
            preset: e.preset.clone(),
            made_with: e.made_with.clone(),
            retake_done: e.retake_done.clone(),
            takes: e
                .takes
                .iter()
                .map(|t| Recorded {
                    file: portable(&t.file),
                    pieces: t.pieces.clone(),
                })
                .collect(),
        })
        .collect::<Vec<_>>();
    // A line taken out of the script may come back: what was recorded for it
    // is remembered.
    let gone = toml::from_str::<State>(tail).map(|s| s.recording);
    let gone = gone.unwrap_or_default().into_iter();
    let known = |r: &Recording| report.lines.iter().any(|e| e.id == r.id);
    let mut recording = recording;
    recording.extend(gone.filter(|r| !known(r)));
    out += &format!("\n\n{MARK}\n");
    if !recording.is_empty() {
        out += "\n";
        out += &toml::to_string(&State { recording })?;
    }
    if out != text {
        write(file, &out)?;
    }
    Ok(())
}

/// Written aside first: whoever is reading never finds half of it.
fn write(file: &Path, text: &str) -> Result<()> {
    let new = file.with_extension("auri.new");
    std::fs::write(&new, text)
        .and_then(|()| std::fs::rename(&new, file))
        .with_context(|| format!("write {}", file.display()))
}

/// What a new project starts with.
pub enum Start<'a> {
    /// Something to say, not written yet.
    Empty,
    /// The lines of a script.
    Script(&'a Path),
    /// A sound to edit.
    Audio(&'a Path),
}

/// Makes `folder/NAME/NAME.auri` with its `audio` folder, and returns the file.
pub fn create(folder: &Path, name: &str, start: Start<'_>) -> Result<PathBuf> {
    let name = name.trim();
    let bad = |c: char| c.is_control() || "/\\:*?\"<>|".contains(c);
    if name.is_empty() || name.contains(bad) || name.starts_with('.') || name.ends_with('.') {
        bail!("“{name}” can't be the name of a folder");
    }
    let home = folder.join(name);
    let file = home.join(format!("{name}.{EXTENSION}"));
    if home.exists() {
        bail!("there is already a “{name}” in {}", folder.display());
    }
    let mut copies: Vec<(PathBuf, PathBuf)> = Vec::new();
    let text = match start {
        Start::Empty => first_line("line_1", "Line 1")?,
        Start::Script(path) if crate::sheet::is_sheet(path) => {
            crate::sheet::read(path)?.sound()?;
            let path = std::path::absolute(path)?;
            // Beside its script the two can move together.
            let beside = std::path::absolute(folder)
                .ok()
                .and_then(|f| path.strip_prefix(f).ok().map(|p| Path::new("..").join(p)));
            let source = portable(&beside.unwrap_or(path));
            toml::to_string(&Head {
                title: name.to_owned(),
                script: source,
            })?
        }
        Start::Script(path) => {
            let script = Script::load(path)?;
            let own = script.lines.iter().filter_map(|l| l.preset.as_ref());
            for p in own.chain(script.preset.as_ref()) {
                // Presets beside the script come along.
                let from = if p.ends_with(".toml") {
                    PathBuf::from(p)
                } else {
                    Path::new("effects").join(format!("{p}.toml"))
                };
                if from.is_relative() && script.folder.join(&from).exists() {
                    if from.components().any(|c| c.as_os_str() == "..") {
                        bail!("{p}: put the preset beside the script, then try again");
                    }
                    copies.push((script.folder.join(&from), from));
                }
            }
            std::fs::read_to_string(path)?
        }
        Start::Audio(path) => {
            let audio = crate::audio::decode_file(path, &|_| {})?;
            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
            let fine = |c: char| {
                if c.is_alphanumeric() || c == '-' {
                    c
                } else {
                    '_'
                }
            };
            let id: String = stem.chars().map(fine).collect();
            let ext = path.extension().unwrap_or_default().to_string_lossy();
            let to = PathBuf::from(AUDIO).join(format!("{id}.take1.{ext}"));
            let recording = vec![Recording {
                id: id.clone(),
                text: stem.to_string(),
                status: Status::Waiting,
                kept_take: None,
                file: None,
                preset: None,
                made_with: None,
                retake_done: None,
                takes: vec![Recorded {
                    file: to.clone(),
                    pieces: Some(vec![Piece {
                        from: 0.0,
                        to: audio.info.duration_secs(),
                        at: 0.0,
                        gain_db: 0.0,
                        fade_in: 0.0,
                        fade_out: 0.0,
                    }]),
                }],
            }];
            copies.push((path.to_path_buf(), to));
            let state = toml::to_string(&State { recording })?;
            format!(
                "sound = true\n\n{}\n{MARK}\n\n{state}",
                first_line(&id, &stem)?
            )
        }
    };
    std::fs::create_dir_all(home.join(AUDIO))
        .with_context(|| format!("create {}", home.display()))?;
    for (from, to) in copies {
        let to = home.join(to);
        if let Some(dir) = to.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::copy(&from, &to).with_context(|| format!("copy {}", from.display()))?;
    }
    write(&file, &text)?;
    Ok(file)
}

fn first_line(id: &str, text: &str) -> Result<String> {
    let line = vec![Line {
        id: id.into(),
        text: text.into(),
        ..Line::default()
    }];
    Ok(toml::to_string(&Lines { line })?)
}

/// Where each `[[line]]` starts, and where the last one ends.
fn blocks(head: &str) -> Vec<usize> {
    let mut at = 0;
    let mut found = Vec::new();
    for l in head.split_inclusive('\n') {
        if l.trim_start().starts_with("[[line]]") {
            found.push(at);
        }
        at += l.len();
    }
    found.push(head.len());
    found
}

/// Adds a line to a project that has its own, after another or at the end, and
/// returns its name: `BASE_2`, `BASE_3`…
pub fn insert_line(file: &Path, after: Option<usize>, base: &str, text: &str) -> Result<String> {
    let script = Script::load(file)?;
    if script.sheet.is_some() {
        bail!("the lines of this project come from its script: add a row there");
    }
    let slots = script.slots()?.into_iter().map(|s| s.id.to_lowercase());
    let mut taken: Vec<String> = slots.collect();
    taken.extend(script.recordings.iter().map(|r| r.id.to_lowercase()));
    let id = (1..)
        .map(|n| format!("{base}_{n}"))
        .find(|id| !taken.contains(&id.to_lowercase()))
        .context("no free name for the line")?;
    let old = std::fs::read_to_string(file)?;
    let (head, tail) = halves(&old);
    let places = blocks(head);
    let at = after.and_then(|i| places.get(i + 1)).copied();
    let (before, rest) = head.split_at(at.unwrap_or(head.len()));
    let new = format!(
        "{}\n\n{}\n{rest}{tail}",
        before.trim_end(),
        first_line(&id, text)?
    );
    write(file, &new)?;
    Ok(id)
}

/// Adds a line at the end.
pub fn add_line(file: &Path, text: &str) -> Result<String> {
    insert_line(file, None, "line", text)
}

/// Gives a line another name, in the lines and in what was recorded.
pub(crate) fn rename_line(
    file: &Path,
    line: usize,
    in_line: (&str, &str),
    in_recording: (&str, &str),
) -> Result<()> {
    let old = std::fs::read_to_string(file)?;
    let (head, tail) = halves(&old);
    let places = blocks(head);
    let (Some(a), Some(b)) = (places.get(line), places.get(line + 1)) else {
        bail!("no such line");
    };
    let swap = |text: &str, (from, to): (&str, &str)| -> String {
        let is_id = |l: &str| {
            let value = l.trim().strip_prefix("id").map(str::trim_start);
            let value = value.and_then(|v| v.strip_prefix('=')).map(str::trim);
            value.is_some_and(|v| v.trim_matches(['"', '\'']) == from)
        };
        let lines = text.split_inclusive('\n');
        lines
            .map(|l| match is_id(l) {
                true => format!("id = \"{to}\"\n"),
                false => l.to_owned(),
            })
            .collect()
    };
    let new = [
        &head[..*a],
        &swap(&head[*a..*b], in_line),
        &head[*b..],
        &swap(tail, in_recording),
    ]
    .concat();
    write(file, &new)
}

/// Takes a line out. What was recorded for it stays on disk.
pub(crate) fn remove_line(file: &Path, line: usize) -> Result<()> {
    let old = std::fs::read_to_string(file)?;
    let (head, tail) = halves(&old);
    let places = blocks(head);
    let (Some(a), Some(b)) = (places.get(line), places.get(line + 1)) else {
        bail!("no such line");
    };
    write(file, &[&head[..*a], &head[*b..], tail].concat())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::Edit;
    use crate::session::Session;

    fn voice(secs: f64) -> Vec<f32> {
        (0..(secs * 48_000.0) as usize)
            .map(|i| {
                let t = i as f64 / 48_000.0;
                let on = if t > 0.5 && t < secs - 0.5 {
                    0.5
                } else {
                    0.0005
                };
                ((t * 1400.0).sin() * on) as f32
            })
            .collect()
    }

    fn open(file: &Path) -> Session {
        Session::open(Script::load(file).unwrap()).unwrap()
    }

    #[test]
    fn a_project_keeps_its_takes_edits_and_comments() {
        let dir = std::env::temp_dir().join(format!("auriscope-project-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("orc.toml");
        std::fs::write(
            &script,
            "# mine\npreset = 'echo'\n[[line]]\nid = 'wake'\ntext = 'Grr'\nvariants = 2\n",
        )
        .unwrap();
        let file = create(&dir, "Orc voices", Start::Script(&script)).unwrap();
        assert!(create(&dir, "Orc voices", Start::Empty).is_err());
        assert!(create(&dir, "../x", Start::Empty).is_err());

        let mut s = open(&file);
        s.add_take(0, &voice(3.0), 48_000).unwrap();
        s.keep(0, 0).unwrap();
        let home = file.parent().unwrap().to_path_buf();
        assert!(home.join("audio/wake_1.take1.wav").exists());
        let long = |p: &str| {
            let a = crate::audio::decode_file(&home.join(p), &|_| {}).unwrap();
            a.info.duration_secs()
        };
        let before = long("export/wake_1.wav");
        s.set_preset(0, "").unwrap();
        s.set_edit(0, 0, Some(&Edit::span(1.0, 1.5, 0.1))).unwrap();
        s.remake(0).unwrap();
        assert!((long("export/wake_1.wav") - 0.5).abs() < 0.001 && before > 2.0);
        assert!((long("audio/wake_1.take1.wav") - 3.0).abs() < 0.001);

        // Somebody adds a line at the end while it is open.
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(
            &file,
            format!("{text}\n[[line]]\nid = 'die'\ntext = 'Noo'\n"),
        )
        .unwrap();
        s.save().unwrap();
        let id = add_line(&file, "One more").unwrap();
        assert_eq!(id, "line_1");
        // The folder goes somewhere else, and is all there is.
        let away = dir.join("elsewhere");
        std::fs::rename(&home, &away).unwrap();
        let file = away.join("Orc voices.auri");
        assert!(
            !std::fs::read_to_string(&file)
                .unwrap()
                .contains(&*dir.to_string_lossy())
        );
        std::fs::remove_dir_all(away.join(EXPORT)).unwrap();
        let s = open(&file);
        assert!(away.join("export/wake_1.wav").exists(), "made again");
        let ids: Vec<_> = s.slots.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["wake_1", "wake_2", "die", "line_1"]);
        assert_eq!(s.report.lines[0].status, Status::Kept);
        assert_eq!(s.report.lines[0].takes[0].edit(), Edit::span(1.0, 1.5, 0.1));
        assert!(s.slots[0].preset.is_none() && s.slots[1].preset.is_some());
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.starts_with("# mine\n"), "{text}");
        assert_eq!(text.matches(MARK).count(), 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_name_chooses_the_format() {
        let dir = std::env::temp_dir().join(format!("auriscope-format-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        let sheet = dir.join("Orc.csv");
        let write = |rows: &str| std::fs::write(&sheet, format!("File,Text\n{rows}")).unwrap();
        write("ORC/a.mp3,Grr\n");
        let file = of_sheet(&sheet).unwrap();
        let mut s = open(&file);
        s.add_take(0, &voice(2.0), 48_000).unwrap();
        s.keep(0, 0).unwrap();
        let out = dir.join("Orc");
        assert!(
            out.join("audio/ORC/a.take1.wav").exists() && out.join("export/ORC/a.mp3").exists()
        );
        // Another ending is the same line, made again from its take.
        write("ORC/a.ogg,Grr\n");
        let s = open(&file);
        assert_eq!(s.report.lines[0].status, Status::Kept);
        assert!(out.join("export/ORC/a.ogg").exists() && !out.join("export/ORC/a.mp3").exists());
        write("ORC/a.ogg,Grr\nORC/a.wav,Again\nb.m4a,No\n");
        let e = Script::load(&file).unwrap_err().to_string();
        assert!(e.contains("Row 3") && e.contains("Row 4"), "{e}");

        // And in a project with its own lines, by its name.
        let sound = dir.join("day.wav");
        crate::audio::decoder::write_wav_i24(&sound, 48_000, &[voice(3.0)]).unwrap();
        let file = create(&dir, "Day", Start::Audio(&sound)).unwrap();
        let mut s = open(&file);
        s.keep(0, 0).unwrap();
        s.rename(0, "night.flac").unwrap();
        assert_eq!(s.split(0, 0, 1.5).unwrap(), 1);
        s.keep(1, 0).unwrap();
        let s = open(&file);
        let files: Vec<_> = s
            .report
            .lines
            .iter()
            .map(|l| l.file.clone().unwrap())
            .collect();
        assert_eq!(
            files,
            [
                Path::new("export/night.flac"),
                Path::new("export/night_1.flac")
            ]
        );
        assert!(files.iter().all(|f| dir.join("Day").join(f).exists()));
        assert!(!dir.join("Day/export/day.wav").exists());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_spreadsheet_leads_its_project() {
        let dir = std::env::temp_dir().join(format!("auriscope-led-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(dir.join("refs")).unwrap();
        crate::audio::decoder::write_wav_i24(&dir.join("refs/a.wav"), 48_000, &[voice(2.0)])
            .unwrap();
        let sheet = dir.join("Orc.csv");
        let write = |rows: &str| {
            std::fs::write(&sheet, format!("File,Text,Reference,Effect\n{rows}")).unwrap();
        };
        write("a,Grr,refs/a.wav,\nb,Noo,,echo\n");
        let file = of_sheet(&sheet).unwrap();
        assert_eq!(file, dir.join("Orc/Orc.auri"));
        assert_eq!(of_sheet(&sheet).unwrap(), file, "the same one again");
        let mut s = open(&file);
        // As long as the voice of the reference, one second.
        assert!((s.slots[0].target_secs.unwrap() - 1.0).abs() < 0.05);
        assert!(s.slots[0].max_secs.unwrap() > 1.2 && s.slots[1].max_secs.is_none());
        s.add_take(0, &voice(2.0), 48_000).unwrap();
        s.keep(0, 0).unwrap();
        s.add_take(1, &voice(2.0), 48_000).unwrap();
        s.keep(1, 0).unwrap();

        // Another text is to be done again; a row that goes may come back.
        write("b,Nooo!,,echo\n");
        let mut s = open(&file);
        assert_eq!(s.slots.len(), 1);
        assert_eq!(s.report.lines[0].status, Status::Waiting);
        assert_eq!(s.report.lines[0].takes.len(), 1);
        s.skip(0).unwrap();
        write("a,Grr,,\nb,Nooo!,,echo\n");
        let s = open(&file);
        assert_eq!(s.report.lines[0].status, Status::Kept);
        assert_eq!(s.report.lines[1].status, Status::Skipped);

        write("a,,,\n");
        let e = Script::load(&file).unwrap_err().to_string();
        assert!(e.contains("Row 2: Text is empty"), "{e}");
        // The folder alone still opens, with its own copy.
        write("a,Grr,,\n");
        open(&file);
        std::fs::remove_file(&sheet).unwrap();
        assert_eq!(open(&file).slots.len(), 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_long_sound_becomes_many_files() {
        let dir = std::env::temp_dir().join(format!("auriscope-split-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        let sound = dir.join("day.wav");
        crate::audio::decoder::write_wav_i24(&sound, 48_000, &[voice(6.0)]).unwrap();
        let file = create(&dir, "Day", Start::Audio(&sound)).unwrap();
        let mut s = open(&file);
        s.keep(0, 0).unwrap();
        assert_eq!(s.split(0, 0, 4.0).unwrap(), 1);
        assert_eq!(s.split(0, 0, 1.0).unwrap(), 1);
        let ids = |s: &Session| s.slots.iter().map(|s| s.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&s), ["day", "day_2", "day_1"], "in the order of time");
        assert!(s.split(1, 0, 0.5).is_err(), "not in this one");
        s.rename(1, "MIDDLE/part").unwrap();
        assert!(s.rename(0, "Middle/Part").is_err());
        assert!(s.rename(0, "../x").is_err());
        let long = |p: &str| {
            let a = crate::audio::decode_file(&dir.join("Day").join(p), &|_| {}).unwrap();
            a.info.duration_secs()
        };
        let check = |s: &Session| {
            assert_eq!(ids(s), ["day", "MIDDLE/part", "day_1"]);
            assert!((long("export/day.wav") - 1.0).abs() < 0.01);
            assert!((long("export/MIDDLE/part.wav") - 3.0).abs() < 0.01);
            assert!((long("export/day_1.wav") - 2.0).abs() < 0.01);
        };
        check(&s);
        let mut s = open(&file);
        check(&s);
        s.remove(1).unwrap();
        let mut s = open(&file);
        assert_eq!(ids(&s), ["day", "day_1"]);
        let new = s.insert(Some(0), "line", "One more").unwrap();
        assert_eq!((new, s.slots[1].id.as_str()), (1, "line_1"));
        assert_eq!(ids(&open(&file)), ["day", "line_1", "day_1"]);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn paths_are_the_same_on_every_system() {
        let p = portable(Path::new("audio\\GOBLIN/Fight.take1.wav"));
        assert_eq!(p, Path::new("audio/GOBLIN/Fight.take1.wav"));
    }

    #[test]
    fn a_sound_becomes_a_project_whole() {
        let dir = std::env::temp_dir().join(format!("auriscope-import-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        let sound = dir.join("my take (2).wav");
        let two = [voice(2.0), voice(2.0)];
        crate::audio::decoder::write_wav_i24(&sound, 48_000, &two).unwrap();
        let file = create(&dir, "Edit", Start::Audio(&sound)).unwrap();
        let mut s = open(&file);
        let take = &s.report.lines[0].takes[0];
        assert!((take.edit().end() - 2.0).abs() < 1e-6);
        s.keep(0, 0).unwrap();
        let out = file.parent().unwrap().join("export/my_take__2_.wav");
        let out = crate::audio::decode_file(&out, &|_| {}).unwrap();
        assert_eq!((out.channels.len(), out.frames()), (2, 96_000));
        std::fs::remove_dir_all(&dir).ok();
    }
}
