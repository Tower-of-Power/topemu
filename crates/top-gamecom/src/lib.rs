// SPDX-License-Identifier: MPL-2.0
//! Tiger Game.com board: memory map, cartridge slots, keys, touch panel,
//! models and firmware.
//!
//! # Used in
//!
//! Tiger Game.com (1997, two cartridge slots) and Game.com Pocket Pro
//! (1999, one slot, with or without a front light).
//!
//! # Overview
//!
//! The board is a Sharp SM8521 microcomputer, a 256 KiB system ROM, one
//! or two cartridge connectors, a 200 x 160 four-level reflective LCD
//! under a resistive touch panel, eleven keys, a serial connector, a
//! speaker and a headphone jack \[8]\[9]. The processor core is
//! `top-sm85`. The on-chip peripherals (MMU, LCD controller, DMA, sound
//! generator, timers, UART, ports) belong to a later `top-sm8521` crate:
//! their register map is in a datasheet that was not obtained \[3], so
//! this crate holds only what the documents read establish, and the
//! machine assembly is `top-machine-gamecom` (plan §2).
//!
//! Evidence tags: `official (family)` = the Sharp data book for the
//! sibling parts \[1]; `single-source` = one community document;
//! `second-hand` = a page that says it summarises an emulator driver
//! \[5]; `inferred` = this crate's reading.
//!
//! # Register / port map
//!
//! ```text
//! Range          Content                               Evidence
//! 0000h..007Fh   register file                         official (family) [1]
//! 0080h..0FFFh   internal RAM (end not known, U-4426)  official (family) [1]
//! 1000h..1FFFh   internal mask ROM, 4 KiB              official [4], [1]
//! 2000h..3FFFh   banked window 0                       second-hand [5]
//! 4000h..5FFFh   banked window 1                       second-hand [5]
//! 6000h..7FFFh   banked window 2                       second-hand [5]
//! 8000h..9FFFh   banked window 3                       second-hand [5]
//! A000h..DFFFh   video RAM, 16 KiB                     second-hand [5]
//! E000h..FFFFh   extended RAM and I/O                  second-hand [5]
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Models.** The Pocket Pro has one slot instead of two. No other
//!    electrical difference is documented (U-4460).
//! 2. **Cartridges.** A cartridge is ROM on 21 address lines, from
//!    32 KiB to 2 MiB; a smaller ROM repeats across the space \[7]\[9].
//!    The firmware reads a header and validates the cartridge before it
//!    starts it \[7]\[10]; the header, the check and the slot select are
//!    not documented (U-4450).
//! 3. **Keys.** Pad, A, B, C, D, Menu, Sound and Pause \[8]. Their port
//!    bits are not documented (U-4446).
//! 4. **Touch panel.** Read as a grid of 12 x 10 zones \[8]\[9]. The scan
//!    is not documented (U-4445). The host side is a pointer over the
//!    picture, in the shape the project's light guns already use.
//! 5. **Screen.** 200 x 160, four grey levels \[8]\[9]. The frame layout
//!    in video RAM and the refresh rate are not documented (U-4431,
//!    U-4430).
//! 6. **Firmware.** The internal ROM of the microcomputer and the system
//!    ROM are both required and are matched by SHA-1 \[6].
//! 7. **Save memory.** Scores and the built-in applications' data stay
//!    in the console, kept by a lithium cell \[8]. Size and mapping are
//!    not documented (U-4451). Not modelled yet.
//!
//! # Known unknowns
//!
//! - U-4445: touch grid scan and zone geometry.
//! - U-4446: key matrix.
//! - U-4450: slot select, cartridge header and validation.
//! - U-4451: battery RAM size and mapping.
//!
//! # References
//!
//! 1. Sharp, *1996 Microcomputer Data Book*, chapter
//!    "SM8502/SM8503/SM8504/SM8505/SM8506".
//! 2. Project research note, `docs/research/gamecom/README.md`.
//! 3. Sharp, *SM8521 8-Bit Single-Chip Microcomputer* datasheet. Not
//!    obtained.
//! 4. The same datasheet, as quoted in a search snippet (ROM size).
//! 5. Retro Reversing, "Game.com", <https://www.retroreversing.com/gamecom>.
//! 6. Retrobios firmware listing,
//!    <https://abdess.github.io/retrobios/emulators/mame-files-2/>.
//! 7. game.flash README, <https://github.com/zwenergy/game.flash>.
//! 8. Wikipedia, "Game.com", <https://en.wikipedia.org/wiki/Game.com>.
//! 9. *The End of the Game.com* fan archive,
//!    <https://www.diskman.com/presents/gamecom/>.
//! 10. gc95 README, <https://github.com/simontime/gc95>.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod cartridge;
pub mod input;
pub mod map;
pub mod profile;
