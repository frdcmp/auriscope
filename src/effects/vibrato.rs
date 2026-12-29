//! Vibrato: the sound is read from a little back, nearer and farther in turn.

use super::dsp::{BACK_SECS, Past, Wobble, sine};
use super::{Effect, Group, Kind, Run, Work, p};

pub const KIND: Kind = Kind {
    key: "vibrato",
    label: "Vibrato",
    group: Group::Modulation,
    about: "The pitch wobbles",
    params: &[
        p("hz", 5.0, 0.1, 20.0, "Hz"),
        p("depth_ms", 2.0, 0.0, 10.0, "ms"),
    ],
    files: &[],
    work: Work::Live(|_, rate, channels| {
        Box::new(Vibrato {
            rate,
            wobble: Wobble::default(),
            lines: vec![Past::new((rate * BACK_SECS) as usize); channels],
        })
    }),
    tail: None,
    times: None,
    trouble: None,
    ready: None,
};

struct Vibrato {
    rate: f64,
    wobble: Wobble,
    lines: Vec<Past>,
}

impl Run for Vibrato {
    fn run(&mut self, e: &Effect, ch: &mut [Vec<f32>], n: usize) {
        let turn = self.wobble.block(e.get("hz"), self.rate, n);
        let depth = e.get("depth_ms") / 1000.0 * self.rate;
        for (line, x) in self.lines.iter_mut().zip(ch) {
            for (i, s) in x[..n].iter_mut().enumerate() {
                let y = line.at(3.0 + depth * (1.0 + f64::from(sine(turn(i)))));
                line.push(*s);
                *s = y;
            }
        }
    }
}
