//! The effects that work on a sound as it goes by, a block at a time. Playing
//! and exporting run the same ones, so the file is what was heard.

use super::{Effect, Work};

/// What one of them remembers between blocks, and what it does with them.
pub trait Run: Send {
    /// Works on the first `n` samples of each channel, in place.
    fn run(&mut self, e: &Effect, ch: &mut [Vec<f32>], n: usize);

    /// Its knobs moved to `e`. `false`: what it remembers is no good any more,
    /// and it begins again.
    fn turn(&mut self, _e: &Effect) -> bool {
        true
    }

    /// Forgets what went by, as it is. `false`: it can't, and is made anew.
    fn clear(&mut self) -> bool {
        false
    }
}

/// Makes one of them, for a rate and a number of channels.
pub type Start = fn(&Effect, f64, usize) -> Box<dyn Run>;

/// An effect at work.
pub struct Live {
    effect: Effect,
    rate: f64,
    channels: usize,
    start: Start,
    state: Box<dyn Run>,
}

impl Live {
    /// `None` for an effect that needs the whole sound, see [`Effect::whole`].
    pub fn new(effect: &Effect, rate: f64, channels: usize) -> Option<Self> {
        let Work::Live(start) = effect.kind.work else {
            return None;
        };
        Some(Self {
            effect: effect.clone(),
            rate,
            channels,
            start,
            state: start(effect, rate, channels),
        })
    }

    /// Forgets what went by.
    pub fn clear(&mut self) {
        if !self.state.clear() {
            self.restart();
        }
    }

    fn restart(&mut self) {
        self.state = (self.start)(&self.effect, self.rate, self.channels);
    }

    /// The same effect with its knobs moved: what rings goes on ringing.
    /// `false`: it is another effect.
    pub fn turn(&mut self, effect: &Effect) -> bool {
        if effect.kind.key != self.effect.kind.key {
            return false;
        }
        if *effect == self.effect {
            return true;
        }
        self.effect = effect.clone();
        if !self.state.turn(effect) {
            self.restart();
        }
        true
    }

    /// Works on the first `n` samples of each channel, in place.
    pub fn run(&mut self, ch: &mut [Vec<f32>], n: usize) {
        self.state.run(&self.effect, ch, n);
    }
}
