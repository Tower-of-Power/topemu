// SPDX-License-Identifier: MPL-2.0
//! Host-side nominal Z80 schedule for the driver in player.s.
//!
//! See player.s:12–28 (entry and DAC), :31–53 (YM), :61–72
//! (PSG, whose MD bridge effect precedes retirement by 3 T), and
//! :103–111 (slot padding, end marker and HALT).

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
