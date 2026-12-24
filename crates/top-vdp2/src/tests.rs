// SPDX-License-Identifier: MPL-2.0
//! Values pinned against the VDP2 User's Manual (ST-058-R2-060194).

use super::*;

fn vdp2(pal: bool) -> Vdp2 {
    Vdp2::new(Config { pal, version: 0 })
}

#[test]
fn the_screen_mode_register_selects_the_raster() {
    let mut chip = vdp2(false);
    let widths = [320, 352, 640, 704];
    for (code, width) in (0..4).zip(widths) {
        chip.write(reg::TVMD, 0x8000 | code);
        let registers = &chip.state().registers;
        assert!(registers.display());
        assert_eq!(registers.width(), width);
        assert_eq!(registers.high_resolution(), width >= 640);
        assert!(!registers.exclusive_monitor());
        assert_eq!(registers.line_dots(), if code & 1 == 0 { 427 } else { 455 });
    }
    for (code, height) in [(0, 224), (1, 240), (2, 256)] {
        chip.write(reg::TVMD, code << 4);
        assert_eq!(chip.state().registers.height(), height);
    }
    for (code, mode) in [
        (0, Interlace::None),
        (1, Interlace::Undefined),
        (2, Interlace::SingleDensity),
        (3, Interlace::DoubleDensity),
    ] {
        chip.write(reg::TVMD, code << 6);
        assert_eq!(chip.state().registers.interlace(), mode);
    }
}

#[test]
fn cycle_pattern_slots_run_from_the_top_nibble_of_the_low_register() {
    let mut chip = vdp2(false);
    chip.write(reg::CYCA0L, 0x04CE);
    chip.write(reg::CYCA0L + 2, 0xF7D8);
    chip.write(reg::CYCA0L + 14, 0x0003);
    let pattern = chip.state().registers.cycle_pattern();
    assert_eq!(
        pattern[0],
        [
            Access::PatternName(0),
            Access::Character(0),
            Access::VerticalCellScroll(0),
            Access::Cpu,
            Access::None,
            Access::Character(3),
            Access::VerticalCellScroll(1),
            Access::Undefined(8),
        ]
    );
    assert_eq!(pattern[3][7], Access::PatternName(3));
}

#[test]
fn ramctl_and_bgon_fields_sit_where_the_manual_puts_them() {
    let mut chip = vdp2(false);
    chip.write(reg::RAMCTL, 0x1200);
    let registers = &chip.state().registers;
    assert_eq!(registers.colour_ram_mode(), ColourRamMode::Rgb555x2048);
    assert_eq!(registers.bank_split(), (false, true));
    chip.write(reg::BGON, 0x0012);
    let registers = &chip.state().registers;
    let enabled = |layer| registers.enabled(layer);
    assert!(enabled(Layer::Nbg1) && enabled(Layer::Rbg0) && enabled(Layer::Back));
    assert!(!enabled(Layer::Nbg0) && !enabled(Layer::Nbg2));
    assert!(!enabled(Layer::Nbg3) && !enabled(Layer::Rbg1));
}

#[test]
fn the_status_register_follows_the_counters_and_the_console() {
    let mut chip = vdp2(true);
    let mut state = Vdp2State::power_on();
    assert_eq!(chip.tvstat(), tvstat::PAL | tvstat::ODD);
    state.dot = 320;
    state.line = 224;
    chip.load_scalars(&state);
    assert_eq!(
        chip.tvstat(),
        tvstat::PAL | tvstat::ODD | tvstat::VBLANK | tvstat::HBLANK
    );
    assert_eq!(chip.field_lines(), 313);
    assert_eq!(vdp2(false).field_lines(), 263);
}

#[test]
fn a_status_read_latches_the_counters_and_clears_the_flags() {
    let mut chip = vdp2(false);
    let mut state = Vdp2State::power_on();
    state.dot = 12;
    state.line = 34;
    state.latch_flags = tvstat::EXLTFG;
    chip.load_scalars(&state);
    assert_eq!(chip.read(reg::TVSTAT), Some(tvstat::EXLTFG | tvstat::ODD));
    assert_eq!(chip.read(reg::HCNT), Some(12));
    assert_eq!(chip.read(reg::VCNT), Some(34));
    assert_eq!(chip.read(reg::TVSTAT), Some(tvstat::ODD));
}

#[test]
fn write_only_registers_and_read_only_registers_keep_their_side() {
    let mut chip = vdp2(false);
    assert_eq!(chip.read(reg::BGON), None);
    chip.write(reg::HCNT, 0xFFFF);
    chip.write(0x120, 0xFFFF);
    assert_eq!(chip.read(reg::HCNT), Some(0));
    assert_eq!(chip.read(reg::TVMD), Some(0));
}

#[test]
fn memories_wrap_and_refuse_a_write_across_the_end() {
    let mut chip = vdp2(false);
    assert!(chip.write_vram(0x8_0002, &[0x12, 0x34]));
    assert_eq!(&chip.vram()[2..4], [0x12, 0x34]);
    assert!(chip.write_colour_ram(0x1000, &[0x7F, 0xFF]));
    assert_eq!(&chip.colour_ram()[..2], [0x7F, 0xFF]);
    assert!(!chip.write_colour_ram(0xFFF, &[0, 0]));
}

#[test]
fn state_survives_a_save_and_rejects_a_line_outside_the_field() {
    let mut chip = vdp2(false);
    chip.write(reg::BGON, 0x3F);
    let mut saved = Vdp2State::power_on();
    chip.save_scalars(&mut saved);
    assert!(Vdp2::validate(&saved, chip.config()).is_ok());
    let mut other = vdp2(false);
    other.load_scalars(&saved);
    assert_eq!(other.state(), chip.state());
    saved.line = 263;
    assert!(Vdp2::validate(&saved, chip.config()).is_err());
    assert!(Vdp2::validate(&saved, vdp2(true).config()).is_ok());
}
