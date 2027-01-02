// SPDX-License-Identifier: MPL-2.0
//! Ports, registers and copies against the document the crate header
//! cites.

use top_psx_gpu::{Framing, Generation, Gpu, HEIGHT, PIXELS, State, Step, VideoMemory, WIDTH};
use top_state::{MemId, Pod, Put};

/// Status after a reset, from the document.
const STATUS_RESET: u32 = 0x1480_2000;

fn memory() -> VideoMemory {
    VideoMemory::new(MemId {
        path: [2, 0, 0, 0],
        key: 1,
    })
}

/// A run of pixels.
fn row(memory: &VideoMemory, pixels: core::ops::Range<usize>) -> Vec<u16> {
    pixels.map(|pixel| memory.get(pixel)).collect()
}

fn later() -> Gpu {
    Gpu::new(Generation::Later)
}

/// Writes every word, runs the queue dry and returns the drawn packets.
fn send(gpu: &mut Gpu, memory: &mut VideoMemory, words: &[u32]) -> Vec<Vec<u32>> {
    let mut drawn = Vec::new();
    for &word in words {
        assert!(gpu.write_port0(word));
        loop {
            match gpu.step(memory) {
                Step::Waiting => break,
                Step::Taken => {}
                Step::Draw(packet) => drawn.push(packet.words().to_vec()),
            }
            if let Some(wait) = gpu.wait() {
                gpu.advance(wait, memory);
            }
        }
    }
    drawn
}

const fn at(x: usize, y: usize) -> usize {
    y * WIDTH + x
}

#[test]
fn command_lengths() {
    for (command, words) in [
        // Triangles: flat, raw textured, shaded, shaded and textured.
        (0x20, 3),
        (0x25, 6),
        (0x30, 5),
        (0x34, 8),
        // The same with four vertices.
        (0x28, 4),
        (0x2c, 8),
        (0x38, 7),
        (0x3e, 11),
        // Lines.
        (0x40, 2),
        (0x50, 3),
        // Rectangles: free, dot, 8, 16; then textured.
        (0x60, 2),
        (0x68, 1),
        (0x70, 1),
        (0x78, 1),
        (0x64, 3),
        (0x6c, 2),
        (0x7d, 2),
        // Copies, then the commands with a byte code.
        (0x80, 3),
        (0x9f, 3),
        (0xa0, 2),
        (0xc0, 2),
        (0x01, 0),
        (0x02, 2),
        (0x1f, 0),
        (0xe1, 0),
        (0xe6, 0),
    ] {
        assert_eq!(Framing::parameters(command), words, "{command:02x}");
    }
}

#[test]
fn drawing_commands_come_out_whole() {
    let (mut gpu, mut vram) = (later(), memory());
    let triangle = [0x2000_00ff, 0x0010_0020, 0x0030_0040, 0x0050_0060];
    let dot = [0x6812_3456, 0x0001_0002];
    let both = [triangle.as_slice(), &dot].concat();
    let drawn = send(&mut gpu, &mut vram, &both);
    assert_eq!(drawn, [triangle.to_vec(), dot.to_vec()]);
    assert_eq!(gpu.read_status(), STATUS_RESET);
}

#[test]
fn polylines() {
    let (mut gpu, mut vram) = (later(), memory());
    // The second vertex looks like an end word but comes too early.
    let flat = [0x4800_00ff, 1, 0x5000_5000, 3, 0x5555_5555];
    let drawn = send(&mut gpu, &mut vram, &flat);
    assert_eq!(
        drawn,
        [[0x4800_00ff, 1, 0x5000_5000], [0x4800_00ff, 0x5000_5000, 3]]
    );
    // Shaded: only the colour word can end the list.
    let shaded = [
        0x5800_0011,
        1,
        0x22,
        2,
        0x33,
        0x5000_5000,
        0x44,
        4,
        0x5000_5000,
    ];
    let drawn = send(&mut gpu, &mut vram, &shaded);
    assert_eq!(
        drawn,
        [
            [0x5800_0011, 1, 0x22, 2],
            [0x5800_0022, 2, 0x33, 0x5000_5000],
            [0x5800_0033, 0x5000_5000, 0x44, 4],
        ]
    );
    assert_eq!(gpu.read_status(), STATUS_RESET);
}

#[test]
fn queue_limits() {
    let (mut gpu, mut vram) = (later(), memory());
    for word in [0x0200_0000, 0, 0x0002_0010] {
        assert!(gpu.write_port0(word));
    }
    gpu.advance(0, &mut vram);
    gpu.write_port1(0x0400_0001);
    for _ in 0..16 {
        assert_ne!(gpu.read_status() & (1 << 25), 0);
        assert!(gpu.write_port0(0xe100_0001));
    }
    assert_eq!(gpu.read_status() & (1 << 25), 0);
    assert!(!gpu.write_port0(0xe100_0002), "the queue is full");
    // These need no place and act at once.
    assert!(gpu.write_port0(0));
    assert!(gpu.write_port0(0xe500_0007));
    assert_eq!(gpu.environment().drawing_offset(), (7, 0));
    assert_eq!(gpu.queued(), 16);
    assert_eq!(gpu.step(&mut vram), Step::Waiting);
    gpu.advance(35, &mut vram);
    assert_eq!(gpu.queued(), 15);
    gpu.advance(16, &mut vram);
    assert_eq!(gpu.queued(), 0);
    assert_eq!(gpu.step(&mut vram), Step::Waiting);
    assert_eq!(gpu.environment().draw_mode, 1);

    // Command 03 takes a place on the later chip only.
    gpu.write_port0(0x0300_0000);
    assert_eq!(gpu.queued(), 1);
    gpu.write_port1(0x0100_0000);
    assert_eq!(gpu.queued(), 0);
    let mut early = Gpu::new(Generation::Early);
    early.write_port0(0x0300_0000);
    assert_eq!(early.queued(), 0);
}

#[test]
fn parameters_never_bypass_the_queue() {
    let (mut gpu, mut vram) = (later(), memory());
    // Vertices that look like a no-operation and an offset command.
    let line = [0x4000_0000, 0, 0xe500_0007];
    assert_eq!(send(&mut gpu, &mut vram, &line), [line]);
    assert_eq!(gpu.environment().offset, 0);
}

#[test]
fn status_bits() {
    let (mut gpu, mut vram) = (later(), memory());
    assert_eq!(gpu.read_status(), STATUS_RESET);
    assert_eq!(
        Gpu::new(Generation::Early).read_status(),
        STATUS_RESET & !0x2000
    );
    send(&mut gpu, &mut vram, &[0xe1ff_ffff, 0xe6ff_ffff]);
    assert_eq!(gpu.read_status(), STATUS_RESET | 0x9fff);
    gpu.write_port1(0);
    assert_eq!(gpu.read_status(), STATUS_RESET);

    // Each display mode bit alone.
    for (mode, status) in [
        (0x01, 1 << 17),
        (0x02, 1 << 18),
        (0x04, 1 << 19),
        (0x08, 1 << 20),
        (0x10, 1 << 21),
        (0x40, 1 << 16),
        (0x80, 1 << 14),
    ] {
        gpu.write_port1(0x0800_0000 | mode);
        assert_eq!(gpu.read_status(), STATUS_RESET | status, "{mode:02x}");
    }
    // On GPU-2, bit 13 shows the held/active field flag (1 = long, 0 = short)
    // and stays held when interlace is turned off until GP1(00h) resets it.
    gpu.write_port1(0x0800_0020);
    assert_eq!(gpu.read_status(), STATUS_RESET | (1 << 22));
    gpu.set_position(true, true);
    assert_eq!(
        gpu.read_status(),
        (STATUS_RESET & !0x2000) | (1 << 22) | (1 << 31)
    );
    // Odd GP1(05h) Y inverts bit 31 both inside and outside the display range.
    gpu.write_port1(0x0500_0400);
    assert_eq!(gpu.read_status() & (1 << 31), 0);
    gpu.set_position(true, false);
    assert_eq!(gpu.read_status() & (1 << 31), 1 << 31);
    gpu.write_port1(0x0500_0000);
    // Turning interlace off retains bit 13 until GP1(00h) resets it to 1.
    gpu.write_port1(0x0800_0000);
    assert_eq!(gpu.read_status() & 0x2000, 0);
    gpu.write_port1(0);
    assert_eq!(gpu.read_status(), STATUS_RESET);

    // On GPU-0, bit 13 is always 0 with or without interlace.
    let mut early = Gpu::new(Generation::Early);
    assert_eq!(early.read_status() & 0x2000, 0);
    early.write_port1(0x0800_0020);
    assert_eq!(early.read_status() & 0x2000, 0);
    early.set_position(true, true);
    assert_eq!(early.read_status() & 0x2000, 0);
    assert_eq!(early.read_status() & (1 << 31), 1 << 31);
    early.write_port1(0x0500_0400);
    assert_eq!(early.read_status() & (1 << 31), 0);
    early.write_port1(0x0800_0000);
    assert_eq!(early.read_status() & 0x2000, 0);

    gpu.write_port1(0x0300_0000);
    assert_eq!(gpu.read_status(), STATUS_RESET & !(1 << 23));
    gpu.write_port1(0x0300_0001);

    send(&mut gpu, &mut vram, &[0x1f00_0000]);
    assert!(gpu.interrupt());
    assert_eq!(gpu.read_status(), STATUS_RESET | (1 << 24));
    gpu.write_port1(0x0200_0000);
    assert!(!gpu.interrupt());
}

#[test]
fn ready_bits() {
    const COMMAND: u32 = 1 << 26;
    const BLOCK: u32 = 1 << 28;
    let (mut gpu, mut vram) = (later(), memory());
    let ready = |gpu: &Gpu| gpu.read_status() & (COMMAND | BLOCK);
    // A polygon clears both with its first word, a copy only bit 26.
    send(&mut gpu, &mut vram, &[0x2000_0000]);
    assert_eq!(ready(&gpu), 0);
    send(&mut gpu, &mut vram, &[0, 0, 0]);
    assert_eq!(ready(&gpu), COMMAND | BLOCK);
    send(&mut gpu, &mut vram, &[0xa000_0000, 0]);
    assert_eq!(ready(&gpu), BLOCK);
    send(&mut gpu, &mut vram, &[0x0001_0002]);
    assert_eq!(ready(&gpu), BLOCK);
    send(&mut gpu, &mut vram, &[0]);
    assert_eq!(ready(&gpu), COMMAND | BLOCK);
    assert!(gpu.write_port0(0x0100_0000));
    gpu.advance(0, &mut vram);
    assert_eq!(ready(&gpu), 0);
    gpu.advance(1, &mut vram);

    // DMA request selections 2 and 3.
    gpu.write_port1(0x0400_0002);
    assert!(gpu.dma_request());
    gpu.write_port1(0x0400_0003);
    assert!(!gpu.dma_request());
    send(&mut gpu, &mut vram, &[0xc000_0000, 0, 0x0001_0002]);
    assert!(gpu.dma_request());
    assert_eq!(gpu.read_status() & (1 << 27), 1 << 27);
    gpu.read_port0(&vram);
    assert!(!gpu.dma_request());
}

#[test]
fn environment_fields() {
    let (mut gpu, mut vram) = (later(), memory());
    let mut early = Gpu::new(Generation::Early);
    for chip in [&mut gpu, &mut early] {
        send(
            chip,
            &mut vram,
            &[
                0xe1ff_ffff,
                0xe2ff_ffff,
                0xe3ff_ffff,
                0xe4ff_ffff,
                0xe5ff_ffff,
                0xe6ff_ffff,
            ],
        );
    }
    assert_eq!(gpu.environment().draw_mode, 0x3fff);
    assert_eq!(early.environment().draw_mode, 0x07ff);
    assert_eq!(gpu.environment().first_corner(), (1023, 1023));
    assert_eq!(early.environment().first_corner(), (1023, 511));
    assert_eq!(gpu.environment().drawing_offset(), (-1, -1));
    assert_eq!(gpu.environment().mask, 3);

    // Read-back, with the selection of each generation.
    let read = |chip: &mut Gpu, index: u32| {
        chip.write_port1(0x1000_0000 | index);
        chip.read_port0(&memory())
    };
    assert_eq!(read(&mut gpu, 2), 0x000f_ffff);
    assert_eq!(read(&mut gpu, 3), 0x000f_ffff);
    assert_eq!(read(&mut early, 4), 0x0007_ffff);
    assert_eq!(read(&mut early, 7), 0x0007_ffff, "kept");
    assert_eq!(read(&mut early, 13), 0x003f_ffff);
    assert_eq!(read(&mut gpu, 5), 0x003f_ffff);
    assert_eq!(read(&mut gpu, 6), 0x003f_ffff, "kept");
    assert_eq!(read(&mut gpu, 7), 2);
    assert_eq!(read(&mut gpu, 8), 0);

    // Offsets are signed 11-bit fields.
    send(&mut gpu, &mut vram, &[0xe500_0000 | 0x3ff | (0x400 << 11)]);
    assert_eq!(gpu.environment().drawing_offset(), (1023, -1024));
}

#[test]
fn texture_window_and_page() {
    let (mut gpu, mut vram) = (later(), memory());
    // Mask x 1, mask y 2, offset x 1, offset y 3: x bit 3 is forced to
    // one, y bit 4 to one.
    let window = 1 | (2 << 5) | (1 << 10) | (3 << 15);
    send(&mut gpu, &mut vram, &[0xe200_0000 | window]);
    assert_eq!(gpu.environment().window(0xf0, 0x0f), (0xf8, 0x1f));

    // Dither and flips stay, the page bits change.
    send(&mut gpu, &mut vram, &[0xe100_3600]);
    let page = 0xffff_0000;
    send(&mut gpu, &mut vram, &[0x2400_0000, 0, 0, 0, page, 0, 0]);
    assert_eq!(gpu.environment().draw_mode, 0x3fff);
    send(
        &mut gpu,
        &mut vram,
        &[0x3400_0000, 0, page, 0, 0, 0x0012_0000, 0, 0, page],
    );
    assert_eq!(gpu.environment().draw_mode, 0x3612);
}

#[test]
fn early_fill_displaces_only_even_columns_at_the_last_x_in_a_group() {
    // Each bit represents a pixel, with x=0 at the low end. The first
    // and last groups in the GPU-0 example have opposite parity.
    for (generation, x, footprint) in [
        (Generation::Early, 14, 0x0000_ffff_ffff_u64),
        (Generation::Early, 15, 0x5555_ffff_aaaa),
        (Generation::Early, 31, 0x5555_ffff_aaaa_0000),
        (Generation::Later, 15, 0x0000_ffff_ffff),
        (Generation::Later, 31, 0xffff_ffff_0000),
    ] {
        let (mut gpu, mut vram) = (Gpu::new(generation), memory());
        send(
            &mut gpu,
            &mut vram,
            &[0xe600_0003, 0x0200_00f8, x, 0x0004_0020],
        );
        for y in 0..4 {
            for column in 0..64 {
                let expected = 31 * u16::from(footprint & (1 << column) != 0);
                assert_eq!(
                    vram.get(at(column, y)),
                    expected,
                    "{generation:?} {x} {column}"
                );
            }
        }
        assert_eq!(vram.iter().filter(|&p| p != 0).count(), 128);
    }
}

#[test]
fn an_unfinished_early_fill_keeps_its_revision_and_wraps_within_the_row() {
    let (mut early, mut vram) = (Gpu::new(Generation::Early), memory());
    send(&mut early, &mut vram, &[0x0200_00ff, 0x01ff_03ff]);
    let mut other = later();
    let before = *other.state();
    assert!(other.restore(early.state()).is_err());
    assert_eq!(other.state(), &before);

    let mut resumed = Gpu::new(Generation::Early);
    resumed.restore(early.state()).unwrap();
    // Width 1 rounds to 16. The displaced half wraps to x=0..14.
    send(&mut resumed, &mut vram, &[0x0001_0001]);
    for x in 0..16 {
        let (low, high) = if x % 2 == 0 { (31, 0) } else { (0, 31) };
        assert_eq!(vram.get(at(x, 511)), low);
        assert_eq!(vram.get(at(1008 + x, 511)), high);
    }
    assert_eq!(vram.iter().filter(|&p| p != 0).count(), 16);
}

#[test]
fn fill_alignment() {
    let (mut gpu, mut vram) = (later(), memory());
    // The mask settings are ignored.
    vram.set(at(16, 2), 0x8000);
    send(
        &mut gpu,
        &mut vram,
        &[0xe600_0003, 0x02f8_1008, 0x0002_001f, 0x0001_0011],
    );
    let colour = 1 | (2 << 5) | (31 << 10);
    assert!(
        row(&vram, at(16, 2)..at(48, 2))
            .iter()
            .all(|&p| p == colour)
    );
    assert_eq!((vram.get(at(15, 2)), vram.get(at(48, 2))), (0, 0));
    assert_eq!((vram.get(at(16, 1)), vram.get(at(16, 3))), (0, 0));
    // Zero sizes draw nothing; 0x400 and 512 are cut to zero.
    for size in [0, 0x0001_0000, 0x10, 0x0001_0400, 0x0200_0010] {
        send(&mut gpu, &mut vram, &[0x0200_00ff, 0, size]);
        assert_eq!(vram.get(0), 0);
    }
    // The right edge wraps to the same line; 0x3f1 rounds up to all.
    send(
        &mut gpu,
        &mut vram,
        &[0x0200_00ff, 0x01ff_03f0, 0x0002_0020],
    );
    let red = 0x1f;
    assert_eq!((vram.get(at(1023, 511)), vram.get(at(15, 511))), (red, red));
    assert_eq!((vram.get(at(1023, 0)), vram.get(at(15, 0))), (red, red));
    assert_eq!((vram.get(at(16, 0)), vram.get(at(1007, 0))), (0, 0));
    send(
        &mut gpu,
        &mut vram,
        &[0x0200_00ff, 0x0005_0000, 0x0001_03f1],
    );
    assert!(row(&vram, at(0, 5)..at(0, 6)).iter().all(|&p| p == red));
    // The same from the last group of 16: every column once, no other line.
    send(
        &mut gpu,
        &mut vram,
        &[0x0200_00f8, 0x0008_03f0, 0x0001_03f1],
    );
    assert!(row(&vram, at(0, 8)..at(0, 9)).iter().all(|&p| p == red));
    assert_eq!((vram.get(at(1023, 7)), vram.get(at(0, 9))), (0, 0));
}

#[test]
fn copies_from_and_to_the_cpu() {
    let (mut gpu, mut vram) = (later(), memory());
    // 3 x 1 at the lower right corner: wraps in x, the last half is dropped.
    send(
        &mut gpu,
        &mut vram,
        &[
            0xa000_0000,
            0x01ff_03fe,
            0x0001_0003,
            0x2222_1111,
            0x4444_3333,
        ],
    );
    let row = [
        vram.get(at(1022, 511)),
        vram.get(at(1023, 511)),
        vram.get(at(0, 511)),
        vram.get(at(1, 511)),
        vram.get(at(0, 0)),
    ];
    assert_eq!(row, [0x1111, 0x2222, 0x3333, 0, 0]);
    assert_eq!(gpu.read_status(), STATUS_RESET);

    send(
        &mut gpu,
        &mut vram,
        &[0xc000_0000, 0x01ff_03fe, 0x0001_0003],
    );
    // A command written meanwhile waits.
    assert!(gpu.write_port0(0xe100_0005));
    assert_eq!(gpu.step(&mut vram), Step::Waiting);
    assert_eq!(gpu.read_port0(&vram), 0x2222_1111);
    assert_eq!(gpu.read_port0(&vram), 0x0000_3333);
    assert_eq!(gpu.read_port0(&vram), 0x0000_3333, "latched");
    assert_eq!(gpu.step(&mut vram), Step::Taken);
    assert_eq!(gpu.environment().draw_mode, 5);
    gpu.advance(1, &mut vram);

    // Size zero is the whole memory.
    send(&mut gpu, &mut vram, &[0xa000_0000, 0, 0]);
    let words = u32::try_from(PIXELS / 2).expect("small");
    for word in 0..words {
        assert_eq!(gpu.read_status() & (1 << 26), 0);
        send(&mut gpu, &mut vram, &[word]);
    }
    assert_eq!(gpu.read_status(), STATUS_RESET | 5);
    assert_eq!(vram.get(at(1022, HEIGHT - 1)), 0xffff);
    assert_eq!(vram.get(at(1023, HEIGHT - 1)), 3);
}

#[test]
fn mask_rules() {
    let (mut gpu, mut vram) = (later(), memory());
    vram.set(0, 0x8001);
    vram.set(1, 0x0002);
    // Check: marked pixels stay.
    send(
        &mut gpu,
        &mut vram,
        &[0xe600_0002, 0xa000_0000, 0, 0x0001_0002, 0x0005_0006],
    );
    assert_eq!(row(&vram, 0..2), [0x8001, 0x0005]);
    // Set: every written pixel gets the bit, in both kinds of copy.
    send(
        &mut gpu,
        &mut vram,
        &[0xe600_0001, 0xa000_0000, 0, 0x0001_0002, 0x0005_0006],
    );
    assert_eq!(row(&vram, 0..2), [0x8006, 0x8005]);
    vram.set(at(0, 9), 0x0007);
    vram.set(at(1, 9), 0x0008);
    vram.set(at(5, 9), 0x8000);
    send(
        &mut gpu,
        &mut vram,
        &[
            0xe600_0003,
            0x8000_0000,
            0x0009_0000,
            0x0009_0004,
            0x0001_0002,
        ],
    );
    assert_eq!(row(&vram, at(4, 9)..at(6, 9)), [0x8007, 0x8000]);
}

#[test]
fn copies_inside_video_memory() {
    let (mut gpu, mut vram) = (later(), memory());
    for (pixel, value) in (0..4).zip(1..) {
        vram.set(pixel, value);
    }
    // Source and target wrap at the edges on their own.
    send(
        &mut gpu,
        &mut vram,
        &[0x8000_0000, 0, 0x01ff_03ff, 0x0002_0002],
    );
    assert_eq!((vram.get(at(1023, 511)), vram.get(at(0, 511))), (1, 2));
    assert_eq!((vram.get(at(1023, 0)), vram.get(0)), (0, 0));
    // One pixel to the right: the first pixel spreads (U-4523).
    for (pixel, value) in (0..4).zip(1..) {
        vram.set(pixel, value);
    }
    send(&mut gpu, &mut vram, &[0x8000_0000, 0, 1, 0x0001_0003]);
    assert_eq!(row(&vram, 0..4), [1, 1, 1, 1]);
}

#[test]
fn queue_reset_drops_open_commands() {
    let (mut gpu, mut vram) = (later(), memory());
    for open in [
        [0x3c00_0000, 1, 2],
        [0x4800_0000, 1, 2],
        [0xa000_0000, 0, 0],
        [0xc000_0000, 0, 0],
    ] {
        send(&mut gpu, &mut vram, &open);
        assert_ne!(gpu.read_status(), STATUS_RESET);
        gpu.write_port1(0x0100_0000);
        assert_eq!(gpu.read_status(), STATUS_RESET);
    }
}

#[test]
fn display_registers() {
    let mut gpu = later();
    let reset = *gpu.display();
    assert_eq!(reset.horizontal, 0x200 | (0xc00 << 12));
    assert_eq!(reset.vertical, 0x010 | (0x100 << 10));
    for word in [0x05ff_ffff, 0x06ff_ffff, 0x07ff_ffff, 0x09ff_ffff] {
        gpu.write_port1(word);
    }
    let display = *gpu.display();
    assert_eq!(display.start, 0x0007_ffff);
    assert_eq!(display.horizontal, 0x00ff_ffff);
    assert_eq!(display.vertical, 0x000f_ffff);
    assert!(display.large_memory);
    // Bits 31..30 are ignored; a reset keeps the memory setting.
    gpu.write_port1(0x4000_0000);
    assert!(gpu.display().large_memory);
    assert_eq!(gpu.display().start, 0);
}

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

#[test]
fn an_early_state_rejects_later_register_bits_even_with_a_matching_tag() {
    let mut early = Gpu::new(Generation::Early);
    let before = *early.state();
    for word in [
        0xe100_0800,
        0xe100_3000,
        0xe308_0000,
        0xe408_0000,
        0x0900_0001,
    ] {
        let mut gpu = later();
        if word == 0x0900_0001 {
            gpu.write_port1(word);
        } else {
            send(&mut gpu, &mut memory(), &[word]);
        }
        let mut bytes = Bytes(Vec::new());
        gpu.state().put(&mut bytes);
        // Field 18 is the final byte in the positional encoding.
        let tag = bytes.0.last_mut().unwrap();
        assert_eq!(*tag, 2);
        *tag = 0;
        let mut forged = State::default();
        forged.get(&mut bytes.0.as_slice()).unwrap();
        assert!(early.restore(&forged).is_err(), "{word:x}");
        assert_eq!(early.state(), &before);
    }
}

#[test]
fn state_round_trip() {
    let (mut gpu, mut vram) = (later(), memory());
    send(
        &mut gpu,
        &mut vram,
        &[0xe100_0123, 0xa000_0000, 0, 0x0002_0003, 7],
    );
    assert!(gpu.write_port0(8));
    let mut bytes = Bytes(Vec::new());
    gpu.state().put(&mut bytes);
    let mut state = State::default();
    let mut reader = bytes.0.as_slice();
    state.get(&mut reader).expect("same layout");
    assert!(reader.is_empty());
    let mut copy = later();
    copy.restore(&state).expect("valid state");
    assert_eq!(copy, gpu);
}
