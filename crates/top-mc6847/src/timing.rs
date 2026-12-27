// SPDX-License-Identifier: MPL-2.0
//! NTSC non-interlaced raster geometry and timing constants for the MC6847.
//!
//! All horizontal counts are measured from the rising edge of `~HS` (start of
//! the back porch). All vertical counts are measured from the first top border
//! scanline (`line = 0`). See the crate header notes 1–3 for citations and the
//! 227.5 vs 228 colour-clock discrepancy (TV Boy Q6).

/// Nominal NTSC colour subcarrier input clock (`CLK`) in hertz (\[1] p. 5).
pub const NTSC_CLOCK_HZ: u32 = 3_579_545;

/// Output dots (half colour clocks) produced per `CLK` period (\[1]).
pub const DOTS_PER_CLOCK: u16 = 2;

/// Datasheet nominal half-clocks (dots) per NTSC line: 227.5 colour periods
/// (\[1] Figs. 8, 10, 13–14). Retained as a constant to document the 1-dot
/// difference against the integer 228-clock working raster (Q6).
pub const DATASHEET_NOMINAL_HALF_CLOCKS_PER_LINE: u16 = 455;

/// Working integer colour clocks per scanline (single-source \[2]\[3], Q6).
pub const CLOCKS_PER_LINE: u16 = 228;

/// Working dots (half colour clocks) per scanline (`usize`).
pub const DOTS_PER_LINE: usize = 456;

/// Working dots (half colour clocks) per scanline (`u16`).
pub const DOTS_PER_LINE_U16: u16 = 456;

/// Non-interlaced NTSC scanlines per field (`usize`, official \[1] Fig. 13).
pub const LINES_PER_FIELD: usize = 262;

/// Non-interlaced NTSC scanlines per field (`u16`, official \[1] Fig. 13).
pub const LINES_PER_FIELD_U16: u16 = 262;

/// Total colour clocks per field (`228 * 262`).
pub const CLOCKS_PER_FIELD: u32 = 59_736;

/// Total dots per field (`456 * 262`).
pub const DOTS_PER_FIELD: u32 = 119_472;

/// Back porch width in colour clocks (`clocks 0..18`, H-blanking, `~HS` high).
pub const BACK_PORCH_CLOCKS: u16 = 18;

/// Left border width in colour clocks (`clocks 18..47`, 58 dots; \[3]).
pub const LEFT_BORDER_CLOCKS: u16 = 29;

/// Active picture width in colour clocks (`clocks 47..175`, 256 dots; \[1]).
pub const ACTIVE_CLOCKS: u16 = 128;

/// Right border width in colour clocks (`clocks 175..204`, 58 dots; \[3]).
pub const RIGHT_BORDER_CLOCKS: u16 = 29;

/// Front porch width in colour clocks (`clocks 204..212`, H-blanking, `~HS` high).
pub const FRONT_PORCH_CLOCKS: u16 = 8;

/// Horizontal sync (`~HS` low) width in colour clocks (`clocks 212..228`; \[3]).
pub const HSYNC_CLOCKS: u16 = 16;

/// Total horizontal blanking width in colour clocks (`18 + 8 + 16 = 42`; \[1] Fig. 10).
pub const HBLANK_CLOCKS: u16 = BACK_PORCH_CLOCKS + FRONT_PORCH_CLOCKS + HSYNC_CLOCKS;

/// First visible dot of a scanline (start of left border).
pub const VISIBLE_START_DOT: u16 = BACK_PORCH_CLOCKS * DOTS_PER_CLOCK;

/// First active display dot of a scanline (`dot 94`, offset 58 in visible aperture).
pub const ACTIVE_START_DOT: u16 = (BACK_PORCH_CLOCKS + LEFT_BORDER_CLOCKS) * DOTS_PER_CLOCK;

/// Exclusive end dot of the active display window (`dot 350`).
pub const ACTIVE_END_DOT: u16 = ACTIVE_START_DOT + ACTIVE_CLOCKS * DOTS_PER_CLOCK;

/// Exclusive end dot of the visible aperture (end of right border, `dot 408`).
pub const VISIBLE_END_DOT: u16 = ACTIVE_END_DOT + RIGHT_BORDER_CLOCKS * DOTS_PER_CLOCK;

/// First dot where `~HS` is asserted low (`dot 424`, final 16 clocks of the line).
pub const HSYNC_START_DOT: u16 = (CLOCKS_PER_LINE - HSYNC_CLOCKS) * DOTS_PER_CLOCK;

/// Left border width in dots.
pub const LEFT_BORDER_DOTS: usize = (LEFT_BORDER_CLOCKS * DOTS_PER_CLOCK) as usize;

/// Active picture width in dots.
pub const ACTIVE_WIDTH: usize = (ACTIVE_CLOCKS * DOTS_PER_CLOCK) as usize;

/// Right border width in dots.
pub const RIGHT_BORDER_DOTS: usize = (RIGHT_BORDER_CLOCKS * DOTS_PER_CLOCK) as usize;

/// Canonical visible aperture width in dots (`58 + 256 + 58 = 372`).
pub const VISIBLE_WIDTH: usize = LEFT_BORDER_DOTS + ACTIVE_WIDTH + RIGHT_BORDER_DOTS;

/// Top border height in scanlines (`lines 0..25`; \[1] Fig. 13, \[3]).
pub const TOP_BORDER_LINES: u16 = 25;

/// Active picture height in scanlines (`lines 25..217`; \[1] Fig. 13).
pub const ACTIVE_LINES: u16 = 192;

/// Bottom border height in scanlines (`lines 217..243`; \[1] Fig. 13, \[3]).
pub const BOTTOM_BORDER_LINES: u16 = 26;

/// Vertical retrace lines (`lines 243..249`; \[1] Fig. 13).
pub const RETRACE_LINES: u16 = 6;

/// Remaining vertical blanking lines before top border (`lines 249..262`; \[1] Fig. 13).
pub const VBLANK_TOP_LINES: u16 = 13;

/// First active picture scanline (`line 25`).
pub const ACTIVE_START_LINE: u16 = TOP_BORDER_LINES;

/// Exclusive end scanline of active picture (`line 217`).
pub const ACTIVE_END_LINE: u16 = ACTIVE_START_LINE + ACTIVE_LINES;

/// First scanline where `~FS` is asserted low (`line 217`, start of bottom border).
pub const FS_LOW_START_LINE: u16 = ACTIVE_END_LINE;

/// Exclusive end scanline where `~FS` returns high (`line 249`, after 32 lines).
pub const FS_LOW_END_LINE: u16 = FS_LOW_START_LINE + BOTTOM_BORDER_LINES + RETRACE_LINES;

/// Duration of `~FS` low in scanlines (`26 + 6 = 32`; \[1] pp. 8, 13, 22, Fig. 13).
pub const FS_LOW_LINES: u16 = BOTTOM_BORDER_LINES + RETRACE_LINES;

/// First vertical blanking scanline (`line 243`, start of retrace).
pub const VBLANK_START_LINE: u16 = ACTIVE_END_LINE + BOTTOM_BORDER_LINES;

/// Total vertical blanking lines (`6 + 13 = 19`).
pub const VBLANK_LINES: u16 = RETRACE_LINES + VBLANK_TOP_LINES;

/// Canonical visible aperture height in scanlines (`25 + 192 + 26 = 243`).
pub const VISIBLE_HEIGHT: usize = (TOP_BORDER_LINES + ACTIVE_LINES + BOTTOM_BORDER_LINES) as usize;

const _: () = {
    assert!(
        BACK_PORCH_CLOCKS
            + LEFT_BORDER_CLOCKS
            + ACTIVE_CLOCKS
            + RIGHT_BORDER_CLOCKS
            + FRONT_PORCH_CLOCKS
            + HSYNC_CLOCKS
            == CLOCKS_PER_LINE
    );
    assert!(HBLANK_CLOCKS == 42);
    assert!(CLOCKS_PER_LINE * DOTS_PER_CLOCK == DOTS_PER_LINE_U16);
    assert!(DOTS_PER_LINE == DOTS_PER_LINE_U16 as usize);
    assert!(VISIBLE_START_DOT == 36);
    assert!(ACTIVE_START_DOT == 94);
    assert!(ACTIVE_END_DOT == 350);
    assert!(VISIBLE_END_DOT == 408);
    assert!(HSYNC_START_DOT == 424);
    assert!(VISIBLE_WIDTH == 372);
    assert!(ACTIVE_WIDTH == 256);
    assert!(
        TOP_BORDER_LINES + ACTIVE_LINES + BOTTOM_BORDER_LINES + RETRACE_LINES + VBLANK_TOP_LINES
            == LINES_PER_FIELD_U16
    );
    assert!(VISIBLE_HEIGHT == 243);
    assert!(FS_LOW_LINES == 32);
    assert!(FS_LOW_START_LINE == 217);
    assert!(FS_LOW_END_LINE == 249);
    assert!(VBLANK_START_LINE == 243);
    assert!(VBLANK_LINES == 19);
    assert!((CLOCKS_PER_LINE as u32) * (LINES_PER_FIELD_U16 as u32) == CLOCKS_PER_FIELD);
    assert!((DOTS_PER_LINE_U16 as u32) * (LINES_PER_FIELD_U16 as u32) == DOTS_PER_FIELD);
};

/// Returns `true` if `dot` (`0..456`) falls inside horizontal blanking.
#[must_use]
pub const fn is_hblank_dot(dot: u16) -> bool {
    dot < VISIBLE_START_DOT || dot >= VISIBLE_END_DOT
}

/// Returns `true` if `dot` (`0..456`) has `~HS` asserted low (final 16 colour clocks).
#[must_use]
pub const fn is_hs_low_dot(dot: u16) -> bool {
    dot >= HSYNC_START_DOT && dot < DOTS_PER_LINE_U16
}

/// Returns `true` if `dot` (`0..456`) falls inside the 256-dot active window.
#[must_use]
pub const fn is_active_dot(dot: u16) -> bool {
    dot >= ACTIVE_START_DOT && dot < ACTIVE_END_DOT
}

/// Returns `true` if `line` (`0..262`) falls inside vertical blanking (retrace + blank).
#[must_use]
pub const fn is_vblank_line(line: u16) -> bool {
    line >= VBLANK_START_LINE && line < LINES_PER_FIELD_U16
}

/// Returns `true` if `line` (`0..262`) has `~FS` asserted low (32 lines: bottom border + retrace).
#[must_use]
pub const fn is_fs_low_line(line: u16) -> bool {
    line >= FS_LOW_START_LINE && line < FS_LOW_END_LINE
}

/// Returns `true` if `line` (`0..262`) falls inside the 192-line active picture window.
#[must_use]
pub const fn is_active_line(line: u16) -> bool {
    line >= ACTIVE_START_LINE && line < ACTIVE_END_LINE
}

/// Returns `true` if `(line, dot)` falls inside the 372 × 243 visible aperture.
#[must_use]
pub const fn is_visible(line: u16, dot: u16) -> bool {
    line < VBLANK_START_LINE && dot >= VISIBLE_START_DOT && dot < VISIBLE_END_DOT
}
