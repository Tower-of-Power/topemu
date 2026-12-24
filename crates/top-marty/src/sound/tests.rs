// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;

use super::*;
use crate::{
    clock::{MICROSECOND, PCM_SAMPLE},
    interrupt::{Interrupts, Line},
};

const MASK: u16 = 0x04ea;
const FLAGS: u16 = 0x04eb;

/// Both chips on the interrupt controllers, and the time of the program.
struct Bench {
    fm: Fm,
    pcm: Pcm,
    interrupts: Interrupts,
    now: u64,
}

impl Bench {
    /// Every channel is silent and wave memory has no marker.
    fn new() -> Self {
        let mut pcm = Pcm::new();
        for bank in 0..16 {
            pcm.write(0x04f7, bank);
            for offset in 0..0x1000 {
                pcm.write_wave(offset, 0x80);
            }
        }
        Self {
            fm: Fm::new(),
            pcm,
            interrupts: Interrupts::new(),
            now: 0,
        }
    }

    fn wait(&mut self, ticks: u64) {
        self.now += ticks;
        self.fm.advance(self.now, |_, _| {});
        self.pcm.advance(self.now, |_, _| {});
    }

    /// Write a register of the FM chip, with the waits a program needs.
    fn set_fm(&mut self, register: u8, value: u8) {
        self.fm.write(0x04d8, register);
        self.wait(5 * MICROSECOND);
        self.fm.write(0x04da, value);
        self.wait(50 * MICROSECOND);
    }

    /// Play channel 0 from address 0, one byte a sample.
    fn play(&mut self) {
        self.pcm.write(0x04f7, 0x40);
        for (port, value) in (0x04f0..).zip([0, 0, 0x00, 0x08, 0, 0, 0]) {
            self.pcm.write(port, value);
        }
        self.pcm.write(0x04f8, 0xfe);
        self.pcm.write(0x04f7, 0xc0);
    }

    /// Request bit of line 13 in the second controller.
    fn line(&mut self) -> bool {
        let level = interrupt(&self.fm, &self.pcm);
        self.interrupts.set_line(Line::Sound, level);
        self.interrupts.write(0x0010, 0x0a);
        self.interrupts.read(0x0010) & 0x20 != 0
    }

    fn cause(&self) -> u8 {
        cause(&self.fm, &self.pcm)
    }
}

/// Follows the measurement of the console test \[2, `t313_irq.c`]: half a second
/// with the mask clear, then every flag for one pass through wave memory.
#[test]
fn every_block_raises_the_flag_of_its_region() {
    let mut bench = Bench::new();
    bench.play();
    bench.wait(500_000 * MICROSECOND);
    assert_eq!(bench.pcm.read(FLAGS), 0);
    assert_eq!((bench.cause(), bench.line()), (0, false));

    bench.pcm.write(MASK, 0xff);
    let mut flags = Vec::new();
    // Half a second ends in the third block.
    for block in 3..19 {
        let end = block * 4096 * PCM_SAMPLE;
        bench.wait(end - 1 - bench.now);
        assert_eq!((bench.cause(), bench.line()), (0, false), "{block}");
        bench.wait(1);
        assert_eq!((bench.cause(), bench.line()), (0x08, true), "{block}");
        flags.push(bench.pcm.read(FLAGS));
        assert_eq!((bench.cause(), bench.line()), (0, false), "{block}");
    }
    let expected = [2, 2, 4, 4, 8, 8, 16, 16, 32, 32, 64, 64, 128, 128, 1, 1];
    assert_eq!(flags, expected);
}

#[test]
fn the_mask_counts_when_the_block_ends() {
    let mut bench = Bench::new();
    let block = 4096 * PCM_SAMPLE;
    bench.play();
    bench.pcm.write(MASK, 0x0a);
    assert_eq!(bench.pcm.read(MASK), 0x0a);
    // Regions 0 and 2 stay quiet, and flags add up until the read.
    bench.wait(2 * block);
    assert!(!bench.pcm.interrupt());
    bench.wait(6 * block);
    assert_eq!(bench.pcm.peek(FLAGS), 0x0a);
    // A new mask leaves the flags alone, and a write to them does nothing.
    bench.pcm.write(MASK, 0);
    bench.pcm.write(FLAGS, 0);
    assert!(bench.line());
    assert_eq!(bench.pcm.read(FLAGS), 0x0a);
    // A block that ended behind the mask is not made up for.
    bench.wait(block);
    bench.pcm.write(MASK, 0xff);
    assert_eq!(bench.pcm.read(FLAGS), 0);
    // A reset clears both.
    bench.wait(block);
    assert!(bench.pcm.interrupt());
    bench.pcm.reset(bench.now);
    assert_eq!((bench.pcm.read(MASK), bench.pcm.read(FLAGS)), (0, 0));
}

#[test]
fn the_line_waits_for_both_causes() {
    // Which of the two is cleared first.
    for pcm_first in [true, false] {
        let mut bench = Bench::new();
        bench.pcm.write(MASK, 0xff);
        // Timer A, 24 samples, with its flag enabled.
        bench.set_fm(0x24, 0xfa);
        bench.set_fm(0x25, 0);
        bench.set_fm(0x27, 0x05);
        bench.wait(2_000 * MICROSECOND);
        assert_eq!((bench.cause(), bench.line()), (0x01, true));
        bench.play();
        bench.wait(4096 * PCM_SAMPLE);
        assert_eq!((bench.cause(), bench.line()), (0x09, true));
        if pcm_first {
            assert_eq!(bench.pcm.read(FLAGS), 0x01);
            assert_eq!((bench.cause(), bench.line()), (0x01, true));
            bench.set_fm(0x27, 0x30);
        } else {
            bench.set_fm(0x27, 0x30);
            assert_eq!((bench.cause(), bench.line()), (0x08, true));
            assert_eq!(bench.pcm.read(FLAGS), 0x01);
        }
        assert_eq!((bench.cause(), bench.line()), (0, false));
    }
}
