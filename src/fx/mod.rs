//! Effects. Their sound lives in the runedsp crate (`runedsp::fx`): insert
//! slots on every track and on the master, and the shared reverb the tracks
//! feed through their sends. What is here is the DAW's part: effect presets
//! as files.
//!
//! A track's signal path: instrument -> insert slots 1..4 -> fader and pan
//! -> master, plus a post-fader send to the reverb, whose return also goes
//! to the master. The master runs its own slots before its fader and the
//! safety limiter.

pub use runedsp::fx::*;

pub mod presets;
