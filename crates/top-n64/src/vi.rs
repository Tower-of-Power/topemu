// SPDX-License-Identifier: MPL-2.0
//! Video interface registers and standard timing (`doc-verified` \[3],
//! "Configuration Registers"). Registers start at `0x0440_0000`, four bytes
//! apart, in the order of [`Register`]. This module counts lines; the pixel
//! path is ticket IO-06 and later.

use top_state::pod_struct;

use crate::mi::Interrupt;

/// Register index: the offset from the base divided by four.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Register {
    Ctrl = 0,
    Origin = 1,
    Width = 2,
    VIntr = 3,
    VCurrent = 4,
    Burst = 5,
    VTotal = 6,
    HTotal = 7,
    HTotalLeap = 8,
    HVideo = 9,
    VVideo = 10,
    VBurst = 11,
    XScale = 12,
    YScale = 13,
    TestAddr = 14,
    StagedData = 15,
}

/// Number of registers.
pub const REGISTERS: usize = 16;

/// Control register bits.
pub mod ctrl {
    /// Pixel type, bits 1..0: 0 blank, 2 for 16-bit, 3 for 32-bit; 1 is
    /// reserved.
    pub const TYPE: u32 = 0b11;
    pub const TYPE_16: u32 = 2;
    pub const TYPE_32: u32 = 3;
    pub const GAMMA_DITHER: u32 = 1 << 2;
    pub const GAMMA: u32 = 1 << 3;
    pub const DIVOT: u32 = 1 << 4;
    /// Test clock enable; software leaves it clear.
    pub const VBUS_CLOCK: u32 = 1 << 5;
    /// Interlaced output.
    pub const SERRATE: u32 = 1 << 6;
    pub const TEST_MODE: u32 = 1 << 7;
    /// Anti-alias mode, bits 9..8: 0 always fetch extra lines, 1 fetch
    /// when needed, 2 resample only, 3 replicate.
    pub const AA_MODE: u32 = 0b11 << 8;
    pub const AA_MODE_SHIFT: u32 = 8;
    pub const KILL_WE: u32 = 1 << 11;
    /// Pixel advance, bits 15..12.
    pub const PIXEL_ADVANCE: u32 = 0xf << 12;
    pub const PIXEL_ADVANCE_SHIFT: u32 = 12;
    pub const DEDITHER: u32 = 1 << 16;
}

/// Register values the development kit programs for a standard
/// (`doc-verified` \[3]). Totals are stored minus one, as the registers hold
/// them: half-lines per frame, and video-clock periods per line (four per
/// pixel).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Timing {
    pub v_total_progressive: u32,
    pub v_total_interlaced: u32,
    pub h_total: u32,
    pub h_start: u32,
    pub h_end: u32,
    pub v_start: u32,
    pub v_end: u32,
    pub burst: u32,
    pub v_burst_start: u32,
    pub v_burst_end: u32,
}

/// NTSC timing. The line-length leap is not used.
pub const NTSC: Timing = Timing {
    v_total_progressive: 525,
    v_total_interlaced: 524,
    h_total: 3093,
    h_start: 108,
    h_end: 748,
    v_start: 0x025,
    v_end: 0x1ff,
    burst: 0x03e5_2239,
    v_burst_start: 0x00e,
    v_burst_end: 0x204,
};

/// PAL timing. Lines alternate between two lengths, [`PAL_LEAP_A`] and
/// [`PAL_LEAP_B`], following the five-bit pattern [`PAL_LEAP_PATTERN`].
pub const PAL: Timing = Timing {
    v_total_progressive: 625,
    v_total_interlaced: 624,
    h_total: 3177,
    h_start: 128,
    h_end: 768,
    v_start: 0x05f,
    v_end: 0x239,
    burst: 0x0404_233a,
    v_burst_start: 0x009,
    v_burst_end: 0x26b,
};

/// PAL leap line lengths and pattern (`doc-verified` \[3]).
pub const PAL_LEAP_A: u32 = 3182;
pub const PAL_LEAP_B: u32 = 3183;
pub const PAL_LEAP_PATTERN: u32 = 0x15;

/// MPAL line lengths minus one: progressive and interlaced (`doc-verified`
/// \[3]). The other MPAL values were not read and stay with ticket
/// R-SPEC-VI.
pub const MPAL_H_TOTAL_PROGRESSIVE: u32 = 3089;
pub const MPAL_H_TOTAL_INTERLACED: u32 = 3088;

/// Reset value of the line-length register (`doc-verified` \[3]).
pub const H_TOTAL_RESET: u32 = 0x7ff;

/// Reset value of the interrupt line register (`doc-verified` \[3]).
pub const V_INTR_RESET: u32 = 0x3ff;

/// Writable bits of each register (`doc-verified` \[3]). The current line
/// has none: a write to it acknowledges the interrupt.
const WRITE_MASKS: [u32; REGISTERS] = [
    0x0001_fbff,
    0x00ff_ffff,
    0x0000_0fff,
    0x0000_03ff,
    0,
    0x3fff_ffff,
    0x0000_03ff,
    0x001f_0fff,
    0x0fff_0fff,
    0x03ff_03ff,
    0x03ff_03ff,
    0x03ff_03ff,
    0x0fff_0fff,
    0x0fff_0fff,
    0x0000_007f,
    0xffff_ffff,
];

/// Interface state.
///
/// The beam position is the register of the current half-line: bit 0 is the
/// field and the rest counts lines. The machine calls [`Vi::next_line`] every
/// [`Vi::line_clocks`] periods of the video clock.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Vi {
    pub registers: [u32; REGISTERS],
    /// Position in the five-field pattern of the line-length leap.
    pub leap_field: u8,
    /// The vertical active area, which the interface latches at the start of
    /// a field; later writes wait for the next one (`doc-verified` \[3]).
    pub active_lines: u32,
}

impl Default for Vi {
    /// The state after reset. The colour burst register resets to a value
    /// that the page gives in two ways (U-5155); it is zero here.
    fn default() -> Self {
        let mut registers = [0; REGISTERS];
        registers[Register::VIntr as usize] = V_INTR_RESET;
        registers[Register::HTotal as usize] = H_TOTAL_RESET;
        Self {
            registers,
            leap_field: 0,
            active_lines: 0,
        }
    }
}

impl Vi {
    /// Reads a register.
    #[must_use]
    pub const fn get(&self, register: Register) -> u32 {
        self.registers[register as usize]
    }

    /// Reads a register by its index.
    #[must_use]
    pub const fn read(&self, index: u32) -> u32 {
        self.registers[(index & 15) as usize]
    }

    /// Writes a register by its index.
    pub fn write(&mut self, index: u32, value: u32) -> Interrupt {
        let index = (index & 15) as usize;
        if index == Register::VCurrent as usize {
            return Interrupt::Clear;
        }
        self.registers[index] = value & WRITE_MASKS[index];
        if !self.running() {
            self.registers[Register::VCurrent as usize] = 0;
        }
        Interrupt::Unchanged
    }

    /// Whether the interface runs. With the blank pixel type the current
    /// line stays at zero and no interrupt comes (`doc-verified` \[3]).
    #[must_use]
    pub const fn running(&self) -> bool {
        self.get(Register::Ctrl) & ctrl::TYPE != 0
    }

    /// Whether the two fields differ: the total counts an odd number of
    /// half-lines, so the register value is even. The serrate bit of the
    /// control register shapes the sync signal and does not count here
    /// (`doc-verified` \[3]).
    #[must_use]
    pub const fn interlaced(&self) -> bool {
        self.get(Register::VTotal) & 1 == 0
    }

    /// Length of the current line in periods of the video clock. The second
    /// line of a field, inside the vertical sync, takes one of the two leap
    /// lengths when that is the longer one. Shorter leap lengths have side
    /// effects that are not modelled (U-5155).
    #[must_use]
    pub fn line_clocks(&self) -> u32 {
        let total = self.get(Register::HTotal);
        let usual = total & 0xfff;
        if self.get(Register::VCurrent) >> 1 != 1 {
            return usual + 1;
        }
        let leaps = self.get(Register::HTotalLeap);
        let leap = if total >> 16 >> self.leap_field & 1 == 0 {
            leaps >> 16
        } else {
            leaps & 0xfff
        };
        usual.max(leap) + 1
    }

    /// Starts the next line. A field has the lines whose half-line number
    /// does not pass the total, so an interlaced frame has one line more in
    /// field 0 than in field 1.
    pub fn next_line(&mut self) -> Interrupt {
        if !self.running() {
            return Interrupt::Unchanged;
        }
        let mut current = self.get(Register::VCurrent) + 2;
        if current > self.get(Register::VTotal) {
            current &= 1;
            if self.interlaced() {
                current ^= 1;
            }
            self.leap_field = (self.leap_field + 1) % 5;
            self.active_lines = self.get(Register::VVideo);
        }
        self.registers[Register::VCurrent as usize] = current;
        if self.matches(current) {
            Interrupt::Raise
        } else {
            Interrupt::Unchanged
        }
    }

    /// Whether the interrupt belongs to the line that starts at half-line
    /// `current` (`doc-verified` \[3]).
    ///
    /// Bit 0 of the interrupt register does not count, with one exception
    /// that the page calls a hardware bug: with interlaced output and an
    /// even value, field 1 is one line early. Both lines that touch the
    /// half-line match then, so value 0 fires in the last line of field 0.
    fn matches(&self, current: u32) -> bool {
        let wanted = self.get(Register::VIntr);
        if self.interlaced() && wanted & 1 == 0 {
            let next = if current == self.get(Register::VTotal) {
                0
            } else {
                current + 1
            };
            current == wanted || next == wanted
        } else {
            current >> 1 == wanted >> 1
        }
    }
}

pod_struct!(Vi {
    1 => registers: [u32; REGISTERS], 2 => leap_field: u8, 3 => active_lines: u32,
});
