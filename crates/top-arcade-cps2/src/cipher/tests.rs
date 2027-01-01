// SPDX-License-Identifier: MPL-2.0
//! Made-up configurations and words. The expected values come from an
//! independent script that runs the tables of the first reference.

use super::*;
use alloc::{vec, vec::Vec};

/// Key 0123456789abcdef with one encrypted block.
const IMAGE: [u8; KEY_LEN] = [
    0xff, 0x00, 0x02, 0x40, 0x00, 0x0b, 0x33, 0x31, 0x11, 0x12, 0x22, 0x23, 0x9a, 0x8b, 0x12, 0x03,
    0xde, 0xcf, 0x56, 0x47,
];

fn security(blocks: usize) -> Security {
    Security {
        key: 0x0123_4567_89ab_cdef,
        encrypted: blocks * BLOCK,
    }
}

fn program(words: &[(usize, u16)], length: usize) -> Vec<u8> {
    let mut bytes = vec![0; length];
    for &(at, value) in words {
        bytes[at..at + 2].copy_from_slice(&value.to_be_bytes());
    }
    bytes
}

#[test]
fn configuration_image_gives_the_key_and_the_inclusive_range() {
    assert_eq!(Security::decode(&IMAGE), Some(security(1)));
    let mut image = IMAGE;
    image[19] = 0x45;
    assert_eq!(Security::decode(&image), Some(security(2)));
    (image[0], image[19]) = (0, 0x44);
    assert_eq!(Security::decode(&image), Some(security(0x400)));
    assert_eq!(Security::decode(&[0xff; KEY_LEN]), None);
}

#[test]
fn known_words_depend_on_key_address_and_ciphertext() {
    let words = [
        (0x0, 0x0000, 0x8a23),
        (0x2, 0x1234, 0xf8d6),
        (0x100, 0x4e71, 0x87b1),
        (0x3ffe, 0xa55a, 0x37aa),
        (0x1_fffe, 0x0000, 0xfe27),
        // Sixteen address bits enter the cipher, so this repeats offset 0.
        (0x2_0000, 0xffff, 0xcbcb),
        (0x2_0002, 0x1234, 0xf8d6),
    ];
    let stored: Vec<_> = words.iter().map(|&(at, cipher, _)| (at, cipher)).collect();
    let plain = decipher(&program(&stored, 0x2_4000), security(9));
    assert_eq!(plain.len(), 0x2_4000);
    for (at, _, expected) in words {
        assert_eq!(word(&plain, at), expected, "{at:x}");
    }
    let other = Security {
        key: 0x0123_4567_89ab_cdee,
        ..security(9)
    };
    assert_ne!(decipher(&program(&stored, 0x2_4000), other), plain);
}

#[test]
fn every_address_maps_the_words_one_to_one() {
    let engine = Engine::new(&SECOND);
    let keys = SECOND.schedule(0xfedc_ba98_7654_3210);
    let mut seen = vec![false; 0x1_0000];
    for value in 0..=u16::MAX {
        let out = usize::from(engine.run(value, keys));
        assert!(!core::mem::replace(&mut seen[out], true));
    }
}

#[test]
fn deciphered_words_end_with_the_last_block_or_the_sockets() {
    let bytes = program(&[], 0x8000);
    assert_eq!(decipher(&bytes, security(1)).len(), BLOCK);
    assert_eq!(decipher(&bytes, security(0x400)).len(), 0x8000);
}
