// SPDX-License-Identifier: MPL-2.0

use alloc::vec;
use alloc::vec::Vec;

use super::*;

fn image(len: usize, code: u8, flag: u8) -> Vec<u8> {
    let mut bytes = vec![0; len];
    bytes[0x143] = flag;
    bytes[0x147] = code;
    checksum(&mut bytes);
    bytes
}

fn checksum(bytes: &mut [u8]) {
    bytes[0x14d] = bytes[0x134..0x14d]
        .iter()
        .fold(0u8, |sum, &b| sum.wrapping_sub(b).wrapping_sub(1));
}

fn homebrew(extension: &str) -> Options<'_> {
    Options {
        extension: Some(extension),
        ..Options::default()
    }
}

#[test]
fn explicit_family_ignores_filename_and_nonstandard_flags_are_preserved() {
    for (flag, label) in [
        (0, LibraryLabel::GameBoy),
        (0x80, LibraryLabel::GameBoyColor),
        (0xc0, LibraryLabel::GameBoyColor),
        (0x84, LibraryLabel::GameBoy),
        (0xc4, LibraryLabel::GameBoy),
        (0x88, LibraryLabel::GameBoy),
        (0x8c, LibraryLabel::GameBoy),
        (0x81, LibraryLabel::GameBoyColor),
        (0xa0, LibraryLabel::GameBoyColor),
        (0xc1, LibraryLabel::GameBoyColor),
    ] {
        let bytes = image(HEAD, 0, flag);
        for extension in [None, Some("bin"), Some("rom"), Some("gb"), Some("gbc")] {
            let options = Options {
                extension,
                assume_gb: true,
                ..Options::default()
            };
            let result = resolve(Image::Full(&bytes), options).unwrap();
            assert_eq!(result.label, label);
            assert_eq!(result.profile.cgb_flag, flag);
            assert_eq!(
                result.diagnostics.nonstandard_cgb,
                flag >= 0x80 && !matches!(flag, 0x80 | 0xc0)
            );
        }
    }
}

#[test]
fn custom_logo_prefix_reaches_same_profile_and_raw_digest_at_launch() {
    let bytes = image(40 * 1024, 0, 0xc0);
    let options = homebrew("gb");
    let prefix = Image::Prefix {
        head: &bytes[..HEAD],
        len: bytes.len(),
        tail_header: None,
        footer: None,
    };
    let scan = resolve(prefix, options).unwrap();
    let launch = resolve(Image::Full(&bytes), options).unwrap();
    assert_eq!(scan.profile, launch.profile);
    assert_eq!(scan.digests, None);
    assert_eq!(
        launch.digests.unwrap().sha1,
        <[u8; 20]>::from(Sha1::digest(&bytes))
    );
    assert_eq!(launch.profile.mapper, MapperKind::Mbc3);
    assert_eq!(launch.profile.rom_banks, 4);
    assert!(launch.diagnostics.contradictory_rom_size);
    assert_eq!(launch.label, LibraryLabel::GameBoyColor);
}

#[test]
fn malformed_foreign_firmware_and_truncated_inputs_are_typed() {
    for (len, error) in [
        (0, ResolveError::Empty),
        (256, ResolveError::Firmware),
        (1008, ResolveError::Firmware),
        (2304, ResolveError::Firmware),
        (320, ResolveError::TruncatedHeader),
    ] {
        assert_eq!(
            resolve(Image::Full(&vec![0; len]), homebrew("gb")),
            Err(error)
        );
    }
    let mut bytes = image(0x4000, 0, 0);
    assert_eq!(
        resolve(Image::Full(&bytes), homebrew("gb"))
            .unwrap()
            .profile
            .rom_banks,
        2
    );
    assert_eq!(
        resolve(Image::Full(&bytes), Options::default()),
        Err(ResolveError::Foreign)
    );
    bytes[..4].copy_from_slice(b"NES\x1a");
    assert_eq!(
        resolve(Image::Full(&bytes), homebrew("gb")),
        Err(ResolveError::Foreign)
    );
    bytes[..4].fill(0);
    bytes[0x147] = 0x55;
    checksum(&mut bytes);
    assert_eq!(
        resolve(Image::Full(&bytes), homebrew("gb")),
        Err(ResolveError::UnsupportedMapper(UnsupportedMapper::Header(
            0x55
        )))
    );
    bytes[0x147] = 1;
    bytes[0x149] = 0xff;
    checksum(&mut bytes);
    assert_eq!(
        resolve(Image::Full(&bytes), homebrew("gb")),
        Err(ResolveError::InvalidRamSizeCode(0xff))
    );
}

#[test]
fn explicit_geometry_wins_over_footer_and_bad_header() {
    let mut bytes = image(HEAD, 0x55, 0x81);
    bytes[0x148] = 0xff;
    let mut footer = [0; 64];
    footer[..4].copy_from_slice(b"MBC5");
    footer[5] = 1;
    footer[8..12].copy_from_slice(&0x8000u32.to_be_bytes());
    footer[12..16].copy_from_slice(&0x8000u32.to_be_bytes());
    footer[48..52].copy_from_slice(&64u32.to_be_bytes());
    footer[52..56].copy_from_slice(&1u32.to_be_bytes());
    footer[60..].copy_from_slice(b"GBX!");
    let sha1: [u8; 20] = Sha1::digest(&bytes).into();
    bytes.extend_from_slice(&footer);
    let gbx = resolve(Image::Full(&bytes), Options::default()).unwrap();
    assert_eq!(gbx.profile.mapper, MapperKind::Mbc5Rumble);
    let prefix = Image::Prefix {
        head: &bytes[..HEAD],
        len: bytes.len(),
        tail_header: None,
        footer: Some(&footer),
    };
    assert_eq!(
        resolve(prefix, Options::default()).unwrap().profile,
        gbx.profile
    );
    assert_eq!(gbx.digests.unwrap().sha1, sha1);
    let override_board = BoardOverride {
        mapper: MapperKind::Mbc2,
        ram_bytes: 512,
        battery: true,
    };
    let options = Options {
        board_override: Some(override_board),
        ..Options::default()
    };
    let forced = resolve(Image::Full(&bytes), options).unwrap();
    assert_eq!(
        forced.profile.require_tier1().unwrap().mapper,
        MapperKind::Mbc2
    );
    let unsupported = Options {
        board_override: Some(BoardOverride {
            mapper: MapperKind::Mbc4,
            ..override_board
        }),
        ..options
    };
    assert_eq!(
        resolve(Image::Full(&bytes), unsupported),
        Err(ResolveError::UnsupportedMapper(UnsupportedMapper::Known(
            MapperKind::Mbc4
        )))
    );
    assert_eq!(forced.profile.provenance, Provenance::ExplicitOverride);
    assert!(!forced.capabilities.peripherals.rumble);
    assert!(forced.diagnostics.bad_header_checksum);
    assert!(forced.diagnostics.invalid_rom_size_code);
    bytes[HEAD + 55] = 2;
    let malformed = resolve(Image::Full(&bytes), options).unwrap();
    assert!(malformed.diagnostics.malformed_gbx);
    assert_eq!(malformed.profile.rom_bytes, bytes.len());
}

#[test]
fn actual_extent_and_ram_hint_set_wiring_without_relabelling_the_image() {
    let mut bytes = image(0x20_0000, 1, 0);
    bytes[0x146] = 3;
    bytes[0x149] = 3;
    checksum(&mut bytes);
    let resolve_bytes = |bytes: &[u8]| resolve(Image::Full(bytes), homebrew("gbc")).unwrap();
    let result = resolve_bytes(&bytes);
    assert_eq!(result.profile.mapper, MapperKind::Mbc1);
    assert_eq!(result.profile.rom_banks, 128);
    assert_eq!(result.profile.ram_bytes, 32768);
    assert_eq!(result.label, LibraryLabel::GameBoy);
    assert!(result.diagnostics.contradictory_ram);
    assert!(!result.capabilities.sgb);
    bytes[0x14b] = 0x33;
    bytes[0x149] = 1;
    checksum(&mut bytes);
    let legacy = resolve_bytes(&bytes);
    assert!(legacy.diagnostics.legacy_2k_ram && legacy.capabilities.sgb);
    let wide = resolve_bytes(&image(0x40_0000, 0x11, 0));
    assert_eq!(wide.profile.mapper, MapperKind::Mbc30);
    assert_eq!(wide.capabilities.rtc, None);
    let mmm01 = resolve_bytes(&image(24 * 1024, 0x0b, 0));
    assert_eq!(mmm01.profile.mapper, MapperKind::Mmm01);
    assert!(mmm01.profile.menu_at_start);
    let mut cam = image(HEAD, 0xfc, 0);
    cam[0x149] = 4;
    checksum(&mut cam);
    let cam_res = resolve_bytes(&cam);
    assert_eq!(cam_res.profile.mapper, MapperKind::Camera);
    assert_eq!(cam_res.profile.ram_bytes, 131_072);
    assert!(cam_res.profile.battery);
    assert!(cam_res.capabilities.peripherals.camera);
    assert!(cam_res.profile.require_supported().is_ok());
}

#[test]
fn every_catalogue_row_parses_and_classifies_in_digest_order() {
    let mut previous = [0; 20];
    let mut counts = [0; 4];
    for result in inventory() {
        let fact = result.unwrap();
        assert!(fact.sha1 > previous);
        previous = fact.sha1;
        counts[match fact.classification() {
            Classification::Tier1(_) => 0,
            Classification::Tier2(_) => 1,
            Classification::KnownUnsupported(_) => 2,
            Classification::Unknown => 3,
        }] += 1;
    }
    assert_eq!(counts, [3296, 158, 36, 0]);
    assert_eq!(classify([0; 20]), Classification::Unknown);
    let camera_sha1 = [
        0x46, 0x1c, 0x3c, 0x37, 0xed, 0x27, 0x06, 0x81, 0xe3, 0xe9, 0x40, 0x53, 0xef, 0xb2, 0x15,
        0x04, 0xb6, 0x00, 0xae, 0xf5,
    ];
    let camera = lookup(camera_sha1).unwrap();
    assert_eq!(
        camera.classification(),
        Classification::Tier2(MapperKind::Camera)
    );
    assert!(camera.battery && camera.peripherals.camera && camera.ram_bytes == 131_072);
    let rtc_sha1 = [
        0xb2, 0xa2, 0x77, 0x43, 0xe8, 0x22, 0x84, 0x27, 0x0d, 0xcf, 0x58, 0x7e, 0x25, 0xe0, 0x32,
        0x8a, 0xd3, 0x0b, 0x06, 0xc1,
    ];
    let rtc = lookup(rtc_sha1).unwrap();
    assert_eq!(
        rtc.classification(),
        Classification::Tier1(MapperKind::Mbc3Rtc)
    );
    assert_eq!(rtc.rtc, Some(RtcKind::Mbc3));
}

#[test]
fn rtc_footer_round_trip_and_host_time_normalization() {
    let epoch = 1_800_000_000;
    let live = [63, 15, 31, 255, 0xbe];
    let latched = [33, 22, 11, 0, 0xff];
    let encoded = encode_mbc3_rtc(live, latched, epoch);

    for footer in [encoded.as_slice(), &encoded[..44]] {
        let import = decode_mbc3_rtc(footer, Some(epoch + 5));
        assert_eq!(import.live, [63, 15, 31, 255, 0x80]);
        assert_eq!(import.latched, [33, 22, 11, 0, 0xc1]);
        assert_eq!(import.elapsed_seconds, 5);
        assert_eq!(import.anchor, Some(epoch + 5));
        assert_eq!(import.warning, None);
    }
    let backwards = decode_mbc3_rtc(&encoded, Some(epoch - 1));
    assert_eq!(backwards.elapsed_seconds, 0);
    assert_eq!(backwards.warning, Some(RtcWarning::ClockRegression));
    assert_eq!(decode_mbc3_rtc(&encoded, None).elapsed_seconds, 0);
    assert_eq!(decode_mbc3_rtc(&[], Some(epoch)).live[4], 0xc0);
    assert_eq!(
        decode_mbc3_rtc(&[0; 48], Some(epoch)).warning,
        Some(RtcWarning::MalformedRtcFooter)
    );

    let mut legacy = [0; 13];
    legacy[..5].copy_from_slice(&[0xff, 0, 0, 0, 0x40]);
    legacy[5..].copy_from_slice(&epoch.to_le_bytes());
    for bytes in [legacy.as_slice(), &legacy[..9]] {
        let import = decode_mbc3_rtc(bytes, Some(epoch + 5));
        assert_eq!(import.live, [63, 0, 0, 0, 0x40]);
        assert_eq!(import.latched, import.live);
        assert_eq!(import.elapsed_seconds, 0);
    }
}

#[test]
fn huc3_save_accepts_legacy_clock_and_rejects_bad_epochs() {
    let epoch = 1_800_000_000u64;
    let mut legacy = [0; 17];
    legacy[..8].copy_from_slice(&epoch.to_le_bytes());
    legacy[8..].copy_from_slice(&[0x67, 0x05, 0x34, 0x12, 0x21, 0x04, 0x43, 0x65, 1]);
    let decoded = decode_huc3_rtc(&legacy, Some(epoch + 60));
    assert_eq!(decoded.registers[0x10..0x17], [7, 6, 5, 4, 3, 2, 1]);
    assert_eq!(decoded.registers[0x58..0x60], [1, 2, 4, 3, 4, 5, 6, 1]);
    assert_eq!(decoded.elapsed_seconds, 60);
    let canonical = encode_huc3_rtc(&decoded.registers, epoch);
    let without_host = decode_huc3_rtc(&canonical, None);
    assert_eq!(without_host.registers, decoded.registers);
    assert_eq!(without_host.elapsed_seconds, 0);
    let rejected = decode_huc3_rtc(&encode_huc3_rtc(&decoded.registers, 1), Some(epoch));
    assert_eq!(rejected.warning, Some(RtcWarning::MalformedRtcFooter));
    assert_eq!(rejected.registers[0x10..0x17], [15; 7]);
}

#[test]
fn mbc6_legacy_and_native_save_arrays_have_exact_boundaries() {
    let mut legacy = vec![0x75; MBC6_SRAM_BYTES + MBC6_FLASH_BYTES];
    legacy[MBC6_SRAM_BYTES..].fill(0xa3);
    let decoded = decode_mbc6_save(&legacy).unwrap();
    assert_eq!(decoded.sram.len(), MBC6_SRAM_BYTES);
    assert_eq!(decoded.flash[0], 0xa3);
    assert_eq!(decoded.hidden, None);
    assert!(!decoded.sector_zero_protected);
    let mut extended = decoded.flash.to_vec();
    extended.extend([0x33; MBC6_HIDDEN_BYTES]);
    let mut canonical = encode_mbc6_save(decoded.sram, &extended, true).unwrap();
    let decoded = decode_mbc6_save(&canonical).unwrap();
    assert!(decoded.sector_zero_protected);
    assert_eq!(decoded.sram[0], 0x75);
    assert_eq!(decoded.hidden.unwrap(), [0x33; MBC6_HIDDEN_BYTES]);
    *canonical.last_mut().unwrap() = 2;
    assert_eq!(decode_mbc6_save(&canonical), None);
}

#[test]
fn mmm01_tail_header_precedes_the_primary_header() {
    let mut rom = image(4 * HEAD, 0x0b, 0);
    let start = rom.len() - HEAD;
    // Synthetic CRC preimage for the resolver's 24-byte prefix check.
    rom[start + 0x118..start + 0x11c].copy_from_slice(&0xdc33_6a2c_u32.to_le_bytes());
    rom[start + 0x143] = 0x80;
    rom[start + 0x147] = 0x0c;
    rom[start + 0x149] = 2;
    checksum(&mut rom[start..]);
    let result = resolve(Image::Full(&rom), homebrew("gb")).unwrap();
    assert_eq!(result.profile.mapper, MapperKind::Mmm01);
    assert_eq!(result.profile.ram_bytes, 8192);
    assert_eq!(result.profile.cgb_flag, 0x80);
    assert!(!result.profile.menu_at_start);
}

#[test]
fn mbc7_headers_and_catalogue_resolve_eeprom_geometry() {
    for mapper in [MapperKind::Mbc7, MapperKind::Mbc7Wide] {
        let mut bytes = image(HEAD, 0x22, 0x80);
        if mapper == MapperKind::Mbc7Wide {
            bytes[0x134..0x13b].copy_from_slice(b"CMASTER");
            bytes[0x13f..0x143].copy_from_slice(b"KCEJ");
        }
        checksum(&mut bytes);
        let result = resolve(Image::Full(&bytes), homebrew("gbc")).unwrap();
        let profile = result.profile.require_supported().unwrap();
        assert_eq!(profile.mapper, mapper);
        assert!(profile.battery);
        assert_eq!(profile.ram_bytes, mapper.eeprom_bytes());
        let peripherals = result.capabilities.peripherals;
        assert_eq!(peripherals.eeprom_bytes, mapper.eeprom_bytes());
        assert!(peripherals.tilt);
        assert!(!peripherals.rumble);
    }
    let mut capacities = [0; 2];
    for fact in inventory().map(Result::unwrap) {
        match fact.mapper {
            Some(mapper @ (MapperKind::Mbc7 | MapperKind::Mbc7Wide)) => {
                assert_eq!(fact.classification(), Classification::Tier2(mapper));
                assert_eq!(fact.ram_bytes, mapper.eeprom_bytes());
                assert!(fact.battery && fact.peripherals.tilt && !fact.peripherals.rumble);
                capacities[usize::from(mapper == MapperKind::Mbc7Wide)] += 1;
            }
            Some(MapperKind::Camera) => {
                assert_eq!(
                    fact.classification(),
                    Classification::Tier2(MapperKind::Camera)
                );
            }
            _ => {}
        }
    }
    assert_eq!(capacities, [2, 1]);
}

#[test]
fn pocket_sonar_classification_and_resolution_precedence() {
    assert!(MapperKind::PocketSonar.supported());
    assert!(MapperKind::PocketSonar.tier2());
    assert!(!MapperKind::PocketSonar.tier1());

    let fact = lookup(POCKET_SONAR_SHA1).expect("Pocket Sonar catalogue row");
    assert_eq!(fact.rom_bytes, POCKET_SONAR_ROM_BYTES);
    assert_eq!(fact.mapper, Some(MapperKind::PocketSonar));
    assert_eq!(fact.mapper_name, "POCKET_SONAR");
    assert_eq!(fact.ram_bytes, 0);
    assert!(!fact.battery);
    assert_eq!(fact.preferred_model, PreferredModel::Dmg);
    assert_eq!(fact.set, "GB");
    assert_eq!(
        classify(POCKET_SONAR_SHA1),
        Classification::Tier2(MapperKind::PocketSonar)
    );

    // An ordinary 512 KiB MBC1 image with a different SHA-1 still resolves as MBC1.
    let mut synthetic = image(POCKET_SONAR_ROM_BYTES, 0x01, 0x00);
    synthetic[0x148] = 0x04;
    checksum(&mut synthetic);
    let plain = resolve(Image::Full(&synthetic), homebrew("gb")).unwrap();
    assert_eq!(plain.profile.mapper, MapperKind::Mbc1);
    assert_eq!(plain.profile.provenance, Provenance::Header);

    // Explicit override enables Pocket Sonar on synthetic media, ahead of GBX and header,
    // and enforces default DMG preference and zero save RAM.
    let mut gbx_bytes = image(HEAD, 0x01, 0x80);
    let mut footer = [0u8; 64];
    footer[..4].copy_from_slice(b"MBC1");
    footer[8..12].copy_from_slice(&0x8000u32.to_be_bytes());
    footer[12..16].copy_from_slice(&0x2000u32.to_be_bytes());
    footer[48..52].copy_from_slice(&64u32.to_be_bytes());
    footer[52..56].copy_from_slice(&1u32.to_be_bytes());
    footer[60..].copy_from_slice(b"GBX!");
    gbx_bytes.extend_from_slice(&footer);

    let gbx_only = resolve(Image::Full(&gbx_bytes), Options::default()).unwrap();
    assert_eq!(gbx_only.profile.mapper, MapperKind::Mbc1);
    assert_eq!(gbx_only.profile.provenance, Provenance::GbxFooter);

    let forced_options = Options {
        board_override: Some(BoardOverride {
            mapper: MapperKind::PocketSonar,
            ram_bytes: 0,
            battery: false,
        }),
        ..Options::default()
    };
    let forced = resolve(Image::Full(&gbx_bytes), forced_options).unwrap();
    let profile = forced.profile.require_supported().unwrap();
    assert_eq!(profile.mapper, MapperKind::PocketSonar);
    assert_eq!(profile.ram_bytes, 0);
    assert!(!profile.battery);
    assert_eq!(profile.preferred_model, PreferredModel::Dmg);
    assert_eq!(profile.provenance, Provenance::ExplicitOverride);
    assert_eq!(profile.rom_bytes, HEAD);
}

#[test]
fn tama5_save_accepts_canonical_and_ares_split_rtc_and_rejects_bad_inputs() {
    let epoch = 1_800_000_000u64;
    let mut default = [0u8; 64];
    default[7] = 1;
    default[9] = 1;
    default[0x1a] = 1;
    default[0x23] = 0x0c; // free RAM page sentinel preserved on split import

    // 15-byte ares 24-hour import: 2026-12-21 17:45:39, leap=2, test=0x0a.
    let mut ares_24h = [0u8; 15];
    ares_24h[..7].copy_from_slice(&[0x26, 0x12, 0x21, 0x17, 0x45, 0x39, 0xac]);
    ares_24h[7..].copy_from_slice(&epoch.to_le_bytes());
    let imported = decode_tama5_rtc(&ares_24h, Some(epoch + 90), default);
    assert_eq!(imported.warning, None);
    assert_eq!(imported.anchor, Some(epoch + 90));
    assert_eq!(imported.elapsed_seconds, 90);
    assert_eq!(
        imported.registers[..15],
        [9, 3, 5, 4, 7, 1, 0, 1, 2, 2, 1, 6, 2, 8, 0x0a]
    );
    assert_eq!(imported.registers[0x1a], 1);
    assert_eq!(imported.registers[0x1b], 2);
    assert_eq!(imported.registers[0x23], 0x0c);

    // 15-byte ares 12-hour PM import with clock regression.
    let mut ares_12h = [0u8; 15];
    ares_12h[..7].copy_from_slice(&[0x25, 0x07, 0x04, 0x11, 0x08, 0x05, 0x03]);
    ares_12h[7..].copy_from_slice(&epoch.to_le_bytes());
    let regressed = decode_tama5_rtc(&ares_12h, Some(epoch - 30), default);
    assert_eq!(regressed.warning, Some(RtcWarning::ClockRegression));
    assert_eq!(regressed.elapsed_seconds, 0);
    assert_eq!(regressed.registers[4], 1);
    assert_eq!(regressed.registers[5], 3); // tens=1 | PM(bit 1)
    assert_eq!(regressed.registers[0x1a], 0);
    assert_eq!(regressed.registers[0x1b], 1);

    // Canonical 40-byte round-trip (host_epoch=None, Some, and halted timer).
    let canonical = encode_tama5_rtc(&imported.registers, epoch);
    let no_host = decode_tama5_rtc(&canonical, None, default);
    assert_eq!(no_host.warning, None);
    assert_eq!(no_host.registers, imported.registers);
    assert_eq!(no_host.elapsed_seconds, 0);
    assert_eq!(no_host.anchor, Some(epoch));
    let with_host = decode_tama5_rtc(&canonical, Some(epoch + 45), default);
    assert_eq!(with_host.elapsed_seconds, 45);
    let mut halted_regs = imported.registers;
    halted_regs[13] &= !8;
    let halted = decode_tama5_rtc(
        &encode_tama5_rtc(&halted_regs, epoch),
        Some(epoch + 45),
        default,
    );
    assert_eq!(halted.elapsed_seconds, 0);

    // Reject bad BCD, out-of-range month/hour, and pre-floor epoch.
    let mut bad_bcd = ares_24h;
    bad_bcd[4] = 0x1a;
    let mut bad_month = ares_24h;
    bad_month[1] = 0x13;
    let mut bad_hour = ares_24h;
    bad_hour[3] = 0x24;
    let mut bad_epoch = ares_24h;
    bad_epoch[7..].copy_from_slice(&1u64.to_le_bytes());
    for bad in [bad_bcd, bad_month, bad_hour, bad_epoch] {
        let rejected = decode_tama5_rtc(&bad, Some(epoch), default);
        assert_eq!(rejected.warning, Some(RtcWarning::MalformedRtcFooter));
        assert_eq!(rejected.registers, default);
        assert_eq!(rejected.elapsed_seconds, 0);
    }
}
