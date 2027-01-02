// SPDX-License-Identifier: MPL-2.0
//! Read-out for the display (crate notes 23 to 25).

use top_psx_gpu::{Generation, Gpu, HEIGHT, VideoMemory, WIDTH};
use top_state::MemId;

fn memory() -> VideoMemory {
    VideoMemory::new(MemId {
        path: [2, 0, 0, 0],
        key: 1,
    })
}

fn gpu(commands: &[u32]) -> Gpu {
    let mut gpu = Gpu::new(Generation::Later);
    for &command in commands {
        gpu.write_port1(command);
    }
    gpu
}

#[test]
fn a_15_bit_part_moves_up_by_three() {
    let mut memory = memory();
    // Start column 1021, line 3. The lowest bit is ignored.
    let start = 3 << 10 | 0x3fd;
    for (column, value) in [
        (1020, 0x001f),
        (1021, 0x83e0),
        (1022, 0x7c00),
        (1023, 0x0421),
    ] {
        memory.set(3 * WIDTH + column, value);
    }
    // The line wraps to its own beginning.
    memory.set(3 * WIDTH, 0x7fff);
    let gpu = gpu(&[0x0500_0000 | start]);
    let display = gpu.display();
    assert_eq!(display.memory_line(&memory, 0, true), 3);
    let mut shown = [[0; 3]; 5];
    display.colours(&memory, 3, &mut shown, |colour| colour);
    assert_eq!(
        shown,
        [
            [248, 0, 0],
            [0, 248, 0],
            [0, 0, 248],
            [8, 8, 8],
            [248, 248, 248]
        ]
    );
}

#[test]
fn a_24_bit_dot_is_three_bytes() {
    let mut memory = memory();
    for (column, value) in [0x0201, 0x0403, 0x0605, 0x0807].into_iter().enumerate() {
        memory.set((column + 1022) % WIDTH, value);
    }
    let gpu = gpu(&[0x0500_03fe, 0x0800_0011]);
    let mut shown = [[0; 3]; 2];
    let display = gpu.display();
    display.colours(&memory, 0, &mut shown, |colour| colour);
    assert_eq!(shown, [[1, 2, 3], [4, 5, 6]]);
}

#[test]
fn rows_pick_lines_of_memory() {
    let memory = memory();
    let start = 0x0500_0000 | 0x1ff << 10;
    let plain = gpu(&[start, 0x0800_0001]);
    assert_eq!(plain.display().memory_line(&memory, 0, true), HEIGHT - 1);
    assert_eq!(plain.display().memory_line(&memory, 1, true), 0);
    // 480 lines count with interlace only.
    for mode in [0x0800_0005, 0x0800_0021] {
        assert!(!gpu(&[mode]).display().shows_half_the_lines());
    }
    let both = gpu(&[0x0500_0000, 0x0800_0025]);
    assert_eq!(both.display().memory_line(&memory, 7, false), 14);
    assert_eq!(both.display().memory_line(&memory, 7, true), 15);
}

/// The document rounds the width to a multiple of four.
#[test]
fn the_range_gives_the_dots() {
    for (last, clocks, dots) in [
        (0x260 + 2_560, 8, 320),
        (0x260 + 2_560, 10, 256),
        (0x260 + 2_560, 7, 364),
        (0x260 + 8 * 317, 8, 316),
        (0x260 + 8 * 318, 8, 320),
        (0x100, 8, 0),
    ] {
        let gpu = gpu(&[0x0600_0260 | last << 12]);
        assert_eq!(gpu.display().range(clocks), (0x260, dots));
    }
}
