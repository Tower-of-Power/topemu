// SPDX-License-Identifier: MPL-2.0
//! One headerless 4 KiB MCU program per TV Boy cartridge. The complete file
//! identifies a fitted part. There is no part code at a fixed offset.
//!
//! Single-source, docs/research/tvboy/README.md:369–393. MAME CC0 inventory
//! 801aa73f243cf457d6fb1b2c6e82e7b2387ebadd, hash/ctvboy.xml:12–88.
//! The markings still need board confirmation (Q1).

use sha1::{Digest, Sha1};

pub const PROGRAM_LEN: usize = 4096;
pub const SOURCE: &str = "hash/ctvboy.xml@801aa73f243cf457d6fb1b2c6e82e7b2387ebadd";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mcu {
    U4,
    V0p,
}

const PARTS: [(&str, Mcu); 6] = [
    ("3e52730064d08c05f32a632e4b70c96cbc99aa49", Mcu::U4),
    ("95cab54338cb617990c5e87c18f7af881f66a6b0", Mcu::U4),
    ("3e4e9860672995e8d72c28fc3834fafdf5d3e22b", Mcu::U4),
    ("9d2da9727b6e3fd5ed9d4680286fefa5f84ac555", Mcu::U4),
    ("928b593055f9ee07cccbdc34489284230ade0d32", Mcu::U4),
    ("b7bde83f606060c8ef23f9db1ba426411a0f0dbc", Mcu::V0p),
];

#[must_use]
pub fn lookup(len: usize, digest: &[u8; 20]) -> Option<Mcu> {
    if len != PROGRAM_LEN {
        return None;
    }
    let hex = crate::releases::hex(digest);
    PARTS.iter().find(|row| row.0 == hex).map(|row| row.1)
}

pub(crate) fn matches(head: &[u8], len: u64) -> bool {
    len == PROGRAM_LEN as u64
        && head.len() == PROGRAM_LEN
        && lookup(head.len(), &Sha1::digest(head).into()).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tvboy_inventory_requires_a_complete_program_and_identifies_both_parts() {
        for (index, (hash, _)) in PARTS.iter().enumerate() {
            let hash =
                core::array::from_fn(|i| u8::from_str_radix(&hash[2 * i..2 * i + 2], 16).unwrap());
            let expected = if index == 5 { Mcu::V0p } else { Mcu::U4 };
            assert_eq!(lookup(PROGRAM_LEN, &hash), Some(expected));
            assert_eq!(lookup(PROGRAM_LEN - 1, &hash), None);
            assert_eq!(lookup(PROGRAM_LEN + 1, &hash), None);
        }
        let bytes = [0x53; PROGRAM_LEN];
        assert!(!matches(&bytes[..100], 4096));
        assert!(!matches(&bytes, 8192));
        assert!(!matches(&bytes, 4096));
        assert_eq!(
            crate::releases::is_catalogued_release(top_families::Family::Tvboy, &bytes),
            Some(false)
        );
    }
}
