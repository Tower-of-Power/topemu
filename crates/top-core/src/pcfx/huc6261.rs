// SPDX-License-Identifier: MPL-2.0
//! Hudson `HuC6261`: video timing master, palette and layer mixer of the PC-FX.
//!
//! This header is the hardware specification (M-PCFX, issue #660) and this module is
//! its implementation (issue #682). The board wires it; the module holds no other chip.
//!
//! # Overview
//!
//! The `HuC6261` owns the video clock: it drives the dot clock and sync of both
//! `HuC6270` VDCs, counts rasters, and each line mixes three sources into one YUV
//! line:
//!
//! - the **VDC** source, one pixel chosen from the two `HuC6270`s (sprite or background),
//! - the **KING** source, one pixel chosen by the `HuC6272` from its BG0..BG3,
//! - the **RAINBOW** source, one pixel from the `HuC6271` (`top-huc6271`).
//!
//! It holds 512 palette entries in YUV, seven plane priorities, a chroma key for
//! RAINBOW YUV, and "cellophane" blending. All arithmetic is integer.
//!
//! # Ports
//!
//! I/O `0x300`..`0x3FF` (the address map is the board's). Address bit 2 selects:
//!
//! | Bit 2 | Write | Read |
//! |---|---|---|
//! | 0 | address register `AR = value & 0x1F` | status |
//! | 1 | register selected by `AR` | register selected by `AR` |
//!
//! Accesses are 16-bit. A byte write writes the zero-extended byte; a byte read returns
//! the low byte; a 32-bit access is two halfword accesses to the same register, low
//! half first (so one word can write two palette entries).
//!
//! Status: bits 0..4 `AR`; bits 5..13 the raster counter; bit 14 `O/E`; bit 15 display
//! period, 0 when in horizontal blank (clock 1024 to the end of the line), or on a
//! raster below 22, or on raster 262, else 1.
//!
//! # Registers
//!
//! | `AR` | Name | Stored | Contents |
//! |---|---|---|---|
//! | `00` | `CR` | 16 bits | control, below |
//! | `01` | `CPA` | 9 bits | palette address; writing also loads the read latch |
//! | `02` | `CPW` | 16 bits | palette write: store, latch = value, `CPA` + 1 |
//! | `03` | `CPR` | | palette read: return latch, `CPA` + 1, latch = `palette[CPA]` |
//! | `04` | `CPO1` | 16 bits | low byte VDC BG offset, high byte VDC sprite offset |
//! | `05` | `CPO2` | 16 bits | low byte BMG0 offset, high byte BMG1 offset |
//! | `06` | `CPO3` | 16 bits | low byte BMG2 offset, high byte BMG3 offset |
//! | `07` | `CPO4` | `0x00FF` | RAINBOW offset |
//! | `08` | `PRI1` | `0x0777` | bits 0..2 VDC BG, 4..6 VDC sprite, 8..10 RAINBOW |
//! | `09` | `PRI2` | `0x7777` | bits 0..2 BMG0, 4..6 BMG1, 8..10 BMG2, 12..14 BMG3 |
//! | `0A` | `CKY` | 16 bits | low byte minimum Y, high byte maximum |
//! | `0B` | `CKU` | 16 bits | same for U |
//! | `0C` | `CKV` | 16 bits | same for V |
//! | `0D` | `CCR` | 16 bits | fixed colour, palette format |
//! | `0E` | `BLE` | 16 bits | cellophane enables, below |
//! | `0F` | `SPBL` | 16 bits | bit n: sprite palette bank n may blend |
//! | `10`..`15` | `1A 1B 2A 2B 3A 3B` | `0x0FFF` | coefficients: Y 8..11, U 4..7, V 0..3 |
//! | `16`..`1F` | | | writes ignored, reads 0 |
//!
//! Registers `00`, `01` and `04`..`15` read back what is stored; software relies on
//! read-modify-write of `CR`. Reading `02` returns 0 with no side effect. Writes to `03`
//! are ignored.
//!
//! `CR`: bits 0..1 `DCC` (0 non-interlace 263 lines, 1 non-interlace 262, 2 interlace,
//! 3 interlace with half-dot shift); bit 2 external sync (not used on PC-FX); bit 3 dot
//! clock (0: 5 MHz, 1: 7 MHz); bits 4..5 unused; bit 6 BG 256-colour combine; bit 7
//! sprite 256-colour combine; bit 8 VDC BG enable; bit 9 VDC sprite enable; bits 10..13
//! BMG0..BMG3 enable; bit 14 RAINBOW enable.
//!
//! `BLE`: two bits per plane, 0 off or 1/2/3 = coefficient pair: bits 0..1 VDC BG, 2..3
//! VDC sprite, 4..5 BMG0, 6..7 BMG1, 8..9 BMG2, 10..11 BMG3, 12..13 RAINBOW; bit 14
//! enables front/back cellophane, bit 15 chooses 0 back or 1 front.
//!
//! Reset: every register and `AR` 0 except `SPBL = 0xFFFF`; all 512 palette entries 0
//! (the manual clears only entry 0 and leaves the rest undefined). Raster counter 0,
//! 263-line field, `O/E = 0`, 5 MHz, and the line position is one clock before the
//! raster increment (1071).
//!
//! # Palette
//!
//! 512 entries of 16 bits: Y in bits 8..15, U in 4..7, V in 0..3. The 4-bit U and V are
//! widened by four zero bits, so the neutral 8 becomes `0x80`. A plane's palette
//! address is `(colour + 2 * offset) mod 512`, `offset` being that plane's byte of
//! `CPO1`..`CPO4`. CPU accesses use no offset. A write changes the entry at once: each
//! lookup sees the palette as it is at the moment of the lookup (see Latching).
//!
//! # Timing
//!
//! The master clock is 945/44 MHz ([`super::board::PCFX_MASTER_CLOCK_HZ`]). A line is [`LINE_CLOCKS`] clocks in both dot
//! clock modes. With clock 0 at the start of the display period:
//!
//! | Clock | Event |
//! |---|---|
//! | 0 | registers latched, dot clock chosen; KING and RAINBOW produce their line |
//! | 1024 | VDC line composed and the line mixed; horizontal blank starts; `HSYNC` asserted to both VDCs |
//! | 1072 | raster counter increments, or wraps to 0 |
//! | 1227 | `HSYNC` released to the VDCs at 7 MHz |
//! | 1237 | `HSYNC` released to the VDCs at 5 MHz |
//!
//! When the counter becomes 0, `VSYNC` is asserted to both VDCs, the new field's mode
//! is taken from `DCC` and `O/E` is set; this is also the frame boundary. `VSYNC` is
//! released when the counter becomes 3. The KING raster interrupt compares against the
//! counter at its increment (`top-huc6272`).
//!
//! Rasters 22..=261 are visible, 240 lines. A field has 263 lines (counter 0..=262) or
//! 262 (0..=261):
//!
//! - non-interlace: `DCC` 0 gives 263 lines with `O/E = 0`; `DCC` 1 gives 262 lines
//!   with `O/E = 1`;
//! - interlace (`DCC` 2 or 3): fields alternate 262 lines (`O/E = 1`) and 263 lines
//!   (`O/E = 0`); the first field after entering interlace is the `O/E = 1` one.
//!
//! In interlace the picture row of raster `r` is `2 * (r - 22) + O/E`, so the `O/E = 1`
//! field holds the lower rows; otherwise it is `r - 22`.
//!
//! The VDC dot clock is the master clock divided by 4 (5 MHz) or 3 (7 MHz). It runs
//! freely, carrying its remainder across lines; both VDCs are clocked together.
//!
//! # Sources
//!
//! ## VDCs
//!
//! VDC-A is at I/O `0x400`, VDC-B at `0x500`; the chips themselves are M-PCE's
//! `HuC6270`. For every dot each delivers 9 bits: bit 8 sprite (1) or background (0),
//! bits 4..7 palette bank, bits 0..3 pen. Pen 0 is transparent. VDC-B is the upper chip:
//!
//! 1. if `CR` bit 7 is set and B is a sprite pixel with bit 7 set and pen not 0, the
//!    result is a sprite pixel of colour `(pen_a << 4) | pen_b`;
//! 2. else if `CR` bit 6 is set and B is a background pixel with bit 7 set and pen not
//!    0, the result is a background pixel of colour `(pen_a << 4) | pen_b`;
//! 3. else B if its pen is not 0, else A.
//!
//! The result is transparent when its low nibble is 0. Its palette address uses the
//! `CPO1` byte of its class, and it takes the priority, enable bit and `BLE` field of
//! its class. A disabled class does not reveal the pixel the VDCs hid behind it.
//!
//! A VDC enters its HDS period eight dots after `HSYNC` is released, so the picture starts
//! at `release + (8 + 8 * (HDS + 1)) * divider`. The usual `HSR = 0202` at 5 MHz gives
//! 1237 + 32 * 4 = 1365, which is KING dot 0. `HSR = 0402` at 7 MHz gives 1371, VDC dot 2
//! of the line (ref).
//!
//! At 5 MHz the line is the first 256 dots from clock 0; at 7 MHz it is 341 and a part,
//! sampled as described under Output.
//!
//! ## KING
//!
//! Per 256-dot line, each pixel is transparent, or names one of BG0..BG3 with either a
//! palette index (address as above, offset from `CPO2`/`CPO3`) or a direct YUV value.
//! The `HuC6272` has already ordered BG0..BG3 and applied its own transparency
//! (index 0; in direct modes `Y = 0`); this chip cannot reorder them. A BG disabled in
//! `CR` still hides any BG the `HuC6272` put behind it.
//!
//! ## RAINBOW
//!
//! Per 256-dot line, each pixel is transparent, a palette index `1..=127` (offset
//! `CPO4`) or direct YUV. See `top-huc6271`.
//!
//! ### Chroma key
//!
//! Only direct-YUV RAINBOW pixels, only at 5 MHz. The pixel is transparent when
//! `Ymin <= Y <= Ymax`, `Umin <= U <= Umax` and `Vmin <= V <= Vmax`. Any range with
//! maximum below minimum disables the key. After reset the key is exactly `00 00 00`.
//!
//! # Latching
//!
//! - At clock 0: `CR` bits 3 and 8..14, `CPO2`..`CPO4`, `PRI1`, `PRI2`, `CKY`..`CKV`,
//!   `CCR`, `BLE`, `SPBL` and the coefficients. KING and RAINBOW palette lookups happen
//!   here.
//! - At clock 1024: `CR` bits 6, 7 and `CPO1`; VDC and backdrop palette lookups.
//! - At raster 0: `CR` bits 0..1.
//!
//! A register written during a line therefore affects the following line, except as
//! the second bullet says.
//!
//! # Priority
//!
//! A plane whose `CR` enable bit is clear is hidden (RAINBOW also when its line is
//! invalid). Otherwise its register value 0..7 orders it, larger in front; 0 is the back
//! but still visible. Equal values are resolved, back to front: BMG0, BMG1, BMG2, BMG3,
//! VDC BG, VDC sprite, RAINBOW.
//!
//! Each dot has at most three candidates (the VDC pixel, the KING pixel and the RAINBOW
//! pixel); sort them by plane order and apply them back to front, skipping transparent
//! and hidden ones.
//!
//! The **backdrop** is `palette[0]` (no offset) when any of `CR` bits 8..14 is set, else
//! `Y = 0, U = V = 0x80`.
//!
//! # Cellophane
//!
//! Only at 5 MHz. A blend of an upper pixel `a` over a lower pixel `b` with pair *k*
//! takes coefficients `ka` from register `kA` and `kb` from `kB`, 0..8 meaning eighths,
//! each component separately:
//!
//! ```text
//! Y = min((Ya * kaY) / 8 + (Yb * kbY) / 8, 255)
//! U = clamp(((Ua - 128) * kaU) / 8 + ((Ub - 128) * kbU) / 8 + 128, 0, 255)
//! V = likewise
//! ```
//!
//! Every division truncates toward zero and is done per product. Values 9..15 are
//! unsupported: keep the low 8 bits of each Y product, and the low 8 bits, signed, of
//! each U or V product, before adding.
//!
//! A plane blends when its `BLE` field is not 0. One exception: a sprite pixel whose
//! palette bank (bits 4..7 of its colour) has its `SPBL` bit 0 is opaque. Blends chain:
//! the result takes the upper plane's place and a plane above may blend over it. A
//! plane that does not blend simply replaces what is below. Planes from the same source
//! never blend with each other, since only one reaches the mixer.
//!
//! - **Normal** (`BLE` bit 14 clear): the base is the backdrop. A blending pixel blends
//!   only if something below it is a plane pixel; over the bare backdrop it is opaque.
//! - **Back** (bit 14 set, bit 15 clear): the base is `CCR`, and every blending pixel
//!   blends, the lowest one with `CCR` itself. With all transparent the output is `CCR`.
//! - **Front** (bits 14 and 15 set): compose as in Normal over the base
//!   `00 80 80` (not `palette[0]`), then blend `CCR` as the upper pixel over the result
//!   with pair 1 (`1A` for `CCR`, `1B` for the composite), whatever the dot holds.
//!
//! `BLE` bit 15 alone does nothing.
//!
//! # Output
//!
//! - 5 MHz: 256 samples per line, one per dot of every source.
//! - 7 MHz: 1024 samples per line, one per master clock of the display period; sample
//!   `s` takes VDC dot `s / 3` and KING and RAINBOW pixel `s / 4`.
//!
//! The width may change from line to line. The chip's output is analog Y, U, V. For
//! presentation the result is converted with `u = U - 128`, `v = V - 128`, each offset
//! truncated toward zero after dividing by `2^22` ([`RGB_SHIFT`]):
//!
//! ```text
//! R = clamp(Y + (R_U * u + R_V * v) / 2^22, 0, 255)
//! G = clamp(Y + (G_U * u + G_V * v) / 2^22, 0, 255)
//! B = clamp(Y + (B_U * u + B_V * v) / 2^22, 0, 255)
//! ```
//!
//! The sum fits `i32`, and over all 65536 `(U, V)` pairs equals the reference's matrix.
//!
//! # Numbered quirks
//!
//! Sources: *ref* = the reference emulator (the behaviour contract), *manual* = the
//! NEC/Hudson device notes, *console* = a console test reported by the second emulator.
//!
//! 1. `SPBL` resets to `0xFFFF` (manual §2.11; the reference clears it; high).
//! 2. Reading `02` gives 0 (console; the reference returns the latch and advances;
//!    medium). Reading `03` returns palette data (ref; at least one title reads it).
//! 3. `O/E` is 1 in every 262-line field and 0 in every 263-line one, interlaced or not
//!    (console; medium). The reference instead takes the field length from `DCC` bit 0
//!    in all modes, starts interlace with `O/E = 0` and keeps `O/E = 0` otherwise.
//! 4. The reference samples `DCC` bit 0 at every raster step; this specification samples
//!    both bits at raster 0 (manual: next vertical period; medium).
//! 5. The dot clock bit takes effect on the next line (ref), though the manual says the
//!    next field (U-1741).
//! 6. `HSYNC` to the VDCs ends 10 clocks earlier at 7 MHz (ref; a console test of VDC
//!    phase agrees; medium).
//! 7. The tie order between equal priorities is the reference's. The manual forbids
//!    duplicates and says that after reset the order is `HuC6270`, then `HuC6272`, then
//!    `HuC6271`, front to back (U-1742).
//! 8. Front cellophane over a dot with nothing on it gives `1A * CCR + 1B * black`
//!    (ref), where the manual says the fixed colour itself (U-1742).
//! 9. The palette should be accessed only in blanking (manual: noise on screen).
//!    Accesses in the display period behave normally here (U-1745).
//! 10. The `HuC6273` (PC-FXGA) can replace VDC-B at this chip's input (manual §2.12); it
//!     is not part of this module. The feasibility report calls the replaced chip the
//!     lower one; both inputs here take any source, and `S-HuC6273` settles which.
//!
//! # State
//!
//! Savestates hold `AR`, all registers, the palette, `CPA` and the read latch, the line
//! position, raster counter, field length, interlace flag and `O/E`, the dot clock
//! remainder and the values latched for the current line. The field length follows
//! `O/E` (quirk 3), so it has no field of its own. The latched values include the line's
//! inputs: the KING and RAINBOW pixels after their lookups, and the VDC dots received
//! so far.
//!
//! # Interface
//!
//! [`Huc6261`] counts master clocks and never sees a timestamp. The board keeps the
//! absolute time of the chip's last edge and drives it edge by edge:
//!
//! 1. [`Huc6261::clocks_to_next_edge`] gives the distance to the next VDC dot or line
//!    event, and [`Huc6261::step`] advances exactly that far. Nothing observable
//!    changes between edges.
//! 2. When [`Edges::dot`] is set, the board passes the pixel of each VDC to
//!    [`Huc6261::vdc_dot`], before it acts on a line event of the same edge. Each
//!    input is a plain 9-bit index, so the board chooses what feeds it (ADR-0037 §11).
//! 3. On [`LineEvent::Start`] it calls [`Huc6261::load_layers`] with the KING and
//!    RAINBOW lines, before any other write to this chip at that time.
//! 4. On [`LineEvent::HBlank`] it calls [`Huc6261::emit_line`] (or
//!    [`Huc6261::mix_line`]), which changes nothing.
//! 5. It copies [`Huc6261::hsync`] and [`Huc6261::vsync`] to the VDCs after each line
//!    event. A raster event to 0 ends the field.
//!
//! Choices this module makes where the text above is silent:
//!
//! - A dot at clock 0 belongs to the line that starts there. A dot at clock 1024 is in
//!   the blanking.
//! - A change of dot clock keeps the clocks left to the next dot; the new divider
//!   applies from the reload after it.
//! - At 7 MHz the last samples can fall on a dot that arrives after clock 1024; they
//!   repeat the last dot received. A line with no dot at all is transparent (U-1743).
//! - The `HSYNC` and `VSYNC` levels follow the line position and raster counter, after
//!   reset too: both are asserted there.
//! - The dot divider counts from reset, the first dot four clocks after it.
//!
//! # Known unknowns
//!
//! - U-1741: the exact moment each register is taken.
//! - U-1742: priority ties, reset order, front cellophane over nothing, coefficients 9..15.
//! - U-1743: horizontal phase of the VDC picture against KING and RAINBOW, half-dot shift.
//! - U-1744: the analog YUV output and its conversion to RGB.
//! - U-1745: palette access during display and the timing of status changes.
//!
//! # References and provenance
//!
//! Written for `TopEmu` from the sources below. The author read emulator sources to
//! establish behaviour and does not implement this module; nothing is copied from them.
//!
//! \[1\] NEC/Hudson "Device Notes: `HuC6261`", PC-FXGA GMAKER Starter Kit 1.0,
//! 10 November 1995, as translated in the `pcfx_toolchain` collection (commit
//! `0ba9e9814ece14c29206aa9bcad1c74f9432ed19`); the Japanese original governs.
//!
//! \[2\] Mednafen 1.32.1, `src/pcfx/king.cpp`: state `79`-`150`, coefficient tables
//! `225`-`233`, priority `236`-`333`, latching `336`-`364`, palette cache `367`-`380`,
//! ports `695`-`808`, mixer priority map `1766`-`1820`, reset `1837`-`1885`, colour
//! tables `2385`-`2452`, chroma key `2560`-`2625`, VDC selection `2661`-`2707`, mixing
//! `2709`-`2940` with `king_mix_body.inc`, line phases `2975`-`3095`.
//!
//! \[3\] `PCFXemu`, commit `46e09734a9204c0bee09736bc54c68ba358abf55`: comments of
//! `mednafen/pcfx/king.c` (console tests of status, `CPW` reads, field lengths, palette
//! dots), `docs/README_HUC6261_TIMING_V3.md`, `docs/README_HUC6261_DOTWIDTH.md`,
//! `docs/TETSU_COLOR_CONVERSION_V24.md`, `docs/YUV_INVERSE_MATRIX_V27.md`.

/// Master clocks per line, at both dot clocks.
pub const LINE_CLOCKS: u32 = super::board::PCFX_CLOCKS_PER_LINE;
/// Master clocks of the display period; horizontal blank starts here.
pub const ACTIVE_CLOCKS: u32 = 1024;
/// Line position where the raster counter changes.
pub const RASTER_STEP_CLOCK: u32 = 1072;
/// Line position where `HSYNC` to the VDCs ends at 5 MHz.
pub const HSYNC_END_5MHZ: u32 = 1237;
/// Line position where `HSYNC` to the VDCs ends at 7 MHz.
pub const HSYNC_END_7MHZ: u32 = 1227;
/// Master clocks per VDC dot at 5 MHz.
pub const DOT_DIVIDER_5MHZ: u32 = 4;
/// Master clocks per VDC dot at 7 MHz.
pub const DOT_DIVIDER_7MHZ: u32 = 3;

/// First visible raster.
pub const FIRST_VISIBLE_RASTER: u32 = 22;
/// Visible rasters per field.
pub const VISIBLE_LINES: u32 = 240;
/// Lines of a long field.
pub const LONG_FIELD_LINES: u32 = super::board::PCFX_LINES_PER_FIELD;
/// Lines of a short field.
pub const SHORT_FIELD_LINES: u32 = super::board::PCFX_LINES_PER_SHORT_FIELD;
/// Raster at which `VSYNC` to the VDCs ends.
pub const VSYNC_END_RASTER: u32 = 3;

/// Palette entries.
pub const PALETTE_ENTRIES: usize = 512;
/// `SPBL` after reset.
pub const SPBL_RESET: u16 = 0xFFFF;

/// `CR` bit 3: 7 MHz dot clock.
pub const CR_DOT_CLOCK_7MHZ: u16 = 1 << 3;
/// `CR` bit 6: background 256-colour combine.
pub const CR_BG_COMBINE: u16 = 1 << 6;
/// `CR` bit 7: sprite 256-colour combine.
pub const CR_SPRITE_COMBINE: u16 = 1 << 7;
/// `CR` bits 8..14: the plane enables.
pub const CR_PLANE_ENABLES: u16 = 0x7F00;
/// `BLE` bit 14: front or back cellophane enabled.
pub const BLE_FIXED_COLOR: u16 = 1 << 14;
/// `BLE` bit 15: front rather than back cellophane.
pub const BLE_FRONT: u16 = 1 << 15;

/// Fraction bits of the YUV to RGB matrix.
pub const RGB_SHIFT: u32 = 22;
/// Red from U.
pub const R_U: i32 = -165;
/// Red from V.
pub const R_V: i32 = 4_780_785;
/// Green from U.
pub const G_U: i32 = -1_655_115;
/// Green from V.
pub const G_V: i32 = -2_434_795;
/// Blue from U.
pub const B_U: i32 = 8_522_824;
/// Blue from V.
pub const B_V: i32 = -2019;

use top_bus::av::Parity;
use top_state::{MemBlock, MemClass, MemId, Pod, StateError, Stateful};

mod color;
mod inputs;
mod mixer;
#[cfg(test)]
mod tests;
mod view;

pub use color::Yuv;
pub use inputs::{KingBg, KingPixel, RainbowPixel, VdcPixel};
pub use mixer::{LineFormat, Plane};
pub use view::{Huc6261View, PlaneView};

/// Pixels in one KING line.
pub const KING_LINE_PIXELS: usize = 256;
/// Pixels in one RAINBOW line.
pub const RAINBOW_LINE_PIXELS: usize = 256;
/// VDC dots kept for one line: the 7 MHz line.
pub const MAX_VDC_DOTS: usize = 342;
/// Output samples of the widest line.
pub const MAX_LINE_SAMPLES: usize = 1024;

/// State chunk identity (ADR-0037 §8).
pub const HUC6261_CHUNK: [u8; 4] = *b"6261";
/// State chunk version.
pub const HUC6261_STATE_VERSION: u16 = 1;
/// State path of the chunk and its blocks.
pub const HUC6261_PATH: [u8; 4] = *b"VCE0";

/// Line position at reset.
const RESET_LINE_CLOCK: u16 = 1071;
const PALETTE_BYTES: usize = PALETTE_ENTRIES * 2;
const PALETTE_MASK: u16 = 0x01FF;

// The line block: resolved KING pixels, resolved RAINBOW pixels, VDC dot pairs.
const KING_OFFSET: usize = 0;
const RAINBOW_OFFSET: usize = KING_OFFSET + KING_LINE_PIXELS * 4;
const VDC_OFFSET: usize = RAINBOW_OFFSET + RAINBOW_LINE_PIXELS * 4;
const LINE_BYTES: usize = VDC_OFFSET + MAX_VDC_DOTS * 4;

const REG_CR: u8 = 0x00;
const REG_CPA: u8 = 0x01;
const REG_CPW: u8 = 0x02;
const REG_CPR: u8 = 0x03;
const REG_CPO1: u8 = 0x04;
const REG_CPO3: u8 = 0x06;
const REG_CPO4: u8 = 0x07;
const REG_PRI1: u8 = 0x08;
const REG_PRI2: u8 = 0x09;
const REG_CKY: u8 = 0x0A;
const REG_CKV: u8 = 0x0C;
const REG_CCR: u8 = 0x0D;
const REG_BLE: u8 = 0x0E;
const REG_SPBL: u8 = 0x0F;
const REG_1A: u8 = 0x10;
const REG_3B: u8 = 0x15;

const CPO4_MASK: u16 = 0x00FF;
const PRI1_MASK: u16 = 0x0777;
const PRI2_MASK: u16 = 0x7777;
const COEFFICIENT_MASK: u16 = 0x0FFF;
const CR_COMBINE: u16 = CR_BG_COMBINE | CR_SPRITE_COMBINE;

/// The mixer registers, live or as latched for the current line.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Huc6261Regs {
    #[id(1)]
    pub cr: u16,
    /// `CPO1`..`CPO4`.
    #[id(2)]
    pub cpo: [u16; 4],
    /// `PRI1`, `PRI2`.
    #[id(3)]
    pub pri: [u16; 2],
    /// `CKY`, `CKU`, `CKV`.
    #[id(4)]
    pub key: [u16; 3],
    #[id(5)]
    pub ccr: u16,
    #[id(6)]
    pub ble: u16,
    #[id(7)]
    pub spbl: u16,
    /// `1A`, `1B`, `2A`, `2B`, `3A`, `3B`.
    #[id(8)]
    pub coefficient: [u16; 6],
}

impl Huc6261Regs {
    /// The registers after reset.
    pub const RESET: Self = Self {
        cr: 0,
        cpo: [0; 4],
        pri: [0; 2],
        key: [0; 3],
        ccr: 0,
        ble: 0,
        spbl: SPBL_RESET,
        coefficient: [0; 6],
    };

    fn canonical(&self) -> bool {
        self.cpo[3] & !CPO4_MASK == 0
            && self.pri[0] & !PRI1_MASK == 0
            && self.pri[1] & !PRI2_MASK == 0
            && self.coefficient.iter().all(|&c| c <= COEFFICIENT_MASK)
    }
}

/// Scalar state of the chip.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Huc6261State {
    #[id(1)]
    #[range(0..32)]
    ar: u8,
    #[id(2)]
    #[range(0..512)]
    cpa: u16,
    #[id(3)]
    palette_latch: u16,
    #[id(4)]
    regs: Huc6261Regs,
    #[id(5)]
    latched: Huc6261Regs,
    #[id(6)]
    #[range(0..1365)]
    line_clock: u16,
    #[id(7)]
    #[range(0..263)]
    raster: u16,
    #[id(8)]
    odd_field: bool,
    #[id(9)]
    interlace: bool,
    /// Master clocks to the next VDC dot.
    #[id(10)]
    #[range(1..5)]
    dot_countdown: u8,
    /// VDC dots received in the current line.
    #[id(11)]
    #[range(0..343)]
    vdc_dots: u16,
}

impl Huc6261State {
    pub(super) fn board_phase(&self) -> (u16, u16, u32, u32, u8) {
        let fast = self.latched.cr & CR_DOT_CLOCK_7MHZ != 0;
        let next_line = next_line_edge(u32::from(self.line_clock), fast);
        let next = (next_line - u32::from(self.line_clock)).min(u32::from(self.dot_countdown));
        let lines = if self.odd_field {
            SHORT_FIELD_LINES
        } else {
            LONG_FIELD_LINES
        };
        (
            self.line_clock,
            self.raster,
            lines,
            next,
            self.dot_countdown,
        )
    }

    /// The state at reset.
    pub const RESET: Self = Self {
        ar: 0,
        cpa: 0,
        palette_latch: 0,
        regs: Huc6261Regs::RESET,
        latched: Huc6261Regs::RESET,
        line_clock: RESET_LINE_CLOCK,
        raster: 0,
        odd_field: false,
        interlace: false,
        dot_countdown: 4,
        vdc_dots: 0,
    };
}

impl Default for Huc6261State {
    fn default() -> Self {
        Self::RESET
    }
}

/// An event of the line, at a fixed clock of it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LineEvent {
    /// Clock 0: the registers are latched. Call [`Huc6261::load_layers`].
    Start,
    /// Clock 1024: the VDC line is composed. Call [`Huc6261::emit_line`]; `HSYNC`
    /// is now asserted.
    HBlank,
    /// Clock 1072: the raster counter changed to this value. 0 ends the field and
    /// asserts `VSYNC`; 3 releases it.
    Raster(u16),
    /// Clock 1227 or 1237: `HSYNC` to the VDCs is released.
    HsyncEnd,
}

/// What one [`Huc6261::step`] reached.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Edges {
    /// Master clocks advanced.
    pub clocks: u32,
    /// A VDC dot clock edge. Deliver it before acting on `line`.
    pub dot: bool,
    pub line: Option<LineEvent>,
}

fn next_line_edge(position: u32, fast: bool) -> u32 {
    let release = if fast { HSYNC_END_7MHZ } else { HSYNC_END_5MHZ };
    [ACTIVE_CLOCKS, RASTER_STEP_CLOCK, release]
        .into_iter()
        .find(|&edge| edge > position)
        .unwrap_or(LINE_CLOCKS)
}

const fn data_port(addr: u32) -> bool {
    addr & 4 != 0
}

/// The `HuC6261`.
pub struct Huc6261 {
    s: Huc6261State,
    palette: MemBlock,
    line: MemBlock,
}

impl Default for Huc6261 {
    fn default() -> Self {
        Self::new()
    }
}

impl Huc6261 {
    /// A chip at reset. Allocates its two state blocks.
    #[must_use]
    pub fn new() -> Self {
        let id = |key| MemId {
            path: HUC6261_PATH,
            key,
        };
        Self {
            s: Huc6261State::RESET,
            palette: MemBlock::new(id(1), MemClass::Volatile, PALETTE_BYTES),
            line: MemBlock::new(id(2), MemClass::Volatile, LINE_BYTES),
        }
    }

    /// Return every register, the palette and the phases to reset.
    pub fn reset(&mut self) {
        self.s = Huc6261State::RESET;
        let ok = self.palette.fill(0, PALETTE_BYTES, 0) && self.line.fill(0, LINE_BYTES, 0);
        debug_assert!(ok);
    }

    // ---- CPU ports ----

    /// Halfword read of the port at I/O address `addr`; only bit 2 is decoded.
    /// Reading `CPR` advances the palette address.
    pub fn read(&mut self, addr: u32) -> u16 {
        let value = self.peek(addr);
        if data_port(addr) && self.s.ar == REG_CPR {
            self.s.cpa = (self.s.cpa + 1) & PALETTE_MASK;
            self.s.palette_latch = self.peek_palette(self.s.cpa);
        }
        value
    }

    /// What [`Huc6261::read`] would return, with no side effect.
    #[must_use]
    pub fn peek(&self, addr: u32) -> u16 {
        if data_port(addr) {
            self.peek_register(self.s.ar)
        } else {
            self.status()
        }
    }

    /// The value register `index` reads, with no side effect.
    #[must_use]
    pub fn peek_register(&self, index: u8) -> u16 {
        let r = &self.s.regs;
        match index {
            REG_CR => r.cr,
            REG_CPA => self.s.cpa,
            REG_CPR => self.s.palette_latch,
            REG_CPO1..=REG_CPO4 => r.cpo[usize::from(index - REG_CPO1)],
            REG_PRI1 | REG_PRI2 => r.pri[usize::from(index - REG_PRI1)],
            REG_CKY..=REG_CKV => r.key[usize::from(index - REG_CKY)],
            REG_CCR => r.ccr,
            REG_BLE => r.ble,
            REG_SPBL => r.spbl,
            REG_1A..=REG_3B => r.coefficient[usize::from(index - REG_1A)],
            _ => 0,
        }
    }

    /// The status register: `AR`, raster counter, `O/E` and the display bit.
    #[must_use]
    pub fn status(&self) -> u16 {
        u16::from(self.s.ar)
            | (self.s.raster << 5)
            | (u16::from(self.s.odd_field) << 14)
            | (u16::from(self.display_active()) << 15)
    }

    /// Halfword write of the port at I/O address `addr`; only bit 2 is decoded. A
    /// byte write passes the zero-extended byte.
    pub fn write(&mut self, addr: u32, value: u16) {
        if !data_port(addr) {
            self.s.ar = value.to_le_bytes()[0] & 0x1F;
            return;
        }
        let ar = self.s.ar;
        let r = &mut self.s.regs;
        match ar {
            REG_CR => r.cr = value,
            REG_CPA => {
                self.s.cpa = value & PALETTE_MASK;
                self.s.palette_latch = self.peek_palette(self.s.cpa);
            }
            REG_CPW => {
                let ok = self.palette.set16w(usize::from(self.s.cpa), value);
                debug_assert!(ok);
                self.s.palette_latch = value;
                self.s.cpa = (self.s.cpa + 1) & PALETTE_MASK;
            }
            REG_CPO1..=REG_CPO3 => r.cpo[usize::from(ar - REG_CPO1)] = value,
            REG_CPO4 => r.cpo[3] = value & CPO4_MASK,
            REG_PRI1 => r.pri[0] = value & PRI1_MASK,
            REG_PRI2 => r.pri[1] = value & PRI2_MASK,
            REG_CKY..=REG_CKV => r.key[usize::from(ar - REG_CKY)] = value,
            REG_CCR => r.ccr = value,
            REG_BLE => r.ble = value,
            REG_SPBL => r.spbl = value,
            REG_1A..=REG_3B => r.coefficient[usize::from(ar - REG_1A)] = value & COEFFICIENT_MASK,
            _ => {}
        }
    }

    /// Palette entry `index` (modulo 512), with no side effect.
    #[must_use]
    pub fn peek_palette(&self, index: u16) -> u16 {
        let at = usize::from(index & PALETTE_MASK) * 2;
        let bytes = self.palette.bytes();
        u16::from_be_bytes([bytes[at], bytes[at + 1]])
    }

    // ---- Timing ----

    /// Master clocks of the current line that have passed, 0..1365.
    #[must_use]
    pub fn line_clock(&self) -> u32 {
        u32::from(self.s.line_clock)
    }

    /// The raster counter.
    #[must_use]
    pub fn raster(&self) -> u16 {
        self.s.raster
    }

    /// Whether this line uses the 7 MHz dot clock.
    #[must_use]
    pub fn seven_mhz(&self) -> bool {
        self.s.latched.cr & CR_DOT_CLOCK_7MHZ != 0
    }

    /// Master clocks per VDC dot on this line.
    #[must_use]
    pub fn dot_divider(&self) -> u32 {
        if self.seven_mhz() {
            DOT_DIVIDER_7MHZ
        } else {
            DOT_DIVIDER_5MHZ
        }
    }

    pub(super) fn hsync_end(&self) -> u32 {
        if self.seven_mhz() {
            HSYNC_END_7MHZ
        } else {
            HSYNC_END_5MHZ
        }
    }

    /// Level of `HSYNC` to the VDCs.
    #[must_use]
    pub fn hsync(&self) -> bool {
        (ACTIVE_CLOCKS..self.hsync_end()).contains(&self.line_clock())
    }

    /// Level of `VSYNC` to the VDCs.
    #[must_use]
    pub fn vsync(&self) -> bool {
        u32::from(self.s.raster) < VSYNC_END_RASTER
    }

    /// Lines of the current field, fixed when it started.
    #[must_use]
    pub fn field_lines(&self) -> u32 {
        if self.s.odd_field {
            SHORT_FIELD_LINES
        } else {
            LONG_FIELD_LINES
        }
    }

    /// The `O/E` status bit.
    #[must_use]
    pub fn odd_field(&self) -> bool {
        self.s.odd_field
    }

    /// Whether the current field is one of an interlaced pair.
    #[must_use]
    pub fn interlaced(&self) -> bool {
        self.s.interlace
    }

    /// The status display bit.
    #[must_use]
    pub fn display_active(&self) -> bool {
        self.visible_raster() && self.line_clock() < ACTIVE_CLOCKS
    }

    /// Whether the current raster is part of the picture.
    #[must_use]
    pub fn visible_raster(&self) -> bool {
        (FIRST_VISIBLE_RASTER..FIRST_VISIBLE_RASTER + VISIBLE_LINES)
            .contains(&u32::from(self.s.raster))
    }

    /// The field's parity: `Odd` holds the lower rows of the woven picture.
    #[must_use]
    pub fn parity(&self) -> Parity {
        match (self.s.interlace, self.s.odd_field) {
            (false, _) => Parity::Progressive,
            (true, false) => Parity::Even,
            (true, true) => Parity::Odd,
        }
    }

    /// Picture row of the current raster: 0..240, or 0..480 when interlaced.
    #[must_use]
    pub fn picture_row(&self) -> Option<u16> {
        if !self.visible_raster() {
            return None;
        }
        let line = u16::try_from(u32::from(self.s.raster) - FIRST_VISIBLE_RASTER).ok()?;
        Some(if self.s.interlace {
            line * 2 + u16::from(self.s.odd_field)
        } else {
            line
        })
    }

    fn next_line_edge(&self) -> u32 {
        next_line_edge(self.line_clock(), self.seven_mhz())
    }

    /// Master clocks to the next dot or line event, at least 1.
    #[must_use]
    pub fn clocks_to_next_edge(&self) -> u32 {
        (self.next_line_edge() - self.line_clock()).min(u32::from(self.s.dot_countdown))
    }

    /// Advance to the next dot or line event.
    pub fn step(&mut self) -> Edges {
        let edge = self.next_line_edge();
        let clocks = self.clocks_to_next_edge();
        let position = self.line_clock() + clocks;
        // `clocks` is at most the countdown and the position at most a line.
        self.s.dot_countdown -= clocks.to_le_bytes()[0];
        let [low, high, ..] = position.to_le_bytes();
        self.s.line_clock = u16::from_le_bytes([low, high]);
        let dot = self.s.dot_countdown == 0;
        if dot {
            self.s.dot_countdown = self.dot_divider().to_le_bytes()[0];
        }
        let line = (position == edge).then(|| self.line_event(edge));
        Edges { clocks, dot, line }
    }

    /// Master clocks to the next line event, at least 1.
    #[must_use]
    pub fn clocks_to_line_event(&self) -> u32 {
        self.next_line_edge() - self.line_clock()
    }

    /// Take `lower.len()` dots before the next line event, as one
    /// [`Huc6261::step`] and [`Huc6261::vdc_dot`] each would. Returns the
    /// master clocks up to the last of them.
    pub fn run_dots(&mut self, lower: &[VdcPixel], upper: &[VdcPixel]) -> u32 {
        // A line holds at most 455 dots.
        #[allow(clippy::cast_possible_truncation)]
        let dots = lower.len() as u32;
        if dots == 0 {
            return 0;
        }
        let divider = self.dot_divider();
        let clocks = u32::from(self.s.dot_countdown) + (dots - 1) * divider;
        debug_assert!(clocks < self.clocks_to_line_event());
        let [low, high, ..] = (self.line_clock() + clocks).to_le_bytes();
        self.s.line_clock = u16::from_le_bytes([low, high]);
        self.s.dot_countdown = divider.to_le_bytes()[0];
        if self.line_clock() < ACTIVE_CLOCKS {
            let start = usize::from(self.s.vdc_dots);
            let pairs = lower.iter().zip(upper);
            let count = pairs.len().min(MAX_VDC_DOTS - start);
            let ok = self
                .line
                .update(VDC_OFFSET + start * 4, count * 4, |bytes| {
                    for (word, (&lower, &upper)) in
                        bytes.as_chunks_mut::<4>().0.iter_mut().zip(pairs)
                    {
                        *word = Self::vdc_dot_bytes(lower, upper);
                    }
                });
            debug_assert!(ok);
            let [low, high, ..] = (start + count).to_le_bytes();
            self.s.vdc_dots = u16::from_le_bytes([low, high]);
        }
        clocks
    }

    fn line_event(&mut self, edge: u32) -> LineEvent {
        match edge {
            LINE_CLOCKS => {
                self.s.line_clock = 0;
                self.s.latched = self.s.regs;
                self.s.vdc_dots = 0;
                let ok = self.line.fill(0, LINE_BYTES, 0);
                debug_assert!(ok);
                LineEvent::Start
            }
            ACTIVE_CLOCKS => {
                self.s.latched.cr =
                    (self.s.latched.cr & !CR_COMBINE) | (self.s.regs.cr & CR_COMBINE);
                self.s.latched.cpo[0] = self.s.regs.cpo[0];
                LineEvent::HBlank
            }
            RASTER_STEP_CLOCK => {
                if u32::from(self.s.raster) + 1 < self.field_lines() {
                    self.s.raster += 1;
                } else {
                    self.start_field();
                }
                LineEvent::Raster(self.s.raster)
            }
            _ => LineEvent::HsyncEnd,
        }
    }

    fn start_field(&mut self) {
        self.s.raster = 0;
        let dcc = self.s.regs.cr & 3;
        let interlace = dcc & 2 != 0;
        self.s.odd_field = if interlace {
            !(self.s.interlace && self.s.odd_field)
        } else {
            dcc & 1 != 0
        };
        self.s.interlace = interlace;
    }

    // ---- Line inputs ----

    fn line_word(&self, at: usize) -> u32 {
        let b = &self.line.bytes()[at..at + 4];
        u32::from_be_bytes([b[0], b[1], b[2], b[3]])
    }

    /// Take the KING and RAINBOW pixels of the line that just started, looking up
    /// the palette and applying the chroma key now.
    pub fn load_layers(
        &mut self,
        king: &[KingPixel; KING_LINE_PIXELS],
        rainbow: &[RainbowPixel; RAINBOW_LINE_PIXELS],
    ) {
        const _: () = assert!(RAINBOW_OFFSET == KING_OFFSET + KING_LINE_PIXELS * 4);
        let mut words = [[0; 4]; KING_LINE_PIXELS + RAINBOW_LINE_PIXELS];
        let (left, right) = words.split_at_mut(KING_LINE_PIXELS);
        for (word, &pixel) in left.iter_mut().zip(king) {
            *word = self.resolve_king(pixel).to_be_bytes();
        }
        for (word, &pixel) in right.iter_mut().zip(rainbow) {
            *word = self.resolve_rainbow(pixel).to_be_bytes();
        }
        let ok = self.line.write(KING_OFFSET, words.as_flattened());
        debug_assert!(ok);
    }

    fn lookup(&self, colour: u8, offset: u8) -> Yuv {
        Yuv::from_palette(self.peek_palette(u16::from(colour) + 2 * u16::from(offset)))
    }

    fn resolve_king(&self, pixel: KingPixel) -> u32 {
        match pixel {
            KingPixel::Transparent => 0,
            KingPixel::Indexed { bg, index } => {
                let offset = Plane::from_bg(bg).palette_offset(&self.s.latched);
                inputs::pack(self.lookup(index, offset), bg)
            }
            KingPixel::Direct { bg, color } => inputs::pack(color, bg),
        }
    }

    fn resolve_rainbow(&self, pixel: RainbowPixel) -> u32 {
        match pixel {
            RainbowPixel::Transparent | RainbowPixel::Indexed(0) => 0,
            RainbowPixel::Indexed(index) => {
                let offset = Plane::Rainbow.palette_offset(&self.s.latched);
                inputs::pack(self.lookup(index, offset), KingBg::Bg0)
            }
            RainbowPixel::Direct(color) => {
                if !self.seven_mhz() && color.keyed(self.s.latched.key) {
                    0
                } else {
                    inputs::pack(color, KingBg::Bg0)
                }
            }
        }
    }

    /// One VDC dot: `lower` from the chip VDC-A's input, `upper` from VDC-B's.
    /// Dots at clock 1024 of a line and after it are not shown and are dropped.
    pub fn vdc_dot(&mut self, lower: VdcPixel, upper: VdcPixel) {
        let n = usize::from(self.s.vdc_dots);
        if self.line_clock() >= ACTIVE_CLOCKS || n >= MAX_VDC_DOTS {
            return;
        }
        let ok = self
            .line
            .write(VDC_OFFSET + n * 4, &Self::vdc_dot_bytes(lower, upper));
        debug_assert!(ok);
        self.s.vdc_dots += 1;
    }

    fn vdc_dot_bytes(lower: VdcPixel, upper: VdcPixel) -> [u8; 4] {
        let [a, b] = lower.bits().to_be_bytes();
        let [c, d] = upper.bits().to_be_bytes();
        [a, b, c, d]
    }

    /// The pair of VDC pixels of dot `dot` of the current line, if received.
    #[must_use]
    pub fn peek_vdc_dot(&self, dot: usize) -> Option<(VdcPixel, VdcPixel)> {
        if dot >= usize::from(self.s.vdc_dots) {
            return None;
        }
        let [a, b, c, d] = self.line_word(VDC_OFFSET + dot * 4).to_be_bytes();
        Some((
            VdcPixel::from_bits(u16::from_be_bytes([a, b])),
            VdcPixel::from_bits(u16::from_be_bytes([c, d])),
        ))
    }

    // ---- State ----

    /// Visit the palette and line blocks in (path, key) order.
    pub fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(&self.palette);
        f(&self.line);
    }

    /// Mutable form of [`Huc6261::blocks`].
    pub fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(&mut self.palette);
        f(&mut self.line);
    }
}

impl Stateful for Huc6261 {
    type Scalars = Huc6261State;
    type Config = ();
    const CHUNK: [u8; 4] = HUC6261_CHUNK;
    const VERSION: u16 = HUC6261_STATE_VERSION;

    fn config(&self) -> &() {
        &()
    }

    fn save_scalars(&self, out: &mut Huc6261State) {
        *out = self.s;
    }

    fn load_scalars(&mut self, src: &Huc6261State) {
        self.s = *src;
    }

    fn validate(s: &Huc6261State, (): &()) -> Result<(), StateError> {
        let lines = if s.odd_field {
            SHORT_FIELD_LINES
        } else {
            LONG_FIELD_LINES
        };
        if s.ar < 32
            && s.cpa <= PALETTE_MASK
            && s.regs.canonical()
            && s.latched.canonical()
            && u32::from(s.line_clock) < LINE_CLOCKS
            && u32::from(s.raster) < lines
            && (1..=4).contains(&s.dot_countdown)
            && usize::from(s.vdc_dots) <= MAX_VDC_DOTS
        {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, f: F) {
        Huc6261::blocks(self, f);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, f: F) {
        Huc6261::blocks_mut(self, f);
    }
}
