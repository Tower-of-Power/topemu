// SPDX-License-Identifier: MPL-2.0
//! Host-side nominal Z80 schedule for the driver in player.s.
//!
//! See firmware/md-sound/player.s:14–40 (entry), :51–55 (DAC),
//! :58–86 (YM), :88–99 (PSG, whose bridge effect precedes retirement by 3 T),
//! and :127–157 (slot tail, end marker and HALT).

pub const MCLK_PER_T: u64 = 15;
pub const FIRST_SLOT: u64 = 60;
pub const PLAIN_SLOT: u64 = 121;
pub const DAC_SLOT: u64 = 315;
pub const DAC_DATA: u64 = 29;
pub const PLAIN_FM: u64 = 60;
pub const DAC_FM: u64 = 125;
pub const FM_DATA: u64 = 27;
pub const DAC_RESELECT: u64 = 252;
pub const PLAIN_PSG: u64 = 79;
pub const DAC_PSG: u64 = 118;
pub const HALT_TAIL: u64 = 13 + 8;
