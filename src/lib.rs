//! Auriscope — audio player and analyser.
//!
//! The library crate holds everything that is not the window: decoding,
//! playback, and analysis. The UI in the binary crate only draws.

pub mod analysis;
pub mod audio;
pub mod edit;
pub mod effects;
pub mod export;
pub mod instrument;
pub mod midi;
pub mod mix;
pub mod plot;
pub mod project;
pub mod report;
pub mod scan;
pub mod sheet;
pub mod take;
pub mod tempo;
