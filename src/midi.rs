//! Notes: read from a `.mid` file and written to one, and as words, for a
//! person or a program to write.

use std::fmt::{self, Write as _};
use std::path::Path;

use anyhow::{Context, Result, bail};
use midly::num::{u4, u7, u15, u28};
use midly::{Format, Header, MetaMessage, MidiMessage, Smf, Timing, TrackEvent, TrackEventKind};

/// Of a quarter note, in a file.
const TICKS: u16 = 960;
/// When it is not said: how long, in quarter notes, and how hard.
const LONG: f64 = 0.5;
const HARD: u8 = 96;

/// As Cubase and EZdrummer have them: C3 is 60.
const NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];
/// General MIDI's, that drum programs follow.
const DRUMS: [(&str, u8); 13] = [
    ("kick", 36),
    ("rim", 37),
    ("snare", 38),
    ("clap", 39),
    ("tom3", 41),
    ("hat", 42),
    ("pedal", 44),
    ("tom2", 45),
    ("open", 46),
    ("tom1", 48),
    ("crash", 49),
    ("ride", 51),
    ("bell", 53),
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Note {
    pub key: u8,
    /// In quarter notes, from the start of the clip.
    pub at: f64,
    pub long: f64,
    /// 1 to 127.
    pub hard: u8,
}

/// The notes of a clip.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Score {
    pub notes: Vec<Note>,
    /// In quarter notes, with the silence at the end.
    pub long: f64,
}

pub fn is_midi(file: &Path) -> bool {
    let ending = file.extension().and_then(|e| e.to_str()).unwrap_or("");
    ["mid", "midi"]
        .iter()
        .any(|m| ending.eq_ignore_ascii_case(m))
}

fn key(name: &str) -> Option<u8> {
    if let Ok(n) = name.parse::<u8>() {
        return (n < 128).then_some(n);
    }
    let lower = name.to_ascii_lowercase();
    if let Some(d) = DRUMS.iter().find(|d| d.0 == lower) {
        return Some(d.1);
    }
    let cut = name.find(|c: char| c == '-' || c.is_ascii_digit())?;
    let (step, octave) = name.split_at(cut);
    let flat = step.len() == 2 && step.ends_with('b');
    let step = if flat { &step[..1] } else { step };
    let step = NAMES.iter().position(|n| n.eq_ignore_ascii_case(step))? as i32;
    let n = (octave.parse::<i32>().ok()? + 2) * 12 + step - i32::from(flat);
    u8::try_from(n).ok().filter(|n| *n < 128)
}

fn name(key: u8) -> String {
    let octave = i32::from(key / 12) - 2;
    format!("{}{octave}", NAMES[usize::from(key % 12)])
}

impl fmt::Display for Score {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let round = |v: f64| (v * 1000.0).round() / 1000.0;
        let mut all = String::new();
        for n in &self.notes {
            let (at, long) = (round(n.at), round(n.long));
            write!(all, "{}@{at}+{long}:{} ", name(n.key), n.hard)?;
        }
        f.write_str(all.trim_end())
    }
}

impl Score {
    /// `E1@0+0.5:100`: the key, where it is, how long, how hard. The last two may
    /// be left out. The key is a name, a number or a drum: `F#1`, `30`, `snare`.
    pub fn parse(words: &str, long: Option<f64>, bar: f64) -> Result<Self> {
        let one = |word: &str| -> Option<Note> {
            let (name, rest) = word.split_once('@')?;
            let (rest, hard) = match rest.split_once(':') {
                Some((rest, hard)) => (rest, hard.parse().ok()?),
                None => (rest, HARD),
            };
            let (at, long) = match rest.split_once('+') {
                Some((at, long)) => (at, long.parse().ok()?),
                None => (rest, LONG),
            };
            Some(Note {
                key: key(name)?,
                at: at.parse().ok()?,
                long,
                hard,
            })
        };
        let good = |n: &Note| {
            (0.0..1e6).contains(&n.at) && n.long > 0.0 && n.long < 1e6 && (1..128).contains(&n.hard)
        };
        let split = |c: char| c.is_whitespace() || c == ',';
        let words = words.split(split).filter(|w| !w.is_empty());
        let notes = words.map(|w| {
            one(w).filter(good).with_context(|| {
                format!(
                    "{w}: a note is like E1@0+0.5:100, the key @ the beat + how long : how hard"
                )
            })
        });
        let mut new = Self {
            notes: notes.collect::<Result<_>>()?,
            long: long.unwrap_or(0.0),
        };
        if long.is_some_and(|l| !(l > 0.0 && l < 1e6)) {
            bail!("a clip is longer than 0");
        }
        new.settle(bar);
        Ok(new)
    }

    fn end(&self) -> f64 {
        self.notes.iter().map(|n| n.at + n.long).fold(0.0, f64::max)
    }

    /// In order; as long as it says, or as the bars its notes fill.
    fn settle(&mut self, bar: f64) {
        self.notes
            .sort_by(|a, b| a.at.total_cmp(&b.at).then(a.key.cmp(&b.key)));
        if self.long <= 0.0 {
            self.long = ((self.end() / bar - 0.01).ceil()).max(1.0) * bar;
        }
    }

    /// The parts of a file, each with its name: a kind-0 file has one. `bar`: in
    /// quarter notes, of the project.
    pub fn read(file: &Path, bar: f64) -> Result<Vec<(String, Self)>> {
        let bytes = std::fs::read(file).with_context(|| format!("read {}", file.display()))?;
        let read = || -> Result<Vec<(String, Self)>> {
            let smf = Smf::parse(&bytes)?;
            let Timing::Metrical(ticks) = smf.header.timing else {
                bail!("it goes by the time and not by the beats");
            };
            let beat = f64::from(ticks.as_int().max(1));
            let parts = smf.tracks.iter().map(|t| part(t, beat, bar));
            Ok(parts.filter(|p| !p.1.notes.is_empty()).collect())
        };
        let parts = read().with_context(|| file.display().to_string())?;
        if parts.is_empty() {
            bail!("{}: there are no notes in it", file.display());
        }
        Ok(parts)
    }

    /// Of a project's own file, that has one part.
    pub fn open(file: &Path) -> Result<Self> {
        let first = Self::read(file, 4.0)?.into_iter().next();
        Ok(first.unwrap_or_default().1)
    }

    pub fn write(&self, file: &Path) -> Result<()> {
        let tick = |beats: f64| (beats * f64::from(TICKS)).round() as u32;
        // At the same tick what ends goes first, or the next would be cut.
        let mut events = Vec::new();
        for n in &self.notes {
            let (a, b) = (tick(n.at), tick(n.at + n.long).max(tick(n.at) + 1));
            events.push((a, true, n));
            events.push((b, false, n));
        }
        events.sort_by_key(|e| (e.0, e.1));
        let mut last = 0;
        let mut track = Vec::new();
        for (at, on, n) in events {
            let (key, vel) = (u7::from(n.key), u7::from(if on { n.hard } else { 0 }));
            let message = match on {
                true => MidiMessage::NoteOn { key, vel },
                false => MidiMessage::NoteOff { key, vel },
            };
            track.push(TrackEvent {
                delta: u28::from(at - last),
                kind: TrackEventKind::Midi {
                    channel: u4::from(0),
                    message,
                },
            });
            last = at;
        }
        track.push(TrackEvent {
            delta: u28::from(tick(self.long).saturating_sub(last)),
            kind: TrackEventKind::Meta(MetaMessage::EndOfTrack),
        });
        let mut smf = Smf::new(Header::new(
            Format::SingleTrack,
            Timing::Metrical(u15::from(TICKS)),
        ));
        smf.tracks.push(track);
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
        }
        smf.save(file)
            .with_context(|| format!("write {}", file.display()))
    }
}

fn part(track: &[TrackEvent], beat: f64, bar: f64) -> (String, Score) {
    let mut now = 0u64;
    let mut named = String::new();
    let mut held: Vec<(u8, u8, u64, u8)> = Vec::new();
    let mut score = Score::default();
    let mut end = |on: (u8, u8, u64, u8), at: u64| {
        score.notes.push(Note {
            key: on.1,
            at: on.2 as f64 / beat,
            long: (at - on.2).max(1) as f64 / beat,
            hard: on.3,
        });
    };
    for e in track {
        now += u64::from(e.delta.as_int());
        match e.kind {
            TrackEventKind::Meta(MetaMessage::TrackName(n)) => {
                named = String::from_utf8_lossy(n).trim().to_owned();
            }
            TrackEventKind::Midi { channel, message } => {
                let (key, hard) = match message {
                    MidiMessage::NoteOn { key, vel } => (key.as_int(), vel.as_int()),
                    MidiMessage::NoteOff { key, .. } => (key.as_int(), 0),
                    _ => continue,
                };
                let same = |h: &(u8, u8, u64, u8)| h.0 == channel.as_int() && h.1 == key;
                if let Some(i) = held.iter().position(same) {
                    end(held.remove(i), now);
                }
                if hard > 0 {
                    held.push((channel.as_int(), key, now, hard));
                }
            }
            _ => {}
        }
    }
    for on in held {
        end(on, now);
    }
    // The end that is written counts, when the notes fill whole bars with it: many
    // programs end at the last note.
    let long = now as f64 / beat;
    let bars = long / bar;
    if (bars - bars.round()).abs() < 1e-3 || (long * 4.0).fract() == 0.0 && long > score.end() {
        score.long = long;
    }
    score.settle(bar);
    (named, score)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_are_read_as_they_are_written() {
        let words = "E1@0+0.5:100 snare@1 F#1@1.5+2 30@3.25+0.25:1";
        let s = Score::parse(words, None, 4.0).unwrap();
        let keys: Vec<u8> = s.notes.iter().map(|n| n.key).collect();
        assert_eq!((keys, s.long), (vec![40, 38, 42, 30], 4.0));
        let again = "E1@0+0.5:100 D1@1+0.5:96 F#1@1.5+2:96 F#0@3.25+0.25:1";
        assert_eq!(s.to_string(), again);
        assert_eq!(Score::parse(again, None, 4.0).unwrap(), s);
        assert_eq!(
            (key("C3"), key("Bb-1"), key("C-2")),
            (Some(60), Some(22), Some(0))
        );
        for bad in [
            "E1", "H1@0", "E1@-1", "E1@0+0", "E1@0:0", "E1@0:200", "200@0", "E1@x",
        ] {
            assert!(Score::parse(bad, None, 4.0).is_err(), "{bad}");
        }
        assert!(Score::parse("E1@0", Some(0.0), 4.0).is_err());
        // The same with a bar more, and in 3/4.
        assert_eq!(Score::parse(words, Some(8.0), 4.0).unwrap().long, 8.0);
        assert_eq!(Score::parse(words, None, 3.0).unwrap().long, 6.0);
    }

    #[test]
    fn a_file_has_the_same_notes() {
        let dir = std::env::temp_dir().join(format!("auriscope-midi-{}", std::process::id()));
        let file = dir.join("a.mid");
        // One key again at once, a chord, and a silence at the end.
        let words = "E1@0+1 E1@1+1:50 C3@2+0.333 E3@2+0.333";
        let s = Score::parse(words, Some(8.0), 4.0).unwrap();
        s.write(&file).unwrap();
        let back = Score::open(&file).unwrap();
        assert_eq!(back.long, 8.0);
        assert_eq!(back.to_string(), s.to_string());
        std::fs::write(&file, b"MThd").unwrap();
        assert!(Score::open(&file).is_err());
        std::fs::remove_dir_all(&dir).ok();
    }
}
