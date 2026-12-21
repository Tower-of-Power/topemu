// SPDX-License-Identifier: MPL-2.0
//! Noise timer and feedback shift register (S-NES-APU §3).

use top_state::Pod;

use crate::{NesApuRevision, pulse::Envelope};

const NTSC_PERIODS: [u16; 16] = [
    2, 4, 8, 16, 32, 48, 64, 80, 101, 127, 190, 254, 381, 508, 1017, 2034,
];
const PAL_PERIODS: [u16; 16] = [
    2, 4, 7, 15, 30, 44, 59, 74, 94, 118, 177, 236, 354, 472, 945, 1889,
];

pub(crate) fn period(revision: NesApuRevision, index: u8) -> u16 {
    if revision == NesApuRevision::Rp2a03Rev0 && index == 15 {
        1023
    } else if revision.pal() {
        PAL_PERIODS[usize::from(index)]
    } else {
        NTSC_PERIODS[usize::from(index)]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub(crate) struct Noise {
    #[id(1)]
    pub(crate) envelope: Envelope,
    #[id(2)]
    pub(crate) lfsr: u16,
    #[id(3)]
    pub(crate) timer: u16,
    #[id(4)]
    pub(crate) control: u8,
}

impl Noise {
    pub(crate) const fn cold() -> Self {
        Self {
            envelope: Envelope::cold(),
            lfsr: 1,
            timer: 2,
            control: 0,
        }
    }

    pub(crate) fn tick(&mut self, revision: NesApuRevision) {
        self.timer -= 1;
        if self.timer == 0 {
            self.timer = period(revision, self.control & 15);
            let tap = if self.control & 0x80 != 0 && revision != NesApuRevision::Rp2a03Rev0 {
                6
            } else {
                1
            };
            let feedback = (self.lfsr ^ (self.lfsr >> tap)) & 1;
            self.lfsr = (self.lfsr >> 1) | (feedback << 14);
        }
    }

    pub(crate) const fn output(self, length: u8) -> u8 {
        if length == 0 || self.lfsr & 1 != 0 {
            0
        } else {
            self.envelope.volume()
        }
    }

    pub(crate) fn valid(self, revision: NesApuRevision) -> bool {
        self.envelope.valid()
            && (1..=0x7fff).contains(&self.lfsr)
            && (1..=period(revision, 15)).contains(&self.timer)
            && self.control & 0x70 == 0
            && self.envelope.control & 0xc0 == 0
    }
}
