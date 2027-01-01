// SPDX-License-Identifier: MPL-2.0
//! Compressed GD-ROM fixtures constructed without an external encoder.

use super::*;
use std::io::Write;
use top_disc::{Density, MediaKind};

const FRAMES_PER_HUNK: usize = 4;
const HUNK_BYTES: usize = FRAMES_PER_HUNK * UNIT as usize;
const HUNKS: usize = 11_252;
const FIRST_HIGH_HUNK: usize = 11_250;

fn crc16(bytes: &[u8]) -> u16 {
    let mut crc = 0xffffu16;
    for &byte in bytes {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            let polynomial = if crc & 0x8000 != 0 { 0x1021 } else { 0 };
            crc = (crc << 1) ^ polynomial;
        }
    }
    crc
}

fn deflate(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

fn cdzl_hunk(raw: &[u8; HUNK_BYTES]) -> Vec<u8> {
    // CD Deflate stream stores main channel and subcode in separate planes.
    let mut main = Vec::new();
    let mut sub = Vec::new();
    for unit in raw.as_chunks::<{ UNIT as usize }>().0 {
        main.extend_from_slice(&unit[..SECTOR]);
        sub.extend_from_slice(&unit[SECTOR..]);
    }
    let main = deflate(&main);
    let mut out = vec![0]; // No reconstructed ECC sectors.
    out.extend_from_slice(&u16::try_from(main.len()).unwrap().to_be_bytes());
    out.extend(main);
    out.extend(deflate(&sub));
    out
}

fn cdzs_hunk(raw: &[u8; HUNK_BYTES]) -> Vec<u8> {
    let mut main = Vec::new();
    let mut sub = Vec::new();
    for unit in raw.as_chunks::<{ UNIT as usize }>().0 {
        main.extend_from_slice(&unit[..SECTOR]);
        sub.extend_from_slice(&unit[SECTOR..]);
    }
    let main = super::tests::zstd_frame(&main);
    let mut out = vec![0]; // No reconstructed ECC sectors.
    out.extend_from_slice(&u16::try_from(main.len()).unwrap().to_be_bytes());
    out.extend(main);
    out.extend(super::tests::zstd_frame(&sub));
    out
}

fn append_metadata(file: &mut Vec<u8>, tag: [u8; 4]) {
    let rows = [
        "TRACK:1 TYPE:MODE1 SUBTYPE:NONE FRAMES:4 PAD:0 PREGAP:0 PGTYPE:MODE1 PGSUB:NONE POSTGAP:0",
        "TRACK:2 TYPE:AUDIO SUBTYPE:NONE FRAMES:44996 PAD:44992 PREGAP:0 PGTYPE:AUDIO PGSUB:NONE POSTGAP:0",
        "TRACK:3 TYPE:MODE1 SUBTYPE:NONE FRAMES:8 PAD:0 PREGAP:0 PGTYPE:MODE1 PGSUB:NONE POSTGAP:0",
    ];
    let meta = file.len() as u64;
    file[48..56].copy_from_slice(&meta.to_be_bytes());
    for (index, row) in rows.iter().enumerate() {
        let length = u32::try_from(row.len() + 1).unwrap();
        let next = if index + 1 == rows.len() {
            0
        } else {
            file.len() as u64 + 16 + u64::from(length)
        };
        file.extend_from_slice(&tag);
        file.extend_from_slice(&(0x0100_0000 | length).to_be_bytes());
        file.extend_from_slice(&next.to_be_bytes());
        file.extend_from_slice(row.as_bytes());
        file.push(0);
    }
}

fn packed_chd(tag: [u8; 4], codec_tag: [u8; 4]) -> Vec<u8> {
    let mut file = vec![0; 124];
    file[..8].copy_from_slice(b"MComprHD");
    file[8..12].copy_from_slice(&124u32.to_be_bytes());
    file[12..16].copy_from_slice(&5u32.to_be_bytes());
    file[16..20].copy_from_slice(&codec_tag);
    file[32..40].copy_from_slice(&((HUNKS * HUNK_BYTES) as u64).to_be_bytes());
    file[56..60].copy_from_slice(&u32::try_from(HUNK_BYTES).unwrap().to_be_bytes());
    file[60..64].copy_from_slice(&UNIT.to_be_bytes());

    // A flat Huffman tree gives each of the 16 type codes a four-bit code.
    // Unused high bits are unnecessary because this fixture has even hunks.
    let mut map = vec![0x44; 8 + HUNKS / 2];
    let mut entries = Vec::new();
    let mut values = Vec::new();
    for hunk in 0..HUNKS {
        let (codec, offset, length, crc) = if matches!(hunk, 0 | 1 | FIRST_HIGH_HUNK) {
            let mut raw = [0; HUNK_BYTES];
            if hunk == 1 {
                raw[..2].copy_from_slice(if tag == *b"CHGT" {
                    &[0x34, 0x12]
                } else {
                    &[0x12, 0x34]
                });
            }
            if hunk == FIRST_HIGH_HUNK {
                raw[..16].copy_from_slice(b"SEGA SEGAKATANA ");
            }
            let compressed = if codec_tag == *b"cdzs" {
                cdzs_hunk(&raw)
            } else {
                cdzl_hunk(&raw)
            };
            let offset = file.len() as u64;
            let length = u16::try_from(compressed.len()).unwrap();
            let crc = crc16(&raw);
            file.extend(compressed);
            values.extend_from_slice(&length.to_be_bytes());
            values.extend_from_slice(&crc.to_be_bytes());
            (0, offset, length, crc)
        } else {
            // A self reference to hunk 0 covers the pad and all-zero data.
            values.extend_from_slice(&0u16.to_be_bytes());
            (5, 0, 0, 0)
        };
        if hunk.is_multiple_of(2) {
            map[8 + hunk / 2] = codec << 4;
        } else {
            map[8 + hunk / 2] |= codec;
        }
        entries.extend_from_slice(&[codec, 0]);
        entries.extend_from_slice(&length.to_be_bytes());
        entries.extend_from_slice(&offset.to_be_bytes()[2..]);
        entries.extend_from_slice(&crc.to_be_bytes());
    }
    map.extend(values);
    append_metadata(&mut file, tag);
    let map_offset = file.len() as u64;
    file[40..48].copy_from_slice(&map_offset.to_be_bytes());
    file.extend_from_slice(&u32::try_from(map.len()).unwrap().to_be_bytes());
    file.extend_from_slice(&124u64.to_be_bytes()[2..]);
    file.extend_from_slice(&crc16(&entries).to_be_bytes());
    file.extend_from_slice(&[16, 16, 0, 0]); // Length, self address, parent address, reserved.
    file.extend(map);
    file
}

#[test]
fn compressed_gdrom_matches_gdi_and_identifies_dreamcast() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let gdi = root.join("disc.gdi");
    std::fs::write(
        &gdi,
        b"3\n1 0 4 2048 low.bin 0\n2 4 0 2352 audio.raw 0\n3 45000 4 2048 high.bin 0\n",
    )
    .unwrap();
    std::fs::write(root.join("low.bin"), [0; 4 * 2048]).unwrap();
    let mut audio = [0; 4 * 2352];
    audio[..2].copy_from_slice(&[0x34, 0x12]);
    std::fs::write(root.join("audio.raw"), audio).unwrap();
    let mut high = [0; 8 * 2048];
    high[..16].copy_from_slice(b"SEGA SEGAKATANA ");
    std::fs::write(root.join("high.bin"), high).unwrap();
    let options = ImportOptions::new();
    let gd = crate::disc::stream_disc(&gdi, &options, &StreamOptions::default()).unwrap();

    for codec_tag in [*b"cdzl", *b"cdzs"] {
        for tag in [*b"CHGD", *b"CHGT"] {
            let path = root.join("disc.chd");
            std::fs::write(&path, packed_chd(tag, codec_tag)).unwrap();
            let scan = crate::disc::probe_disc_file(&path, &options).unwrap();
            let chd = scan.disc.unwrap();
            assert_eq!(
                scan.evidence.identification,
                crate::DiscIdentification::Identified(crate::DiscFamily::Dreamcast)
            );
            assert_eq!(scan.fingerprint, Some(gd.fingerprint()));
            assert_eq!(chd.toc().media_kind(), MediaKind::GdRom);
            assert!(!chd.has_cd_audio());
            assert_eq!(chd.toc().layout(), gd.toc().layout());
            assert_eq!(chd.toc().media_digest(), gd.toc().media_digest());
            let layout = chd.toc().layout().unwrap();
            assert_eq!(layout.area_toc(Density::High).unwrap().lead_out, 45_158);
            assert!(!chd.toc().contains_frame(158));

            for at in [0, 150, 154, 45_000, 45_150, 45_157] {
                let mut actual = Frame::default();
                let mut expected = Frame::default();
                chd.toc().read_normalized(at, &mut actual).unwrap();
                gd.toc().read_normalized(at, &mut expected).unwrap();
                assert_eq!(actual.raw, expected.raw);
                assert_eq!(actual.subcode, expected.subcode);
            }
        }
    }
}

#[test]
fn gd_sectors_are_read_by_their_address_on_the_whole_disc() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("disc.chd");
    for codec_tag in [*b"cdzl", *b"cdzs"] {
        std::fs::write(&path, packed_chd(*b"CHGD", codec_tag)).unwrap();
        let disc = GdSectors::open(&path).unwrap();
        let first = disc.read(45_000).unwrap();
        assert!(first.starts_with(b"SEGA SEGAKATANA "));
        assert_eq!(disc.read(45_007).unwrap(), [0; 2048]);
        // An audio track, the space between the areas, and the end of the disc.
        for lba in [4, 20_000, 45_008, u32::MAX] {
            assert!(disc.read(lba).is_err(), "{lba}");
        }
    }
    let compact = dir.path().join("compact.chd");
    let track =
        "TRACK:1 TYPE:MODE1 SUBTYPE:NONE FRAMES:4 PREGAP:0 PGTYPE:MODE1 PGSUB:NONE POSTGAP:0";
    crate::disc::chd_fixture::synthetic(&compact, &[track], 4);
    assert!(GdSectors::open(&compact).is_err());
}
