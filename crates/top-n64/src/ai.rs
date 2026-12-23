// SPDX-License-Identifier: MPL-2.0
//! Audio interface registers (`doc-verified` \[4], "Registers"). Registers
//! start at `0x0450_0000`, four bytes apart, in the order of [`Register`].

use top_state::pod_struct;

/// Register index: the offset from the base divided by four.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Register {
    DramAddr = 0,
    Length = 1,
    Control = 2,
    Status = 3,
    DacRate = 4,
    BitRate = 5,
}

/// Writable bits of the length register: 18 bits.
pub const LENGTH_MASK: u32 = 0x0003_ffff;

/// Writable bits of the rate divider: 14 bits.
pub const DAC_RATE_MASK: u32 = 0x3fff;

/// Interface state: the buffer being played and one queued buffer. Output is
/// 16-bit stereo. The interrupt is raised when a buffer starts (quirk 4 of
/// the crate header).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Ai {
    pub address: [u32; 2],
    pub length: [u32; 2],
    /// Buffers held: 0, 1 (playing) or 2 (playing and queued, "full").
    pub count: u8,
    pub dma_enable: bool,
    pub dac_rate: u32,
    pub bit_rate: u32,
}

impl Ai {
    /// The sample rate as a rational in hertz: the video clock divided by
    /// one more than the rate divider (`doc-verified` \[4]).
    #[must_use]
    pub fn sample_rate(&self, video_clock: (u64, u64)) -> (u64, u64) {
        let divider = u64::from(self.dac_rate & DAC_RATE_MASK) + 1;
        (video_clock.0, video_clock.1 * divider)
    }
}

pod_struct!(Ai {
    1 => address: [u32; 2], 2 => length: [u32; 2], 3 => count: u8, 4 => dma_enable: bool,
    5 => dac_rate: u32, 6 => bit_rate: u32,
});
