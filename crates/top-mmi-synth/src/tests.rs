// SPDX-License-Identifier: MPL-2.0
//! Unit and self-consistency tests for `top-mmi-synth`.
//!
//! Includes minimal test-only QOI2 and VBI self-check decoders to verify that
//! synthesized fixtures obey `crates/top-content/src/mmi/mod.rs` independently.

use std::fs::{self, File};
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::PathBuf;

use tempfile::TempDir;
use zip::ZipArchive;

use crate::broken::BrokenVariant;
use crate::digital::{
    BinLayout, DataSectorMode, DigitalTrackSpec, MODE1_USER_DATA_LEN, RAW_SECTOR_LEN, TrackFlags,
    ecma130_edc, encode_mode1_sector, plan_digital_channel,
};
use crate::qoi2::{
    build_opcode_exercise_rgb24, encode_rgb24, encode_rgb24_with_rgba_first, encode_rgba32,
    hash_rgba,
};
use crate::raw_audio::{AudioPattern, PAIRS_PER_SECTOR, lead_in_skip_pairs};
use crate::vbi::{
    FieldVbi, PictureVbi, SPEC_VBI_ROWS, VBI_CAV_STOP, VBI_CLV_CODE, VBI_LEAD_IN, VBI_LEAD_OUT,
    VBI_REQUIRED_WIDTH, VbiRowPattern, paint_vbi_row, vbi_cav_picture, vbi_clv_timecode,
};
use crate::video::{
    FIELD_A_MARKER_BYTE, FIELD_B_MARKER_BYTE, PictureParams, VideoDimensions, VideoRegion,
    synthesize_picture_rgb24,
};
use crate::zip64::{CompressionMethod, EntryOptions, Zip64Writer, crc32_of_zeros};
use crate::{
    FullLengthOptions, MmiSpec, VideoRegions, build_broken_mmi_bytes, build_mmi_bytes,
    write_full_length_mmi, write_mmi_to_path,
};

/// Creates a temporary directory under `CARGO_TARGET_DIR/synth-test-tmp` (or
/// `<workspace>/target/synth-test-tmp` when `CARGO_TARGET_DIR` is unset),
/// never under `/tmp`.
fn test_tempdir() -> TempDir {
    let base = if let Ok(target) = std::env::var("CARGO_TARGET_DIR") {
        PathBuf::from(target).join("synth-test-tmp")
    } else {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/synth-test-tmp")
    };
    fs::create_dir_all(&base).expect("create synth-test-tmp directory");
    tempfile::tempdir_in(base).expect("create tempdir under target dir")
}

/// Minimal test-only QOI2 decoder following `crates/top-content/src/mmi/mod.rs` notes 5-8.
/// Returns decoded RGB24 bytes and a 7-bit bitmask of observed opcode classes:
/// - bit 0: `00..=3F` index
/// - bit 1: `40..=7F != 6A` short delta
/// - bit 2: `6A` RGBA literal
/// - bit 3: `80..=BF` luma delta
/// - bit 4: `C0..=DF` short run
/// - bit 5: `E0..=FB` long run
/// - bit 6: `FC..=FF` literal block
#[allow(
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::too_many_lines
)]
fn self_check_decode_qoi2_rgb24(
    payload: &[u8],
    expected_pixels: usize,
) -> Result<(Vec<u8>, u8), String> {
    let mut prev = [0u8, 0, 0, 255];
    let mut table = [[0u8; 4]; 64];
    let mut out = Vec::with_capacity(expected_pixels * 3);
    let mut op_mask: u8 = 0;
    let mut pos = 0usize;

    while pos < payload.len() && out.len() / 3 < expected_pixels {
        let b = payload[pos];
        pos += 1;
        match b {
            0x00..=0x3F => {
                op_mask |= 1 << 0;
                prev = table[usize::from(b)];
                table[hash_rgba(prev)] = prev;
                out.extend_from_slice(&prev[..3]);
            }
            0x6A => {
                op_mask |= 1 << 2;
                if pos + 4 > payload.len() {
                    return Err("truncated 0x6A RGBA".to_owned());
                }
                prev = [
                    payload[pos],
                    payload[pos + 1],
                    payload[pos + 2],
                    payload[pos + 3],
                ];
                pos += 4;
                table[hash_rgba(prev)] = prev;
                out.extend_from_slice(&prev[..3]);
            }
            0x40..=0x7F => {
                op_mask |= 1 << 1;
                let dr = (((b >> 4) & 3) as i8) - 2;
                let dg = (((b >> 2) & 3) as i8) - 2;
                let db = ((b & 3) as i8) - 2;
                prev[0] = prev[0].wrapping_add(dr as u8);
                prev[1] = prev[1].wrapping_add(dg as u8);
                prev[2] = prev[2].wrapping_add(db as u8);
                table[hash_rgba(prev)] = prev;
                out.extend_from_slice(&prev[..3]);
            }
            0x80..=0xBF => {
                op_mask |= 1 << 3;
                if pos >= payload.len() {
                    return Err("truncated luma delta".to_owned());
                }
                let b2 = payload[pos];
                pos += 1;
                let dg = ((b & 0x3F) as i8) - 32;
                let dr = dg.wrapping_add((((b2 >> 4) & 0x0F) as i8) - 8);
                let db = dg.wrapping_add(((b2 & 0x0F) as i8) - 8);
                prev[0] = prev[0].wrapping_add(dr as u8);
                prev[1] = prev[1].wrapping_add(dg as u8);
                prev[2] = prev[2].wrapping_add(db as u8);
                table[hash_rgba(prev)] = prev;
                out.extend_from_slice(&prev[..3]);
            }
            0xC0..=0xDF => {
                op_mask |= 1 << 4;
                let count = usize::from(b & 0x1F) + 1;
                table[hash_rgba(prev)] = prev;
                for _ in 0..count {
                    if out.len() / 3 >= expected_pixels {
                        return Err("short run past final pixel".to_owned());
                    }
                    out.extend_from_slice(&prev[..3]);
                }
            }
            0xE0..=0xFB => {
                op_mask |= 1 << 5;
                let count = (usize::from(b & 0x1F) + 2) * 32;
                table[hash_rgba(prev)] = prev;
                for _ in 0..count {
                    if out.len() / 3 >= expected_pixels {
                        return Err("long run past final pixel".to_owned());
                    }
                    out.extend_from_slice(&prev[..3]);
                }
            }
            0xFC..=0xFF => {
                op_mask |= 1 << 6;
                let count = usize::from(b & 0x03) + 1;
                if pos + count * 3 > payload.len() {
                    return Err("truncated literal block".to_owned());
                }
                for _ in 0..count {
                    if out.len() / 3 >= expected_pixels {
                        return Err("literal past final pixel".to_owned());
                    }
                    prev[0] = payload[pos];
                    prev[1] = payload[pos + 1];
                    prev[2] = payload[pos + 2];
                    pos += 3;
                    table[hash_rgba(prev)] = prev;
                    out.extend_from_slice(&prev[..3]);
                }
            }
        }
    }

    if out.len() / 3 != expected_pixels {
        return Err(format!(
            "incomplete raster: got {} of {expected_pixels} pixels",
            out.len() / 3
        ));
    }
    if pos != payload.len() {
        return Err(format!(
            "trailing payload: {} unread bytes",
            payload.len() - pos
        ));
    }
    Ok((out, op_mask))
}

/// Minimal test-only VBI biphase row decoder following `crates/top-content/src/mmi/mod.rs` note 12 (exact integer rationals).
fn self_check_decode_vbi_row_exact(row_rgb: &[u8]) -> u32 {
    let w = u64::from(VBI_REQUIRED_WIDTH);
    let x_start = (w * 15) / 100;
    let x_end = w / 4;
    let window = (w * 9) / 1_144;
    let half_c = (w * 9) / 572;

    let mut found_x = None;
    for x in x_start..x_end {
        let mut ok = true;
        for dx in 0..window {
            let px = usize::try_from(x + dx).expect("fits usize");
            let off = px * 3;
            if row_rgb[off] < 128 || row_rgb[off + 1] < 128 || row_rgb[off + 2] < 128 {
                ok = false;
                break;
            }
        }
        if ok {
            found_x = Some(x);
            break;
        }
    }

    let Some(x) = found_x else {
        return 0;
    };
    let origin = x - half_c;
    let mut code = 0u32;
    for i in 0..24u64 {
        let s0 = usize::try_from(origin + ((4 * i + 1) * w * 9) / 1_144).expect("fits");
        let s1 = usize::try_from(origin + ((4 * i + 3) * w * 9) / 1_144).expect("fits");
        let hi0 =
            row_rgb[s0 * 3] >= 192 && row_rgb[s0 * 3 + 1] >= 192 && row_rgb[s0 * 3 + 2] >= 192;
        let hi1 =
            row_rgb[s1 * 3] >= 192 && row_rgb[s1 * 3 + 1] >= 192 && row_rgb[s1 * 3 + 2] >= 192;
        if hi0 == hi1 {
            return 0;
        }
        code = (code << 1) | u32::from(!hi0 && hi1);
    }
    code
}

/// Independent floating-point check of the same `crates/top-content/src/mmi/mod.rs` note 12 VBI formula.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn self_check_decode_vbi_row_f64(row_rgb: &[u8]) -> u32 {
    let wf = f64::from(VBI_REQUIRED_WIDTH);
    let c = wf * 525.0 * (30_000.0 / 1_001.0) * 2.0 / 1_000_000.0;
    let x_start = (0.15 * wf).floor() as usize;
    let x_end = (0.25 * wf).floor() as usize;
    let window = (c / 4.0).floor() as usize;
    let half_c = (c / 2.0).floor() as usize;

    let mut found_x = None;
    for x in x_start..x_end {
        if (0..window).all(|dx| {
            let off = (x + dx) * 3;
            row_rgb[off] >= 128 && row_rgb[off + 1] >= 128 && row_rgb[off + 2] >= 128
        }) {
            found_x = Some(x);
            break;
        }
    }
    let Some(x) = found_x else {
        return 0;
    };
    let origin = x - half_c;
    let mut code = 0u32;
    for i in 0..24u32 {
        let s0 = origin + ((f64::from(i) + 0.25) * c).floor() as usize;
        let s1 = origin + ((f64::from(i) + 0.75) * c).floor() as usize;
        let hi0 =
            row_rgb[s0 * 3] >= 192 && row_rgb[s0 * 3 + 1] >= 192 && row_rgb[s0 * 3 + 2] >= 192;
        let hi1 =
            row_rgb[s1 * 3] >= 192 && row_rgb[s1 * 3 + 1] >= 192 && row_rgb[s1 * 3 + 2] >= 192;
        if hi0 == hi1 {
            return 0;
        }
        code = (code << 1) | u32::from(!hi0 && hi1);
    }
    code
}

#[test]
fn crc32_of_zeros_matches_direct_hash() {
    for &len in &[0usize, 1, 2, 7, 16, 63, 64, 1_023, 65_537] {
        let expected = crc32fast::hash(&vec![0u8; len]);
        assert_eq!(
            crc32_of_zeros(len as u64),
            expected,
            "mismatch at len={len}"
        );
    }
}

#[test]
fn zip64_writer_roundtrips_stored_deflated_and_forced_zip64() {
    for force_z64 in [false, true] {
        let mut cursor = Cursor::new(Vec::new());
        let mut zw = Zip64Writer::new(&mut cursor, force_z64);
        let payload_a = b"hello stored mega ld".to_vec();
        let payload_b: Vec<u8> = (0..4096u32)
            .map(|i| u8::try_from(i & 0xFF).unwrap())
            .collect();

        zw.add_bytes(
            "stored.bin",
            &payload_a,
            EntryOptions {
                compression: Some(CompressionMethod::Stored),
                force_zip64: force_z64,
                ..EntryOptions::default()
            },
        )
        .expect("add stored");
        zw.add_bytes(
            "nested/deflated.bin",
            &payload_b,
            EntryOptions {
                compression: Some(CompressionMethod::Deflate),
                force_zip64: force_z64,
                ..EntryOptions::default()
            },
        )
        .expect("add deflated");
        zw.finish().expect("finish zip");

        cursor.set_position(0);
        let mut archive = ZipArchive::new(cursor).expect("zip crate parses output");
        assert_eq!(archive.len(), 2);

        let mut got_a = Vec::new();
        {
            let mut f = archive.by_name("stored.bin").expect("stored entry");
            assert_eq!(f.compression(), zip::CompressionMethod::Stored);
            f.read_to_end(&mut got_a).expect("read stored");
        }
        assert_eq!(got_a, payload_a);

        let mut got_b = Vec::new();
        {
            let mut f = archive
                .by_name("nested/deflated.bin")
                .expect("deflated entry");
            assert_eq!(f.compression(), zip::CompressionMethod::Deflated);
            f.read_to_end(&mut got_b).expect("read deflated");
        }
        assert_eq!(got_b, payload_b);
    }
}

#[test]
#[ignore = "creates a >4 GiB sparse fixture under CARGO_TARGET_DIR; run with -- --ignored"]
fn zip64_sparse_offset_above_4gib_parses_with_generic_zip() {
    let dir = test_tempdir();
    let path = dir.path().join("zip64-above-4gib.mmi");

    let mut spec = MmiSpec::compact_cav();
    // 4 GiB + 64 KiB sparse zero member pushes all MMI members strictly above 0xFFFF_FFFF.
    spec.archive.sparse_pad_member = Some(("z_sparse_pad.bin".to_owned(), (1u64 << 32) + 65_536));
    spec.archive.force_zip64 = true;

    let report = write_mmi_to_path(&path, &spec).expect("write >4 GiB sparse ZIP64");
    let manifest_entry = report
        .entries
        .iter()
        .find(|e| e.name == "MediaInfo.json")
        .expect("MediaInfo.json written");
    assert!(
        manifest_entry.local_header_offset > u64::from(u32::MAX),
        "expected MediaInfo.json offset > 4 GiB, got {}",
        manifest_entry.local_header_offset
    );

    let file = File::open(&path).expect("open sparse zip64");
    let mut archive = ZipArchive::new(file).expect("zip::ZipArchive parses >4 GiB ZIP64");
    let mut manifest_text = String::new();
    archive
        .by_name("MediaInfo.json")
        .expect("lookup MediaInfo.json past 4 GiB")
        .read_to_string(&mut manifest_text)
        .expect("read MediaInfo.json");
    let parsed: serde_json::Value =
        serde_json::from_str(&manifest_text).expect("valid JSON past 4 GiB");
    assert_eq!(parsed["system"], "MegaLD");
}

#[test]
#[ignore = "creates a >4 GiB sparse fixture under CARGO_TARGET_DIR; run with -- --ignored"]
fn zip64_offset_above_4gib_without_force_zip64() {
    let dir = test_tempdir();
    let path = dir.path().join("zip64-offset-only-cd.mmi");

    let mut spec = MmiSpec::compact_cav();
    spec.archive.sparse_pad_member = Some(("z_sparse_pad.bin".to_owned(), (1u64 << 32) + 65_536));
    spec.archive.force_zip64 = false;

    let report = write_mmi_to_path(&path, &spec).expect("write >4 GiB without force_zip64");
    let manifest_entry = report
        .entries
        .iter()
        .find(|e| e.name == "MediaInfo.json")
        .expect("MediaInfo.json written");
    assert!(manifest_entry.local_header_offset > u64::from(u32::MAX));

    // Verify local header for MediaInfo.json has extra_len == 0 (no ZIP64 size extra),
    // while its central directory header carries an offset-only 8-byte ZIP64 extra field.
    let mut file = File::open(&path).expect("open sparse file");
    file.seek(SeekFrom::Start(manifest_entry.local_header_offset))
        .expect("seek local header");
    let mut lfh = [0u8; 30];
    file.read_exact(&mut lfh).expect("read local header");
    assert_eq!(&lfh[0..4], &0x0403_4b50u32.to_le_bytes());
    let lfh_extra_len = u16::from_le_bytes([lfh[28], lfh[29]]);
    assert_eq!(
        lfh_extra_len, 0,
        "local header for small entry past 4 GiB without force_zip64 must not have ZIP64 size extra"
    );

    // Inspect the ZIP64 EOCD locator at EOF - 42 bytes (22-byte EOCD + 20-byte locator)
    // to locate the central directory and verify MediaInfo.json's CD header.
    let file_len = file.metadata().expect("stat").len();
    file.seek(SeekFrom::Start(file_len - 22 - 20 - 56))
        .expect("seek ZIP64 EOCD");
    let mut z64_eocd = [0u8; 56];
    file.read_exact(&mut z64_eocd).expect("read ZIP64 EOCD");
    assert_eq!(&z64_eocd[0..4], &0x0606_4b50u32.to_le_bytes());
    let cd_size = u64::from_le_bytes(z64_eocd[40..48].try_into().unwrap());
    let cd_offset = u64::from_le_bytes(z64_eocd[48..56].try_into().unwrap());

    file.seek(SeekFrom::Start(cd_offset)).expect("seek CD");
    let mut cd_bytes = vec![0u8; usize::try_from(cd_size).expect("CD fits memory")];
    file.read_exact(&mut cd_bytes).expect("read CD");

    let mut cursor = 0usize;
    let mut checked_manifest_cd = false;
    while cursor < cd_bytes.len() {
        assert_eq!(&cd_bytes[cursor..cursor + 4], &0x0201_4b50u32.to_le_bytes());
        let comp32 = u32::from_le_bytes(cd_bytes[cursor + 20..cursor + 24].try_into().unwrap());
        let uncomp32 = u32::from_le_bytes(cd_bytes[cursor + 24..cursor + 28].try_into().unwrap());
        let name_len = usize::from(u16::from_le_bytes(
            cd_bytes[cursor + 28..cursor + 30].try_into().unwrap(),
        ));
        let extra_len = usize::from(u16::from_le_bytes(
            cd_bytes[cursor + 30..cursor + 32].try_into().unwrap(),
        ));
        let comment_len = usize::from(u16::from_le_bytes(
            cd_bytes[cursor + 32..cursor + 34].try_into().unwrap(),
        ));
        let off32 = u32::from_le_bytes(cd_bytes[cursor + 42..cursor + 46].try_into().unwrap());
        let name = std::str::from_utf8(&cd_bytes[cursor + 46..cursor + 46 + name_len]).unwrap();
        let extra = &cd_bytes[cursor + 46 + name_len..cursor + 46 + name_len + extra_len];

        if name == "MediaInfo.json" {
            assert_ne!(comp32, u32::MAX, "small entry comp size stays 32-bit");
            assert_ne!(uncomp32, u32::MAX, "small entry uncomp size stays 32-bit");
            assert_eq!(off32, u32::MAX, "offset > 4 GiB uses 0xFFFF_FFFF sentinel");
            assert_eq!(
                extra.len(),
                12,
                "CD ZIP64 extra must contain only tag(2)+len(2)+offset(8)"
            );
            assert_eq!(&extra[0..4], &[0x01, 0x00, 0x08, 0x00]);
            let off64 = u64::from_le_bytes(extra[4..12].try_into().unwrap());
            assert_eq!(off64, manifest_entry.local_header_offset);
            checked_manifest_cd = true;
        }
        cursor += 46 + name_len + extra_len + comment_len;
    }
    assert!(checked_manifest_cd, "MediaInfo.json CD entry not found");

    // Confirm generic zip::ZipArchive parses and extracts MediaInfo.json cleanly.
    file.seek(SeekFrom::Start(0)).expect("rewind");
    let mut archive = ZipArchive::new(file).expect("zip::ZipArchive parses offset-only ZIP64 CD");
    let mut text = String::new();
    archive
        .by_name("MediaInfo.json")
        .expect("lookup MediaInfo.json")
        .read_to_string(&mut text)
        .expect("read MediaInfo.json");
    let parsed: serde_json::Value = serde_json::from_str(&text).expect("valid JSON");
    assert_eq!(parsed["system"], "MegaLD");
}

#[test]
fn qoi2_exercises_all_seven_opcode_classes_and_roundtrips() {
    let w = 160;
    let h = 120;
    let rgb = build_opcode_exercise_rgb24(w, h);
    let encoded = encode_rgb24_with_rgba_first(&rgb);
    let (decoded, op_mask) =
        self_check_decode_qoi2_rgb24(&encoded, (w * h) as usize).expect("QOI2 decode");
    assert_eq!(decoded, rgb, "RGB24 round-trip mismatch");
    assert_eq!(
        op_mask, 0b0111_1111,
        "expected all 7 QOI2 opcode classes, got mask 0b{op_mask:07b}"
    );

    // Also check RGBA32 with varying alpha values.
    let rgba: Vec<u8> = vec![
        10, 20, 30, 255, // alpha unchanged
        10, 20, 30, 128, // alpha change -> 0x6A
        10, 20, 30, 128, // run
        11, 19, 31, 128, // short delta preserving alpha=128
        200, 10, 5, 64, // alpha change -> 0x6A
        10, 20, 30, 128, // index hit with alpha=128
    ];
    let enc_rgba = encode_rgba32(&rgba);
    let expected_rgb: Vec<u8> = rgba
        .chunks_exact(4)
        .flat_map(|c| [c[0], c[1], c[2]])
        .collect();
    let (dec_rgb, _) = self_check_decode_qoi2_rgb24(&enc_rgba, 6).expect("RGBA decode");
    assert_eq!(dec_rgb, expected_rgb);
}

#[test]
fn vbi_biphase_roundtrips_at_ntsc_full_width_and_refuses_smaller_rasters() {
    let codes = [
        VBI_CAV_STOP,
        VBI_LEAD_IN,
        VBI_LEAD_OUT,
        VBI_CLV_CODE,
        vbi_cav_picture(1),
        vbi_cav_picture(61),
        vbi_cav_picture(79_999),
        vbi_clv_timecode(1, 23),
        0xAA_55AA,
        0xFF_FFFF,
        0x80_0000,
    ];

    let mut row = vec![0u8; (VBI_REQUIRED_WIDTH as usize) * 3];
    for &code in &codes {
        paint_vbi_row(&mut row, VBI_REQUIRED_WIDTH, VbiRowPattern::Code(code));
        assert_eq!(
            self_check_decode_vbi_row_exact(&row),
            code,
            "exact VBI decode mismatch for 0x{code:06X}"
        );
        assert_eq!(
            self_check_decode_vbi_row_f64(&row),
            code,
            "f64 VBI decode mismatch for 0x{code:06X}"
        );
    }

    for &invalid in &[
        VbiRowPattern::Empty,
        VbiRowPattern::MalformedEqualLevels,
        VbiRowPattern::SubThreshold,
    ] {
        paint_vbi_row(&mut row, VBI_REQUIRED_WIDTH, invalid);
        assert_eq!(
            self_check_decode_vbi_row_exact(&row),
            0,
            "expected invalid VBI {invalid:?} to return 0"
        );
        assert_eq!(self_check_decode_vbi_row_f64(&row), 0);
    }

    // Verify fixed spec VBI rows.
    assert_eq!(
        (
            SPEC_VBI_ROWS.field_b_start,
            SPEC_VBI_ROWS.field_a_primary,
            SPEC_VBI_ROWS.field_a_secondary,
            SPEC_VBI_ROWS.field_b_primary,
            SPEC_VBI_ROWS.field_b_secondary,
        ),
        (263, 15, 16, 278, 279)
    );

    // Compact fixtures carry no VBI and refuse VBI requests.
    let compact = MmiSpec::compact_cav();
    let (_, rep) = build_mmi_bytes(&compact).expect("compact no-VBI builds");
    assert!(
        !rep.sides[0].has_vbi,
        "COMPACT must record has_vbi == false"
    );

    let mut bad_compact_stop = MmiSpec::compact_cav();
    bad_compact_stop.sides[0].video.stop_active_pictures = vec![2];
    let err = build_mmi_bytes(&bad_compact_stop).expect_err("compact with VBI stop must fail");
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);

    let mut bad_compact_override = MmiSpec::compact_cav();
    bad_compact_override.sides[0].video.vbi_overrides.insert(
        0,
        PictureVbi {
            field_a: FieldVbi::primary_code(VBI_CAV_STOP),
            field_b: FieldVbi::empty(),
        },
    );
    let err2 =
        build_mmi_bytes(&bad_compact_override).expect_err("compact with VBI override must fail");
    assert_eq!(err2.kind(), std::io::ErrorKind::InvalidInput);
}

#[test]
#[should_panic(expected = "910")]
fn paint_vbi_row_panics_on_non_910_width() {
    let mut row = vec![0u8; 160 * 3];
    paint_vbi_row(&mut row, 160, VbiRowPattern::Code(VBI_CAV_STOP));
}

#[test]
#[should_panic(expected = "910x525")]
fn synthesize_picture_panics_if_vbi_requested_on_compact() {
    let _ = synthesize_picture_rgb24(PictureParams {
        dimensions: VideoDimensions::COMPACT,
        side_no: 1,
        is_clv: false,
        qon_index: 0,
        region: VideoRegion::Active,
        region_local_index: 0,
        vbi: PictureVbi {
            field_a: FieldVbi::primary_code(VBI_CAV_STOP),
            field_b: FieldVbi::empty(),
        },
    });
}

#[test]
fn video_picture_has_distinct_fields_markers_and_vbi() {
    let dims = VideoDimensions::NTSC_FULL;
    let pic = synthesize_picture_rgb24(PictureParams {
        dimensions: dims,
        side_no: 2,
        is_clv: false,
        qon_index: 7,
        region: VideoRegion::Active,
        region_local_index: 4,
        vbi: PictureVbi {
            field_a: FieldVbi::primary_code(vbi_cav_picture(5)),
            field_b: FieldVbi::primary_code(VBI_CAV_STOP),
        },
    });
    assert_eq!(pic.len(), 910 * 525 * 3);

    let stride = 910 * 3;
    // Check Field A (row 15) and Field B (row 278) VBI codes directly.
    assert_eq!(
        self_check_decode_vbi_row_exact(&pic[15 * stride..16 * stride]),
        vbi_cav_picture(5)
    );
    assert_eq!(
        self_check_decode_vbi_row_exact(&pic[16 * stride..17 * stride]),
        0
    );
    assert_eq!(
        self_check_decode_vbi_row_exact(&pic[278 * stride..279 * stride]),
        VBI_CAV_STOP
    );

    // Check Field A (row 30) vs Field B (row 293) marker strips differ and carry field magic bytes.
    let x_marker = 118 + 4;
    let px_a = &pic[30 * stride + x_marker * 3..30 * stride + x_marker * 3 + 3];
    let px_b = &pic[293 * stride + x_marker * 3..293 * stride + x_marker * 3 + 3];
    assert_eq!(px_a[0], FIELD_A_MARKER_BYTE);
    assert_eq!(px_b[0], FIELD_B_MARKER_BYTE);
    assert_ne!(px_a, px_b);

    // Verify QOI2 round-trip and high compression on 910x525 synthetic picture.
    let encoded = encode_rgb24(&pic);
    assert!(
        encoded.len() < 8_192,
        "910x525 synthetic frame should compress well, got {} bytes",
        encoded.len()
    );
    let (decoded, _) = self_check_decode_qoi2_rgb24(&encoded, 910 * 525).expect("decode 910x525");
    assert_eq!(decoded, pic);
}

#[test]
fn raw_audio_lead_in_alignment_and_rollover() {
    // Spec §3 explicit example: B = 3 gives 4,414, not 4,413.
    assert_eq!(lead_in_skip_pairs(0), 0);
    assert_eq!(lead_in_skip_pairs(3), 4_414);

    let mut spec = MmiSpec::compact_cav();
    spec.sides[0].video.regions = VideoRegions {
        lead_in: 3,
        active: 4,
        lead_out: 1,
    };
    // Spec §3 partial final group example: 589 pairs after skip -> 2 groups.
    spec.sides[0].raw_audio.active_pairs = Some(589);
    let pattern = AudioPattern::default_analog_ramp();
    spec.sides[0].raw_audio.pattern = pattern;

    let (bytes, report) = build_mmi_bytes(&spec).expect("build mmi");
    assert_eq!(report.sides[0].raw_audio_spec_skip_pairs, 4_414);
    assert_eq!(report.sides[0].raw_audio_active_pairs, 589);
    assert_eq!(report.sides[0].raw_audio_written_pairs, 4_414 + 589);
    assert_eq!(report.sides[0].raw_audio_written_bytes, (4_414 + 589) * 4);

    let mut archive = ZipArchive::new(Cursor::new(bytes)).expect("open zip");
    let mut pcm = Vec::new();
    archive
        .by_name(&report.sides[0].raw_audio_member)
        .expect("raw audio")
        .read_to_end(&mut pcm)
        .expect("read pcm");
    assert_eq!(pcm.len(), (4_414 + 589) * 4);

    let read_pair = |pair_idx: usize| -> (i16, i16) {
        let off = pair_idx * 4;
        let l = i16::from_le_bytes([pcm[off], pcm[off + 1]]);
        let r = i16::from_le_bytes([pcm[off + 2], pcm[off + 3]]);
        (l, r)
    };

    // ABA 0 pair 0, pair 587, and ABA 1 pair 0 (rollover).
    assert_eq!(read_pair(4_414), pattern.sample_at(0));
    assert_eq!(read_pair(4_414 + 587), pattern.sample_at(587));
    assert_eq!(read_pair(4_414 + 588), pattern.sample_at(588));
    assert_ne!(read_pair(4_414 + 587), read_pair(4_414 + 588));
}

#[test]
fn ecma130_mode1_sector_passes_edc_and_rspc_syndromes() {
    let mut user = [0u8; MODE1_USER_DATA_LEN];
    for (i, b) in user.iter_mut().enumerate() {
        *b = u8::try_from((i * 37 + 11) & 0xFF).unwrap();
    }
    let mut sector = [0u8; RAW_SECTOR_LEN];
    encode_mode1_sector(150, &user, &mut sector);

    // Sync + BCD MSF (150 = 00:02:00) + Mode 1.
    assert_eq!(
        &sector[0..12],
        &[
            0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00
        ]
    );
    assert_eq!(&sector[12..16], &[0x00, 0x02, 0x00, 0x01]);
    assert_eq!(&sector[16..2064], &user);
    assert_eq!(
        u32::from_le_bytes([sector[2064], sector[2065], sector[2066], sector[2067]]),
        ecma130_edc(&sector[0..2064])
    );
    assert_eq!(&sector[2068..2076], &[0u8; 8]);

    // Independent GF(2^8) syndrome check over poly 0x11D, alpha = 2.
    let gf_mul = |mut a: u8, mut b: u8| -> u8 {
        let mut p = 0u8;
        for _ in 0..8 {
            if (b & 1) != 0 {
                p ^= a;
            }
            let hi = a & 0x80;
            a <<= 1;
            if hi != 0 {
                a ^= 0x1D;
            }
            b >>= 1;
        }
        p
    };
    let gf_pow = |exp: usize| -> u8 {
        let mut v = 1u8;
        for _ in 0..exp {
            v = gf_mul(v, 2);
        }
        v
    };

    // P-parity syndromes: 43 columns x 26 rows (data 0..24 + P 24..26).
    for col in 0..43usize {
        for lane in 0..2usize {
            let mut s0 = 0u8;
            let mut s1 = 0u8;
            for row in 0..26usize {
                let d = sector[12 + (row * 43 + col) * 2 + lane];
                s0 ^= d;
                s1 ^= gf_mul(d, gf_pow(25 - row));
            }
            assert_eq!(s0, 0, "P syndrome S0 nonzero at col={col} lane={lane}");
            assert_eq!(s1, 0, "P syndrome S1 nonzero at col={col} lane={lane}");
        }
    }

    // Q-parity syndromes: 26 diagonals x 45 symbols (43 data+P + Q 43..45).
    for diag in 0..26usize {
        for lane in 0..2usize {
            let mut s0 = 0u8;
            let mut s1 = 0u8;
            for j in 0..43usize {
                let word_idx = (diag * 43 + j * 44) % (26 * 43);
                let d = sector[12 + word_idx * 2 + lane];
                s0 ^= d;
                s1 ^= gf_mul(d, gf_pow(44 - j));
            }
            let q0 = sector[2248 + diag * 2 + lane];
            let q1 = sector[2248 + (26 + diag) * 2 + lane];
            s0 ^= q0 ^ q1;
            s1 ^= gf_mul(q0, 2) ^ q1;
            assert_eq!(s0, 0, "Q syndrome S0 nonzero at diag={diag} lane={lane}");
            assert_eq!(s1, 0, "Q syndrome S1 nonzero at diag={diag} lane={lane}");
        }
    }
}

#[test]
fn digital_cue_timeline_matches_disc_content_worked_examples() {
    // Worked example 1 from `crates/top-content/src/disc/timeline.rs`:
    // 1000-sector Mode 1 data track 1 + separate 100-sector audio track 2 with
    // PREGAP 00:02:00 and POSTGAP 00:00:10 -> Track 2 INDEX 01 = 1300, lead-out = 1410.
    let tracks = vec![
        DigitalTrackSpec::Data {
            mode: DataSectorMode::Mode1Cooked2048,
            payload: vec![0xAA; 16],
            min_sectors: 1_000,
            explicit_initial_pregap: true,
            postgap_sectors: 0,
            flags: TrackFlags::default(),
        },
        DigitalTrackSpec::Audio {
            sectors: 100,
            stored_pregap_sectors: 0,
            virtual_pregap_sectors: 150,
            postgap_sectors: 10,
            extra_indices: Vec::new(),
            pattern: AudioPattern::Silent,
            flags: TrackFlags {
                pre: false,
                dcp: true,
            },
        },
    ];
    let plan = plan_digital_channel("side1/sub/disc.cue", &BinLayout::PerTrackBins, &tracks)
        .expect("plan worked example 1");
    assert_eq!(plan.track_toc, vec![(1, 0, 150), (2, 1_150, 1_300)]);
    assert_eq!(plan.lead_out_aba, 1_410);
    assert_eq!(plan.bin_files.len(), 2);
    assert_eq!(plan.bin_files[0].archive_path, "side1/sub/track01.bin");
    assert_eq!(plan.bin_files[1].archive_path, "side1/sub/track02.bin");
    assert!(plan.cue_text.contains("MODE1/2048"));
    assert!(plan.cue_text.contains("PREGAP 00:02:00"));
    assert!(plan.cue_text.contains("POSTGAP 00:00:10"));
    assert!(plan.cue_text.contains("FLAGS DCP"));

    // Worked example 2: shared 900-sector 2352 BIN, Track 2 stored INDEX 00 + INDEX 02.
    let tracks2 = vec![
        DigitalTrackSpec::Data {
            mode: DataSectorMode::Mode1Raw2352,
            payload: vec![1, 2, 3, 4],
            min_sectors: 600,
            explicit_initial_pregap: false,
            postgap_sectors: 0,
            flags: TrackFlags::default(),
        },
        DigitalTrackSpec::Audio {
            sectors: 150,
            stored_pregap_sectors: 150,
            virtual_pregap_sectors: 0,
            postgap_sectors: 0,
            extra_indices: vec![(2, 75)],
            pattern: AudioPattern::Silent,
            flags: TrackFlags::default(),
        },
    ];
    let plan2 = plan_digital_channel(
        "disc.cue",
        &BinLayout::SingleBin("disc.bin".to_owned()),
        &tracks2,
    )
    .expect("plan worked example 2");
    assert_eq!(plan2.track_toc, vec![(1, 0, 150), (2, 750, 900)]);
    assert_eq!(plan2.lead_out_aba, 1_050);
    assert!(plan2.cue_text.contains("INDEX 00 00:08:00"));
    assert!(plan2.cue_text.contains("INDEX 01 00:10:00"));
    assert!(plan2.cue_text.contains("INDEX 02 00:11:00"));
}

#[test]
fn two_side_reversed_preset_self_consistency_qon_vbi_and_manifest() {
    let spec = MmiSpec::two_side_reversed_cav_clv();
    let (bytes, report) = build_mmi_bytes(&spec).expect("build two-side preset");

    // Both sides use NTSC_FULL (910x525) and carry VBI.
    assert!(report.sides[0].has_vbi);
    assert!(report.sides[1].has_vbi);

    // Determinism check: second build is byte-for-byte identical.
    let (bytes2, _) = build_mmi_bytes(&spec).expect("second deterministic build");
    assert_eq!(bytes, bytes2, "builder output must be deterministic");

    let mut archive = ZipArchive::new(Cursor::new(bytes)).expect("open two-side zip");

    // Parse MediaInfo.json and verify Q3 stream table + reverse sequenceNo order (2 then 1).
    let mut manifest_str = String::new();
    archive
        .by_name("MediaInfo.json")
        .expect("MediaInfo.json")
        .read_to_string(&mut manifest_str)
        .expect("read manifest");
    let manifest: serde_json::Value = serde_json::from_str(&manifest_str).expect("valid JSON");
    assert_eq!(manifest["system"], "MegaLD");
    let media = manifest["media"].as_array().expect("media array");
    assert_eq!(media.len(), 2);
    assert_eq!(media[0]["sequenceNo"], 2);
    assert!(media[0]["format"].as_str().unwrap().ends_with("CLV"));
    assert_eq!(media[1]["sequenceNo"], 1);
    assert!(media[1]["format"].as_str().unwrap().ends_with("CAV"));

    // Q3 stream format & channels declarations match crates/top-content/src/mmi/mod.rs notes 1-4 table.
    for medium in media {
        let streams = medium["streams"].as_array().unwrap();
        assert_eq!(streams[0]["type"], "RawVideo");
        assert_eq!(streams[0]["format"], "QON");
        assert_eq!(streams[0]["channels"], 3);
        assert_eq!(streams[1]["type"], "RawAudio");
        assert_eq!(streams[1]["format"], "PCM");
        assert_eq!(streams[1]["channels"], 2);
        assert_eq!(streams[2]["type"], "Redbook");
        assert_eq!(streams[2]["name"], "DigitalAudio");
        assert_eq!(streams[2]["format"], "CUE");
        assert_eq!(streams[2]["channels"], 2);
    }

    // Verify Side 1 (index 1 in report) QON offsets, pictures, opcodes, and fixed-row VBI patterns.
    let side1_rep = &report.sides[1];
    let mut qon_bytes = Vec::new();
    {
        let mut vf = archive
            .by_name(&side1_rep.video_member)
            .expect("side1 video");
        assert_eq!(
            vf.compression(),
            zip::CompressionMethod::Stored,
            "RawVideo must be stored"
        );
        vf.read_to_end(&mut qon_bytes).expect("read qon");
    }

    assert_eq!(&qon_bytes[0..4], b"qon1");
    let width = u32::from_le_bytes(qon_bytes[4..8].try_into().unwrap());
    let height = u32::from_le_bytes(qon_bytes[8..12].try_into().unwrap());
    let channels = qon_bytes[12];
    let pic_count = u32::from_le_bytes(qon_bytes[16..20].try_into().unwrap());
    assert_eq!((width, height, channels, pic_count), (910, 525, 3, 13));

    let base = 24usize + (pic_count as usize) * 8;
    let stride = (width as usize) * 3;

    let decode_pic = |idx: usize| -> (Vec<u8>, u8) {
        let entry_off = 24 + idx * 8;
        let entry = u64::from_le_bytes(qon_bytes[entry_off..entry_off + 8].try_into().unwrap());
        let flags = u16::try_from(entry >> 48).unwrap();
        assert_eq!(flags, 0, "independent picture flags must be 0");
        let rel = usize::try_from(entry & 0x0000_FFFF_FFFF_FFFF).unwrap();
        let rec = base + rel;
        let len = u32::from_le_bytes(qon_bytes[rec..rec + 4].try_into().unwrap()) as usize;
        let payload = &qon_bytes[rec + 4..rec + 4 + len];
        self_check_decode_qoi2_rgb24(payload, (width * height) as usize)
            .expect("decode QON picture")
    };

    // Every QON index offset must point to a valid length-prefixed QOI2 picture.
    for i in 0..(pic_count as usize) {
        let (rgb, mask) = decode_pic(i);
        if i == 3 {
            assert_eq!(
                mask, 0b0111_1111,
                "picture 3 must exercise all 7 QOI2 opcodes"
            );
        }
        let a0 = self_check_decode_vbi_row_exact(&rgb[15 * stride..16 * stride]);
        let a1 = self_check_decode_vbi_row_exact(&rgb[16 * stride..17 * stride]);
        let b0 = self_check_decode_vbi_row_exact(&rgb[278 * stride..279 * stride]);
        match i {
            4 => {
                // Malformed primary (decodes to 0) with valid secondary stop fallback.
                assert_eq!(a0, 0);
                assert_eq!(a1, VBI_CAV_STOP);
            }
            5 => {
                // Valid non-stop primary masks secondary stop.
                assert_eq!(a0, vbi_cav_picture(3));
                assert_eq!(a1, VBI_CAV_STOP);
            }
            6 => {
                // Second-field-only stop ($82CFFF only on field B).
                assert_eq!(a0, vbi_cav_picture(4));
                assert_eq!(b0, VBI_CAV_STOP);
            }
            _ => {}
        }
    }
}

#[test]
fn reverse_zip_entry_order_preserves_member_bytes() {
    let spec_a = MmiSpec::compact_cav();
    let mut spec_b = MmiSpec::compact_cav();
    spec_b.archive.reverse_entry_order = true;

    let (bytes_a, rep_a) = build_mmi_bytes(&spec_a).expect("build A");
    let (bytes_b, rep_b) = build_mmi_bytes(&spec_b).expect("build B");

    let names_a: Vec<&str> = rep_a.entries.iter().map(|e| e.name.as_str()).collect();
    let names_b: Vec<&str> = rep_b.entries.iter().map(|e| e.name.as_str()).collect();
    assert_ne!(names_a, names_b, "entry order should differ");

    let mut za = ZipArchive::new(Cursor::new(bytes_a)).expect("open A");
    let mut zb = ZipArchive::new(Cursor::new(bytes_b)).expect("open B");
    assert_eq!(za.len(), zb.len());
    for name in names_a {
        let mut ba = Vec::new();
        let mut bb = Vec::new();
        za.by_name(name).unwrap().read_to_end(&mut ba).unwrap();
        zb.by_name(name).unwrap().read_to_end(&mut bb).unwrap();
        assert_eq!(ba, bb, "content mismatch for {name}");
    }
}

#[test]
fn full_length_streaming_small_knob_writes_and_reads_payload() {
    let dir = test_tempdir();
    let path = dir.path().join("full-length-small-knob.mmi");

    let payload = b"MEGA LD STREAMING KNOB TEST PAYLOAD".to_vec();
    let opts = FullLengthOptions {
        data_sectors: 8,
        audio_sectors: 16,
        data_payload: payload.clone(),
        video_regions: VideoRegions {
            lead_in: 2,
            active: 4,
            lead_out: 1,
        },
        ..FullLengthOptions::default()
    };

    let report = write_full_length_mmi(&path, &opts).expect("stream small-knob MMI");
    let side = &report.sides[0];
    assert!(!side.has_vbi, "COMPACT full-length preset has no VBI");
    assert_eq!(side.digital_lead_out_aba, 150 + 8 + 150 + 16);

    let bin_entry = report
        .entries
        .iter()
        .find(|e| {
            std::path::Path::new(&e.name)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("bin"))
        })
        .expect("BIN entry present");

    let mut file = File::open(&path).expect("open mmi");
    let mut archive = ZipArchive::new(&mut file).expect("parse ZIP64");
    assert!(archive.by_name("MediaInfo.json").is_ok());
    drop(archive);

    file.seek(SeekFrom::Start(bin_entry.data_offset + 16))
        .expect("seek Track 1 user data");
    let mut read_back = vec![0u8; payload.len()];
    file.read_exact(&mut read_back)
        .expect("read Track 1 payload");
    assert_eq!(read_back, payload);
}

#[test]
#[ignore = "writes >600 MiB full-length fixture under CARGO_TARGET_DIR; run with -- --ignored"]
fn full_length_streaming_exceeds_256mib_resident_cap() {
    let dir = test_tempdir();
    let path = dir.path().join("full-length-30min.mmi");

    let payload = b"MEGA LD FULL LENGTH BOOT PAYLOAD 12345678".to_vec();
    let opts = FullLengthOptions {
        data_payload: payload.clone(),
        // 150 data + 134,700 audio = 134,850 stored sectors = 317,167,200 bytes (~302.5 MiB > 256 MiB).
        ..FullLengthOptions::default()
    };

    let report = write_full_length_mmi(&path, &opts).expect("stream full-length MMI");
    let side = &report.sides[0];
    assert_eq!(side.digital_lead_out_aba, 150 + 150 + 150 + 134_700);
    assert_eq!(
        side.raw_audio_active_pairs,
        u64::from(side.digital_lead_out_aba) * PAIRS_PER_SECTOR
    );

    let bin_entry = report
        .entries
        .iter()
        .find(|e| {
            std::path::Path::new(&e.name)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("bin"))
        })
        .expect("BIN entry present");
    assert!(
        bin_entry.uncompressed_size > 268_435_456,
        "full-length BIN must exceed 256 MiB resident cap, got {}",
        bin_entry.uncompressed_size
    );

    let mut file = File::open(&path).expect("open full-length mmi");
    let mut archive = ZipArchive::new(&mut file).expect("parse full-length ZIP64");
    assert!(archive.by_name("MediaInfo.json").is_ok());
    drop(archive);

    file.seek(SeekFrom::Start(bin_entry.data_offset + 16))
        .expect("seek Track 1 user data");
    let mut read_back = vec![0u8; payload.len()];
    file.read_exact(&mut read_back)
        .expect("read Track 1 payload");
    assert_eq!(read_back, payload);
}

#[test]
#[allow(clippy::too_many_lines)]
fn broken_variants_each_inject_their_exact_single_defect() {
    let base = MmiSpec::compact_cav();

    let read_member = |bytes: Vec<u8>, name: &str| -> Vec<u8> {
        let mut za = ZipArchive::new(Cursor::new(bytes)).expect("valid zip");
        let mut out = Vec::new();
        za.by_name(name)
            .expect("member exists")
            .read_to_end(&mut out)
            .expect("read member");
        out
    };

    // 1. UnknownStreamType
    {
        let (bytes, _) = build_broken_mmi_bytes(
            &base,
            &BrokenVariant::UnknownStreamType {
                spelling: "AnalogSubcode".to_owned(),
            },
        )
        .unwrap();
        let s = String::from_utf8(read_member(bytes, "MediaInfo.json")).unwrap();
        assert!(s.contains("\"AnalogSubcode\""));
    }

    // 2. CompressedRawVideo
    {
        let (bytes, rep) =
            build_broken_mmi_bytes(&base, &BrokenVariant::CompressedRawVideo).unwrap();
        let mut za = ZipArchive::new(Cursor::new(bytes)).unwrap();
        assert_eq!(
            za.by_name(&rep.sides[0].video_member)
                .unwrap()
                .compression(),
            zip::CompressionMethod::Deflated
        );
    }

    // 3. TruncatedQonIndex
    {
        let (bytes, rep) =
            build_broken_mmi_bytes(&base, &BrokenVariant::TruncatedQonIndex).unwrap();
        let qon = read_member(bytes, &rep.sides[0].video_member);
        let n = u32::from_le_bytes(qon[16..20].try_into().unwrap()) as usize;
        assert!(qon.len() < 24 + 8 * n);
    }

    // 4. MismatchedRegionCounts (lead_out bumped, lead_in intact so RawAudio skip stays valid)
    {
        let (bytes, rep) =
            build_broken_mmi_bytes(&base, &BrokenVariant::MismatchedRegionCounts).unwrap();
        let mut za = ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut s = String::new();
        za.by_name("MediaInfo.json")
            .unwrap()
            .read_to_string(&mut s)
            .unwrap();
        let v: serde_json::Value = serde_json::from_str(&s).unwrap();
        let st = &v["media"][0]["streams"][0];
        assert_eq!(st["framesInLeadInRegion"], 3, "lead-in kept valid");
        let sum = st["framesInLeadInRegion"].as_u64().unwrap()
            + st["framesInActiveRegion"].as_u64().unwrap()
            + st["framesInLeadOutRegion"].as_u64().unwrap();
        let mut qon = Vec::new();
        za.by_name(&rep.sides[0].video_member)
            .unwrap()
            .read_to_end(&mut qon)
            .unwrap();
        let qon_n = u64::from(u32::from_le_bytes(qon[16..20].try_into().unwrap()));
        assert_ne!(sum, qon_n);
    }

    // 5. BadCueReference
    {
        let (bytes, rep) = build_broken_mmi_bytes(&base, &BrokenVariant::BadCueReference).unwrap();
        let mut za = ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut cue = String::new();
        za.by_name(&rep.sides[0].cue_member)
            .unwrap()
            .read_to_string(&mut cue)
            .unwrap();
        assert!(cue.contains("does_not_exist.bin"));
        assert!(za.by_name("side1/digital/does_not_exist.bin").is_err());
    }

    // 6. MissingCueMember
    {
        let (bytes, _) = build_broken_mmi_bytes(&base, &BrokenVariant::MissingCueMember).unwrap();
        let mut za = ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut s = String::new();
        za.by_name("MediaInfo.json")
            .unwrap()
            .read_to_string(&mut s)
            .unwrap();
        assert!(s.contains("missing/nonexistent.cue"));
        assert!(za.by_name("missing/nonexistent.cue").is_err());
    }

    // 7. BadZipCrc
    {
        let (bytes, rep) = build_broken_mmi_bytes(&base, &BrokenVariant::BadZipCrc).unwrap();
        let mut za = ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut buf = Vec::new();
        assert!(
            za.by_name(&rep.sides[0].raw_audio_member)
                .unwrap()
                .read_to_end(&mut buf)
                .is_err(),
            "corrupted CRC must fail ZIP extraction"
        );
    }

    // 8. ConflictingZipMetadata (CD uncompressed size == local + 1)
    {
        let (bytes, rep) =
            build_broken_mmi_bytes(&base, &BrokenVariant::ConflictingZipMetadata).unwrap();
        let lfh_uncomp = u32::from_le_bytes(bytes[22..26].try_into().unwrap());
        let za = ZipArchive::new(Cursor::new(bytes)).unwrap();
        let cd_uncomp = za.index_for_name("MediaInfo.json").unwrap();
        let _ = cd_uncomp;
        let expected_local = u32::try_from(rep.entries[0].uncompressed_size).unwrap();
        assert_eq!(lfh_uncomp, expected_local);
        let mut za2 = za;
        assert_eq!(
            za2.by_name("MediaInfo.json").unwrap().size(),
            u64::from(lfh_uncomp) + 1
        );
    }

    // 9. CaseCollisionMembers
    {
        let (bytes, _) =
            build_broken_mmi_bytes(&base, &BrokenVariant::CaseCollisionMembers).unwrap();
        let za = ZipArchive::new(Cursor::new(bytes)).unwrap();
        let names: Vec<String> = za.file_names().map(|r| r.unwrap().into_owned()).collect();
        assert!(
            names.iter().any(|n| n == "MediaInfo.json")
                && names.iter().any(|n| n == "mediainfo.json")
        );
    }

    // 10. UnsafeMemberPath (both manifest file and ZIP entry use ../escape.qon)
    {
        let (bytes, _) = build_broken_mmi_bytes(&base, &BrokenVariant::UnsafeMemberPath).unwrap();
        let mut za = ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut s = String::new();
        za.by_name("MediaInfo.json")
            .unwrap()
            .read_to_string(&mut s)
            .unwrap();
        assert!(s.contains("\"../escape.qon\""));
        assert!(za.by_name("../escape.qon").is_ok());
    }

    // 11. MissingMediaInfo
    {
        let (bytes, _) = build_broken_mmi_bytes(&base, &BrokenVariant::MissingMediaInfo).unwrap();
        let mut za = ZipArchive::new(Cursor::new(bytes)).unwrap();
        assert!(za.by_name("MediaInfo.json").is_err());
    }

    // 12. MalformedMediaInfoJson
    {
        let (bytes, _) =
            build_broken_mmi_bytes(&base, &BrokenVariant::MalformedMediaInfoJson).unwrap();
        let s = String::from_utf8(read_member(bytes, "MediaInfo.json")).unwrap();
        assert!(serde_json::from_str::<serde_json::Value>(&s).is_err());
    }

    // 13. DuplicateJsonKeys
    {
        let (bytes, _) = build_broken_mmi_bytes(&base, &BrokenVariant::DuplicateJsonKeys).unwrap();
        let s = String::from_utf8(read_member(bytes, "MediaInfo.json")).unwrap();
        assert_eq!(s.matches("\"system\"").count(), 2);
    }

    // 14. WrongSystem
    {
        let (bytes, _) = build_broken_mmi_bytes(
            &base,
            &BrokenVariant::WrongSystem {
                system: "LDROM2".to_owned(),
            },
        )
        .unwrap();
        let v: serde_json::Value =
            serde_json::from_slice(&read_member(bytes, "MediaInfo.json")).unwrap();
        assert_eq!(v["system"], "LDROM2");
    }

    // 15. EmptyMediaList
    {
        let (bytes, _) = build_broken_mmi_bytes(&base, &BrokenVariant::EmptyMediaList).unwrap();
        let v: serde_json::Value =
            serde_json::from_slice(&read_member(bytes, "MediaInfo.json")).unwrap();
        assert!(v["media"].as_array().unwrap().is_empty());
    }

    // 16. AmbiguousSideIdentity
    {
        let (bytes, _) =
            build_broken_mmi_bytes(&base, &BrokenVariant::AmbiguousSideIdentity).unwrap();
        let v: serde_json::Value =
            serde_json::from_slice(&read_member(bytes, "MediaInfo.json")).unwrap();
        let arr = v["media"].as_array().unwrap();
        assert_eq!(arr.len(), 2);
        assert_eq!(arr[0]["name"], arr[1]["name"]);
        assert_eq!(arr[0]["sequenceNo"], arr[1]["sequenceNo"]);
    }

    // 17. WrongRedbookStreamName
    {
        let (bytes, _) =
            build_broken_mmi_bytes(&base, &BrokenVariant::WrongRedbookStreamName).unwrap();
        let v: serde_json::Value =
            serde_json::from_slice(&read_member(bytes, "MediaInfo.json")).unwrap();
        assert_eq!(v["media"][0]["streams"][2]["name"], "NotDigitalAudio");
    }

    // 18. InterframeQonHeader
    {
        let (bytes, rep) =
            build_broken_mmi_bytes(&base, &BrokenVariant::InterframeQonHeader).unwrap();
        let qon = read_member(bytes, &rep.sides[0].video_member);
        assert_ne!(u16::from_le_bytes([qon[14], qon[15]]) & 1, 0);
    }

    // 19. InterframeQonPicture
    {
        let (bytes, rep) =
            build_broken_mmi_bytes(&base, &BrokenVariant::InterframeQonPicture).unwrap();
        let qon = read_member(bytes, &rep.sides[0].video_member);
        let entry0 = u64::from_le_bytes(qon[24..32].try_into().unwrap());
        assert_eq!(entry0 >> 48, 0x8000);
    }

    // 20. BadQonMagic
    {
        let (bytes, rep) = build_broken_mmi_bytes(&base, &BrokenVariant::BadQonMagic).unwrap();
        let qon = read_member(bytes, &rep.sides[0].video_member);
        assert_eq!(&qon[0..4], b"qon0");
    }

    // 21. OverlappingQonRecords
    {
        let (bytes, rep) =
            build_broken_mmi_bytes(&base, &BrokenVariant::OverlappingQonRecords).unwrap();
        let qon = read_member(bytes, &rep.sides[0].video_member);
        let off1 = u64::from_le_bytes(qon[32..40].try_into().unwrap()) & 0x0000_FFFF_FFFF_FFFF;
        assert_eq!(off1, 2);
    }

    // 22. OutOfBoundsQonOffset
    {
        let (bytes, rep) =
            build_broken_mmi_bytes(&base, &BrokenVariant::OutOfBoundsQonOffset).unwrap();
        let qon = read_member(bytes, &rep.sides[0].video_member);
        let n = u64::from(u32::from_le_bytes(qon[16..20].try_into().unwrap()));
        let off0 = u64::from_le_bytes(qon[24..32].try_into().unwrap()) & 0x0000_FFFF_FFFF_FFFF;
        assert!(24 + 8 * n + off0 > qon.len() as u64);
    }

    // 23–25. QOI2 picture errors: TruncatedQoi2Picture, Qoi2RunPastEnd, Qoi2TrailingPayload
    for variant in [
        BrokenVariant::TruncatedQoi2Picture,
        BrokenVariant::Qoi2RunPastEnd,
        BrokenVariant::Qoi2TrailingPayload,
    ] {
        let (bytes, rep) = build_broken_mmi_bytes(&base, &variant).unwrap();
        let qon = read_member(bytes, &rep.sides[0].video_member);
        let w = u32::from_le_bytes(qon[4..8].try_into().unwrap()) as usize;
        let h = u32::from_le_bytes(qon[8..12].try_into().unwrap()) as usize;
        let n = u32::from_le_bytes(qon[16..20].try_into().unwrap()) as usize;
        let base_off = 24 + 8 * n;
        let len = u32::from_le_bytes(qon[base_off..base_off + 4].try_into().unwrap()) as usize;
        let payload = &qon[base_off + 4..base_off + 4 + len];
        assert!(
            self_check_decode_qoi2_rgb24(payload, w * h).is_err(),
            "variant {variant:?} should fail QOI2 decode"
        );
    }

    // 26. MisalignedRawAudio
    {
        let (bytes, rep) =
            build_broken_mmi_bytes(&base, &BrokenVariant::MisalignedRawAudio).unwrap();
        let pcm = read_member(bytes, &rep.sides[0].raw_audio_member);
        assert_eq!(pcm.len() % 4, 2);
        assert_eq!(pcm.len() as u64, rep.sides[0].raw_audio_written_bytes);
    }

    // 27. ShortRawAudioLeadIn (Nit 3: spec skip and written bytes reported separately)
    {
        let (bytes, rep) =
            build_broken_mmi_bytes(&base, &BrokenVariant::ShortRawAudioLeadIn).unwrap();
        let pcm = read_member(bytes, &rep.sides[0].raw_audio_member);
        assert_eq!(rep.sides[0].raw_audio_spec_skip_pairs, 4_414);
        assert_eq!(rep.sides[0].raw_audio_written_pairs, 4_314);
        assert_eq!(rep.sides[0].raw_audio_written_bytes, 4_314 * 4);
        assert_eq!(pcm.len() as u64, rep.sides[0].raw_audio_written_bytes);
        assert!(rep.sides[0].raw_audio_written_bytes < rep.sides[0].raw_audio_spec_skip_pairs * 4);
    }

    // 28. ShortRawAudioActive
    {
        let (bytes, rep) =
            build_broken_mmi_bytes(&base, &BrokenVariant::ShortRawAudioActive).unwrap();
        let pcm = read_member(bytes, &rep.sides[0].raw_audio_member);
        let active_pairs = (pcm.len() as u64 / 4) - rep.sides[0].raw_audio_spec_skip_pairs;
        let normalized_groups = active_pairs.div_ceil(PAIRS_PER_SECTOR);
        assert!(normalized_groups < u64::from(rep.sides[0].digital_lead_out_aba));
    }

    // 29. InvalidCueSyntax
    {
        let (bytes, rep) = build_broken_mmi_bytes(&base, &BrokenVariant::InvalidCueSyntax).unwrap();
        let cue = String::from_utf8(read_member(bytes, &rep.sides[0].cue_member)).unwrap();
        assert!(cue.contains("BOGUS_DIRECTIVE"));
    }

    // 30. ZeroActiveVideoRegion (region sum matches QON N, only active == 0 fails)
    {
        let (bytes, rep) =
            build_broken_mmi_bytes(&base, &BrokenVariant::ZeroActiveVideoRegion).unwrap();
        let mut za = ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut s = String::new();
        za.by_name("MediaInfo.json")
            .unwrap()
            .read_to_string(&mut s)
            .unwrap();
        let v: serde_json::Value = serde_json::from_str(&s).unwrap();
        let st = &v["media"][0]["streams"][0];
        assert_eq!(st["framesInActiveRegion"], 0);
        let sum = st["framesInLeadInRegion"].as_u64().unwrap()
            + st["framesInLeadOutRegion"].as_u64().unwrap();
        let mut qon = Vec::new();
        za.by_name(&rep.sides[0].video_member)
            .unwrap()
            .read_to_end(&mut qon)
            .unwrap();
        assert_eq!(
            u64::from(u32::from_le_bytes(qon[16..20].try_into().unwrap())),
            sum
        );
    }
}
