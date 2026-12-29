//! Double: a second voice at another pitch, a little later, under the first.

use super::{Effect, Group, Kind, Work, amp, dsp, p};

pub const KIND: Kind = Kind {
    key: "double",
    label: "Double",
    group: Group::Pitch,
    about: "Adds a second voice at another pitch",
    params: &[
        p("semitones", -12.0, -24.0, 24.0, "st"),
        p("delay_ms", 12.0, 0.0, 200.0, "ms"),
        p("db", -6.0, -40.0, 12.0, "dB"),
    ],
    files: &[],
    work: Work::Whole(double),
    tail: None,
    times: None,
    trouble: None,
    ready: None,
};

fn double(e: &Effect, mut ch: Vec<Vec<f32>>, rate: f64) -> Vec<Vec<f32>> {
    let n = ch[0].len();
    let second = dsp::pitch(&ch, e.get("semitones"), rate);
    let late = (e.get("delay_ms") / 1000.0 * rate) as usize;
    let gain = amp(e.get("db"));
    for (a, b) in ch.iter_mut().zip(&second) {
        a.resize(n + late, 0.0);
        let late = a[late..].iter_mut().zip(b);
        late.for_each(|(o, s)| *o += s * gain);
    }
    ch
}
