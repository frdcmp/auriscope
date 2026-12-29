//! Tremolo: the volume goes up and down.

use super::dsp::{Wobble, sine};
use super::{Effect, Group, Kind, Run, Work, p};

pub const KIND: Kind = Kind {
    key: "tremolo",
    label: "Tremolo",
    group: Group::Modulation,
    about: "The volume wobbles",
    params: &[p("hz", 5.0, 0.1, 60.0, "Hz"), p("depth", 0.6, 0.0, 1.0, "")],
    files: &[],
    work: Work::Live(|_, rate, _| Box::new(Tremolo(rate, Wobble::default()))),
    tail: None,
    times: None,
    trouble: None,
    ready: None,
};

/// The rate, and where the wobble is.
struct Tremolo(f64, Wobble);

impl Run for Tremolo {
    fn run(&mut self, e: &Effect, ch: &mut [Vec<f32>], n: usize) {
        let turn = self.1.block(e.get("hz"), self.0, n);
        let d = e.get("depth") as f32;
        for x in ch {
            for (i, s) in x[..n].iter_mut().enumerate() {
                *s *= 1.0 - d * (0.5 + 0.5 * sine(turn(i)));
            }
        }
    }
}
