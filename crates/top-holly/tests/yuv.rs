// SPDX-License-Identifier: MPL-2.0
//! The YUV converter, from §3.8.1 of the system architecture manual.

use top_holly::core_regs::{CoreRegs, TA_YUV_TEX_BASE, TA_YUV_TEX_CNT, TA_YUV_TEX_CTRL};
use top_holly::sb::{Interrupts, SB_ISTNRM};
use top_holly::vram::{Path, SIZE, read};
use top_holly::yuv::{UNIT_BYTES, YuvConverter};

struct Bench {
    converter: YuvConverter,
    regs: CoreRegs,
    memory: Vec<u8>,
    irq: Interrupts,
}

impl Bench {
    fn new(base: u32, ctrl: u32) -> Self {
        let mut bench = Self {
            converter: YuvConverter::default(),
            regs: CoreRegs::power_on(),
            memory: vec![0; SIZE as usize],
            irq: Interrupts::default(),
        };
        bench.regs.write(TA_YUV_TEX_CTRL, ctrl);
        bench.regs.write(TA_YUV_TEX_BASE, base);
        bench.converter.start(&mut bench.regs);
        bench
    }

    fn feed(&mut self, bytes: &[u8]) {
        for unit in bytes.chunks_exact(UNIT_BYTES) {
            self.converter.feed(
                unit.try_into().expect("32 bytes"),
                &mut self.regs,
                &mut self.memory[..],
                &mut self.irq,
            );
        }
    }

    fn count(&self) -> u32 {
        self.regs.read(TA_YUV_TEX_CNT)
    }

    fn done(&self) -> bool {
        self.irq.read(SB_ISTNRM) == Some(1 << 6)
    }

    /// Y0, U, Y1, V of the texel pair at `address`.
    fn pair(&self, address: u32) -> [u8; 4] {
        let [u, y0, v, y1] = read::<4>(&self.memory, Path::Wide, address);
        [y0, u, y1, v]
    }
}

/// A value for the pixel at `x`, `y` that differs between neighbours.
fn luma(x: usize, y: usize) -> u8 {
    u8::try_from(y * 16 + x).expect("below 256")
}

/// The Y data of `blocks` in the order left, right, lower left, lower right.
fn luma_blocks(blocks: core::ops::Range<usize>) -> Vec<u8> {
    let mut out = Vec::new();
    for block in blocks {
        for y in 0..8 {
            for x in 0..8 {
                out.push(luma(block % 2 * 8 + x, block / 2 * 8 + y));
            }
        }
    }
    out
}

/// 64 consecutive values from `first` on.
fn chroma(first: u8) -> Vec<u8> {
    (first..first + 64).collect()
}

fn macroblock_420() -> Vec<u8> {
    [chroma(0), chroma(64), luma_blocks(0..4)].concat()
}

#[test]
fn yuv420_macroblock() {
    let mut bench = Bench::new(0x0060_0000, 0);
    bench.feed(&macroblock_420());
    assert_eq!(bench.count(), 1);
    assert!(bench.done());
    for y in 0..16_u8 {
        for x in (0..16_u8).step_by(2) {
            let address = 0x0060_0000 + u32::from(y) * 32 + u32::from(x) * 2;
            let u = y / 2 * 8 + x / 2;
            let left = y * 16 + x;
            assert_eq!(bench.pair(address), [left, u, left + 1, 64 + u], "{x} {y}");
        }
    }
}

#[test]
fn yuv422_macroblock() {
    let mut bench = Bench::new(0, 1 << 24);
    let input = [
        chroma(0),
        chroma(64),
        luma_blocks(0..2),
        chroma(128),
        chroma(192 - 1),
        luma_blocks(2..4),
    ]
    .concat();
    assert_eq!(input.len(), 512);
    bench.feed(&input);
    assert!(bench.done());
    for y in 0..16_u8 {
        for x in (0..16_u8).step_by(2) {
            let address = u32::from(y) * 32 + u32::from(x) * 2;
            let at = y % 8 * 8 + x / 2;
            let (u, v) = if y < 8 {
                (at, 64 + at)
            } else {
                (128 + at, 191 + at)
            };
            let left = y * 16 + x;
            assert_eq!(bench.pair(address), [left, u, left + 1, v], "{x} {y}");
        }
    }
}

#[test]
fn upper_half_is_stored_early() {
    let mut bench = Bench::new(0, 0);
    let input = macroblock_420();
    bench.feed(&input[..256 - 32]);
    assert_eq!(bench.pair(7 * 32 + 28), [0; 4]);
    bench.feed(&input[256 - 32..256]);
    assert_eq!(bench.pair(7 * 32 + 28), [126, 31, 127, 95]);
    assert_eq!(bench.pair(8 * 32), [0; 4]);
    assert_eq!(bench.count(), 0);
    bench.feed(&input[256..]);
    assert_eq!(bench.pair(8 * 32), [128, 32, 129, 96]);
    assert_eq!(bench.count(), 1);
}

/// A 4:2:0 macroblock of one value.
fn flat(value: u8) -> Vec<u8> {
    vec![value; 384]
}

#[test]
fn manual_example_of_64_macroblocks() {
    let mut bench = Bench::new(0x0060_0000, 0x0707);
    let mut bytes = 0;
    for n in 1..=64 {
        assert!(!bench.done());
        bench.feed(&flat(n));
        bytes += 384;
        assert_eq!(bench.count(), u32::from(n));
    }
    assert_eq!(bytes, 0x6000);
    assert!(bench.done());
    // One texture of 128 by 128: macroblock n is 16 texels, 32 bytes, wide.
    for n in 0..64_u32 {
        let value = u8::try_from(n + 1).expect("at most 64");
        let corner = 0x0060_0000 + n / 8 * 16 * 256 + n % 8 * 32;
        assert_eq!(bench.pair(corner), [value; 4]);
        assert_eq!(bench.pair(corner + 15 * 256 + 28), [value; 4]);
    }
    // The next macroblock goes to the start address again.
    bench.feed(&flat(200));
    assert_eq!(bench.pair(0x0060_0000), [200; 4]);
    assert_eq!(bench.pair(0x0060_0020), [2; 4]);
    assert_eq!(bench.count(), 1);
}

#[test]
fn one_texture_per_macroblock() {
    let mut bench = Bench::new(0x1000, (1 << 16) | 1);
    bench.feed(&flat(1));
    assert!(!bench.done());
    bench.feed(&flat(2));
    assert!(bench.done());
    assert_eq!(bench.pair(0x1000 + 512 - 4), [1; 4]);
    assert_eq!(bench.pair(0x1000 + 512), [2; 4]);
    assert_eq!(bench.pair(0x1000 + 1024 - 4), [2; 4]);
    assert_eq!(bench.pair(0x1000 + 1024), [0; 4]);
}

#[test]
fn start_drops_an_incomplete_macroblock() {
    let mut bench = Bench::new(0, 0x0001);
    bench.feed(&flat(9));
    bench.feed(&flat(9)[..320]);
    assert_eq!(bench.count(), 1);
    bench.converter.start(&mut bench.regs);
    assert_eq!(bench.count(), 0);
    bench.feed(&macroblock_420());
    assert_eq!(bench.count(), 1);
    assert_eq!(bench.pair(0), [0, 0, 1, 64]);
}
