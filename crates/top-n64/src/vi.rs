// SPDX-License-Identifier: MPL-2.0
//! Video interface registers and standard timing (`doc-verified` \[3],
//! "Configuration Registers"). Registers start at `0x0440_0000`, four bytes
//! apart, in the order of [`Register`].

use top_state::pod_struct;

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

/// Register file. Write masks per register are ticket IO-05.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Vi {
    pub registers: [u32; REGISTERS],
}

impl Vi {
    /// Reads a register.
    #[must_use]
    pub const fn get(&self, register: Register) -> u32 {
        self.registers[register as usize]
    }

    /// Whether output is interlaced.
    #[must_use]
    pub const fn interlaced(&self) -> bool {
        self.get(Register::Ctrl) & ctrl::SERRATE != 0
    }
}

pod_struct!(Vi { 1 => registers: [u32; REGISTERS] });
