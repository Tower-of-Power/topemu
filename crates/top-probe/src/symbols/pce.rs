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
