// SPDX-License-Identifier: MPL-2.0
//! Motorola MC6847 / MC6847Y Video Display Generator (VDG).
//!
//! # Used in
//!
//! - Gakken Compact Vision TV Boy (MC6847P, non-interlaced NTSC; VDG type
//!   official \[1] p. 1, board fit single-source \[2]).
//! - Reuse candidates sharing the base VDG silicon: TRS-80 Color Computer 1/2,
//!   Dragon 32/64, Acorn Atom, `VTech` Laser 200, TRS-80 MC-10 and Matra Alice
//!   (single-source \[5]). Console-specific address masking, latch wiring,
//!   SAM arbitration and PAL timing stay outside this crate.
//!
//! # Overview
//!
//! The MC6847 is a pin-configured non-interlaced NTSC video display generator
//! clocked at the 3.579545 MHz colour subcarrier frequency (`CLK`, nominal
//! 315/88 MHz) \[1]. Each colour clock produces two output dots (half colour
//! periods, 7.15909 MHz effective dot rate). The chip fetches display bytes
//! over a 13-bit three-state address bus (`DA0..DA12`, 8 KiB address space)
//! and an 8-bit data input bus (`DD0..DD7`), serialises them into native
//! luminance and colour-difference states (represented here as [`Colour`]
//! codes with blanking kept distinct from active black), and drives three
//! active-low timing outputs: Horizontal Sync (`~HS`), Field Sync (`~FS`) and
//! Row Preset (`~RP`) \[1].
//!
//! # Register / port map
//!
//! The MC6847 has **no CPU-accessible register file**; its operating mode is
//! controlled directly by external pins \[1] p. 1, Table 1.
//!
//! ```text
//! Pin(s)      Dir  Function
//! DA0..DA12   Out  13-bit display address bus (three-stated when ~MS is low)
//! DD0..DD7    In   8-bit display data bus
//! A/G (35)    In   0 = Alphanumeric / Semigraphics, 1 = Graphics
//! A/S (34)    In   0 = Alphanumeric, 1 = Semigraphics (when A/G = 0)
//! INT/EXT(31) In   0 = Internal ROM / SG4, 1 = External char gen / SG6 (A/G = 0)
//! GM2 (27)    In   Graphics mode bit 2 (when A/G = 1)
//! GM1 (29)    In   Graphics mode bit 1 (when A/G = 1)
//! GM0 (30)    In   Graphics mode bit 0 (when A/G = 1)
//! CSS (39)    In   Colour Set Select: 0 = Green set, 1 = Buff / Orange set
//! INV (32)    In   Invert foreground/background in alphanumeric modes
//! ~MS         In   Active-low Memory Select; releases (tri-states) DA0..DA12
//! ~HS         Out  Active-low Horizontal Sync
//! ~FS         Out  Active-low Field Sync (32 scanlines)
//! ~RP         Out  Active-low Row Preset (pulses in H-blank between text/SG rows)
//! ```
//!
//! Mode truth table (official \[1] Table 1, pp. 18–22):
//!
//! ```text
//! A/G A/S INT GM2 GM1 GM0  Mode  Format           Dots/px  Bytes/row  Rows  Bytes  Border
//!  0   0   0   x   x   x   AI    32x16 chars 5x7   8x12       32       16     512  Black
//!  0   0   1   x   x   x   AE    32x16 chars 8x12  8x12       32       16     512  Black
//!  0   1   0   x   x   x   SG4   64x32 blocks      4x6        32       16     512  Black
//!  0   1   1   x   x   x   SG6   64x48 blocks      4x4        32       16     512  Black
//!  1   x   x   0   0   0   CG1   64x64   4-col     4x3        16       64    1024  Green/Buff
//!  1   x   x   0   0   1   RG1   128x64  2-col     2x3        16       64    1024  Green/Buff
//!  1   x   x   0   1   0   CG2   128x64  4-col     2x3        32       64    2048  Green/Buff
//!  1   x   x   0   1   1   RG2   128x96  2-col     2x2        16       96    1536  Green/Buff
//!  1   x   x   1   0   0   CG3   128x96  4-col     2x2        32       96    3072  Green/Buff
//!  1   x   x   1   0   1   RG3   128x192 2-col     2x1        16      192    3072  Green/Buff
//!  1   x   x   1   1   0   CG6   128x192 4-col     2x1        32      192    6144  Green/Buff
//!  1   x   x   1   1   1   RG6   256x192 2-col     1x1        32      192    6144  Green/Buff
//! ```
//!
//! On the TV Boy board (single-source \[2]\[3]\[4]), a CPU write at `$2000`
//! latches D0→GM1, D1→GM0, D2→INT/EXT, D3→A/S, D4→A/G, D5→CSS with GM2 held
//! low and INV wired to bit 6 of each fetched display byte. That board wiring
//! lives in the family crate, not here.
//!
//! # Behaviour and quirks
//!
//! 1. **NTSC horizontal raster (228 vs 227.5 clocks).** Motorola's data sheet
//!    lists 227.5 nominal colour periods per line (128 active, 42 horizontal
//!    blanking, `~HS` width 16.5 clocks) (official \[1] Figs. 8, 10, 13–14).
//!    Computer and TV Boy timing evidence uses 228 integer colour clocks (456
//!    dots) per line: 18 back porch, 29 left border (58 dots), 128 active
//!    (256 dots), 29 right border (58 dots), 8 front porch and 16 `~HS` low
//!    (final 16 of 228 clocks measured from `~HS` rise), giving 42 clocks
//!    (84 dots) of horizontal blanking and a 372-dot visible line
//!    (single-source \[2]\[3], TV Boy Q6).
//! 2. **NTSC vertical raster (262 lines, 243 visible).** Counting from the
//!    first top border line: 25 top border, 192 active picture, 26 bottom
//!    border, 6 vertical retrace and 13 vertical blanking lines = 262 lines
//!    per non-interlaced field (official \[1] Fig. 13; visible 243-line sum
//!    single-source \[3] where Figure 13 also prints 242). This places the
//!    256 × 192 active area at `(58, 25)` inside the 372 × 243 visible
//!    aperture (single-source \[2]\[3]).
//! 3. **Field Sync (`~FS`) and Row Preset (`~RP`).** `~FS` asserts low at the
//!    end of the 192nd active line (entering bottom border line 217) and stays
//!    low for 32 lines (26 bottom border + 6 retrace, lines 217..249),
//!    providing a fetch-free window for CPU RAM access (official \[1] pp. 8,
//!    13, 22, Fig. 13; exact sub-line edge alignment is part of TV Boy Q6).
//!    `~RP` pulses low during horizontal sync after the last scanline of each
//!    12-line character/semigraphics row to reset an external 4-bit row
//!    counter, and stays high in graphics modes (official \[1] pp. 5, 20).
//! 4. **Fetch lead and row reloading.** Each display byte spans 4 colour
//!    clocks (8 dots) in 32-byte/row modes (`AI`, `AE`, `SG4`, `SG6`, `CG2`,
//!    `CG3`, `CG6`, `RG6`) or 8 colour clocks (16 dots) in 16-byte/row modes
//!    (`CG1`, `RG1`, `RG2`, `RG3`). The first byte of each active line is
//!    fetched one such interval ahead of the active window, and each
//!    subsequent byte is fetched one interval ahead of its display slot
//!    (official \[1] Figs. 6, 21–22). For repeated scanlines within a row,
//!    the 13-bit address counter reloads to the row start so mid-row RAM
//!    writes appear on subsequent scanlines (official \[1] pp. 20–22, \[3]).
//!    The 13-bit mask (`0x1FFF`) on counter increments is defensive: under
//!    normal 262-line fields the counter resets on `~FS` fall and peaks at
//!    6,144 (`0x1800`).
//! 5. **Pin-change latency and end-of-line row accounting.** Border dots sample
//!    the live mode pins on every dot. Active display elements latch the mode
//!    pins together with each fetched byte one element interval (8 or 16 dots)
//!    ahead of display, so a pin change affects the border immediately and
//!    first affects the next active element fetched after the change. At the
//!    end of an active scanline (dot 349), `lines_per_row` and `~RP` gating
//!    read the live pins (working choice for mid-line changes; exact silicon
//!    sub-dot pin latching is unmeasured and tracked with TV Boy Q4/Q6).
//! 6. **Internal and external character generators.** In internal alphanumeric
//!    mode, 64 glyphs (`DD5..DD0`) of 5 × 7 dots sit inside each 8 × 12 cell,
//!    shifted 2 dot columns right (columns 2..=6 active, columns 0, 1 and 7
//!    blank) and 3 scanlines down (rows 3..=9 active, rows 0..=2 and 10..=11
//!    blank) (official \[1] Fig. 19, p. 20). No copyrighted Motorola font ROM
//!    is bundled in this crate; callers provide glyphs through [`CharacterRom`]
//!    (e.g. [`CharacterRows`] or [`BlankCharacterRom`]). In external
//!    alphanumeric mode (`INT/EXT = 1`), `DD7..DD0` directly supply the 8 dots
//!    of the current scanline (`DD7` leftmost) (official \[1] p. 20, Fig. 20),
//!    with the current cell row `0..12` exposed in [`FetchRequest::row_in_cell`].
//! 7. **Semigraphics block order.** `SG4` splits the 8 × 12 cell into 2 × 2
//!    blocks of 4 × 6 dots: `DD3` top-left, `DD2` top-right, `DD1`
//!    bottom-left, `DD0` bottom-right; bits `DD6..DD4` choose one of all 8
//!    colours for lit blocks and unlit blocks are black (official \[1] p. 20).
//!    `SG6` splits the cell into 2 × 3 blocks of 4 × 4 dots: `DD5`/`DD4` top
//!    left/right, `DD3`/`DD2` middle left/right, `DD1`/`DD0` bottom
//!    left/right; `CSS` together with bits `DD7..DD6` chooses one of 4
//!    colours per set and unlit blocks are black (official \[1] p. 20).
//! 8. **Native colours and borders.** Graphics modes select 4 colours per
//!    `CSS` set (`Green`, `Yellow`, `Blue`, `Red` for `CSS = 0`; `Buff`,
//!    `Cyan`, `Magenta`, `Orange` for `CSS = 1`) in `CG*`, and `Green`/`Buff`
//!    on `Black` in `RG*`. Alphanumeric modes use `Green`/`DarkGreen`
//!    (`CSS = 0`) or `Orange`/`DarkOrange` (`CSS = 1`), swapped by `INV`.
//!    Borders are `Black` in alphanumeric and semigraphics modes, and `Green`
//!    (`CSS = 0`) or `Buff` (`CSS = 1`) in graphics modes (official \[1] pp.
//!    9, 11, 14, 20–22). Composite NTSC colour artefacts and TV RGB decoding
//!    stay outside the chip.
//! 9. **Address bus release (`~MS`).** Pulling `~MS` low tri-states
//!    `DA0..DA12` ([`Mc6847::address_bus`] returns `None` and
//!    [`FetchRequest::address_driven`] is `false`) while the internal raster
//!    and address counters keep advancing (official \[1] pp. 5, 13–14).
//! 10. **Deterministic power-on and reset.** Power-on and [`Mc6847::reset`]
//!     start deterministically at line 0, dot 0, all mode pins low
//!     ([`ModePins::POWER_ON`]), `~MS` high, and zeroed internal latches
//!     (working choice for TV Boy Q2). Because [`Mc6847::reset`] resets the
//!     stored pin inputs too, a family board must reapply any strapped or
//!     latched pins after calling `reset()`.
//!
//! # Known unknowns
//!
//! No `U-NNNN` numbers are allocated for the `tvboy` family yet (pending
//! REF0); the open questions below refer to `docs/research/tvboy/README.md` §7:
//!
//! - **Q4** — TV Boy physical `GM2` strap, external character wiring, mid-line
//!   pin-change latching, and the exact internal 280-byte character mask
//!   fitted in retail consoles.
//! - **Q5** — Measured TV Boy composite/RGB levels and composite artefacts.
//! - **Q6** — 227.5 vs 228 colour clocks per line, `CLK`-to-`E` phase, exact
//!   `~HS` polarity/width and sub-line `~FS` falling edge alignment.
//! - **Q7** — Shared 6116 RAM bus arbitration and collision behaviour when CPU
//!   accesses overlap a VDG fetch.
//!
//! # References
//!
//! 1. Motorola, [MC6847 / MC6847Y Video Display Generator](https://colorcomputerarchive.com/repo/Documents/Datasheets/MC6847%20MOS%20Video%20Display%20Generator%20%28Motorola%29.pdf),
//!    DS9823-R1, 1984, pp. 1, 5–14, 18–23, Table 1, Figs. 6, 8, 10, 13–14, 19–22.
//! 2. [MAME `801aa73f243cf457d6fb1b2c6e82e7b2387ebadd`](https://github.com/mamedev/mame/tree/801aa73f243cf457d6fb1b2c6e82e7b2387ebadd),
//!    `src/mame/misc/ctvboy.cpp:101–113,121–164,210–224` (board wiring and
//!    TV Boy latch mapping).
//! 3. MAME (same commit as \[2]),
//!    `src/devices/video/mc6847.cpp:37–69,110–113,133–162,231–236,311–338,671–678,742–750,770–806,814–818,889–910,1289–1300,1469–1492`
//!    and `src/devices/video/mc6847.h:428–444` (228-clock raster, border
//!    extents, `~HS` width, row reloading and 280-byte mask digest).
//! 4. tanam, [`yaTVBOY`](https://github.com/medamap/CommonSourceCodeProject/tree/cbca8ae3dc05cedac257c33bf07d5c9f1d21ca4b/src/vm/tvboy),
//!    Common Source Code Project `cbca8ae3dc05cedac257c33bf07d5c9f1d21ca4b`,
//!    `src/vm/tvboy/tvboy.cpp:35–59`, `src/vm/tvboy/memory.cpp:28–75,83–120`.
//! 5. `TopEmu`, `docs/research/tvboy/README.md` §§2, 4–7 and
//!    `docs/research/tvboy/plan.md` §§2, 4–5.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

#[cfg(test)]
extern crate alloc;

pub mod colour;
pub mod pins;
pub mod render;
pub mod timing;
pub mod vdg;

#[cfg(test)]
mod tests;

pub use colour::{Colour, PALETTE_8};
pub use pins::{Mode, ModePins};
pub use render::{
    BlankCharacterRom, CELL_HEIGHT_LINES, CELL_WIDTH_DOTS, CharacterRom, CharacterRows,
    FnCharacterRom, INTERNAL_GLYPH_COUNT, INTERNAL_GLYPH_HEIGHT, INTERNAL_GLYPH_LEFT_OFFSET,
    INTERNAL_GLYPH_TOP_OFFSET, INTERNAL_GLYPH_WIDTH, decode_dot,
};
pub use timing::{
    ACTIVE_CLOCKS, ACTIVE_END_DOT, ACTIVE_END_LINE, ACTIVE_LINES, ACTIVE_START_DOT,
    ACTIVE_START_LINE, ACTIVE_WIDTH, BACK_PORCH_CLOCKS, BOTTOM_BORDER_LINES, CLOCKS_PER_FIELD,
    CLOCKS_PER_LINE, DATASHEET_NOMINAL_HALF_CLOCKS_PER_LINE, DOTS_PER_CLOCK, DOTS_PER_FIELD,
    DOTS_PER_LINE, DOTS_PER_LINE_U16, FRONT_PORCH_CLOCKS, FS_LOW_END_LINE, FS_LOW_LINES,
    FS_LOW_START_LINE, HBLANK_CLOCKS, HSYNC_CLOCKS, HSYNC_START_DOT, LEFT_BORDER_CLOCKS,
    LEFT_BORDER_DOTS, LINES_PER_FIELD, LINES_PER_FIELD_U16, NTSC_CLOCK_HZ, RETRACE_LINES,
    RIGHT_BORDER_CLOCKS, RIGHT_BORDER_DOTS, TOP_BORDER_LINES, VBLANK_LINES, VBLANK_START_LINE,
    VBLANK_TOP_LINES, VISIBLE_END_DOT, VISIBLE_HEIGHT, VISIBLE_START_DOT, VISIBLE_WIDTH,
};
pub use vdg::{
    ADDRESS_BITS, ADDRESS_MASK, ADDRESS_SPACE, ClockOutput, DotOutput, FetchRequest, FetchSample,
    FnBus, Mc6847, Signals, SliceBus, Snapshot, VideoBus,
};
