// SPDX-License-Identifier: MPL-2.0
//! Clock tree and frame geometry (crate header, "Overview" and quirk 1).

use top_state::Pod;

/// The console boards and television standards (plan decision D9).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
#[repr(u8)]
pub enum Model {
    /// First board, NTSC: the 1976 console, discrete video logic.
    FirstNtsc = 0,
    /// Second board, NTSC: System II, two custom chips.
    SecondNtsc = 1,
    /// First board, PAL.
    FirstPal = 2,
    /// Second board, PAL.
    SecondPal = 3,
}

/// One model's clocks and frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Timing {
    /// Ticks per second.
    pub tick_rate: u64,
    /// Ticks in one period of the CPU clock.
    pub ticks_per_phi: u32,
    /// CPU clock periods in one scanline.
    pub phi_per_line: u32,
    /// Scanlines that show one frame-buffer row.
    pub lines_per_row: u32,
    /// Scanlines per frame, including a possible partial final row.
    pub lines_per_frame: u32,
}

impl Timing {
    /// First board, NTSC, from the console schematic \[2]: the CPU clock is
    /// the crystal divided by 2, and a line is 128 dots of 7/8 CPU clock.
    /// The grid is 45 ticks per crystal period (ADR-0049 §2), on which a dot
    /// is not a whole number of ticks; nothing here happens at a dot.
    pub const FIRST_NTSC: Self = Self {
        tick_rate: 161_079_525,
        ticks_per_phi: 90,
        phi_per_line: 112,
        lines_per_row: 4,
        lines_per_frame: 264,
    };

    /// Both PAL generations, single-source (MAME, U-4080). The existing
    /// 16 MHz grid holds four ticks per half-dot.
    pub const PAL: Self = Self {
        tick_rate: 16_000_000,
        ticks_per_phi: 8,
        phi_per_line: 128,
        lines_per_row: 5,
        lines_per_frame: 312,
    };

    #[must_use]
    pub const fn ticks_per_line(self) -> u32 {
        self.ticks_per_phi * self.phi_per_line
    }

    #[must_use]
    pub const fn lines_per_frame(self) -> u32 {
        self.lines_per_frame
    }

    #[must_use]
    pub const fn ticks_per_frame(self) -> u32 {
        self.ticks_per_line() * self.lines_per_frame()
    }
}

// The figures of the research note and of ADR-0049 §2: 264 lines and 29,568
// CPU clocks per frame.
const _: () = {
    let timing = Timing::FIRST_NTSC;
    assert!(timing.ticks_per_line() == 10_080);
    // 128 dots of 7/8 CPU clock.
    assert!(timing.phi_per_line == 128 * 7 / 8);
    assert!(timing.lines_per_frame() == 264);
    assert!(timing.ticks_per_frame() == 2_661_120);
    assert!(timing.ticks_per_frame() / timing.ticks_per_phi == 29_568);
};

impl Model {
    /// The running contract of this profile (U-4080).
    #[must_use]
    pub const fn timing(self) -> Timing {
        match self {
            Self::FirstNtsc | Self::SecondNtsc => Timing::FIRST_NTSC,
            Self::FirstPal | Self::SecondPal => Timing::PAL,
        }
    }
}
