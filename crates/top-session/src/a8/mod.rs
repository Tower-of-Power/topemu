// SPDX-License-Identifier: MPL-2.0
//! Atari XEGS session layer (ADR-0039 §§6–8).

mod palette;
mod present;

pub use palette::a8_pal_colour;
pub use present::{A8Crop, A8PalPicture};
