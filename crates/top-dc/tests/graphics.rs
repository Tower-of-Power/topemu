// SPDX-License-Identifier: MPL-2.0
//! The whole graphics path: parameters into the tile accelerator, a render, and
//! the read-out of the picture. The parameter and register values are built by
//! hand from §3.7 and §8.4.2 of the system architecture document.

use std::collections::HashSet;

use top_dc::graphics::{read_line, registers, snapshot};
use top_holly::core_regs::{self as reg, CoreRegs, REGISTERS};
use top_holly::sb::{Interrupts, SB_ISTERR};
use top_holly::ta_bin::TileAccelerator;
use top_holly::vo::Picture;
use top_holly::vram::{self, Path};
use top_pvr2::frame::{render, write_tile};
use top_pvr2::readout::Output;

const PARAMETERS: u32 = 0x10_0000;
const LISTS: u32 = 0x20_0000;
const REGIONS: u32 = 0x30_0000;
const FRAME: u32 = 0x40_0000;
const WIDTH: usize = 64;

/// Colours are replaced, not blended, and there is no fog.
const TSP: u32 = 1 << 29 | 2 << 22;
/// Depth compare: always.
const ISP: u32 = 7 << 29;
const NO_LIST: u32 = 1 << 31;

fn put(memory: &mut [u8], address: u32, words: &[u32]) {
    for (address, word) in (address..).step_by(4).zip(words) {
        vram::write(memory, Path::Narrow, address, &word.to_le_bytes());
    }
}

/// Two tiles side by side, 565 pixels, read back as a picture of 32 lines.
fn setup() -> CoreRegs {
    let mut regs = CoreRegs::power_on();
    for (register, value) in [
        (reg::TA_GLOB_TILE_CLIP, 1),
        (reg::TA_ALLOC_CTRL, 1),
        (reg::TA_ISP_BASE, PARAMETERS),
        (reg::TA_ISP_LIMIT, PARAMETERS + 0x1_0000),
        (reg::TA_OL_BASE, LISTS),
        (reg::TA_OL_LIMIT, LISTS + 0x1_0000),
        (reg::TA_NEXT_OPB_INIT, LISTS + 0x1000),
        (reg::PARAM_BASE, PARAMETERS),
        (reg::REGION_BASE, REGIONS),
        // Entries of five words.
        (reg::FPU_PARAM_CFG, 0),
        // The background, one word a vertex, is at the end of the parameters.
        (reg::ISP_BACKGND_T, 1 << 24 | 0x1000 << 1),
        (reg::ISP_BACKGND_D, 0),
        (reg::FB_W_CTRL, 1),
        (reg::FB_W_LINESTRIDE, 16),
        (reg::FB_W_SOF1, FRAME),
        (reg::FB_X_CLIP, 63 << 16),
        (reg::FB_Y_CLIP, 31 << 16),
        (reg::FB_R_CTRL, 1 << 2 | 1),
        (reg::FB_R_SOF1, FRAME),
        // 32 words a line, 32 lines, no gap.
        (reg::FB_R_SIZE, 1 << 20 | 31 << 10 | 31),
        (reg::VO_STARTY, 20),
    ] {
        regs.write(register, value);
    }
    regs
}

#[test]
fn a_polygon_goes_all_the_way_to_the_screen() {
    let mut regs = setup();
    let mut memory = vec![0; vram::SIZE as usize];
    let mut irq = Interrupts::default();

    // An orange triangle over the right tile.
    let mut ta = TileAccelerator::new();
    ta.list_init(&mut regs);
    let corner = |control: u32, x: f32, y: f32| {
        let [x, y, z] = [x, y, 0.5].map(f32::to_bits);
        [control, x, y, z, 0, 0, 0x00FF_8000, 0]
    };
    for unit in [
        [0x8080_0000, ISP, TSP, 0, 0, 0, 0, 0],
        corner(0xE000_0000, 32.0, 0.0),
        corner(0xE000_0000, 128.0, 0.0),
        corner(0xF000_0000, 32.0, 96.0),
        [0; 8],
    ] {
        ta.feed(&unit, &mut regs, &mut memory[..], &mut irq);
    }
    assert_eq!(irq.read(SB_ISTERR), Some(0));

    // What the program writes itself: a blue background and the region array.
    let mut background = vec![0, TSP, 0];
    for (x, y) in [(0.0, 0.0), (64.0, 0.0), (0.0, 64.0)] {
        background.extend([x, y, 0.5].map(f32::to_bits));
        background.push(0x0000_00FF);
    }
    put(&mut memory, PARAMETERS + 0x1000, &background);
    let tile = |control: u32, list: u32| [control, list, NO_LIST, NO_LIST, NO_LIST];
    put(&mut memory, REGIONS, &tile(0, LISTS));
    put(
        &mut memory,
        REGIONS + 20,
        &tile(1 << 31 | 1 << 2, LISTS + 32),
    );

    let mut after = memory.clone();
    render(&snapshot(&regs, &memory), &mut after);

    let picture = Picture::new(&regs, false);
    assert_eq!((picture.width, picture.height), (64, 32));
    let mut pixels = [Output::default(); WIDTH];
    for line in [20, 51] {
        assert!(read_line(&regs, &after, &picture, line, &mut pixels));
        let colours = [0, 31, 32, 63].map(|x| pixels[x].colour);
        let (blue, orange) = ([0, 0, 0xF8], [0xF8, 0x80, 0]);
        assert_eq!(colours, [blue, blue, orange, orange], "line {line}");
    }
    for line in [19, 52] {
        assert!(!read_line(&regs, &after, &picture, line, &mut pixels));
    }
}

/// Type A reads alternate lines from one render. Type B reads consecutive
/// lines from each field's own render (§3.4.12, figs. 3-34 and 3-35).
#[test]
fn both_interlace_modes_filter_once_on_the_way_to_memory() {
    let mut regs = setup();
    let mut memory = vec![0; vram::SIZE as usize];
    put(
        &mut memory,
        REGIONS,
        &[1 << 31, NO_LIST, NO_LIST, NO_LIST, NO_LIST],
    );
    let tile = snapshot(&regs, &memory).regions().next().unwrap().control;
    let mut buffers = vec![[[0_u8; 4]; 2]; 1024];
    // A red pulse on line two. The three filtered lines are 60,120,60.
    buffers[2 * 32][0][1] = 240;
    regs.write(reg::Y_COEFF, 0x8040);
    regs.write(reg::VO_STARTY, 0x0015_0014); // Fields start on lines 20 and 21.
    regs.write(reg::FB_W_CTRL, 5);
    regs.write(reg::FB_W_LINESTRIDE, 16);
    regs.write(reg::FB_R_CTRL, 3 << 2 | 1);
    regs.write(reg::FB_R_SOF2, FRAME + 128);
    regs.write(reg::FB_R_SIZE, 33 << 20 | 14 << 10 | 31);
    regs.write(reg::SCALER_CTL, 0x401);
    write_tile(&registers(&regs), tile, &buffers, &mut memory);

    let red = |regs: &CoreRegs, memory: &[u8], second: bool| {
        let picture = Picture::new(regs, second);
        let mut pixel = [Output::default()];
        [0, 1, 2].map(|row| {
            let line = 20 + u32::from(second) + row;
            assert!(read_line(regs, memory, &picture, line, &mut pixel));
            pixel[0].colour[0]
        })
    };
    // Type A advances a little beyond each line before truncation.
    assert_eq!(red(&regs, &memory, false), [0, 119, 0]);
    assert_eq!(red(&regs, &memory, true), [60, 59, 0]);

    regs.write(reg::FB_R_SIZE, 1 << 20 | 15 << 10 | 31);
    regs.write(reg::FB_R_SOF2, FRAME + 0x1000);
    regs.write(reg::FB_W_SOF2, FRAME + 0x1000);
    for field in [0, 1] {
        regs.write(reg::SCALER_CTL, field << 18 | 1 << 17 | 0x800);
        write_tile(&registers(&regs), tile, &buffers, &mut memory);
    }
    assert_eq!(red(&regs, &memory, false), [0, 120, 0]);
    assert_eq!(red(&regs, &memory, true), [60, 60, 0]);
}

/// Every field of the snapshot comes from a register of its own.
#[test]
fn no_register_is_used_twice() {
    let mut regs = CoreRegs::power_on();
    for register in &REGISTERS {
        regs.write(register.offset, 0x1000 | register.offset);
    }
    let found = registers(&regs);
    let text = format!("{found:?}");
    let values: Vec<u32> = text
        .split(|character: char| !character.is_ascii_digit())
        .filter_map(|word| word.parse().ok())
        .filter(|&value| value >= 0x1000)
        .collect();
    assert_eq!(values.len(), 25);
    assert_eq!(values.iter().collect::<HashSet<_>>().len(), 25);
    assert_eq!(found.y_coeff, 0x1000 | reg::Y_COEFF);
    assert_eq!(found.param_base, 0x1000 | reg::PARAM_BASE);
    assert_eq!(found.write_start[1], 0x1000 | reg::FB_W_SOF2);
}
