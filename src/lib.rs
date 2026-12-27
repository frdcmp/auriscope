//! Auriscope — audio player and analyser.
//!
//! The library crate holds everything that is not the window: decoding,
//! playback, and analysis. The UI in the binary crate only draws.

pub mod analysis;
pub mod audio;
pub mod edit;
pub mod effects;
pub mod plot;
pub mod project;
pub mod report;
pub mod session;
pub mod sheet;
