// SPDX-License-Identifier: MPL-2.0
//! # Tile accelerator input
//!
//! ## Overview
//!
//! The program feeds the tile accelerator in units of 32 bytes, by
//! store-queue bursts or by channel 2 DMA. The parameter formats are in
//! [`top_pvr2_format::param`]; this module holds the addresses of the three
//! input paths and what the input stage remembers between units. (official
//! \[1] §3.4, confidence high)
//!
//! ## Known unknowns
//!
//! U-5224 (behaviour after an illegal parameter and on overflow of the
//! object-list or parameter area).
//!
//! ## References
//!
//! See `param.rs` of `top-pvr2-format`.

use top_pvr2_format::param::{ListType, TileRect};
use top_state::Pod;

/// Physical address of the TA FIFO polygon path.
pub const FIFO_POLYGON: u32 = 0x1000_0000;
/// Physical address of the TA FIFO YUV converter path.
pub const FIFO_YUV: u32 = 0x1080_0000;
/// Physical address of the TA FIFO direct texture path.
pub const FIFO_TEXTURE: u32 = 0x1100_0000;
/// Number of 32-bit words in one TA input unit.
pub const UNIT_WORDS: usize = 8;

/// What the TA input stage remembers between units.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
pub struct InputState {
    /// The list that is open.
    #[id(1)]
    pub list: Option<ListType>,
    /// Bit `n` set: list type `n` was completed in this frame.
    #[id(2)]
    pub lists_done: u8,
    /// PCW of the last polygon or sprite global parameter.
    #[id(3)]
    pub global_pcw: u32,
    /// Current user tile clip.
    #[id(4)]
    pub user_clip: TileRect,
    /// True while the second unit of a 16-word parameter is expected.
    #[id(5)]
    pub second_half: bool,
    /// First unit of a 16-word parameter, kept until the second arrives.
    #[id(6)]
    pub held: [u32; UNIT_WORDS],
}
