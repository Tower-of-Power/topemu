// SPDX-License-Identifier: MPL-2.0
//! Game Boy Advance stock BIOS identity (ADR-0034, firmware slot `gba-bios`).
//!
//! Only the exact catalogued dump is offered. The inventory stores hashes
//! only and identifies the file independently of its name. A machine never
//! needs it: the project's open BIOS is the default when the slot is empty.
//!
//! # References
//!
//! 1. `crates/top-core/src/gba/firmware.rs` (`STOCK_BIOS_SHA256`,
//!    `resolve_gba_firmware`).
//! 2. `docs/compatibility/gba-oracle.md` (stock BIOS SHA-1).

use super::{Known, Slot};

/// Firmware slot and Settings key of the stock BIOS.
pub const GBA_BIOS_ID: &str = "gba-bios";
/// Length of the stock BIOS.
pub const BIOS_LEN: u64 = 0x4000;
/// SHA-1 of the approved stock dump.
pub const STOCK_BIOS_SHA1: &str = "300c20df6731a33952ded8c436f7f186d25d3492";

const STOCK: Known = Known {
    slot: Slot::GbaBios,
    sha1: STOCK_BIOS_SHA1,
    revision: "Stock",
    cd: None,
};

pub(super) fn identify(size: u64, sha1: &str) -> Option<Known> {
    (size == BIOS_LEN && sha1 == STOCK.sha1).then_some(STOCK)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::firmware::{Dump, Folder};

    #[test]
    fn gba_bios_slot_accepts_only_the_catalogued_dump() {
        assert_eq!(Slot::GbaBios.key(), "gba-bios");
        assert_eq!(Slot::GbaBios.size(), 16_384);
        let known = identify(16_384, "300c20df6731a33952ded8c436f7f186d25d3492").unwrap();
        assert_eq!(known.slot, Slot::GbaBios);
        assert!(identify(16_383, STOCK_BIOS_SHA1).is_none());
        assert!(identify(16_384, &"0".repeat(40)).is_none());
        let unknown = Dump::identify("gba_bios.bin".into(), &[0; 16_384], &[]);
        assert!(unknown.validate_slot(Slot::GbaBios).is_err());
        let folder = Folder {
            dumps: vec![unknown],
        };
        assert!(folder.detected(Slot::GbaBios).is_none());
        assert_eq!(folder.candidates(Slot::GbaBios).count(), 0);
    }
}
