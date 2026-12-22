// SPDX-License-Identifier: MPL-2.0
extern crate alloc;

use alloc::vec::Vec;

use super::super::{Action, Blitter, Transfer};

fn write(blitter: &mut Blitter, offset: u32, value: u32) {
    let [a, b, c, d] = value.to_be_bytes();
    blitter.write_word(offset, u16::from_be_bytes([a, b]), u16::MAX);
    blitter.write_word(offset + 2, u16::from_be_bytes([c, d]), u16::MAX);
}

fn fixture(seed: u32, shape: u32) -> Blitter {
    let mut blitter = Blitter::default();
    let pixel = 1 << 16;
    let fraction = 3 << 16;
    let bpp16 = 4 << 3;
    let bpp8 = 3 << 3;
    let pitch = 5 << 11;
    let source = (12 << 21) | 1;
    let pattern = 1 << 16;
    let (a1, a2, command) = match shape {
        0 => (pixel | bpp16, pixel | bpp16, pattern),
        1 => (pixel | bpp16, pixel | bpp16, source),
        2 => (bpp16, bpp16, source),
        3 => (bpp16, bpp16, (1 << 17) | (1 << 12)),
        4 => (fraction | bpp8, pixel | bpp16, source | (1 << 11)),
        _ => (fraction | bpp16, pixel | bpp16, source | (1 << 11)),
    };
    write(&mut blitter, 0x00, 0x200);
    write(&mut blitter, 0x04, a1 | pitch);
    write(&mut blitter, 0x0c, seed & 15);
    write(&mut blitter, 0x10, 0x0001_0000);
    write(&mut blitter, 0x1c, 1);
    write(&mut blitter, 0x20, seed.wrapping_mul(611) & 0xffff);
    write(&mut blitter, 0x24, 0x1000);
    write(&mut blitter, 0x28, a2 | pitch);
    write(&mut blitter, 0x30, (seed >> 2) & 15);
    write(&mut blitter, 0x34, 0x0001_0000);
    write(&mut blitter, 0x3c, ((1 + seed % 4) << 16) | (1 + seed % 63));
    write(&mut blitter, 0x68, seed.wrapping_mul(0x8910_3143));
    write(&mut blitter, 0x6c, seed.wrapping_mul(0x4128_134a));
    write(&mut blitter, 0x70, seed.wrapping_mul(0x814));
    write(&mut blitter, 0x38, command | (1 << 9) | (1 << 10));
    blitter
}

fn transfer(slot: Transfer) -> (u64, u64) {
    let data = u64::from(slot.address).wrapping_mul(0x116c_247b_2df3_a0c1);
    (data, 2 + u64::from(slot.address & 7))
}

#[test]
fn generated_play_blits_match_exact_slots_clocks_and_writeback() {
    for shape in 0..6 {
        for seed in 1..=31 {
            let mut fast = fixture(seed, shape);
            let mut reference = fast;
            let mut expected = Vec::new();
            let mut clocks = 0;
            loop {
                let data = match reference.action() {
                    Action::Transfer(slot) => {
                        expected.push(slot);
                        let (data, spent) = transfer(slot);
                        clocks += spent;
                        data
                    }
                    Action::Tick => {
                        clocks += 1;
                        0
                    }
                    action => panic!("unexpected {action:?} for shape {shape}, seed {seed}"),
                };
                if reference.complete(data) {
                    break;
                }
            }

            let mut expected = expected.into_iter();
            let elapsed = fast.play_burst(|slot| {
                assert_eq!(expected.next(), Some(slot), "shape {shape}, seed {seed}");
                Some(transfer(slot))
            });
            assert_eq!(expected.next(), None);
            assert_eq!(elapsed, Some(clocks), "shape {shape}, seed {seed}");
            assert_eq!(fast.image(), reference.image());
        }
    }
}
