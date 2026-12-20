// SPDX-License-Identifier: MPL-2.0
//! SNES / Super Famicom stock S-SMP IPL boot ROM identity
//! (`corpus/firmware/snes-inventory.toml`, ADR-0028 §7).
//!
//! Only digest and length metadata live here; never commit firmware bytes.
//! Ordinary Play uses the built-in open IPL by default. Supplying the verified
//! 64-byte Sony S-SMP IPL dump enables Stock IPL (required for Hardcore,
//! Ranked, and Verify claims).

use super::{Known, Slot};

/// Inventory role ID from `corpus/firmware/snes-inventory.toml`.
pub const STOCK_IPL_ID: &str = "snes-smp-ipl";
/// Exact stored byte length of the stock Sony S-SMP IPL ROM.
pub const STOCK_IPL_LEN: u64 = 64;
/// Verified SHA-1 digest of the canonical 64-byte S-SMP IPL ROM.
pub const STOCK_IPL_SHA1: &str = "97e352553e94242ae823547cd853eecda55c20f0";
/// Verified SHA-256 digest of the canonical 64-byte S-SMP IPL ROM.
pub const STOCK_IPL_SHA256: &str =
    "c95f88b299030d5afa55b1031e2b5ef2dff650c4b4e6bb6f8b1359436521278f";

const STOCK_IPL: Known = Known {
    slot: Slot::SnesIpl,
    sha1: STOCK_IPL_SHA1,
    revision: "Sony S-SMP IPL boot ROM",
    cd: None,
};

pub(super) fn identify(size: u64, sha1: &str, sha256: &str) -> Option<Known> {
    (size == STOCK_IPL_LEN && sha1 == STOCK_IPL_SHA1 && sha256 == STOCK_IPL_SHA256)
        .then_some(STOCK_IPL)
}

/// Resolve and read the verified 64-byte SNES stock S-SMP IPL dump through the
/// firmware folder or an explicit file path.
///
/// # Errors
/// Reports missing, unreadable, wrong-sized, or unverified firmware.
pub fn stock_ipl(
    folder: &super::Folder,
    override_path: Option<&std::path::Path>,
) -> std::io::Result<[u8; 64]> {
    let path = folder
        .resolve(Slot::SnesIpl, override_path, None)
        .ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "SNES stock S-SMP IPL ROM (snes-smp-ipl) is not installed.",
            )
        })?;
    let bytes = Slot::SnesIpl.read(&path)?;
    <[u8; 64]>::try_from(bytes).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "SNES stock S-SMP IPL ROM must be exactly 64 bytes.",
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::firmware::{Dump, Folder};

    #[test]
    fn snes_ipl_slot_checks_exact_length_and_both_digests() {
        assert_eq!(Slot::SnesIpl.key(), STOCK_IPL_ID);
        assert_eq!(Slot::SnesIpl.size(), STOCK_IPL_LEN);
        assert_eq!(
            identify(STOCK_IPL_LEN, STOCK_IPL_SHA1, STOCK_IPL_SHA256)
                .expect("verified stock IPL")
                .slot,
            Slot::SnesIpl
        );
        assert!(identify(63, STOCK_IPL_SHA1, STOCK_IPL_SHA256).is_none());
        assert!(identify(65, STOCK_IPL_SHA1, STOCK_IPL_SHA256).is_none());
        assert!(identify(64, STOCK_IPL_SHA1, "0".repeat(64).as_str()).is_none());
        assert!(identify(64, "0".repeat(40).as_str(), STOCK_IPL_SHA256).is_none());

        let empty = Folder::default();
        assert!(empty.resolve(Slot::SnesIpl, None, None).is_none());
        assert!(stock_ipl(&empty, None).is_err());

        let unverified = Dump::identify("spc700.rom".into(), &[0; 64], &[]);
        assert!(unverified.validate_slot(Slot::SnesIpl).is_err());
        let folder = Folder {
            dumps: vec![unverified],
        };
        assert!(folder.detected(Slot::SnesIpl).is_none());
        assert_eq!(folder.candidates(Slot::SnesIpl).count(), 0);
    }
}
