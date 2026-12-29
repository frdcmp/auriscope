//! Chorus: the sound with a copy of it a little late, nearer and farther in
//! turn; left and right a quarter of a turn apart.

use std::f64::consts::TAU;

use super::dsp::{BACK_SECS, Past, Wobble};
use super::{Effect, Group, Kind, Run, Work, p};

pub const KIND: Kind = Kind {
    key: "chorus",
    label: "Chorus",
    group: Group::Modulation,
    about: "Sounds like several voices together",
    params: &[
        p("depth_ms", 3.0, 0.0, 20.0, "ms"),
        p("hz", 0.6, 0.05, 10.0, "Hz"),
        p("wet", 0.5, 0.0, 1.0, ""),
    ],
    files: &[],
    work: Work::Live(|_, rate, channels| {
        Box::new(Chorus {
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

struct Chorus {
    rate: f64,
    wobble: Wobble,
    lines: Vec<Past>,
}

impl Run for Chorus {
    fn run(&mut self, e: &Effect, ch: &mut [Vec<f32>], n: usize) {
        let rate = self.rate;
        let turn = self.wobble.block(e.get("hz"), rate, n);
        let base = rate * 0.008;
        let depth = e.get("depth_ms") / 1000.0 * rate;
        let wet = e.get("wet") as f32;
        for (side, (line, x)) in self.lines.iter_mut().zip(ch).enumerate() {
            for (i, s) in x[..n].iter_mut().enumerate() {
                let turn = turn(i) + side as f64 * 0.25;
                let late = base + depth * (0.5 + 0.5 * (TAU * turn).sin());
                let y = line.at(late);
                line.push(*s);
                *s = *s * (1.0 - wet) + y * wet;
            }
        }
    }
}
