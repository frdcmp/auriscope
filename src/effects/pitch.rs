//! Pitch: higher or lower, as long as it was.

use super::{Group, Kind, Work, dsp, p};

pub const KIND: Kind = Kind {
    key: "pitch",
    label: "Pitch",
    group: Group::Pitch,
    about: "Higher or lower, same length",
    params: &[p("semitones", -4.0, -24.0, 24.0, "st")],
    files: &[],
    work: Work::Whole(|e, ch, rate| dsp::pitch(&ch, e.get("semitones"), rate)),
    tail: None,
    times: None,
    trouble: None,
    ready: None,
};
