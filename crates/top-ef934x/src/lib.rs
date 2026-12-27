// SPDX-License-Identifier: MPL-2.0
//! # Thomson EF9340 (VIN) / EF9341 (GEN) display controller pair
//!
//! **Used in:** Philips Videopac+ G7400 and Brandt Jopac JO7400 (plan
//! milestone M3, `PLUS1` / `PLUS2`). Also used in European videotex terminals
//! such as early Minitel units.
//!
//! ## Overview
//!
//! The EF9340 (video interface, VIN) and EF9341 (character generator and CPU
//! mailbox, GEN) form a two-chip character and semigraphic display processor.
//! The host microprocessor communicates solely with the EF9341 through two
//! 8-bit mailbox registers (`TA`, `TB`) selected by `B/_A` and `C/_T`. Two
//! external 1 KiB static RAM banks store the displayed page: RAM `A` holds
//! per-cell attributes and RAM `B` holds character or delimiter codes. An
//! optional extended character memory (RAM or ROM, addressed through
//! [`ExtendedMemory`]) supplies user-defined 8×10 pixel glyphs for codes
//! `$A0–$FF` (codes `$80–$9F` are reserved for delimiters in alphanumeric
//! mode and illegal codes in semigraphic mode).
//!
//! The pair outputs digital RGB plus the raw incrustation pin `I`
//! (packed into pixel bits `0..=3`: `b0` red, `b1` green, `b2` blue, `b3`
//! `I`). On the Videopac+ G7400 the EF9340/EF9341 share the video clock domain
//! with the Intel 8245 (`3.546895 MHz` nominal, `3.5625 MHz` on Jopac); the
//! board mixer (`PLUS2`) combines `I`, cartridge pin `B`, colour masks and
//! brightness separately.
//!
//! Evidence. The Thomson-EFCIS EF9340/EF9341 data sheet \[1] exists but has
//! not yet been extracted into page-level citations in this repository (see
//! `docs/research/odyssey2/README.md` §2.11). Until page-level datasheet
//! citations are verified, every behavioural rule below is contracted to the
//! pinned reference emulator MAME \[2] (`single-source (MAME)`). Confidence
//! levels follow `docs/process/CLEAN-ROOM.md`. Everything here is written in
//! our own words and structure.
//!
//! ## Register / port map
//!
//! ```text
//! Host interface (EF9341):
//!   command=1, reg_b=0  (write)  Load mailbox TA (parameter byte)
//!   command=1, reg_b=0  (read)   Status: b7 = BUSY (b6..b0 = 0)
//!   command=1, reg_b=1  (write)  Load mailbox TB and execute command (b7..b5):
//!                                  $00  Begin row: X = 0, Y = TA[4:0]
//!                                  $20  Load Y: Y = TA[4:0]
//!                                  $40  Load X: X = TA[5:0]
//!                                  $60  Increment cursor (X, Y)
//!                                  $80  Load M: M = TA
//!                                  $A0  Load R: R = TA
//!                                  $C0  Load Y0: Y0 = TA[5:0]
//!                                  $E0  Unassigned / no-op
//!   command=1, reg_b=1  (read)   Returns $00
//!   command=0, reg_b=0  (write)  Load mailbox TA (data byte)
//!   command=0, reg_b=0  (read)   Read mailbox TA
//!   command=0, reg_b=1  (write)  Load mailbox TB and execute write mode (M[7:5]):
//!                                  $00  Write RAM A/B at cursor, increment cursor
//!                                  $40  Write RAM A/B at cursor (no increment)
//!                                  $80  Write slice TA to extended RAM (if B >= $A0),
//!                                       increment M[3:0] mod 10
//!                                  other  No-op
//!   command=0, reg_b=1  (read)   Return previous TB and execute read mode (M[7:5]):
//!                                  $20  Read RAM A/B at cursor into TA/TB, increment
//!                                  $60  Read RAM A/B at cursor into TA/TB (no increment)
//!                                  $A0  Read slice into TA (extended RAM if B >= $A0,
//!                                       else ROM if B < $80 and slice < 10; TB = $FF),
//!                                       increment M[3:0] mod 10
//!                                  other  No-op
//!
//! Internal registers (EF9340):
//!   X   6-bit column cursor (0..=63)
//!   Y   5-bit row cursor (0..=31; 0..=23 regular, 31 service row)
//!   Y0  6-bit origin/zoom: b4..b0 top regular row, b5 vertical 2x zoom
//!   R   8-bit display control:
//!         b0  Display enable (0 = output $00 everywhere)
//!         b1  Boxing enable (window output on pin I)
//!         b2  Conceal enable
//!         b3  Service row enable (row 31 on scanlines 0..10)
//!         b4  Cursor display enable
//!         b5  Timing/TL mode bit (stored; no renderer effect here)
//!         b6  Frame rate: 0 = 60 Hz (210 lines), 1 = 50 Hz (250 lines)
//!         b7  Blink enable
//!   M   8-bit access mode:
//!         b7..b5  Transfer opcode (see data reads/writes above)
//!         b3..b0  Slice counter NT (increments modulo 10)
//!
//! Page RAM address mapping (1,024 bytes per bank, non-linear):
//!   Y in 24..=31 (Y & $18 == $18):  $318 | ((X & $38) << 2) | (X & $07)
//!   X >= 32 (X & $20 != 0):         $300 | ((Y & $07) << 5) | (Y & $18) | (X & $07)
//!   Otherwise (X < 32, Y < 24):     ((Y & $1F) << 5) | (X & $1F)
//!
//! Extended memory address encoding (20-bit callback argument):
//!   b3..b0   slice (ADR0..ADR3)
//!   b11..b4  character code (RAM B)
//!   b19..b12 attribute byte (RAM A)
//!
//! Attribute byte (RAM A) in display:
//!   Graphics mode (b7 = 1):
//!     b2..b0  foreground RGB (b0=R, b1=G, b2=B)
//!     b3      steady (0 = flash when R.b7 active, 1 = no flash)
//!     b6..b4  background RGB (b4=R, b5=G, b6=B)
//!   Alphanumeric mode (b7 = 0, code & $E0 != $80):
//!     b2..b0  foreground RGB (b0=R, b1=G, b2=B)
//!     b3      steady (0 = flash when R.b7 active, 1 = no flash)
//!     b4      double height
//!     b5      double width
//!     b6      inverted (swaps fg/bg and flash phase)
//!   Delimiter (b7 = 0, code & $E0 == $80):
//!     b2..b0  foreground RGB
//!     b6..b4  background RGB
//!     code b0 conceal (effective when R.b2 = 1)
//!     code b1 unbox (0 enters box when R.b1 = 1, 1 leaves box)
//!     code b2 underline (draws solid row on slice 9 for internal ROM glyphs)
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **Mailbox execution.** Writing `TA` stages a parameter byte without
//!    touching RAM or internal registers. Commands execute on a command-mode
//!    write to `TB`, and RAM/slice transfers execute on a data-mode write or
//!    read of `TB`. On a data-mode read of `TB`, the previous `TB` value is
//!    returned while the newly fetched pair replaces `TA` and `TB`
//!    (`single-source (MAME)` \[2]).
//! 2. **Busy status and timing.** Command status reads return bit 7 for
//!    `BUSY`. On real silicon transfers take finite clock cycles, and the
//!    EF9340 also provides internal sync timing; here `BUSY` clears
//!    immediately after each transfer and scanlines are pushed explicitly by
//!    the caller (`single-source (MAME)` \[2], U-4206).
//! 3. **Cursor increment wraps at 40, 48, 56 and 64.** After incrementing
//!    `X`, hitting 40, 48, 56 or 64 resets `X` to 0 and increments `Y` modulo
//!    32, wrapping 24 back to 0 (`single-source (MAME)` \[2]).
//! 4. **Slice read/write.** Slice commands operate on the page cell at
//!    `(X, Y)`. Writes forward to extended memory only when `B >= $A0`. Reads
//!    preset `TA` and `TB` to `$FF`, fetch from extended memory when
//!    `B >= $A0`, or from internal ROM when `B < $80` and `slice < 10` (with
//!    `A.b7` selecting the alphanumeric or semigraphic half). Both commands
//!    increment `M[3:0]` modulo 10 (`single-source (MAME)` \[2]).
//! 5. **Character ROM identity.** The 2,560-byte internal generator holds 128
//!    alphanumeric and 128 semigraphic 8×10 glyphs. No ROM bytes are bundled
//!    in this crate; the caller supplies [`CharacterRom`]. The reference
//!    records it as a datasheet transcription (CRC-32 `8de85988`, SHA-1
//!    `f8e3892234da6626eb4302e171179ada5a51fca8`, marked `BAD_DUMP` in \[2];
//!    U-4207).
//! 6. **Service row and zoom.** Scanlines `0..10` belong to row 31 when
//!    `R.b3` is set; otherwise they output black with `I = 1` (`$08`). Regular
//!    rows start at scanline 10 from origin `Y0[4:0]` modulo 24. When
//!    `Y0.b5` is set, regular rows double vertically (20 scanlines per row,
//!    each slice repeated twice) (`single-source (MAME)` \[2]).
//! 7. **Serial state and delimiters.** Each scanline resets `fg = 0`,
//!    `bg = 0`, `conceal = false`, `box = R.b1`, `underline = false` and
//!    `w_parity = false` at column 0. Delimiter cells (`A.b7 = 0`,
//!    `B & $E0 == $80`) render as solid foreground (`$FF`) using their own
//!    `fg`/`bg` and take effect starting with the *next* column. Illegal
//!    graphics codes (`A.b7 = 1`, `B & $E0 == $80`) also output `$FF`
//!    without modifying serial state (`single-source (MAME)` \[2], U-4208).
//! 8. **Double height and double width.** Alphanumeric cells with `A.b4` set
//!    map the 20-line pair through `s = (s - 1) / 2` (with `s = 0` kept at 0
//!    and `h_parity` adding 10 on the lower row). At the end of odd scanlines
//!    ending a slice-9 cell row (`vpos >= 10 && vpos & 1 == 1 && slice == 9`),
//!    `h_parity` toggles if any double-height cell was seen on that line,
//!    otherwise resets to `false`. Alphanumeric cells with `A.b5` set expand
//!    each 8-bit glyph row into 16 doubled pixels across two adjacent cells;
//!    `w_parity` flips per double-width cell and clears on normal cells
//!    (`single-source (MAME)` \[2], U-4208).
//! 9. **Flashing and cursor.** The blink prescaler increments once per
//!    frame modulo 32 (60 Hz) or 24 (50 Hz), toggling `blink` when wrapping
//!    to 0 (~0.5 s period). When `R.b7` is set, non-cursor, non-delimiter
//!    cells without `A.b3` blank their foreground pixels during the active
//!    blink phase; inverted alphanumeric cells (`A.b6`) reverse the blink
//!    phase. A cursor (`R.b4` set at `(X, Y)`) inverts the cell when not in
//!    the blink-off phase (`single-source (MAME)` \[2], U-4208).
//! 10. **Raw incrustation (`I`) output.** Bit 3 (`pixel::INCRUSTATION = $08`)
//!     is the chip's raw `I` pin output, not a board-level opacity verdict.
//!     It is cleared when the display is disabled (`R.b0 = 0` or past visible
//!     height) or inside an active boxed region (`box = true`), and set
//!     otherwise. Inside concealed or boxed pixels the RGB bits are forced
//!     to 0. Board-level priority, opacity, brightness and collision routing
//!     belong to the G7400 mixer in `PLUS2` (`single-source (MAME)` \[2]).
//! 11. **Savestate identity.** The standalone chunk `EF93` v1 stores all
//!     internal registers, blink/parity state and both 1 KiB page RAM banks
//!     in `schemas/shared.lock`.
//!
//! ## Known unknowns
//!
//! - U-4198 — Videopac+ G7400 board addressing, transparency latch, cell
//!   grid and added keyboard matrix (`PLUS2`).
//! - U-4206 — EF9340/EF9341 `BUSY` duration, command cycle timing and
//!   internal display sync vs external timing.
//! - U-4207 — EF9341 internal character ROM verification (currently marked
//!   `BAD_DUMP` in reference \[2]).
//! - U-4208 — Attribute and rendering edge cases: double-height/width parity,
//!   `A.b3` flash polarity, illegal codes, `RES` pin and `R.b5` (`TL`).
//!
//! ## References
//!
//! 1. Thomson-EFCIS, *EF9340 / EF9341 Semi-Graphic CRT Display Processor*
//!    data sheet and application note (cited as background; revision and page
//!    citations pending extraction).
//! 2. MAME at commit `43299ee947b34307404b8c726a19cefd1357d1ad`:
//!    `src/devices/video/ef9340_1.h:1-119`,
//!    `src/devices/video/ef9340_1.cpp:1-498` (registers, commands, page RAM
//!    mapping, slice access, blink prescaler and scanline rendering), and
//!    `src/mame/philips/odyssey2.cpp:326-365` (G7400 colour mixing),
//!    `:458-530`, `:840-870` (wiring), `:874-880` (Jopac clock selection),
//!    and `:269-295` (RGB bit order). Read for behaviour; no code was taken.
//! 3. Tower of Power, `docs/research/odyssey2/README.md` §2.7 and §2.11,
//!    and `docs/research/odyssey2/plan.md` (decision D11).
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod charset;
mod chip;
pub mod regs;

#[cfg(test)]
mod tests;

pub use charset::{
    CHAR_HEIGHT, CHAR_WIDTH, CHARACTER_COUNT, CHARACTER_ROM_LEN, CHARACTER_ROM_SHA1, CharacterRom,
    ExtendedMemory, NoExtendedMemory,
};
pub use chip::{Ef934x, Registers, RenderError, exram_addr, page_addr};
pub use regs::{attr, cmd, delim, m, pixel, r, status, y0};

/// Bytes per internal page RAM bank (RAM `A` for attributes, RAM `B` for codes).
pub const PAGE_RAM_LEN: usize = 0x400;
/// Number of character columns per row.
pub const COLUMNS: usize = 40;
/// Active display width in pixels (`40 × 8`).
pub const DISPLAY_WIDTH: usize = COLUMNS * CHAR_WIDTH;
/// Scanlines in the top service row.
pub const SERVICE_ROW_HEIGHT: u16 = 10;
/// Logical row index of the service row.
pub const SERVICE_ROW: u8 = 31;
/// Number of regular scrollable page rows (`0..24`).
pub const REGULAR_ROWS: u8 = 24;
/// Active height in scanlines in 60 Hz mode (service row + 20 rows at 1× zoom).
pub const HEIGHT_60HZ: u16 = 210;
/// Active height in scanlines in 50 Hz mode (service row + 24 rows at 1× zoom).
pub const HEIGHT_50HZ: u16 = 250;
/// Chunk tag for standalone EF9340/EF9341 savestate (`schemas/shared.lock`).
pub const CHUNK: [u8; 4] = *b"EF93";
/// Chunk version for standalone EF9340/EF9341 savestate.
pub const VERSION: u16 = 1;
