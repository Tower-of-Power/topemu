// SPDX-License-Identifier: MPL-2.0
//! Raster and memory-control timing of the MCD212.
//!
//! # Timing map
//!
//! Everything is counted in periods of the chip clock (CLK), the crystal
//! frequency. Official \[1] §5.2–5.3 unless marked.
//!
//! | Crystal | `CF` | CLK per line | Normal pixels, active / total | Line rate |
//! |---|---|---|---|---|
//! | 28 MHz | 0 | 1792 | 360 / 448 | 15 625 Hz |
//! | 30 MHz | 1 | 1920 | 384 / 480 | 15 625 Hz |
//! | 30.2097 MHz | 1 | 1920 | 384 / 480 | 15 734.27 Hz |
//!
//! | `FD` | Lines per field | Active lines |
//! |---|---|---|
//! | 0 (50 Hz) | 312, or 312.5 with interlace | 280, or 240 with `ST` = 1 |
//! | 1 (60 Hz) | 262, or 262.5 with interlace | 240 |
//!
//! # Behaviour and quirks
//!
//! 1. **Pixel clocks.** 8-bit pixels are shown at CLK/4 (normal resolution),
//!    4-bit pixels at CLK/2 (double resolution).
//! 2. **60 Hz crystal.** The datasheet prints 30.2097 MHz. The exact value
//!    used here is `1920 * 4_500_000 / 286` Hz, the colour television line
//!    rate times the clocks per line. Inferred; the value on a board is
//!    [U-4670].
//! 3. **Standard window.** `ST` = 1 removes 20 lines at the top and bottom at
//!    50 Hz and masks 12 normal pixels on each side at 30 MHz. At 28 MHz the
//!    picture stays 360 wide while 384 pixels are fetched.
//! 4. **Interlace.** With `SM` = 1 a field has a half line more. Where it
//!    falls is in [`beam`](crate::beam), quirk 1.
//! 5. **DRAM slots.** While video is fetching, every 32-CLK period is split
//!    into four slots in the order channel 1, system, channel 2, system. A
//!    video slot takes 11 CLK (four words), a system slot 5 CLK, so the
//!    processor gets one access per 16 CLK. When video is idle the processor
//!    has free access. Official \[1] §4.2.
//! 6. **ROM acknowledge.** 11–12 CLK by default; the codes of `DD1`,`DD2` are
//!    in [`memory`](crate::memory), quirk 5. Official \[1] §3.
//! 7. **Boot overlay.** The first four word accesses after reset are steered
//!    to the ROM, whatever their address. Official \[1] §3.
//! 8. **Bus error.** With `BE` = 1, an access left without acknowledge for at
//!    least one line raises a bus error. Official \[1] §3.
//! 9. **Refresh.** Eight DRAM rows per line.
//!
//! # Known unknowns
//!
//! - [U-4620]: position of the DCA fetch, of the `DA` edges and of the
//!   interrupt inside the line.
//! - [U-4670]: crystal value per board (board-level unknown, filed with the
//!   board crate).
//!
//! # References
//!
//! - \[1] Motorola, *MCD212 Video Decoder and System Controller*, MCD212/D
//!   rev 0, 1995, §3, §4.2, §5.2, §5.3.
//!
//! [U-4620]: ../../../docs/unknowns/U-4620-cdi-mcd212-fetch-positions.md

use crate::regs::{CSR1W_ST, DCR_CF, DCR_FD, DCR_SM};

/// Crystal frequencies as exact rationals in hertz, numerator then
/// denominator.
pub const CRYSTAL_28_HZ: (u64, u64) = (28_000_000, 1);
pub const CRYSTAL_30_HZ: (u64, u64) = (30_000_000, 1);
/// Quirk 2: inferred from the line rate.
pub const CRYSTAL_30_60HZ_HZ: (u64, u64) = (4_320_000_000, 143);

pub const CLK_PER_LINE_28: u32 = 1792;
pub const CLK_PER_LINE_30: u32 = 1920;
/// Clock divider of an 8-bit pixel and of a 4-bit pixel.
pub const CLK_PER_NORMAL_PIXEL: u32 = 4;
pub const CLK_PER_DOUBLE_PIXEL: u32 = 2;
pub const ACTIVE_NORMAL_PIXELS_28: u32 = 360;
pub const ACTIVE_NORMAL_PIXELS_30: u32 = 384;

pub const LINES_PER_FIELD_50HZ: u32 = 312;
pub const LINES_PER_FIELD_60HZ: u32 = 262;
pub const ACTIVE_LINES_50HZ: u32 = 280;
pub const ACTIVE_LINES_60HZ: u32 = 240;

/// Quirk 3.
pub const STANDARD_WINDOW_LINES_CUT_50HZ: u32 = 20;
pub const STANDARD_WINDOW_PIXELS_CUT_30: u32 = 12;

/// DCA instructions fetched per line.
pub const DCA_INSTRUCTIONS_28: u32 = 8;
pub const DCA_INSTRUCTIONS_30: u32 = 16;

/// Quirk 5.
pub const SLOT_PERIOD_CLK: u32 = 32;
pub const VIDEO_SLOT_CLK: u32 = 11;
pub const SYSTEM_SLOT_CLK: u32 = 5;
pub const VIDEO_SLOT_WORDS: u32 = 4;

/// Quirk 6: default ROM acknowledge delay, lower and upper bound.
pub const ROM_ACK_DEFAULT_CLK: (u32, u32) = (11, 12);
/// Quirk 7.
pub const BOOT_OVERLAY_WORD_READS: u8 = 4;
/// Quirk 9.
pub const REFRESH_ROWS_PER_LINE: u32 = 8;

/// The raster format selected by `DCR1` and `CSR1W`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[expect(clippy::struct_excessive_bools, reason = "one field per register bit")]
pub struct Raster {
    /// `CF`: true = 30 MHz class crystal.
    pub cf: bool,
    /// `FD`: true = 60 Hz.
    pub fd: bool,
    /// `SM`: true = interlace.
    pub sm: bool,
    /// `ST`: true = standard window.
    pub st: bool,
}

impl Raster {
    /// Reads the bits from a `DCR1` and a `CSR1W` value.
    #[must_use]
    pub const fn from_registers(dcr: u16, csr: u16) -> Self {
        Self {
            cf: dcr & DCR_CF != 0,
            fd: dcr & DCR_FD != 0,
            sm: dcr & DCR_SM != 0,
            st: csr & CSR1W_ST != 0,
        }
    }

    #[must_use]
    pub const fn clk_per_line(self) -> u32 {
        if self.cf {
            CLK_PER_LINE_30
        } else {
            CLK_PER_LINE_28
        }
    }

    /// Lines of a field without interlace.
    const fn lines_per_field(self) -> u32 {
        if self.fd {
            LINES_PER_FIELD_60HZ
        } else {
            LINES_PER_FIELD_50HZ
        }
    }

    /// Whole lines from the end of one active area to the end of the next:
    /// the even field of an interlaced frame has one more
    /// ([`beam`](crate::beam), quirk 1).
    #[must_use]
    pub const fn lines_in_field(self, odd_field: bool) -> u32 {
        self.lines_per_field() + (self.sm && !odd_field) as u32
    }

    /// Lines of vertical retrace before the active lines of a field.
    #[must_use]
    pub const fn retrace_lines(self, odd_field: bool) -> u32 {
        self.lines_in_field(odd_field) - self.active_lines()
    }

    /// Field length in half lines from vertical sync to vertical sync, so
    /// that interlace stays an integer.
    #[must_use]
    pub const fn half_lines_per_field(self) -> u32 {
        self.lines_per_field() * 2 + self.sm as u32
    }

    /// CLK periods in one field.
    #[must_use]
    pub const fn clk_per_field(self) -> u32 {
        self.half_lines_per_field() * (self.clk_per_line() / 2)
    }

    #[must_use]
    pub const fn active_lines(self) -> u32 {
        if self.fd {
            ACTIVE_LINES_60HZ
        } else if self.st {
            // Quirk 3.
            ACTIVE_LINES_50HZ - 2 * STANDARD_WINDOW_LINES_CUT_50HZ
        } else {
            ACTIVE_LINES_50HZ
        }
    }

    /// Active pixels of a line at normal resolution; double is twice this.
    #[must_use]
    pub const fn active_normal_pixels(self) -> u32 {
        if self.cf {
            ACTIVE_NORMAL_PIXELS_30
        } else {
            ACTIVE_NORMAL_PIXELS_28
        }
    }

    /// Horizontal extent of a line on the double-resolution grid.
    #[must_use]
    pub const fn window(self) -> Window {
        let full = (2 * self.active_normal_pixels()) as usize;
        let cut = (2 * STANDARD_WINDOW_PIXELS_CUT_30) as usize;
        match (self.cf, self.st) {
            (true, true) => Window {
                masked: cut,
                shown: full - 2 * cut,
                coded: full - 2 * cut,
            },
            (false, true) => Window {
                masked: 0,
                shown: full,
                coded: (2 * ACTIVE_NORMAL_PIXELS_30) as usize,
            },
            (_, false) => Window {
                masked: 0,
                shown: full,
                coded: full,
            },
        }
    }

    /// Level of every component during blanking. Official \[1] §8.5.
    #[must_use]
    pub const fn blank_level(self) -> u8 {
        if self.fd { 0 } else { 16 }
    }

    #[must_use]
    pub const fn dca_instructions(self) -> u32 {
        if self.cf {
            DCA_INSTRUCTIONS_30
        } else {
            DCA_INSTRUCTIONS_28
        }
    }
}

/// Horizontal extent of a line, in double-resolution positions (quirk 3).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Window {
    /// Masked with the blanking level on each side.
    pub masked: usize,
    /// Shown between the masks.
    pub shown: usize,
    /// Decoded from memory, starting at the first shown position.
    pub coded: usize,
}

/// Owner of a DRAM slot (quirk 5).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Slot {
    Channel1,
    Channel2,
    System,
}

/// Slot order inside one 32-CLK period, with the first CLK of each slot.
pub const SLOTS: [(Slot, u32); 4] = [
    (Slot::Channel1, 0),
    (Slot::System, 11),
    (Slot::Channel2, 16),
    (Slot::System, 27),
];
