//! The Equaliser: any number of bands, each a filter.

use serde::{Deserialize, Serialize};

use super::dsp::{self, Biquad, Shape};
use super::{Effect, Group, Kind, Run, Work};

pub const KIND: Kind = Kind {
    key: "eq",
    label: "Equaliser",
    group: Group::Tone,
    about: "Boosts or cuts frequencies, with any number of bands",
    params: &[],
    files: &[],
    work: Work::Live(Eq::start),
    tail: None,
    times: None,
    trouble: None,
    ready: None,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BandKind {
    Bell,
    LowShelf,
    HighShelf,
    /// Takes away what is under `hz`.
    LowCut,
    /// Takes away what is over `hz`.
    HighCut,
}

impl BandKind {
    pub const ALL: [BandKind; 5] = [
        BandKind::LowCut,
        BandKind::LowShelf,
        BandKind::Bell,
        BandKind::HighShelf,
        BandKind::HighCut,
    ];

    pub fn label(self) -> &'static str {
        match self {
            BandKind::Bell => "Bell",
            BandKind::LowShelf => "Low shelf",
            BandKind::HighShelf => "High shelf",
            BandKind::LowCut => "Low cut",
            BandKind::HighCut => "High cut",
        }
    }
}

/// One band of an equaliser.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Band {
    pub kind: BandKind,
    pub hz: f64,
    /// How much up or down; the cuts have none.
    #[serde(default)]
    pub db: f64,
    #[serde(default = "band_q")]
    pub q: f64,
}

fn band_q() -> f64 {
    0.7
}

impl Band {
    pub fn shape(&self) -> Shape {
        match self.kind {
            BandKind::Bell => Shape::Bell(self.db),
            BandKind::LowShelf => Shape::LowShelf(self.db),
            BandKind::HighShelf => Shape::HighShelf(self.db),
            BandKind::LowCut => Shape::HighPass,
            BandKind::HighCut => Shape::LowPass,
        }
    }
}

/// What a whole equaliser does to one frequency, in dB.
pub fn eq_response_db(bands: &[Band], rate: f64, at_hz: f64) -> f64 {
    bands
        .iter()
        .map(|b| dsp::response_db(b.shape(), b.hz, b.q, rate, at_hz))
        .sum()
}

struct Eq {
    rate: f64,
    channels: usize,
    /// For each band, one for each channel.
    bands: Vec<Vec<Biquad>>,
}

impl Eq {
    fn start(e: &Effect, rate: f64, channels: usize) -> Box<dyn Run> {
        let bands = filters(e, rate, channels);
        Box::new(Self {
            rate,
            channels,
            bands,
        })
    }
}

fn filters(e: &Effect, rate: f64, channels: usize) -> Vec<Vec<Biquad>> {
    let bands = e.bands.iter();
    bands
        .map(|b| vec![Biquad::new(b.shape(), b.hz, b.q, rate); channels])
        .collect()
}

impl Run for Eq {
    fn run(&mut self, _: &Effect, ch: &mut [Vec<f32>], n: usize) {
        for band in &mut self.bands {
            for (f, x) in band.iter_mut().zip(ch.iter_mut()) {
                f.run(&mut x[..n]);
            }
        }
    }

    /// The filters keep what they hold, with their new curves.
    fn turn(&mut self, e: &Effect) -> bool {
        let fresh = filters(e, self.rate, self.channels);
        let bands = &mut self.bands;
        bands.truncate(fresh.len());
        for (i, new) in fresh.into_iter().enumerate() {
            match bands.get_mut(i) {
                Some(old) => {
                    for (o, n) in old.iter_mut().zip(new) {
                        o.k = n.k;
                    }
                }
                None => bands.push(new),
            }
        }
        true
    }
}
