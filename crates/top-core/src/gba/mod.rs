// SPDX-License-Identifier: MPL-2.0
//! Game Boy Advance family (M-GBA, epic #458).
//!
//! The submodule headers are the hardware specification. `System<Gba>` lands with
//! C-BOARD1 (issue #484). The PPU is `top-agb-ppu`, the CPU is `top-arm` and the PSG is
//! the AGB variant of `top-gb-apu`.

pub mod board;
pub mod cart;
pub mod dma;
pub mod firmware;
pub mod irq;
pub mod sio;
pub mod sound;
pub mod timers;
