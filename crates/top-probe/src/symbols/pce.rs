// SPDX-License-Identifier: MPL-2.0
//! Native Arcade Card memory view labels.

/// Linear DRAM offsets, independent of the four address generators.
pub const ARCADE_RAM: &str = "Arcade Card RAM";
/// Offsets from the Arcade Card register aperture at physical $1FFA00.
pub const ARCADE_PORTS: &str = "Arcade Card ports";

/// Canonical byte key for PCE symbols, code/data coverage, and writer lookup.
/// Mirrored bus addresses share a key. Mapper windows share it only when their
/// backing bytes match.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct StorageAddress {
    pub store: top_core::MemId,
    pub offset: u32,
}

impl From<top_core::pce::StorageByte> for StorageAddress {
    fn from(byte: top_core::pce::StorageByte) -> Self {
        Self {
            store: byte.id,
            offset: byte.offset,
        }
    }
}

/// Qualify a recorded opcode's MPR bank with its SF2 backing chunk when
/// the card window is banked. The low byte stays the physical MPR bank.
/// The high byte is zero for the default backing, or one plus the
/// normalized 512 KiB chunk index for another backing. Mirrored latch
/// values that select the same bytes therefore share a qualification.
#[must_use]
pub fn qualified_bank(
    physical: u32,
    sf2_rom: Option<top_core::MemId>,
    storage: Option<top_core::pce::StorageByte>,
) -> u16 {
    let bank = top_core::pce::PceBankAddress::from_physical(physical)
        .map_or(0, |address| u16::from(address.bank()));
    if (0x40..=0x7f).contains(&bank)
        && let Some(byte) = storage
        && Some(byte.id) == sf2_rom
        && byte.offset != physical
        && let Ok(chunk) = u16::try_from(byte.offset / 0x8_0000)
    {
        return bank | ((chunk + 1) << 8);
    }
    bank
}

#[cfg(test)]
mod coverage_bank_tests {
    use super::*;
    use top_core::{MemId, pce::StorageByte};

    #[test]
    fn sf2_backing_chunks_qualify_the_same_mpr_bank_separately() {
        let store = MemId {
            path: *b"CARD",
            key: 0,
        };
        let byte = |offset| {
            Some(StorageByte {
                id: store,
                offset,
                lane: 0,
            })
        };
        assert_eq!(qualified_bank(0x8_0123, Some(store), byte(0x8_0123)), 0x40);
        assert_eq!(
            qualified_bank(0x8_0123, Some(store), byte(0x00_0123)),
            0x140
        );
        assert_eq!(
            qualified_bank(0x8_0123, Some(store), byte(0x10_0123)),
            0x340
        );
        assert_eq!(qualified_bank(0x8_0123, None, byte(0x10_0123)), 0x40);
    }
}
