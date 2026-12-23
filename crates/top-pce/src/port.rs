// SPDX-License-Identifier: MPL-2.0
//! What a device returns to the console bus for one access.

use top_bus::pce_observe::StorageByte;
use top_cart::pce::card::{CardRead, CardWrite};
use top_huc6280::Read;

#[derive(Clone, Copy)]
pub struct PortRead {
    pub value: Read,
    pub storage: Option<StorageByte>,
}

impl PortRead {
    pub const OPEN: Self = Self {
        value: Read::OpenBus(0xff),
        storage: None,
    };

    pub const fn driven(value: u8) -> Self {
        Self {
            value: Read::Driven(value),
            storage: None,
        }
    }

    pub const fn stored(value: u8, storage: StorageByte) -> Self {
        Self {
            value: Read::Driven(value),
            storage: Some(storage),
        }
    }
}

#[derive(Clone, Copy)]
pub struct PortWrite {
    pub storage: Option<StorageByte>,
    pub pins: Option<u8>,
}

impl PortWrite {
    pub const IGNORED: Self = Self {
        storage: None,
        pins: None,
    };
}

impl From<CardRead> for PortRead {
    fn from(read: CardRead) -> Self {
        Self {
            value: read.value.map_or(Self::OPEN.value, Read::Driven),
            storage: read.storage,
        }
    }
}

impl From<CardWrite> for PortWrite {
    fn from(write: CardWrite) -> Self {
        Self {
            storage: write.storage,
            pins: None,
        }
    }
}
