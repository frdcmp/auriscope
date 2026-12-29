//! Stretch: longer or shorter, at the same pitch.

use super::{Effect, Group, Kind, Work, dsp, p};

pub const KIND: Kind = Kind {
    key: "stretch",
    label: "Stretch",
    group: Group::Pitch,
    about: "Longer or shorter, same pitch",
    params: &[p(TIMES, 1.3, 0.25, 4.0, "x")],
    files: &[],
    work: Work::Whole(|e, ch, rate| dsp::stretch(&ch, e.get(TIMES), rate)),
    tail: None,
    times: Some(|e: &Effect| e.get(TIMES)),
    trouble: None,
    ready: None,
};

const TIMES: &str = "times";
