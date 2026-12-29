//! Reverse: from the end to the beginning.

use super::{Group, Kind, Work, each};

pub const KIND: Kind = Kind {
    key: "reverse",
    label: "Reverse",
    group: Group::Pitch,
    about: "Plays it backwards",
    params: &[],
    files: &[],
    work: Work::Whole(|_, ch, _| each(ch, |x| x.iter().rev().copied().collect())),
    tail: None,
    times: None,
    trouble: None,
    ready: None,
};
