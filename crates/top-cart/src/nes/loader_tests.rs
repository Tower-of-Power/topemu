// SPDX-License-Identifier: MPL-2.0

use alloc::{boxed::Box, vec, vec::Vec};

use super::{
    board::Mirroring,
    container::{
        self, AudioKind, Console, ConsoleClass, Container, DiskKind, HardwareFields, Header,
        ImageError, Nametables, NesContainer, OtherMedia, Timing,
    },
    corrections::{self, Correction, Evidence, HeaderlessLayout, TableError},
    loader::{
        self, Diagnostic, GeometryError, Inference, Load, LoadError, Provenance, ResolvedCartridge,
        UnsupportedConsole,
    },
    save::{SaveError, save_checksum},
};

const KIB: usize = 1024;
const SYNTHETIC_HASH: [u8; 32] = [
    0x4f, 0xe7, 0xb5, 0x9a, 0xf6, 0xde, 0x3b, 0x66, 0x5b, 0x67, 0x78, 0x8c, 0xc2, 0xf9, 0x98, 0x92,
    0xab, 0x82, 0x7e, 0xfa, 0xe3, 0xa4, 0x67, 0x34, 0x2b, 0x3b, 0xb4, 0xe3, 0xbc, 0x8e, 0x5b, 0xfe,
];
const EMPTY: HardwareFields = HardwareFields {
    timing: None,
    console: None,
    mapper: None,
    submapper: None,
    mirroring: None,
    prg_ram_bytes: None,
    prg_nvram_bytes: None,
    chr_ram_bytes: None,
    chr_nvram_bytes: None,
    battery: None,
    bus_conflicts: None,
    expansion_audio: None,
    default_expansion_device: None,
};
const PROVISIONAL: Correction = Correction {
    payload_sha256: SYNTHETIC_HASH,
    evidence: Evidence::Compatibility {
        build: "synthetic fixture",
        failure: "baseline fixture",
        recovery: "corrected fixture",
        unknown: "fixture unknown",
    },
    tracking_issue: 624,
    source: "authored zero-filled PRG fixture",
    reason: "exercise timing-only selection",
    fields: HardwareFields {
        timing: Some(Timing::Dendy),
        ..EMPTY
    },
    headerless: None,
};
const BOARD: Correction = Correction {
    payload_sha256: SYNTHETIC_HASH,
    evidence: Evidence::BoardEvidence,
    tracking_issue: 624,
    source: "authored zero-filled PRG fixture",
    reason: "exercise the verified raw split",
    fields: HardwareFields {
        mapper: Some(0),
        chr_ram_bytes: Some(8 * KIB),
        ..EMPTY
    },
    headerless: Some(HeaderlessLayout {
        prg_bytes: 16 * KIB,
        chr_bytes: 0,
    }),
};
static COMPAT_TABLE: &[Correction] = &[PROVISIONAL];
static RAW_TABLE: &[Correction] = &[BOARD, PROVISIONAL];

static DUAL_TIER_TABLE: &[Correction] = &[
    PROVISIONAL,
    Correction {
        fields: HardwareFields {
            timing: Some(Timing::Pal),
            ..BOARD.fields
        },
        ..BOARD
    },
];

fn ines(nes2: bool) -> Vec<u8> {
    let mut image = vec![0; 16 + 16 * KIB];
    image[..4].copy_from_slice(b"NES\x1a");
    image[4] = 1;
    if nes2 {
        image[7] = 8;
        image[11] = 7;
    }
    image
}

fn parsed(bytes: &[u8]) -> Box<container::CartridgeImage<'_>> {
    let Container::Cartridge(image) = container::parse(bytes).unwrap() else {
        panic!("expected a cartridge envelope")
    };
    image
}

fn cart(result: Result<Load<'_>, LoadError>) -> Box<ResolvedCartridge<'_>> {
    let Load::Cartridge(cart) = result.unwrap() else {
        panic!("expected a resolved cartridge")
    };
    cart
}

fn unif() -> Vec<u8> {
    let mut bytes = vec![0; 32];
    bytes[..4].copy_from_slice(b"UNIF");
    bytes[4] = 7;
    bytes
}

fn chunk(image: &mut Vec<u8>, id: [u8; 4], bytes: &[u8]) {
    image.extend_from_slice(&id);
    image.extend_from_slice(&u32::try_from(bytes.len()).unwrap().to_le_bytes());
    image.extend_from_slice(bytes);
}

#[test]
fn clean_ines_defaults_and_legacy_pal_provenance() {
    let mut image = ines(false);
    let ntsc = cart(loader::load(&image, &EMPTY));
    assert_eq!(ntsc.container, NesContainer::Ines1);
    assert_eq!(ntsc.payload_sha256, SYNTHETIC_HASH);
    assert_eq!(ntsc.console.value, Console::Nes);
    assert_eq!(
        ntsc.console.provenance,
        Provenance::Inferred(Inference::AmbiguousNtscConsole)
    );
    assert_eq!(
        ntsc.timing.provenance,
        Provenance::Inferred(Inference::LegacyHeader)
    );
    assert_eq!(
        ntsc.board.mapper.provenance,
        Provenance::Inferred(Inference::LegacyBoard)
    );
    assert_eq!(ntsc.board.chr_ram_bytes.value, 8 * KIB);
    assert!(ntsc.battery_ram().is_none());
    image[9] = 1;
    let pal = cart(loader::load(&image, &EMPTY));
    assert_eq!(pal.timing.value, Timing::Pal);
    assert_eq!(pal.console.provenance, Provenance::Default);
}

#[test]
fn dirty_ines_keeps_exact_raw_header_but_sanitizes_bytes_seven_through_fifteen() {
    for tag in [0xf0, 0x44] {
        let mut image = ines(false);
        image[7] = tag;
        image[8] = 7;
        image[9] = 1;
        image[15] = b'!';
        let dirty = cart(loader::load(&image, &EMPTY));
        assert_eq!(
            dirty.header,
            Some(Header::Ines1 {
                raw: image[..16].try_into().unwrap(),
                dirty: true
            })
        );
        assert_eq!(dirty.board.mapper.value, 0);
        assert_eq!(dirty.board.prg_ram_bytes.value, 0);
        assert_eq!(dirty.effective_timing.value, Timing::Ntsc);
        assert_eq!(dirty.diagnostics, [Diagnostic::DirtyINesHeader]);
    }
}

#[test]
fn ines_zero_prg_count_means_256_banks() {
    let mut image = ines(false);
    image[4] = 0;
    image.resize(16 + 4 * 1024 * KIB, 0);
    assert_eq!(parsed(&image).chips.prg_len(), 4 * 1024 * KIB);
}

#[test]
fn nes2_preserves_all_header_fields_and_noncanonical_regions() {
    let mut image = ines(true);
    image.resize(16 + 512 + 16 * KIB + 8 * KIB + 3, 0);
    image[5] = 1;
    image[6] = 0xc7;
    image[7] = 0xb9;
    image[8] = 0xea;
    image[10] = 0x75;
    image[11] = 0x42;
    image[12] = 3;
    image[13] = 0x62;
    image[14] = 3;
    image[15] = 0x23;
    let parsed = parsed(&image);
    assert_eq!(parsed.fields.mapper, Some(0xabc));
    assert_eq!(parsed.fields.submapper, Some(14));
    assert_eq!(parsed.fields.prg_ram_bytes, Some(2048));
    assert_eq!(parsed.fields.prg_nvram_bytes, Some(8192));
    assert_eq!(parsed.fields.chr_ram_bytes, Some(256));
    assert_eq!(parsed.fields.chr_nvram_bytes, Some(1024));
    assert_eq!(
        parsed.fields.mirroring,
        Some(Nametables::Fixed(Mirroring::Vertical))
    );
    assert_eq!(parsed.fields.battery, Some(true));
    assert_eq!(parsed.fields.timing, Some(Timing::Dendy));
    assert_eq!(parsed.fields.default_expansion_device, Some(0x23));
    assert_eq!(
        parsed.class,
        ConsoleClass::VsSystem {
            ppu: Some(2),
            hardware: Some(6)
        }
    );
    assert_eq!(parsed.trainer.len(), 512);
    assert_eq!(parsed.chips.prg_len(), 16 * KIB);
    assert_eq!(parsed.chips.chr_len(), 8 * KIB);
    assert_eq!(parsed.misc_rom_count, 3);
    assert_eq!(parsed.tail.len(), 3);
}

#[test]
fn nes2_linear_sizes_use_both_upper_nibbles() {
    let mut image = ines(true);
    image[5] = 2;
    image[9] = 0x21;
    let expected = 16 + 257 * 16 * 1024 + 514 * 8 * 1024;
    assert_eq!(
        container::parse(&image),
        Err(ImageError::Truncated {
            expected,
            actual: image.len()
        })
    );
}

#[test]
fn nes2_exponent_multiplier_is_exact_and_refuses_sixty() {
    let mut image = ines(true);
    image[4] = 14 << 2;
    image[5] = (10 << 2) | 2;
    image[9] = 0xff;
    image.resize(16 + 16 * KIB + 5 * KIB, 0);
    assert_eq!(parsed(&image).chips.chr_len(), 5 * KIB);
    image[5] = (60 << 2) | 3;
    assert_eq!(
        container::parse(&image),
        Err(ImageError::RomExponent {
            offset: 5,
            exponent: 60
        })
    );
}

#[test]
fn nes2_rejects_reserved_shift_in_each_memory_field() {
    for offset in [10, 11] {
        for (byte, high_nibble) in [(0x0f, false), (0xf0, true)] {
            let mut image = ines(true);
            image[usize::from(offset)] = byte;
            assert_eq!(
                loader::load(&image, &EMPTY),
                Err(LoadError::InvalidImage(ImageError::RamShift15 {
                    offset,
                    high_nibble
                }))
            );
        }
    }
}

#[test]
fn nes2_console_classes_and_misc_roms_are_typed_refusals() {
    let mut image = ines(true);
    for (flag, expected) in [
        (
            9,
            UnsupportedConsole::VsSystem {
                hardware: Some(6),
                ppu: Some(4),
            },
        ),
        (10, UnsupportedConsole::PlayChoice10),
        (11, UnsupportedConsole::Extended(4)),
    ] {
        image[7] = flag;
        image[13] = 0x64;
        assert_eq!(
            loader::load(&image, &EMPTY),
            Err(LoadError::UnsupportedConsole(expected))
        );
    }
    image[13] = 0;
    assert!(loader::load(&image, &EMPTY).is_ok());
    image[14] = 1;
    assert_eq!(
        container::parse(&image),
        Err(ImageError::MissingMiscRoms {
            count: 1,
            available: 0
        })
    );
    image.push(0);
    assert_eq!(
        loader::load(&image, &EMPTY),
        Err(LoadError::UnsupportedMiscRoms { count: 1 })
    );
}

#[test]
fn ines_legacy_console_bits_are_retained_only_when_clean() {
    let mut image = ines(false);
    for (flag, expected) in [
        (
            1,
            UnsupportedConsole::VsSystem {
                hardware: None,
                ppu: None,
            },
        ),
        (2, UnsupportedConsole::PlayChoice10),
    ] {
        image[7] = flag;
        assert_eq!(
            loader::load(&image, &EMPTY),
            Err(LoadError::UnsupportedConsole(expected))
        );
    }
    image[15] = 1;
    assert!(loader::load(&image, &EMPTY).is_ok());
}

#[test]
fn truncated_header_payload_and_zero_prg_have_distinct_errors() {
    assert_eq!(
        container::parse(b"NES\x1a"),
        Err(ImageError::Truncated {
            expected: 16,
            actual: 4
        })
    );
    let mut image = ines(true);
    image.pop();
    assert_eq!(
        container::parse(&image),
        Err(ImageError::Truncated {
            expected: 16_400,
            actual: 16_399
        })
    );
    image[4] = 0;
    assert_eq!(container::parse(&image), Err(ImageError::ZeroPrgRom));
}

#[test]
fn timing_and_physical_wiring_resolve_independently_for_every_mode() {
    let mut image = ines(true);
    image[15] = 0x03;
    for (code, advertised, effective) in [
        (0, Timing::Ntsc, Timing::Ntsc),
        (1, Timing::Pal, Timing::Pal),
        (2, Timing::MultiRegion, Timing::Ntsc),
        (3, Timing::Dendy, Timing::Dendy),
    ] {
        image[12] = code;
        let resolved = cart(loader::load(&image, &EMPTY));
        assert_eq!(resolved.timing.value, advertised);
        assert_eq!(resolved.effective_timing.value, effective);
        assert_eq!(resolved.console.value, Console::Famicom);
        assert_eq!(resolved.console.provenance, Provenance::Nes2Header);
        assert_eq!(
            resolved.diagnostics,
            [Diagnostic::UnsupportedPeripheral {
                code: 3,
                provenance: Provenance::Nes2Header
            }]
        );
        if code == 2 {
            assert_eq!(
                resolved.effective_timing.provenance,
                Provenance::Inferred(Inference::MultiRegionNtsc)
            );
        }
    }
}

#[test]
fn trainer_and_padding_leave_canonical_hash_unchanged() {
    let mut image = ines(true);
    image[6] = 4;
    image[10] = 7;
    drop(image.splice(16..16, [0x33; 512]));
    image.extend_from_slice(&[0x55; 6]);
    let resolved = cart(loader::load(&image, &EMPTY));
    assert_eq!(resolved.payload_sha256, SYNTHETIC_HASH);
    assert_ne!(resolved.payload_sha256, resolved.container_sha256);
    assert_eq!(resolved.trainer, [0x33; 512]);
    assert_eq!(
        resolved.diagnostics,
        [Diagnostic::TrailingBytes { count: 6 }]
    );
    assert_eq!(
        resolved.to_nrom().err(),
        Some(LoadError::Geometry(GeometryError::Trainer))
    );
}

#[test]
fn unif_uses_index_order_and_preserves_chunk_evidence() {
    let mut image = unif();
    chunk(&mut image, *b"PRGF", &[2; 8 * KIB]);
    chunk(&mut image, *b"MAPR", b" HVC-NROM-128 \0");
    chunk(&mut image, *b"PRG0", &[1; 8 * KIB]);
    chunk(&mut image, *b"MIRR", &[1]);
    chunk(&mut image, *b"TVCI", &[2]);
    chunk(&mut image, *b"NAME", b"fixture (E)\0");
    chunk(&mut image, *b"DINF", &[0; 204]);
    let resolved = cart(loader::load(&image, &EMPTY));
    let Some(Header::Unif(header)) = &resolved.header else {
        panic!("expected UNIF evidence")
    };
    assert_eq!(header.board_name, "HVC-NROM-128");
    assert_eq!(header.revision, 7);
    assert_eq!(header.chunks[0].offset, 32);
    assert_eq!(header.chunks[0].id, *b"PRGF");
    assert_eq!(header.title, Some("fixture (E)"));
    assert!(header.dump_info.is_some());
    assert_eq!(resolved.timing.value, Timing::MultiRegion);
    assert_eq!(resolved.console.value, Console::Famicom);
    let nrom = resolved.to_nrom().unwrap();
    assert_eq!(nrom.peek_prg(0x8000), Some(1));
    assert_eq!(nrom.peek_prg(0xa000), Some(2));
    assert_eq!(nrom.payload_sha256(), resolved.payload_sha256);
    assert_eq!(nrom.mirroring(), Mirroring::Vertical);
}

#[test]
fn unif_rejects_invalid_mapr_dinf_and_duplicate_chips() {
    let mut image = unif();
    chunk(&mut image, *b"PRG0", &[0]);
    assert_eq!(container::parse(&image), Err(ImageError::MissingUnifBoard));
    for (id, value) in [
        (b"MAPR", &b"unterminated"[..]),
        (b"DINF", &[0; 203][..]),
        (b"PRG0", &[1][..]),
    ] {
        let mut malformed = image.clone();
        chunk(&mut malformed, *id, value);
        assert!(
            matches!(container::parse(&malformed), Err(ImageError::InvalidUnifChunk(chunk)) if chunk.id == *id)
        );
    }
    chunk(&mut image, *b"MAPR", b"UNKNOWN-BOARD\0");
    assert!(
        matches!(loader::load(&image, &EMPTY), Err(LoadError::UnsupportedUnifBoard(name)) if name == "UNKNOWN-BOARD")
    );
    image.pop();
    assert!(matches!(
        container::parse(&image),
        Err(ImageError::InvalidUnifChunk(_))
    ));
}

#[test]
fn unif_expansion_audio_selects_famicom_without_a_region_hint() {
    let mut image = unif();
    chunk(&mut image, *b"MAPR", b"SUNSOFT-5B\0");
    chunk(&mut image, *b"PRG0", &vec![0; 32 * KIB]);
    chunk(&mut image, *b"CHR0", &[0; 8 * KIB]);
    let resolved = cart(loader::load(&image, &EMPTY));
    assert_eq!(resolved.board.mapper.value, 69);
    assert!(resolved.board.expansion_audio.value);
    assert!(resolved.diagnostics.is_empty());
    assert_eq!(resolved.console.value, Console::Famicom);
    assert_eq!(
        resolved.console.provenance,
        Provenance::Inferred(Inference::AmbiguousNtscConsole)
    );
}

#[test]
fn mapper_69_submappers_gate_sunsoft_5b_audio() {
    let mut image = ines(true);
    image[4] = 2; // 32 KiB PRG-ROM.
    image[5] = 1; // 8 KiB CHR-ROM.
    image[6] = 0x50;
    image[7] = 0x48; // Mapper 69, NES 2.0.
    image[11] = 0;
    image.resize(16 + 40 * KIB, 0);

    for (submapper, audible, expected_prov, expected_console) in [
        (
            0u8,
            false,
            Provenance::Inferred(Inference::SubmapperZero),
            Console::Nes,
        ),
        (1, true, Provenance::Nes2Header, Console::Famicom),
        (2, false, Provenance::Nes2Header, Console::Nes),
    ] {
        image[8] = submapper << 4;
        let resolved = cart(loader::load(&image, &EMPTY));
        assert_eq!(resolved.board.mapper.value, 69);
        assert_eq!(resolved.board.submapper.value, submapper);
        assert_eq!(resolved.board.expansion_audio.value, audible);
        assert_eq!(resolved.board.expansion_audio.provenance, expected_prov);
        assert_eq!(resolved.console.value, expected_console);
        assert!(resolved.diagnostics.is_empty());
    }

    image[8] = 3 << 4;
    assert_eq!(
        loader::load(&image, &EMPTY),
        Err(LoadError::UnsupportedSubmapper {
            mapper: 69,
            submapper: 3
        })
    );
}

#[test]
fn disk_and_audio_magic_route_away_from_cartridge_execution() {
    let mut fw = vec![0; 16 + 65_500];
    fw[..4].copy_from_slice(b"FDS\x1a");
    fw[4] = 1;
    fw[16..31].copy_from_slice(b"\x01*NINTENDO-HVC*");
    fw[16 + 56] = 2;
    assert_eq!(
        loader::load(&fw, &EMPTY),
        Ok(Load::Other(OtherMedia::Disk {
            kind: DiskKind::FwNesHeadered,
            sides: 1
        }))
    );
    assert_eq!(
        loader::load(&fw[16..], &EMPTY),
        Ok(Load::Other(OtherMedia::Disk {
            kind: DiskKind::FwNesHeaderless,
            sides: 1
        }))
    );
    let mut qd = vec![0; 65_536];
    qd[..15].copy_from_slice(b"\x01*NINTENDO-HVC*");
    qd[58] = 2;
    assert_eq!(
        loader::load(&qd, &EMPTY),
        Ok(Load::Other(OtherMedia::Disk {
            kind: DiskKind::Qd,
            sides: 1
        }))
    );
    qd[58] = 0;
    assert_eq!(container::parse(&qd), Err(ImageError::InvalidDisk));
    for (magic, kind) in [
        (&b"NESM\x1a"[..], AudioKind::Nsf),
        (&b"NSFE"[..], AudioKind::Nsfe),
        (&b"STBX"[..], AudioKind::Stbx),
    ] {
        assert_eq!(
            loader::load(magic, &EMPTY),
            Ok(Load::Other(OtherMedia::Audio(kind)))
        );
    }
}

#[test]
fn raw_catalogue_constructs_nrom_without_overriding_a_supplied_header() {
    use alloc::string::ToString;

    let mut raw = vec![0xab; 32 * KIB];
    raw.resize(40 * KIB, 0x87);
    let found = cart(loader::load(&raw, &EMPTY));
    assert_eq!(found.container, NesContainer::Headerless);
    assert_eq!(found.effective_timing.value, Timing::Pal);
    assert_eq!(
        found.board.mapper.provenance,
        Provenance::HashVerified { issue: 4488 }
    );
    let board = found.to_nrom().unwrap();
    assert_eq!(board.mirroring(), Mirroring::Vertical);
    assert_eq!(board.peek_prg(0x8000), Some(0xab));
    assert_eq!(board.peek_chr(0), 0x87);

    let mut wrapped = vec![0; 16];
    wrapped[..4].copy_from_slice(b"NES\x1a");
    wrapped[4] = 2;
    wrapped[5] = 1;
    wrapped.extend_from_slice(&raw);
    let supplied = cart(loader::load(&wrapped, &EMPTY));
    assert_eq!(supplied.payload_sha256, found.payload_sha256);
    assert_eq!(supplied.effective_timing.value, Timing::Ntsc);
    assert_eq!(
        supplied.to_nrom().unwrap().mirroring(),
        Mirroring::Horizontal
    );

    *raw.last_mut().unwrap() ^= 1;
    let error = loader::load(&raw, &EMPTY).unwrap_err();
    assert_eq!(error, LoadError::ForeignUnidentified);
    assert!(
        error
            .to_string()
            .contains("header or a known payload SHA-256")
    );
}

#[test]
fn raw_catalogue_layouts_are_unique_and_build_supported_boards() {
    for row in corrections::HEADERLESS {
        let found = corrections::lookup(corrections::HEADERLESS, row.payload_sha256).unwrap();
        assert_eq!(found.board, Some(row));
        let layout = row.headerless.unwrap();
        // A synthetic NES 2.0 envelope frames the chips. Supply the row's
        // fields explicitly so every recipe reaches its board constructor.
        let mut bytes = vec![0; 16 + layout.prg_bytes + layout.chr_bytes];
        bytes[..4].copy_from_slice(b"NES\x1a");
        bytes[4] = u8::try_from(layout.prg_bytes / (16 * KIB)).unwrap();
        bytes[5] = u8::try_from(layout.chr_bytes / (8 * KIB)).unwrap();
        bytes[7] = 8;
        let resolved = cart(loader::load(&bytes, &row.fields));
        assert_eq!(resolved.chips.prg_len(), layout.prg_bytes);
        assert_eq!(resolved.chips.chr_len(), layout.chr_bytes);
        match resolved.board.mapper.value {
            0 => resolved.to_nrom().map(drop),
            1 => resolved.to_mmc1().map(drop),
            2 | 3 | 7 => resolved.to_discrete().map(drop),
            4 => resolved.to_mmc3().map(drop),
            other => panic!("missing board check for mapper {other}"),
        }
        .unwrap();
    }
}

#[test]
fn only_verified_hash_and_layout_admit_headerless_images() {
    let mut raw = vec![0; 16 * KIB];
    let choice = HardwareFields {
        mapper: Some(0),
        ..EMPTY
    };
    assert_eq!(container::parse(&raw), Ok(Container::Headerless(&raw)));
    assert_eq!(
        loader::load(&raw, &choice),
        Err(LoadError::ForeignUnidentified)
    );
    assert_eq!(
        loader::load_with_tables(&raw, &choice, &[], COMPAT_TABLE),
        Err(LoadError::ForeignUnidentified)
    );
    let resolved = cart(loader::load_with_tables(&raw, &EMPTY, &[], RAW_TABLE));
    assert_eq!(resolved.container, NesContainer::Headerless);
    assert_eq!(resolved.payload_sha256, SYNTHETIC_HASH);
    assert_eq!(
        resolved.board.mapper.provenance,
        Provenance::HashVerified { issue: 624 }
    );
    assert_eq!(resolved.console.value, Console::Famicom);
    assert_eq!(resolved.board.prg_ram_bytes.provenance, Provenance::Default);
    raw[0] = 1;
    assert_eq!(
        loader::load_with_tables(&raw, &choice, &[], RAW_TABLE),
        Err(LoadError::ForeignUnidentified)
    );
}

#[test]
fn selective_compatibility_correction_yields_to_explicit_and_preserves_lower_tiers() {
    for nes2 in [true, false] {
        let mut image = ines(nes2);
        image[6] = 1;
        image[12] = u8::from(nes2);
        let resolved = cart(loader::load_with_tables(&image, &EMPTY, COMPAT_TABLE, &[]));
        assert_eq!(resolved.timing.value, Timing::Dendy);
        assert!(resolved.timing.conflicting_hints);
        assert_eq!(
            resolved.timing.provenance.label(),
            "chosen by compatibility exception"
        );
        assert_eq!(
            resolved.board.mirroring.value,
            Nametables::Fixed(Mirroring::Vertical)
        );
        assert_eq!(
            resolved.board.mirroring.provenance,
            if nes2 {
                Provenance::Nes2Header
            } else {
                Provenance::Ines1Header
            }
        );
        assert_eq!(
            resolved.board.expansion_audio.provenance,
            Provenance::Default
        );
        let choice = HardwareFields {
            timing: Some(Timing::Ntsc),
            console: Some(Console::AvFamicom),
            ..EMPTY
        };
        let retry = cart(loader::load_with_tables(&image, &choice, COMPAT_TABLE, &[]));
        assert_eq!(retry.timing.value, Timing::Ntsc);
        assert_eq!(retry.timing.provenance, Provenance::Explicit);
        assert!(retry.timing.conflicting_hints);
        assert_eq!(retry.console.value, Console::AvFamicom);
        assert_eq!(retry.board.mirroring, resolved.board.mirroring);
    }
}

#[test]
fn correction_tiers_are_validated_and_board_evidence_wins_per_field() {
    let bad = Correction {
        source: "",
        ..BOARD
    };
    assert_eq!(
        corrections::lookup(&[bad], SYNTHETIC_HASH),
        Err(TableError::MissingProvenance)
    );
    assert_eq!(
        corrections::lookup(&[BOARD, BOARD], SYNTHETIC_HASH),
        Err(TableError::DuplicateTier)
    );
    let bad = Correction {
        headerless: BOARD.headerless,
        ..PROVISIONAL
    };
    assert_eq!(
        corrections::lookup(&[bad], SYNTHETIC_HASH),
        Err(TableError::InvalidHeaderlessLayout)
    );
    let image = ines(true);
    let resolved = cart(loader::load_with_tables(
        &image,
        &EMPTY,
        DUAL_TIER_TABLE,
        &[],
    ));
    assert_eq!(resolved.timing.value, Timing::Pal);
    assert_eq!(
        resolved.timing.provenance,
        Provenance::HashVerified { issue: 624 }
    );
    assert!(resolved.timing.conflicting_hints);
}

#[test]
fn board_refusals_name_the_family_when_the_census_knows_it() {
    use alloc::string::ToString;
    let board = |mapper, submapper| LoadError::UnsupportedBoard { mapper, submapper }.to_string();
    let variant =
        |mapper, submapper| LoadError::UnsupportedSubmapper { mapper, submapper }.to_string();
    assert_eq!(
        board(405, 0),
        "NES cartridge refused: UMC UM6578 console in enhanced mode, mapper 405.0 is unsupported"
    );
    for mapper in [170, 258, 329, 440, 442, 517, 559, 602] {
        let image = board_image(mapper, 0, 8, 0);
        let refusal = loader::load(&image, &EMPTY).unwrap_err().to_string();
        let prefix = "NES cartridge refused: ";
        assert!(refusal.starts_with(prefix), "{refusal}");
        assert!(
            !refusal.starts_with("NES cartridge refused: mapper"),
            "mapper {mapper} has no board name"
        );
    }
    assert!(variant(257, 1).contains("Russian"));
    assert!(variant(116, 3).contains("Huang-1 reset multicart"));
    assert!(variant(163, 1).contains("NJ-YUYIN0106"));
    assert!(variant(178, 3).contains("solder pads"));
    assert_eq!(
        board(1024, 0),
        "NES cartridge refused: mapper 1024.0 is unsupported"
    );
    assert_eq!(
        variant(1, 6),
        "NES cartridge refused: Famicom Network System 2ME, submapper 6 of mapper 1 is unsupported"
    );
    assert_eq!(
        variant(4, 2),
        "NES cartridge refused: submapper 2 of mapper 4 is unsupported"
    );
}

#[test]
fn mapper_355_needs_the_program_of_its_microcontroller() {
    use alloc::string::ToString;

    let mut image = board_image(355, 0, 2, 0);
    image[6] |= 1;
    image[11] = 7;
    let bare = image.clone();
    image[14] = 1;
    image.extend((0..1024_u16).map(|byte| byte.to_le_bytes()[0]));

    let resolved = cart(loader::load(&image, &EMPTY));
    assert!(resolved.diagnostics.is_empty());
    assert_eq!(resolved.mcu_rom.unwrap()[..], image[16 + 32 * KIB..]);
    let board = resolved.to_tier2().unwrap();
    assert_eq!(board.mcu_rom(), resolved.mcu_rom);
    assert_eq!((board.prg_ram_len(), board.chr_len()), (0, 0));
    assert_eq!(
        board.board_identity_bytes(),
        [b'T', 0x63, 1, 0, Mirroring::Vertical as u8, 0, 0]
    );
    // The payload hash of the image covers PRG-ROM; the mounted one also covers the program.
    let mut other = image.clone();
    *other.last_mut().unwrap() ^= 1;
    let other = cart(loader::load(&other, &EMPTY));
    assert_eq!(other.payload_sha256, resolved.payload_sha256);
    let other = other.to_tier2().unwrap().payload_sha256();
    assert_ne!(other, board.payload_sha256());
    assert_ne!(other, resolved.payload_sha256);

    let refused = |image: &[u8], count, bytes| {
        let error = loader::load(image, &EMPTY).unwrap_err();
        assert_eq!(error, LoadError::MicrocontrollerRom { count, bytes });
        assert!(error.to_string().contains("Hwang Shinwei 3D-BLOCK"));
    };
    refused(&bare, 0, 0);
    refused(&image[..image.len() - 1], 1, 1023);
    let mut long = image.clone();
    long.push(0);
    refused(&long, 1, 1025);
    let mut two = image.clone();
    two[14] = 2;
    refused(&two, 2, 1024);

    let mut horizontal = image.clone();
    horizontal[6] &= !1;
    assert!(matches!(
        loader::load(&horizontal, &EMPTY),
        Err(LoadError::Geometry(GeometryError::Mirroring(_)))
    ));
    // UNIF has no chunk for the program.
    let mut image = unif();
    chunk(&mut image, *b"MAPR", b"3D-BLOCK\0");
    chunk(&mut image, *b"PRG0", &vec![0; 32 * KIB]);
    chunk(&mut image, *b"MIRR", &[1]);
    refused(&image, 0, 0);
}

#[test]
fn mapper_148_requires_rom_banks_and_submapper_zero() {
    let mut image = ines(true);
    image[6] = 0x40;
    image[7] = 0x98;
    image[11] = 0;
    for (prg, chr, error) in [
        (1, 1, GeometryError::PrgRom { bytes: 16 * KIB }),
        (6, 1, GeometryError::PrgRom { bytes: 96 * KIB }),
        (2, 0, GeometryError::ChrRom { bytes: 0 }),
        (2, 9, GeometryError::ChrRom { bytes: 72 * KIB }),
    ] {
        image[4] = prg;
        image[5] = chr;
        image.resize(16 + (usize::from(prg) * 16 + usize::from(chr) * 8) * KIB, 0);
        assert_eq!(
            loader::load(&image, &EMPTY),
            Err(LoadError::Geometry(error))
        );
    }
    image[5] = 2;
    image.resize(16 + 48 * KIB, 0);
    image[8] = 0x10;
    assert_eq!(
        loader::load(&image, &EMPTY),
        Err(LoadError::UnsupportedSubmapper {
            mapper: 148,
            submapper: 1
        })
    );
}

#[test]
fn mounted_boards_have_no_refusal_name() {
    use alloc::{format, string::ToString};
    for mapper in 0..=4095 {
        if super::tier2::geometry::profile(mapper).is_some() {
            let refusal = LoadError::UnsupportedBoard {
                mapper,
                submapper: 0,
            };
            assert_eq!(
                refusal.to_string(),
                format!("NES cartridge refused: mapper {mapper}.0 is unsupported")
            );
        }
    }
}

#[test]
fn unlicensed_unif_board_names_resolve_and_mount() {
    for (name, mapper, submapper) in [
        ("UNL-Sachen-8259A", 141, 0),
        ("UNL-Sachen-8259B", 138, 0),
        ("UNL-Sachen-8259C", 139, 0),
        ("UNL-Sachen-8259D", 137, 0),
        ("UNL-Sachen-74LS374N", 150, 0),
        ("UNL-8237", 215, 0),
        ("UNL-8237A", 215, 1),
    ] {
        let mut image = unif();
        let mut board = name.as_bytes().to_vec();
        board.push(0);
        chunk(&mut image, *b"MAPR", &board);
        chunk(&mut image, *b"PRG0", &vec![0; 32 * KIB]);
        chunk(&mut image, *b"CHR0", &[0; 8 * KIB]);
        let resolved = cart(loader::load(&image, &EMPTY));
        assert_eq!(resolved.board.mapper.value, mapper, "{name}");
        assert_eq!(resolved.board.submapper.value, submapper, "{name}");
        assert!(resolved.to_tier2().is_ok(), "{name}");
    }
}

#[test]
fn unknown_board_unknown_submapper_and_invalid_override_are_distinct() {
    let mut image = ines(true);
    image[8] = 4;
    assert_eq!(
        loader::load(&image, &EMPTY),
        Err(LoadError::UnsupportedBoard {
            mapper: 1024,
            submapper: 0
        })
    );
    image[6] = 0x40;
    image[8] = 0x20;
    assert_eq!(
        loader::load(&image, &EMPTY),
        Err(LoadError::UnsupportedSubmapper {
            mapper: 4,
            submapper: 2
        })
    );
    let choice = HardwareFields {
        mapper: Some(0),
        submapper: Some(0),
        ..EMPTY
    };
    let resolved = cart(loader::load(&image, &choice));
    assert!(resolved.conflicting_hints());
    assert!(resolved.to_nrom().is_ok());
    image[4] = 3;
    image.resize(16 + 48 * KIB, 0);
    assert_eq!(
        loader::load(&image, &choice),
        Err(LoadError::Geometry(GeometryError::PrgRom {
            bytes: 48 * KIB
        }))
    );
}

#[test]
fn legacy_mapper_34_geometry_and_bus_conflict_hint() {
    let mut image = ines(false);
    image[4] = 2;
    image[6] = 0x20;
    image[7] = 0x20;
    image.resize(16 + 32 * KIB, 0);
    let bnrom = cart(loader::load(&image, &EMPTY));
    assert_eq!(bnrom.board.submapper.value, 2);
    assert_eq!(
        bnrom.board.submapper.provenance,
        Provenance::Inferred(Inference::SubmapperZero)
    );
    assert!(bnrom.board.bus_conflicts.value);
    image[5] = 1;
    image.resize(16 + 40 * KIB, 0);
    let nina = cart(loader::load(&image, &EMPTY));
    assert_eq!(nina.board.submapper.value, 1);
    assert!(!nina.board.bus_conflicts.value);
}

#[test]
fn gxrom_submapper_zero_infers_conflict_free_writes() {
    let mut image = ines(true);
    image[4] = 2;
    image[5] = 1;
    image[6] = 0x20;
    image[7] = 0x48;
    image[11] = 0;
    image.resize(16 + 40 * KIB, 0);

    let resolved = cart(loader::load(&image, &EMPTY));
    assert_eq!(resolved.board.mapper.value, 66);
    assert_eq!(resolved.board.submapper.value, 0);
    assert!(!resolved.board.bus_conflicts.value);
    assert_eq!(
        resolved.board.bus_conflicts.provenance,
        Provenance::Inferred(Inference::SubmapperZero)
    );
}

#[test]
fn vrc4_accepts_512_kib_chr_rom() {
    let mut image = ines(true);
    image[4] = 2;
    image[5] = 64;
    image[6] = 0x50;
    image[7] = 0x18;
    image[8] = 0x10;
    image[11] = 0;
    image.resize(16 + (32 + 512) * KIB, 0);

    let resolved = cart(loader::load(&image, &EMPTY));
    assert_eq!(resolved.board.mapper.value, 21);
    assert_eq!(resolved.board.submapper.value, 1);
    assert_eq!(resolved.chips.chr_len(), 512 * KIB);

    image[5] = 65;
    image.resize(16 + (32 + 520) * KIB, 0);
    assert_eq!(
        loader::load(&image, &EMPTY),
        Err(LoadError::Geometry(GeometryError::ChrRom {
            bytes: 520 * KIB
        }))
    );
}

#[test]
fn nes2_distinguishes_volatile_and_confirmed_battery_geometry() {
    let mut image = ines(true);
    image[6] = 2;
    image[10] = 5;
    let volatile = cart(loader::load(&image, &EMPTY));
    assert!(volatile.battery_ram().is_none());
    assert_eq!(volatile.diagnostics, [Diagnostic::UnconfirmedPrgBattery]);
    let nrom = volatile.to_nrom().unwrap();
    assert!(!nrom.battery());
    assert_eq!(nrom.prg_ram_len(), 2048);
    image[10] = 0x50;
    let durable = cart(loader::load(&image, &EMPTY));
    let region = durable.battery_ram().unwrap();
    assert_eq!(region.key().bytes, 2048);
    assert_eq!(region.key().aperture_start, 0x6000);
    assert_eq!(region.key().aperture_bytes, 8192);
    assert!(durable.to_nrom().unwrap().battery());
    let zero = region.fresh();
    assert_eq!(&*zero, &[0; 2048]);
    assert_eq!(region.validate(&zero, Some(save_checksum(&zero))), Ok(()));
    assert_eq!(
        region.validate(&zero, Some([0; 32])),
        Err(SaveError::Checksum)
    );
    assert_eq!(
        region.validate(&zero[..2047], None),
        Err(SaveError::Length {
            expected: 2048,
            actual: 2047
        })
    );
    assert_eq!(region.confirmed(&zero).unwrap().bytes(), &*zero);
}

#[test]
fn legacy_battery_requires_declared_size_or_board_evidence() {
    let mut image = ines(false);
    image[6] = 2;
    let unknown = cart(loader::load(&image, &EMPTY));
    assert!(unknown.battery_ram().is_none());
    image[8] = 1;
    assert_eq!(
        cart(loader::load(&image, &EMPTY))
            .battery_ram()
            .unwrap()
            .key()
            .bytes,
        8 * KIB
    );
    let mut image = unif();
    chunk(&mut image, *b"MAPR", b"NES-SOROM\0");
    chunk(&mut image, *b"BATR", &[1]);
    chunk(&mut image, *b"PRG0", &vec![0; 32 * KIB]);
    let sorom = cart(loader::load(&image, &EMPTY));
    assert_eq!(sorom.battery_ram().unwrap().key().bytes, 8 * KIB);
    assert_eq!(sorom.board.prg_ram_bytes.value, 8 * KIB);
}

#[test]
fn mapper_5_mmc5_resolves_exrom_layouts_and_refuses_bad_submapper() {
    let mut rom = vec![0; 16 + 32 * KIB + 8 * KIB];
    rom[..4].copy_from_slice(b"NES\x1a");
    rom[4] = 2;
    rom[5] = 1;
    rom[6] = (5 << 4) | 2;
    rom[7] = 0x08;
    rom[10] = 0x77; // ETROM: 8 KiB battery + 8 KiB volatile

    let resolved = cart(loader::load(&rom, &EMPTY));
    assert_eq!(resolved.board.mapper.value, 5);
    assert_eq!(resolved.board.prg_nvram_bytes.value, 8 * KIB);
    assert_eq!(resolved.board.prg_ram_bytes.value, 8 * KIB);
    assert!(resolved.board.expansion_audio.value);
    assert_eq!(resolved.console.value, Console::Famicom);
    assert_eq!(resolved.battery_ram().unwrap().key().bytes, 8 * KIB);
    let board = resolved.to_mmc5().unwrap();
    assert!(board.battery());
    assert_eq!(board.prg_ram_len(), 16 * KIB);
    assert!(board.extra_prg_ram_block().is_some());

    // Reject nonzero submapper on mapper 5.
    rom[8] = 0x10;
    assert_eq!(
        loader::load(&rom, &EMPTY),
        Err(LoadError::UnsupportedSubmapper {
            mapper: 5,
            submapper: 1
        })
    );

    // UNIF HVC-ETROM resolves mapper 5 with split 8+8 KiB RAM and Famicom console.
    let mut unif_etrom = unif();
    chunk(&mut unif_etrom, *b"MAPR", b"HVC-ETROM\0");
    chunk(&mut unif_etrom, *b"BATR", &[1]);
    chunk(&mut unif_etrom, *b"PRG0", &vec![0; 32 * KIB]);
    chunk(&mut unif_etrom, *b"CHR0", &[0; 8 * KIB]);
    let etrom = cart(loader::load(&unif_etrom, &EMPTY));
    assert_eq!(etrom.board.mapper.value, 5);
    assert_eq!(etrom.console.value, Console::Famicom);
    assert_eq!(etrom.board.prg_nvram_bytes.value, 8 * KIB);
    assert_eq!(etrom.board.prg_ram_bytes.value, 8 * KIB);
    assert!(etrom.to_mmc5().is_ok());
}

// Single-source board geometry and memory identities, NESdev mapper 157.
#[test]
fn datach_header_distinguishes_shared_and_cartridge_eeproms() {
    let mut image = ines(true);
    image[4] = 8;
    image[6] = 0xd0;
    image[7] = 0x98;
    image.resize(16 + 128 * KIB, 0);
    let base = cart(loader::load(&image, &EMPTY));
    let shared = base.internal_battery_ram().unwrap();
    assert_eq!(shared.key().bytes, 256);
    assert_eq!(&*shared.fresh(), &[0xff; 256]);
    assert!(base.battery_ram().is_none());
    assert!(base.to_tier2().is_ok());

    image[6] |= 2;
    let flagged = cart(loader::load(&image, &EMPTY));
    assert!(flagged.battery_ram().is_none());
    assert_eq!(flagged.internal_battery_ram(), Some(shared));
    assert!(
        !flagged
            .diagnostics
            .contains(&Diagnostic::UnconfirmedPrgBattery)
    );

    image[10] = 0x10;
    image[16] = 1;
    let both = cart(loader::load(&image, &EMPTY));
    assert_eq!(both.internal_battery_ram(), Some(shared));
    let extra = both.battery_ram().unwrap();
    assert_eq!(extra.key().payload_sha256, both.payload_sha256);
    assert_eq!(&*extra.fresh(), &[0xff; 128]);
    assert!(both.to_tier2().is_ok());

    // Legacy size units cannot encode either chip (policy, U-3903).
    image[7] = 0x90;
    image[8..16].fill(0);
    let legacy = cart(loader::load(&image, &EMPTY));
    assert_eq!(legacy.battery_ram(), Some(extra));
    image[6] &= !2;
    let legacy = cart(loader::load(&image, &EMPTY));
    assert!(legacy.battery_ram().is_none());
    assert_eq!(legacy.internal_battery_ram(), Some(shared));
}

#[test]
fn datach_refuses_unknown_variants_and_parallel_memory() {
    let mut image = ines(true);
    image[4] = 8;
    image[6] = 0xd0;
    image[7] = 0x98;
    image.resize(16 + 128 * KIB, 0);
    image[8] = 0x10;
    assert!(matches!(
        loader::load(&image, &EMPTY),
        Err(LoadError::UnsupportedSubmapper {
            mapper: 157,
            submapper: 1
        })
    ));
    image[8] = 0;
    for (prg, chr) in [(7, 7), (0x20, 7), (0x11, 7), (0, 0), (0, 8), (0, 0x70)] {
        image[10] = prg;
        image[11] = chr;
        assert!(loader::load(&image, &EMPTY).is_err());
    }
    image[11] = 7;
    image[5] = 1;
    image.resize(16 + 136 * KIB, 0);
    assert!(matches!(
        loader::load(&image, &EMPTY),
        Err(LoadError::Geometry(GeometryError::ChrRom { .. }))
    ));
}

#[test]
fn qta_requires_the_combined_nes2_chips_and_keys_only_cartridge_ram() {
    let mut image = ines(true);
    image[4..12].copy_from_slice(&[40, 16, 0x32, 0x28, 2, 0, 0x77, 7]);
    image.resize(16 + 768 * KIB, 0);
    let resolved = cart(loader::load(&image, &EMPTY));
    let key = resolved.battery_ram().unwrap().key();
    assert_eq!((key.mapper, key.submapper, key.bytes), (547, 0, 8192));
    assert_eq!(key.payload_sha256, resolved.payload_sha256);
    assert!(resolved.internal_battery_ram().is_none());
    let board = resolved.to_tier2().unwrap();
    assert_eq!(board.board_identity_bytes(), [b'T', 0x23, 2, 0, 1, 0, 1]);
    assert_eq!(board.prg_ram_len(), 16 * KIB);
    assert_eq!(board.prg_ram_block().unwrap().len(), 8 * KIB);
    assert_eq!(board.qta_work().unwrap().len(), 8 * KIB);
    assert_eq!(board.qtram().unwrap().len(), 2 * KIB);
    assert_eq!(board.chr_ram_block().unwrap().len(), 8 * KIB);

    for (index, bad) in [
        (6, 0x30),
        (6, 0x3a),
        (8, 0x12),
        (10, 7),
        (10, 0x70),
        (10, 0x78),
        (10, 0x87),
        (11, 0),
        (11, 8),
        (11, 0x77),
    ] {
        let old = image[index];
        image[index] = bad;
        assert!(loader::load(&image, &EMPTY).is_err());
        image[index] = old;
    }
    for (prg, chr) in [(32, 16), (41, 16), (40, 0), (40, 8), (40, 32)] {
        image[4] = prg;
        image[5] = chr;
        image.resize(16 + (usize::from(prg) * 16 + usize::from(chr) * 8) * KIB, 0);
        assert!(matches!(
            loader::load(&image, &EMPTY),
            Err(LoadError::Geometry(
                GeometryError::PrgRom { .. } | GeometryError::ChrRom { .. }
            ))
        ));
    }
}

#[test]
fn karaoke_accepts_base_or_combined_images_without_work_ram() {
    for nes2 in [false, true] {
        let mut image = ines(nes2);
        image[6] = 0xc0;
        image[7] |= 0xb0;
        for banks in [8, 16] {
            image[4] = banks;
            image.resize(16 + usize::from(banks) * 16 * KIB, 0);
            let resolved = cart(loader::load(&image, &EMPTY));
            assert!(resolved.battery_ram().is_none());
            let board = resolved.to_tier2().unwrap();
            assert_eq!(board.board_identity_bytes(), [b'T', 188, 0, 0, 0, 1, 0]);
            assert_eq!(board.prg_ram_len(), 0);
            assert_eq!(board.chr_ram_block().unwrap().len(), 8 * KIB);
        }
    }
}

#[test]
fn karaoke_rejects_partial_chips_extra_memory_and_unknown_variants() {
    let mut image = ines(true);
    image[6] = 0xc0;
    image[7] = 0xb8;
    for banks in [4, 9, 12, 17, 32] {
        image[4] = banks;
        image.resize(16 + usize::from(banks) * 16 * KIB, 0);
        assert!(matches!(
            loader::load(&image, &EMPTY),
            Err(LoadError::Geometry(GeometryError::PrgRom { .. }))
        ));
    }
    image[4] = 8;
    image.truncate(16 + 128 * KIB);
    for (index, bad) in [(6, 0xc8), (8, 0x10), (10, 7), (10, 0x70), (11, 0), (11, 8)] {
        let saved = image[index];
        image[index] = bad;
        assert!(loader::load(&image, &EMPTY).is_err());
        image[index] = saved;
    }
    image[5] = 1;
    image.resize(16 + 136 * KIB, 0);
    assert!(matches!(
        loader::load(&image, &EMPTY),
        Err(LoadError::Geometry(GeometryError::ChrRom { .. }))
    ));
}

#[test]
fn oeka_infers_legacy_pattern_ram_and_preserves_the_tablet_hint() {
    for nes2 in [false, true] {
        let mut image = ines(nes2);
        image[4] = 8;
        image[7] |= 0x60;
        if nes2 {
            image[6] = 1;
            image[11] = 9;
            image[15] = 0x17;
        }
        image.resize(16 + 128 * KIB, 0);
        let resolved = cart(loader::load(&image, &EMPTY));
        assert_eq!(resolved.board.default_expansion_device.value, image[15]);
        let board = resolved.to_tier2().unwrap();
        assert_eq!(board.board_identity_bytes(), [b'T', 96, 0, 0, 1, 1, 0]);
        assert_eq!(board.prg_ram_len(), 0);
        assert_eq!(board.chr_ram_block().unwrap().len(), 32 * KIB);
        assert!(resolved.battery_ram().is_none());
    }
}

#[test]
fn event2_mounts_both_pattern_chips_and_volatile_work_ram() {
    let mut image = ines(true);
    image[4..9].copy_from_slice(&[32, 32, 0xb0, 0x28, 2]);
    image[10] = 8;
    image.resize(16 + 768 * KIB, 0);
    let resolved = cart(loader::load(&image, &EMPTY));
    let board = resolved.to_tier2().unwrap();
    assert_eq!(board.board_identity_bytes(), [b'T', 0x2b, 2, 0, 0, 0, 0]);
    assert_eq!(board.prg_ram_len(), 16 * KIB);
    assert_eq!(board.chr_len(), 256 * KIB);
    assert_eq!(board.chr_ram_block().unwrap().len(), 8 * KIB);
    assert!(resolved.battery_ram().is_none());
}

#[test]
fn oeka_and_event2_refuse_incompatible_chip_sizes_and_variants() {
    for (header, ram, chr_ram) in [([8, 0, 1, 0x68, 0], 0, 9), ([32, 32, 0xb0, 0x28, 2], 8, 7)] {
        let mut image = ines(true);
        image[4..9].copy_from_slice(&header);
        image[10] = ram;
        image[11] = chr_ram;
        for (index, bad) in [
            (4, header[0] / 2),
            (5, header[1] + 1),
            (6, header[2] | 8),
            (6, header[2] | 2),
            (8, header[4] | 0x10),
            (10, 7),
            (10, 0x80),
            (11, 0),
            (11, 8),
            (11, chr_ram | 0x70),
        ] {
            let saved = image[index];
            image[index] = bad;
            image.resize(
                16 + (usize::from(image[4]) * 16 + usize::from(image[5]) * 8) * KIB,
                0,
            );
            assert!(
                loader::load(&image, &EMPTY).is_err(),
                "{header:?} byte {index} = {bad}"
            );
            image[index] = saved;
        }
    }
}

#[test]
fn simple_latches_mount_census_chips_and_reject_wrong_variants() {
    // Submapper, PRG and CHR ROM units, PRG and CHR RAM shifts, conflict flag.
    for (mapper, sub, prg, chr, ram, cram, conflicts) in [
        (27u16, 0u8, 2, 1, 0, 0, false),
        (244, 0, 8, 8, 0, 0, true),
        (285, 0, 8, 0, 0, 7, false),
        (285, 0, 32, 0, 0, 7, false),
        (285, 1, 8, 0, 0, 7, false),
        (285, 1, 32, 0, 0, 7, false),
        (481, 0, 16, 0, 0, 7, false),
        (497, 0, 2, 0, 7, 9, false),
        (521, 0, 9, 0, 0, 7, false),
        (533, 0, 2, 2, 0, 0, true),
        (553, 0, 1, 1, 0, 0, false),
    ] {
        let [lo, hi] = mapper.to_le_bytes();
        let mut image = ines(true);
        image[4..9].copy_from_slice(&[prg, chr, lo << 4, (lo & 0xf0) | 8, hi | (sub << 4)]);
        image[10] = ram;
        image[11] = cram;
        image.resize(16 + (usize::from(prg) * 16 + usize::from(chr) * 8) * KIB, 0);
        let resolved = cart(loader::load(&image, &EMPTY));
        let board = resolved.to_tier2().unwrap();
        let mirror = match mapper {
            27 => Mirroring::OneScreenLow,
            285 => Mirroring::Vertical,
            _ => Mirroring::Horizontal,
        };
        assert_eq!(
            board.board_identity_bytes(),
            [b'T', lo, hi, sub, mirror as u8, u8::from(conflicts), 0]
        );
        assert_eq!(resolved.board.bus_conflicts.value, conflicts);
        assert!(resolved.battery_ram().is_none());
        if matches!(mapper, 27 | 244) {
            let mut legacy = image.clone();
            legacy[7] &= 0xf0;
            let old = cart(loader::load(&legacy, &EMPTY)).to_tier2().unwrap();
            assert_eq!(old.board_identity_bytes(), board.board_identity_bytes());
        }
        if mapper == 285 {
            for banks in [16u8, 24] {
                let mut partial = image.clone();
                partial[4] = banks;
                partial.resize(16 + usize::from(banks) * 16 * KIB, 0);
                assert!(matches!(
                    loader::load(&partial, &EMPTY),
                    Err(LoadError::Geometry(GeometryError::PrgRom { .. }))
                ));
            }
        }
        for (index, bad) in [
            (4, prg + 1),
            (5, chr + 1),
            (6, image[6] | 8),
            (6, image[6] | 2),
            (8, image[8] | 0x20),
            (10, ram ^ 7),
            (11, cram ^ 7),
            (11, cram | 0x70),
        ] {
            let saved = image[index];
            image[index] = bad;
            image.resize(
                16 + (usize::from(image[4]) * 16 + usize::from(image[5]) * 8) * KIB,
                0,
            );
            assert!(
                loader::load(&image, &EMPTY).is_err(),
                "mapper {mapper} byte {index} = {bad}"
            );
            image[index] = saved;
        }
    }
}

#[test]
fn simple_latches_accept_only_unambiguous_unif_names() {
    for (name, prg, mapper, sub) in [
        ("DREAMTECH01", 144, 521, 0),
        ("BMC-GF-401CD", 512, 285, 1),
        ("BMC-A65AS", 512, 285, 0),
    ] {
        let mut image = unif();
        let mut board = name.as_bytes().to_vec();
        board.push(0);
        chunk(&mut image, *b"MAPR", &board);
        chunk(&mut image, *b"PRG0", &vec![0; prg * KIB]);
        chunk(&mut image, *b"MIRR", &[0]);
        let result = loader::load(&image, &EMPTY);
        if name == "BMC-A65AS" {
            assert!(matches!(result, Err(LoadError::UnsupportedUnifBoard(_))));
        } else {
            let resolved = cart(result);
            assert_eq!(resolved.board.mapper.value, mapper);
            assert_eq!(resolved.board.submapper.value, sub);
            assert!(resolved.to_tier2().is_ok());
        }
    }
}

#[test]
fn mmc3_variants_mount_only_the_documented_chip_populations() {
    // PRG and CHR units, PRG memory shifts, CHR-RAM shift.
    for (mapper, prg, chr, ram, cram) in [
        (123u16, 8, 32, 0, 0),
        (123, 16, 32, 0, 0),
        (198, 40, 0, 0x76, 7),
        (219, 8, 16, 0, 0),
        (219, 32, 64, 0, 0),
        (262, 32, 64, 0, 7),
        (263, 8, 32, 0, 0),
        (263, 16, 16, 0, 0),
        (512, 16, 16, 0x70, 7),
    ] {
        let [lo, hi] = mapper.to_le_bytes();
        let flags = (lo << 4) | (u8::from(ram != 0) << 1) | (u8::from(mapper == 262) << 3);
        let mut image = ines(true);
        image[4..9].copy_from_slice(&[prg, chr, flags, (lo & 0xf0) | 8, hi]);
        image[10] = ram;
        image[11] = cram;
        image.resize(16 + (usize::from(prg) * 16 + usize::from(chr) * 8) * KIB, 0);
        let resolved = cart(loader::load(&image, &EMPTY));
        let board = resolved.to_tier2().unwrap();
        let mirror = if mapper == 262 {
            Mirroring::FourScreen
        } else {
            Mirroring::Horizontal
        };
        assert_eq!(
            board.board_identity_bytes(),
            [b'T', lo, hi, 0, mirror as u8, 0, u8::from(ram != 0)]
        );
        assert_eq!(
            board.chr_ram_block().map_or(0, top_state::MemBlock::len),
            usize::from(cram != 0) * 8 * KIB
        );
        if ram != 0 {
            let key = resolved.battery_ram().unwrap().key();
            assert_eq!(
                (key.aperture_start, key.aperture_bytes, key.bytes),
                (0x6000, 0x2000, 8 * KIB)
            );
            assert_eq!(
                board.prg_ram_len(),
                if mapper == 198 { 12 * KIB } else { 8 * KIB }
            );
        } else {
            assert!(resolved.battery_ram().is_none());
        }
        if hi == 0 {
            let mut legacy = image.clone();
            legacy[7] &= 0xf0;
            legacy[10..12].fill(0);
            let old = cart(loader::load(&legacy, &EMPTY)).to_tier2().unwrap();
            assert_eq!(old.board_identity_bytes(), board.board_identity_bytes());
            assert_eq!(old.prg_ram_len(), board.prg_ram_len());
        }
        image[8] |= 0x10;
        assert_eq!(
            loader::load(&image, &EMPTY),
            Err(LoadError::UnsupportedSubmapper {
                mapper,
                submapper: 1
            })
        );
        image[8] = hi;
        for (index, bad) in [
            (4, prg + 1),
            (5, chr + 1),
            (6, flags ^ 8),
            (6, flags ^ 2),
            (10, ram ^ 6),
            (11, cram ^ 7),
            (11, cram | 0x70),
        ] {
            let saved = image[index];
            image[index] = bad;
            image.resize(
                16 + (usize::from(image[4]) * 16 + usize::from(image[5]) * 8) * KIB,
                0,
            );
            assert!(
                loader::load(&image, &EMPTY).is_err(),
                "mapper {mapper} byte {index} = {bad}"
            );
            image[index] = saved;
        }
    }
}

#[test]
fn mmc3_variants_reject_mismatched_rom_pairs() {
    for (mapper, prg, chr) in [(219u16, 8, 64), (219, 16, 32), (263, 8, 16), (263, 16, 32)] {
        let [lo, hi] = mapper.to_le_bytes();
        let mut image = ines(true);
        image[4..9].copy_from_slice(&[prg, chr, lo << 4, (lo & 0xf0) | 8, hi]);
        image[11] = 0;
        image.resize(16 + (usize::from(prg) * 16 + usize::from(chr) * 8) * KIB, 0);
        assert!(matches!(
            loader::load(&image, &EMPTY),
            Err(LoadError::Geometry(
                GeometryError::PrgRom { .. } | GeometryError::ChrRom { .. }
            ))
        ));
    }
}

#[test]
fn mmc3_variants_resolve_unif_names_and_shero_four_screen_ram() {
    for (name, mapper, prg, chr) in [
        ("UNL-H2288", 123, 128, 256),
        ("UNL-SHERO", 262, 512, 512),
        ("UNL-KOF97", 263, 256, 128),
    ] {
        let mut image = unif();
        let mut board = name.as_bytes().to_vec();
        board.push(0);
        chunk(&mut image, *b"MAPR", &board);
        chunk(&mut image, *b"PRG0", &vec![0; prg * KIB]);
        chunk(&mut image, *b"CHR0", &vec![0; chr * KIB]);
        let resolved = cart(loader::load(&image, &EMPTY));
        assert_eq!(resolved.board.mapper.value, mapper);
        assert_eq!(resolved.board.submapper.value, 0);
        let mounted = resolved.to_tier2().unwrap();
        if mapper == 262 {
            assert_eq!(mounted.cold_mirroring(), Mirroring::FourScreen);
            assert_eq!(mounted.chr_ram_block().unwrap().len(), 8192);
        }
    }
}

// Single-source populations from the NES 2.0 database cited in wired_boards.rs.
#[test]
fn wired_boards_require_the_catalogued_memory_and_submapper() {
    for (mapper, prg, chr, ram, cram, mirror) in [
        (158u16, 8, 16, 0, 0, Mirroring::OneScreenLow),
        (298, 8, 16, 0, 0, Mirroring::Vertical),
        (516, 32, 64, 0, 0, Mirroring::Horizontal),
        (523, 32, 64, 0x70, 0, Mirroring::Horizontal),
        (542, 16, 64, 0, 0, Mirroring::Vertical),
        (544, 16, 64, 0x70, 5, Mirroring::OneScreenLow),
    ] {
        let [lo, hi] = mapper.to_le_bytes();
        let battery = u8::from(ram != 0);
        let flags = (lo << 4) | (battery << 1);
        let mut image = ines(true);
        image[4..9].copy_from_slice(&[prg, chr, flags, (lo & 0xf0) | 8, hi]);
        image[10] = ram;
        image[11] = cram;
        image.resize(16 + (usize::from(prg) * 16 + usize::from(chr) * 8) * KIB, 0);
        let resolved = cart(loader::load(&image, &EMPTY));
        let board = resolved.to_tier2().unwrap();
        let id = [b'T', lo, hi, 0, mirror as u8, 0, battery];
        assert_eq!(board.board_identity_bytes(), id);
        assert_eq!(board.prg_ram_len(), usize::from(battery) * 8192);
        assert_eq!(
            board.chr_ram_block().map_or(0, top_state::MemBlock::len),
            usize::from(mapper == 544) * 2048
        );
        if battery == 1 {
            let key = resolved.battery_ram().unwrap().key();
            assert_eq!(
                (key.aperture_start, key.aperture_bytes, key.bytes),
                (0x6000, 0x2000, 8192)
            );
        } else {
            assert!(resolved.battery_ram().is_none());
        }
        if mapper == 158 {
            let mut legacy = image.clone();
            legacy[7] &= 0xf0;
            let old = cart(loader::load(&legacy, &EMPTY)).to_tier2().unwrap();
            assert_eq!(old.board_identity_bytes(), id);
        }
        let conflict = HardwareFields {
            bus_conflicts: Some(true),
            ..EMPTY
        };
        assert_eq!(
            loader::load(&image, &conflict),
            Err(LoadError::Geometry(GeometryError::BusConflicts))
        );
        image[8] |= 0x10;
        assert_eq!(
            loader::load(&image, &EMPTY),
            Err(LoadError::UnsupportedSubmapper {
                mapper,
                submapper: 1
            })
        );
        image[8] = hi;
        for (index, bad) in [
            (4, prg / 2),
            (5, chr / 2),
            (6, flags ^ 8),
            (6, flags ^ 2),
            (10, ram ^ 7),
            (10, ram ^ 0x70),
            (11, cram ^ 5),
            (11, cram | 0x70),
        ] {
            let mut invalid = image.clone();
            invalid[index] = bad;
            invalid
                .truncate(16 + (usize::from(invalid[4]) * 16 + usize::from(invalid[5]) * 8) * KIB);
            assert!(
                loader::load(&invalid, &EMPTY).is_err(),
                "mapper {mapper} accepted byte {index} = {bad}"
            );
        }
    }
}

// Single-source UNIF name from NESdev, NES 2.0 mapper 298.
#[test]
fn tf1201_unif_uses_vrc4b_wiring_and_no_work_ram() {
    let mut image = unif();
    chunk(&mut image, *b"MAPR", b"UNL-TF1201\0");
    chunk(&mut image, *b"PRG0", &vec![0; 128 * KIB]);
    chunk(&mut image, *b"CHR0", &vec![0; 128 * KIB]);
    let resolved = cart(loader::load(&image, &EMPTY));
    assert_eq!(resolved.board.mapper.value, 298);
    assert_eq!(resolved.board.submapper.value, 0);
    let board = resolved.to_tier2().unwrap();
    assert_eq!(board.cold_mirroring(), Mirroring::Vertical);
    assert!(board.prg_ram_block().is_none());
}

// Synthetic NES 2.0 image with ROM sizes in header units.
fn board_image(mapper: u16, sub: u8, prg: u8, chr: u8) -> Vec<u8> {
    let [low, high] = mapper.to_le_bytes();
    let mut image = ines(true);
    image[4..9].copy_from_slice(&[prg, chr, low << 4, (low & 0xf0) | 8, high | (sub << 4)]);
    image[11] = 0;
    image.resize(16 + (usize::from(prg) * 16 + usize::from(chr) * 8) * KIB, 0);
    image
}

#[test]
fn huang_bmw_and_ej_mount_exact_populations_without_work_ram() {
    for (mapper, sub, prg, chr) in [
        (14u16, 0, 16, 64),
        (91, 1, 8, 64),
        (116, 0, 8, 32),
        (116, 0, 8, 64),
        (116, 0, 16, 32),
        (116, 1, 16, 32),
        (116, 2, 8, 16),
        (292, 0, 8, 64),
    ] {
        let image = board_image(mapper, sub, prg, chr);
        let resolved = cart(loader::load(&image, &EMPTY));
        let board = resolved.to_tier2().unwrap();
        let [lo, hi] = mapper.to_le_bytes();
        let id = [b'T', lo, hi, sub, Mirroring::Horizontal as u8, 0, 0];
        assert_eq!(board.board_identity_bytes(), id);
        assert!(board.prg_ram_block().is_none());
        assert!(board.chr_ram_block().is_none());
        assert!(resolved.battery_ram().is_none());
        if matches!((mapper, sub), (14 | 116, 0)) {
            let mut legacy = image.clone();
            legacy[7] &= 0xf0;
            let old = cart(loader::load(&legacy, &EMPTY)).to_tier2().unwrap();
            assert_eq!(old.board_identity_bytes(), id);
        }
        for (byte, bits) in [(6, 2), (6, 8), (10, 7), (10, 0x70), (11, 7), (11, 0x70)] {
            let mut invalid = image.clone();
            invalid[byte] |= bits;
            assert!(loader::load(&invalid, &EMPTY).is_err());
        }
        for fields in [
            HardwareFields {
                mirroring: Some(Nametables::Fixed(Mirroring::OneScreenHigh)),
                ..EMPTY
            },
            HardwareFields {
                bus_conflicts: Some(true),
                ..EMPTY
            },
        ] {
            assert!(matches!(
                loader::load(&image, &fields),
                Err(LoadError::Geometry(_))
            ));
        }
    }
}

#[test]
fn huang_bmw_and_ej_refuse_other_chips_and_unimplemented_variants() {
    for (mapper, sub, prg, chr) in [
        (14, 0, 8, 64),
        (14, 0, 16, 32),
        (91, 1, 16, 64),
        (91, 1, 8, 32),
        (116, 0, 16, 64),
        (116, 0, 8, 48),
        (116, 1, 8, 32),
        (116, 2, 16, 32),
        (292, 0, 16, 64),
        (292, 0, 8, 32),
    ] {
        let image = board_image(mapper, sub, prg, chr);
        assert!(matches!(
            loader::load(&image, &EMPTY),
            Err(LoadError::Geometry(_))
        ));
    }
    for (mapper, submapper) in [(14, 1), (91, 2), (116, 3), (292, 1)] {
        let image = board_image(mapper, submapper, 8, 64);
        assert_eq!(
            loader::load(&image, &EMPTY),
            Err(LoadError::UnsupportedSubmapper { mapper, submapper })
        );
    }
    let old = board_image(91, 0, 16, 64);
    assert!(cart(loader::load(&old, &EMPTY)).to_tier2().is_ok());
}

#[test]
fn sl1632_and_dragonfighter_unif_names_select_the_same_wiring() {
    for (name, mapper, prg) in [("UNL-SL1632", 14, 16), ("UNL-DRAGONFIGHTER", 292, 8)] {
        let mut image = unif();
        let mut label = name.as_bytes().to_vec();
        label.push(0);
        chunk(&mut image, *b"MAPR", &label);
        chunk(&mut image, *b"MIRR", &[0]);
        chunk(&mut image, *b"PRG0", &vec![0; usize::from(prg) * 16 * KIB]);
        chunk(&mut image, *b"CHR0", &vec![0; 512 * KIB]);
        let board = cart(loader::load(&image, &EMPTY)).to_tier2().unwrap();
        let header = board_image(mapper, 0, prg, 64);
        let other = cart(loader::load(&header, &EMPTY)).to_tier2().unwrap();
        assert_eq!(board.board_identity_bytes(), other.board_identity_bytes());
        assert_eq!(board.save_state(), other.save_state());
    }
}

#[test]
fn pegasus_future_and_education_mount_only_the_documented_chips() {
    for (mapper, sub, prg, chr, ram, cram) in [
        (104u16, 0, 80, 0, 0, 7),
        (117, 0, 8, 16, 0, 0),
        (117, 0, 16, 32, 0, 0),
        (257, 2, 32, 0, 7, 7),
        (514, 0, 64, 0, 0, 7),
        (514, 0, 64, 0, 7, 7),
        (560, 0, 4, 16, 7, 0),
        (560, 1, 4, 16, 7, 0),
    ] {
        let mut image = board_image(mapper, sub, prg, chr);
        image[6] |= u8::from(!matches!(mapper, 117 | 514));
        image[10] = ram;
        image[11] = cram;
        let resolved = cart(loader::load(&image, &EMPTY));
        let board = resolved.to_tier2().unwrap();
        let [lo, hi] = mapper.to_le_bytes();
        let mirror = u8::from(mapper != 514);
        assert_eq!(
            board.board_identity_bytes(),
            [b'T', lo, hi, sub, mirror, 0, 0]
        );
        assert_eq!(board.prg_ram_len(), if mapper >= 257 { 8192 } else { 0 });
        assert!(resolved.battery_ram().is_none());

        for (byte, bad) in [
            (4, prg - 1),
            (4, prg + 1),
            (5, if chr == 0 { 2 } else { chr - 1 }),
            (5, chr + 1),
            (6, image[6] | 2),
            (6, image[6] | 8),
            (10, 6),
            (10, 0x70),
            (11, 6),
            (11, 0x70),
        ] {
            let mut other = image.clone();
            other[byte] = bad;
            other.resize(
                16 + (usize::from(other[4]) * 16 + usize::from(other[5]) * 8) * KIB,
                0,
            );
            assert!(
                loader::load(&other, &EMPTY).is_err(),
                "{mapper}.{sub} byte {byte} = {bad}"
            );
        }
        image[8] = 0xf0 | hi;
        assert_eq!(
            loader::load(&image, &EMPTY),
            Err(LoadError::UnsupportedSubmapper {
                mapper,
                submapper: 15
            })
        );
    }
    for (prg, chr) in [(8, 32), (16, 16)] {
        let wrong_pair = board_image(117, 0, prg, chr);
        assert!(matches!(
            loader::load(&wrong_pair, &EMPTY),
            Err(LoadError::Geometry(GeometryError::ChrRom { .. }))
        ));
    }
}

#[test]
fn pec586_size_inference_keeps_the_russian_variant_refused() {
    for (sub, prg) in [(0, 8), (1, 8), (1, 32)] {
        let image = board_image(257, sub, prg, 0);
        assert_eq!(
            loader::load(&image, &EMPTY),
            Err(LoadError::UnsupportedSubmapper {
                mapper: 257,
                submapper: 1
            })
        );
    }
    let mut image = board_image(257, 0, 32, 0);
    image[10..12].fill(7);
    let inferred = cart(loader::load(&image, &EMPTY));
    assert_eq!(inferred.board.submapper.value, 2);
    assert_eq!(
        inferred.board.submapper.provenance,
        Provenance::Inferred(Inference::SubmapperZero)
    );
    let id = inferred.to_tier2().unwrap().board_identity_bytes();
    image[8] |= 0x20;
    let explicit = cart(loader::load(&image, &EMPTY));
    assert_eq!(explicit.to_tier2().unwrap().board_identity_bytes(), id);
}

#[test]
fn last_census_boards_validate_chips_saves_and_unif_name() {
    // 249 needs every scrambled address line: 256 or 512 KiB PRG, 256 KiB CHR.
    for (prg, chr, ok) in [
        (16, 32, true),
        (32, 32, true),
        (8, 32, false),
        (16, 16, false),
        (16, 64, false),
    ] {
        let image = board_image(249, 0, prg, chr);
        assert_eq!(loader::load(&image, &EMPTY).is_ok(), ok, "{prg} {chr}");
    }
    let mut image = board_image(249, 0, 16, 32);
    image[6] |= 2;
    image[10] = 0x70;
    let saved = cart(loader::load(&image, &EMPTY));
    assert!(saved.battery_ram().is_some());
    assert_eq!(saved.to_tier2().unwrap().prg_ram_len(), 8 * KIB);
    image[10] = 0x90;
    assert!(loader::load(&image, &EMPTY).is_err());
    // A legacy header cannot state the RAM: mount 8 KiB.
    image[7] &= 0xf0;
    image[10] = 0;
    let legacy = cart(loader::load(&image, &EMPTY));
    assert_eq!(legacy.to_tier2().unwrap().prg_ram_len(), 8 * KIB);

    // 178.2 has the chips of 178.0.
    let mut image = board_image(178, 2, 128, 0);
    image[11] = 7;
    for (byte, ram, ok) in [
        (0, 0, true),
        (0x70, 8, true),
        (0x90, 32, true),
        (0x60, 0, false),
    ] {
        image[10] = byte;
        image[6] = (image[6] & !2) | if byte == 0 { 0 } else { 2 };
        let result = loader::load(&image, &EMPTY);
        assert_eq!(result.is_ok(), ok, "{byte:02x}");
        if ok {
            assert_eq!(cart(result).to_tier2().unwrap().prg_ram_len(), ram * KIB);
        }
    }

    // 328 has 16 + 2 KiB, which only the NES 2.0 exponent form or UNIF can state.
    let mut image = unif();
    chunk(&mut image, *b"MAPR", b"UNL-RT-01\0");
    chunk(&mut image, *b"PRG0", &vec![0; 16 * KIB]);
    chunk(&mut image, *b"CHR0", &vec![0; 2 * KIB]);
    chunk(&mut image, *b"MIRR", &[1]);
    let resolved = cart(loader::load(&image, &EMPTY));
    assert_eq!(resolved.board.mapper.value, 328);
    assert!(resolved.battery_ram().is_none());
    let board = resolved.to_tier2().unwrap();
    assert_eq!(
        board.board_identity_bytes(),
        [b'T', 0x48, 1, 0, Mirroring::Vertical as u8, 0, 0]
    );
    assert_eq!(board.prg_ram_len(), 0);
}

#[test]
fn tranche6_boards_validate_geometry_saves_and_unif_mapping() {
    // 4.5 (MMC3 + T9552) with optional 8 KiB battery PRG-RAM.
    let mut t9552 = board_image(4, 5, 16, 32);
    t9552[6] |= 2;
    t9552[10] = 0x70;
    let resolved = cart(loader::load(&t9552, &EMPTY));
    assert_eq!(resolved.battery_ram().unwrap().key().bytes, 8 * KIB);
    assert!(resolved.to_tier2().is_ok());

    // 164.0 with simultaneous 2 KiB volatile PRG-RAM and 512 B 93C66 EEPROM.
    let mut m164 = board_image(164, 0, 32, 0);
    m164[6] |= 2;
    m164[10] = 0x35; // 512 B NVRAM (shift 3) + 2 KiB volatile RAM (shift 5)
    m164[11] = 7;
    let resolved = cart(loader::load(&m164, &EMPTY));
    let region = resolved.battery_ram().unwrap();
    assert_eq!(region.key().bytes, 512);
    assert_eq!(&*region.fresh(), &[0xff; 512]);
    let board = resolved.to_tier2().unwrap();
    assert_eq!(board.prg_ram_len(), 512 + 2 * KIB);
    assert!(board.extra_prg_ram_block().is_some());

    // 558.0: 512 B 93C66 EEPROM vs 8 KiB battery SRAM (mutually exclusive).
    let mut m558_eep = board_image(558, 0, 32, 0);
    m558_eep[6] |= 2;
    m558_eep[10] = 0x30;
    m558_eep[11] = 7;
    let resolved = cart(loader::load(&m558_eep, &EMPTY));
    assert_eq!(&*resolved.battery_ram().unwrap().fresh(), &[0xff; 512]);
    assert!(resolved.to_tier2().is_ok());

    let mut m558_sram = board_image(558, 0, 64, 0);
    m558_sram[6] |= 2;
    m558_sram[10] = 0x70;
    m558_sram[11] = 7;
    let resolved = cart(loader::load(&m558_sram, &EMPTY));
    assert_eq!(&*resolved.battery_ram().unwrap().fresh(), &[0; 8 * KIB]);
    assert!(resolved.to_tier2().is_ok());

    // Both volatile and battery RAM together are rejected on 558.0.
    m558_eep[10] = 0x37;
    assert!(matches!(
        loader::load(&m558_eep, &EMPTY),
        Err(LoadError::Geometry(GeometryError::PrgMemory { .. }))
    ));

    // 168.0 (RacerMate): 64 KiB PRG, vertical mirroring, 32K+32K or 0+64K CHR-RAM.
    for chr_byte in [0x99u8, 0xa0] {
        let mut m168 = board_image(168, 0, 4, 0);
        m168[6] |= 3; // vertical + battery
        m168[11] = chr_byte;
        let resolved = cart(loader::load(&m168, &EMPTY));
        assert!(resolved.battery_ram().is_none());
        let board = resolved.to_tier2().unwrap();
        assert_eq!(board.chr_ram_block().unwrap().len(), 64 * KIB);
    }
    let mut m168_bad_mir = board_image(168, 0, 4, 0);
    m168_bad_mir[6] |= 2; // horizontal instead of vertical
    m168_bad_mir[11] = 0x99;
    assert!(matches!(
        loader::load(&m168_bad_mir, &EMPTY),
        Err(LoadError::Geometry(GeometryError::Mirroring(_)))
    ));

    // 178.1 (IR sensor): no PRG-RAM permitted.
    let mut m178 = board_image(178, 1, 32, 0);
    m178[11] = 7;
    assert!(cart(loader::load(&m178, &EMPTY)).to_tier2().is_ok());
    m178[10] = 7;
    assert!(matches!(
        loader::load(&m178, &EMPTY),
        Err(LoadError::Geometry(GeometryError::PrgMemory { .. }))
    ));

    // 208.0 (max 128 KiB PRG) and 208.1 (up to 512 KiB PRG).
    assert!(
        cart(loader::load(&board_image(208, 0, 8, 32), &EMPTY))
            .to_tier2()
            .is_ok()
    );
    assert!(matches!(
        loader::load(&board_image(208, 0, 16, 32), &EMPTY),
        Err(LoadError::Geometry(GeometryError::PrgRom { .. }))
    ));
    assert!(
        cart(loader::load(&board_image(208, 1, 16, 32), &EMPTY))
            .to_tier2()
            .is_ok()
    );

    // 513.0 (Sachen SA-9602B): 1536 KiB PRG, 32 KiB CHR-NVRAM, and UNIF UNL-SA-9602B.
    let mut m513 = board_image(513, 0, 96, 0);
    m513[6] |= 2;
    m513[11] = 0x90;
    let resolved = cart(loader::load(&m513, &EMPTY));
    let board = resolved.to_tier2().unwrap();
    assert_eq!(board.chr_ram_block().unwrap().len(), 32 * KIB);

    let mut u513 = unif();
    chunk(&mut u513, *b"MAPR", b"UNL-SA-9602B\0");
    chunk(&mut u513, *b"BATR", &[1]);
    chunk(&mut u513, *b"PRG0", &vec![0; 1536 * KIB]);
    let resolved_u513 = cart(loader::load(&u513, &EMPTY));
    assert_eq!(resolved_u513.board.mapper.value, 513);
    assert_eq!(resolved_u513.board.chr_nvram_bytes.value, 32 * KIB);
    assert!(resolved_u513.to_tier2().is_ok());
}

#[test]
fn jy_company_boards_validate_geometry_saves_and_mirroring() {
    // J.Y. Company ASIC (90.0, 209.0, 211.0): PRG up to 2048 KiB, CHR ROM up to 2048 KiB
    // or 8 KiB CHR-RAM, optional 8 KiB PRG-RAM/NVRAM, mapper-controlled mirroring.
    for mapper in [90, 209, 211] {
        let std_rom = board_image(mapper, 0, 16, 32);
        let resolved = cart(loader::load(&std_rom, &EMPTY));
        assert!(resolved.to_tier2().is_ok());

        // Optional 8 KiB battery WRAM.
        let mut with_wram = board_image(mapper, 0, 8, 16);
        with_wram[6] |= 2;
        with_wram[10] = 0x70;
        let resolved_wram = cart(loader::load(&with_wram, &EMPTY));
        assert_eq!(resolved_wram.board.prg_nvram_bytes.value, 8 * KIB);
        assert!(resolved_wram.to_tier2().is_ok());

        // 8 KiB CHR-RAM when CHR-ROM is absent.
        let mut chr_ram = board_image(mapper, 0, 16, 0);
        chr_ram[11] = 7;
        assert!(cart(loader::load(&chr_ram, &EMPTY)).to_tier2().is_ok());

        // Refuse unsupported submapper 1, 16 KiB PRG-RAM, and four-screen mirroring.
        assert!(matches!(
            loader::load(&board_image(mapper, 1, 16, 32), &EMPTY),
            Err(LoadError::UnsupportedSubmapper { .. })
        ));
        let mut bad_ram = board_image(mapper, 0, 8, 16);
        bad_ram[10] = 0x08;
        assert!(matches!(
            loader::load(&bad_ram, &EMPTY),
            Err(LoadError::Geometry(GeometryError::PrgMemory { .. }))
        ));
        let mut bad_mir = board_image(mapper, 0, 8, 16);
        bad_mir[6] |= 8;
        assert!(matches!(
            loader::load(&bad_mir, &EMPTY),
            Err(LoadError::Geometry(GeometryError::Mirroring(_)))
        ));
    }

    // Large 2048 KiB PRG + 2040 KiB non-power-of-two CHR on Mapper 90.0.
    let large90 = board_image(90, 0, 128, 255);
    assert!(cart(loader::load(&large90, &EMPTY)).to_tier2().is_ok());
}

#[test]
fn noraebang_515_validates_geometry_expansion_audio_and_mirroring() {
    // Family Noraebang (515.0): 1024..=3072 KiB PRG (16 KiB steps), 8 KiB CHR-RAM,
    // fixed V/H mirroring, no PRG-RAM/battery, no bus conflicts, expansion audio enabled.
    for prg_16k in [64u8, 72, 96, 192] {
        let mut image = board_image(515, 0, prg_16k, 0);
        image[6] |= 1; // vertical mirroring
        image[11] = 7; // 8 KiB CHR-RAM
        let resolved = cart(loader::load(&image, &EMPTY));
        assert!(resolved.board.expansion_audio.value);
        assert_eq!(resolved.console.value, Console::Famicom);
        assert_eq!(resolved.board.chr_ram_bytes.value, 8 * KIB);
        assert!(resolved.to_tier2().is_ok());
    }

    // Refuse unsupported submapper 1.
    let mut bad_sub = board_image(515, 1, 64, 0);
    bad_sub[11] = 7;
    assert!(matches!(
        loader::load(&bad_sub, &EMPTY),
        Err(LoadError::UnsupportedSubmapper {
            mapper: 515,
            submapper: 1
        })
    ));

    // Refuse PRG < 1024 KiB and PRG > 3072 KiB.
    let mut too_small = board_image(515, 0, 63, 0);
    too_small[11] = 7;
    assert!(matches!(
        loader::load(&too_small, &EMPTY),
        Err(LoadError::Geometry(GeometryError::PrgRom { .. }))
    ));
    let mut too_large = board_image(515, 0, 193, 0);
    too_large[11] = 7;
    assert!(matches!(
        loader::load(&too_large, &EMPTY),
        Err(LoadError::Geometry(GeometryError::PrgRom { .. }))
    ));

    // Refuse CHR-ROM, PRG-RAM, battery, and four-screen mirroring.
    let bad_chr = board_image(515, 0, 64, 1);
    assert!(matches!(
        loader::load(&bad_chr, &EMPTY),
        Err(LoadError::Geometry(GeometryError::ChrRom { .. }))
    ));
    let mut bad_wram = board_image(515, 0, 64, 0);
    bad_wram[10] = 0x07;
    bad_wram[11] = 7;
    assert!(matches!(
        loader::load(&bad_wram, &EMPTY),
        Err(LoadError::Geometry(GeometryError::PrgMemory { .. }))
    ));
    let mut bad_battery = board_image(515, 0, 64, 0);
    bad_battery[6] |= 2;
    bad_battery[11] = 7;
    assert!(matches!(
        loader::load(&bad_battery, &EMPTY),
        Err(LoadError::Geometry(GeometryError::PrgMemory { .. }))
    ));
    let mut bad_mir = board_image(515, 0, 64, 0);
    bad_mir[6] |= 8;
    bad_mir[11] = 7;
    assert!(matches!(
        loader::load(&bad_mir, &EMPTY),
        Err(LoadError::Geometry(GeometryError::Mirroring(_)))
    ));
}
