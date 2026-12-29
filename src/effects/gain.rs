//! Gain: louder or quieter.

use super::{Effect, Group, Kind, Run, Work, amp, p};

pub const KIND: Kind = Kind {
    key: "gain",
    label: "Gain",
    group: Group::Level,
    about: "Turns the level up or down",
    params: &[p("db", 0.0, -60.0, 40.0, "dB")],
    files: &[],
    work: Work::Live(|_, _, _| Box::new(Gain)),
    tail: None,
    times: None,
    trouble: None,
    ready: None,
};

struct Gain;

impl Run for Gain {
    fn run(&mut self, e: &Effect, ch: &mut [Vec<f32>], n: usize) {
        let by = amp(e.get("db"));
        ch.iter_mut()
            .flat_map(|c| &mut c[..n])
            .for_each(|s| *s *= by);
    }
}
