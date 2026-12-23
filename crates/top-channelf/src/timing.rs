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

/// One model's clocks and frame, on a tick grid of its own.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Timing {
    /// Ticks per second as a fraction: numerator, denominator.
    pub tick_rate: (u64, u64),
    /// Ticks in one period of the CPU clock.
    pub ticks_per_phi: u32,
    /// Ticks in one dot of the video counter.
    pub ticks_per_dot: u32,
    /// Dots in one scanline.
    pub dots_per_line: u32,
    /// Scanlines that show one frame-buffer row.
    pub lines_per_row: u32,
    /// Rows the vertical counter runs through before it resets.
    pub rows_per_frame: u32,
}

impl Timing {
    /// First board, NTSC, from the console schematic \[2]: the grid is four
    /// times the colour clock (315/22 MHz), the CPU clock is the crystal
    /// divided by 2 and the dot clock is the crystal times 4/7.
    pub const FIRST_NTSC: Self = Self {
        tick_rate: (315_000_000, 22),
        ticks_per_phi: 8,
        ticks_per_dot: 7,
        dots_per_line: 128,
        lines_per_row: 4,
        rows_per_frame: 66,
    };

    #[must_use]
    pub const fn ticks_per_line(self) -> u32 {
        self.ticks_per_dot * self.dots_per_line
    }

    #[must_use]
    pub const fn lines_per_frame(self) -> u32 {
        self.lines_per_row * self.rows_per_frame
    }

    #[must_use]
    pub const fn ticks_per_frame(self) -> u32 {
        self.ticks_per_line() * self.lines_per_frame()
    }

    /// CPU clock periods in one scanline.
    #[must_use]
    pub const fn phi_per_line(self) -> u32 {
        self.ticks_per_line() / self.ticks_per_phi
    }
}

// The figures of the research note: 112 CPU clocks per line, 264 lines and
// 29,568 CPU clocks per frame.
const _: () = {
    let timing = Timing::FIRST_NTSC;
    assert!(timing.ticks_per_line() == 896);
    assert!(timing.phi_per_line() == 112);
    assert!(timing.lines_per_frame() == 264);
    assert!(timing.ticks_per_frame() == 236_544);
    assert!(timing.ticks_per_frame() / timing.ticks_per_phi == 29_568);
};

impl Model {
    /// The model's timing, or `None` while its video timing is not sourced
    /// (U-4080): only the first NTSC board is documented by a schematic.
    #[must_use]
    pub const fn timing(self) -> Option<Timing> {
        match self {
            Self::FirstNtsc => Some(Timing::FIRST_NTSC),
            Self::SecondNtsc | Self::FirstPal | Self::SecondPal => None,
        }
    }
}
