// SPDX-License-Identifier: MPL-2.0
//! General Instrument AY-3-8900 and AY-3-8900-1 Standard Television
//! Interface Chip (STIC).
//!
//! # Used in
//!
//! The Mattel Intellivision Master Component (AY-3-8900) and the
//! Intellivision II (AY-3-8900-1) (consensus \[2]\[4]).
//!
//! # Overview
//!
//! The STIC draws a background of 20 × 12 cards of 8 × 8 pixels and eight
//! moving objects, in sixteen colours, and reports collisions. It is clocked
//! by the board crystal, one pixel per crystal period, four pixels per
//! processor machine cycle. It shares the processor bus: it sits between
//! the processor and the two graphics memories (GROM and GRAM), raises the
//! frame interrupt, and requests the bus once per card row to copy twenty
//! words of the background table out of system RAM (consensus \[2]\[3]).
//! Pixels are two scan lines tall, so the 96 rows cover 192 lines. The
//! rightmost pixel column is not displayed (consensus \[2]).
//!
//! # Register / port map
//!
//! Sixty-four addresses, a 14-bit data path. Unimplemented bits read as one.
//!
//! ```text
//! addr     register          bits
//! 00..07   object X          7:0 X, 8 interacts (collisions), 9 visible, 10 double width
//! 08..0F   object Y          6:0 Y, 7 sixteen rows, 8 double height, 9 quadruple height,
//!                            10 mirror X, 11 mirror Y
//! 10..17   object attribute  2:0 foreground low, 10:3 card, 11 card from GRAM,
//!                            12 foreground bit 3, 13 behind the background
//! 18..1F   object collision  7:0 objects 0..7, 8 background, 9 border; sticky
//! 20       display enable    write strobe, once per frame
//! 21       mode select       read: Colour Stack; write: Foreground/Background
//! 28..2B   colour stack      3:0 colour
//! 2C       border colour     3:0 colour
//! 30       horizontal delay  2:0 pixels
//! 31       vertical delay    2:0 rows of pixels
//! 32       border extension  0 left 8 pixels, 1 top 8 pixels
//!
//! processor address          target
//! 0000..003F                 registers, read and write
//! 0040..007F                 registers, read only
//! 4000/8000/C000 + 00..3F    registers, write only (4021/8021/C021 also on read)
//! 3000..37FF                 GROM, read only
//! 3800..3FFF                 GRAM (512 bytes, repeated), read and write
//! 7800/B800/F800 + 000..7FF  GRAM, write only
//!
//! background word, Colour Stack mode
//! GROM card      2:0 foreground, 10:3 card, 11 = 0, 12 = 0, 13 advance stack
//! GRAM card      2:0 foreground low, 8:3 card, 11 = 1, 12 foreground bit 3, 13 advance
//! squares        11 = 0, 12 = 1: colours in 2:0, 5:3, 8:6 and {13, 10:9}
//!
//! background word, Foreground/Background mode
//!                2:0 foreground, 8:3 card, 11 GRAM, background {12, 13, 10:9}
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Frame sequence.** An NTSC frame is 262 lines of 57 machine cycles,
//!    14 934 cycles (consensus \[2]\[3]\[5]\[6]). Positions count from the start
//!    of vertical blank, right after the last visible line:
//!
//!    ```text
//!    0        interrupt request; it ends when acknowledged, at the latest at 2907
//!    2900     registers close; the display-enable strobe is evaluated
//!    3796     GROM and GRAM close; short bus request, 57 cycles
//!    3939 + h/4 + 114 v + 912 n   bus request of card row n (0..11), 110 cycles
//!    14883    bus request of 44 cycles, only when v = 0
//!    14934    next frame
//!    ```
//!
//!    `h` and `v` are the delay registers. The end of the graphics window is
//!    consensus (3 780 to 3 796 in \[2]\[3]\[5]\[6]). The row requests are
//!    110 cycles in \[3], \[6] and \[8]; \[3] puts row 0 at 3 933. The
//!    register window, the first and last request and the position of row 0
//!    are from \[8] alone, which replaces the older \[5]. The requests add up
//!    to 1 377 cycles with a vertical delay and 1 421 without. A program on a
//!    console measured a loss of 1 362 and 1 416 \[3] (U-4300).
//! 2. **Display enable.** A write to address `$20` during the register
//!    window enables the picture of the frame that window belongs to. Without
//!    it the frame shows the border colour only, no bus request happens and
//!    the registers and graphics memories stay reachable until the next
//!    frame (consensus \[2]\[3]\[5]). After a frame with a picture nothing is
//!    reachable until the processor acknowledges the interrupt (single
//!    source \[5]).
//! 3. **Mode select.** The access direction at `$21` is the command: a read
//!    selects Colour Stack mode, a write selects Foreground/Background mode.
//!    The data is not used (consensus \[2]).
//! 4. **Bus copy.** At the request of a card row the chip takes twenty
//!    background words into its row buffer, which it replays for the sixteen
//!    lines of the row. The processor grants only after an interruptible
//!    instruction, whether or not interrupts are enabled, and is stopped
//!    until the request ends. After a grant later than 68 cycles into the
//!    request the card row shows the words of the row before again, and the
//!    position in the background table does not advance, so the rest of the
//!    picture moves down (consensus \[2]\[3]\[8] for the effect; the
//!    deadline is 57 in \[2] and 68 in \[8]). The first row then shows what
//!    the buffer still holds, the last row of the frame before (assumed in
//!    \[8]). The words are taken here at the end of the deadline, when the
//!    processor is stopped and cannot change them.
//! 5. **Colour Stack.** Four colours form a circular stack that restarts at
//!    the first entry every frame. A card with bit 13 set advances the
//!    stack before it is drawn. In squares cells colours 0..6 are solid
//!    and interact with objects; colour 7 shows the current stack colour,
//!    does not interact and never advances the stack (consensus \[2]).
//! 6. **Foreground/Background.** The foreground is limited to colours
//!    0..7 and only cards 0..63 can be shown, by objects too (consensus \[2]\[3]). The
//!    background colour takes bit 3 from word bit 12, bit 2 from bit 13 and
//!    bits 1:0 from bits 10:9 (single source \[5]; U-4311).
//! 7. **Objects.** Eight objects, eight pixels wide, eight or sixteen rows
//!    tall. Rows are half-height by default (one scan line); the two height
//!    bits scale by 2, 4 or 8. Sixteen rows ignore the lowest bit of the card
//!    number. X and Y place (8, 8) at the first visible pixel; X = 0 disables
//!    an object. The lowest number covers the others; a set background pixel
//!    then hides it when its priority bit asks for that, and shows the
//!    background, not the object below (consensus \[3]\[5]).
//! 8. **Collisions.** Bits accumulate as the picture is composed and stay
//!    set until the program clears them. An object never reports itself. An
//!    invisible object still collides when its interaction bit is set, and
//!    two objects need both bits (consensus \[2]\[3]). The border counts from
//!    the pixel next to the displayed area, one scan line above and below
//!    it, and includes the area a border extension hides. Objects meet each
//!    other inside the displayed area and that one-pixel border, and set
//!    background pixels inside the displayed area and the column to its
//!    right (single source \[7]; U-4312).
//! 9. **Scrolling.** The delay registers move the background and the objects
//!    right and down by 0..7 pixels; the border extension bits hide the first
//!    column and row of cards. With a non-zero vertical delay the bottom
//!    of the last row is cut off; there is no thirteenth row to fetch
//!    (consensus \[3]\[5]\[6]). The uncovered area shows the background colour
//!    of the last card of the previous scan line (inferred from \[5]).
//! 10. **Read-back.** Unimplemented bits read as one within the 14-bit
//!     path and bits 15:14 read as zero. The collision bit of an object with
//!     itself reads as zero whatever was written (consensus \[5]\[6]). Outside
//!     the register window a read at `$00` to `$7F` returns the address
//!     masked with `$0E` (single source \[5]). What `$40` to `$7F` returns
//!     inside the window is U-4302.
//!
//! # Known unknowns
//!
//! - [U-4300](../../../docs/unknowns/U-4300-intv-stic-frame-sequence-cycle-counts.md) — exact cycle counts of the frame sequence.
//! - [U-4302](../../../docs/unknowns/U-4302-intv-stic-readback-and-floating-bus.md) — read-back masks and accesses outside the windows.
//! - [U-4305](../../../docs/unknowns/U-4305-intv-pal-secam-timing-and-palette.md) — PAL and SECAM timing and palette.
//! - [U-4311](../../../docs/unknowns/U-4311-intv-stic-foreground-background-colour-bits.md) — background colour bit order in Foreground/Background mode.
//! - [U-4312](../../../docs/unknowns/U-4312-intv-stic-collision-edges.md) — collisions at the edges of the displayed area.
//! - [U-4313](../../../docs/unknowns/U-4313-intv-ntsc-palette.md) — measured NTSC colours.
//!
//! # References
//!
//! - \[1] General Instrument, *AY-3-8900/AY-3-8900-1 Standard Television Interface Chip* data sheet, GI Microelectronics Data Catalog.
//! - \[2] Intellivision Wiki, pages "STIC", "Memory Map", "`VBlank` Interrupt", "`VBlank` Period 1", "`VBlank` Period 2", "BUSRQ", "Colored Squares Mode". <http://wiki.intellivision.us/>
//! - \[3] Joseph Zbiciak, SDK-1600 documentation, STIC prose description. <http://spatula-city.org/~im14u2c/intv/>
//! - \[4] `TopEmu`, `docs/research/intv/hardware.md` §3.
//! - \[5] jzIntv 1.0 beta 3, `src/stic/stic.c` lines 45-85, 120-235 and 1925-2165, `src/stic/stic.h` lines 206-217, `src/cp1600/cp1600.c` lines 200-300. Read for behaviour.
//! - \[6] MAME, `src/mame/mattel/stic.h` lines 37-51, `src/mame/mattel/stic.cpp` (`read`, `write`), `src/mame/mattel/intv_m.cpp` (`interrupt`, `btb_fill`). Read for behaviour.
//! - \[7] jzIntv 1.0 beta 3, `src/stic/collision_notes.txt`, prose notes.
//! - \[8] jzIntv release 2020-07-12, `src/stic/stic_timings.h` and `src/stic/stic.c` lines 2283-2620. Read for behaviour.
//!
//! # Provenance
//!
//! Written from the documents above. \[5], \[6] and \[8] were read for behaviour
//! and constants; no code was copied or translated.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

pub mod background;
pub mod compose;
pub mod decode;
pub mod object;
pub mod palette;
pub mod picture;
pub mod registers;
pub mod sequencer;
pub mod timing;

#[cfg(test)]
mod tests;

/// The sixteen colours, by register value (official \[1], names per \[2]).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
#[repr(u8)]
pub enum Colour {
    Black = 0,
    Blue = 1,
    Red = 2,
    Tan = 3,
    DarkGreen = 4,
    Green = 5,
    Yellow = 6,
    White = 7,
    Grey = 8,
    Cyan = 9,
    Orange = 10,
    Brown = 11,
    Pink = 12,
    LightBlue = 13,
    YellowGreen = 14,
    Purple = 15,
}

/// Background cards per row.
pub const COLUMNS: usize = 20;
/// Background card rows.
pub const ROWS: usize = 12;
/// Words in the background table.
pub const BACKGROUND_WORDS: usize = COLUMNS * ROWS;
/// Pixels per card edge.
pub const CARD_SIZE: usize = 8;
/// Bytes in the character ROM (256 cards).
pub const GROM_BYTES: usize = 2048;
/// Bytes in the character RAM (64 cards).
pub const GRAM_BYTES: usize = 512;
/// Number of moving objects.
pub const OBJECTS: usize = 8;
