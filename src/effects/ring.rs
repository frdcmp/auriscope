//! Ring modulator: the sound times a sine.

use super::dsp::{Wobble, sine};
use super::{Effect, Group, Kind, Run, Work, p};

pub const KIND: Kind = Kind {
    key: "ring",
    label: "Ring modulator",
    group: Group::Distortion,
    about: "Metallic, robot voices",
    params: &[
        p("hz", 60.0, 1.0, 4000.0, "Hz"),
        p("wet", 1.0, 0.0, 1.0, ""),
    ],
    files: &[],
    work: Work::Live(|_, rate, _| Box::new(Ring(rate, Wobble::default()))),
    tail: None,
    times: None,
    trouble: None,
    ready: None,
};

/// The rate, and where the sine is.
struct Ring(f64, Wobble);

impl Run for Ring {
    fn run(&mut self, e: &Effect, ch: &mut [Vec<f32>], n: usize) {
        let turn = self.1.block(e.get("hz"), self.0, n);
        let wet = e.get("wet") as f32;
        for x in ch {
            for (i, s) in x[..n].iter_mut().enumerate() {
                *s = *s * (1.0 - wet) + *s * sine(turn(i)) * wet;
            }
        }
    }
}
