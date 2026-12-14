// SPDX-License-Identifier: MPL-2.0
//! Integration tests for `.tfi`, `.vgi`, `.eif` and `.y12` patch IO.
//!
//! All expected byte arrays below are literal and hand-derived from
//! the format specification (operator slot order `S1, S3, S2, S4`),
//! not produced by the exporter under test.
use std::collections::BTreeMap;
use top_music::format::validate_song;
use top_music::patch::{
    Error, PatchFormat, Y12Metadata, export_eif, export_patch, export_y12, import_patch,
};
use top_music::{
    Expansion, FmInstrument, Id, Instrument, Operator, RenderProfile, Row, SCHEMA, Song, Subsong,
    System,
};

/// Source instrument: every operator differs in every field, so an
/// OP2/OP3 swap (or any other slot confusion) is visible. Musical
/// order `[OP1, OP2, OP3, OP4]`:
///
/// - OP1: detune 7, mult 1, tl 10, rs 1, ar 20, am T, dec 11, sr 12, sl 3, rel 4, ssg 9
/// - OP2: detune 4 (-0), mult 2, tl 20, rs 2, ar 21, am F, dec 13, sr 14, sl 6, rel 7, ssg 10
/// - OP3: detune 0, mult 3, tl 30, rs 3, ar 22, am T, dec 15, sr 16, sl 9, rel 10, ssg 11
/// - OP4: detune 2, mult 4, tl 40, rs 0, ar 23, am F, dec 17, sr 18, sl 12, rel 13, ssg 12
fn source_fm() -> FmInstrument {
    FmInstrument {
        algorithm: 6,
        feedback: 5,
        ams: 2,
        fms: 3,
        operators: [
            Operator {
                detune: 7,
                multiplier: 1,
                tl: 10,
                rate_scale: 1,
                attack: 20,
                am: true,
                decay: 11,
                sustain_rate: 12,
                sustain_level: 3,
                release: 4,
                ssg_eg: 9,
            },
            Operator {
                detune: 4,
                multiplier: 2,
                tl: 20,
                rate_scale: 2,
                attack: 21,
                am: false,
                decay: 13,
                sustain_rate: 14,
                sustain_level: 6,
                release: 7,
                ssg_eg: 10,
            },
            Operator {
                detune: 0,
                multiplier: 3,
                tl: 30,
                rate_scale: 3,
                attack: 22,
                am: true,
                decay: 15,
                sustain_rate: 16,
                sustain_level: 9,
                release: 10,
                ssg_eg: 11,
            },
            Operator {
                detune: 2,
                multiplier: 4,
                tl: 40,
                rate_scale: 0,
                attack: 23,
                am: false,
                decay: 17,
                sustain_rate: 18,
                sustain_level: 12,
                release: 13,
                ssg_eg: 12,
            },
        ],
        macros: BTreeMap::new(),
    }
}

/// `.tfi` import of `source_fm`: ams/fms dropped, AM dropped, OP2
/// detune `-0` (4) normalized to `+0` (0).
fn expected_tfi_fm() -> FmInstrument {
    let mut fm = source_fm();
    fm.ams = 0;
    fm.fms = 0;
    for op in &mut fm.operators {
        op.am = false;
    }
    fm.operators[1].detune = 0;
    fm
}

/// `.vgi` import: ams/fms and AM kept, OP2 detune normalized.
fn expected_vgi_fm() -> FmInstrument {
    let mut fm = source_fm();
    fm.operators[1].detune = 0;
    fm
}

/// `.eif`/`.y12` import: ams/fms dropped, raw detune (incl. `-0`) kept.
fn expected_eif_fm() -> FmInstrument {
    let mut fm = source_fm();
    fm.ams = 0;
    fm.fms = 0;
    fm
}

// Hand-derived literals for source_fm(). File operator order is
// S1, S3, S2, S4 = musical [OP1, OP3, OP2, OP4].
// Linear detunes: OP1 YM7->0, OP3 YM0->3, OP2 YM4->3, OP4 YM2->5.
const TFI_BYTES: [u8; 42] = [
    6, 5, // algorithm, feedback
    1, 0, 10, 1, 20, 11, 12, 4, 3, 9, // OP1
    3, 3, 30, 3, 22, 15, 16, 10, 9, 11, // OP3
    2, 3, 20, 2, 21, 13, 14, 7, 6, 10, // OP2
    4, 5, 40, 0, 23, 17, 18, 13, 12, 12, // OP4
];

const VGI_BYTES: [u8; 43] = [
    6, 5, 0x23, // algorithm, feedback, (ams 2 << 4) | fms 3
    1, 0, 10, 1, 20, 0x8B, 12, 4, 3, 9, // OP1 (am | decay 11)
    3, 3, 30, 3, 22, 0x8F, 16, 10, 9, 11, // OP3 (am | decay 15)
    2, 3, 20, 2, 21, 13, 14, 7, 6, 10, // OP2
    4, 5, 40, 0, 23, 17, 18, 13, 12, 12, // OP4
];

const EIF_BYTES: [u8; 29] = [
    0x2E, // (feedback 5 << 3) | algorithm 6
    0x71, 0x03, 0x42, 0x24, // $30 detune/mult: OP1, OP3, OP2, OP4
    10, 30, 20, 40, // $40 tl
    0x54, 0xD6, 0x95, 0x17, // $50 rs/attack: OP1, OP3, OP2, OP4
    0x8B, 0x8F, 13, 17, // $60 am/decay
    12, 16, 14, 18, // $70 sustain_rate
    0x34, 0x9A, 0x67, 0xCD, // $80 sustain_level/release
    9, 11, 10, 12, // $90 ssg_eg
];

fn y12_metadata() -> Y12Metadata {
    Y12Metadata {
        name: "TestPatch".to_string(),
        dumper: "TopEmu".to_string(),
        game: "Game X".to_string(),
    }
}

const Y12_BYTES: [u8; 128] = [
    // OP1 block
    0x71, 10, 0x54, 0x8B, 12, 0x34, 9, 0, 0, 0, 0, 0, 0, 0, 0, 0, // OP3 block
    0x03, 30, 0xD6, 0x8F, 16, 0x9A, 11, 0, 0, 0, 0, 0, 0, 0, 0, 0, // OP2 block
    0x42, 20, 0x95, 13, 14, 0x67, 10, 0, 0, 0, 0, 0, 0, 0, 0, 0, // OP4 block
    0x24, 40, 0x17, 17, 18, 0xCD, 12, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    // channel: algorithm, feedback, padding
    6, 5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // name "TestPatch"
    84, 101, 115, 116, 80, 97, 116, 99, 104, 0, 0, 0, 0, 0, 0, 0, // dumper "TopEmu"
    84, 111, 112, 69, 109, 117, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // game "Game X"
    71, 97, 109, 101, 32, 88, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];

fn song_with(fm: FmInstrument) -> Song {
    let patterns: Vec<BTreeMap<Id, Vec<Row>>> = (0..10)
        .map(|_| BTreeMap::from([(Id(0), vec![Row::default()])]))
        .collect();
    Song {
        version: SCHEMA,
        engine: 1,
        render_profile: RenderProfile::Ntsc,
        target: System::Md,
        expansion: Expansion::None,
        pwm_rate: None,
        instruments: BTreeMap::from([(Id(1), Instrument::Fm(fm))]),
        samples: BTreeMap::new(),
        subsongs: vec![Subsong {
            speed: 6,
            grooves: BTreeMap::new(),
            orders: vec![vec![Id(0); 10]],
            patterns,
        }],
        ext: toml::Table::new(),
    }
}

#[test]
fn patch_format_helpers() {
    assert_eq!(PatchFormat::Tfi.extension(), "tfi");
    assert_eq!(PatchFormat::Vgi.extension(), "vgi");
    assert_eq!(PatchFormat::Eif.extension(), "eif");
    assert_eq!(PatchFormat::Y12.extension(), "y12");
    assert_eq!(PatchFormat::Tfi.byte_len(), 42);
    assert_eq!(PatchFormat::Vgi.byte_len(), 43);
    assert_eq!(PatchFormat::Eif.byte_len(), 29);
    assert_eq!(PatchFormat::Y12.byte_len(), 128);
    for format in [
        PatchFormat::Tfi,
        PatchFormat::Vgi,
        PatchFormat::Eif,
        PatchFormat::Y12,
    ] {
        assert_eq!(
            PatchFormat::from_extension(format.extension()),
            Some(format)
        );
        assert_eq!(
            PatchFormat::from_extension(&format.extension().to_uppercase()),
            Some(format)
        );
        assert_eq!(
            PatchFormat::from_extension(&format!(".{}", format.extension())),
            Some(format)
        );
        assert_eq!(
            PatchFormat::from_extension(&format!(".{}", format.extension().to_uppercase())),
            Some(format)
        );
    }
    assert_eq!(PatchFormat::from_extension(""), None);
    assert_eq!(PatchFormat::from_extension("tfi2"), None);
    assert_eq!(PatchFormat::from_extension(".vOP"), None);
    assert_eq!(PatchFormat::from_extension("..tfi"), None);
}

#[test]
fn tfi_matches_literal_bytes_both_ways() {
    let fm = source_fm();
    assert_eq!(export_patch(PatchFormat::Tfi, &fm).unwrap(), TFI_BYTES);
    let imported = import_patch(PatchFormat::Tfi, &TFI_BYTES).unwrap();
    assert_eq!(imported.instrument, expected_tfi_fm());
    assert_eq!(imported.metadata, None);
    // OP2 and OP3 must not be swapped: file block 2 is OP3.
    assert_eq!(imported.instrument.operators[1].tl, 20); // OP2 tl
    assert_eq!(imported.instrument.operators[2].tl, 30); // OP3 tl
    assert_eq!(imported.instrument.operators[1].multiplier, 2);
    assert_eq!(imported.instrument.operators[2].multiplier, 3);
    assert_eq!(imported.instrument.operators[1].detune, 0); // -0 normalized
    assert_eq!(imported.instrument.operators[2].detune, 0);
    assert!(imported.instrument.operators.iter().all(|op| !op.am));
    assert!(imported.instrument.macros.is_empty());
}

#[test]
fn vgi_matches_literal_bytes_both_ways() {
    let fm = source_fm();
    assert_eq!(export_patch(PatchFormat::Vgi, &fm).unwrap(), VGI_BYTES);
    let imported = import_patch(PatchFormat::Vgi, &VGI_BYTES).unwrap();
    assert_eq!(imported.instrument, expected_vgi_fm());
    assert_eq!(imported.metadata, None);
    assert_eq!(imported.instrument.ams, 2);
    assert_eq!(imported.instrument.fms, 3);
    // OP2/OP3 not swapped, AM flags preserved per musical operator.
    assert_eq!(imported.instrument.operators[1].tl, 20);
    assert_eq!(imported.instrument.operators[2].tl, 30);
    assert!(imported.instrument.operators[0].am);
    assert!(!imported.instrument.operators[1].am);
    assert!(imported.instrument.operators[2].am);
    assert!(!imported.instrument.operators[3].am);
    assert_eq!(imported.instrument.operators[1].detune, 0); // -0 normalized
}

#[test]
fn eif_matches_literal_bytes_both_ways() {
    let fm = source_fm();
    assert_eq!(export_patch(PatchFormat::Eif, &fm).unwrap(), EIF_BYTES);
    assert_eq!(export_eif(&fm).unwrap(), EIF_BYTES);
    let imported = import_patch(PatchFormat::Eif, &EIF_BYTES).unwrap();
    assert_eq!(imported.instrument, expected_eif_fm());
    assert_eq!(imported.metadata, None);
    // OP2/OP3 not swapped; raw detune incl. -0 preserved.
    assert_eq!(imported.instrument.operators[1].tl, 20);
    assert_eq!(imported.instrument.operators[2].tl, 30);
    assert_eq!(imported.instrument.operators[1].detune, 4);
    assert_eq!(imported.instrument.operators[2].detune, 0);
    assert_eq!(imported.instrument.operators[1].ssg_eg, 10);
    assert_eq!(imported.instrument.operators[2].ssg_eg, 11);
    assert!(imported.instrument.operators[0].am);
    assert!(imported.instrument.operators[2].am);
}

#[test]
fn y12_matches_literal_bytes_both_ways() {
    let fm = source_fm();
    let metadata = y12_metadata();
    assert_eq!(export_y12(&fm, &metadata).unwrap(), Y12_BYTES);
    let imported = import_patch(PatchFormat::Y12, &Y12_BYTES).unwrap();
    assert_eq!(imported.instrument, expected_eif_fm());
    assert_eq!(imported.metadata, Some(metadata));
    assert_eq!(imported.instrument.operators[1].tl, 20);
    assert_eq!(imported.instrument.operators[2].tl, 30);
    assert_eq!(imported.instrument.operators[1].detune, 4);
    // Plain export_patch uses empty metadata.
    let plain = export_patch(PatchFormat::Y12, &fm).unwrap();
    assert_eq!(plain.len(), 128);
    assert_eq!(&plain[..80], &Y12_BYTES[..80]);
    assert!(plain[80..].iter().all(|&b| b == 0));
}

#[test]
fn detune_conversion_tfi_vgi_all_values() {
    // YM2612 value -> linear byte stored in TFI/VGI.
    let ym_to_linear = [3u8, 4, 5, 6, 3, 2, 1, 0];
    // Linear byte -> YM2612 value on import.
    let linear_to_ym = [7u8, 6, 5, 0, 1, 2, 3];
    for ym in 0..8u8 {
        let mut fm = source_fm();
        fm.operators[0].detune = ym;
        let tfi = export_patch(PatchFormat::Tfi, &fm).unwrap();
        assert_eq!(tfi[3], ym_to_linear[usize::from(ym)], "tfi ym={ym}");
        let vgi = export_patch(PatchFormat::Vgi, &fm).unwrap();
        assert_eq!(vgi[4], ym_to_linear[usize::from(ym)], "vgi ym={ym}");
        // Round-trip normalizes only -0 (4 -> 0).
        let expected = if ym == 4 { 0 } else { ym };
        let back = import_patch(PatchFormat::Tfi, &tfi).unwrap().instrument;
        assert_eq!(back.operators[0].detune, expected, "tfi round-trip ym={ym}");
    }
    for linear in 0..7u8 {
        let mut bytes = TFI_BYTES;
        bytes[3] = linear; // OP1 slot detune byte
        let imported = import_patch(PatchFormat::Tfi, &bytes).unwrap().instrument;
        assert_eq!(
            imported.operators[0].detune,
            linear_to_ym[usize::from(linear)],
            "linear={linear}"
        );
        let mut vgi = VGI_BYTES;
        vgi[4] = linear;
        let imported = import_patch(PatchFormat::Vgi, &vgi).unwrap().instrument;
        assert_eq!(
            imported.operators[0].detune,
            linear_to_ym[usize::from(linear)],
            "vgi linear={linear}"
        );
    }
}

#[test]
fn detune_eif_y12_preserved_exactly() {
    for ym in 0..8u8 {
        let mut fm = source_fm();
        fm.operators[0].detune = ym;
        let eif = export_eif(&fm).unwrap();
        assert_eq!(eif[1], (ym << 4) | 1, "eif ym={ym}");
        let back = import_patch(PatchFormat::Eif, &eif).unwrap().instrument;
        assert_eq!(back.operators[0].detune, ym, "eif round-trip ym={ym}");
        let y12 = export_y12(&fm, &y12_metadata()).unwrap();
        assert_eq!(y12[0], (ym << 4) | 1, "y12 ym={ym}");
        let back = import_patch(PatchFormat::Y12, &y12).unwrap().instrument;
        assert_eq!(back.operators[0].detune, ym, "y12 round-trip ym={ym}");
    }
}

#[test]
fn imported_instruments_pass_validate_song() {
    for (format, bytes, expected) in [
        (PatchFormat::Tfi, &TFI_BYTES[..], expected_tfi_fm()),
        (PatchFormat::Vgi, &VGI_BYTES[..], expected_vgi_fm()),
        (PatchFormat::Eif, &EIF_BYTES[..], expected_eif_fm()),
        (PatchFormat::Y12, &Y12_BYTES[..], expected_eif_fm()),
    ] {
        let imported = import_patch(format, bytes).unwrap();
        assert_eq!(imported.instrument, expected);
        validate_song(&song_with(imported.instrument)).unwrap();
    }
}

#[test]
fn wrong_lengths_rejected() {
    for format in [
        PatchFormat::Tfi,
        PatchFormat::Vgi,
        PatchFormat::Eif,
        PatchFormat::Y12,
    ] {
        let len = format.byte_len();
        for actual in [0usize, len - 1, len + 1, len * 2] {
            let err = import_patch(format, &vec![0u8; actual]).unwrap_err();
            assert_eq!(
                err,
                Error::InvalidLength {
                    format,
                    expected: len,
                    actual,
                },
                "{format:?} actual={actual}"
            );
        }
    }
}

#[test]
fn tfi_field_out_of_range_rejected() {
    // (offset, value): alg, fb, then OP1 block fields.
    let cases: &[(usize, u8)] = &[
        (0, 8),   // algorithm
        (1, 8),   // feedback
        (2, 16),  // multiplier
        (3, 7),   // linear detune
        (4, 128), // tl
        (5, 4),   // rate_scale
        (6, 32),  // attack
        (7, 32),  // decay
        (8, 32),  // sustain_rate
        (9, 16),  // release
        (10, 16), // sustain_level
        (11, 16), // ssg_eg
    ];
    for &(offset, value) in cases {
        let mut bytes = TFI_BYTES;
        bytes[offset] = value;
        let err = import_patch(PatchFormat::Tfi, &bytes).unwrap_err();
        assert!(
            matches!(err, Error::FieldOutOfRange { .. }),
            "offset {offset}: {err:?}"
        );
    }
    // Exact error for a representative case.
    let mut bytes = TFI_BYTES;
    bytes[0] = 8;
    assert_eq!(
        import_patch(PatchFormat::Tfi, &bytes).unwrap_err(),
        Error::FieldOutOfRange {
            field: "algorithm",
            value: 8,
            max: 7,
        }
    );
    let mut bytes = TFI_BYTES;
    bytes[3] = 7;
    assert_eq!(
        import_patch(PatchFormat::Tfi, &bytes).unwrap_err(),
        Error::FieldOutOfRange {
            field: "detune",
            value: 7,
            max: 6,
        }
    );
}

#[test]
fn vgi_field_out_of_range_and_reserved_rejected() {
    let mut bytes = VGI_BYTES;
    bytes[0] = 8;
    assert!(matches!(
        import_patch(PatchFormat::Vgi, &bytes).unwrap_err(),
        Error::FieldOutOfRange {
            field: "algorithm",
            ..
        }
    ));
    let mut bytes = VGI_BYTES;
    bytes[1] = 8;
    assert!(matches!(
        import_patch(PatchFormat::Vgi, &bytes).unwrap_err(),
        Error::FieldOutOfRange {
            field: "feedback",
            ..
        }
    ));
    let mut bytes = VGI_BYTES;
    bytes[4] = 7; // OP1 linear detune
    assert!(matches!(
        import_patch(PatchFormat::Vgi, &bytes).unwrap_err(),
        Error::FieldOutOfRange {
            field: "detune",
            ..
        }
    ));
    let mut bytes = VGI_BYTES;
    bytes[5] = 128; // OP1 tl
    assert!(matches!(
        import_patch(PatchFormat::Vgi, &bytes).unwrap_err(),
        Error::FieldOutOfRange { field: "tl", .. }
    ));
    // Reserved bits in byte 2 (ams/fms packing).
    for bit in [0x40u8, 0x80, 0x08] {
        let mut bytes = VGI_BYTES;
        bytes[2] |= bit;
        assert_eq!(
            import_patch(PatchFormat::Vgi, &bytes).unwrap_err(),
            Error::ReservedBitsSet {
                offset: 2,
                byte: bytes[2],
                mask: 0xC8,
            },
            "byte2 bit {bit:#04X}"
        );
    }
    // Reserved bits 0x60 in OP1 +5 (am/decay) at offset 3+5=8.
    for bit in [0x20u8, 0x40] {
        let mut bytes = VGI_BYTES;
        bytes[8] |= bit;
        assert_eq!(
            import_patch(PatchFormat::Vgi, &bytes).unwrap_err(),
            Error::ReservedBitsSet {
                offset: 8,
                byte: bytes[8],
                mask: 0x60,
            },
            "+5 bit {bit:#04X}"
        );
    }
}

#[test]
fn eif_reserved_bits_rejected() {
    // Byte 0 mask 0xC0.
    for bit in [0x40u8, 0x80] {
        let mut bytes = EIF_BYTES;
        bytes[0] |= bit;
        assert_eq!(
            import_patch(PatchFormat::Eif, &bytes).unwrap_err(),
            Error::ReservedBitsSet {
                offset: 0,
                byte: bytes[0],
                mask: 0xC0,
            }
        );
    }
    // (offset, bit, mask): $30 $40 $50 $60 $70 $90 first-slot bytes.
    let cases: &[(usize, u8, u8)] = &[
        (1, 0x80, 0x80),  // $30 bit7
        (5, 0x80, 0x80),  // $40 tl bit7 (value 128)
        (9, 0x20, 0x20),  // $50 bit5
        (13, 0x20, 0x60), // $60 bits 0x60
        (13, 0x40, 0x60),
        (17, 0x20, 0xE0), // $70 bits 0xE0
        (17, 0x80, 0xE0),
        (25, 0x10, 0xF0), // $90 bits 0xF0
        (28, 0x10, 0xF0), // $90 last slot
    ];
    for &(offset, bit, mask) in cases {
        let mut bytes = EIF_BYTES;
        bytes[offset] |= bit;
        assert_eq!(
            import_patch(PatchFormat::Eif, &bytes).unwrap_err(),
            Error::ReservedBitsSet {
                offset,
                byte: bytes[offset],
                mask,
            },
            "offset {offset} bit {bit:#04X}"
        );
    }
}

#[test]
fn y12_reserved_and_field_errors_rejected() {
    // Algorithm/feedback are plain fields at 64/65.
    let mut bytes = Y12_BYTES;
    bytes[64] = 8;
    assert_eq!(
        import_patch(PatchFormat::Y12, &bytes).unwrap_err(),
        Error::FieldOutOfRange {
            field: "algorithm",
            value: 8,
            max: 7,
        }
    );
    let mut bytes = Y12_BYTES;
    bytes[65] = 8;
    assert!(matches!(
        import_patch(PatchFormat::Y12, &bytes).unwrap_err(),
        Error::FieldOutOfRange {
            field: "feedback",
            ..
        }
    ));
    // Active-byte reserved bits in the first operator block.
    let cases: &[(usize, u8, u8)] = &[
        (0, 0x80, 0x80),      // detune/mult bit7
        (1, 0x80, 0x80),      // tl bit7
        (2, 0x20, 0x20),      // rs/attack bit5
        (3, 0x20, 0x60),      // am/decay bits 0x60
        (4, 0xE0, 0xE0),      // sustain_rate bits 0xE0
        (6, 0x10, 0xF0),      // ssg_eg bits 0xF0
        (16 + 6, 0x10, 0xF0), // second slot ssg_eg
    ];
    for &(offset, bit, mask) in cases {
        let mut bytes = Y12_BYTES;
        bytes[offset] |= bit;
        assert_eq!(
            import_patch(PatchFormat::Y12, &bytes).unwrap_err(),
            Error::ReservedBitsSet {
                offset,
                byte: bytes[offset],
                mask,
            },
            "offset {offset}"
        );
    }
}

#[test]
fn export_rejects_out_of_range_fields() {
    let fm = source_fm();
    let mut bad_algo = fm.clone();
    bad_algo.algorithm = 8;
    let mut bad_fb = fm.clone();
    bad_fb.feedback = 8;
    let mut bad_amplitude_mod = fm.clone();
    bad_amplitude_mod.ams = 4;
    let mut bad_frequency_mod = fm.clone();
    bad_frequency_mod.fms = 8;
    // (field name, out-of-range value, max) for OP1 fields.
    let op_cases = [
        ("detune", 8u8, 7u8),
        ("multiplier", 16, 15),
        ("tl", 128, 127),
        ("rate_scale", 4, 3),
        ("attack", 32, 31),
        ("decay", 32, 31),
        ("sustain_rate", 32, 31),
        ("sustain_level", 16, 15),
        ("release", 16, 15),
        ("ssg_eg", 16, 15),
    ];
    let channel_cases = [
        (bad_algo, "algorithm", 8, 7),
        (bad_fb, "feedback", 8, 7),
        (bad_amplitude_mod, "ams", 4, 3),
        (bad_frequency_mod, "fms", 8, 7),
    ];
    for format in [
        PatchFormat::Tfi,
        PatchFormat::Vgi,
        PatchFormat::Eif,
        PatchFormat::Y12,
    ] {
        for (bad, field, value, max) in &channel_cases {
            assert_eq!(
                export_patch(format, bad).unwrap_err(),
                Error::FieldOutOfRange {
                    field,
                    value: *value,
                    max: *max,
                },
                "{format:?} {field}"
            );
        }
        for &(field, value, max) in &op_cases {
            let mut bad = fm.clone();
            let op = &mut bad.operators[0];
            match field {
                "detune" => op.detune = value,
                "multiplier" => op.multiplier = value,
                "tl" => op.tl = value,
                "rate_scale" => op.rate_scale = value,
                "attack" => op.attack = value,
                "decay" => op.decay = value,
                "sustain_rate" => op.sustain_rate = value,
                "sustain_level" => op.sustain_level = value,
                "release" => op.release = value,
                _ => op.ssg_eg = value,
            }
            let err = export_patch(format, &bad).unwrap_err();
            assert!(
                matches!(err, Error::FieldOutOfRange { field: f, max: m, .. } if f == field && m == max),
                "{format:?} {field}: {err:?}"
            );
        }
    }
    // export_eif / export_y12 helpers validate too.
    let mut bad = fm;
    bad.operators[2].attack = 32;
    assert!(matches!(
        export_eif(&bad).unwrap_err(),
        Error::FieldOutOfRange {
            field: "attack",
            ..
        }
    ));
    assert!(matches!(
        export_y12(&bad, &y12_metadata()).unwrap_err(),
        Error::FieldOutOfRange {
            field: "attack",
            ..
        }
    ));
}

#[test]
fn y12_metadata_export_contract() {
    let fm = source_fm();
    // Exactly 16 ASCII bytes is accepted and round-trips (no NUL).
    let metadata = Y12Metadata {
        name: "0123456789ABCDEF".to_string(),
        dumper: "d".to_string(),
        game: String::new(),
    };
    let bytes = export_y12(&fm, &metadata).unwrap();
    let back = import_patch(PatchFormat::Y12, &bytes).unwrap();
    assert_eq!(back.metadata, Some(metadata));
    // Too long in each field.
    for field in ["name", "dumper", "game"] {
        let mut m = y12_metadata();
        match field {
            "name" => m.name = "x".repeat(17),
            "dumper" => m.dumper = "x".repeat(17),
            _ => m.game = "x".repeat(17),
        }
        assert_eq!(
            export_y12(&fm, &m).unwrap_err(),
            Error::InvalidMetadata { field }
        );
    }
    // Non-ASCII in each field.
    for field in ["name", "dumper", "game"] {
        let mut m = y12_metadata();
        match field {
            "name" => m.name = "caf\u{e9}".to_string(),
            "dumper" => m.dumper = "caf\u{e9}".to_string(),
            _ => m.game = "caf\u{e9}".to_string(),
        }
        assert_eq!(
            export_y12(&fm, &m).unwrap_err(),
            Error::InvalidMetadata { field }
        );
    }
    // Embedded NUL in each field.
    for field in ["name", "dumper", "game"] {
        let mut m = y12_metadata();
        match field {
            "name" => m.name = "a\0b".to_string(),
            "dumper" => m.dumper = "a\0b".to_string(),
            _ => m.game = "a\0b".to_string(),
        }
        assert_eq!(
            export_y12(&fm, &m).unwrap_err(),
            Error::InvalidMetadata { field }
        );
    }
}

#[test]
fn y12_padding_ignored_and_metadata_nul_trimmed() {
    // Non-zero reserved padding is ignored on import.
    let mut bytes = Y12_BYTES;
    for b in &mut bytes[7..16] {
        *b = 0xFF;
    }
    for b in &mut bytes[66..80] {
        *b = 0xFF;
    }
    let imported = import_patch(PatchFormat::Y12, &bytes).unwrap();
    assert_eq!(imported.instrument, expected_eif_fm());
    assert_eq!(imported.metadata, Some(y12_metadata()));
    // Junk after the first NUL in a slot is not part of the value.
    let mut bytes = Y12_BYTES;
    bytes[80] = b'A';
    bytes[81] = b'B';
    bytes[82] = 0;
    for b in &mut bytes[83..96] {
        *b = b'Z';
    }
    let imported = import_patch(PatchFormat::Y12, &bytes).unwrap();
    assert_eq!(imported.metadata.unwrap().name, "AB");
    // Full 16-byte slot without NUL decodes fully.
    let mut bytes = Y12_BYTES;
    bytes[80..96].fill(b'A');
    let imported = import_patch(PatchFormat::Y12, &bytes).unwrap();
    assert_eq!(imported.metadata.unwrap().name, "A".repeat(16));
    // All-zero slots decode to empty strings.
    let mut bytes = Y12_BYTES;
    bytes[80..128].fill(0);
    let imported = import_patch(PatchFormat::Y12, &bytes).unwrap();
    assert_eq!(
        imported.metadata,
        Some(Y12Metadata {
            name: String::new(),
            dumper: String::new(),
            game: String::new(),
        })
    );
    // Non-UTF-8 bytes in historical .y12 metadata decode lossily on import
    // and are rejected on strict ASCII re-export.
    let mut bytes = Y12_BYTES;
    bytes[80..96].fill(0);
    bytes[80] = b'A';
    bytes[81] = 0xFF;
    let imported = import_patch(PatchFormat::Y12, &bytes).unwrap();
    let meta = imported.metadata.unwrap();
    assert_eq!(meta.name, "A\u{FFFD}");
    assert_eq!(
        export_y12(&imported.instrument, &meta).unwrap_err(),
        Error::InvalidMetadata { field: "name" }
    );
}

#[test]
fn error_display_is_descriptive() {
    let err = Error::InvalidLength {
        format: PatchFormat::Tfi,
        expected: 42,
        actual: 3,
    };
    assert_eq!(err.to_string(), "tfi patch has 3 bytes, expected 42");
    let err: &dyn std::error::Error = &Error::InvalidMetadata { field: "name" };
    assert!(err.to_string().contains("name"));
}
