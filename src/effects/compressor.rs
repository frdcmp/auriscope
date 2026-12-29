//! Compressor: what is over a threshold is brought down by a ratio. It grips at
//! once and lets go slowly.

use super::{Effect, Group, Kind, Run, Work, amp, p};

pub const KIND: Kind = Kind {
    key: "compressor",
    label: "Compressor",
    group: Group::Level,
    about: "Evens out loud and quiet parts",
    params: &[
        p("over_db", -20.0, -60.0, 0.0, "dB"),
        p("ratio", 4.0, 1.0, 20.0, ""),
        p("makeup_db", 0.0, 0.0, 30.0, "dB"),
    ],
    files: &[],
    work: Work::Live(|_, rate, _| {
        Box::new(Compressor {
            rate,
            level: 0.0,
            gain: 1.0,
        })
    }),
    tail: None,
    times: None,
    trouble: None,
    ready: None,
};

struct Compressor {
    rate: f64,
    level: f32,
    gain: f32,
}

impl Run for Compressor {
    fn run(&mut self, e: &Effect, ch: &mut [Vec<f32>], n: usize) {
        let rate = self.rate;
        let threshold = e.get("over_db") as f32;
        let (ratio, makeup) = (e.get("ratio").max(1.0) as f32, amp(e.get("makeup_db")));
        let release = (-1.0 / (rate * 0.05)).exp() as f32;
        let speed = |secs: f64| 1.0 - (-1.0 / (rate * secs)).exp() as f32;
        let (fast, slow) = (speed(0.005), speed(0.035));
        let (level, gain) = (&mut self.level, &mut self.gain);
        for i in 0..n {
            let now = ch.iter().fold(0f32, |m, c| m.max(c[i].abs()));
            *level = now.max(*level * release);
            let db = 20.0 * level.max(1e-6).log10();
            let want = match db > threshold {
                true => amp(f64::from((threshold - db) * (1.0 - 1.0 / ratio))),
                false => 1.0,
            };
            *gain += (want - *gain) * if want < *gain { fast } else { slow };
            let by = *gain * makeup;
            ch.iter_mut().for_each(|c| c[i] *= by);
        }
    }
}
