//! Delay / echo: the sound again later, and again, each time quieter and darker.

use super::dsp::Past;
use super::{Effect, Group, Kind, Run, Work, p};

pub const KIND: Kind = Kind {
    key: "delay",
    label: "Delay / echo",
    group: Group::Space,
    about: "Repeats that fade away",
    params: &[
        p(TIME, 300.0, 1.0, LONGEST_MS, "ms"),
        p("feedback", 0.4, 0.0, 0.95, ""),
        p("dark", 0.3, 0.0, 0.98, ""),
        p("wet", 0.35, 0.0, 1.0, ""),
    ],
    files: &[],
    work: Work::Live(|_, rate, channels| {
        let line = Past::new((LONGEST_MS / 1000.0 * rate) as usize + 2);
        Box::new(Delay {
            rate,
            lines: vec![(line, 0.0); channels],
        })
    }),
    tail: Some(tail_secs),
    times: None,
    trouble: None,
    ready: None,
};

const TIME: &str = "time_ms";
const LONGEST_MS: f64 = 3000.0;

/// Until it has died by 40 dB, or by thirty seconds.
fn tail_secs(e: &Effect) -> f64 {
    let back = e.get("feedback");
    let times = if back > 0.01 {
        (0.01f64.ln() / back.ln()).ceil()
    } else {
        1.0
    };
    (e.get(TIME) / 1000.0 * (times + 1.0)).min(30.0)
}

struct Delay {
    rate: f64,
    /// For each channel, and the highs that were taken away so far.
    lines: Vec<(Past, f32)>,
}

impl Run for Delay {
    fn run(&mut self, e: &Effect, ch: &mut [Vec<f32>], n: usize) {
        let late = ((e.get(TIME) / 1000.0 * self.rate) as usize).max(1);
        let (back, dark) = (e.get("feedback") as f32, e.get("dark") as f32);
        let wet = e.get("wet") as f32;
        for ((line, low), x) in self.lines.iter_mut().zip(ch) {
            for s in &mut x[..n] {
                *low = line.ago(late) * (1.0 - dark) + *low * dark;
                line.push(*s + *low * back);
                *s += *low * wet;
            }
        }
    }
}
