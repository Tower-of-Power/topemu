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
//! Evidence. No official Intel 8244/8245 data sheet was ever published for
//! these custom parts. Two enthusiast documents \[1]\[2] describe the
//! registers and one blog post \[3] measured the beam registers. Where they
//! are silent the behaviour of the reference emulator MAME \[5] is the
//! contract, compared against the second voice `O2Hawk` \[6]; confidence
//! levels follow `docs/process/CLEAN-ROOM.md` (`consensus` when \[5] and
//! \[6] agree, `single-source (MAME)` when they differ or only \[5] models
//! a rule, `hw-measured` for \[3]). Everything is described here in our own
//! words.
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
//! 1. **Locks.** Sprite, character and quad registers can be written only
//!    while control b5 is 0, and grid registers only while control b3 is 0;
//!    sprite shapes are never locked and vertical blank does not unlock
//!    anything (`consensus` \[1]\[2]\[5]\[6]). A locked write is ignored;
//!    a locked read returns 0 here (`single-source (MAME)` \[5]; \[2] says
//!    garbage; \[6] returns the stored register without lock checks).
//!    U-4184.
//! 2. **Raster.** A line is 455 half dots on the 8244 (227.5 clocks, the
//!    NTSC colour ratio) and 456 on the 8245; a frame is 263 and 313
//!    lines (`single-source (MAME)` \[5]; \[1]\[2] and \[6] round to 228
//!    clocks and give 262 and 312 lines, U-4182). The beam X register is
//!    the half dot count ÷ 2, `$00–$E3`. The beam Y register advances where
//!    X goes from `$CE` to `$CF` and holds `$F7` until vertical blank ends
//!    (`hw-measured` \[3]; \[5] instead clamps its Y beam value at 263,
//!    which wraps to `$07` as a byte, and \[6] increments its Y counter at
//!    dot 212 and resets it to 0 in vertical blank).
//! 3. **Beam registers.** With control b1 at 1 the registers follow the
//!    counters; a change from 1 to 0 latches them, and status b1 mirrors
//!    control b1 (`hw-measured` \[3], matched by \[5]; \[6] implements the
//!    older inverted wording of \[1], latching on 0→1 and clearing the
//!    latch on a read of `$A5`). \[3] also found Y valid only after a read
//!    of X; \[5] notes a vendor test program that contradicts it, and this
//!    crate does not model it (U-4189).
//! 4. **Blanking.** Horizontal blank starts around dot 182–183 (half dot
//!    364–366) and T1 is the OR of horizontal and vertical blank, so the
//!    processor counts its falling edge (`consensus` \[5]\[6], outline
//!    corroborated \[1]\[2]). Status b0 is a separate signal that rises
//!    around halfway through the line (half dot 225–226; \[6] cites the
//!    8245 data sheet for this) and clears near the beam Y step (`consensus`
//!    \[5]\[6] for the outline). Exact edges are `single-source (MAME)`
//!    \[5]: horizontal blank runs from half dot 366 (X = `$B7`) to 452 or
//!    453, vertical blank starts at half dot 365 of line 242 and ends at
//!    half dot 366 of line 0 on the 8244 and of line 312 on the 8245, and
//!    status b0 runs from half dot 225 (X = `$71`) to the beam Y step on
//!    picture lines. (\[6] starts vertical blank at line 240, skips the
//!    line-0 T1 pulse, clears status b0 at dot 212, and clears the PAL
//!    interrupt at the end of vertical blank.) `HBLANK_START` and
//!    `LAST_PICTURE_LINE` are confirmed against \[5]. U-4190.
//! 5. **Interrupt output.** One latch, set at the start of vertical blank
//!    and, with control b2, by the sound service; a read of the status
//!    register releases it and clears status b2 and b3 (`consensus`
//!    \[5]\[6]; \[5] also clears b6 and b7). Vertical blank raises the
//!    latch at line 242, half dot 365 (`single-source (MAME)` \[5]; \[6]
//!    raises it at line 240, dot 0). \[1]\[2] also describe an interrupt
//!    at each horizontal blank with control b0; tests on an 8244 found
//!    none, and \[5] raises none on either part (`single-source (MAME)`
//!    \[5]; the 8245 remains open; \[6] models a one-shot interrupt on a
//!    0→1 edge of control b0, fired at dot 113 and cleared at dot 212).
//!    U-4190.
//! 6. **Object geometry** (sizes corroborated \[1]\[2], U-4183).
//!    - Grid cells are 16 dots by 24 lines starting at line 24, vertical
//!      lines 2 dots wide (16 with fill), horizontal lines 3 lines high
//!      and 18 dots long (`consensus` \[5]\[6]). Grid X origin is dot 13
//!      (`single-source (MAME)` \[5]; \[6] uses dot 8).
//!    - Characters are 8 dots wide and 2 lines per row; a quad is four
//!      characters 16 dots apart whose fourth character sets the row count
//!      of all four (`consensus` \[5]\[6]).
//!    - Sprite pixels are 1 dot by 2 lines, or 2 by 4 at double size;
//!      attribute b0 shifts every row half a dot right and b1 inverts that
//!      for even rows (`consensus` \[5]\[6]).
//!    - Front to back: sprites 0, 1, 2, 3, characters and quads, grid,
//!      background (`consensus` \[5]\[6] for layer order).
//!    - `single-source (MAME)` \[5]: objects start 5 dots right of their X
//!      register (\[6] uses 0); the 8244 skips characters and quads with Y
//!      below `$0E` (\[6] draws them); the row count is 7 minus the low
//!      three bits of `pointer + Y / 2` (or 8 if 0), with ROM address
//!      `pointer + line / 2` modulo 512.
//! 7. **Sound.** A 24-bit shift register with `$A7` as the high byte and
//!    `$A9` as the low byte shifts toward bit 0 at nominal rates of
//!    line ÷ 16 or line ÷ 4, raising the sound service every 24 shifts
//!    when control b2 is set (`consensus` \[5]\[6], outline corroborated
//!    \[1]\[2]). `single-source (MAME)` \[5]: the shifter runs once per
//!    line at the start of horizontal blank even while sound is disabled
//!    (\[6] shifts only while `$AA` b7 is set and counts 455/1,820 audio
//!    ticks); the bit shifted out always returns at bit 23 and `$AA` b6 is
//!    not connected (\[6] connects b6 to reload shadow registers when
//!    noise is off); with noise on, bit 0 XOR bit 5 feeds bits 15 and 23
//!    (\[6] XORs bit 0 with low-byte bits 7 and 4 into bit 23); a write to
//!    `$A7–$A9` holds a due shift back one line and restarts the count of
//!    24. \[5] also notes tests on an 8244 found no sound interrupt while
//!    a vendor test program for the 8245 expects one. The volume is a
//!    pulse width over 16 clocks on hardware (\[5]); this crate reports
//!    the 4-bit level. U-4188.
//! 8. **Colours.** Sprites and characters carry red, green, blue from
//!    the low bit up and are always bright; the grid and background
//!    fields carry blue, green, red from the low bit up, the background
//!    is dark and the grid follows colour b6 (`consensus` \[1]\[2]\[5]\[6]).
//!    [`I8244::half_clock`] returns one index order for all: b0 red, b1
//!    green, b2 blue, b3 bright. The board can set b3 for everything. No
//!    measured RGB table exists: \[5] ships both a digital RGBI table and
//!    a calibrated one, and \[6] uses a third pair of tables (U-4185).
//! 9. **Character ROM and overlap.** 64 shapes inside the chip, supplied
//!    as configuration (U-4195). \[5] loads a 512-byte dump (SHA-1
//!    `415382715455b47b69401b3d60bd8f0036dd7fef`); \[6] embeds a 512-byte
//!    table with a different digest (SHA-1
//!    `16d88d15fda6bbca8fea8f407d0fba234b3bbc1d`). Two characters that
//!    cover the same dot, lit or not, set status b7, and the first lit
//!    dot in the order quads 3 to 0, characters 11 to 0 is shown
//!    (`single-source (MAME)` \[5]; \[6] does not model status b7). On
//!    hardware the picture breaks and registers can be corrupted (\[5],
//!    U-4187).
//! 10. **Absent bits.** Write-only registers read 0: sprite attributes,
//!     colour and the sound register (`single-source (MAME)` \[5]; \[6]
//!     reads back `$A3` and shadow bytes of `$A7–$A9`). Character Y has no
//!     b0 (`consensus` \[5]\[6]), character colour no b4–b7, and `$D0–$D8`
//!     only b0 (`single-source (MAME)` \[5]).
//! 11. **Collisions.** While the picture is drawn, for every pair of
//!     different classes lit at the same half dot, each one is recorded
//!     if the mask selects the other; hidden objects collide, disabled
//!     ones do not, and the result accumulates until `$A2` is read;
//!     writing the mask does not clear it (`consensus` \[5]\[6], outline
//!     corroborated \[1]\[2]). `single-source (MAME)` \[5]: vertical and
//!     horizontal grid do not collide with each other, characters do not
//!     collide among themselves, characters also meet a sprite or grid
//!     dot lit immediately to their left, and normal-size sprites meet the
//!     grid there. (\[6] records all distinct-class pairs at the same dot
//!     without those exclusions or adjacent-left checks.) U-4186.
//! 12. **Write latency.** Writes to video registers take effect on the
//!     next evaluated half dot or dot, with no chip-side pipeline delay
//!     (`consensus` \[5]\[6]; unmeasured on hardware, U-4191).
//! 13. **CX input.** External video can assert CX at a lit object. The
//!     external bit and the object's class are tested in both directions
//!     against the collision mask. Independently, control b4 enables
//!     status b6 and an interrupt on overlap. CX does not contribute to
//!     the adjacent-pixel tests (single-source \[5], U-4186).
//!
//! ## Known unknowns
//!
//! - U-4182 — lines per frame and the range of the beam Y register.
//! - U-4183 — object geometry and draw order divergences.
//! - U-4184 — writes and reads of locked registers.
//! - U-4185 — RGB palette values for the 8244 and 8245.
//! - U-4186 — collision result: clear moment and edge cases.
//! - U-4187 — picture of overlapping characters.
//! - U-4188 — sound: recirculation bit, noise taps, and 8244 vs 8245 IRQ.
//! - U-4189 — read order and latch polarity of the beam registers.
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
//!    `src/devices/video/i8244.cpp:65-88` (raster), `:105-143` (character
//!    ROM and digital palette), `:151-429` (timers, registers, blanking),
//!    `:432-455` (CX), `:463-764` (objects and collisions), `:772-835` (sound), and the
//!    driver notes in `src/mame/philips/odyssey2.cpp:54-120` and palette
//!    at `:269-290`. Read for behaviour; no code was taken.
//! 6. `O2Hawk` in `BizHawk` at commit
//!    `b477505714cbfb0656f2022e3c904c007dbe2ab1`:
//!    `src/BizHawk.Emulation.Cores/Consoles/Magnavox/Odyssey2/PPU.cs:5-11`
//!    (status and IRQ notes), `:61-412` (registers, tick, blanking,
//!    regions), `:414-920` (rendering and collisions), `:922-1019`
//!    (embedded character table and palettes), `:1344-1437` (sound), and
//!    `MemoryMap.cs:131-199` (port wiring and luminance). Read for
//!    behaviour; no code was taken.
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
