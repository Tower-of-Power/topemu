// SPDX-License-Identifier: MPL-2.0
//! HuCard slot and linear aliases. See board specification note 6.

use alloc::boxed::Box;

use top_state::{MemId, Pod};

use super::decode::PortWrite;

use super::profile::PceLinear;

pub(super) const PATH: [u8; 4] = *b"CARD";
pub(super) const CHUNK: [u8; 4] = *b"PCCA";
pub(super) const ROM: MemId = MemId { path: PATH, key: 0 };
pub(super) const PAGE: usize = 0x2000;

#[derive(Clone, Copy, Debug, Default, Pod)]
pub(super) struct CardState {
    #[id(1)]
    pub linear: u8,
}

pub(super) enum SlotCard {
    Linear { bytes: Box<[u8]>, wiring: PceLinear },
}

impl SlotCard {
    pub fn linear(bytes: &[u8], wiring: PceLinear) -> Option<Self> {
        if bytes.is_empty()
            || bytes.len() % PAGE != 0
            || bytes.len() > 0x10_0000
            || (wiring == PceLinear::Flat512K && bytes.len() != 0x8_0000)
        {
            return None;
        }
        Some(Self::Linear {
            bytes: Box::from(bytes),
            wiring,
        })
    }

    pub fn peek(&self, address: usize) -> (u8, usize) {
        match self {
            Self::Linear { bytes, wiring } => {
                let index = match (bytes.len(), address >= 0x8_0000, wiring) {
                    (0x6_0000, false, _) => address % 0x4_0000,
                    (0x6_0000, true, _) => 0x4_0000 + address % 0x2_0000,
                    (0x8_0000, true, PceLinear::Split) => 0x4_0000 + address % 0x4_0000,
                    (0xc_0000, true, _) => 0x8_0000 + address % 0x4_0000,
                    (len, _, _) => address % len,
                };
                (bytes[index], index)
            }
        }
    }

    pub const fn write(&mut self, _address: usize, _data: u8) -> PortWrite {
        match self {
            Self::Linear { .. } => PortWrite::IGNORED,
        }
    }

    pub fn reset(&mut self) {
        match self {
            Self::Linear { .. } => {}
        }
    }

    pub fn bytes(&self) -> &[u8] {
        match self {
            Self::Linear { bytes, .. } => bytes,
        }
    }

    pub fn save(&self) -> CardState {
        match self {
            Self::Linear { wiring, .. } => CardState {
                linear: *wiring as u8,
            },
        }
    }
}
