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
//! (crystal ÷ 5); a scan line is 228 clocks in both. The 8244 draws 262
//! lines per frame, 22 of them in vertical blank; the 8245 draws 312, 72
//! of them in vertical blank. (Single-source \[2]; lines corroborated
//! \[1]\[2].)
//!
//! The processor reaches the chip with external data accesses at
//! addresses `$00–$FF` while the board selects it.
//!
//! This crate is a skeleton: the register file, the address decode, the
//! write locks, the raster counters, the blanking and interrupt outputs
//! and the sound shifter exist; the picture, the collisions and the
//! character overlap are not drawn yet (plan tickets VDC2 to VDC5).
//!
//! ## Register map
//!
//! ```text
//! $00-$0F  sprites 0-3, 4 bytes each
//!            +0 Y   +1 X   +2 attributes   +3 unused
//!            attributes: b0 half-dot shift right, b1 shift even rows,
//!                        b2 double size, b3 red, b4 green, b5 blue
//! $10-$3F  characters 0-11, 4 bytes each
//!            +0 Y   +1 X   +2 character ROM pointer bits 7-0
//!            +3 b0 pointer bit 8, b1 red, b2 green, b3 blue
//! $40-$7F  quads 0-3, 16 bytes each: four characters in the same format
//! $80-$9F  sprite shapes, 8 bytes each, one row per byte, bit 0 leftmost
//! $A0      control   b0 line interrupt enable   b1 beam registers follow (1) / latch on 1->0
//!                    b2 sound interrupt enable  b3 grid on
//!                    b4 external overlap enable (unused on the base console)
//!                    b5 foreground on           b6 dot grid      b7 grid fill
//! $A1      status    b0 1 = active scan, 0 = horizontal blank
//!   (read)           b1 mirrors control b1      b2 sound needs service
//!                    b3 vertical blank flag     b6 external overlap
//!                    b7 character overlap
//! $A2      collision write: objects to test; read: what they met
//!                    b0-b3 sprites 0-3   b4 vertical grid
//!                    b5 horizontal grid and dots   b6 external   b7 characters
//! $A3      colour    b0 grid blue  b1 grid green  b2 grid red
//!                    b3 background blue  b4 green  b5 red   b6 grid luminance
//! $A4      beam Y (read)        $A5  beam X (read)
//! $A7-$A9  sound shift register, 24 bits
//! $AA      sound     b0-b3 volume  b4 noise  b5 rate (0 = line/16, 1 = line/4)
//!                    b6 recirculate  b7 enable
//! $C0-$C8  horizontal grid segments, one register per column, bit n = line n
//! $D0-$D8  horizontal grid segments of the ninth line, bit 0 only
//! $E0-$E9  vertical grid segments, one register per line, bit n = row n
//! ```
//!
//! (Corroborated \[1]\[2]; the polarity of control b1 and the status
//! mirror are measured \[3]; the grid orientation follows \[2].)
//!
//! ## Behaviour and quirks
//!
//! 1. **Write locks.** Sprite, character and quad registers accept
//!    writes only while control b5 is 0, and grid registers only while
//!    control b3 is 0. (Corroborated \[1]\[2].) With the bit set this
//!    crate ignores the write. Whether vertical blank alone unlocks
//!    them, whether sprite shapes are locked too (they are here), and
//!    what a locked read returns are U-4184.
//! 2. **Raster counters.** The horizontal counter runs `$00–$E3`, one
//!    count per clock. The line counter advances when the horizontal
//!    counter passes from `$CE` to `$CF`. (Single-source \[2]; measured
//!    \[3].) The beam Y register is 0 at the end of vertical blank,
//!    counts up, and holds `$F7` through vertical blank \[3]; with 240
//!    active lines it would stop at `$EF`, a conflict recorded in U-4182.
//! 3. **Beam registers.** With control b1 at 1 the registers follow the
//!    counters; a change from 1 to 0 latches them. (Measured \[3], against
//!    the wording of \[1].) In follow mode Y reads correctly only after X
//!    has been read \[3]; that ordering is not modelled.
//! 4. **Blanking output (T1).** The line to the processor's T1 input is
//!    high during horizontal blank and from vertical sync through
//!    vertical blank; the processor's counter counts its falling edge,
//!    the end of each horizontal blank. (Corroborated \[1]\[2].) The dots
//!    where it rises and falls are U-4190; this crate uses a provisional
//!    window of the last 43 clocks of the line, from the 12 µs of \[1].
//! 5. **Interrupt output.** Asserted at the start of vertical blank; also
//!    at each horizontal blank when control b0 is set, and when the
//!    sound register needs service and control b2 is set. A read of the
//!    status register releases it. (Corroborated \[1]\[2] for the
//!    sources; the release rule and the pulse lengths are U-4190. \[1]
//!    describes status b3 as a 40 µs pulse instead of a latch.)
//! 6. **Collisions.** The collision register holds the mask of objects
//!    to test and returns the objects they shared a dot with during the
//!    frame; it is valid in vertical blank. (Corroborated \[1]\[2].) When
//!    it clears is U-4186. Not computed yet: reads return the stored
//!    result, which stays 0.
//! 7. **Sound.** The 24-bit register shifts once per 4 or 16 lines. The
//!    bit shifted out drives the output at the 4-bit volume, and returns
//!    to the top when recirculation is on. (Corroborated \[1]\[2].) The
//!    byte and bit order, the noise source and the service flag are
//!    U-4188: this crate shifts towards bit 0 with `$A7` as the high
//!    byte, does not apply noise and never raises the service flag.
//! 8. **Colours.** Sprites and characters carry red, green, blue from
//!    the low bit up and are always bright; the grid and background
//!    fields carry blue, green, red from the low bit up, the background
//!    is dark and the grid follows colour b6. (Corroborated \[1]\[2].)
//! 9. **Character ROM.** 64 shapes of 8 × 7 dots inside the chip,
//!    addressed by a 9-bit pointer that the chip adds the line count to,
//!    so a program stores `8 × character − Y / 2`. (Single-source \[2].)
//!    The table of shapes is not in the documents read (U-4195); the
//!    chip takes it as configuration.
//!
//! ## Known unknowns
//!
//! - U-4182 — lines per frame and the range of the beam Y register.
//! - U-4184 — writes and reads of locked registers.
//! - U-4186 — collision result: clear moment and hidden objects.
//! - U-4188 — sound: bit order, noise, service flag.
//! - U-4190 — geometry of the blanking and interrupt pulses.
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
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod regs;
mod vdc;

pub use regs::{Register, collision, colour, control, decode, sound, sprite, status};
pub use vdc::{CharacterRom, I8244, Model, Registers, Signals};

/// Chip clocks per scan line: the horizontal counter runs `$00–$E3`
/// (note 2).
pub const CLOCKS_PER_LINE: u16 = 228;
/// Last value of the horizontal counter.
pub const X_LAST: u8 = 0xe3;
/// The line counter advances when the horizontal counter reaches this
/// value (note 2).
pub const X_LINE_STEP: u8 = 0xcf;
/// Value the beam Y register holds through vertical blank (note 2).
pub const Y_HOLD: u8 = 0xf7;
/// First horizontal counter value of horizontal blank. Provisional: the
/// last 43 clocks of the line (note 4, U-4190).
pub const X_BLANK_FIRST: u8 = 0xb9;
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
