// SPDX-License-Identifier: MPL-2.0
//! GP0 execution time. Costs are single-source (Mednafen), crate notes
//! 26–28. GPUSTAT follows psx-spx, note 9.

use top_psx_gpu::{Generation, Gpu, VideoMemory, WIDTH};
use top_state::MemId;

const READY: u32 = (1 << 26) | (1 << 28);
const REQUEST: u32 = 1 << 25;

struct Chip {
    gpu: Gpu,
    vram: VideoMemory,
}

impl Chip {
    fn new() -> Self {
        let mut chip = Self {
            gpu: Gpu::new(Generation::Later),
            vram: VideoMemory::new(MemId {
                path: [2, 0, 0, 0],
                key: 1,
            }),
        };
        chip.gpu.write_port1(0x0400_0002);
        chip.issue(&[0xe407_ffff]);
        chip
    }

    fn issue(&mut self, words: &[u32]) {
        for &word in words {
            assert!(self.gpu.write_port0(word));
            self.pass(0);
        }
    }

    fn pass(&mut self, clocks: u32) {
        self.gpu.advance(clocks, &mut self.vram);
    }

    fn timed(&mut self, words: &[u32], clocks: u32) {
        let bits = READY | REQUEST;
        assert_eq!(self.gpu.read_status() & bits, bits);
        self.issue(words);
        assert_eq!(self.gpu.wait(), Some(clocks), "{words:x?}");
        self.pass(clocks - 1);
        assert_eq!(self.gpu.read_status() & bits, 0);
        self.pass(1);
        assert_eq!(self.gpu.read_status() & bits, bits);
    }
}

#[test]
fn polygon_time_counts_raster_spans_and_setup() {
    let mut chip = Chip::new();
    // Widths 4, 3, 2, 1. The blended triangle reads 2 + 2 + 1 + 1 pairs.
    let triangle = [0x2000_00ff, 0, 4, 4 << 16];
    chip.timed(&triangle, 42 + 5);
    chip.timed(&[0x2200_00ff, 0, 4, 4 << 16], 42 + 8);
    chip.timed(&[0x3000_00ff, 0, 0, 4, 0, 4 << 16], 42 + 144 + 10);
    // Reject a triangle beyond the size limit, retaining setup.
    chip.timed(&[0x2000_00ff, 0, 1024, 4 << 16], 42);
    // Cut at x=2. The triangle has three covered pixels left.
    chip.issue(&[0xe300_0002]);
    chip.timed(&triangle, 42 + 2);
    chip.issue(&[0xe300_0000]);
    chip.timed(&[0x2800_0000, 0, 4, 4 << 16, 4 << 16 | 4], 65 + 8);
}

#[test]
fn line_continuations_and_paired_rectangle_reads() {
    let mut chip = Chip::new();
    chip.timed(&[0x4000_0000, 0, 15 << 16 | 9], 9 + 15);
    chip.issue(&[0x4800_0000, 0, 5, 12, 0x5000_5000]);
    chip.pass(14);
    assert_eq!(chip.gpu.wait(), Some(8 + 7));
    chip.pass(15);
    assert!(chip.gpu.dma_request());
    chip.timed(&[0xe600_0002], 1);
    chip.timed(&[0x6000_00ff, 0, 2 << 16 | 2], 9 + 3);
    chip.timed(&[0x6000_00ff, 1, 2 << 16 | 2], 9 + 4);
}

#[test]
fn fills_and_copies_use_their_own_size_rules() {
    let mut chip = Chip::new();
    // A 17-pixel fill rounds up to 32 pixels on each of two rows.
    chip.timed(&[0x0200_0000, 0, 0x0002_0011], 24 + 13);
    chip.timed(&[0x8000_0000, 0, 0, 1 << 16], 1 + 1024);
    chip.gpu.write_port1(0x0800_0024);
    chip.gpu.write_port1(0x0500_0400);
    chip.timed(&[0x0200_00ff, 0, 4 << 16 | 16], 24 + 11);
    assert_eq!((chip.vram.get(0), chip.vram.get(WIDTH)), (31, 0));
    chip.timed(&[0xe100_0400], 1);
    chip.timed(&[0x0200_ff00, 0, 4 << 16 | 16], 24 + 22);
    assert_eq!(chip.vram.get(WIDTH), 0x03e0);
}

#[test]
fn queued_dots_share_a_clock_and_reset_cancels_the_queue() {
    let mut chip = Chip::new();
    chip.issue(&[0x6800_00ff, 0, 0x6800_ff00, 1, 0x1f00_0000]);
    assert_eq!(chip.vram.get(1), 0);
    assert_eq!(chip.gpu.queued(), 3);
    let mut stepped = Chip::new();
    stepped.issue(&[0x6800_00ff, 0, 0x6800_ff00, 1, 0x1f00_0000]);
    chip.pass(10);
    assert_eq!(chip.vram.get(1), 0x03e0);
    assert_eq!(chip.gpu.wait(), Some(9));
    chip.pass(8);
    assert!(!chip.gpu.interrupt());
    chip.pass(1);
    assert!(chip.gpu.interrupt());
    for _ in 0..19 {
        stepped.pass(1);
    }
    assert_eq!(stepped.gpu, chip.gpu);
    for reset in [0x0100_0000, 0] {
        chip.gpu.write_port1(0x0200_0000);
        chip.pass(1);
        chip.issue(&[0x0200_0000, 0, 0x0002_0010, 0x1f00_0000]);
        chip.gpu.write_port1(reset);
        chip.pass(50);
        assert_eq!(chip.gpu.wait(), None);
        assert!(!chip.gpu.interrupt());
    }
}

#[test]
fn texture_and_palette_misses_cost_the_words_fetched() {
    let mut chip = Chip::new();
    chip.vram.set(0, 1);
    chip.vram.set(33, 31);
    let dot = [0x6d00_0000, 100, 2 << 16];
    // One pixel plus a 16-colour palette and a four-word texture line.
    chip.timed(&dot, 10 + 8 + 2);
    assert_eq!(chip.vram.get(100), 31);
    chip.vram.set(33, 0x03e0);
    chip.timed(&dot, 10);
    assert_eq!(chip.vram.get(100), 31);
    chip.timed(&[0x0100_0000], 1);
    chip.timed(&dot, 20);
    assert_eq!(chip.vram.get(100), 0x03e0);
    chip.timed(&[0xe100_0080], 1);
    chip.timed(&dot, 10 + 128 + 2);
    // In indexed mode u=32 at eight bits aliases the line containing u=0.
    chip.timed(&[dot[0], 101, dot[2] | 32], 12);
    chip.timed(&dot, 12);
    chip.timed(&[0xe100_0100], 1);
    chip.timed(&dot, 10);
    chip.timed(&[0x8000_0000, 0, 7, 0x0001_0001], 2);
    chip.timed(&dot, 12);
}
