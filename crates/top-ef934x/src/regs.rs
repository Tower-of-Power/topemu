// SPDX-License-Identifier: MPL-2.0
//! Register masks, command opcodes and attribute bit definitions for the
//! EF9340/EF9341 pair. See the crate header for citations and notes.

/// Command opcodes written to mailbox `TB` with `command = true` (`b7..=b5`).
pub mod cmd {
    /// Opcode mask.
    pub const MASK: u8 = 0xe0;
    /// Begin row: sets `X = 0` and `Y = TA[4:0]`.
    pub const BEGIN_ROW: u8 = 0x00;
    /// Load row cursor: `Y = TA[4:0]`.
    pub const LOAD_Y: u8 = 0x20;
    /// Load column cursor: `X = TA[5:0]`.
    pub const LOAD_X: u8 = 0x40;
    /// Increment cursor `(X, Y)`.
    pub const INC_CURSOR: u8 = 0x60;
    /// Load access mode register `M = TA`.
    pub const LOAD_M: u8 = 0x80;
    /// Load display control register `R = TA`.
    pub const LOAD_R: u8 = 0xa0;
    /// Load origin/zoom register `Y0 = TA[5:0]`.
    pub const LOAD_Y0: u8 = 0xc0;
    /// Unassigned / no-op opcode.
    pub const NOP: u8 = 0xe0;
}

/// Command status bits returned when reading `TA` with `command = true`.
pub mod status {
    /// Busy flag (`b7`). Cleared immediately in the current model (U-4206).
    pub const BUSY: u8 = 0x80;
}

/// Access mode register `M` fields.
pub mod m {
    /// Transfer mode mask (`b7..=b5`).
    pub const OP_MASK: u8 = 0xe0;
    /// Write `TA`/`TB` to page RAM `A`/`B` and increment cursor.
    pub const WRITE_INC: u8 = 0x00;
    /// Read page RAM `A`/`B` into `TA`/`TB` and increment cursor.
    pub const READ_INC: u8 = 0x20;
    /// Write `TA`/`TB` to page RAM `A`/`B` without incrementing cursor.
    pub const WRITE: u8 = 0x40;
    /// Read page RAM `A`/`B` into `TA`/`TB` without incrementing cursor.
    pub const READ: u8 = 0x60;
    /// Write character slice from `TA` into extended memory (when `B >= $A0`).
    pub const WRITE_SLICE: u8 = 0x80;
    /// Read character slice into `TA` from extended memory or internal ROM.
    pub const READ_SLICE: u8 = 0xa0;
    /// Slice counter `NT` mask (`b3..=b0`, increments modulo 10).
    pub const SLICE_MASK: u8 = 0x0f;
}

/// Display and timing mode register `R` bits.
pub mod r {
    /// Enable active display output.
    pub const DISPLAY_ENABLE: u8 = 0x01;
    /// Enable serial boxing attribute (pin `I` marks box windows).
    pub const BOXING: u8 = 0x02;
    /// Enable serial conceal attribute.
    pub const CONCEAL: u8 = 0x04;
    /// Enable top service row (row 31).
    pub const SERVICE_ROW: u8 = 0x08;
    /// Enable cursor display at `(X, Y)`.
    pub const CURSOR: u8 = 0x10;
    /// Timing/TL configuration bit (stored; U-4208).
    pub const TIMING_MODE: u8 = 0x20;
    /// Frame rate select: `0` = 60 Hz (210 lines), `1` = 50 Hz (250 lines).
    pub const MODE_50HZ: u8 = 0x40;
    /// Global flashing/blinking enable.
    pub const BLINK: u8 = 0x80;
}

/// Origin/scroll and zoom register `Y0` bits.
pub mod y0 {
    /// Top regular row origin mask (`b4..=b0`).
    pub const ORIGIN_MASK: u8 = 0x1f;
    /// Vertical 2× zoom enable for regular rows (`b5`).
    pub const ZOOM_2X: u8 = 0x20;
    /// Valid register bits (`b5..=b0`).
    pub const VALID_MASK: u8 = 0x3f;
}

/// Page RAM `A` attribute bits.
pub mod attr {
    /// Foreground colour mask (`b0` red, `b1` green, `b2` blue).
    pub const FG_MASK: u8 = 0x07;
    /// Background colour mask (`b4` red, `b5` green, `b6` blue).
    pub const BG_MASK: u8 = 0x70;
    /// Steady (suppress blinking when set; see U-4208).
    pub const STEADY: u8 = 0x08;
    /// Double height (alphanumeric mode).
    pub const DOUBLE_HEIGHT: u8 = 0x10;
    /// Double width (alphanumeric mode).
    pub const DOUBLE_WIDTH: u8 = 0x20;
    /// Inverted foreground/background and blink phase (alphanumeric mode).
    pub const INVERT: u8 = 0x40;
    /// Semigraphic mode select (`1` = graphics, `0` = alphanumeric).
    pub const GRAPHICS: u8 = 0x80;
}

/// Serial attribute delimiter flags in RAM `B` when `A.b7 = 0` and
/// `B & $E0 == $80`.
pub mod delim {
    /// Character code mask selecting delimiters (or illegal graphic codes).
    pub const MASK: u8 = 0xe0;
    /// Pattern matched by `MASK` for delimiters and illegal graphic codes.
    pub const TAG: u8 = 0x80;
    /// Conceal following characters when `R.b2` is set.
    pub const CONCEAL: u8 = 0x01;
    /// Leave boxing when set; enter boxing when clear (if `R.b1` is set).
    pub const UNBOX: u8 = 0x02;
    /// Underline following internal alphanumeric characters on slice 9.
    pub const UNDERLINE: u8 = 0x04;
}

/// Output pixel bits (`b0` red, `b1` green, `b2` blue, `b3` raw pin `I`).
/// Board-level opacity, priority and brightness belong to the caller (`PLUS2`).
pub mod pixel {
    /// Three-bit RGB colour mask.
    pub const COLOUR_MASK: u8 = 0x07;
    /// Raw digital incrustation pin `I` output from the EF9340.
    pub const INCRUSTATION: u8 = 0x08;
}
