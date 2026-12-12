// SPDX-License-Identifier: MPL-2.0
//! Original synthetic firmware shared by the loopback library and its host.
use top_core::ngcd::Firmware;

pub fn firmware() -> Firmware {
    let mut system = vec![0; 524_288];
    system[..8].copy_from_slice(&[0x00, 0x10, 0xd0, 0x00, 0x00, 0xc0, 0x01, 0x00]);
    // Red backdrop, and write both pad latches and Start/Select to three
    // independent memory-card bytes on every iteration.
    let words: [u16; 24] = [
        0x13fc, 1, 0x00ff, 0x0119, 0x33fc, 0x4f00, 0x0040, 0x1ffe, 0x13f9, 0x0030, 0x0000, 0x0080,
        0x0001, 0x13f9, 0x0034, 0x0000, 0x0080, 0x0003, 0x13f9, 0x0038, 0x0000, 0x0080, 0x0005,
        0x60e0,
    ];
    for (bytes, word) in system[0x100..].chunks_exact_mut(2).zip(words) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    Firmware::from_normalized(system.into(), vec![0; 131_072].into()).unwrap()
}
