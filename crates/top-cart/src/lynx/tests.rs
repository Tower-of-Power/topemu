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

    // Direct 64-byte empty-payload `.lnx` returns `HeaderError::Truncated`.
    let empty_lnx = lnx(256, &[]);
    assert_eq!(empty_lnx.len(), 64);
    assert_eq!(
        resolve(&empty_lnx, options),
        Err(ResolveError::InvalidImage(HeaderError::Truncated))
    );
}

fn bll(load_addr: u16, total_len: u16, payload: &[u8]) -> Vec<u8> {
    let mut image = Vec::with_capacity(10 + payload.len());
    image.extend_from_slice(&[0x80, 0x08]);
    image.extend_from_slice(&load_addr.to_be_bytes());
    image.extend_from_slice(&total_len.to_be_bytes());
    image.extend_from_slice(b"BS93");
    image.extend_from_slice(payload);
    image
}

#[test]
fn lynx_bll_bs93_validation_and_resolution() {
    let options = ResolveOptions::default();
    let payload = [0x78, 0xd8, 0x80, 0xfe];
    let image = bll(0x0400, 14, &payload);
    assert!(has_bll_signature(&image, image.len() as u64));
    let resolved = resolve(&image, options).unwrap();
    assert_eq!(resolved.format(), Format::Bll);
    assert_eq!(
        resolved.boot_mode(),
        BootMode::BllDirectLoad {
            load_addr: 0x0400,
            payload_len: 4,
        }
    );
    assert_eq!(resolved.board().geometry, Geometry::EMPTY);
    assert_eq!(resolved.payload(), &payload);
    assert_eq!(
        resolved.image_sha1(),
        <[u8; 20]>::from(Sha1::digest(&image))
    );
    assert_eq!(
        resolved.payload_sha1(),
        <[u8; 20]>::from(Sha1::digest(payload))
    );
    assert_eq!(
        resolved.payload_sha256(),
        <[u8; 32]>::from(Sha256::digest(payload))
    );

    // Boundary: exact end at `$FC00` succeeds; `$FC01` and 16-bit wraparound fail.
    let edge_ok = bll(0xfbfc, 14, &payload);
    assert!(resolve(&edge_ok, options).is_ok());
    let edge_overlap = bll(0xfbfc, 15, &[0xea; 5]);
    assert_eq!(
        resolve(&edge_overlap, options),
        Err(ResolveError::InvalidImage(HeaderError::BllAddressRange))
    );
    let wrap = bll(0xff00, 0x020a, &vec![0xea; 0x0200]);
    assert_eq!(
        resolve(&wrap, options),
        Err(ResolveError::InvalidImage(HeaderError::BllAddressRange))
    );

    // Truncated, zero-payload, invalid total_len, and bad magic rejections.
    let zero_payload = bll(0x0400, 10, &[]);
    assert!(!has_bll_signature(&zero_payload, zero_payload.len() as u64));
    assert_eq!(
        resolve(&zero_payload, options),
        Err(ResolveError::InvalidImage(HeaderError::Truncated))
    );
    let bad_total_len = bll(0x0400, 10, &[0xea]);
    assert_eq!(
        resolve(&bad_total_len, options),
        Err(ResolveError::InvalidImage(HeaderError::PayloadSize))
    );
    let truncated_payload = bll(0x0400, 20, &[0xea; 4]);
    assert_eq!(
        resolve(&truncated_payload, options),
        Err(ResolveError::InvalidImage(HeaderError::Truncated))
    );
    let mut bad_magic = image;
    bad_magic[0] = 0x00;
    assert_eq!(
        resolve(
            &bad_magic,
            ResolveOptions {
                format: Some(Format::Bll),
                ..options
            }
        ),
        Err(ResolveError::InvalidImage(HeaderError::Magic))
    );
}

#[test]
fn lynx_raw_boot_probe_and_rsa_frame_verification() {
    let mut stock = vec![0u8; 65_536];
    stock[0] = 0xff; // 1 encrypted block (256 - 255 = 1).
    assert_eq!(
        probe_raw_boot(&stock),
        RawBootProbe::StockBootFrame { blocks: 1 }
    );
    let resolved = resolve(&stock, ResolveOptions::default()).unwrap();
    assert_eq!(
        resolved.raw_boot_probe(),
        RawBootProbe::StockBootFrame { blocks: 1 }
    );
    assert!(resolved.warnings().is_empty());

    for leading in [410usize, 512usize] {
        let mut epyx = vec![0u8; 65_536];
        epyx[leading] = 0xfe; // 2 encrypted blocks after 410 or 512 zero bytes.
        let expected_zeros = u16::try_from(leading).unwrap();
        assert_eq!(
            probe_raw_boot(&epyx),
            RawBootProbe::EpyxHeaderless {
                leading_zeros: expected_zeros,
                blocks: 2,
            }
        );
        let resolved = resolve(&epyx, ResolveOptions::default()).unwrap();
        assert_eq!(
            resolved.warnings(),
            [Warning::EpyxHeaderless(expected_zeros)]
        );
    }

    // Synthetic RSA frame test with a tiny toy modulus where 1^3 mod N == 1 is not used;
    // pick modulus N = 0x100 (so C = 0x15 -> C^3 = 0x243D -> ...), or even simpler:
    // choose modulus N = 0x01_00...00 (2^400) and C = 0x01_00... (wait: 0x15^1):
    // For C = [0; 50] ++ [0x03], C^3 = 27 = 0x1B; with modulus = [0; 50] ++ [0x20]: 27 mod 32 = 27.
    // To get trailing byte 0x15 (21) and all 50 delta bytes == 0 (accumulator == 0):
    // 5^3 = 125; 125 mod 104 = 21 (0x15)!
    let mut modulus = [0u8; 51];
    modulus[50] = 104;
    let mut frame = vec![0u8; 52];
    frame[0] = 0xff; // 1 block
    frame[51] = 5; // 5^3 mod 104 = 125 mod 104 = 21 = 0x15, all 50 leading delta bytes = 0
    let plain = verify_rsa_boot_frame(&frame, &modulus).unwrap();
    assert_eq!(plain, vec![0u8; 50]);
    frame[51] = 4; // 4^3 mod 104 = 64 != 0x15 -> rejected
    assert_eq!(verify_rsa_boot_frame(&frame, &modulus), None);
}

#[test]
fn lynx_eeprom_geometry_and_durable_save_helpers() {
    let expected = [
        (EepromChip::C46, 128usize, 6u8, 7u8),
        (EepromChip::C56, 256, 7, 8),
        (EepromChip::C66, 512, 8, 9),
        (EepromChip::C76, 1024, 9, 10),
        (EepromChip::C86, 2048, 10, 11),
    ];
    for (chip, len, bits16, bits8) in expected {
        assert_eq!(chip.byte_len(), len);
        assert_eq!(chip.address_bits(EepromOrg::X16), bits16);
        assert_eq!(chip.address_bits(EepromOrg::X8), bits8);
        assert_eq!(chip.word_count(EepromOrg::X16), len / 2);
        assert_eq!(chip.word_count(EepromOrg::X8), len);

        let blank = import_e2p(chip, EepromOrg::X16, None).unwrap();
        assert_eq!(blank.bytes.len(), len);
        assert!(blank.bytes.iter().all(|&b| b == 0xff));
        assert_eq!(blank.warning, None);

        let short = import_e2p(chip, EepromOrg::X16, Some(&[0x34, 0x12])).unwrap();
        assert_eq!(
            short.warning,
            Some(SaveWarning::ShortFile {
                expected: len,
                found: 2,
            })
        );
        assert_eq!(e2p_read_word_le(&short.bytes, 0), Some(0x1234));
        assert_eq!(e2p_read_word_le(&short.bytes, 1), Some(0xffff));

        let mut exported = export_e2p(chip, EepromOrg::X16, &short.bytes).unwrap();
        assert!(e2p_write_word_le(&mut exported, 1, 0xabcd));
        assert_eq!(&exported[2..4], &[0xcd, 0xab]);

        let oversized = vec![0xaa; len + 1];
        assert_eq!(
            import_e2p(chip, EepromOrg::X8, Some(&oversized)),
            Err(SaveError::Oversized {
                expected: len,
                found: len + 1,
            })
        );
    }

    let blank_nvram = import_bank1_nvram(8192, None).unwrap();
    assert_eq!(blank_nvram.bytes.len(), 8192);
    assert!(blank_nvram.bytes.iter().all(|&b| b == 0x00));
    assert_eq!(blank_nvram.warning, None);

    let short_nvram = import_bank1_nvram(8192, Some(&[0x55, 0xaa])).unwrap();
    assert_eq!(
        short_nvram.warning,
        Some(SaveWarning::ShortFile {
            expected: 8192,
            found: 2,
        })
    );
    assert_eq!(&short_nvram.bytes[..4], &[0x55, 0xaa, 0x00, 0x00]);
    assert_eq!(
        import_bank1_nvram(8192, Some(&vec![0; 8193])),
        Err(SaveError::Oversized {
            expected: 8192,
            found: 8193,
        })
    );

    let blank_lnx2 = import_lnx2_ram(64, None).unwrap();
    assert!(blank_lnx2.bytes.iter().all(|&b| b == 0xff));
}
