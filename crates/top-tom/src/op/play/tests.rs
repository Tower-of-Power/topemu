// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::op::FLAG_RMW;

const COUNT: u64 = 1000;
const BYTES: u64 = 0x1f00_a35c_0081_ff04;

/// A raster inside a pass, with distinct palette and line-buffer words.
fn live_pass() -> (Raster, super::super::Pass) {
    let mut raster = Raster::new(false);
    for (offset, value) in [
        (0x2e, 7),
        (0x3e, 1),
        (0x38, 2),
        (0x3a, 2),
        (0x3c, 0x402),
        (0x48, 2),
        (0x28, 0x201),
    ] {
        raster.write(offset, value, u16::MAX);
    }
    for index in 0..256 {
        raster.write(0x400 + 2 * index, 0x5a00 ^ (index * 0x0101), u16::MAX);
    }
    let mut at = 0;
    while raster.pass().is_none() {
        assert!(at < 100, "the raster never started a pass");
        raster.tick(at, 1, &mut ());
        at += 1;
    }
    let pass = raster.pass().unwrap();
    assert!(raster.write_pass(pass, pass.start, 0, &[0xbeef; 720]));
    (raster, pass)
}

#[test]
fn a_whole_phrase_matches_the_per_tick_path() {
    let (blank, pass) = live_pass();
    let mut whole = 0;
    for depth in 0..6_u64 {
        for flags in [
            0,
            FLAG_TRANS,
            FLAG_REFLECT,
            FLAG_TRANS | FLAG_REFLECT,
            FLAG_RMW,
        ] {
            for x in [-70_i16, -3, 0, 5, 700, 718, 719, 720] {
                for first in [0, 2, 8, 34] {
                    let x = u64::from(u16::from_ne_bytes(x.to_ne_bytes()) & 0xfff);
                    let attributes = x | depth << 12 | 2 << 28 | 0x2b << 38 | flags | first << 49;
                    let mut fast = Row::new(attributes);
                    fast.fetch(BYTES);
                    let mut slow = fast;
                    let (mut fast_raster, mut slow_raster) = (blank, blank);

                    let before = fast;
                    let Some(ticks) =
                        fast.play_phrase(&mut fast_raster, pass.start, pass, COUNT, &mut |_, _| {})
                    else {
                        assert!(depth == 5 || flags == FLAG_RMW);
                        assert_eq!((fast, fast_raster), (before, blank));
                        continue;
                    };
                    whole += 1;
                    let mut spent = 0;
                    while slow.plot.is_some() {
                        slow.draw(&mut slow_raster, pass, pass.start, &mut |_, _| {});
                        spent += 1;
                    }
                    assert_eq!((ticks, fast), (spent, slow));
                    assert_eq!(fast_raster, slow_raster);

                    let mut short = before;
                    let mut untouched = blank;
                    assert_eq!(
                        short.play_phrase(
                            &mut untouched,
                            pass.start,
                            pass,
                            ticks - 1,
                            &mut |_, _| {}
                        ),
                        None
                    );
                    assert_eq!((short, untouched), (before, blank));
                }
            }
        }
    }
    assert_eq!(whole, 5 * 4 * 8 * 4);
}
