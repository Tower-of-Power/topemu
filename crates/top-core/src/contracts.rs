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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Composition, Counters, MAX_MASTERS, TableKind};

    #[test]
    fn md_table_fingerprints_are_stable() {
        for (kind, expected) in [
            (TableKind::Fast, 0x0d9f_3183_c3f4_ab3f),
            (TableKind::Exact, 0x7eb0_aa0c_b9b6_23fa),
            (TableKind::Audit, 0xb3b3_52d1_33fb_4256),
        ] {
            assert_eq!(crate::Md::table(kind).fingerprint(), expected);
        }
    }

    #[test]
    fn x32_master_ids_and_audit_streams_use_the_declared_resources() {
        assert_eq!(
            [
                MasterSlot::MasterSh2,
                MasterSlot::SlaveSh2,
                MasterSlot::MasterDmac,
                MasterSlot::SlaveDmac,
            ]
            .map(MasterSlot::default_rank),
            [3, 4, 5, 6]
        );
        assert_eq!(Storage::Residue as u16, 0x108);
        assert_eq!(Storage::Cartridge.resource(), Resource::Main);
        for (i, (storage, resource)) in [
            (Storage::X32Cartridge, Resource::Cartridge),
            (Storage::X32CartridgeSave, Resource::CartridgeSave),
            (Storage::X32AdapterControl, Resource::AdapterControl),
            (Storage::X32Comm, Resource::Comm),
            (Storage::X32Dreq, Resource::Dreq),
            (Storage::X32AdapterLines, Resource::AdapterLines),
            (Storage::X32Sdram, Resource::Sdram),
            (Storage::X32VdpRegisters, Resource::X32VdpRegisters),
            (Storage::X32Cram, Resource::X32Cram),
            (Storage::X32DrawPage, Resource::X32DrawPage),
            (Storage::X32DisplayPage, Resource::X32DisplayPage),
            (Storage::X32Pwm, Resource::Pwm),
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(usize::from(storage as u16), 0x109 + i);
            assert_eq!(storage.resource(), resource);
        }
    }

    #[test]
    fn tables_cover_seven_masters_and_two_arbiter_levels() {
        const EXACT: ResourceTable = ResourceTable::exact::<7, { Resource::COUNT }>(|seed| seed);
        const PAIR: u8 = (1 << MasterSlot::MasterSh2 as u8)
            | (1 << MasterSlot::SlaveSh2 as u8)
            | (1 << MasterSlot::MasterDmac as u8)
            | (1 << MasterSlot::SlaveDmac as u8);
        const CART: u8 = PAIR | 0b0000_0111;
        const REQUIREMENTS: [(Resource, u8); 4] = [
            (Resource::Main, 0b0000_0111),
            (Resource::PairBus, PAIR),
            (Resource::Cartridge, CART),
            (Resource::Dreq, PAIR | 1),
        ];
        const DECLARED: [u8; Resource::COUNT] = {
            let mut rows = [0; Resource::COUNT];
            let mut i = 0;
            while i < REQUIREMENTS.len() {
                let (resource, required) = REQUIREMENTS[i];
                rows[resource as usize] = required;
                i += 1;
            }
            rows
        };
        const FAST: ResourceTable = ResourceTable {
            touchers: &DECLARED,
            influencers: [CART; MAX_MASTERS],
            global: false,
            ..EXACT
        };
        const fn omit(resource: Resource, master: u8) -> [u8; Resource::COUNT] {
            let mut rows = DECLARED;
            rows[resource as usize] &= !(1 << master);
            rows
        }

        assert!(EXACT.closed(7) && EXACT.covers(&REQUIREMENTS));
        assert!(FAST.closed(7) && FAST.covers(&REQUIREMENTS));

        for touchers in [
            &const { omit(Resource::PairBus, MasterSlot::MasterSh2 as u8) },
            &const { omit(Resource::Cartridge, MasterSlot::MasterSh2 as u8) },
            &const { omit(Resource::Dreq, MasterSlot::MasterDmac as u8) },
        ] {
            let missing = ResourceTable { touchers, ..FAST };
            assert!(missing.closed(7));
            assert!(!missing.covers(&REQUIREMENTS));
        }
        let mut missing_influencer = FAST;
        missing_influencer.influencers[3] &= !(1 << 5);
        assert!(!missing_influencer.closed(7));
        // Master 7 is not installed, and no touch set names it.
        let mut absent_influencer = FAST;
        absent_influencer.influencers[0] |= 1 << 7;
        assert!(!absent_influencer.closed(7));
        assert!(!FAST.closed(6));
        assert!(!FAST.closed(9));

        let mut counters = Counters::default();
        for (i, counter) in counters.masters.iter_mut().take(7).enumerate() {
            counter.steps = i as u64 + 1;
        }
        counters.buses[ArbiterId::Pair as usize].grants = 1;
        counters.buses[ArbiterId::Cartridge as usize].waits = 1;
        assert_eq!(counters.masters.map(|m| m.steps), [1, 2, 3, 4, 5, 6, 7, 0]);
        assert_eq!(counters.buses.map(|b| b.grants), [0, 0, 1, 0, 0, 0]);
        assert_eq!(counters.buses.map(|b| b.waits), [0, 0, 0, 1, 0, 0]);
    }
}
