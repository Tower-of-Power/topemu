// SPDX-License-Identifier: MPL-2.0
//! Tracker model, v1 file formats and scheduled Mega Drive playback.
//! See docs/specs/music/engine.md and docs/specs/music/topsong-format.md.
#![deny(clippy::float_arithmetic)]

pub mod adpcm_a;
pub mod adpcm_b;
pub mod compiler;
pub mod driver;
pub mod echo;
pub mod format;
pub mod midi;
mod model;
pub mod nsf;
pub mod patch;
pub mod render;
pub mod rom;
pub mod vgm;
pub mod wav_import;
pub mod xgm;

pub use model::*;
