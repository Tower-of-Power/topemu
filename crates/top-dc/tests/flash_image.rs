// SPDX-License-Identifier: MPL-2.0
//! The generated flash ROM, read the way the homebrew system library reads the
//! one of a console.

use top_dc::flash_image::{BLOCK, SIZE, Settings, check_value, keep_clock, write_image};
use top_dc::profile::{ConsoleProfile, ConsoleRegion, Language};

fn image(profile: ConsoleProfile, settings: Settings) -> Box<[u8; SIZE]> {
    let mut image: Box<[u8; SIZE]> = vec![0; SIZE].into_boxed_slice().try_into().unwrap();
    write_image(profile, settings, &mut image);
    image
}

/// The newest block `logical` of a partition, with a check of the mark, the
/// bitmap and the check value.
fn block(partition: &[u8], number: u8, logical: u16) -> Option<&[u8]> {
    assert_eq!(&partition[..16], b"KATANA_FLASH____");
    assert_eq!(partition[16..18], [number, 0]);
    let bitmap = partition.len().div_ceil(BLOCK * BLOCK * 8) * BLOCK;
    let bitmap = &partition[partition.len() - bitmap..];
    let used = (0..8 * bitmap.len())
        .take_while(|bit| bitmap[bit / 8] & (0x80 >> (bit % 8)) == 0)
        .count();
    let blocks = partition.chunks_exact(BLOCK).skip(1).take(used);
    blocks
        .rev()
        .filter(|block| u16::from_le_bytes([block[62], block[63]]) == check_value(&block[..62]))
        .find(|block| u16::from_le_bytes([block[0], block[1]]) == logical)
}

#[test]
fn check_value_of_the_standard_text() {
    // The published result of this CRC (GENIBUS) for the digits 1 to 9.
    assert_eq!(check_value(b"123456789"), 0xD64E);
}

#[test]
fn factory_partition() {
    for (region, code) in [
        (ConsoleRegion::Japan, b"00000"),
        (ConsoleRegion::NorthAmerica, b"00110"),
        (ConsoleRegion::Europe, b"00211"),
    ] {
        let image = image(ConsoleProfile::retail(region), Settings::default());
        let factory = &image[0x1_A000..0x1_C000];
        assert_eq!(&factory[..5], code);
        assert_eq!(&factory[5..15], b"Dreamcast ");
        assert_eq!(factory[..160], factory[160..320]);
        let sum: u32 = factory[..85].iter().map(|&byte| u32::from(byte)).sum();
        assert_eq!(u32::from(factory[85]), sum % 256);
        // Inverted sum, sum, identifier, type and version.
        assert_eq!(factory[86..96], [0xFF, 0, 0, 0, 0, 0, 0, 0, 0xFF, 0xFF]);
    }
}

#[test]
fn settings_partition() {
    let profile = ConsoleProfile {
        language: Language::French,
        ..ConsoleProfile::retail(ConsoleRegion::Europe)
    };
    let settings = Settings {
        clock_set: 0x5C12_3456,
        mono: true,
        manual_start: false,
    };
    let with = image(profile, settings);
    let found = block(&with[0x1_C000..], 2, 5).expect("a settings block");
    assert_eq!(found[2..6], [0x56, 0x34, 0x12, 0x5C]);
    assert_eq!(found[7..10], [3, 1, 0]);
    assert!(found[10..62].iter().all(|&byte| byte == 0xFF));

    let settings = Settings {
        manual_start: true,
        ..Settings::default()
    };
    let with = image(profile, settings);
    let found = block(&with[0x1_C000..], 2, 5).expect("a settings block");
    assert_eq!(found[7..10], [3, 0, 1]);

    let console = block(&with[0x1_C000..], 2, 0).expect("a console block");
    assert_eq!(console[2..32], console[32..62]);
    assert_eq!(&console[14..22], b"00000000");
    assert!(block(&with[0x1_C000..], 2, 0xE0).is_none());
}

/// The time in the newest settings block.
fn clock_set(image: &[u8; SIZE]) -> u32 {
    let found = block(&image[0x1_C000..], 2, 5).expect("a settings block");
    u32::from_le_bytes(found[2..6].try_into().unwrap())
}

#[test]
fn the_settings_keep_up_with_the_clock() {
    const DAY: u32 = 86_400;
    let settings = Settings {
        clock_set: 1000 * DAY,
        mono: true,
        manual_start: true,
    };
    let mut image = image(ConsoleProfile::default(), settings);
    let first = image.clone();

    // Recent enough: nothing is written.
    for now in [1000 * DAY, 1023 * DAY - 1] {
        keep_clock(now, &mut image);
        assert_eq!(image, first);
    }
    // Too old, and a clock that went back.
    for now in [1023 * DAY, 5000 * DAY, 4999 * DAY] {
        keep_clock(now, &mut image);
        assert_eq!(clock_set(&image), now);
    }
    let found = block(&image[0x1_C000..], 2, 5).expect("a settings block");
    let before = block(&first[0x1_C000..], 2, 5).expect("a settings block");
    assert_eq!(found[6..62], before[6..62]);
    assert_eq!(found[8..10], [1, 1]);
    // ADR-0069 S12: only the witness field and its CRC in block 2 (0x1_C080) change;
    // the bitmap, unused space and every other block stay identical.
    assert_eq!(image[..0x1_C082], first[..0x1_C082]);
    assert_eq!(image[0x1_C086..0x1_C0BE], first[0x1_C086..0x1_C0BE]);
    assert_eq!(image[0x1_C0C0..], first[0x1_C0C0..]);
    assert!(block(&image[0x1_C000..], 2, 0).is_some());
}

/// The question that the boot ROM asks itself before the menu.
fn date_is_asked_for(image: &[u8; SIZE], clock: u32) -> bool {
    let set = clock_set(image);
    clock < set || clock > set + 30 * 86_400
}

#[test]
fn a_long_pause_needs_no_date_and_keeps_the_settings() {
    const DAY: u32 = 86_400;
    let settings = Settings {
        clock_set: 1000 * DAY,
        mono: true,
        manual_start: false,
    };
    let mut image = image(ConsoleProfile::default(), settings);
    // Bytes that this crate has no name for, as in the block of a console.
    image[0x1_C080 + 10..0x1_C080 + 14].copy_from_slice(&[0x7D, 0x0A, 0x62, 0x61]);
    let sum = check_value(&image[0x1_C080..0x1_C080 + 62]);
    image[0x1_C080 + 62..0x1_C080 + 64].copy_from_slice(&sum.to_le_bytes());
    let before: Vec<u8> = block(&image[0x1_C000..], 2, 5).unwrap().into();

    let start = 1040 * DAY;
    assert!(date_is_asked_for(&image, start));
    keep_clock(start, &mut image);
    assert!(!date_is_asked_for(&image, start));
    let after = block(&image[0x1_C000..], 2, 5).unwrap();
    assert_eq!(after[..2], before[..2]);
    assert_eq!(after[6..62], before[6..62]);
}

#[test]
fn a_full_settings_partition_updates_in_place_and_unreadable_stays() {
    // Even with every slot in the settings partition marked used, in-place
    // update succeeds without modifying the bitmap.
    let mut full = image(ConsoleProfile::default(), Settings::default());
    for byte in &mut full[SIZE - BLOCK..SIZE - BLOCK + 32] {
        *byte = 0;
    }
    let before_bitmap = full[SIZE - BLOCK..].to_vec();
    keep_clock(300 * 86_400, &mut full);
    assert_eq!(clock_set(&full), 300 * 86_400);
    assert_eq!(&full[SIZE - BLOCK..], before_bitmap.as_slice());

    let mut broken = image(ConsoleProfile::default(), Settings::default());
    broken[0x1_C080 + 62] ^= 1;
    for mut image in [
        broken,
        vec![0xFF; SIZE].into_boxed_slice().try_into().unwrap(),
    ] {
        let before = image.clone();
        keep_clock(300 * 100 * 86_400, &mut image);
        assert_eq!(image, before);
    }
}

#[test]
fn the_other_partitions_are_empty() {
    let image = image(ConsoleProfile::default(), Settings::default());
    assert!(block(&image[..0x1_0000], 4, 0).is_none());
    assert!(block(&image[0x1_0000..0x1_8000], 3, 0).is_none());
    assert!(image[18..0x1_0000].iter().all(|&byte| byte == 0xFF));
    assert!(image[0x1_8000..0x1_A000].iter().all(|&byte| byte == 0));
}
