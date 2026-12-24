// SPDX-License-Identifier: MPL-2.0
//! The generated flash ROM, read the way the homebrew system library reads the
//! one of a console.

use top_dc::flash_image::{BLOCK, SIZE, Settings, check_value, write_image};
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

#[test]
fn the_other_partitions_are_empty() {
    let image = image(ConsoleProfile::default(), Settings::default());
    assert!(block(&image[..0x1_0000], 4, 0).is_none());
    assert!(block(&image[0x1_0000..0x1_8000], 3, 0).is_none());
    assert!(image[18..0x1_0000].iter().all(|&byte| byte == 0xFF));
    assert!(image[0x1_8000..0x1_A000].iter().all(|&byte| byte == 0));
}
