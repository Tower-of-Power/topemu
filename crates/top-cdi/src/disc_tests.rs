// SPDX-License-Identifier: MPL-2.0
//! Tests of the disc label, the directories and the subheader ranges, with
//! the examples of the specification.

use crate::label::{BLOCK_BYTES, DirectoryRecord, LabelRecord, PathEntry};
use crate::sector::{PixelCoding, Resolution, Subheader, Submode, VideoCoding};

/// Writes `bytes` at `offset`.
fn put(block: &mut [u8], offset: usize, bytes: &[u8]) {
    block[offset..offset + bytes.len()].copy_from_slice(bytes);
}

/// The descriptor of Figure III.3 with neutral names.
fn descriptor() -> [u8; BLOCK_BYTES] {
    let mut block = [0; BLOCK_BYTES];
    put(&mut block, 0, b"\x01CD-I \x01");
    block[8..72].fill(b' ');
    block[574..702].fill(b' ');
    put(&mut block, 8, b"CD-RTOS");
    put(&mut block, 40, b"Sample volume");
    put(&mut block, 84, &200_000_u32.to_be_bytes());
    put(&mut block, 136, &2358_u32.to_be_bytes());
    put(&mut block, 148, &19_u32.to_be_bytes());
    put(&mut block, 574, b"Menu");
    block
}

#[test]
fn volume_descriptor_fields() {
    let block = descriptor();
    let Some(LabelRecord::Volume(volume)) = LabelRecord::parse(&block) else {
        panic!("a volume descriptor");
    };
    assert!(volume.standard_characters());
    assert_eq!(volume.system(), b"CD-RTOS");
    assert_eq!(volume.name(), b"Sample volume");
    assert_eq!(volume.application(), b"Menu");
    assert_eq!(volume.blocks(), 200_000);
    assert_eq!(
        (volume.path_table_block(), volume.path_table_bytes()),
        (19, 2358)
    );
}

#[test]
fn label_record_types() {
    let mut block = descriptor();
    block[0] = 0xff;
    assert_eq!(LabelRecord::parse(&block), Some(LabelRecord::Terminator));
    block[0] = 2;
    let other = LabelRecord::parse(&block);
    assert!(matches!(other, Some(LabelRecord::Volume(v)) if !v.standard_characters()));
    block[0] = 3;
    assert_eq!(LabelRecord::parse(&block), None);
    // An ISO 9660 descriptor is not a CD-i one.
    block[0] = 1;
    put(&mut block, 1, b"CD001");
    assert_eq!(LabelRecord::parse(&block), None);
}

#[test]
fn path_table_entries_are_padded_to_even_sizes() {
    let table =
        b"\x01\0\0\0\0\x1d\0\x01\0\0\x04\0\0\0\x01\x02\0\x01CMDS\x05\0\0\0\x03\x04\0\x02ATLAS\0";
    let expected: [(u32, u16, &[u8]); 3] =
        [(0x1d, 1, b"\0"), (0x102, 1, b"CMDS"), (0x304, 2, b"ATLAS")];
    let mut rest: &[u8] = table;
    for (block, parent, name) in expected {
        let (entry, after) = PathEntry::parse(rest).expect("an entry");
        assert_eq!(
            entry,
            PathEntry {
                block,
                parent,
                name
            }
        );
        rest = after;
    }
    assert_eq!(PathEntry::parse(rest), None);
    // Cut in the middle of the first name.
    assert_eq!(PathEntry::parse(&table[..8]), None);
}

/// The directory record of Figure III.10.
fn figure_10() -> [u8; 48] {
    let mut record = [0; 48];
    record[0] = 48;
    record[9] = 29;
    put(&mut record, 14, &1_000_000_u32.to_be_bytes());
    put(&mut record, 18, &[0x39, 0x08, 0x18, 0x0a, 0x20, 0x03]);
    put(&mut record, 26, &[2, 4]);
    record[32] = 5;
    put(&mut record, 33, b"GAMES");
    put(&mut record, 38, &[0, 10, 0, 5]);
    put(&mut record, 42, &[0x00, 0x55]);
    record[46] = 2;
    record
}

#[test]
fn directory_record_of_the_specification() {
    let mut block = [0; 100];
    put(&mut block, 0, &figure_10());
    let (record, rest) = DirectoryRecord::parse(&block).expect("a record");
    let expected = DirectoryRecord {
        block: 29,
        size: 1_000_000,
        hidden: false,
        interleave: (2, 4),
        name: b"GAMES",
        attributes: 0x0055,
        file: 2,
    };
    assert_eq!(record, expected);
    assert!(!record.is_directory() && !record.is_cd_da());
    // Zeros fill the block.
    assert_eq!(DirectoryRecord::parse(rest), None);
    assert_eq!(DirectoryRecord::parse(&block[..47]), None);
}

#[test]
fn directory_names_of_even_size_have_a_pad_byte() {
    // Name of 4 bytes: the tail moves up by one byte and gets it back.
    let mut record = figure_10();
    record[32] = 4;
    record[37] = 0;
    put(&mut record, 42, &[0x80, 0x55]);
    let (parsed, rest) = DirectoryRecord::parse(&record).expect("a record");
    assert_eq!((parsed.name, parsed.file), (&b"GAME"[..], 2));
    assert!(parsed.is_directory() && rest.is_empty());
    // A size too small for the fields is refused.
    record[0] = 40;
    assert_eq!(DirectoryRecord::parse(&record), None);
}

#[test]
fn channel_ranges_follow_the_class() {
    for (submode, limit) in [(Submode::AUDIO | Submode::FORM, 16), (Submode::VIDEO, 32)] {
        for (channel, valid) in [(0, true), (limit - 1, true), (limit, false)] {
            let subheader = Subheader::from_bytes([1, channel, submode, 0]);
            assert_eq!(subheader.channel_in_range(), valid, "{submode:X} {channel}");
        }
    }
    assert!(!Subheader::from_bytes([0, 1, Submode::FORM, 0]).channel_in_range());
}

#[test]
fn video_coding_byte() {
    let coding = VideoCoding(0x55);
    assert_eq!(coding.pixels(), Some(PixelCoding::Dyuv));
    assert_eq!(coding.resolution(), Some(Resolution::Double));
    assert!(coding.has(VideoCoding::ODD_LINES) && !coding.has(VideoCoding::APPLICATION));
    let named = (0..16).filter(|&code| VideoCoding(code).pixels().is_some());
    assert_eq!(named.count(), 9);
    assert_eq!(VideoCoding(0x20).resolution(), None);
}
