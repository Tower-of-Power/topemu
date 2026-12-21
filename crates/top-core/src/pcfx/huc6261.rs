// SPDX-License-Identifier: MPL-2.0
//! Hudson `HuC6261`: video timing master, palette and layer mixer of the PC-FX.
//!
//! This header is the hardware specification (M-PCFX, issue #660). The implementation
//! lands with the PC-FX video tickets; only the constants are here.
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
//! At 5 MHz the line is the first 256 dots after clock 0; at 7 MHz it is 341 and a part,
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
//!     is not part of this module.
//!
//! # State
//!
//! Savestates hold `AR`, all registers, the palette, `CPA` and the read latch, the line
//! position, raster counter, field length, interlace flag and `O/E`, the dot clock
//! remainder and the values latched for the current line.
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

use top_bus::av::{FrameSink, Parity, Span, pcfx::PcfxSample};
use top_state::{Pod, pod_enum};
use top_time::PcfxTimebase;
use top_v810::Width;

const CLOCK: u64 = PcfxTimebase::CLOCK;
const LINE: u64 = PcfxTimebase::LINE;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Edge {
    Latch = 0,
    Mix = 1,
    Raster = 2,
    Release = 3,
}

pod_enum!(Edge: u8 { Latch = 0, Mix = 1, Raster = 2, Release = 3 });

/// CORE1 timing and CPU-visible timing controls. Palette and plane composition
/// are installed by #682. Its lower VDC input is supplied at the line boundary.
#[derive(Clone, Copy, Pod)]
pub(super) struct Timing {
    #[id(1)]
    reset: u64,
    #[id(2)]
    next: u64,
    #[id(3)]
    edge: Edge,
    #[id(4)]
    ar: u8,
    #[id(5)]
    control: u16,
    #[id(6)]
    fast: bool,
    #[id(7)]
    pub raster: u16,
    #[id(8)]
    odd: bool,
    #[id(9)]
    interlace: bool,
    #[id(10)]
    pub index: u64,
    #[id(11)]
    pub wrap: u64,
    #[id(12)]
    pub opened: u64,
}

impl Timing {
    pub const fn new(at: u64, index: u64) -> Self {
        Self {
            reset: at,
            next: at + CLOCK,
            edge: Edge::Raster,
            ar: 0,
            control: 0,
            fast: false,
            raster: 0,
            odd: false,
            interlace: false,
            index,
            wrap: at + ((LONG_FIELD_LINES - 1) as u64 * LINE) + CLOCK,
            opened: at,
        }
    }

    pub const fn next_edge(self) -> u64 {
        self.next
    }

    pub const fn edge(self) -> Edge {
        self.edge
    }

    pub const fn sync(self) -> (bool, bool) {
        let horizontal = matches!(self.edge, Edge::Raster | Edge::Release);
        let vertical = self.opened != self.reset && self.raster < VSYNC_END_RASTER as u16;
        (horizontal, vertical)
    }

    pub const fn reset_edge(self) -> u64 {
        self.reset
    }

    pub fn next_field_ticks(self) -> u64 {
        let short = match self.parity_after_wrap() {
            Parity::Progressive => self.control & 1 != 0,
            Parity::Odd => true,
            Parity::Even => false,
        };
        u64::from(if short {
            SHORT_FIELD_LINES
        } else {
            LONG_FIELD_LINES
        }) * LINE
    }

    pub const fn parity(self) -> Parity {
        if self.interlace {
            if self.odd { Parity::Odd } else { Parity::Even }
        } else {
            Parity::Progressive
        }
    }

    pub const fn parity_after_wrap(self) -> Parity {
        if self.control & 2 == 0 {
            Parity::Progressive
        } else if !self.interlace || !self.odd {
            Parity::Odd
        } else {
            Parity::Even
        }
    }

    const fn release_clock(self) -> u64 {
        if self.fast {
            HSYNC_END_7MHZ as u64
        } else {
            HSYNC_END_5MHZ as u64
        }
    }

    fn position(self, at: u64) -> u64 {
        ((at - self.reset) / CLOCK + u64::from(RASTER_STEP_CLOCK - 1)) % u64::from(LINE_CLOCKS)
    }

    pub fn peek(self, port: u32, width: Width, _at: u64) -> u16 {
        let data = if port & 4 == 0 {
            u16::from(self.ar)
                | (self.raster << 5)
                | (u16::from(self.odd) << 14)
                | (u16::from(
                    matches!(self.edge, Edge::Mix)
                        && (22..262).contains(&self.raster),
                ) << 15)
        } else {
            match self.ar {
                0 => self.control,
                0x0f => SPBL_RESET,
                _ => 0,
            }
        };
        if width == Width::Byte {
            data & 0xff
        } else {
            data
        }
    }

    pub const fn write(&mut self, port: u32, data: u16) {
        if port & 4 == 0 {
            self.ar = data.to_le_bytes()[0] & 31;
        } else if self.ar == 0 {
            self.control = data;
        }
    }

    fn mix(self, at: u64, sink: &mut impl FrameSink) {
        if !(22..262).contains(&self.raster) || !sink.wants_pixels() {
            return;
        }
        let (period, count) = if self.fast {
            (CLOCK, 1024)
        } else {
            (4 * CLOCK, 256)
        };
        let blank = [PcfxSample::Blank.encode(); 1024];
        sink.span(
            Span {
                raster: self.raster,
                start: at - u64::from(ACTIVE_CLOCKS) * CLOCK,
                period,
            },
            &blank[..count],
        );
    }

    /// Calls the stage at the next exact line edge, leaving the VDC dot,
    /// Rainbow and KING line sources on the board side of the timing generator.
    pub fn service(&mut self, at: u64, _lower_vdc: Option<&[u16]>, sink: &mut impl FrameSink) {
        let (edge, clocks) = match self.edge {
            Edge::Latch => {
                self.fast = self.control & CR_DOT_CLOCK_7MHZ != 0;
                (Edge::Mix, u64::from(ACTIVE_CLOCKS))
            }
            Edge::Mix => {
                self.mix(at, sink);
                (Edge::Raster, u64::from(RASTER_STEP_CLOCK - ACTIVE_CLOCKS))
            }
            Edge::Raster => {
                if at == self.wrap {
                    let period = self.next_field_ticks();
                    let next_parity = self.parity_after_wrap();
                    self.odd = match next_parity {
                        Parity::Progressive => self.control & 1 != 0,
                        Parity::Odd => true,
                        Parity::Even => false,
                    };
                    self.interlace = next_parity != Parity::Progressive;
                    self.raster = 0;
                    self.index += 1;
                    self.opened = at;
                    self.wrap = at + period;
                } else {
                    self.raster += 1;
                }
                (
                    Edge::Release,
                    self.release_clock() - u64::from(RASTER_STEP_CLOCK),
                )
            }
            Edge::Release => (Edge::Latch, u64::from(LINE_CLOCKS) - self.release_clock()),
        };
        self.edge = edge;
        self.next = at + clocks * CLOCK;
    }

    pub fn valid(self, cut: u64) -> bool {
        let expected_position = match self.edge {
            Edge::Latch => 0,
            Edge::Mix => u64::from(ACTIVE_CLOCKS),
            Edge::Raster => u64::from(RASTER_STEP_CLOCK),
            Edge::Release => self.release_clock(),
        };
        if self.reset > self.opened
            || self.opened > cut
            || self.ar >= 32
            || self.index > cut / (u64::from(SHORT_FIELD_LINES) * LINE) + 1
            || !self.reset.is_multiple_of(CLOCK)
            || !self.opened.is_multiple_of(CLOCK)
            || !super::valid_clock_deadline(self.next, cut, LINE)
            || !super::valid_clock_deadline(self.wrap, cut, u64::from(LONG_FIELD_LINES) * LINE)
            || self.position(self.next) != expected_position
        {
            return false;
        }
        if self.opened == self.reset {
            let increments = (cut - self.reset).saturating_add(LINE - CLOCK - 1) / LINE;
            self.wrap == self.reset + u64::from(LONG_FIELD_LINES - 1) * LINE + CLOCK
                && !self.odd
                && !self.interlace
                && u64::from(self.raster) == increments
        } else {
            let lines = if self.odd {
                SHORT_FIELD_LINES
            } else {
                LONG_FIELD_LINES
            };
            let increments = (cut - self.opened).saturating_sub(1) / LINE;
            self.wrap == self.opened + u64::from(lines) * LINE
                && u64::from(self.raster) == increments
        }
    }
}
