// SPDX-License-Identifier: MPL-2.0
//! Cartridge facade over `top-a2600`.
//!
//! The cartridge bus, every mapper scheme and the Supercharger tape live in
//! `crates/top-a2600/src/cart/`. The board, scheduler, state adapters and
//! debugger stay in `top-core::a2600`.

pub use top_a2600::cart::*;
