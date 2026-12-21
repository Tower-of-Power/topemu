// SPDX-License-Identifier: MPL-2.0
//! Hudson `HuC6271` ("RAINBOW"): the compressed-image decoder of the PC-FX.
//!
//! This header is the hardware specification (M-PCFX, issue #660).
//!
//! # Overview
//!
//! The chip turns a byte stream in KRAM into a picture layer, 256 pixels wide, in
//! strips of 16 lines. One compressed block is one strip. The stream is moved by the
//! `HuC6272` (KING), which also owns the start raster, the start address and the block
//! count; the chip itself has no raster counter. Its output goes to the `HuC6261` mixer
//! (`top_core::pcfx::huc6261`), one line at a time.
//!
//! There are two block families:
//!
//! - **JPEG-like** (types `FF`, `F8`): DCT blocks with fixed Huffman tables and
//!   quantisers carried in the stream. Output is direct YUV.
//! - **RLE** (types `F0`..`F3`): run-length coded palette indices.
//!
//! There are two strip buffers. One is decoded into while the other is shown, so a
//! strip reaches the screen 16 rasters after its transfer starts.
//!
//! Everything is integer arithmetic.
//!
//! # Ports
//!
//! I/O `0x200`..`0x2FF`, write only, decoded by `address & 0x1C`. Reads return 0.
//!
//! | Offset | Name | Bits | Effect |
//! |---|---|---|---|
//! | `0x00` | `HSCROLL` | 9 | see quirk 1 |
//! | `0x04` | `CONTROL` | 16 | bit 0 decode enable, bit 1 endless scroll |
//! | `0x08` | `NULL_Y` | 16 | null-run luma |
//! | `0x0C` | `NULL_U` | 16 | null-run U |
//! | `0x10` | `NULL_V` | 16 | null-run V |
//! | `0x14` | `HSYNC` | 16 | stored, no known effect |
//! | `0x18`, `0x1C` | | | ignored |
//!
//! Reset: `CONTROL`, `HSCROLL` and the three null registers 0, both quantiser sets
//! (working and base) all zero, both strip buffers invalid (transparent).
//!
//! # Transfer and strip sequence
//!
//! The KING registers that drive the chip (their port access belongs to `top-huc6272`):
//! `0x40` bit 0 enable and bit 1 raster interrupt, `0x41` KRAM start address (18 bits,
//! bit 17 = bank), `0x42` start raster (9 bits), `0x43` block count (5 bits; the manual
//! allows 1..16), and `0x0F` bit 12, the KRAM page. The `HuC6272` manual says values
//! written to these while a transfer is running apply after it.
//!
//! Once per raster, at the start of the line. Step 0 runs on every raster; steps 1 to 4
//! are skipped on raster 262, which exists only in 263-line fields.
//!
//! 0. If the raster equals `0x42` and `0x40` bit 0 is set, set *start pending*.
//! 1. If the window counter is not 0, decrement it. If it becomes 0, swap the two
//!    buffers and set the read row to 0.
//! 2. If the window counter is 0: if no blocks remain and *start pending* is set, load
//!    the remaining count from `0x43` and, if it is not 0, reload the read address from
//!    `0x41` and clear the *no header* latch (quirk 5). Then, if blocks remain, take one
//!    off, set the window counter to 16 and decode one block into the back buffer.
//! 3. Output one line from the front buffer at the read row, then advance the row
//!    modulo 16. When it wraps to 0 the front buffer becomes invalid.
//! 4. Clear *start pending*.
//!
//! Raster 262 does not count, so a window that spans it lasts one raster longer.
//! A start raster of 262 takes effect on raster 0 of the next field, and a start that
//! arrives while the last window of the previous transfer is still counting is lost.
//! Clearing `0x40` bit 0 sets the remaining count to 0 at once; the running window still
//! completes and its strip is shown. With start raster 6 and 15 blocks the picture
//! covers rasters 22..=261, the 240 visible lines.
//!
//! When `CONTROL` bit 0 is 0 at decode time, no byte is consumed and the strip is
//! transparent.
//!
//! # Block headers
//!
//! The stream is read byte by byte from the KRAM read address; the address keeps
//! advancing from strip to strip.
//!
//! 1. Read bytes until one is `0xFF`. The next byte is the type. If it is not one of
//!    `F0 F1 F2 F3 F8 FF`, go back to step 1; that byte is consumed (so `FF FF` is a
//!    header of type `FF`, and padding of zeros is skipped).
//! 2. Read the size: two bytes, big-endian, a **signed** 16-bit number. It counts the
//!    bytes after the four header bytes: quantiser tables, stored data (both bytes of
//!    every `FF 00` pair), alignment and the two trailing dummy bytes.
//! 3. If `size <= 2`: for type `FF` read 128 more bytes and discard them; for any type
//!    go back to step 1 (quirk 6).
//!
//! An `FF` block starts with 128 quantiser bytes: 64 for Y, then 64 for U and V, each in
//! natural order (index `row * 8 + column`). They are copied, unchanged, into both the
//! working and the base set. An `F8` block has no tables and uses the current working
//! set, including any rescale left by earlier strips. RLE blocks have no tables. The
//! chip has no built-in quantiser tables.
//!
//! After a block, the header search resumes at the end of its declared size, except as
//! quirk 4 says.
//!
//! # JPEG-like blocks
//!
//! ## Bit reader
//!
//! The data of a block is the `size` bytes after the size field, less the 128 table
//! bytes of an `FF` block. Bits are taken most significant first. A stored byte `FF` followed by `00` is one
//! data byte `FF`; both count against the size. Look-ahead may read past the last byte
//! of the block; those bits are zero and do not count as used.
//!
//! ## Huffman codes
//!
//! Four fixed tables, given by [`DC_LUMA`], [`DC_CHROMA`], [`AC_LUMA`] and
//! [`AC_CHROMA`]: the number of codes of each length, and the symbols in code order.
//! Codes are canonical: start with code 0 at length 1; for each length assign
//! consecutive codes to that many symbols, then double the next code. In addition each
//! AC table gives symbol `0x00` (end of block) the 5-bit code [`AC_END_OF_BLOCK`], which
//! the canonical assignment leaves free. All four tables are complete, so every bit
//! pattern decodes.
//!
//! A value of *n* bits `v` is read as: if `v < 2^(n-1)` then `v - (2^n - 1)`, else `v`;
//! `n = 0` gives 0 (the JPEG `EXTEND` rule).
//!
//! ## Strip layout
//!
//! A strip is 16 columns of 16 by 16 pixels, left to right. The DC predictors for Y, U
//! and V are 0 at the start of every strip. A column is coded as four 8 by 8 Y blocks
//! (top left, bottom left, top right, bottom right), then one U block and one V block.
//!
//! Each block starts with a DC symbol (luma table for Y, chroma table for U and V):
//!
//! - `0x00`..=`0x09`: a value of that many bits, added to the component's predictor.
//! - `0x10`..=`0x1F` (luma table only): **rescale** with `s = symbol - 0x10`, then read
//!   the next luma DC symbol for the same block. For every index `i`,
//!   `Y[i] = clamp((base_y[i] * s) >> 2, 1, 254)`; `UV[i]` is the same from the chroma
//!   base, except that `UV[0] = clamp(base_uv[0] >> 2, 1, 254)` whatever `s` is.
//! - [`DC_NULL_RUN`] (luma table only): read one symbol from the **AC luma** table, then
//!   as many value bits as its low nibble says, and discard them.
//!   `run = (symbol >> 4) + 1`.
//!
//! A null run met as the **first** DC of a column fills `run` whole columns, from this
//! one, with the null colour (columns past 15 are ignored), resets all three predictors
//! to 0 and continues at the column after the run. A null run met at the second, third
//! or fourth Y block reads the same bits but only contributes a difference of 0.
//!
//! The null colour is `Y = (NULL_Y + 0x80) & 0xFF`, `U = (NULL_U + 0x80) & 0xFF`,
//! `V = (NULL_V + 0x80) & 0xFF`, taken when the strip is decoded. Software writes
//! `0xFF80` to `NULL_Y` for black; the reset values give `80 80 80`.
//!
//! ## Coefficients
//!
//! `F[0] = (Q[0] * predictor) as i16` (keep the low 16 bits, signed). Then fill the 63
//! other positions in [`ZIGZAG`] order, `k` counting from 0, until `k = 63`. Read an AC
//! symbol (`run = symbol >> 4`, `bits = symbol & 0xF`):
//!
//! - `0x00`: all remaining positions are 0; the block ends.
//! - `0xF0` does not occur; the sixteen-zero symbol is `0x10` and writes 16 zeros.
//! - otherwise write `run` zeros, then `F[n] = (Q[n] * value) as i16` with
//!   `n = ZIGZAG[k]`. Writes that would pass position 63 are dropped.
//!
//! `Q` is the working Y set for Y blocks and the working UV set for U and V.
//!
//! ## Inverse DCT and samples
//!
//! With [`IDCT_BASIS`] `T`, for every `x`, `y` in `0..8`, in 64-bit integers:
//!
//! ```text
//! sum    = Σ_v Σ_u F[v * 8 + u] * T[x][u] * T[y][v]
//! f      = (sum + (1 << 23)) >> 24          (arithmetic shift)
//! sample = clamp(f + 128, 0, 255)
//! ```
//!
//! This is the inverse DCT without the usual factor 1/4, so a lone DC coefficient gives
//! `F[0] / 2`. U and V are 8 by 8 per column and are doubled in both directions by
//! repeating each sample. A JPEG-like pixel is `(Y, U, V)`, 8 bits each, and is always
//! opaque at this stage (`00 00 00` included).
//!
//! Whatever follows column 15 inside the block is not decoded (quirk 4 still applies to
//! it).
//!
//! # RLE blocks
//!
//! `shift = 4 - (type & 3)`, so `F0`, `F1`, `F2`, `F3` give 4, 3, 2, 1 and palettes of
//! up to 16, 32, 64 and 128 entries. The data is the `size - 2` stored bytes after the
//! size field. While stored bytes remain:
//!
//! 1. Read a token `b`. `index = b >> shift`, `count = b & ((1 << shift) - 1)`.
//! 2. If `count == 0`, read another byte `n` and set `count = n + 1`.
//! 3. Write `index` `count` times.
//!
//! Every byte read with value `FF`, token or count, also consumes the byte after it, and
//! both count. A token begun while bytes remain is finished, even if it needs a byte of
//! the trailing dummy. Pixels fill the strip in raster order, 256 per line, and runs
//! continue across lines. Writes past 4096 pixels are dropped. Pixels never written are
//! transparent (quirk 7).
//!
//! # Line output
//!
//! Each output line uses the `HSCROLL` and `CONTROL` values at the start of that line.
//!
//! - Endless (`CONTROL` bit 1): `out[x] = row[(x + (HSCROLL & 0xFF)) & 0xFF]`.
//! - Otherwise: `sx = (HSCROLL + x) & 0x1FF`; `out[x] = row[sx]` if `sx < 256`, else
//!   transparent.
//!
//! An invalid buffer gives a wholly transparent line. A line is, per pixel:
//! transparent, a palette index `1..=127` (index 0 is transparent), or direct YUV. The
//! palette offset (`HuC6261` register `0x07`), chroma key, priority and blending are
//! the mixer's.
//!
//! # Numbered quirks
//!
//! Each carries its source: *ref* = the reference emulator (the behaviour contract),
//! *manual* = NEC/Hudson text, *console* = a filmed console test reported by the second
//! emulator, *game* = a retail title's behaviour reported there.
//!
//! 1. `HSCROLL` takes only the low byte of each write: offset `+0`/`+1` sets bits 0..7,
//!    `+2`/`+3` sets bits 8..15, then the value is masked to 9 bits (ref). The other
//!    registers follow byte lanes; their upper halfword does nothing (ref).
//! 2. A header's size is signed. A negative size is at most a table header, never a
//!    block (ref).
//! 3. A block whose data ends before the 16 columns are decoded (a code or value bit
//!    would come from beyond the declared data) makes the whole strip transparent
//!    (manual, console; high). The trailing dummy bytes are data for this purpose:
//!    some streams finish their last code inside them (game; medium).
//! 4. In a JPEG-like block, a stored `FF` followed by anything but `00`, anywhere in the
//!    declared data, is the next block's header: the current block is abandoned, the
//!    header search resumes at that `FF`, and what it finds is decoded for the same
//!    strip (console; high). Data that
//!    follows column 15 is consumed and checked the same way. This happens once per
//!    strip: if the second block meets a header too, the strip is transparent and that
//!    header begins the next strip (console, one capture; low). The reference instead
//!    reads zero bits after the data and has no such restart.
//! 5. If [`HEADER_SCAN_LIMIT`] bytes pass in one search without a usable header, this
//!    strip and every remaining strip of the transfer are transparent (ref behaviour;
//!    the limit follows a console capture that needs at least 2824 bytes, where the
//!    reference stops at 512).
//! 6. A table-only header (type `FF` with `size <= 2`, for example `0x8FFF`) does not
//!    change the tables (ref). See U-1738.
//! 7. The reference leaves old bytes in RLE pixels a short block does not write; this
//!    specification makes them transparent instead (U-1737).
//! 8. A block is decoded from the bytes present when its window starts; if a model
//!    paces the KRAM fetch and a block's bytes have not all arrived when the window
//!    ends, the strip is transparent and the next one starts on time (manual, console).
//!    With an instantaneous fetch this never happens.
//! 9. The `HuC6272` reads ahead, so streams carry three zero words after each block
//!    (manual §3.4.2(4)). The header search skips them.
//!
//! # State
//!
//! Savestates hold the registers, both quantiser sets (working and base), both strip
//! buffers with their kind (invalid, palette, YUV), which buffer is front, the read row,
//! the window counter, the *no header* latch, the byte/bit decoder continuation, and
//! the decoded frame capture. The block count, *start pending* and KRAM read address
//! are KING state.
//!
//! The byte sink accepts one stored byte per call whenever a window requests input.
//! Null colour and decode enable are latched at window start. On underrun the partial
//! parser is discarded at the next window, which searches from the next supplied byte
//! (U-1737, U-1739, U-1740). A partially received table never becomes active.
//! A JPEG marker split across the declared end uses one byte of look-ahead to classify
//! it. No data bits are supplied by an escape that extends past the declared size.
//!
//! # Known unknowns
//!
//! - U-1736: the chip's IDCT precision and rounding, and whether chroma is interpolated.
//! - U-1737: damaged, short and late strips beyond the filmed cases.
//! - U-1738: table-only headers, and rescale codes after column 15.
//! - U-1739: port readback, offset `0x14` and the moment writes take effect.
//! - U-1740: how the chip paces its input and whether a strip can show partly decoded.
//!
//! # References and provenance
//!
//! Written for `TopEmu` from the sources below. The author read emulator sources to
//! establish behaviour and does not implement this module; nothing is copied from them.
//! The inverse DCT above is this project's own integer form; it was compared with the
//! reference's over random blocks and differed by at most 1 in a sample, so a
//! differential test should allow ±1 per Y, U and V.
//!
//! \[1\] Mednafen 1.32.1, `src/pcfx/rainbow.cpp`: zigzag `48`, bit reader `95`-`154`,
//! null colour `156`-`163`, symbols and rescale `165`-`255`, coefficients `257`-`300`,
//! ports `387`-`427`, header search and decode `429`-`721`, line output `723`-`798`,
//! reset `800`-`813`; `rainbow_{dcy,dcuv,acy,acuv}.inc` (Huffman); `idct.cpp` `100`-`269`;
//! `src/pcfx/king.cpp`: KRAM fetch `659`-`671`, registers `1590`-`1640`, sequence
//! `2489`-`2556`.
//!
//! \[2\] `PCFXemu`, commit `46e09734a9204c0bee09736bc54c68ba358abf55`:
//! `docs/rainbow-page9.md`, `docs/rainbow-block-boundaries.md`,
//! `docs/tank3d-hwtest6.md`, `mednafen/pcfx/rainbow_accurate.c`.
//!
//! \[3\] NEC/Hudson `HuC6272` device notes, §3.4 "`HuC6271` data transfer", PC-FXGA GMAKER
//! Starter Kit 1.0 (1995), as translated in the `pcfx_toolchain` collection, commit
//! `0ba9e9814ece14c29206aa9bcad1c74f9432ed19`.
//!
//! \[4\] Same commit: `tools/rainbow/rainbow_codec.py` and
//! `.agents/skills/pcfx-rainbow/SKILL.md` (stream framing as an encoder writes it). No
//! `HuC6271` manual is known to us.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod decoder;
mod jpeg;

pub use decoder::{DecoderView, Line, Phase, Pixel, Rainbow, RainbowState, Registers, SCHEMA};

/// Pixels per strip line.
pub const STRIP_WIDTH: usize = 256;
/// Lines per strip, and rasters per decode window.
pub const STRIP_HEIGHT: usize = 16;
/// Macroblock columns per strip.
pub const COLUMNS: usize = 16;
/// Bytes a header search examines before it gives up (quirk 5).
pub const HEADER_SCAN_LIMIT: u32 = 0x4000;

/// `CONTROL` bit 0: decoding enabled.
pub const CONTROL_ENABLE: u16 = 1 << 0;
/// `CONTROL` bit 1: the 256-pixel strip wraps horizontally.
pub const CONTROL_ENDLESS_SCROLL: u16 = 1 << 1;

/// Block type of a JPEG-like block that carries quantiser tables.
pub const BLOCK_JPEG_TABLES: u8 = 0xFF;
/// Block type of a JPEG-like block that reuses the tables.
pub const BLOCK_JPEG: u8 = 0xF8;
/// First of the four RLE block types, `F0`..=`F3`.
pub const BLOCK_RLE_FIRST: u8 = 0xF0;

/// DC luma symbol that starts a null run.
pub const DC_NULL_RUN: u8 = 0x0F;
/// The 5-bit end-of-block code (symbol `0x00`) of both AC tables.
pub const AC_END_OF_BLOCK: u8 = 0b11111;

/// One Huffman table: `counts[n]` codes of length `n + 1`, symbols in code order.
pub struct HuffmanTable {
    /// Number of codes of each length, 1 to 12 bits.
    pub counts: [u8; 12],
    /// Symbols in canonical code order.
    pub symbols: &'static [u8],
}

/// DC table of the Y blocks: categories, the null run and the sixteen rescale codes.
pub const DC_LUMA: HuffmanTable = HuffmanTable {
    counts: [0, 0, 7, 1, 0, 1, 2, 0, 16, 0, 0, 0],
    symbols: &[
        0x00, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x01, 0x08, 0x09, 0x0F, 0x10, 0x11, 0x12, 0x13,
        0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x1B, 0x1C, 0x1D, 0x1E, 0x1F,
    ],
};

/// DC table of the U and V blocks.
pub const DC_CHROMA: HuffmanTable = HuffmanTable {
    counts: [0, 3, 1, 1, 1, 1, 1, 2, 0, 0, 0, 0],
    symbols: &[0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09],
};

/// AC table of the Y blocks, without the end-of-block symbol.
pub const AC_LUMA: HuffmanTable = HuffmanTable {
    counts: [0, 2, 1, 2, 3, 4, 3, 0, 2, 0, 16, 112],
    symbols: &[
        0x01, 0x02, 0x03, 0x04, 0x11, 0x05, 0x12, 0x21, 0x06, 0x31, 0x41, 0x51, 0x13, 0x22, 0x61,
        0x07, 0x71, 0x09, 0x19, 0x29, 0x39, 0x49, 0x59, 0x69, 0x79, 0x89, 0x99, 0xA9, 0xB9, 0xC9,
        0xD9, 0xE9, 0xF9, 0x08, 0x14, 0x15, 0x16, 0x17, 0x18, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28,
        0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x52,
        0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x62, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x72, 0x73,
        0x74, 0x75, 0x76, 0x77, 0x78, 0x81, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x91, 0x92,
        0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 0xA7, 0xA8, 0xB1,
        0xB2, 0xB3, 0xB4, 0xB5, 0xB6, 0xB7, 0xB8, 0xC1, 0xC2, 0xC3, 0xC4, 0xC5, 0xC6, 0xC7, 0xC8,
        0xD1, 0xD2, 0xD3, 0xD4, 0xD5, 0xD6, 0xD7, 0xD8, 0xE1, 0xE2, 0xE3, 0xE4, 0xE5, 0xE6, 0xE7,
        0xE8, 0xF1, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7, 0xF8, 0x10,
    ],
};

/// AC table of the U and V blocks, without the end-of-block symbol.
pub const AC_CHROMA: HuffmanTable = HuffmanTable {
    counts: [0, 2, 1, 2, 4, 1, 5, 0, 2, 0, 16, 112],
    symbols: &[
        0x01, 0x02, 0x11, 0x03, 0x21, 0x04, 0x12, 0x31, 0x41, 0x51, 0x05, 0x13, 0x22, 0x61, 0x71,
        0x32, 0x81, 0x09, 0x19, 0x29, 0x39, 0x49, 0x59, 0x69, 0x79, 0x89, 0x99, 0xA9, 0xB9, 0xC9,
        0xD9, 0xE9, 0xF9, 0x06, 0x07, 0x08, 0x14, 0x15, 0x16, 0x17, 0x18, 0x23, 0x24, 0x25, 0x26,
        0x27, 0x28, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48,
        0x52, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x62, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x72,
        0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x91, 0x92,
        0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 0xA7, 0xA8, 0xB1,
        0xB2, 0xB3, 0xB4, 0xB5, 0xB6, 0xB7, 0xB8, 0xC1, 0xC2, 0xC3, 0xC4, 0xC5, 0xC6, 0xC7, 0xC8,
        0xD1, 0xD2, 0xD3, 0xD4, 0xD5, 0xD6, 0xD7, 0xD8, 0xE1, 0xE2, 0xE3, 0xE4, 0xE5, 0xE6, 0xE7,
        0xE8, 0xF1, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7, 0xF8, 0x10,
    ],
};

/// Natural index (`row * 8 + column`) of the 63 AC positions in coding order.
pub const ZIGZAG: [u8; 63] = [
    1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// `IDCT_BASIS[x][u] = round(4096 * c(u) * cos((2x + 1) u π / 16))`, `c(0) = 1/√2`,
/// otherwise 1.
pub const IDCT_BASIS: [[i32; 8]; 8] = [
    [2896, 4017, 3784, 3406, 2896, 2276, 1567, 799],
    [2896, 3406, 1567, -799, -2896, -4017, -3784, -2276],
    [2896, 2276, -1567, -4017, -2896, 799, 3784, 3406],
    [2896, 799, -3784, -2276, 2896, 3406, -1567, -4017],
    [2896, -799, -3784, 2276, 2896, -3406, -1567, 4017],
    [2896, -2276, -1567, 4017, -2896, -799, 3784, -3406],
    [2896, -3406, 1567, 799, -2896, 4017, -3784, 2276],
    [2896, -4017, 3784, -3406, 2896, -2276, 1567, -799],
];

#[cfg(test)]
mod tests {
    use super::{AC_CHROMA, AC_END_OF_BLOCK, AC_LUMA, DC_CHROMA, DC_LUMA, HuffmanTable, ZIGZAG};

    /// Sum of `2^(12 - length)` over the codes of a table.
    fn code_space(table: &HuffmanTable) -> u32 {
        table
            .counts
            .iter()
            .zip(1_u32..)
            .map(|(&count, length)| u32::from(count) << (12 - length))
            .sum()
    }

    #[test]
    fn huffman_tables_are_complete() {
        for table in [&DC_LUMA, &DC_CHROMA, &AC_LUMA, &AC_CHROMA] {
            let listed: usize = table.counts.iter().map(|&c| usize::from(c)).sum();
            assert_eq!(listed, table.symbols.len());
        }
        assert_eq!(code_space(&DC_LUMA), 1 << 12);
        assert_eq!(code_space(&DC_CHROMA), 1 << 12);
        // The AC tables leave exactly one 5-bit code for the end of block.
        assert_eq!(code_space(&AC_LUMA), (1 << 12) - (1 << 7));
        assert_eq!(code_space(&AC_CHROMA), (1 << 12) - (1 << 7));
        assert_eq!(AC_END_OF_BLOCK, 0x1F);
    }

    #[test]
    fn zigzag_covers_every_ac_position_once() {
        let mut sorted = ZIGZAG;
        sorted.sort_unstable();
        assert!(sorted.iter().copied().eq(1..64));
    }
}

#[cfg(test)]
extern crate std;
#[cfg(test)]
mod decoder_tests;
