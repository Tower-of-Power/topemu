// SPDX-License-Identifier: MPL-2.0
//! # Intel 8244 (NTSC) / 8245 (PAL) video and sound chip
//!
//! **Used in:** Magnavox Odyssey² and the Brazilian Philips Odyssey
//! (8244), Philips Videopac G7000 and relatives, Videopac+ G7400 (8245).
//!
//! ## Overview
//!
//! One custom chip draws the picture (a background colour, a grid, twelve
//! characters, four quad characters and four sprites), generates the
//! sound from a 24-bit shift register, and gives the processor an
//! interrupt line and a blanking line. Its clock is 3.579545 MHz on the
//! NTSC console (crystal ÷ 2) and 3.546895 MHz on the PAL console
//! (crystal ÷ 5). One clock is one dot; the finest position is half a
//! dot, so [`I8244::half_clock`] is the unit of time of this crate.
//!
//! The processor reaches the chip with external data accesses at
//! addresses `$00–$FF` while the board selects it.
//!
//! Evidence. No manufacturer data sheet was found. Two enthusiast
//! documents \[1]\[2] describe the registers and one blog post \[3]
//! measured the beam registers. Where they are silent the behaviour of the
//! reference emulator \[5] is the contract, marked "reference" below; it
//! is described here in our own words.
//!
//! ## Register map
//!
//! ```text
//! $00-$0F  sprites 0-3, 4 bytes each
//!            +0 Y   +1 X   +2 attributes   +3 unused
//!            attributes: b0 half-pixel shift right, b1 shift even rows,
//!                        b2 double size, b3 red, b4 green, b5 blue
//! $10-$3F  characters 0-11, 4 bytes each
//!            +0 Y (b0 absent)   +1 X   +2 character ROM pointer bits 7-0
//!            +3 b0 pointer bit 8, b1 red, b2 green, b3 blue
//! $40-$7F  quads 0-3, 16 bytes each: four characters in the same format;
//!            one Y and one X for the four
//! $80-$9F  sprite shapes, 8 bytes each, one row per byte, bit 0 leftmost
//! $A0      control   b0 documented as line interrupt enable (no effect)
//!                    b1 beam registers follow (1) / latch on 1->0
//!                    b2 sound interrupt enable  b3 grid on
//!                    b4 external overlap interrupt enable
//!                    b5 foreground on           b6 dot grid      b7 grid fill
//! $A1      status    b0 1 = picture part of the line (note 4)
//!   (read)           b1 mirrors control b1      b2 sound needs service
//!                    b3 vertical blank flag     b6 external overlap
//!                    b7 character overlap
//! $A2      collision write: objects to test; read: what they met
//!                    b0-b3 sprites 0-3   b4 vertical grid
//!                    b5 horizontal grid and dots   b6 external   b7 characters
//! $A3      colour    b0 grid blue  b1 grid green  b2 grid red
//!                    b3 background blue  b4 green  b5 red   b6 grid luminance
//! $A4      beam Y (read)        $A5  beam X (read)
//! $A7-$A9  sound shift register, 24 bits (write)
//! $AA      sound     b0-b3 volume  b4 noise  b5 rate (0 = line/16, 1 = line/4)
//!                    b7 enable
//! $B0-$BF  mirror of $A0-$AF
//! $C0-$C8  horizontal grid segments, one register per column, bit n = line n
//! $D0-$D8  horizontal grid segments of the ninth line, bit 0 only
//! $E0-$E9  vertical grid segments, one register per line, bit n = row n
//! ```
//!
//! (Corroborated \[1]\[2]; the polarity of control b1 and the status
//! mirror are measured \[3]; absent bits and mirrors are reference \[5].)
//!
//! ## Behaviour and quirks
//!
//! 1. **Locks.** Sprite, character and quad registers can be accessed
//!    only while control b5 is 0, and grid registers only while control
//!    b3 is 0. (Corroborated \[1]\[2].) A locked write is ignored and a
//!    locked read returns 0 here (reference \[5]; \[2] says garbage).
//!    Sprite shapes are never locked, and vertical blank does not unlock
//!    anything (reference \[5]). U-4184.
//! 2. **Raster.** A line is 455 half dots on the 8244 (227.5 clocks, the
//!    NTSC colour ratio) and 456 on the 8245; a frame is 263 and 313
//!    lines. (Reference \[5]; \[1]\[2] round to 228 clocks and give 262 and
//!    312 lines, U-4182.) The beam X register is the half dot count ÷ 2,
//!    `$00–$E3`. The beam Y register advances where X goes from `$CE` to
//!    `$CF` and holds `$F7` until vertical blank ends (measured \[3]).
//! 3. **Beam registers.** With control b1 at 1 the registers follow the
//!    counters; a change from 1 to 0 latches them. (Measured \[3], against
//!    the wording of \[1].) \[3] also found Y valid only after a read of X;
//!    the reference notes a vendor test program that contradicts it, and
//!    this crate does not model it (U-4189).
//! 4. **Blanking.** Horizontal blank runs from half dot 366 (X = `$B7`)
//!    to 452 or 453. Vertical blank starts at half dot 365 of line 242
//!    and ends at half dot 366 of line 0 on the 8244 and of line 312 on
//!    the 8245. T1 is the OR of both, so the processor counts its falling
//!    edge, the end of each horizontal blank. Status b0 is a different
//!    signal: 1 from X = `$71` to the beam Y step, on picture lines.
//!    (Reference \[5]; outline corroborated \[1]\[2]. U-4190.)
//! 5. **Interrupt output.** One latch, set at the start of vertical blank
//!    and, with control b2, by the sound service. A read of the status
//!    register releases it and clears status b2, b3, b6 and b7.
//!    \[1]\[2] also describe an interrupt at each horizontal blank with
//!    control b0; tests on an 8244 found none, and the reference raises
//!    none on either part \[5]. U-4190.
//! 6. **Object geometry** (reference \[5], sizes corroborated \[1]\[2],
//!    U-4183). Objects start 5 dots right of their X register and on the
//!    line of their Y register.
//!    - Characters are 8 dots wide and 2 lines per row. The number of
//!      rows is 7 minus the low three bits of `pointer + Y / 2`, or 8 if
//!      that is 0. The ROM address is `pointer + line / 2`, modulo 512.
//!    - A quad is four characters 16 dots apart; the pointer of its fourth
//!      character sets the number of rows of all four.
//!    - The 8244 does not draw characters or quads with Y below `$0E`.
//!    - Sprite pixels are 1 dot by 2 lines, or 2 by 4 at double size. The
//!      shift is half a pixel: attribute b0 shifts every row, b1 inverts
//!      that for rows 0, 2, 4, 6.
//!    - The grid starts at dot 13, line 24. Cells are 16 dots by 24
//!      lines, vertical lines 2 dots wide (16 with fill), horizontal
//!      lines 3 lines high and 18 dots long.
//!    - Front to back: sprites 0, 1, 2, 3, characters and quads, grid,
//!      background.
//! 7. **Sound.** Once per line, at the start of horizontal blank, a
//!    free-running count asks for a shift every 16 or 4 lines. The
//!    register shifts towards bit 0 with `$A7` as the high byte; the bit
//!    shifted out drives the output and always returns at bit 23. With
//!    noise on, the returned bit is bit 0 XOR bit 5, and it also replaces
//!    bit 15. Every 24 shifts the sound service is due. A write to the
//!    register holds a due shift back one line and restarts the count of
//!    24. (Reference \[5]; outline corroborated \[1]\[2], which also give
//!    sound b6 as recirculation enable: in the reference the bit is
//!    not connected. U-4188.) The volume is a pulse width over 16 clocks on
//!    hardware; this crate reports the 4-bit level.
//! 8. **Colours.** Sprites and characters carry red, green, blue from
//!    the low bit up and are always bright; the grid and background
//!    fields carry blue, green, red from the low bit up, the background
//!    is dark and the grid follows colour b6. (Corroborated \[1]\[2].)
//!    [`I8244::half_clock`] returns one index order for all: b0 red, b1
//!    green, b2 blue, b3 bright. The board can set b3 for everything.
//! 9. **Character ROM and overlap.** 64 shapes inside the chip, supplied
//!    as configuration (U-4195). Two characters that cover the same dot,
//!    lit or not, set status b7. On hardware the picture then breaks in
//!    ways nobody has specified; like the reference, this crate shows the
//!    first lit dot in the order quads 3 to 0, characters 11 to 0
//!    (U-4187).
//! 10. **Absent bits.** Write-only registers read 0: sprite attributes,
//!     colour and the sound register. Character Y has no b0, character
//!     colour no b4–b7, `$D0–$D8` only b0. (Reference \[5].)
//! 11. **Collisions.** While the picture is drawn, for every pair of
//!     different classes lit at the same half dot, each one is recorded
//!     if the mask selects the other. Vertical and horizontal grid do not
//!     collide with each other, and characters not among themselves.
//!     Characters also meet a sprite or grid dot lit immediately to their
//!     left, and sprites of normal size the grid there. Hidden objects
//!     collide; disabled ones do not. The result accumulates until it is
//!     read. (Reference \[5]; outline corroborated \[1]\[2]. U-4186.)
//!
//! ## Known unknowns
//!
//! - U-4182 — lines per frame and the range of the beam Y register.
//! - U-4183 — object geometry, known from the reference only.
//! - U-4184 — writes and reads of locked registers.
//! - U-4186 — collision result: clear moment and edge cases.
//! - U-4187 — picture of overlapping characters.
//! - U-4188 — sound: recirculation bit and noise taps.
//! - U-4189 — read order of the beam registers.
//! - U-4190 — blanking pulses, and the line interrupt of the 8245.
//! - U-4191 — latency from a write to the first affected dot.
//! - U-4195 — character ROM contents and their source.
//!
//! ## References
//!
//! 1. Daniel Boris, *Odyssey 2 Technical Specs* V1.1, 1998
//!    (<https://atarihq.com/danb/files/o2doc.pdf>), §4 and appendices B
//!    to D. Hardware study with later access to vendor documents.
//! 2. Soeren Gust, *Videopac G7000 / Odyssey² for homebrew developers*,
//!    hardware page, PAL/NTSC page and chapters 5 and 9, archived at
//!    <http://web.archive.org/web/20131105063118/http://soeren.informationstheater.de/g7000/hardware.html>.
//!    Tests on hardware by the author.
//! 3. Daniel Boris, *Odyssey 2 X/Y position registers*, 2024
//!    (<https://dansdigitalarchaeology.blogspot.com/2024/04/odyssey-2-xy-position-registers.html>).
//!    Measurements on hardware.
//! 4. Tower of Power, `docs/research/odyssey2/README.md` §2.2 to §2.4 and
//!    `docs/research/odyssey2/plan.md` (decision D5).
//! 5. MAME at commit `43299ee947b34307404b8c726a19cefd1357d1ad`:
//!    `src/devices/video/i8244.cpp:59-88` (raster), `:189-450` (timers,
//!    registers, blanking), `:463-768` (objects and collisions),
//!    `:772-835` (sound), and the driver notes in
//!    `src/mame/philips/odyssey2.cpp:55-125`. Read for behaviour; no code
//!    was taken.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod picture;
mod regs;
mod vdc;

#[cfg(test)]
mod tests;

pub use regs::{Register, canonical, collision, colour, control, decode, sound, sprite, status};
pub use vdc::{CharacterRom, HBLANK_START, I8244, LAST_PICTURE_LINE, Model, Registers, Signals};

/// Value the beam Y register holds through vertical blank (note 2).
pub const Y_HOLD: u8 = 0xf7;
/// Bytes of the character ROM: 64 characters of 8 rows (note 9).
pub const CHARACTER_ROM_LEN: usize = 512;
/// Sprites.
pub const SPRITES: usize = 4;
/// Single characters.
pub const CHARACTERS: usize = 12;
/// Quad characters.
pub const QUADS: usize = 4;
/// Grid columns (cells) and rows.
pub const GRID_COLUMNS: usize = 9;
pub const GRID_ROWS: usize = 8;
