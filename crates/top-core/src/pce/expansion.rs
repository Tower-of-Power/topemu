// SPDX-License-Identifier: MPL-2.0
//! Expansion routing. The blank profile has no installed expansion.

use top_bus::arbitration::DmaChannel;

use super::decode::{PortRead, PortWrite};

/// Expansion-owned page and I/O claims arrive here, including when absent.
pub(super) enum Expansion {
    Absent,
}

impl Expansion {
    pub const fn present(&self) -> bool {
        match self {
            Self::Absent => false,
        }
    }

    pub const fn irq_level(&self) -> bool {
        match self {
            Self::Absent => false,
        }
    }

    pub const fn next_edge(&self) -> Option<u64> {
        match self {
            Self::Absent => None,
        }
    }

    pub fn service(&mut self, _at: u64) {
        match self {
            Self::Absent => {}
        }
    }

    pub const fn dma_edge(&self, _channel: DmaChannel<super::cd::Channel>) -> Option<u64> {
        match self {
            Self::Absent => None,
        }
    }

    pub const fn claims_slot_page(&self, _address: u32) -> bool {
        match self {
            Self::Absent => false,
        }
    }

    pub fn service_dma(&mut self, _channel: DmaChannel<super::cd::Channel>, _at: u64) {
        match self {
            Self::Absent => {}
        }
    }

    pub const fn peek(&self, _address: u32) -> PortRead {
        match self {
            Self::Absent => PortRead::OPEN,
        }
    }

    pub fn read(&mut self, address: u32) -> PortRead {
        self.peek(address)
    }

    pub fn write(&mut self, _address: u32, _data: u8) -> PortWrite {
        match self {
            Self::Absent => PortWrite::IGNORED,
        }
    }

    pub fn reset(&mut self, _at: u64) {
        match self {
            Self::Absent => {}
        }
    }
}
