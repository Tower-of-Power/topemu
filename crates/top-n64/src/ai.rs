// SPDX-License-Identifier: MPL-2.0
//! Audio interface: a queue of two buffers in main memory, played as 16-bit
//! stereo (`doc-verified` \[4]). Registers start at `0x0450_0000`, four bytes
//! apart, in the order of [`Register`].

use top_state::pod_struct;

use crate::mi::Interrupt;
use crate::ram::Ram;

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

/// Writable bits of the address register: 24 bits, multiple of 8.
pub const ADDRESS_MASK: u32 = 0x00ff_fff8;

/// Writable bits of the length register: 18 bits, multiple of 8.
pub const LENGTH_MASK: u32 = 0x0003_fff8;

/// Writable bits of the rate divider: 14 bits.
pub const DAC_RATE_MASK: u32 = 0x3fff;

/// Writable bits of the bit clock divider: 4 bits.
pub const BIT_RATE_MASK: u32 = 0xf;

/// Bytes that one transfer reads from main memory: two stereo samples.
pub const FETCH_BYTES: u32 = 8;

/// Status register bits. The position of the serial output (bits 14..1, 16
/// and 19) is not modelled and reads as zero.
pub mod status {
    /// Two buffers are held. The register shows this bit twice.
    pub const FULL: u32 = 1 << 31 | 1;
    /// At least one buffer is held.
    pub const BUSY: u32 = 1 << 30;
    pub const ENABLED: u32 = 1 << 25;
}

/// Interface state: the buffer being played and one queued buffer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ai {
    /// Next address of the playing buffer, and start of the queued one.
    pub address: [u32; 2],
    /// Bytes left of the playing buffer, and size of the queued one.
    pub length: [u32; 2],
    /// Buffers held: 0, 1 (playing) or 2 (playing and queued, "full").
    pub count: u8,
    pub dma_enable: bool,
    pub dac_rate: u32,
    pub bit_rate: u32,
    /// The last buffer ended on an 8 KiB boundary and the carry of its
    /// address has not been applied yet; see [`Ai::fetch`].
    pub carry: bool,
}

impl Default for Ai {
    fn default() -> Self {
        Self::blank()
    }
}

impl Ai {
    /// The value before anything has happened.
    const fn blank() -> Self {
        Self {
            address: [0; 2],
            length: [0; 2],
            count: 0,
            dma_enable: false,
            dac_rate: 0,
            bit_rate: 0,
            carry: false,
        }
    }
}

impl Ai {
    /// The sample rate as a rational in hertz: the video clock divided by
    /// one more than the rate divider.
    #[must_use]
    pub fn sample_rate(&self, video_clock: (u64, u64)) -> (u64, u64) {
        let divider = u64::from(self.dac_rate & DAC_RATE_MASK) + 1;
        (video_clock.0, video_clock.1 * divider)
    }

    /// Reads a register by its index. Every register except the status reads
    /// as the bytes left of the playing buffer.
    #[must_use]
    pub const fn read(&self, index: u32) -> u32 {
        if index & 7 != Register::Status as u32 {
            return self.length[0];
        }
        let mut value = 0;
        if self.count == 2 {
            value |= status::FULL;
        }
        if self.count != 0 {
            value |= status::BUSY;
        }
        if self.dma_enable {
            value |= status::ENABLED;
        }
        value
    }

    /// Writes a register by its index. A write of the length queues a
    /// buffer; a write of the status acknowledges the interrupt.
    ///
    /// A length written while two buffers are held, and a length of zero,
    /// are dropped here: U-5157.
    pub fn write(&mut self, index: u32, value: u32) -> Interrupt {
        // The address register belongs to the slot that the next length
        // write fills.
        let slot = usize::from(self.count.min(1));
        match index & 7 {
            0 if self.count < 2 => self.address[slot] = value & ADDRESS_MASK,
            1 if self.count < 2 && value & LENGTH_MASK != 0 => {
                self.length[slot] = value & LENGTH_MASK;
                self.count += 1;
                if self.count == 1 {
                    return self.start();
                }
            }
            2 => self.dma_enable = value & 1 != 0,
            3 => return Interrupt::Clear,
            4 => self.dac_rate = value & DAC_RATE_MASK,
            5 => self.bit_rate = value & BIT_RATE_MASK,
            _ => {}
        }
        Interrupt::Unchanged
    }

    /// The buffer in slot 0 starts: the late carry reaches its address and
    /// the interrupt is raised (quirk 4 of the crate header).
    const fn start(&mut self) -> Interrupt {
        if self.carry {
            self.carry = false;
            self.address[0] = self.address[0].wrapping_add(0x2000) & ADDRESS_MASK;
        }
        Interrupt::Raise
    }

    /// Reads the next two stereo samples from main memory, left channel in
    /// the upper half of each word. Returns `None` when nothing plays.
    ///
    /// The address counter has a low part of 13 bits, and its carry reaches
    /// the upper part one transfer late. Inside a buffer nobody sees that. A
    /// buffer whose last byte is the last of an 8 KiB block leaves the carry
    /// to the next buffer, which then plays from `0x2000` bytes further on.
    pub fn fetch(&mut self, ram: &mut impl Ram) -> Option<([u32; 2], Interrupt)> {
        if self.count == 0 || !self.dma_enable {
            return None;
        }
        let mut bytes = [[0; 4]; 2];
        ram.read(self.address[0], bytes.as_flattened_mut());
        self.address[0] = self.address[0].wrapping_add(FETCH_BYTES) & ADDRESS_MASK;
        self.length[0] = self.length[0].saturating_sub(FETCH_BYTES);
        let mut interrupt = Interrupt::Unchanged;
        if self.length[0] == 0 {
            self.carry = self.address[0].trailing_zeros() >= 13;
            self.count -= 1;
            if self.count == 1 {
                self.address[0] = self.address[1];
                self.length[0] = self.length[1];
                interrupt = self.start();
            }
        }
        Some((bytes.map(u32::from_be_bytes), interrupt))
    }
}

pod_struct!(Ai {
    1 => address: [u32; 2], 2 => length: [u32; 2], 3 => count: u8, 4 => dma_enable: bool,
    5 => dac_rate: u32, 6 => bit_rate: u32, 7 => carry: bool,
});
