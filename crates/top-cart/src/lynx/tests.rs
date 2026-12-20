// SPDX-License-Identifier: MPL-2.0
use alloc::{vec, vec::Vec};

use sha1::{Digest, Sha1};
use sha2::Sha256;

use super::{
    resolver::{is_firmware, resolve_with_catalogue},
    *,
};

const COMMERCIAL: &str = "fb71ad96f0730f88acd7d51eaa761e475a015d6c";

fn digest(hex: &str) -> [u8; 20] {
    core::array::from_fn(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
}

fn lnx(page: u16, payload: &[u8]) -> Vec<u8> {
    let mut image = vec![0; 64];
    image[..4].copy_from_slice(b"LYNX");
    image[4..6].copy_from_slice(&page.to_le_bytes());
    image[8] = 1;
    image.extend_from_slice(payload);
    image
}

#[test]
fn lynx_resolver_hash_first_and_legacy_header_crosscheck() {
    let commercial = lookup_sha1(&digest(COMMERCIAL)).unwrap();
    assert_eq!(commercial.geometry, Geometry::standard(1024, 0, true));
    assert_eq!(
        commercial.eeprom,
        Some(Eeprom::Microwire(EepromChip::C46, EepromOrg::X16))
    );

    // Substitute an authored short payload for the commercial hash while exercising the same lookup.
    let payload = [0x2a; 1000];
    let payload_sha1: [u8; 20] = Sha1::digest(payload).into();
    let payload_sha256: [u8; 32] = Sha256::digest(payload).into();
    let image = lnx(2048, &payload);
    let image_sha1: [u8; 20] = Sha1::digest(&image).into();
    let payload_fact = CatalogueEntry {
        size: payload.len(),
        rotation: Rotation::Cw90,
        ..commercial
    };
    let lookup = |hash: &[u8; 20]| (*hash == payload_sha1).then_some(payload_fact);
    let resolved = resolve_with_catalogue(&image, ResolveOptions::default(), lookup).unwrap();
    assert_eq!(resolved.board().geometry, commercial.geometry);
    assert_eq!(Some(resolved.board().eeprom), commercial.eeprom);
    assert_eq!(resolved.rotation(), Rotation::Cw90);
    assert_eq!(resolved.warnings(), [Warning::HeaderCatalogueMismatch]);
    assert_eq!(resolved.payload(), payload);
    assert_eq!(resolved.payload_sha1(), payload_sha1);
    assert_eq!(resolved.payload_sha256(), payload_sha256);
    assert_eq!(resolved.image_sha1(), image_sha1);

    let full_fact = CatalogueEntry {
        format: Format::Lnx,
        size: image.len(),
        geometry: Geometry::standard(256, 0, false),
        rotation: Rotation::Ccw90,
        ..commercial
    };
    let resolved = resolve_with_catalogue(&image, ResolveOptions::default(), |hash| {
        if *hash == image_sha1 {
            Some(full_fact)
        } else {
            panic!("full image hit should preempt payload lookup")
        }
    })
    .unwrap();
    assert_eq!(resolved.board().geometry, full_fact.geometry);
    assert_eq!(resolved.rotation(), Rotation::Ccw90);
    assert_eq!(resolved.catalogue(), Some(full_fact));
}

#[test]
fn lynx_lnx_v1_eeprom_modes_and_rotation() {
    let mut image = lnx(256, &[0x42]);
    for (code, chip) in [
        (1, EepromChip::C46),
        (2, EepromChip::C56),
        (3, EepromChip::C66),
        (4, EepromChip::C76),
        (5, EepromChip::C86),
    ] {
        for (org_bit, org) in [(0, EepromOrg::X16), (0x80, EepromOrg::X8)] {
            image[0x3c] = code | org_bit;
            assert_eq!(
                resolve(&image, ResolveOptions::default())
                    .unwrap()
                    .board()
                    .eeprom,
                Eeprom::Microwire(chip, org)
            );
        }
    }
    image[0x3c] = 0x80;
    assert_eq!(
        resolve(&image, ResolveOptions::default())
            .unwrap()
            .board()
            .eeprom,
        Eeprom::Microwire(EepromChip::C46, EepromOrg::X8)
    );
    for (byte, rotation) in [
        (0, Rotation::None),
        (1, Rotation::Cw90),
        (2, Rotation::Ccw90),
    ] {
        image[0x3a] = byte;
        assert_eq!(
            resolve(&image, ResolveOptions::default())
                .unwrap()
                .rotation(),
            rotation
        );
    }
    image[0x3a] = 9;
    let resolved = resolve(&image, ResolveOptions::default()).unwrap();
    assert_eq!(resolved.rotation(), Rotation::None);
    assert_eq!(resolved.warnings(), [Warning::InvalidRotation(9)]);
    for invalid in [6, 8, 0x20, 0x87] {
        image[0x3c] = invalid;
        assert_eq!(
            resolve(&image, ResolveOptions::default()),
            Err(ResolveError::InvalidImage(HeaderError::Eeprom))
        );
    }
}

#[test]
fn lynx_resolver_ambiguity_reported_and_override_wins() {
    let options = ResolveOptions::default();
    for page in [512, 1024, 2048] {
        let bytes = vec![0xa7; usize::from(page) * 256];
        let Err(ResolveError::AmbiguousRawGeometry(candidates)) = resolve(&bytes, options) else {
            panic!("expected ambiguity for {page}-byte pages");
        };
        let single = Geometry::standard(page, 0, false);
        let extension = Geometry::standard(page / 2, 0, true);
        let dual = Geometry::standard(page / 2, page / 2, false);
        assert!(candidates.contains(&single));
        assert!(candidates.contains(&extension));
        assert!(candidates.contains(&dual));
        for geometry in [single, extension, dual] {
            let resolved = resolve(
                &bytes,
                ResolveOptions {
                    geometry: Some(geometry),
                    ..options
                },
            )
            .unwrap();
            assert_eq!(resolved.board().geometry, geometry);
        }
    }
    let bytes = lnx(256, &[0xa7]);
    let geometry = Geometry::standard(512, 256, true);
    let override_header = ResolveOptions {
        geometry: Some(geometry),
        eeprom: Some(Eeprom::Microwire(EepromChip::C86, EepromOrg::X8)),
        rotation: Some(Rotation::Ccw90),
        model: Some(Model::LynxI),
        ..options
    };
    let resolved = resolve(&bytes, override_header).unwrap();
    assert_eq!(resolved.board().geometry, geometry);
    assert_eq!(Some(resolved.board().eeprom), override_header.eeprom);
    assert_eq!(resolved.rotation(), Rotation::Ccw90);
    assert_eq!(resolved.model(), Some(Model::LynxI));
    let forced_raw = ResolveOptions {
        format: Some(Format::Lyx),
        ..override_header
    };
    let resolved = resolve(&bytes, forced_raw).unwrap();
    assert_eq!(resolved.payload(), bytes.as_slice());
    assert_eq!(resolved.format(), Format::Lyx);

    let bytes = vec![0x42; 1_048_576];
    assert!(matches!(
        resolve(&bytes, options),
        Err(ResolveError::AmbiguousRawGeometry(_))
    ));
}

#[test]
fn lynx_lnx2_descriptors_and_unsupported_sd_api() {
    let mut image = lnx(256, &[0x42]);
    image[..8].copy_from_slice(&[b'L', b'N', b'X', b'2', 0xfd, 0xc3, 0x81, 0x48]);
    image[0x3a] = 2;
    image[0x3b] = 1;
    image[0x3c] = 0x83;
    image[0x3e] = 0x5a;
    let resolved = resolve(&image, ResolveOptions::default()).unwrap();
    let banks = resolved.board().geometry.banks;
    assert_eq!(
        banks,
        [
            Bank {
                kind: BankKind::Rom,
                blocks: 256,
                page_size: 512
            },
            Bank {
                kind: BankKind::Rom,
                blocks: 2,
                page_size: 128
            },
            Bank {
                kind: BankKind::Ram,
                blocks: 2,
                page_size: 32
            },
            Bank {
                kind: BankKind::PersistentRam,
                blocks: 4,
                page_size: 16
            },
        ]
    );
    assert_eq!(resolved.rom_offsets(), [0, 131_072, 0, 0]);
    assert_eq!(resolved.model(), Some(Model::LynxII));
    assert_eq!(resolved.custom(), Some(0x5a));
    assert_eq!(resolved.rotation(), Rotation::Ccw90);
    assert_eq!(
        resolved.board().eeprom,
        Eeprom::Microwire(EepromChip::C66, EepromOrg::X8)
    );

    image[0x3c] = 0x40;
    for (byte, api) in [(0, SdApi::GameDrive), (1, SdApi::ElCheapoSd)] {
        image[0x3f] = byte;
        assert_eq!(
            resolve(&image, ResolveOptions::default()),
            Err(ResolveError::UnsupportedHardware(api))
        );
    }
    image[0x3f] = 2;
    assert_eq!(
        resolve(&image, ResolveOptions::default()),
        Err(ResolveError::InvalidImage(HeaderError::SdApi))
    );
}

#[test]
fn lynx_checked_envelopes_and_firmware_hashes() {
    let options = ResolveOptions::default();
    for hash in BOOT_ROM_SHA1 {
        assert!(is_firmware(512, &digest(hash)));
        assert!(!is_firmware(513, &digest(hash)));
    }
    assert_eq!(
        resolve(&[0x42; 512], options),
        Err(ResolveError::Foreign(Foreign::NotCartridge))
    );
    for (bytes, error) in [
        (
            b"PK\x03\x04".as_slice(),
            ResolveError::Foreign(Foreign::Archive),
        ),
        (b"NES\x1a", ResolveError::Foreign(Foreign::NotCartridge)),
        (b"", ResolveError::Foreign(Foreign::Empty)),
        (b"LYNX", ResolveError::InvalidImage(HeaderError::Truncated)),
    ] {
        assert_eq!(resolve(bytes, options), Err(error));
    }
    let mut bad = lnx(256, &[0x42]);
    bad[8] = 2;
    assert_eq!(
        resolve(&bad, options),
        Err(ResolveError::InvalidImage(HeaderError::Version))
    );
    bad[8] = 1;
    bad.resize(64 + 65_537, 0x42);
    assert_eq!(
        resolve(&bad, options),
        Err(ResolveError::InvalidImage(HeaderError::PayloadSize))
    );
}
