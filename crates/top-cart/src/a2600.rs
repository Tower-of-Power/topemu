// SPDX-License-Identifier: MPL-2.0
//! Atari 2600 family evidence from the full-image R-CART catalogue.

use alloc::format;
use sha1::{Digest, Sha1};

const CATALOGUE: &str = include_str!("a2600_catalogue.tsv");

/// Read a complete image beyond the normal prefix when the catalogue can
/// contain a cartridge of that length.
#[must_use]
pub fn needs_catalogue_digest(len: u64) -> bool {
    len > super::identify::HEAD as u64 && catalogue_has_length(len)
}

fn cartridge_rows() -> impl Iterator<Item = (&'static str, u64)> {
    CATALOGUE
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| {
            let mut columns = line.split('\t');
            let sha1 = columns.next()?;
            let len = columns.nth(1)?.parse().ok()?;
            (columns.next()? != "NONE").then_some((sha1, len))
        })
}

fn catalogue_has_length(len: u64) -> bool {
    // Keep scan I/O bounded to lengths that can actually produce a hit.
    matches!(
        len,
        2048 | 4096
            | 8192
            | 8195
            | 8448
            | 10_495
            | 12_288
            | 16_384
            | 16_896
            | 25_344
            | 32_768
            | 33_792
            | 65_536
    )
}

pub(crate) fn catalogue_match(bytes: &[u8], len: u64) -> bool {
    catalogue_has_length(len) && matches_rows(bytes, len, cartridge_rows())
}

fn matches_rows<'a>(
    bytes: &[u8],
    len: u64,
    mut rows: impl Iterator<Item = (&'a str, u64)>,
) -> bool {
    if bytes.len() as u64 != len {
        return false;
    }
    let digest = format!("{:x}", Sha1::digest(bytes));
    rows.any(|(hash, size)| size == len && hash == digest)
}

/// R-CART §16 reserves relocatable little-endian ARM ELF32 for Atari.
pub(crate) fn arm_elf_header(head: &[u8]) -> bool {
    head.len() >= 52
        && head.starts_with(b"\x7fELF\x01\x01\x01")
        && head.get(16..20) == Some(b"\x01\x00\x28\x00")
}

/// R-CART §16 size evidence can prompt a family choice. The inclusive
/// 10,240–10,496 byte range is the DPC range in
/// `crates/top-core/src/a2600/cart/mod.rs` §16.
pub(crate) fn candidate_size(len: u64) -> bool {
    matches!(
        len,
        2048 | 4096 | 6144 | 8192 | 8195 | 10_240
            ..=10_496
                | 12288
                | 16384
                | 24576
                | 28672
                | 29696
                | 32768
                | 61440
                | 65536
                | 131_072
                | 262_144
                | 524_288
    ) || (8448..=524_288).contains(&len) && len % 8448 == 0
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use crate::identify::{
        Family, FamilyChoice, FamilyError, FamilyProvenance, FileName, identify_family,
    };

    #[test]
    fn atari_family_keys_and_explicit_choice() {
        let mut bytes = [0; 4096];
        bytes[0] = 0xff;
        let len = bytes.len() as u64;
        let probe = |extension| {
            identify_family(
                FileName {
                    base: None,
                    extension,
                },
                &bytes,
                len,
                None,
            )
            .unwrap()
        };
        let named = probe(Some("A26"));
        let selected = named.resolve(FamilyChoice::Auto).unwrap();
        assert_eq!(selected.family, Family::Atari2600);
        assert_eq!(selected.provenance, FamilyProvenance::Extension);
        assert_eq!(selected.family.frame_cut(), 2);
        assert_eq!(Family::MegaDrive.frame_cut(), 1);
        assert_eq!(
            named
                .resolve(FamilyChoice::Explicit(Family::MasterSystem))
                .unwrap()
                .family,
            Family::MasterSystem
        );

        for extension in [None, Some("bin")] {
            let undecided = probe(extension);
            assert_eq!(
                undecided.resolve(FamilyChoice::Auto),
                Err(FamilyError::AmbiguousAtari)
            );
            assert_eq!(
                undecided
                    .resolve(FamilyChoice::Explicit(Family::Atari2600))
                    .unwrap()
                    .family,
                Family::Atari2600
            );
        }
    }

    #[test]
    fn atari_prompt_does_not_apply_to_rom_extension() {
        let mut bytes = [0; 4096];
        bytes[0] = 0xff;
        let name = FileName {
            base: None,
            extension: Some("rom"),
        };
        assert_eq!(
            identify_family(name, &bytes, bytes.len() as u64, None)
                .unwrap()
                .resolve(FamilyChoice::Auto),
            Err(FamilyError::Foreign(crate::identify::Foreign::NotCartridge))
        );
    }

    #[test]
    fn atari_catalogue_matches_only_the_complete_payload() {
        let mut bytes = alloc::vec![0; 64 * 1024];
        let len = bytes.len() as u64;
        let digest = format!("{:x}", Sha1::digest(&bytes));
        let row = || core::iter::once((digest.as_str(), len));
        assert!(matches_rows(&bytes, len, row()));
        assert!(!matches_rows(&bytes[..crate::identify::HEAD], len, row()));
        *bytes.last_mut().unwrap() = 1;
        assert!(!matches_rows(&bytes, len, row()));
    }

    #[test]
    #[ignore = "requires the private catalogue image in TOP_ATARI2600_ROM"]
    fn atari_private_image_resolves_by_full_catalogue_sha1() {
        use crate::identify::HEAD;
        use std::{env, fs};

        let path = env::var_os("TOP_ATARI2600_ROM").expect("path to the private Atari image");
        let bytes = fs::read(path).expect("read the private Atari image");
        let len = bytes.len() as u64;
        let digest = format!("{:x}", Sha1::digest(&bytes));
        assert!(
            cartridge_rows().any(|(hash, size)| hash == digest && size == len),
            "SHA-1 {digest} is absent from the cartridge catalogue"
        );
        assert!(catalogue_match(&bytes, len));
        if bytes.len() > HEAD {
            assert!(!catalogue_match(&bytes[..HEAD], len));
        }
        let resolved = identify_family(FileName::default(), &bytes, len, None)
            .unwrap()
            .resolve(FamilyChoice::Auto)
            .unwrap();
        assert_eq!(resolved.family, Family::Atari2600);
        assert_eq!(resolved.provenance, FamilyProvenance::Catalogue);
    }

    #[test]
    fn atari_catalogue_read_lengths_cover_every_cartridge() {
        for (_, len) in cartridge_rows() {
            assert!(catalogue_has_length(len), "missing cartridge length {len}");
        }
    }

    #[test]
    fn atari_extension_cannot_bypass_media_validation() {
        let name = FileName {
            base: None,
            extension: Some("a26"),
        };
        let wave = b"RIFF\x04\0\0\0WAVE";
        for choice in [
            FamilyChoice::Auto,
            FamilyChoice::Explicit(Family::Atari2600),
        ] {
            assert_eq!(
                identify_family(name, wave, wave.len() as u64, None)
                    .unwrap()
                    .resolve(choice),
                Err(FamilyError::Foreign(crate::identify::Foreign::NotCartridge))
            );
        }
    }
}
