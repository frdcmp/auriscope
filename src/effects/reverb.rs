//! Reverb: the sound of a space, from echoes that feed themselves (combs) and
//! three that blur them (all-passes); left and right hear two sides of it.

use super::dsp::{Comb, Pass, Past};
use super::{Effect, Group, Kind, Run, Work, p};

pub const KIND: Kind = Kind {
    key: "reverb",
    label: "Reverb",
    group: Group::Space,
    about: "The sound of a space: room, hall, cave",
    params: &[
        p(SIZE, 0.5, 0.0, 1.0, ""),
        p("tail_secs", 1.2, 0.1, 15.0, "s"),
        p("dark", 0.4, 0.0, 0.98, ""),
        p(PRE, 0.0, 0.0, LONGEST_PRE_MS, "ms"),
        p("wet", 0.3, 0.0, 1.0, ""),
    ],
    files: &[],
    work: Work::Live(|e, rate, channels| {
        let rooms = (0..channels).map(|side| Room::new(e, side, rate));
        Box::new(Reverb {
            rate,
            rooms: rooms.collect(),
        })
    }),
    tail: Some(|e| e.get(PRE) / 1000.0 + e.get("tail_secs")),
    times: None,
    trouble: None,
    ready: None,
};

const SIZE: &str = "size";
const PRE: &str = "pre_ms";
const LONGEST_PRE_MS: f64 = 500.0;

struct Room {
    size: f64,
    combs: Vec<Comb>,
    passes: Vec<Pass>,
    pre: Past,
}

impl Room {
    fn new(e: &Effect, side: usize, rate: f64) -> Self {
        let size = e.get(SIZE);
        Self {
            size,
            combs: Comb::all(size, side * 23, rate),
            passes: Pass::all(side * 23, rate),
            pre: Past::new((LONGEST_PRE_MS / 1000.0 * rate) as usize + 2),
        }
    }
}

struct Reverb {
    rate: f64,
    rooms: Vec<Room>,
}

impl Run for Reverb {
    fn run(&mut self, e: &Effect, ch: &mut [Vec<f32>], n: usize) {
        let rate = self.rate;
        let (tail, wet) = (e.get("tail_secs"), e.get("wet") as f32);
        let dark = e.get("dark") as f32;
        let pre = (e.get(PRE) / 1000.0 * rate) as usize;
        for (room, x) in self.rooms.iter_mut().zip(ch) {
            room.combs.iter_mut().for_each(|c| c.last(tail, rate));
            for s in &mut x[..n] {
                room.pre.push(*s);
                let dry = room.pre.ago(pre + 1);
                let y = room.combs.iter_mut().map(|c| c.step(dry, dark)).sum();
                let y = room.passes.iter_mut().fold(y, |y, p| p.step(y));
                *s = y * wet * 1.5 + *s * (1.0 - wet * 0.5);
            }
        }
    }

    /// Another size is another room.
    fn turn(&mut self, e: &Effect) -> bool {
        self.rooms.iter().all(|r| r.size == e.get(SIZE))
    }
}
