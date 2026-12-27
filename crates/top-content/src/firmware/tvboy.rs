// SPDX-License-Identifier: MPL-2.0
//! MC6847 character generator image. This is separate from the 4 KiB
//! cartridge, and is never executed by the MCU.
//!
//! # Image format
//!
//! Five 56-byte planes represent columns from right to left. Each contains
//! seven scanlines from top to bottom. A scanline is a big-endian bitmap
//! of the 64 characters, with code zero in the most significant bit.
//! The chip supplies all margins around these 5 × 7 dots.
//!
//! # References
//!
//! - Single-source image layout and digest, MAME
//!   801aa73f243cf457d6fb1b2c6e82e7b2387ebadd,
//!   src/devices/video/mc6847.cpp:110–113,770–806.
//! - Standard mask on this console remains unverified (Q4),
//!   docs/research/tvboy/README.md:395–404,462.

use top_core::tvboy::{CharacterRows, MASK_LEN};

use super::{Known, Slot};

pub const SHA1: &str = "5e9d68e55e73cae3d28adaff34fe115e00029009";

pub(super) const MASK: Known = Known {
    slot: Slot::TvboyCharacters,
    sha1: SHA1,
    revision: "MC6847 character generator",
    cd: None,
};

/// Expand a verified mask into the row format accepted by the VDG.
#[must_use]
pub fn decode(mask: &[u8; MASK_LEN]) -> CharacterRows {
    let mut glyphs = [[0; 7]; 64];
    for (column, plane) in mask.chunks_exact(56).enumerate() {
        for (row, group) in plane.chunks_exact(8).enumerate() {
            for (byte, octet) in group.iter().zip(glyphs.chunks_exact_mut(8)) {
                for (offset, glyph) in octet.iter_mut().enumerate() {
                    if byte & (0x80 >> offset) != 0 {
                        glyph[row] |= 1 << column;
                    }
                }
            }
        }
    }
    CharacterRows::new(glyphs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::firmware::Folder;
    use sha1::{Digest, Sha1};
    use std::fs;

    #[test]
    fn tvboy_mask_maps_column_planes_rows_and_character_boundaries() {
        let mut mask = [0; MASK_LEN];
        mask[0] = 0x81;
        mask[224] = 0x80;
        mask[81] = 0x80;
        mask[279] = 1;
        let rows = decode(&mask);
        assert_eq!(rows.glyph(0), [17, 0, 0, 0, 0, 0, 0]);
        assert_eq!(rows.glyph(7), [1, 0, 0, 0, 0, 0, 0]);
        assert_eq!(rows.glyph(8), [0, 0, 0, 2, 0, 0, 0]);
        assert_eq!(rows.glyph(63), [0, 0, 0, 0, 0, 0, 16]);
        assert_eq!(rows.glyph(1), [0; 7]);
    }

    #[test]
    fn tvboy_slot_requires_the_recorded_hash_even_for_an_explicit_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("unrelated.dat");
        let bytes = [0x53; MASK_LEN];
        fs::write(&path, bytes).unwrap();
        let slot = MASK.slot;
        assert_eq!(slot.size(), 280);
        assert!(slot.read(&path).is_err());
        assert!(Folder::scan(dir.path()).unwrap().detected(slot).is_none());
        let hash = format!("{:x}", Sha1::digest(bytes));
        let fixture = Known {
            sha1: Box::leak(hash.into_boxed_str()),
            ..MASK
        };
        let folder = Folder::scan_with(dir.path(), &[fixture]).unwrap();
        let dump = folder.detected(slot).unwrap();
        assert_eq!(dump.path, path);
        dump.validate_slot(slot).unwrap();
    }
}
