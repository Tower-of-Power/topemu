// SPDX-License-Identifier: MPL-2.0
//! Reset values of the CORE registers, composed from the per-field defaults
//! that §8.4.2 of the system architecture manual prints.

use top_holly::core_regs::{
    CoreRegs, FB_BURSTCTRL, FPU_PARAM_CFG, FbRCtrl, HALF_OFFSET, ISP_FEED_CFG, IspFeedCfg,
    PT_ALPHA_REF, SCALER_CTL, SDRAM_ARB_CFG, SDRAM_CFG, SDRAM_REFRESH, SPG_CONTROL, SPG_HBLANK,
    SPG_HBLANK_INT, SPG_LOAD, SPG_TRIGGER_POS, SPG_VBLANK, SPG_VBLANK_INT, SPG_WIDTH, SpgControl,
    VO_CONTROL, VO_STARTX, VO_STARTY, Y_COEFF,
};

#[test]
fn defaults_by_field() {
    let regs = CoreRegs::power_on();
    for (offset, value) in [
        (FPU_PARAM_CFG, (0x1F << 14) | (0x1F << 8) | (7 << 4) | 7),
        (HALF_OFFSET, 0b111),
        (ISP_FEED_CFG, (0x100 << 14) | (0x200 << 4)),
        (SDRAM_REFRESH, 0x20),
        (SDRAM_ARB_CFG, 0x1F),
        (SDRAM_CFG, 0x15F2_8997),
        (SPG_HBLANK_INT, 0x31D << 16),
        (SPG_VBLANK_INT, (0x150 << 16) | 0x104),
        (SPG_CONTROL, 1 << 6),
        (SPG_HBLANK, (0x07E << 16) | 0x345),
        (SPG_LOAD, (0x106 << 16) | 0x359),
        (SPG_VBLANK, (0x150 << 16) | 0x104),
        (SPG_WIDTH, (0x01F << 22) | (0x319 << 12) | (3 << 8) | 0x3F),
        (VO_CONTROL, 0x108),
        (VO_STARTX, 0x09D),
        (VO_STARTY, (0x015 << 16) | 0x015),
        (SCALER_CTL, 0x0400),
        (FB_BURSTCTRL, (0x09 << 16) | (0x06 << 8) | 0x39),
        (Y_COEFF, 0),
        (PT_ALPHA_REF, 0xFF),
    ] {
        assert_eq!(regs.read(offset), value, "{offset:03X}");
    }
    assert!(SpgControl(regs.read(SPG_CONTROL)).ntsc());
    assert_eq!(
        IspFeedCfg(regs.read(ISP_FEED_CFG)).translucency_cache(),
        0x100
    );
    assert_eq!(
        IspFeedCfg(regs.read(ISP_FEED_CFG)).punch_through_chunk(),
        0x200
    );
}

#[test]
fn trigger_position_is_read_only() {
    let mut regs = CoreRegs::power_on();
    assert_eq!(regs.write(SPG_TRIGGER_POS, 0x0123_0123), None);
    assert_eq!(regs.read(SPG_TRIGGER_POS), 0);
    regs.set_status(SPG_TRIGGER_POS, 0x0010_0020);
    assert_eq!(regs.read(SPG_TRIGGER_POS), 0x0010_0020);
}

#[test]
fn strip_size_counts_16_lines() {
    // The manual: 2 for 32 lines, 4 for 64 lines.
    assert_eq!(FbRCtrl(2 << 16).strip_size() * 16, 32);
    assert_eq!(FbRCtrl(4 << 16).strip_size() * 16, 64);
}
