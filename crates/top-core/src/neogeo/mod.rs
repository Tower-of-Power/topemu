// SPDX-License-Identifier: MPL-2.0
//! Neo Geo AES/MVS composition boundary (ADR-0021).
//!
//! Board devices live in `top-neogeo`. Keep the system integration here
//! so the family crate can be built and tested independently.

pub use top_neogeo::{board, card, mvs, rtc, slots};
