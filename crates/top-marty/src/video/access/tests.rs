// SPDX-License-Identifier: MPL-2.0
use top_state::{MemClass, MemId};

use super::*;
use crate::map::{Switches, decode};

fn memory() -> MemBlock {
    let id = MemId {
        path: [0; 4],
        key: 1,
    };
    MemBlock::new(id, MemClass::Volatile, VRAM_SIZE)
}

fn place(address: u32) -> usize {
    locate(decode(address, Switches::POWER_ON)).expect("a linear window")
}

fn set_mask(mask: &mut WriteMask, bytes: [u8; 4]) {
    for (index, half) in (0..).zip(bytes.chunks_exact(2)) {
        mask.write_port(0x0458, index);
        mask.write_port(0x045a, half[0]);
        mask.write_port(0x045b, half[1]);
    }
}

#[test]
fn the_mask_registers_read_back() {
    let mut mask = WriteMask::default();
    assert_eq!(mask.bytes, [0xff; 4]);
    set_mask(&mut mask, [0x12, 0x34, 0x56, 0x78]);
    // Bit 1 of the index reads back and selects nothing.
    for index in 0..4 {
        mask.write_port(0x0458, 0xf0 | index);
        assert_eq!(mask.read_port(0x0458), index);
        let expected = [[0x12, 0x34], [0x56, 0x78]][usize::from(index & 1)];
        assert_eq!([0x045a, 0x045b].map(|port| mask.read_port(port)), expected);
    }
    assert_eq!(mask.read_port(0x0459), 0xff);
    mask.write_port(0x0459, 0);
    assert_eq!(mask.bytes, [0x12, 0x34, 0x56, 0x78]);
}

#[test]
fn masked_bits_keep_their_value() {
    let bytes = [0x0f, 0xf0, 0x3c, 0x81];
    let mut mask = WriteMask::default();
    set_mask(&mut mask, bytes);
    let old = 0x5a;
    let expected = |lane: usize, value: u8| old & !bytes[lane] | value & bytes[lane];
    for base in [0xa0_0000, 0xa4_0000, 0xb0_0000, 0xb0_0004] {
        for lane in 0..4 {
            let mut vram = memory();
            let first = place(base);
            assert!(vram.write(first, &[old; 4]));
            mask.write(&mut vram, first + lane, 0xc7, false);
            for other in 0..4 {
                let byte = if other == lane {
                    expected(lane, 0xc7)
                } else {
                    old
                };
                assert_eq!(read(&vram, first + other, false), u16::from(byte));
            }
        }
        for lane in [0, 2] {
            let mut vram = memory();
            let first = place(base);
            assert!(vram.write(first, &[old; 4]));
            mask.write(&mut vram, first + lane, 0x39c7, true);
            let word = [expected(lane, 0xc7), expected(lane + 1, 0x39)];
            assert_eq!(read(&vram, first + lane, true), u16::from_le_bytes(word));
            assert_eq!(read(&vram, first + (lane ^ 2), true), 0x5a5a);
        }
    }
}

#[test]
fn both_windows_show_the_same_memory() {
    let mask = WriteMask::default();
    let mut vram = memory();
    // Four bytes of page 0, then four of page 1.
    for address in (0..VRAM_SIZE as u32).step_by(2) {
        let value = (address >> 1) as u16 ^ (address >> 17) as u16;
        mask.write(&mut vram, place(0xb0_0000 + address), value, true);
        let page = address >> 2 & 1;
        let other = page * 0x4_0000 + (address >> 3) * 4 + (address & 3);
        assert_eq!(read(&vram, place(0xa0_0000 + other), true), value);
        // Each window repeats in its block.
        assert_eq!(read(&vram, place(0xb8_0000 + address), true), value);
        assert_eq!(read(&vram, place(0xa8_0000 + other), true), value);
    }
}

#[test]
fn other_windows_have_no_place() {
    for address in [0x0c_0000, 0x0c_ff81, 0, 0xc0_0000, 0xc2_0000] {
        assert_eq!(locate(decode(address, Switches::POWER_ON)), None);
    }
}

#[test]
fn waits_in_grid_ticks() {
    // 5.07, 3.39 and 3.28 clocks of 2160 ticks.
    assert_eq!(
        [READ_WAIT, WRITE_WAIT, NEXT_READ_WAIT],
        [10_952, 7324, 7088]
    );
}

#[test]
fn state_validation() {
    let good = WriteMask::default();
    assert!(good.validate().is_ok());
    assert!(WriteMask { index: 4, ..good }.validate().is_err());
}
