// SPDX-License-Identifier: MPL-2.0
//! Which systems have a release catalogue, and whether an image is in it.
//!
//! The answer comes from the fact tables beside this file. Each lists the
//! released cartridges of one system by SHA-1, so an image missing from its
//! table is probably not a release. The other tables in this crate list only
//! boards that need an exception, where a miss says nothing: those systems
//! have no catalogue here. A system that gains one joins
//! [`has_catalogue`] and [`listed`].

use alloc::string::String;
use core::fmt::Write;

use sha1::{Digest, Sha1};
use top_families::Family;

use crate::{a2600, a5200, a7800, cart_envelope, gb, lynx};

/// Whether `image`, a complete cartridge file, is a known release of
/// `family`. `None` when that system has no release catalogue.
#[must_use]
pub fn is_catalogued_release(family: Family, image: &[u8]) -> Option<bool> {
    if !has_catalogue(family) {
        return None;
    }
    let payload = payload(family, image);
    Some(listed(family, &Sha1::digest(payload).into(), payload.len()))
}

const fn has_catalogue(family: Family) -> bool {
    matches!(
        family,
        Family::Atari2600
            | Family::Atari5200
            | Family::Atari7800
            | Family::GameBoy
            | Family::GameBoyColor
            | Family::Lynx
            | Family::Tvboy
    )
}

/// The cartridge bytes without the transport header the family's files carry.
fn payload(family: Family, image: &[u8]) -> &[u8] {
    match family {
        Family::Atari5200 => cart_envelope::split(image).map_or(image, |(payload, _)| payload),
        Family::Atari7800 => a7800::Image::parse(image).map_or(image, |image| image.payload),
        Family::Lynx => lynx::resolve(image, lynx::ResolveOptions::default())
            .map_or(image, |resolved| resolved.payload()),
        _ => image,
    }
}

fn listed(family: Family, sha1: &[u8; 20], len: usize) -> bool {
    match family {
        Family::Tvboy => crate::tvboy::lookup(len, sha1).is_some(),
        Family::Atari2600 => a2600::lookup_sha1(&hex(sha1)).is_some(),
        Family::Atari5200 => a5200::lookup_sha1(&hex(sha1)).is_some(),
        Family::Atari7800 => a7800::is_known(len as u64, sha1),
        // The table also holds public test ROMs, which are nobody's release.
        Family::GameBoy | Family::GameBoyColor => {
            gb::lookup(*sha1).is_some_and(|fact| fact.set != "TEST")
        }
        // Its test ROMs and tutorials are the rows with a file header.
        Family::Lynx => {
            lynx::lookup_sha1(sha1).is_some_and(|entry| entry.format == lynx::Format::Lyx)
        }
        _ => false,
    }
}

pub(crate) fn hex(sha1: &[u8; 20]) -> String {
    let mut hex = String::with_capacity(40);
    for byte in sha1 {
        // Writing to a string cannot fail.
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

#[cfg(test)]
mod tests {
    use super::*;

    fn digest(hex: &str) -> [u8; 20] {
        core::array::from_fn(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
    }

    #[test]
    fn a_catalogued_system_tells_releases_from_other_images() {
        let released = [
            (
                Family::Atari2600,
                digest(a2600::catalogue().next().unwrap().sha1),
                0,
            ),
            (
                Family::Atari7800,
                digest("01dfc5e4e615cf20ee4f07245285f85684ee445d"),
                49_152,
            ),
            (
                Family::GameBoy,
                gb::inventory()
                    .flatten()
                    .find(|fact| fact.set == "GB")
                    .unwrap()
                    .sha1,
                0,
            ),
        ];
        for (family, sha1, len) in released {
            assert!(listed(family, &sha1, len), "{family:?}");
        }
        for family in [
            Family::Atari2600,
            Family::Atari5200,
            Family::Atari7800,
            Family::GameBoy,
            Family::GameBoyColor,
            Family::Lynx,
        ] {
            assert_eq!(
                is_catalogued_release(family, &alloc::vec![0x5a; 0x8000]),
                Some(false),
                "{family:?}"
            );
        }
    }

    #[test]
    fn public_test_roms_are_not_releases() {
        let test = gb::inventory()
            .flatten()
            .find(|fact| fact.set == "TEST")
            .unwrap();
        assert!(!listed(Family::GameBoy, &test.sha1, 0));
    }

    #[test]
    fn a_system_without_a_catalogue_has_no_answer() {
        for family in [Family::GameBoyAdvance, Family::MegaDrive, Family::Snes] {
            assert_eq!(is_catalogued_release(family, &[0; 0x200]), None);
        }
    }

    #[test]
    fn the_file_header_is_no_part_of_the_payload() {
        let mut image = [0; 16 + 0x2000];
        image[..4].copy_from_slice(b"CART");
        assert_eq!(payload(Family::Atari5200, &image).len(), 0x2000);
        assert_eq!(payload(Family::Atari2600, &image).len(), image.len());

        let mut image = alloc::vec![0x5a; 64 + 0x2_0000];
        image[..64].fill(0);
        image[..4].copy_from_slice(b"LYNX");
        image[4..10].copy_from_slice(&[0, 2, 0, 0, 1, 0]);
        assert_eq!(payload(Family::Lynx, &image), &image[64..]);
    }
}
