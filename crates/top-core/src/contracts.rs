// SPDX-License-Identifier: MPL-2.0
//! Historical resource, master, arbiter and storage identifiers.
//!
//! The kernel works with plain numbers. These enums name the numbers that the
//! boards built before a family could own its declarations share. Their values
//! are part of application streams, table fingerprints and counter layouts:
//! never renumber them. A new family declares its own identifiers instead of
//! adding variants here.

use crate::exec::{GLOBAL_ROW, MAX_ARBITERS, MAX_RESOURCES, ResourceTable, StorageId};

/// Resource IDs are also the IDs used in application streams.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Resource {
    Main,
    Sound,
    Bridge,
    Board,
    Vdp,
    Global,
    PairBus,
    Sdram,
    Cartridge,
    CartridgeSave,
    AdapterControl,
    Comm,
    Dreq,
    AdapterLines,
    X32VdpRegisters,
    X32Cram,
    X32DrawPage,
    X32DisplayPage,
    Pwm,
    MasterSh2Private,
    SlaveSh2Private,
    CdPrgRam,
    CdWordRam,
    CdSubBus,
}

impl Resource {
    pub(crate) const COUNT: usize = Self::SlaveSh2Private as usize + 1;
}

/// Global master IDs for the Mega Drive and cartridge 32X compositions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum MasterSlot {
    M68000 = 0,
    Z80 = 1,
    MdVdpDma = 2,
    MasterSh2 = 3,
    SlaveSh2 = 4,
    MasterDmac = 5,
    SlaveDmac = 6,
}

impl MasterSlot {
    #[must_use]
    pub const fn default_rank(self) -> u8 {
        self as u8
    }
}

/// Counter slots for independent arbiters. The first two match the MD buses.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum ArbiterId {
    Main,
    Sound,
    Pair,
    Cartridge,
    GgSeatA,
    GgSeatB,
}

// The kernel's limits must hold every historical identifier.
const _: () = {
    assert!(ArbiterId::GgSeatB as usize + 1 == MAX_ARBITERS);
    assert!(Resource::Global as u8 == GLOBAL_ROW);
    assert!(Resource::CdSubBus as usize + 1 == MAX_RESOURCES);
};

/// Storage-level application streams start at 0x100 in Audit mode.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u16)]
pub enum Storage {
    Cartridge = 0x100,
    TmssRom,
    WorkRam,
    SoundRam,
    Bank,
    BusControl,
    BoardLatches,
    VdpPort,
    Residue,
    X32Cartridge,
    X32CartridgeSave,
    X32AdapterControl,
    X32Comm,
    X32Dreq,
    X32AdapterLines,
    X32Sdram,
    X32VdpRegisters,
    X32Cram,
    X32DrawPage,
    X32DisplayPage,
    X32Pwm,
    X32Sh2Io,
    X32OpenBus,
    X32BootRom,
    CdPrgRam,
    CdRegisters,
    CdWordRam,
    CdWaveRam,
}

impl Storage {
    pub(crate) const fn resource(self) -> Resource {
        match self {
            Self::Cartridge | Self::TmssRom | Self::WorkRam | Self::Residue => Resource::Main,
            Self::SoundRam => Resource::Sound,
            Self::VdpPort => Resource::Vdp,
            Self::Bank | Self::BusControl | Self::BoardLatches => Resource::Board,
            Self::CdWaveRam => Resource::CdSubBus,
            Self::CdWordRam => Resource::CdWordRam,
            Self::CdPrgRam => Resource::CdPrgRam,
            Self::X32Cartridge => Resource::Cartridge,
            Self::X32CartridgeSave => Resource::CartridgeSave,
            Self::CdRegisters | Self::X32AdapterControl => Resource::AdapterControl,
            Self::X32Comm => Resource::Comm,
            Self::X32Dreq => Resource::Dreq,
            Self::X32AdapterLines => Resource::AdapterLines,
            Self::X32Sdram => Resource::Sdram,
            Self::X32VdpRegisters => Resource::X32VdpRegisters,
            Self::X32Cram => Resource::X32Cram,
            Self::X32DrawPage => Resource::X32DrawPage,
            Self::X32DisplayPage => Resource::X32DisplayPage,
            Self::X32Pwm => Resource::Pwm,
            Self::X32Sh2Io | Self::X32BootRom | Self::X32OpenBus => Resource::PairBus,
        }
    }
}

impl From<Storage> for StorageId {
    fn from(storage: Storage) -> Self {
        Self {
            stream: storage as u16,
            resource: storage.resource() as u8,
        }
    }
}

impl ResourceTable {
    /// Mask of masters touching this resource, or zero for an absent row.
    #[inline]
    #[must_use]
    pub const fn touchers(&self, resource: Resource) -> u8 {
        self.row(resource as u8)
    }

    /// Check independent route and device declarations against the table.
    /// Include each arbiter on a route as its own requirement.
    #[must_use]
    pub const fn covers(&self, requirements: &[(Resource, u8)]) -> bool {
        let mut i = 0;
        while i < requirements.len() {
            let (resource, required) = requirements[i];
            if required & !self.touchers(resource) != 0 {
                return false;
            }
            i += 1;
        }
        true
    }
}
