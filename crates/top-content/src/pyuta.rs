// SPDX-License-Identifier: MPL-2.0
//! Immutable images for the Japanese Tomy Pyūta Jr.
//!
//! The stock ROM boards are unambiguously sized. The three reviewed
//! examples in docs/research/pyuta/README.md:295–353 are independent
//! checks on the geometry, never launch requirements. Single-source
//! catalogue metadata from MAME 43299ee947b34307404b8c726a19cefd1357d1ad,
//! src/mame/tomy/tutor.cpp:798–820 and hash/tutor.xml:131,221,335.
//! Hash the complete original file before the board mirrors any address.

use std::sync::Arc;

use sha1::{Digest as _, Sha1};
use top_core::pyuta::{Cartridge, Geometry, MediaError};

pub const SYSTEM_SHA1: &str = "eebdc5c37d3b532edd5e5ca65eb785269ebd1ac0";
pub const CARTRIDGE: &str = "cartridge";

const REVIEWED: [(&str, Geometry); 3] = [
    ("4ff240e6d583c67565a4c857a40e05fe4e826a3f", Geometry::Rom8K),
    ("93d1c17c5edd44f27c28cde88a68f609b77feb0c", Geometry::Rom16K),
    ("acb478e71f771854827217dd95472572759cb9d8", Geometry::Rom32K),
];

fn board(digest: &str) -> Option<Geometry> {
    REVIEWED.iter().find(|row| row.0 == digest).map(|row| row.1)
}

/// Resolve a populated slot. An absent cartridge has no medium at all.
///
/// # Errors
/// Refuses a system ROM in the slot, invalid lengths and conflicting evidence.
pub fn cartridge(image: Arc<[u8]>) -> Result<Cartridge, MediaError> {
    let digest = format!("{:x}", Sha1::digest(&image));
    if digest == SYSTEM_SHA1 {
        return Err(MediaError::AmbiguousBoard);
    }
    Cartridge::new(image, board(&digest).as_slice())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::firmware::{Folder, Slot};
    use top_core::pyuta::{FIRMWARE_LEN, FIRMWARE_SHA1};

    #[test]
    fn pyuta_reviewed_geometries_and_original_images_agree() {
        for (hash, geometry) in REVIEWED {
            let bytes: Arc<[u8]> = vec![0x37; geometry.bytes()].into();
            assert_eq!(board(hash), Some(geometry));
            let cart = cartridge(bytes.clone()).unwrap();
            assert_eq!(cart.geometry(), geometry);
            assert_eq!(cart.image(), bytes.as_ref());
        }
        for len in [0, 0x1fff, 0x2001, 0x6000, 0x8001] {
            assert!(matches!(
                cartridge(vec![0; len].into()),
                Err(MediaError::UnsupportedSize(n)) if n == len
            ));
        }
    }

    #[test]
    fn pyuta_inventory_excludes_unverified_images_even_by_explicit_name() {
        let slot = Slot::PyutaJr;
        assert_eq!(slot.size(), FIRMWARE_LEN as u64);
        for (i, byte) in FIRMWARE_SHA1.into_iter().enumerate() {
            assert_eq!(
                u8::from_str_radix(&SYSTEM_SHA1[2 * i..2 * i + 2], 16),
                Ok(byte)
            );
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pyuta-jr.bin");
        std::fs::write(&path, vec![0; FIRMWARE_LEN]).unwrap();
        let folder = Folder::scan(dir.path()).unwrap();
        assert_eq!(folder.candidates(slot).count(), 0);
        assert!(folder.detected(slot).is_none());
        assert_eq!(
            slot.read(&path).unwrap_err().kind(),
            std::io::ErrorKind::InvalidData
        );
    }
}
