// SPDX-License-Identifier: MPL-2.0
//! The frame buffer read-out after §3.4.13 and the `FB_R_CTRL` table of §8.4.2
//! of the system architecture document.

use top_pvr2::readout::{Output, pixel_bytes, read_line};
use top_pvr2_format::texture::{SIZE, view32_to_view64};

/// Reads two pixels that are stored from `address` on the 32-bit path.
fn read(control: u32, address: u32, stored: &[u8]) -> [Output; 2] {
    let mut memory = vec![0; SIZE as usize];
    for (at, &byte) in (address..).zip(stored) {
        memory[view32_to_view64(at) as usize] = byte;
    }
    let mut line = [Output::default(); 2];
    read_line(&memory, control, address, &mut line);
    line
}

const fn output(colour: [u8; 3], chroma: bool) -> Output {
    Output { colour, chroma }
}

#[test]
fn sizes() {
    let sizes = [0, 1, 2, 3].map(|depth: u32| pixel_bytes(depth << 2));
    assert_eq!(sizes, [2, 2, 3, 4]);
}

#[test]
fn rgb555_takes_the_low_bits_from_the_register() {
    // Red 31, green 1, blue 16; then black with the unused bit set.
    let stored = [0x30, 0x7C, 0x00, 0x80];
    assert_eq!(
        read(0, 0x100, &stored),
        [output([0xF8, 0x08, 0x80], true), output([0, 0, 0], true)]
    );
    assert_eq!(
        read(5 << 4, 0x100, &stored),
        [output([0xFD, 0x0D, 0x85], true), output([5, 5, 5], true)]
    );
}

#[test]
fn rgb565_green_takes_two_bits() {
    // Red 1, green 63, blue 2; then black.
    let stored = [0xE2, 0x0F, 0x00, 0x00];
    assert_eq!(
        read(5 << 4 | 1 << 2, 0x100, &stored),
        [output([0x0D, 0xFD, 0x15], true), output([5, 1, 5], true)]
    );
}

#[test]
fn packed_pixels_cross_words() {
    // Three bytes a pixel: the second one is in two words.
    let stored = [0x11, 0x22, 0x33, 0x44, 0x55, 0x66];
    assert_eq!(
        read(7 << 4 | 2 << 2, 0x100, &stored),
        [
            output([0x33, 0x22, 0x11], true),
            output([0x66, 0x55, 0x44], true)
        ]
    );
}

#[test]
fn chroma_compares_the_alpha() {
    let stored = [0x11, 0x22, 0x33, 0x7F, 0x44, 0x55, 0x66, 0x80];
    assert_eq!(
        read(0x80 << 8 | 3 << 2, 0x40_0000, &stored),
        [
            output([0x33, 0x22, 0x11], false),
            output([0x66, 0x55, 0x44], true)
        ]
    );
}

#[test]
fn an_address_wraps_at_the_end_of_the_memory() {
    let mut memory = vec![0; SIZE as usize];
    memory[view32_to_view64(SIZE - 2) as usize] = 0x1F;
    memory[view32_to_view64(0) as usize] = 0x1F;
    let mut line = [Output::default(); 2];
    read_line(&memory, 0, SIZE - 2, &mut line);
    assert_eq!(line, [output([0, 0, 0xF8], true); 2]);
}
