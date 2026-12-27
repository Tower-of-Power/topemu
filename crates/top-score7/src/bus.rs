// SPDX-License-Identifier: MPL-2.0
//! Word bus, with a mask of the electrically active data bits.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Fetch,
    Load,
    Store,
}

/// Address of the virtual byte being accessed. The bus operates on the
/// containing **aligned** word, with little-endian lanes in place.
/// On a line fill each beat has its own address.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Request {
    pub address: u32,
    pub kind: Kind,
    pub mask: u32,
    pub data: u32,
}

impl Request {
    pub(crate) fn read(address: u32, kind: Kind) -> Self {
        Self {
            address,
            kind,
            mask: u32::MAX,
            data: 0,
        }
    }

    /// Aligned physical address after fixed translation.
    #[must_use]
    pub fn physical(self) -> u32 {
        match self.address {
            0x8000_0000..=0xbfff_ffff => self.address & 0x1fff_fffc,
            _ => self.address & !3,
        }
    }

    #[must_use]
    pub fn cached(self) -> bool {
        !matches!(self.address, 0x8000_0000..=0x9fff_ffff | 0xff00_0000..)
    }

    /// Apply just the driven lanes to a latched word.
    #[must_use]
    pub fn merge(self, old: u32) -> u32 {
        (old & !self.mask) | (self.data & self.mask)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    /// No effect. Hold this request unchanged.
    Wait,
    /// Rejected by the target, with no side effects.
    Error,
    /// Exactly one committed effect. Read data in its original lanes.
    Ready(u32),
}

pub trait Bus {
    fn transfer(&mut self, request: Request) -> Reply;
}
