// SPDX-License-Identifier: MPL-2.0
//! Neo Geo cartridge systems: the AES home console and the MVS arcade boards.
//!
//! [`board`] is S-NG-SYS (#836): the
//! 68000 and Z80 buses, system registers, interrupts, clocks and firmware
//! roles. S-NG-MVS (#845) is split over [`mvs`] (DIPs, coins, test and
//! service, backup RAM, controller select and peripherals), [`rtc`] (the
//! uPD4990A calendar), [`card`] (the 2 KiB memory card) and [`slots`] (slot
//! switching, LED displays and marquee). I-NG-CORE1 (#874) adds the board
//! logic that those specifications describe and tests it here: [`map`] (the
//! 68000 address map and wait states), [`latch`], [`irq`], [`link`] (command,
//! reply and NMI), [`watchdog`], [`regs`] (inputs and the register file),
//! [`fetch`] and [`pcm`] (the LSPC and OPNB adapters of a cartridge) and
//! [`profile`] (the AES and MVS profiles and their firmware). I-NG-MVS1 (#881)
//! adds the cabinet devices to [`mvs`] (coin counters, lockouts, DIP classes,
//! backup RAM indexing) and the uPD4990A chip model to [`rtc`]. I-NG-CARD1
//! (#883) adds the 2 KiB JEIDA memory-card slot model to [`card`]. I-NG-LINK1
//! (#1063) adds the cartridge multi-play link window stub to [`cart_link`], and
//! I-NG-LINK2 (#1065) the microcontroller behind it on a link cable to [`comm`]
//! and that cable to [`link_cable`].
//! I-NG-PROT1 (#910) adds the small cartridge protection devices (`PRO-CT0`,
//! KOF98 header overlay and Metal Slug X serial) to [`protection`].
//! I-NG-CARTRAM (#923) adds the `BrezzaSoft` 8 KiB battery RAM address map and
//! V-Liner input ports to [`cart_ram`]. I-NG-VARIANTS (#929) adds the explicit
//! board-variant table to [`variant`]. It includes AES-PAL and early `LSPC-A0`
//! boards. Only `MV-1T` and `MV-1ACH` remain unavailable. I-NG-PAD2 (#931) adds the
//! `$380001` controller-select mux and special peripherals (mahjong panel,
//! Irritating Maze trackball, `kizuna4p` `NEO-FTC1B` splitter and Pop 'n Bounce
//! dial) to [`peripherals`]. I-NG-SLOTS1 (#927) adds the multi-slot selector
//! and LED/marquee display model to [`slots`] and enables `MV-2B` through
//! `MV-6F`. [`sound_player`] (T-NEO-DBG5) runs the sound half of a board alone.
//! The composition lives in `top_core::neogeo`, which re-exports this crate. The
//! cartridge side of the connector is `top_cart::neogeo`.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

pub mod board;
pub mod card;
pub mod cart_link;
pub mod cart_ram;
pub mod comm;
pub mod fetch;
pub mod inspect;
pub mod irq;
pub mod latch;
pub mod link;
pub mod link_cable;
pub mod map;
pub mod mvs;
pub mod pcm;
pub mod peripherals;
pub mod profile;
pub mod protection;
pub mod regs;
pub mod rtc;
pub mod slots;
pub mod sound_player;
pub mod variant;
pub mod watchdog;
