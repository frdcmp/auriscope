//! A recording script as a spreadsheet: Excel or CSV, one row for each file.
//!
//! The spreadsheet belongs to whoever wrote it. It is read, never written, and
//! what is wrong in it is said by row, so that it can be put right there.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use calamine::{Data, Reader};
use serde::Serialize;

use crate::audio::Format;
use crate::take::check_id;

pub const EXTENSIONS: [&str; 7] = ["xlsx", "xlsm", "xls", "ods", "csv", "tsv", "txt"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Column {
    File,
    Text,
    Direction,
    Reference,
    Min,
    Max,
    Target,
    Retake,
}

/// The columns of the template: name, whether it is needed, what it is.
const COLUMNS: [(&str, bool, &str); 7] = [
    (
        "File",
        true,
        "The file's name: Halt.wav, or .mp3, .flac, .ogg; without an ending, .wav. A / makes a folder: ORC/Fight_1.wav",
    ),
    (
        "Text",
        true,
        "What is said; it is shown big while recording. A sound goes between stars: *a long, tired growl*",
    ),
    (
        "Direction",
        false,
        "How it is acted: the mood and the situation, in one short sentence.",
    ),
    (
        "Reference",
        false,
        "An audio file to hear before recording. Its path starts from the folder of this spreadsheet: references/halt.wav",
    ),
    (
        "Min seconds",
        false,
        "The shortest it should be. Empty: from the length of the reference, if there is one.",
    ),
    (
        "Max seconds",
        false,
        "The longest it should be. Outside of the two there is a warning, and it can be kept all the same.",
    ),
    (
        "Retake",
        false,
        "Asks for a line already recorded to be done again, and says why: angrier, and closer to the microphone",
    ),
];

fn column(name: &str) -> Option<Column> {
    let name: String = name
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    Some(match name.as_str() {
        "file" | "filename" | "name" | "id" => Column::File,
        "text" | "line" | "script" => Column::Text,
        "direction" | "mood" | "notes" => Column::Direction,
        "reference" | "referenceaudio" | "ref" => Column::Reference,
        "minseconds" | "min" | "minsecs" | "minduration" => Column::Min,
        "maxseconds" | "max" | "maxsecs" | "maxduration" => Column::Max,
        "seconds" | "targetseconds" | "target" | "duration" => Column::Target,
        "retake" => Column::Retake,
        _ => return None,
    })
}

/// A row: a file to record, and how.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Line {
    /// The name of its file, with its ending; `/` makes folders.
    pub file: String,
    /// What is read, or done.
    pub text: String,
    /// How: the mood, the situation.
    pub direction: String,
    /// A sound to hear before recording, from the spreadsheet's folder.
    pub reference: Option<PathBuf>,
    /// How long it should last, silence around it not counted.
    pub target_secs: Option<f64>,
    pub min_secs: Option<f64>,
    pub max_secs: Option<f64>,
    /// Asks for a line already recorded to be done again, and says why. The
    /// same reason asks only once.
    pub retake: Option<String>,
}

/// Something to put right in the spreadsheet.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Problem {
    /// As the spreadsheet numbers it, from 1.
    pub row: usize,
    pub what: String,
    /// Nothing can be recorded until it is right.
    pub stops: bool,
}

#[derive(Debug, Default)]
pub struct Sheet {
    pub lines: Vec<Line>,
    /// The row of each line.
    pub rows: Vec<usize>,
    pub problems: Vec<Problem>,
    /// Columns that mean nothing here: somebody's own notes.
    pub ignored: Vec<String>,
}

pub fn is_sheet(path: &Path) -> bool {
    let ext = path.extension().unwrap_or_default().to_string_lossy();
    EXTENSIONS.contains(&ext.to_lowercase().as_str())
}

type Rows = Vec<(usize, Vec<String>)>;

fn cell(data: &Data) -> String {
    match data {
        Data::Empty => String::new(),
        // 101 is written 101, not 101.0.
        Data::Float(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{f:.0}"),
        other => other.to_string(),
    }
    .trim()
    .to_owned()
}

/// Every table of the file, as text.
fn tables(path: &Path) -> Result<Vec<Rows>> {
    let ext = path.extension().unwrap_or_default().to_string_lossy();
    if !matches!(ext.to_lowercase().as_str(), "csv" | "tsv" | "txt") {
        let mut book = calamine::open_workbook_auto(path)
            .with_context(|| format!("{} does not open as a spreadsheet", path.display()))?;
        let sheets = book.worksheets();
        return Ok(sheets
            .into_iter()
            .map(|(_, range)| {
                let first = range.start().map_or(0, |s| s.0 as usize);
                let rows = range.rows().enumerate();
                rows.map(|(i, r)| (first + i + 1, r.iter().map(cell).collect()))
                    .collect()
            })
            .collect());
    }
    let bytes = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
    // Excel writes CSV in whatever its country uses.
    let text = match encoding_rs::Encoding::for_bom(&bytes) {
        Some((e, _)) => e.decode(&bytes).0,
        None => match std::str::from_utf8(&bytes) {
            Ok(s) => s.into(),
            Err(_) => encoding_rs::WINDOWS_1252.decode(&bytes).0,
        },
    };
    // Excel separates with a semicolon where the comma is for decimals.
    let names_with = |d: &u8| {
        text.lines().any(|l| {
            let has = |c| {
                let mut names = l.split(char::from(*d));
                names.any(|n| column(n) == Some(c))
            };
            has(Column::File) && has(Column::Text)
        })
    };
    let delimiter = b",;\t".iter().copied().find(names_with).unwrap_or(b',');
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .delimiter(delimiter)
        .from_reader(text.as_bytes());
    let mut rows = Rows::new();
    for record in reader.records() {
        let record = record.with_context(|| format!("in {}", path.display()))?;
        let row = record.position().map_or(0, |p| p.line() as usize);
        rows.push((row, record.iter().map(|c| c.trim().to_owned()).collect()));
    }
    Ok(vec![rows])
}

fn seconds(s: &str) -> Result<Option<f64>, String> {
    let s = s.trim().trim_end_matches(['s', 'S']).trim();
    if s.is_empty() {
        return Ok(None);
    }
    match s.replace(',', ".").parse::<f64>() {
        Ok(n) if n.is_finite() && n > 0.0 => Ok(Some(n)),
        _ => Err(format!("“{s}” is not a number of seconds")),
    }
}

/// Reads the lines, and says what is wrong with them. An error is only for a
/// file that is not a script at all.
pub fn read(path: &Path) -> Result<Sheet> {
    let mut found = None;
    for rows in tables(path)? {
        let head = rows.iter().position(|(_, cells)| {
            let has = |c| cells.iter().any(|n| column(n) == Some(c));
            has(Column::File) && has(Column::Text)
        });
        if let Some(head) = head {
            found = Some((rows, head));
            break;
        }
    }
    let Some((rows, head)) = found else {
        bail!(
            "{}: no row with the columns File and Text",
            path.file_name().unwrap_or_default().to_string_lossy()
        );
    };
    let folder = path.parent().unwrap_or(Path::new(""));
    let mut sheet = Sheet::default();
    let mut places: HashMap<Column, usize> = HashMap::new();
    for (i, name) in rows[head].1.iter().enumerate() {
        match column(name) {
            Some(c) => {
                places.entry(c).or_insert(i);
            }
            None if !name.is_empty() => sheet.ignored.push(name.clone()),
            None => {}
        }
    }
    let mut seen: HashMap<String, usize> = HashMap::new();
    for (row, cells) in &rows[head + 1..] {
        let row = *row;
        let get = |c: Column| {
            let at = places.get(&c).and_then(|i| cells.get(*i));
            at.map(String::as_str).unwrap_or_default()
        };
        let known = places.values().filter_map(|i| cells.get(*i));
        if known.into_iter().all(|c| c.is_empty()) {
            continue;
        }
        let mut say = |stops: bool, what: String| sheet.problems.push(Problem { row, what, stops });
        let mut file = get(Column::File).replace('\\', "/");
        if file.is_empty() {
            say(true, "File is empty".into());
        } else {
            // Its takes have the name without the ending: that is what is single.
            let split = Format::split(&file).and_then(|(bare, format)| {
                check_id(bare)?;
                Ok((bare.to_owned(), format.unwrap_or_default()))
            });
            match split {
                Err(e) => say(true, e.to_string()),
                Ok((bare, format)) => {
                    if let Some(first) = seen.insert(bare.to_lowercase(), row) {
                        say(true, format!("“{bare}” is already in row {first}"));
                    }
                    file = format!("{bare}.{}", format.ending());
                }
            }
        }
        if get(Column::Text).is_empty() {
            say(true, "Text is empty".into());
        }
        let mut secs = |c| {
            seconds(get(c)).unwrap_or_else(|e| {
                say(true, e);
                None
            })
        };
        let (min_secs, max_secs) = (secs(Column::Min), secs(Column::Max));
        let target_secs = secs(Column::Target);
        if let (Some(a), Some(b)) = (min_secs, max_secs)
            && a > b
        {
            say(true, format!("Min seconds, {a}, is more than Max, {b}"));
        }
        let some = |s: &str| (!s.is_empty()).then(|| s.to_owned());
        let reference = some(&get(Column::Reference).replace('\\', "/"));
        if let Some(r) = &reference
            && !folder.join(r).is_file()
        {
            say(false, format!("there is no reference “{r}”"));
        }
        sheet.rows.push(row);
        sheet.lines.push(Line {
            file,
            text: get(Column::Text).to_owned(),
            direction: get(Column::Direction).to_owned(),
            reference: reference.map(PathBuf::from),
            target_secs,
            min_secs,
            max_secs,
            retake: some(get(Column::Retake)),
        });
    }
    if sheet.lines.is_empty() {
        bail!("the script has no lines yet: one row for each file, under the names of the columns");
    }
    Ok(sheet)
}

impl Sheet {
    /// What stops the recording, said in one go.
    pub fn sound(&self) -> Result<()> {
        let stops: Vec<_> = self.problems.iter().filter(|p| p.stops).collect();
        if stops.is_empty() {
            return Ok(());
        }
        let mut said: Vec<String> = stops
            .iter()
            .take(6)
            .map(|p| format!("Row {}: {}", p.row, p.what))
            .collect();
        if stops.len() > 6 {
            said.push(format!("…and {} more", stops.len() - 6));
        }
        bail!(said.join("\n"));
    }
}

/// About how long a text takes to say. `None` for a sound.
pub fn guess_secs(text: &str) -> Option<f64> {
    if text.trim_start().starts_with('*') {
        return None;
    }
    let letters = text.chars().filter(|c| c.is_alphanumeric()).count();
    (letters > 0).then(|| (0.25 + letters as f64 / 13.0).max(0.4))
}

const EXAMPLES: [[&str; 7]; 3] = [
    [
        "ORC/Fight_1.wav",
        "Get them!",
        "Furious: you are throwing it in somebody's face",
        "",
        "0.5",
        "1.1",
        "",
    ],
    [
        "ORC/Laugh.wav",
        "*a low, mean laugh*",
        "You have just found the key to the cellar",
        "",
        "1",
        "2.5",
        "",
    ],
    [
        "GUARD/Halt.mp3",
        "Halt! Nobody crosses the bridge at night.",
        "Firm, and tired of saying it",
        "",
        "",
        "",
        "",
    ],
];

/// A script to fill in: `.xlsx`, with the columns explained on a second sheet,
/// or `.csv`.
pub fn template(path: &Path) -> Result<()> {
    let ext = path.extension().unwrap_or_default().to_string_lossy();
    let names = COLUMNS.map(|c| c.0);
    match ext.to_lowercase().as_str() {
        "csv" => {
            let mut out = csv::Writer::from_writer(Vec::new());
            out.write_record(names)?;
            for row in EXAMPLES {
                out.write_record(row)?;
            }
            // With the mark, Excel knows that it is UTF-8.
            let mut bytes = "\u{feff}".as_bytes().to_vec();
            bytes.extend(out.into_inner().context("write the template")?);
            std::fs::write(path, bytes).with_context(|| format!("write {}", path.display()))
        }
        "xlsx" => workbook(path).with_context(|| format!("write {}", path.display())),
        _ => bail!("a template is a .xlsx or a .csv file"),
    }
}

fn workbook(path: &Path) -> Result<()> {
    use rust_xlsxwriter::{Color, Format, FormatAlign, Workbook};
    let mut book = Workbook::new();
    let bold = Format::new()
        .set_bold()
        .set_font_color(Color::White)
        .set_background_color(Color::RGB(0x1f3a5f));
    let wrap = Format::new().set_text_wrap().set_align(FormatAlign::Top);
    let sheet = book.add_worksheet().set_name("Script")?;
    let wide = [22.0, 48.0, 44.0, 26.0, 13.0, 13.0, 36.0];
    for (i, (name, _, _)) in COLUMNS.iter().enumerate() {
        sheet.write_with_format(0, i as u16, *name, &bold)?;
        sheet.set_column_width(i as u16, wide[i])?;
        // So that a new row looks like the others.
        sheet.set_column_format(i as u16, &wrap)?;
    }
    for (r, row) in EXAMPLES.iter().enumerate() {
        for (c, value) in row.iter().enumerate().filter(|(_, v)| !v.is_empty()) {
            let at = (r as u32 + 1, c as u16);
            match value.parse::<f64>() {
                Ok(n) => sheet.write_with_format(at.0, at.1, n, &wrap)?,
                Err(_) => sheet.write_with_format(at.0, at.1, *value, &wrap)?,
            };
        }
    }
    sheet.set_freeze_panes(1, 0)?;

    let guide = book.add_worksheet().set_name("Guide")?;
    guide.set_column_width(0, 20)?.set_column_width(1, 100)?;
    let mut row = 0;
    let mut say = |a: &str, b: &str, head: bool| -> Result<()> {
        let f = if head { &bold } else { &wrap };
        guide.write_with_format(row, 0, a, f)?;
        guide.write_with_format(row, 1, b, f)?;
        row += 1;
        Ok(())
    };
    say(
        "The script",
        "One row for each file, on the first sheet",
        true,
    )?;
    for (name, needed, about) in COLUMNS {
        let needed = if needed { "Needed. " } else { "" };
        say(name, &format!("{needed}{about}"), false)?;
    }
    say(
        "Your own columns",
        "Any other column is left alone. Take out the example rows.",
        false,
    )?;
    book.save(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("auriscope-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_template_reads_back_without_a_problem() {
        let dir = dir("template");
        for name in ["lines.xlsx", "lines.csv"] {
            template(&dir.join(name)).unwrap();
            let s = read(&dir.join(name)).unwrap();
            assert_eq!(s.problems, [], "{name}");
            assert!(s.ignored.is_empty());
            assert_eq!(s.rows, [2, 3, 4]);
            assert_eq!(s.lines[0].file, "ORC/Fight_1.wav");
            assert_eq!(s.lines[0].min_secs, Some(0.5));
            assert_eq!(s.lines[2].file, "GUARD/Halt.mp3");
        }
        assert!(template(&dir.join("lines.doc")).is_err());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn italian_excel_and_people_s_own_columns() {
        let dir = dir("semicolons");
        let path = dir.join("voci.csv");
        // Windows-1252, semicolons, a comma for the decimals.
        let text = b"Titolo mio\n\nFILE ;Text;min_seconds;Chi\norc\\via.wav;\"Perch\xe9; no?\";0,8;Lucio\n;;;solo una nota\n101;Due;;\n";
        std::fs::write(&path, text).unwrap();
        let s = read(&path).unwrap();
        assert_eq!(s.problems, []);
        assert_eq!(s.ignored, ["Chi"]);
        assert_eq!(s.lines[0].file, "orc/via.wav");
        assert_eq!(s.lines[0].text, "Perché; no?");
        assert_eq!(s.lines[0].min_secs, Some(0.8));
        assert_eq!(s.lines[1].file, "101.wav");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn what_is_wrong_is_said_by_row() {
        let dir = dir("problems");
        let path = dir.join("bad.csv");
        let text = "File,Text,Min seconds,Max seconds,Effect,Reference\n\
                    a,Hello,,,,\nA,Again,,,,\n../x,Up,,,,\nb,,,,,\n\
                    c,Long,3,2,,\nd,What,soon,,,\nf,Ref,,,,gone.wav\n";
        std::fs::write(&path, text).unwrap();
        let s = read(&path).unwrap();
        let rows: Vec<_> = s.problems.iter().map(|p| (p.row, p.stops)).collect();
        let stops = [(3, true), (4, true), (5, true), (6, true), (7, true)];
        assert_eq!(rows[..5], stops);
        assert_eq!(rows[5..], [(8, false)]);
        assert_eq!(s.ignored, ["Effect"], "effects are the project's");
        let said = s.sound().unwrap_err().to_string();
        assert!(said.contains("Row 3: “A” is already in row 2"), "{said}");
        std::fs::write(&path, "Name,Age\nx,3\n").unwrap();
        assert!(read(&path).is_err());
        std::fs::remove_dir_all(&dir).ok();
    }
}
