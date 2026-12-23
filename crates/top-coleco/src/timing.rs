// SPDX-License-Identifier: MPL-2.0
//! `ColecoVision` clock tree on the project tick grid.
//!
//! # Overview
//!
//! One tick is 1/161,079,525 s, the grid the SG-1000 board already uses
//! (`crates/top-sms/src/board.rs`): fifteen ticks per period of the
//! 10.738635 MHz video input. The TMS9928A and TMS9929A divide that input by
//! two for the dot clock. The Z80A and the SN76489AN run at 3.579545 MHz, a
//! third of the video input, which is 45 ticks. \[1]\[2]
//!
//! | Signal | Rate | Ticks per period |
//! |---|---|---|
//! | Video input | 10,738,635 Hz | 15 |
//! | Dot clock | 5,369,317.5 Hz | 30 |
//! | Z80A clock and SN76489AN input | 3,579,545 Hz | 45 |
//! | Super Game Module AY-3-8910 input | 1,789,772.5 Hz | 90 (U-4002) |
//!
//! A line is 342 dots, 10,260 ticks or exactly 228 Z80 clock periods. The
//! 60 Hz console draws 262 lines per field (2,688,120 ticks, about
//! 59.9227 Hz) and the 50 Hz console 313 (3,211,380 ticks, about
//! 50.1590 Hz). Fields are never interlaced. \[2]
//!
//! # Behaviour and quirks
//!
//! 1. The 60 Hz board derives every clock from one oscillator, so the ratios
//!    above are exact (`official` \[1]).
//! 2. The 50 Hz board is modelled on the same grid: the TMS9929A takes the
//!    same 10.738635 MHz input and only its line count differs (`official`
//!    for the chip \[2]). Whether the 50 Hz console clocks its Z80A from the
//!    same oscillator is U-4000.
//!
//! # Known unknowns
//!
//! - U-4000 — clock source of the Z80A on the 50 Hz console.
//! - U-4002 — clock input of the Super Game Module sound chip.
//!
//! # References
//!
//! 1. Coleco Industries, *`ColecoVision` Technical Manual*, "Clock Generation"
//!    and the main logic board schematic.
//! 2. Texas Instruments, *TMS9918A/TMS9928A/TMS9929A Video Display
//!    Processors Data Manual* (1982), §§3.2 and 3.6.

use crate::profile::VideoStandard;

/// Project ticks in one second: fifteen per period of the video input.
pub const TICKS_PER_SECOND: u64 = 161_079_525;
/// One period of the 10.738635 MHz input of the video chip.
pub const VIDEO_INPUT_TICKS: u32 = 15;
/// One dot: the video chip divides its input by two.
pub const DOT_TICKS: u32 = 2 * VIDEO_INPUT_TICKS;
/// One Z80A clock period: the video input divided by three.
pub const CPU_TICKS: u32 = 3 * VIDEO_INPUT_TICKS;
/// One input period of the SN76489AN, which shares the Z80A clock.
pub const PSG_INPUT_TICKS: u32 = CPU_TICKS;
/// One input period of the Super Game Module AY-3-8910 (U-4002).
pub const AY_INPUT_TICKS: u32 = 2 * CPU_TICKS;
/// Dots in one line, for both video chips.
pub const DOTS_PER_LINE: u16 = 342;
/// Lines that carry picture, for both video chips.
pub const ACTIVE_LINES: u16 = 192;
/// One line in ticks.
pub const LINE_TICKS: u32 = DOTS_PER_LINE as u32 * DOT_TICKS;
/// Z80A clock periods in one line.
pub const CPU_CYCLES_PER_LINE: u32 = LINE_TICKS / CPU_TICKS;

const _: () = assert!(TICKS_PER_SECOND == 10_738_635 * VIDEO_INPUT_TICKS as u64);
const _: () = assert!(LINE_TICKS == 10_260 && LINE_TICKS % CPU_TICKS == 0);
const _: () = assert!(CPU_CYCLES_PER_LINE == 228);

impl VideoStandard {
    /// Lines in one field.
    #[must_use]
    pub const fn lines_per_field(self) -> u16 {
        match self {
            Self::Ntsc => 262,
            Self::Pal => 313,
        }
    }

    /// One field in ticks.
    #[must_use]
    pub const fn field_ticks(self) -> u64 {
        LINE_TICKS as u64 * self.lines_per_field() as u64
    }

    /// Field rate as an exact fraction, fields over seconds.
    #[must_use]
    pub const fn field_rate(self) -> (u64, u64) {
        (TICKS_PER_SECOND, self.field_ticks())
    }
}

const _: () = assert!(VideoStandard::Ntsc.field_ticks() == 2_688_120);
const _: () = assert!(VideoStandard::Pal.field_ticks() == 3_211_380);
