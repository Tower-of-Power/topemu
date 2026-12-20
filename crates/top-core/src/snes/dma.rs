// SPDX-License-Identifier: MPL-2.0
//! General DMA phases and channel registers (board §3.1–3.2).

use top_state::{pod_enum, pod_struct};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Phase {
    #[default]
    Idle,
    Align,
    Global,
    Channel,
    Read,
    Write,
    Release,
}
pod_enum!(Phase: u8 { Idle = 0, Align = 1, Global = 2, Channel = 3, Read = 4, Write = 5, Release = 6 });

#[derive(Clone, Copy)]
pub(super) struct Dma {
    channels: [[u8; 12]; 8],
    pub(super) mask: u8,
    pub(super) phase: Phase,
    pub(super) clocks: u8,
    pub(super) elapsed: u32,
    pub(super) speed: u8,
    pub(super) data: u8,
    index: u8,
}

pod_struct!(Dma {
    1 => channels: [[u8; 12]; 8], 2 => mask: u8, 3 => phase: Phase,
    4 => clocks: u8, 5 => elapsed: u32, 6 => speed: u8, 7 => data: u8, 8 => index: u8,
});

impl Default for Dma {
    fn default() -> Self {
        Self {
            channels: [[0xff; 12]; 8],
            mask: 0,
            phase: Phase::Idle,
            clocks: 0,
            elapsed: 0,
            speed: 6,
            data: 0,
            index: 0,
        }
    }
}

impl Dma {
    pub(super) fn valid(self) -> bool {
        self.index < 4
            && self.elapsed <= 4_194_400
            && matches!(self.speed, 6 | 8 | 12)
            && self.clocks <= 12
            && (self.phase == Phase::Idle || self.clocks > 0)
            && (self.mask != 0 || matches!(self.phase, Phase::Idle | Phase::Release))
    }

    pub(super) fn reset(&mut self) {
        *self = Self {
            channels: self.channels,
            ..Self::default()
        };
    }

    fn register(address: u16) -> Option<(usize, usize)> {
        let reg = address & 0x0f;
        let channel = usize::from((address >> 4) & 7);
        match reg {
            0..=11 => Some((channel, usize::from(reg))),
            15 => Some((channel, 11)),
            _ => None,
        }
    }

    pub(super) fn peek(&self, address: u16, mdr: u8) -> u8 {
        Self::register(address).map_or(mdr, |(ch, reg)| self.channels[ch][reg])
    }

    pub(super) fn write(&mut self, address: u16, value: u8) {
        if let Some((ch, reg)) = Self::register(address) {
            self.channels[ch][reg] = value;
        }
    }

    pub(super) fn arm(&mut self, mask: u8) {
        self.mask = mask;
    }

    pub(super) fn start(&mut self, now: u64, speed: u8) {
        self.phase = Phase::Align;
        self.clocks = 8 - now.to_le_bytes()[0] % 8;
        self.elapsed = 0;
        self.speed = speed;
    }

    fn channel(self) -> usize {
        usize::from(self.mask.trailing_zeros().to_le_bytes()[0])
    }

    pub(super) fn addresses(self) -> (u32, u32, bool) {
        const PATTERNS: [[u8; 4]; 8] = [
            [0, 0, 0, 0],
            [0, 1, 0, 1],
            [0, 0, 0, 0],
            [0, 0, 1, 1],
            [0, 1, 2, 3],
            [0, 1, 0, 1],
            [0, 0, 0, 0],
            [0, 0, 1, 1],
        ];
        let ch = &self.channels[self.channel()];
        let pattern = PATTERNS[usize::from(ch[0] & 7)][usize::from(self.index)];
        let a = u32::from_le_bytes([ch[2], ch[3], ch[4], 0]);
        let b = u32::from(0x2100 | u16::from(ch[1].wrapping_add(pattern)));
        (a, b, ch[0] & 0x80 != 0)
    }

    pub(super) fn advance(&mut self) -> bool {
        self.elapsed += 1;
        self.clocks -= 1;
        self.clocks == 0
    }

    pub(super) fn schedule(&mut self, phase: Phase, clocks: u8) {
        self.phase = phase;
        self.clocks = clocks;
    }

    pub(super) fn finish_byte(&mut self) {
        let channel = self.channel();
        let ch = &mut self.channels[channel];
        if ch[0] & 8 == 0 {
            let address = u16::from_le_bytes([ch[2], ch[3]]);
            let address = if ch[0] & 0x10 == 0 {
                address.wrapping_add(1)
            } else {
                address.wrapping_sub(1)
            };
            [ch[2], ch[3]] = address.to_le_bytes();
        }
        let count = u16::from_le_bytes([ch[5], ch[6]]).wrapping_sub(1);
        [ch[5], ch[6]] = count.to_le_bytes();
        if count == 0 {
            self.mask &= !(1 << channel);
            self.index = 0;
            if self.mask == 0 {
                let modulo = (self.elapsed % u32::from(self.speed)).to_le_bytes()[0];
                self.schedule(Phase::Release, self.speed - modulo);
            } else {
                self.schedule(Phase::Channel, 8);
            }
        } else {
            self.index = (self.index + 1) & 3;
            self.schedule(Phase::Read, 4);
        }
    }
}
