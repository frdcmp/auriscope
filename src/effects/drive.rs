//! Drive: a warm distortion. It is as rough on a quiet sound as on a loud one,
//! for it is driven from the loudest peak, and so needs the whole sound.

use super::dsp::{self, Shape};
use super::{Effect, Group, Kind, Work, each, mix, p, peak};

pub const KIND: Kind = Kind {
    key: "drive",
    label: "Drive",
    group: Group::Distortion,
    about: "Warm distortion, for a rough voice",
    params: &[p("amount", 3.0, 0.1, 30.0, ""), p("wet", 1.0, 0.0, 1.0, "")],
    files: &[],
    work: Work::Whole(drive),
    tail: None,
    times: None,
    trouble: None,
    ready: None,
};

fn drive(e: &Effect, ch: Vec<Vec<f32>>, rate: f64) -> Vec<Vec<f32>> {
    let peak = peak(&ch);
    let k = e.get("amount") as f32;
    each(ch, |x| {
        // Leaning to one side is what makes it warm; then the lean is
        // taken away again.
        let lean = 0.1f32.tanh();
        let y: Vec<f32> = x
            .iter()
            .map(|s| (s / peak * k + 0.1).tanh() - lean)
            .collect();
        let y = dsp::filter(&y, Shape::HighPass, 20.0, 0.7, rate);
        let y: Vec<f32> = y.iter().map(|s| s / k.tanh() * peak).collect();
        mix(x, &y, e.get("wet"))
    })
}
