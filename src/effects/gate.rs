//! Gate: silence under a threshold. It opens at once and closes slowly.

use super::{Effect, Group, Kind, Run, Work, p};

pub const KIND: Kind = Kind {
    key: "gate",
    label: "Gate",
    group: Group::Level,
    about: "Silences what is quieter than a threshold",
    params: &[p("under_db", -45.0, -90.0, 0.0, "dB")],
    files: &[],
    work: Work::Live(|_, rate, _| {
        Box::new(Gate {
            rate,
            level: 0.0,
            gain: 0.0,
        })
    }),
    tail: None,
    times: None,
    trouble: None,
    ready: None,
};

struct Gate {
    rate: f64,
    level: f32,
    gain: f32,
}

impl Run for Gate {
    fn run(&mut self, e: &Effect, ch: &mut [Vec<f32>], n: usize) {
        let rate = self.rate;
        let threshold = e.get("under_db") as f32;
        let release = (-1.0 / (rate * 0.05)).exp() as f32;
        let speed = |secs: f64| 1.0 - (-1.0 / (rate * secs)).exp() as f32;
        let (fast, slow) = (speed(0.005), speed(0.035));
        let (level, gain) = (&mut self.level, &mut self.gain);
        for i in 0..n {
            let now = ch.iter().fold(0f32, |m, c| m.max(c[i].abs()));
            *level = now.max(*level * release);
            let db = 20.0 * level.max(1e-6).log10();
            let want = if db < threshold { 0.0 } else { 1.0 };
            *gain += (want - *gain) * if want >= *gain { fast } else { slow };
            let by = *gain;
            ch.iter_mut().for_each(|c| c[i] *= by);
        }
    }
}
