//! The tempo of a project: beats, bars, and the lines things are put on.
//!
//! Bars are counted from 0 seconds. A clip is where it is in seconds: another
//! tempo moves the lines and not the clips.

use std::f64::consts::TAU;
use std::fmt;
use std::str::FromStr;

use anyhow::{Context, Error, Result, bail};
use serde::{Deserialize, Serialize};

pub const BPM: (f64, f64) = (20.0, 400.0);
/// Two times as near as this are the same.
const SAME: f64 = 1e-6;
/// A loop that is longer than its beats by less than this has no more of them:
/// it is what rings after the last.
const RINGS: f64 = 0.05;

/// Beats in a bar, and which note a beat is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Signature {
    pub beats: u32,
    pub note: u32,
}

impl Signature {
    /// Those to choose from. Any other can be written.
    pub const ALL: [Self; 7] = [
        Self::of(2, 4),
        Self::of(3, 4),
        Self::of(4, 4),
        Self::of(5, 4),
        Self::of(6, 8),
        Self::of(7, 8),
        Self::of(12, 8),
    ];

    const fn of(beats: u32, note: u32) -> Self {
        Self { beats, note }
    }
}

impl fmt::Display for Signature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.beats, self.note)
    }
}

impl FromStr for Signature {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        let both = s.split_once('/').and_then(|(beats, note)| {
            Some(Self::of(
                beats.trim().parse().ok()?,
                note.trim().parse().ok()?,
            ))
        });
        both.filter(|s| (1..=32).contains(&s.beats) && [2, 4, 8, 16].contains(&s.note))
            .with_context(|| format!("{s}: a time signature is like 4/4 or 6/8"))
    }
}

impl TryFrom<String> for Signature {
    type Error = Error;

    fn try_from(s: String) -> Result<Self> {
        s.parse()
    }
}

impl From<Signature> for String {
    fn from(s: Signature) -> Self {
        s.to_string()
    }
}

/// How far the lines are from each other. `T`: three in the place of two.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Grid {
    #[serde(rename = "bar")]
    Bar,
    #[serde(rename = "1/2")]
    Half,
    #[serde(rename = "1/4")]
    Quarter,
    #[serde(rename = "1/8")]
    Eighth,
    #[serde(rename = "1/8T")]
    EighthT,
    #[serde(rename = "1/16")]
    Sixteenth,
    #[serde(rename = "1/16T")]
    SixteenthT,
    #[serde(rename = "1/32")]
    ThirtySecond,
}

impl Grid {
    pub const ALL: [Self; 8] = [
        Self::Bar,
        Self::Half,
        Self::Quarter,
        Self::Eighth,
        Self::EighthT,
        Self::Sixteenth,
        Self::SixteenthT,
        Self::ThirtySecond,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Bar => "bar",
            Self::Half => "1/2",
            Self::Quarter => "1/4",
            Self::Eighth => "1/8",
            Self::EighthT => "1/8T",
            Self::Sixteenth => "1/16",
            Self::SixteenthT => "1/16T",
            Self::ThirtySecond => "1/32",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        let is = |g: &Self| g.name().eq_ignore_ascii_case(name);
        Self::ALL.into_iter().find(is)
    }

    /// In quarter notes; none, a whole bar.
    fn quarters(self) -> Option<f64> {
        Some(match self {
            Self::Bar => return None,
            Self::Half => 2.0,
            Self::Quarter => 1.0,
            Self::Eighth => 0.5,
            Self::EighthT => 1.0 / 3.0,
            Self::Sixteenth => 0.25,
            Self::SixteenthT => 1.0 / 6.0,
            Self::ThirtySecond => 0.125,
        })
    }
}

/// What the ruler of the timeline says.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Ruler {
    #[default]
    Time,
    Bars,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Tempo {
    /// Quarter notes in a minute.
    pub bpm: f64,
    pub signature: Signature,
    pub ruler: Ruler,
    /// The lines things go on; none: they go anywhere.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grid: Option<Grid>,
}

impl Default for Tempo {
    fn default() -> Self {
        Self {
            bpm: 120.0,
            signature: Signature::of(4, 4),
            ruler: Ruler::Time,
            grid: None,
        }
    }
}

impl Tempo {
    pub fn check(&self) -> Result<()> {
        if !(BPM.0..=BPM.1).contains(&self.bpm) {
            bail!("bpm goes from {} to {}", BPM.0, BPM.1);
        }
        Ok(())
    }

    fn quarter(&self) -> f64 {
        60.0 / self.bpm
    }

    /// So many quarter notes, in seconds.
    pub fn secs(&self, quarters: f64) -> f64 {
        quarters * self.quarter()
    }

    /// A bar in quarter notes.
    pub fn bar_quarters(&self) -> f64 {
        self.bar() / self.quarter()
    }

    /// All in seconds.
    pub fn beat(&self) -> f64 {
        self.quarter() * 4.0 / f64::from(self.signature.note)
    }

    pub fn bar(&self) -> f64 {
        self.beat() * f64::from(self.signature.beats)
    }

    /// Between two lines; without a grid, the beats.
    pub fn step(&self) -> f64 {
        let Some(grid) = self.grid else {
            return self.beat();
        };
        let quarters = grid.quarters();
        quarters.map_or(self.bar(), |q| (q * self.quarter()).min(self.bar()))
    }

    /// The line at `t`, or the last before it. Each bar begins with one.
    pub fn before(&self, t: f64) -> f64 {
        let t = t + SAME;
        let bar = (t / self.bar()).floor() * self.bar();
        bar + ((t - bar) / self.step()).floor() * self.step()
    }

    /// The line at `t`, or the first after it.
    pub fn after(&self, t: f64) -> f64 {
        let line = self.before(t);
        if line >= t - SAME {
            return line;
        }
        let bar = ((line + SAME) / self.bar()).floor() + 1.0;
        (line + self.step()).min(bar * self.bar())
    }

    pub fn nearest(&self, t: f64) -> f64 {
        let (a, b) = (self.before(t), self.after(t));
        if t - a < b - t { a } else { b }
    }

    pub fn next(&self, t: f64) -> f64 {
        self.after(t + 2.0 * SAME)
    }

    pub fn previous(&self, t: f64) -> f64 {
        self.before(t - 2.0 * SAME)
    }

    /// How far after a sound this long the same one goes, to be in time.
    pub fn repeat(&self, long: f64) -> f64 {
        self.after((long - RINGS).max(2.0 * SAME))
    }

    /// The end of the bar a sound ends in.
    pub fn whole_bars(&self, end: f64) -> f64 {
        let bars = ((end - RINGS) / self.bar() - SAME).ceil();
        bars.max(1.0) * self.bar()
    }
}

/// The metronome. The first beat of a bar is higher.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Click {
    /// In frames.
    beat: f64,
    beats: i64,
    rate: f64,
}

impl Click {
    pub fn new(tempo: &Tempo, rate: u32) -> Self {
        let rate = f64::from(rate);
        Self {
            beat: tempo.beat() * rate,
            beats: i64::from(tempo.signature.beats),
            rate,
        }
    }

    /// At a frame, from the first of the first bar.
    pub fn at(&self, frame: i64) -> f32 {
        const LONG: f64 = 0.04;
        let mut beat = (frame as f64 / self.beat).round() as i64;
        let start = |beat: i64| (beat as f64 * self.beat).round() as i64;
        if start(beat) > frame {
            beat -= 1;
        }
        let t = (frame - start(beat)) as f64 / self.rate;
        if t >= LONG {
            return 0.0;
        }
        let (hz, loud) = match beat.rem_euclid(self.beats) {
            0 => (1600.0, 0.35),
            _ => (1000.0, 0.25),
        };
        let soft = (t / 0.001).min(1.0) * (1.0 - t / LONG) * (-t / 0.012).exp();
        ((TAU * hz * t).sin() * loud * soft) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tempo(bpm: f64, signature: &str, grid: Grid) -> Tempo {
        Tempo {
            bpm,
            signature: signature.parse().unwrap(),
            grid: Some(grid),
            ..Tempo::default()
        }
    }

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-5, "{a} is not {b}");
    }

    #[test]
    fn things_go_on_the_lines() {
        let t = tempo(120.0, "4/4", Grid::Quarter);
        near(t.bar(), 2.0);
        near(t.nearest(0.7), 0.5);
        near(t.nearest(0.8), 1.0);
        near(t.next(1.0), 1.5);
        near(t.previous(1.0), 0.5);
        near(t.next(1.2), 1.5);
        near(t.previous(1.2), 1.0);
        near(t.nearest(-0.6), -0.5);
        // In 3/4 a half note does not go over the bar.
        let t = tempo(60.0, "3/4", Grid::Half);
        near(t.after(2.5), 3.0);
        near(t.after(3.1), 5.0);
        near(t.before(4.9), 3.0);
        near(tempo(120.0, "6/8", Grid::Bar).bar(), 1.5);
        near(tempo(120.0, "4/4", Grid::EighthT).step(), 0.5 / 3.0);
        // Far away the lines are still where they are.
        let t = tempo(133.7, "4/4", Grid::SixteenthT);
        for n in [1, 999, 100_000] {
            let line = f64::from(n) * t.step();
            near(t.before(line), line);
            near(t.after(line), line);
        }
    }

    #[test]
    fn a_loop_comes_again_in_time() {
        let t = tempo(120.0, "4/4", Grid::Quarter);
        // Just as long, a little short, a little long, and a single beat.
        for (long, next) in [(2.0, 2.0), (1.9, 2.0), (2.03, 2.0), (0.2, 0.5), (0.01, 0.5)] {
            near(t.repeat(long), next);
        }
        near(t.whole_bars(3.9), 4.0);
        near(t.whole_bars(4.03), 4.0);
        near(t.whole_bars(4.3), 6.0);
        near(t.whole_bars(0.0), 2.0);
    }

    #[test]
    fn a_signature_is_read_as_it_is_written() {
        for s in ["4/4", "6/8", "13/16"] {
            assert_eq!(s.parse::<Signature>().unwrap().to_string(), s);
        }
        for s in ["", "4", "0/4", "4/3", "x/4"] {
            assert!(s.parse::<Signature>().is_err());
        }
        assert!(tempo(0.0, "4/4", Grid::Bar).check().is_err());
        assert!(tempo(f64::NAN, "4/4", Grid::Bar).check().is_err());
        for g in Grid::ALL {
            assert_eq!(Grid::named(g.name()), Some(g));
        }
    }

    #[test]
    fn it_clicks_at_each_beat() {
        let c = Click::new(&tempo(130.0, "3/4", Grid::Bar), 48_000);
        let beat = 48_000.0 * 60.0 / 130.0;
        let loud = |n: i64| {
            let from = (n as f64 * beat).round() as i64;
            (from..from + 480)
                .map(|f| c.at(f).abs())
                .fold(0.0, f32::max)
        };
        // Before the start too: it is counted in.
        for n in [-3, 0, 3, 300] {
            assert!(loud(n) > loud(n + 1) && loud(n + 1) > 0.05);
        }
        let between = (3000..20_000).map(|f| c.at(f));
        assert!(between.into_iter().all(|s| s == 0.0));
    }
}
