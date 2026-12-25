// SPDX-License-Identifier: MPL-2.0
//! Channel logic that the Ricoh RF5C164 and RF5C68 share: the register file
//! and the walk of the eight channels through wave RAM.
//!
//! Each chip keeps its own state type, output stage and bus. The two differ
//! here in the constants of [`Model`] only; the sources of each are in the
//! modules [`crate::rf5c164`] and [`crate::rf5c68`].

use top_state::pod_struct;

pub const WAVE_BYTES: usize = 0x10000;
/// Fraction bits of a wave address.
const FRACTION: u32 = 11;
pub const ADDRESS_MASK: u32 = (1 << 27) - 1;
/// Address bits inside a 4 KiB block of wave RAM.
const BLOCK: u32 = 12 + FRACTION;

/// What differs between the chips. The compiler resolves it for each chip.
pub trait Model {
    /// A jump to the loop address steps in the same frame. Otherwise it takes
    /// the place of the step.
    const JUMP_STEPS: bool;
    /// A stopped chip holds each channel at its start. Otherwise it keeps the
    /// addresses.
    const STOP_REWINDS: bool;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Channel {
    /// Envelope.
    pub env: u8,
    /// Pan: left in the low nibble, right in the high one.
    pub pan: u8,
    /// Address step.
    pub fd: u16,
    /// Loop address.
    pub ls: u16,
    /// Start page.
    pub st: u8,
    /// Wave address, 16.11 fixed point.
    pub addr: u32,
}
pod_struct!(Channel {1=>env:u8,2=>pan:u8,3=>fd:u16,4=>ls:u16,5=>st:u8,6=>addr:u32});

impl Channel {
    const fn rewind(&mut self) {
        self.addr = (self.st as u32) << (8 + FRACTION);
    }

    /// Go one step on. `left` gets the number of the block if the step ends in
    /// another one.
    fn step(&mut self, left: impl FnOnce(u32)) {
        let from = self.addr;
        self.addr = (from + u32::from(self.fd)) & ADDRESS_MASK;
        if (from ^ self.addr) >> BLOCK != 0 {
            left(from >> BLOCK);
        }
    }
}

/// The part of a chip's state that this module works on.
pub struct Voices<'a> {
    pub channels: &'a mut [Channel; 8],
    pub on: &'a mut bool,
    /// Bank of the wave window.
    pub bank: &'a mut u8,
    /// Channel behind the registers 0 to 6.
    pub selected: &'a mut u8,
    /// One bit for each silent channel.
    pub off: &'a mut u8,
}

impl Voices<'_> {
    /// Step every sounding channel by one frame. `voice` gets the number of the
    /// channel, its registers and its sample, unless the loop address holds a
    /// marker too. `left` gets the number of each 4 KiB block that a channel
    /// leaves by a step, or by a marker on the last byte of the block. Returns
    /// the count of wave RAM reads.
    #[inline]
    pub fn frame<M: Model>(
        &mut self,
        wave: &[u8],
        mut voice: impl FnMut(usize, &Channel, u8),
        mut left: impl FnMut(u32),
    ) -> u8 {
        let mut fetches = 0;
        if !*self.on {
            return fetches;
        }
        let off = *self.off;
        for (n, c) in self.channels.iter_mut().enumerate() {
            if off & (1 << n) != 0 {
                continue;
            }
            let mut sample = wave[(c.addr >> FRACTION) as usize];
            fetches += 1;
            if sample == 0xff {
                if (c.addr >> FRACTION) & 0xfff == 0xfff {
                    left(c.addr >> BLOCK);
                }
                c.addr = u32::from(c.ls) << FRACTION;
                sample = wave[usize::from(c.ls)];
                fetches += 1;
                if M::JUMP_STEPS && sample != 0xff {
                    c.step(&mut left);
                }
            } else {
                c.step(&mut left);
            }
            if sample != 0xff {
                voice(n, c, sample);
            }
        }
        fetches
    }

    /// Write one of the registers 0 to 8.
    pub fn write_register<M: Model>(&mut self, register: usize, value: u8) {
        let held = M::STOP_REWINDS && !*self.on;
        let n = usize::from(*self.selected);
        let c = &mut self.channels[n];
        match register {
            0 => c.env = value,
            1 => c.pan = value,
            2 => c.fd = (c.fd & 0xff00) | u16::from(value),
            3 => c.fd = (c.fd & 0x00ff) | (u16::from(value) << 8),
            4 => c.ls = (c.ls & 0xff00) | u16::from(value),
            5 => c.ls = (c.ls & 0x00ff) | (u16::from(value) << 8),
            6 => {
                c.st = value;
                if held || *self.off & (1 << n) != 0 {
                    c.rewind();
                }
            }
            7 => {
                *self.on = value & 0x80 != 0;
                if M::STOP_REWINDS && !*self.on {
                    self.channels.iter_mut().for_each(Channel::rewind);
                }
                if value & 0x40 != 0 {
                    *self.selected = value & 7;
                } else {
                    *self.bank = value & 15;
                }
            }
            8 => {
                *self.off = value;
                for (n, c) in self.channels.iter_mut().enumerate() {
                    if held || value & (1 << n) != 0 {
                        c.rewind();
                    }
                }
            }
            _ => {}
        }
    }
}
