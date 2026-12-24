// SPDX-License-Identifier: MPL-2.0
//! CORE register file, video output fields and interrupt controller.
//!
//! The register offsets marked "documented" are the ones Comstedt,
//! "`PowerVR` registers" (<https://mc.pp.se/dc/pvr.html>) gives as
//! `A05F80xx`.
use top_holly::core_regs::{
    Access, CoreRegs, FOG_TABLE, FbPackMode, FbRCtrl, FbRSize, FbReadDepth, FbWCtrl, ID, ID_VALUE,
    LAST_SCALAR, PalRamCtrl, PaletteFormat, REGISTERS, SIZE, SPG_HBLANK, SPG_LOAD, SpgPair,
    TA_OL_POINTERS, TaAllocCtrl, TaGlobTileClip, VoControl, register,
};
use top_holly::sb::{self, Ch2Target, Interrupts, Level, TaDma, error, external, normal};

#[test]
fn documented_offsets() {
    for (offset, name) in [
        (0x020, "PARAM_BASE"),
        (0x02C, "REGION_BASE"),
        (0x040, "VO_BORDER_COL"),
        (0x044, "FB_R_CTRL"),
        (0x048, "FB_W_CTRL"),
        (0x04C, "FB_W_LINESTRIDE"),
        (0x050, "FB_R_SOF1"),
        (0x054, "FB_R_SOF2"),
        (0x05C, "FB_R_SIZE"),
        (0x060, "FB_W_SOF1"),
        (0x0CC, "SPG_VBLANK_INT"),
        (0x0D0, "SPG_CONTROL"),
        (0x0D4, "SPG_HBLANK"),
        (0x0D8, "SPG_LOAD"),
        (0x0DC, "SPG_VBLANK"),
        (0x0E8, "VO_CONTROL"),
        (0x0EC, "VO_STARTX"),
        (0x0F0, "VO_STARTY"),
        (0x108, "PAL_RAM_CTRL"),
        (0x124, "TA_OL_BASE"),
        (0x128, "TA_ISP_BASE"),
        (0x13C, "TA_GLOB_TILE_CLIP"),
    ] {
        assert_eq!(register(offset).map(|row| row.name), Some(name));
    }
    assert!(REGISTERS.is_sorted_by(|a, b| a.offset < b.offset));
    assert!(REGISTERS.iter().all(|row| row.offset % 4 == 0));
    assert_eq!(REGISTERS[REGISTERS.len() - 1].offset, LAST_SCALAR);
}

#[test]
fn writes_follow_the_access_kind() {
    let mut regs = CoreRegs::power_on();
    for row in &REGISTERS {
        let before = regs.read(row.offset);
        let triggered = regs.write(row.offset, 0x1234_5678);
        match row.access {
            Access::ReadWrite => {
                assert_eq!(triggered, None);
                assert_eq!(regs.read(row.offset), 0x1234_5678, "{}", row.name);
            }
            Access::ReadOnly => {
                assert_eq!(triggered, None);
                assert_eq!(regs.read(row.offset), before, "{}", row.name);
            }
            Access::Trigger => assert_eq!(triggered, Some(row)),
        }
    }
    // The identification survives, and the window repeats every 8 KiB.
    assert_eq!(regs.read(ID), ID_VALUE);
    assert_eq!(regs.read(SIZE + ID), ID_VALUE);
}

#[test]
fn array_ranges() {
    let mut regs = CoreRegs::power_on();
    regs.write(FOG_TABLE + 4 * 127, 0xFFFF_1234);
    assert_eq!(regs.fog_entry(127), 0x1234);
    regs.write(0x1FFC, 0xAABB_CCDD);
    assert_eq!(regs.palette_entry(1023), 0xAABB_CCDD);
    regs.write(TA_OL_POINTERS, 5);
    assert_eq!(regs.read(TA_OL_POINTERS), 0, "read only");
    regs.set_ol_pointer(599, 7);
    assert_eq!(regs.read(0xF5C), 7);
    // Gaps read zero and ignore writes.
    for gap in [0x00C, 0x180, 0x400, 0xF60] {
        regs.write(gap, 0xFFFF_FFFF);
        assert_eq!(regs.read(gap), 0, "{gap:03X}");
    }
}

#[test]
fn power_on_raster_is_consistent() {
    let regs = CoreRegs::power_on();
    let load = SpgPair(regs.read(SPG_LOAD));
    assert_eq!((load.low() + 1, load.high() + 1), (858, 263));
    let blank = SpgPair(regs.read(SPG_HBLANK));
    assert!(blank.high() < blank.low() && blank.low() <= load.low());
}

#[test]
fn display_fields() {
    // 640 pixels of 16 bits, 240 lines, contiguous: 320 words per line.
    let size = FbRSize((1 << 20) | (0xEF << 10) | 0x13F);
    assert_eq!(
        (size.x_size(), size.y_size(), size.modulus()),
        (319, 239, 1)
    );
    let control = FbRCtrl(0x0080_0005);
    assert!(control.enable() && control.vclk_undivided() && !control.line_double());
    assert_eq!(control.depth(), FbReadDepth::Rgb565);
    assert_eq!(FbWCtrl(6).pack_mode(), FbPackMode::Argb8888);
    assert_eq!(FbWCtrl(2).pack_mode(), FbPackMode::Argb4444);
    assert!(VoControl(0x0016_0100).pixel_double());
    assert_eq!(VoControl(0x0016_0100).pclk_delay(), 22);
    assert_eq!(PalRamCtrl(3).format(), PaletteFormat::Argb8888);
    // 640 by 480 pixels are 20 by 15 tiles.
    let grid = TaGlobTileClip(0x000E_0013);
    assert_eq!((grid.tile_x_num() + 1, grid.tile_y_num() + 1), (20, 15));
    let alloc = TaAllocCtrl(0x0010_3201);
    assert_eq!(
        [0, 1, 2, 3, 4].map(|list| alloc.block_words(list)),
        [8, 0, 16, 32, 0]
    );
    assert!(alloc.grow_downward());
}

#[test]
fn interrupt_masks_select_the_level() {
    let mut irq = Interrupts::default();
    irq.raise_normal(normal::VBLANK_IN);
    assert_eq!(irq.highest_pending(), None);
    irq.write(sb::SB_IML2NRM, 1 << normal::VBLANK_IN);
    assert_eq!(irq.highest_pending(), Some(Level::L2));
    irq.write(sb::SB_IML6NRM, 1 << normal::VBLANK_IN);
    assert_eq!(irq.highest_pending(), Some(Level::L6));
    // Writing ones acknowledges only the bits written.
    irq.raise_normal(normal::HBLANK_IN);
    irq.write(sb::SB_ISTNRM, 1 << normal::VBLANK_IN);
    assert_eq!(irq.highest_pending(), None);
    assert_eq!(irq.read(sb::SB_ISTNRM), Some(1 << normal::HBLANK_IN));
}

#[test]
fn external_lines_are_levels_and_summaries_are_read_only() {
    let mut irq = Interrupts::default();
    irq.set_external(external::AICA, true);
    irq.raise_error(error::TA_ILLEGAL_PARAMETER);
    let summary = (1 << normal::EXT_SUMMARY) | (1 << normal::ERR_SUMMARY);
    assert_eq!(irq.read(sb::SB_ISTNRM), Some(summary));
    irq.write(sb::SB_ISTNRM, u32::MAX);
    irq.write(sb::SB_ISTEXT, u32::MAX);
    assert_eq!(irq.read(sb::SB_ISTNRM), Some(summary));
    irq.write(sb::SB_ISTERR, u32::MAX);
    irq.set_external(external::AICA, false);
    assert_eq!(irq.read(sb::SB_ISTNRM), Some(0));
    assert_eq!(irq.read(sb::SB_C2DSTAT), None);
    assert!(!irq.write(sb::SB_C2DSTAT, 0));
}

#[test]
fn levels_match_the_processor_codes() {
    // SH-4 encoded IRL interrupts: code 0x200 + 0x20 * pins, level 15 - pins.
    for level in Level::DESCENDING {
        assert_eq!(level.intevt(), 0x200 + 0x20 * level.irl_code());
        assert_eq!(level.priority(), 15 - level.irl_code());
    }
}

#[test]
fn channel_2_destinations() {
    let target = |c2d_stat| {
        TaDma {
            c2d_stat,
            ..TaDma::default()
        }
        .target()
    };
    assert_eq!(target(0x1000_0000), Ch2Target::Polygon);
    assert_eq!(target(0x107F_FFE0), Ch2Target::Polygon);
    assert_eq!(target(0x1080_0000), Ch2Target::YuvConverter);
    assert_eq!(target(0x1100_0000), Ch2Target::Texture);
    assert_eq!(target(0x11FF_FFE0), Ch2Target::Texture);
}
