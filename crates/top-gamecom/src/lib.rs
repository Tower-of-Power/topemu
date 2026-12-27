// SPDX-License-Identifier: MPL-2.0
//! Tiger Game.com board: memory map, cartridge slots, keys, touch panel,
//! serial connector, models and firmware.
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
//! under a resistive touch panel, twelve key contacts, a serial connector, a
//! speaker and a headphone jack \[8]\[9]. The processor core is
//! `top-sm85` and its on-chip peripherals are `top-sm8521`. The machine
//! assembly is `top-machine-gamecom`.
//!
//! Evidence tags: `official (family)` = the Sharp data book for the
//! sibling parts \[1]; `single-source` = one community document;
//! `second-hand` = a page that says it summarises an emulator driver
//! \[5]; `single-source (MAME)` = that driver itself \[11], read for this
//! crate and restated here; `inferred` = this crate's reading.
//!
//! # Register / port map
//!
//! ```text
//! Range          Content                               Evidence
//! 0000h..007Fh   register file                         official [3] pp. 20, 21
//! 0080h..03FFh   internal RAM (with 0000h..007Fh, 1 KiB) official [3] pp. 2, 20
//! 0400h..0FFFh   reserved                              official [3] p. 20
//! 1000h..1FFFh   internal mask ROM, 4 KiB              official [3] pp. 2, 20
//! 2000h..3FFFh   banked window 0                       official [3] pp. 20, 45, 46
//! 4000h..5FFFh   banked window 1                       official [3] pp. 20, 45, 46
//! 6000h..7FFFh   banked window 2                       official [3] pp. 20, 45, 46
//! 8000h..9FFFh   banked window 3                       official [3] pp. 20, 45, 46
//! A000h..DFFFh   video RAM, 16 KiB (write only, CPU)   official [3] pp. 20, 34
//! E000h..FFFFh   extended I/O and RAM (cell: [11])     official [3] pp. 20, 46, 55
//!
//! Port lines (single-source (MAME) [11]); keys and touch are active low
//! P0 7..0, P1 1..0   ten sense lines
//! P1 7..2, P2 7..0   select: lines 2..14 touch columns, 15 the keys
//! P3 7..6            10 = slot 2, 01 = slot 1, else no cartridge
//!
//! Serial signals at the SM8521 (official [3] pp. 3, 5, 47..50)
//! RxDB  pin 50       input to the receiver (002Ch URTR)
//! TxDB  pin 51       output from the transmitter (002Bh URTT)
//! 002Dh URTS         status              002Eh URTC  format and enables
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Models.** The Pocket Pro has one slot instead of two. No other
//!    electrical difference is documented (U-4460).
//! 2. **Cartridges.** A cartridge is ROM on 21 address lines, from
//!    32 KiB to 2 MiB; a smaller ROM repeats across the space \[7]\[9].
//!    A 1.75 MiB ROM fills the top of the space \[11]. Pages below 256 KiB
//!    of the external bus are the system ROM, never the cartridge \[11].
//!    The firmware reads a header (quirk 12) and validates the cartridge
//!    before it starts it \[7]\[10]; the check is not documented (U-4450).
//! 3. **Keys.** Pad, A, B, C, D, Menu, Sound, Pause and power \[8]\[11],
//!    in a matrix with the touch panel. See [`input`] for pin assignments,
//!    the Power/Reset naming conflict and the rules for shared lines.
//! 4. **Touch panel.** Squares of 16 x 16 pixels in 13 columns, the last
//!    half as wide, and 10 rows \[11]\[12]; other sources count 12 columns
//!    \[8]\[9] (U-4445). The host side is a pointer over the picture, in
//!    the shape the project's light guns already use.
//! 5. **Screen.** 200 x 160, four grey levels at a time \[8]\[9]. The
//!    frame layout and the timing are in `top-sm8521` (U-4430).
//! 6. **Firmware.** The internal ROM of the microcomputer and the system
//!    ROM are both required and are matched by SHA-1 \[6].
//! 7. **Save memory.** A lithium cell keeps scores and application data
//!    in the console across cartridge changes (`second-hand` \[18]).
//!    Sharp assigns `E000h..FFFFh` to extended I/O and RAM (`official`
//!    \[3] pp. 20, 46, 55). We model all 8 KiB as one read/write block.
//!    CPU address `E000h` and DMA offset zero reach the same byte.
//!    DMA modes 2 and 3 read and write this block respectively, wrapping
//!    after offset `1FFFh` (`single-source (MAME)` \[19], \[17]).
//!    The reference disables file persistence because of a startup
//!    message \[19]. We retain the block on reset and save it per model
//!    under ADR-0070 \[20]. The physical extent is unverified (U-4451).
//! 8. **Reads of video RAM.** The core can only write there \[3] p. 20 and
//!    reads zero \[11]; the LCD controller and the DMA unit read it.
//! 9. **Standby.** Any enabled request ends HALT and STOP, accepted or
//!    not, and a block copy runs only in HALT. In STOP only the sub
//!    oscillator runs, and a warm-up follows it \[3] pp. 25, 28, 37.
//! 10. **Port directions.** A select line works only while its port
//!     control bits make it an output, and P3 selects a slot the same way
//!     \[3] p. 29. The reference ignores the directions \[11].
//! 11. **Watchdog.** An overflow resets the board as the reset button
//!     does, or takes the watchdog vector \[3] pp. 23, 32.
//! 12. **Cartridge header.** 32 bytes at cartridge address `40000h`, so
//!     at the start of a 1.75 MiB image and of any image of 256 KiB or
//!     less, which repeats. The fields are `single-source` \[12]; the
//!     address is \[7] and \[12]. Words are high byte first (`inferred`:
//!     the kit's reader and its template agree only that way).
//!
//!     ```text
//!     00h  08h 20h       fixed
//!     02h  word          entry point; the kit's is in window 1 (4000h)
//!     04h  03h           fixed
//!     05h  9 bytes       the text "TigerDMGC"
//!     0Eh  3 bytes       icon: 16 KiB bank, x, y; 64 x 64 pixels
//!     11h  9 bytes       title in ASCII
//!     1Ah  word          program number
//!     1Ch  97h 00h 00h 00h  as in the kit; meaning not stated
//!     ```
//!
//!     The firmware calls the entry point with the reason in R2: 0 at a
//!     cold start, 1 from the menu, 2 when the program closes and 3 at a
//!     reset. The program answers in R0 (`single-source` \[12]).
//! 13. **Serial connector.** Both models have one \[13]. The interface
//!     exposes the logic levels at the two dedicated UART pins \[3] \[14].
//!     The UART shifts one bit per 32 matches of timer 0, including in
//!     HALT. It raises the same request for send and receive completion
//!     (`official` \[3] pp. 23, 31, 47..50). With nothing driving the
//!     input it stays at the idle level, high (`inferred`). Reset clears
//!     the UART but leaves an external drive in place. The connector has
//!     no state of its own. The bench can fit a [cable](link).
//! 14. **Cartridge icon.** For image inspection the kit numbers 16 KiB
//!     banks from the start of the file and takes a 64 x 64 square at
//!     the header's (x, y) in an upright 256 x 256 bank (`single-source`
//!     \[15]). Each column occupies 64 bytes. Bits 7..6 hold the top
//!     pixel of each group of four, then 5..4, 3..2 and 1..0 \[16].
//!     Thus the first DMA coordinate runs down the picture and the
//!     second runs across it (`inferred` from \[16]\[17]). Keep the raw
//!     two-bit indices before any palette or LCD level conversion.
//!     Only a complete bank and an in-bounds square give a preview.
//!     This is a reader policy. How the launcher maps the bank onto
//!     the bus in quirk 2 remains open (U-4453). The firmware makes
//!     its own decision about the cartridge (U-4450).
//!
//! # Known unknowns
//!
//! - U-4445: the touch reading with two zones pressed.
//! - U-4446: the reading with several select lines low.
//! - U-4450: what the firmware checks in a cartridge.
//! - U-4451: which bytes the cell keeps and whether the Pocket Pro differs.
//! - U-4453: how the launcher addresses icons in mirrored or partial ROMs.
//! - U-4455: connector wiring, link settings and protocols.
//! - U-4456: serial sampling phase and error behaviour.
//!
//! # References
//!
//! 1. Sharp, *1996 Microcomputer Data Book*, chapter
//!    "SM8502/SM8503/SM8504/SM8505/SM8506".
//! 2. Project research note, `docs/research/gamecom/README.md`.
//! 3. Sharp, *SM8521 8-Bit Single-Chip Microcomputer* data sheet, 56 pp.,
//!    1997, <https://jp.sharp/ic/datasheet/micon/pdf/sm8521.pdf>, SHA-1
//!    `ddc2db232633a036daf5c2937f2ec6a848435a94`.
//! 4. Same document as \[3], pp. 2, 20 (internal ROM size and map).
//! 5. Retro Reversing, "Game.com", <https://www.retroreversing.com/gamecom>.
//! 6. Retrobios firmware listing,
//!    <https://abdess.github.io/retrobios/emulators/mame-files-2/>.
//! 7. game.flash README, <https://github.com/zwenergy/game.flash>.
//! 8. Wikipedia, "Game.com", <https://en.wikipedia.org/wiki/Game.com>.
//! 9. *The End of the Game.com* fan archive,
//!    <https://www.diskman.com/presents/gamecom/>.
//! 10. gc95 README, <https://github.com/simontime/gc95>.
//! 11. MAME, `src/mame/tiger/gamecom_m.cpp` at commit
//!     `43299ee947b34307404b8c726a19cefd1357d1ad`,
//!     <https://github.com/mamedev/mame>. Behaviour read; no code taken.
//! 12. `GameComHDK`, the template program, its input codes and its ROM
//!     reader, at commit `35daac567849b7569224e23ca427d843d3ba8b83`,
//!     <https://github.com/Tpot-SSL/GameComHDK>. Facts only.
//! 13. Serial port on the two models, `docs/research/gamecom/README.md:208-215`
//!     (`single-source` for the Pocket Pro).
//! 14. SM8521 pin names and timer divider, `crates/top-sm8521/src/lib.rs:189-197`.
//! 15. `GameComHDK` at \[12], under `TpotSSL.GameComSuite/TpotSSL.GameComTools/`,
//!     `GameComRom.cs:251-259,306-310,323-326` and `GameComImage.cs:191-214`
//!     (bank numbering and rectangle).
//! 16. Same kit and directory, `GameComImage.cs:93-94,351-358,371-381,416-420`
//!     (pixel packing and orientation).
//! 17. SM8521 frame and copy layout, `crates/top-sm8521/src/lib.rs:119-123,141-150`
//!     and `crates/top-sm8521/src/dma.rs:90-97,124-146`.
//! 18. Console data and cell, `docs/research/gamecom/README.md:192-195`.
//! 19. MAME at \[11], `src/mame/tiger/gamecom.cpp:26,54,266` (map and
//!     persistence) and `src/mame/tiger/gamecom_m.cpp:483-484,507-516`
//!     (DMA masks and endpoints).
//! 20. Console save policy, `docs/adr/0070-save-media.md:703,829-835`.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

/// Machine tag in saved states (ADR-0052 §3).
pub const MACHINE_TAG: [u8; 4] = *b"GCOM";

pub mod board;
pub mod cartridge;
pub mod input;
pub mod link;
pub mod map;
pub mod profile;

#[cfg(test)]
mod tests;
