// SPDX-License-Identifier: MPL-2.0
//! NAOMI 16 MiB CLX2 VRAM geometry tests across Holly: wide/narrow access paths
//! (U-5841), direct TA DMA, TA list placement and parameter overflow above
//! 8 MiB, YUV converter above 8 MiB, video scanout above 8 MiB, and graphics
//! bus DMA reachability, while confirming Dreamcast 8 MiB defaults wrap
//! unchanged.

use top_holly::bus_dma::{BusDma, Channel, Reachability};
use top_holly::core_regs::{
    CoreRegs, FB_R_CTRL, FB_R_SIZE, FB_R_SOF1, FB_R_SOF2, SPG_CONTROL, SPG_HBLANK, SPG_LOAD,
    SPG_VBLANK, TA_ALLOC_CTRL, TA_GLOB_TILE_CLIP, TA_ISP_BASE, TA_ISP_LIMIT, TA_ITP_CURRENT,
    TA_NEXT_OPB, TA_NEXT_OPB_INIT, TA_OL_BASE, TA_OL_LIMIT, TA_YUV_TEX_BASE, TA_YUV_TEX_CNT,
    TA_YUV_TEX_CTRL, VO_CONTROL, VO_STARTX, VO_STARTY,
};
use top_holly::sb::{
    Interrupts, SB_C2DLEN, SB_C2DST, SB_C2DSTAT, SB_ISTERR, SB_ISTNRM, SB_LMMODE0, SB_LMMODE1,
    error, normal,
};
use top_holly::spg::Spg;
use top_holly::ta_bin::TileAccelerator;
use top_holly::ta_dma::TaDma;
use top_holly::vo::{Dot, Picture, dot_with, pieces_with};
use top_holly::vram::{self, NAOMI_SIZE, Path, SIZE, VramGeometry};
use top_holly::yuv::{UNIT_BYTES, YuvConverter};

const POLYGON: u32 = 0x8080_0000;
const VERTEX: u32 = 0xE000_0000;
const LAST: u32 = 0xF000_0000;
const PAIRS: u32 = 1 << 18;
const END: u32 = 0xF000_0000;
const UNTOUCHED: u32 = 0xEEEE_EEEE;
const SMALL: [(f32, f32); 3] = [(1.0, 1.0), (30.0, 1.0), (1.0, 30.0)];

const fn pair(high: u32, low: u32) -> u32 {
    (high << 16) | low
}

const fn fb_size(words: u32, lines: u32, skip: u32) -> u32 {
    (skip << 20) | ((lines - 1) << 10) | (words - 1)
}

#[test]
fn u5841_sentinels_and_boundary_lanes_wide_and_narrow() {
    let mut mem = vec![0_u8; NAOMI_SIZE as usize];
    let naomi = VramGeometry::NAOMI;
    let dc = VramGeometry::DREAMCAST;

    // Write distinct uncached 32-bit words at the five U-5841 candidate narrow
    // offsets plus the final 16 MiB word, and check every byte lane through
    // both narrow and wide views.
    let sentinels: [(u32, u32, [u8; 4]); 6] = [
        (0x0000_0000, 0x0000_0000, [0x10, 0x11, 0x12, 0x13]),
        (0x0000_0004, 0x0000_0008, [0x20, 0x21, 0x22, 0x23]),
        (0x0040_0000, 0x0000_0004, [0x30, 0x31, 0x32, 0x33]),
        (0x0080_0000, 0x0080_0000, [0x40, 0x41, 0x42, 0x43]),
        (0x00C0_0000, 0x0080_0004, [0x50, 0x51, 0x52, 0x53]),
        (0x00FF_FFFC, 0x00FF_FFFC, [0x60, 0x61, 0x62, 0x63]),
    ];
    for &(narrow, _, bytes) in &sentinels {
        vram::write_with(&mut mem[..], Path::Narrow, narrow, &bytes, naomi);
    }
    for &(narrow, wide, bytes) in &sentinels {
        assert_eq!(
            vram::read_with::<4>(&mem, Path::Narrow, narrow, naomi),
            bytes
        );
        assert_eq!(vram::read_with::<4>(&mem, Path::Wide, wide, naomi), bytes);
        for lane in 0..4_u32 {
            assert_eq!(
                vram::read_with::<1>(&mem, Path::Narrow, narrow + lane, naomi),
                [bytes[lane as usize]]
            );
            assert_eq!(
                vram::read_with::<1>(&mem, Path::Wide, wide + lane, naomi),
                [bytes[lane as usize]]
            );
        }
        // Final byte 0x00FF_FFFF is unique and does not alias 0x007F_FFFF.
        assert_eq!(
            vram::read_with::<4>(&mem, Path::Narrow, narrow + NAOMI_SIZE, naomi),
            bytes
        );
    }
    assert_eq!(
        vram::read_with::<1>(&mem, Path::Wide, 0x007F_FFFF, naomi),
        [0]
    );
    assert_eq!(
        vram::read_with::<1>(&mem, Path::Wide, 0x00FF_FFFF, naomi),
        [0x63]
    );
    // Single-byte writes are still dropped on 16 MiB (U-5230).
    vram::write_with(&mut mem[..], Path::Wide, 0x00FF_FFFF, &[0xAA], naomi);
    assert_eq!(
        vram::read_with::<1>(&mem, Path::Wide, 0x00FF_FFFF, naomi),
        [0x63]
    );
    // Halfword write at 0x00FF_FFFE updates only the top two bytes of 16 MiB.
    vram::write_with(&mut mem[..], Path::Wide, 0x00FF_FFFE, &[0x77, 0x88], naomi);
    assert_eq!(
        vram::read_with::<4>(&mem, Path::Narrow, 0x00FF_FFFC, naomi),
        [0x60, 0x61, 0x77, 0x88]
    );

    // 32-byte burst crossing 4 MiB, 8 MiB, 12 MiB, and 16 MiB boundaries on
    // both paths.
    let burst: [u8; 32] = core::array::from_fn(|i| u8::try_from(0xA0 + i).unwrap());
    for boundary in [0x003F_FFF0_u32, 0x007F_FFF0, 0x00BF_FFF0, 0x00FF_FFF0] {
        for path in [Path::Wide, Path::Narrow] {
            vram::write_with(&mut mem[..], path, boundary, &burst, naomi);
            assert_eq!(
                vram::read_with::<32>(&mem, path, boundary, naomi),
                burst,
                "boundary {boundary:#010X} path {path:?}"
            );
        }
    }

    // Dreamcast 8 MiB default wraps 0x0080_0000 onto 0x0000_0000.
    let mut dc_mem = vec![0_u8; SIZE as usize];
    vram::write(&mut dc_mem[..], Path::Narrow, 0x0080_0000, &[1, 2, 3, 4]);
    assert_eq!(vram::read::<4>(&dc_mem, Path::Narrow, 0), [1, 2, 3, 4]);
    assert_eq!(
        vram::read_with::<4>(&dc_mem, Path::Wide, 0x0080_0000, dc),
        [1, 2, 3, 4]
    );
}

#[test]
fn direct_texture_dma_writes_upper_8_mib_on_naomi_and_wraps_on_dc() {
    let mut dma = TaDma::default();
    let mut irq = Interrupts::default();
    let naomi = VramGeometry::NAOMI;
    let dc = VramGeometry::DREAMCAST;
    let mut mem = vec![0_u8; NAOMI_SIZE as usize];

    // SB_LMMODE0 = 1 (narrow) for 0x11xxxxxx, SB_LMMODE1 = 0 (wide) for 0x13xxxxxx.
    assert!(dma.write(SB_LMMODE0, 1));
    assert!(dma.write(SB_LMMODE1, 0));
    assert!(dma.write(SB_C2DSTAT, 0x117F_FFE0));
    assert!(dma.write(SB_C2DLEN, 64));
    assert!(dma.write(SB_C2DST, 1));

    let unit0 = [0x11_u8; 32];
    let unit1 = [0x22_u8; 32];
    for unit in [&unit0, &unit1] {
        let addr = dma.channel_2().expect("running");
        let (path, offset) = dma.texture_destination(addr, naomi);
        assert_eq!(path, Path::Narrow);
        vram::write_with(&mut mem[..], path, offset, unit, naomi);
        dma.channel_2_unit(&mut irq);
    }
    assert_eq!(dma.channel_2(), None);
    assert_eq!(irq.read(SB_ISTNRM), Some(1 << normal::CH2_DMA_DONE));
    assert_eq!(
        vram::read_with::<32>(&mem, Path::Narrow, 0x007F_FFE0, naomi),
        unit0
    );
    assert_eq!(
        vram::read_with::<32>(&mem, Path::Narrow, 0x0080_0000, naomi),
        unit1
    );
    // Low half at 0 was not clobbered on 16 MiB NAOMI.
    assert_eq!(
        vram::read_with::<32>(&mem, Path::Narrow, 0x0000_0000, naomi),
        [0; 32]
    );
    // Same address decoded for Dreamcast wraps 0x1180_0000 back to offset 0.
    assert_eq!(
        dma.texture_destination(0x1180_0000, dc),
        (Path::Narrow, 0x0000_0000)
    );
    assert_eq!(
        dma.texture_destination(0x13FF_FFE0, naomi),
        (Path::Wide, 0x00FF_FFE0)
    );
}

#[test]
fn ta_lists_linked_blocks_and_parameters_above_8_mib() {
    let naomi = VramGeometry::NAOMI;
    let params_base = 0x00A0_0000_u32;
    let ol_base = 0x0088_0000_u32;
    let overflow_base = 0x0090_0000_u32;

    for (alloc, limit, expected_block, expected_next) in [
        (
            0x0001_1111_u32,
            overflow_base + 0x1000,
            overflow_base,
            overflow_base + 0x20,
        ),
        (
            0x0011_1111_u32,
            0x0080_0000,
            overflow_base - 0x20,
            overflow_base - 0x40,
        ),
    ] {
        let mut regs = CoreRegs::power_on();
        for (reg, val) in [
            (TA_GLOB_TILE_CLIP, pair(14, 19)),
            (TA_ALLOC_CTRL, alloc),
            (TA_ISP_BASE, params_base),
            (TA_ISP_LIMIT, params_base + 0x1_0000),
            (TA_OL_BASE, ol_base),
            (TA_OL_LIMIT, limit),
            (TA_NEXT_OPB_INIT, overflow_base),
        ] {
            regs.write(reg, val);
        }
        let mut ta = TileAccelerator::new();
        ta.list_init(&mut regs);
        let mut mem = vec![0xEE_u8; NAOMI_SIZE as usize];
        let mut irq = Interrupts::default();

        // Fill tile (0, 0)'s first 8-word OPB and trigger one linked overflow block.
        ta.feed_with(
            &[POLYGON | PAIRS, 0xE000_0000, 0x22, 0x33, 0, 0, 0, 0],
            &mut regs,
            &mut mem[..],
            &mut irq,
            naomi,
        );
        for n in 0..8_u32 {
            for (idx, (x, y)) in [(1.0_f32, 1.0_f32), (1.0, 9.0), (5.0, 1.0), (5.0, 9.0)]
                .into_iter()
                .enumerate()
            {
                let pcw = if idx == 3 { LAST } else { VERTEX };
                ta.feed_with(
                    &[
                        pcw,
                        x.to_bits(),
                        y.to_bits(),
                        1.0_f32.to_bits(),
                        0,
                        0,
                        n + 1,
                        0,
                    ],
                    &mut regs,
                    &mut mem[..],
                    &mut irq,
                    naomi,
                );
            }
        }
        assert_eq!(irq.read(SB_ISTERR), Some(0));
        let word = |addr: u32| u32::from_le_bytes(vram::read_with(&mem, Path::Narrow, addr, naomi));
        // Link word at end of tile 0's first OPB points above 8 MiB.
        assert_eq!(word(ol_base + 28), 0xE000_0000 | expected_block);
        assert_eq!(word(expected_block), 0x6020_0000 + 19 * 7);
        assert_eq!(word(expected_block + 4), END);
        assert_eq!(regs.read(TA_NEXT_OPB) * 4, expected_next);
        // Stored ISP header lives at params_base (0x00A0_0000), leaving low 8 MiB untouched.
        assert_eq!(word(params_base), 0xE020_0000);
        assert_eq!(word(params_base - SIZE), UNTOUCHED);
        assert_eq!(word(ol_base - SIZE), UNTOUCHED);
    }
}

#[test]
fn ta_parameters_cross_8_mib_and_reach_final_word_on_naomi_but_drop_on_dc() {
    let naomi = VramGeometry::NAOMI;
    let feed_small_triangle = |ta: &mut TileAccelerator,
                               regs: &mut CoreRegs,
                               mem: &mut [u8],
                               irq: &mut Interrupts,
                               geometry: VramGeometry| {
        ta.feed_with(
            &[POLYGON, 0xE000_0000, 0x22, 0x33, 0, 0, 0, 0],
            regs,
            mem,
            irq,
            geometry,
        );
        for (n, (x, y)) in SMALL.into_iter().enumerate() {
            let pcw = if n == 2 { LAST } else { VERTEX };
            ta.feed_with(
                &[
                    pcw,
                    x.to_bits(),
                    y.to_bits(),
                    1.0_f32.to_bits(),
                    0,
                    0,
                    u32::try_from(n + 1).unwrap(),
                    0,
                ],
                regs,
                mem,
                irq,
                geometry,
            );
        }
    };

    // Crossing the 8 MiB boundary on NAOMI stores all 15 words contiguously.
    let mut regs = CoreRegs::power_on();
    for (reg, val) in [
        (TA_GLOB_TILE_CLIP, 0),
        (TA_ALLOC_CTRL, 0x0001_1111),
        (TA_ISP_BASE, 0x007F_FFF8),
        (TA_ISP_LIMIT, 0x0080_1000),
        (TA_OL_BASE, 0x0081_0000),
        (TA_OL_LIMIT, 0x0082_0000),
        (TA_NEXT_OPB_INIT, 0x0081_8000),
    ] {
        regs.write(reg, val);
    }
    let mut ta = TileAccelerator::new();
    ta.list_init(&mut regs);
    let mut mem = vec![0xEE_u8; NAOMI_SIZE as usize];
    let mut irq = Interrupts::default();
    feed_small_triangle(&mut ta, &mut regs, &mut mem[..], &mut irq, naomi);
    let word =
        |m: &[u8], addr: u32| u32::from_le_bytes(vram::read_with(m, Path::Narrow, addr, naomi));
    assert_eq!(word(&mem, 0x007F_FFF8), 0xE020_0000);
    assert_eq!(word(&mem, 0x007F_FFFC), 0x22);
    assert_eq!(word(&mem, 0x0080_0000), 0);
    assert_eq!(word(&mem, 0x0080_0004), 1.0_f32.to_bits());
    assert_eq!(regs.read(TA_ITP_CURRENT), 0x007F_FFF8 + 60);
    assert_eq!(irq.read(SB_ISTERR), Some(0));

    // Reaching the very last word at 0x00FF_FFFC (final byte 0x00FF_FFFF) on NAOMI
    // with TA_ISP_LIMIT = 0 writes words at 0x00FF_FFF8 and 0x00FF_FFFC then
    // raises TA_PARAMETER_OVERFLOW without clobbering address 0.
    let mut regs_end = CoreRegs::power_on();
    for (reg, val) in [
        (TA_GLOB_TILE_CLIP, 0),
        (TA_ALLOC_CTRL, 0x0001_1111),
        (TA_ISP_BASE, 0x00FF_FFF8),
        (TA_ISP_LIMIT, 0),
        (TA_OL_BASE, 0x00E0_0000),
        (TA_OL_LIMIT, 0x00E1_0000),
        (TA_NEXT_OPB_INIT, 0x00E0_8000),
    ] {
        regs_end.write(reg, val);
    }
    let mut ta_end = TileAccelerator::new();
    ta_end.list_init(&mut regs_end);
    let mut mem_end = vec![0xEE_u8; NAOMI_SIZE as usize];
    let mut irq_end = Interrupts::default();
    feed_small_triangle(
        &mut ta_end,
        &mut regs_end,
        &mut mem_end[..],
        &mut irq_end,
        naomi,
    );
    assert_eq!(word(&mem_end, 0x00FF_FFF8), 0xE020_0000);
    assert_eq!(word(&mem_end, 0x00FF_FFFC), 0x22);
    assert_eq!(word(&mem_end, 0), UNTOUCHED);
    assert_eq!(
        irq_end.read(SB_ISTERR),
        Some(1 << error::TA_PARAMETER_OVERFLOW)
    );
}

#[test]
fn yuv_converter_writes_upper_8_mib_final_byte_and_wraps_at_16_mib() {
    let naomi = VramGeometry::NAOMI;
    let mut mem = vec![0_u8; NAOMI_SIZE as usize];

    // 4:2:0 macroblock with unique U, V, Y bytes placed at 0x00FF_FE00 so the
    // 512-byte output spans 0x00FF_FE00..=0x00FF_FFFF (touching the final byte!).
    let mut input = Vec::with_capacity(384);
    input.extend(0_u8..64);
    input.extend(64_u8..128);
    for block in 0..4 {
        for y in 0..8 {
            for x in 0..8 {
                let px = block % 2 * 8 + x;
                let py = block / 2 * 8 + y;
                input.push(u8::try_from(py * 16 + px).unwrap());
            }
        }
    }

    let mut regs = CoreRegs::power_on();
    regs.write(TA_YUV_TEX_CTRL, 0);
    regs.write(TA_YUV_TEX_BASE, 0x00FF_FE00);
    let mut yuv = YuvConverter::default();
    yuv.start(&mut regs);
    let mut irq = Interrupts::default();
    for unit in input.chunks_exact(UNIT_BYTES) {
        yuv.feed_with(
            unit.try_into().unwrap(),
            &mut regs,
            &mut mem[..],
            &mut irq,
            naomi,
        );
    }
    assert_eq!(regs.read(TA_YUV_TEX_CNT), 1);
    assert_eq!(irq.read(SB_ISTNRM), Some(1 << normal::YUV_DONE));
    // Last texel pair at 0x00FF_FFFC..=0x00FF_FFFF: x=14..15, y=15 -> Y0=254, U=63, Y1=255, V=127.
    assert_eq!(
        vram::read_with::<4>(&mem, Path::Wide, 0x00FF_FFFC, naomi),
        [63, 254, 127, 255]
    );
    // Low 8 MiB mirror at 0x007F_FFFC was untouched.
    assert_eq!(
        vram::read_with::<4>(&mem, Path::Wide, 0x007F_FFFC, naomi),
        [0; 4]
    );

    // Wrapping across 16 MiB: base 0x00FF_FF00 puts the upper 8 lines in
    // 0x00FF_FF00..=0x00FF_FFFF and wraps the lower 8 lines to 0x0000_0000..=0x0000_00FF.
    let mut mem_wrap = vec![0_u8; NAOMI_SIZE as usize];
    regs.write(TA_YUV_TEX_CTRL, 1 << 24); // YUV 4:2:2 input (512 bytes)
    regs.write(TA_YUV_TEX_BASE, 0x00FF_FF00);
    yuv.start(&mut regs);
    let mut irq2 = Interrupts::default();
    let flat_422 = vec![0x5A_u8; 512];
    for unit in flat_422.chunks_exact(UNIT_BYTES) {
        yuv.feed_with(
            unit.try_into().unwrap(),
            &mut regs,
            &mut mem_wrap[..],
            &mut irq2,
            naomi,
        );
    }
    assert_eq!(
        vram::read_with::<4>(&mem_wrap, Path::Wide, 0x00FF_FFFC, naomi),
        [0x5A; 4]
    );
    assert_eq!(
        vram::read_with::<4>(&mem_wrap, Path::Wide, 0x0000_0000, naomi),
        [0x5A; 4]
    );
    assert_eq!(
        vram::read_with::<4>(&mem_wrap, Path::Wide, 0x0000_00FC, naomi),
        [0x5A; 4]
    );
    assert_eq!(
        vram::read_with::<4>(&mem_wrap, Path::Wide, 0x0000_0100, naomi),
        [0; 4]
    );

    // Dreamcast 8 MiB default wraps TA_YUV_TEX_BASE = 0x0080_0000 onto 0x0000_0000.
    let mut dc_mem = vec![0_u8; SIZE as usize];
    regs.write(TA_YUV_TEX_CTRL, 0);
    regs.write(TA_YUV_TEX_BASE, 0x0080_0000);
    yuv.start(&mut regs);
    let mut irq3 = Interrupts::default();
    for unit in input.chunks_exact(UNIT_BYTES) {
        yuv.feed(
            unit.try_into().unwrap(),
            &mut regs,
            &mut dc_mem[..],
            &mut irq3,
        );
    }
    assert_eq!(vram::read::<4>(&dc_mem, Path::Wide, 0), [0, 0, 64, 1]);
}

#[test]
fn video_output_scanout_wraps_per_geometry() {
    let mut regs = CoreRegs::power_on();
    for (reg, val) in [
        (SPG_LOAD, pair(524, 857)),
        (SPG_CONTROL, 0x100),
        (SPG_HBLANK, pair(126, 837)),
        (SPG_VBLANK, pair(36, 516)),
        (VO_STARTX, 172),
        (VO_STARTY, pair(40, 40)),
        (VO_CONTROL, 0x0016_0000),
        (FB_R_CTRL, 0x0080_0005), // VGA clock + RGB565 + enable
        (FB_R_SIZE, fb_size(320, 480, 1)),
        (FB_R_SOF1, 0x00FF_FFFC),
        (FB_R_SOF2, 0x00C0_0000),
    ] {
        regs.write(reg, val);
    }

    let pic_naomi = Picture::new_with(&regs, false, VramGeometry::NAOMI);
    let pic_dc = Picture::new_with(&regs, false, VramGeometry::DREAMCAST);
    assert_eq!(pic_naomi.start, 0x00FF_FFFC);
    assert_eq!(pic_dc.start, 0x007F_FFFC);
    assert_eq!(
        pic_naomi.line_start_with(40, VramGeometry::NAOMI),
        Some(0x00FF_FFFC)
    );
    // Line 41 adds stride 1280 bytes, wrapping across 16 MiB to 1276 (0x4FC).
    assert_eq!(
        pic_naomi.line_start_with(41, VramGeometry::NAOMI),
        Some(0x0000_04FC)
    );
    assert_eq!(
        pic_dc.line_start_with(41, VramGeometry::DREAMCAST),
        Some(0x0000_04FC)
    );

    // Pixel 0 at clock 172 is 0x00FF_FFFC; pixel 2 at clock 174 wraps to 0x0000_0000.
    assert_eq!(
        dot_with(&regs, &Spg::at(false, 40, 172), VramGeometry::NAOMI),
        Dot::Pixel(0x00FF_FFFC)
    );
    assert_eq!(
        dot_with(&regs, &Spg::at(false, 40, 174), VramGeometry::NAOMI),
        Dot::Pixel(0x0000_0000)
    );
    assert_eq!(
        dot_with(&regs, &Spg::at(false, 40, 172), VramGeometry::DREAMCAST),
        Dot::Pixel(0x007F_FFFC)
    );
    assert_eq!(
        dot_with(&regs, &Spg::at(false, 40, 174), VramGeometry::DREAMCAST),
        Dot::Pixel(0x0000_0000)
    );

    // Field 2 start in upper 8 MiB.
    let f2_naomi = Picture::new_with(&regs, true, VramGeometry::NAOMI);
    let f2_dc = Picture::new_with(&regs, true, VramGeometry::DREAMCAST);
    assert_eq!(f2_naomi.start, 0x00C0_0000);
    assert_eq!(f2_dc.start, 0x0040_0000);

    let first_pixel = pieces_with(&regs, false, 40, VramGeometry::NAOMI)
        .find(|p| matches!(p.first, Dot::Pixel(_)))
        .expect("picture piece");
    assert_eq!(first_pixel.first, Dot::Pixel(0x00FF_FFFC));
}

#[test]
fn graphics_bus_dma_reachability_allows_upper_8_mib_only_on_naomi() {
    let mut dma = BusDma::default();
    let mut irq = Interrupts::default();
    // Graphics channel device address is at offset 0x800 from bus_dma::BASE.
    for addr in [0x0480_0000_u32, 0x04FF_FFE0, 0x0580_0000, 0x05FF_FFE0] {
        dma.write_with_reachability(0x800, addr, &Reachability::NAOMI, &mut irq);
        assert_eq!(
            irq.read(SB_ISTERR),
            Some(0),
            "NAOMI should allow {addr:#010X}"
        );
    }
    // Dreamcast rejects 0x0480_0000 as illegal graphics DMA device address.
    dma.write(0x800, 0x0480_0000, &mut irq);
    assert_eq!(irq.read(SB_ISTERR), Some(1 << error::PVR_ILLEGAL_ADDRESS));
    assert!(!dma.busy(Channel::Graphics));
}
