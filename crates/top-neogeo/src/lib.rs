// SPDX-License-Identifier: MPL-2.0
//! Neo Geo cartridge systems: the AES home console and the MVS arcade boards.
//!
//! Only specifications exist so far (M-NG). [`board`] is S-NG-SYS (#836): the
//! 68000 and Z80 buses, system registers, interrupts, clocks and firmware
//! roles. S-NG-MVS (#845) is split over [`mvs`] (DIPs, coins, test and
//! service, backup RAM, controller select and peripherals), [`rtc`] (the
//! uPD4990A calendar), [`card`] (the 2 KiB memory card) and [`slots`] (slot
//! switching, LED displays and marquee). The cartridge board and the
//! composition arrive in later cuts.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

pub mod board;
pub mod card;
pub mod mvs;
pub mod rtc;
pub mod slots;
