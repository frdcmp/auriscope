//! Speed: faster or slower, as a tape is, and so higher or lower.

use super::{Effect, Group, Kind, Work, dsp, each, p};

pub const KIND: Kind = Kind {
    key: "speed",
    label: "Speed",
    group: Group::Pitch,
    about: "Faster or slower like a tape, pitch included",
    params: &[p(TIMES, 0.8, 0.25, 4.0, "x")],
    files: &[],
    work: Work::Whole(|e, ch, rate| each(ch, |x| dsp::resample(x, e.get(TIMES), rate))),
    tail: None,
    times: Some(|e: &Effect| 1.0 / e.get(TIMES)),
    trouble: None,
    ready: None,
};

const TIMES: &str = "times";
