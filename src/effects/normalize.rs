//! Normalise: the loudest peak to a set level. It needs the whole sound to know
//! which is the loudest.

use super::{Effect, Group, Kind, Work, amp, p, peak};

pub const KIND: Kind = Kind {
    key: "normalize",
    label: "Normalise",
    group: Group::Level,
    about: "Brings the loudest peak to a set level",
    params: &[p("peak_db", -1.0, -40.0, 0.0, "dB")],
    files: &[],
    work: Work::Whole(normalize),
    tail: None,
    times: None,
    trouble: None,
    ready: None,
};

fn normalize(e: &Effect, mut ch: Vec<Vec<f32>>, _rate: f64) -> Vec<Vec<f32>> {
    let by = amp(e.get("peak_db")) / peak(&ch);
    ch.iter_mut().flatten().for_each(|s| *s *= by);
    ch
}
