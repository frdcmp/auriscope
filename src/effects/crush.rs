//! Bit crusher: fewer steps of loudness, and a sample held for as long as a
//! lower rate would.

use super::{Effect, Group, Kind, Run, Work, p};

pub const KIND: Kind = Kind {
    key: "crush",
    label: "Bit crusher",
    group: Group::Distortion,
    about: "Low bit depth and sample rate, like an old console",
    params: &[
        p("bits", 8.0, 1.0, 16.0, "bit"),
        p("rate_hz", 11025.0, 500.0, 48000.0, "Hz"),
    ],
    files: &[],
    work: Work::Live(|_, rate, channels| {
        Box::new(Crush {
            rate,
            held: vec![(1.0, 0.0); channels],
        })
    }),
    tail: None,
    times: None,
    trouble: None,
    ready: None,
};

struct Crush {
    rate: f64,
    /// The phase and the value that is held, for each channel.
    held: Vec<(f64, f32)>,
}

impl Run for Crush {
    fn run(&mut self, e: &Effect, ch: &mut [Vec<f32>], n: usize) {
        let steps = 2f64.powf(e.get("bits") - 1.0) as f32;
        let step = e.get("rate_hz") / self.rate;
        for ((phase, held), x) in self.held.iter_mut().zip(ch) {
            for s in &mut x[..n] {
                *phase += step;
                if *phase >= 1.0 {
                    *phase = phase.fract();
                    *held = (*s * steps).round() / steps;
                }
                *s = *held;
            }
        }
    }
}
