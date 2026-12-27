// SPDX-License-Identifier: MPL-2.0
//! V17. Small pictures from programs running in the firmware socket.
//!
//! The Exact GPU draws the expected image from the GP0 stream in isolation.
//! The rows in each test pin that image independently of the current renderer.
//! The same words then go through CPU stores, the timed GPU and the display.
//! The CPU also reads back every pair of pixels, including the invisible mask.
//!
//! Evidence follows top-psx-gpu/src/lib.rs, notes 5, 12–21 and 25. In
//! particular, edge rounding, line ties, blend rounding and widening are
//! single-source (Mednafen), with U-4526 open for the output levels.
//!
//! Visual cross-checks, single-source each. The adjacent faces in [1] have
//! no bright or dark seam. Its four rows of swatches show averaging, addition
//! limited at white, subtraction limited at black and a smaller addition.
//! The triangles in [2] have stepped sides and straight clipped boundaries.
//! These are examples of the rules, with different geometry and colours.
//! Neither source identifies a console for a photograph of these patterns.
//!
//! [1] JaCzekanski/ps1-tests@f727802fead11f1daa7549285548392ef87749cb,
//!     gpu/quad/vram.png and gpu/transparency/vram.png.
//! [2] PeterLemon/PSX@6d20c132aba02cf387ed2224993ce9ee9a48e620,
//!     GPU/16BPP/RenderPolygonClip/RenderPolygonClip16BPP.png.

use alloc::vec;
use core::{array, num::NonZeroU64};

use top_bus::av::PixelCode;
use top_disc::DiscSet;
use top_psx::{Board, ConsoleProfile, ConsoleRegion};
use top_psx_gpu::{Generation, Gpu, VideoMemory, WIDTH};
use top_state::MemId;

use super::{GP0, GP1, Program, Psx, SOURCE, TOP, next_field, spans};

type Image = [[u16; 16]; 8];

const fn xy(x: u32, y: u32) -> u32 {
    x | y << 16
}

/// Let each word settle, even on the early GPU that loses writes to a full FIFO.
fn exact(generation: Generation, words: &[u32]) -> Image {
    let mut gpu = Gpu::new(generation);
    let mut memory = VideoMemory::new(MemId {
        path: [2, 0, 0, 0],
        key: 1,
    });
    for &word in words {
        assert!(gpu.write_port0(word));
        gpu.advance(u32::MAX, &mut memory);
    }
    assert_ne!(gpu.read_status() & (1 << 26), 0, "unfinished command");
    array::from_fn(|y| array::from_fn(|x| memory.get(y * WIDTH + x)))
}

fn program(words: &[u32]) -> Program {
    let mut code = Program::start();
    for &word in words {
        code.store(GP0, word);
    }
    // Ask for the picture. Wait for GPUSTAT bit 27, then put the 64
    // GPUREAD words in the first 256 bytes of RAM in display order.
    for word in [0xc000_0000, 0, xy(16, 8)] {
        code.store(GP0, word);
    }
    code.0.extend([
        0x3c08_1f80, // lui t0,0x1f80
        0x3c09_0800, // lui t1,0x0800
        0x8d0a_1814, // wait: lw t2,0x1814(t0)
        0,           // load delay
        0x0149_5024, // and t2,t2,t1
        0x1140_fffc, // beq t2,zero,wait
        0,
        0x2409_0000, // addiu t1,zero,0
        0x240b_0100, // addiu t3,zero,256
        0x8d0a_1810, // pair: lw t2,0x1810(t0)
        0x2529_0004, // addiu t1,t1,4
        0x152b_fffd, // bne t1,t3,pair
        0xad2a_fffc, // sw t2,-4(t1) in the branch delay slot
    ]);
    // Show just those 16 dots (eight clocks each) on lines 16 through 23.
    code.store(GP1, 0x062e_0260);
    code.store(GP1, 0x0700_6010);
    code.store(GP1, 0x0800_0001);
    code.store(GP1, 0x0300_0000);
    code
}

fn displayed(pixel: u16) -> PixelCode {
    let rgb = [pixel, pixel >> 5, pixel >> 10].map(|part| (part & 31) as u8 * 8);
    PixelCode::rgb888(SOURCE, Some(rgb))
}

fn check(words: &[u32], golden: &Image) {
    for (board, generation) in [
        (Board::Pu7, Generation::Early),
        (Board::Pu18, Generation::Later),
    ] {
        let expected = exact(generation, words);
        for (y, row) in expected.iter().enumerate() {
            assert_eq!(row, &golden[y], "{board:?} Exact row {y}");
        }
        let profile = ConsoleProfile::new(board, ConsoleRegion::Japan);
        let mut system = Psx::power_on(
            profile,
            program(words).image(),
            DiscSet::default(),
            NonZeroU64::MIN,
        )
        .unwrap();
        // The program sets the display ranges during the first field.
        next_field(&mut system, |_| {});
        let machine = system.machine().board();
        assert_eq!(machine.gpu().generation(), generation);
        assert_eq!(machine.gpu().read_status() & (1 << 27), 0, "unread pixels");
        for (y, row) in expected.iter().enumerate() {
            for (x, &pixel) in row.iter().enumerate() {
                let vram = machine.video_memory().get(y * WIDTH + x);
                assert_eq!(vram, pixel, "{board:?} VRAM ({x}, {y})");
                let offset = 2 * (y * row.len() + x);
                let read = &machine.ram()[offset..offset + 2];
                assert_eq!(read, pixel.to_le_bytes(), "{board:?} GPUREAD ({x}, {y})");
            }
        }
        next_field(&mut system, |field| {
            assert!(field.info.complete && field.info.aligned);
            assert_eq!(spans(field, TOP - 1).len(), 1);
            for (y, row) in expected.iter().enumerate() {
                let line = spans(field, TOP + y as u16);
                assert_eq!(line.len(), 3);
                assert_eq!(line[1].2, row.map(displayed), "{board:?} display row {y}");
            }
            assert_eq!(spans(field, TOP + 8).len(), 1);
        });
    }
}

#[test]
fn shared_edges_have_one_owner_on_both_slopes_and_inside_a_quad() {
    const R: u16 = 0x000f;
    const G: u16 = 0x01e0;
    const B: u16 = 0x3c00;

    // Additive paint makes a gap black and double coverage yellow. On
    // the right the boundary moves by 1.5 columns per row. The blue quad
    // below it would have a brighter diagonal if its triangles overlapped.
    let mut words = vec![0xe400_1c0f, 0xe100_0020];
    words.extend([0x2200_0078, xy(1, 1), xy(7, 1), xy(1, 7)]);
    words.extend([0x2200_7800, xy(7, 7), xy(7, 1), xy(1, 7)]);
    words.extend([0x2200_0078, xy(9, 1), xy(15, 1), xy(15, 5)]);
    words.extend([0x2200_7800, xy(9, 1), xy(9, 5), xy(15, 5)]);
    words.extend([0x2a78_0000, xy(9, 5), xy(15, 5), xy(9, 7), xy(15, 7)]);
    // The collinear triangle must leave the bottom border alone.
    words.extend([0x20ff_ffff, xy(0, 7), xy(8, 7), xy(15, 7)]);

    let image = [
        [0; 16],
        [0, R, R, R, R, R, R, 0, 0, R, R, R, R, R, R, 0],
        [0, R, R, R, R, R, G, 0, 0, G, G, R, R, R, R, 0],
        [0, R, R, R, R, G, G, 0, 0, G, G, G, R, R, R, 0],
        [0, R, R, R, G, G, G, 0, 0, G, G, G, G, G, R, 0],
        [0, R, R, G, G, G, G, 0, 0, B, B, B, B, B, B, 0],
        [0, R, G, G, G, G, G, 0, 0, B, B, B, B, B, B, 0],
        [0; 16],
    ];
    check(&words, &image);
}

#[test]
fn fill_ignores_the_clip_and_offset_but_primitives_include_the_last_corner() {
    const F: u16 = 0x0421;
    const R: u16 = 0x001f;
    const B: u16 = 0x7c00;
    const Y: u16 = 0x03ff;
    const C: u16 = 0x7fe0;

    // Clip to (2,1)..(13,6), move vertices by (-2,+1), set and check masks.
    let mut words = vec![0xe300_0402, 0xe400_180d, 0xe500_0ffe, 0xe600_0003];
    // The one-column fill rounds out to 16, leaves its mask clear and
    // provides the frame around the clipped picture.
    words.extend([0x0208_0808, xy(3, 0), xy(1, 8)]);
    words.extend([0xe600_0002, 0xe100_0020]);
    words.extend([
        0x2800_00f8,
        xy(0, 0xffff),
        xy(10, 0xffff),
        xy(0, 7),
        xy(10, 7),
    ]);
    words.extend([0x60f8_0000, xy(10, 0), xy(10, 8)]);
    // The green line includes both endpoints. Halfway ties step down.
    words.extend([0x4200_f800, xy(4, 0), xy(14, 5)]);

    let image = [
        [F; 16],
        [F, F, Y, R, R, R, R, R, B, B, B, B, B, B, F, F],
        [F, F, R, Y, Y, R, R, R, B, B, B, B, B, B, F, F],
        [F, F, R, R, R, Y, Y, R, B, B, B, B, B, B, F, F],
        [F, F, R, R, R, R, R, Y, C, B, B, B, B, B, F, F],
        [F, F, R, R, R, R, R, R, B, C, C, B, B, B, F, F],
        [F, F, R, R, R, R, R, R, B, B, B, C, C, B, F, F],
        [F; 16],
    ];
    check(&words, &image);
}

#[test]
fn four_blend_modes_respect_texel_transparency_and_destination_masks() {
    // Background bands are black, RGB(5,18,29), white and protected
    // RGB(5,18,29). The foreground is RGB(11,23,9), all in five bits.
    const MID: u16 = 0x7645;
    const WHITE: u16 = 0x7fff;
    const LOCK: u16 = 0xf645;
    const INK: u16 = 0x26eb;
    let mut words = vec![0xe400_1c0f];
    words.extend([0x60e8_9028, xy(4, 0), xy(4, 8)]);
    words.extend([0x60ff_ffff, xy(8, 0), xy(4, 8)]);
    words.extend([0xe600_0001, 0x60e8_9028, xy(12, 0), xy(4, 8)]);
    // Upload four repeats of transparent, solid, blended and flagged
    // black on the direct-colour page at x=512.
    words.extend([0xe600_0002, 0xa000_0000, xy(512, 0), xy(16, 1)]);
    for _ in 0..4 {
        words.extend([0x26eb_0000, 0x8000_a6eb]);
    }
    for mode in 0..4 {
        words.push(0xe100_0108 | (mode << 5));
        words.extend([0x6248_b858, xy(0, mode), xy(16, 1)]);
        words.extend([0x6700_0000, xy(0, mode + 4), 0, xy(16, 1)]);
    }

    // Top half, flat paint. Both odd red inputs matter for the average:
    // (5 + 11) / 2 gives 8. The quarter mode drops the remainder first.
    let flat = |a, b, c| [a, a, a, a, b, b, b, b, c, c, c, c, LOCK, LOCK, LOCK, LOCK];
    // Bottom half, raw texels. Keep bit 15 in the readback. Flagged
    // black participates even though its three colour parts are zero.
    let texture = |a, b, grey, c, light| {
        [
            0, INK, a, 0x8000, MID, INK, b, grey, WHITE, INK, c, light, LOCK, LOCK, LOCK, LOCK,
        ]
    };
    let image = [
        flat(0x1165, 0x4e88, 0x5375),
        flat(INK, 0x7ff0, WHITE),
        flat(0, 0x5000, 0x5914),
        flat(0x08a2, 0x7ee7, WHITE),
        texture(0x9165, 0xce88, 0xb922, 0xd375, 0xbdef),
        texture(0xa6eb, 0xfff0, LOCK, 0xffff, 0xffff),
        texture(0x8000, 0xd000, LOCK, 0xd914, 0xffff),
        texture(0x88a2, 0xfee7, LOCK, 0xffff, 0xffff),
    ];
    check(&words, &image);
}
