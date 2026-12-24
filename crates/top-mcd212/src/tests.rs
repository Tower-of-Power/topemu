// SPDX-License-Identifier: MPL-2.0
//! Tests against the numbers and tables quoted in the module headers.

use crate::coding::{self, Coding, Run, RunLength, Transparency};
use crate::program::{
    Area, CursorControl, DisplayParameters, Instruction, Matte, MatteOp, Plane, RegisterWrite,
};
use crate::regs::{self, Channel, ChannelRegisters};
use crate::timing::{
    CRYSTAL_30_60HZ_HZ, CRYSTAL_30_HZ, Raster, SLOT_PERIOD_CLK, SLOTS, SYSTEM_SLOT_CLK, Slot,
    VIDEO_SLOT_CLK,
};
use crate::{Mcd212, Mcd212State};

const RASTER_50: Raster = Raster {
    cf: true,
    fd: false,
    sm: false,
    st: false,
};
const RASTER_60: Raster = Raster {
    cf: true,
    fd: true,
    sm: false,
    st: false,
};

#[test]
fn write_masks_are_the_union_of_the_named_bits() {
    assert_eq!(
        regs::CSR1W_MASK,
        regs::CSR1W_DI1
            | regs::CSR1W_DD1
            | regs::CSR1W_DD2
            | regs::CSR1W_TD
            | regs::CSR1W_DD
            | regs::CSR1W_ST
            | regs::CSR1W_BE
    );
    assert_eq!(regs::CSR2W_MASK, regs::CSR2W_DI2);
    let shared = regs::DCR_CM | regs::DCR_IC | regs::DCR_DC | regs::POINTER_HIGH;
    assert_eq!(regs::DCR2_MASK, shared);
    assert_eq!(
        regs::DCR1_MASK,
        shared | regs::DCR_DE | regs::DCR_CF | regs::DCR_FD | regs::DCR_SM
    );
    assert_eq!(
        regs::DDR_MASK,
        regs::DDR_MF | regs::DDR_FT | regs::POINTER_HIGH
    );
}

#[test]
fn register_blocks_decode_to_their_channel() {
    assert_eq!(Channel::of_address(0x004f_fff0), Some(Channel::One));
    assert_eq!(Channel::of_address(0x004f_ffea), Some(Channel::Two));
    assert_eq!(Channel::of_address(0x004f_ffd0), None);
    for channel in [Channel::One, Channel::Two] {
        assert_eq!(Channel::of_address(channel.register_base()), Some(channel));
    }
}

#[test]
fn channel_two_has_no_raster_bits() {
    let mut registers = ChannelRegisters::CLEARED;
    assert!(registers.write_word(Channel::Two, regs::DCR, 0xffff));
    assert_eq!(registers.dcr, 0x0b3f);
    assert!(registers.write_word(Channel::One, regs::DCR, 0xffff));
    assert_eq!(registers.dcr, 0xfb3f);
    assert!(!registers.write_word(Channel::One, 0x6, 0xffff));
}

#[test]
fn pointers_are_22_bits_and_keep_their_neighbours() {
    let mut registers = ChannelRegisters::CLEARED;
    registers.write_word(Channel::One, regs::DCR, regs::DCR_DE | regs::DCR_IC);
    registers.set_video_start(0x0025_4321);
    assert_eq!(registers.video_start(), 0x0025_4321);
    assert_eq!(registers.dcr & !regs::POINTER_HIGH, 0x8200);
    registers.write_word(Channel::One, regs::DDR, regs::DDR_FT);
    registers.set_dca_pointer(0x003f_ffff);
    assert_eq!(registers.dca_pointer(), 0x003f_fffc);
    assert_eq!(registers.file_type(), 3);
}

#[test]
fn control_lists_start_at_0x400_of_each_bank() {
    assert_eq!(Channel::One.ica_start(false), 0x0000_0400);
    assert_eq!(Channel::One.ica_start(true), 0x0000_0404);
    assert_eq!(Channel::Two.ica_start(false), 0x0020_0400);
}

#[test]
fn nibbles_2_and_4_depend_on_the_area() {
    let reload = 0x2012_3454;
    assert_eq!(
        Instruction::decode(reload, Area::Ica),
        Instruction::ReloadDcp {
            address: 0x0012_3454,
            stop: false
        }
    );
    assert_eq!(Instruction::decode(reload, Area::Dca), Instruction::Nop);
    assert_eq!(
        Instruction::decode(0x4000_1000, Area::Ica),
        Instruction::IcaJump { address: 0x1000 }
    );
    assert_eq!(
        Instruction::decode(0x4000_1000, Area::Dca),
        Instruction::ReloadVsr {
            address: 0x1000,
            stop: false
        }
    );
}

#[test]
fn codes_0_3_and_5_end_the_list() {
    for nibble in 0..16_u32 {
        for area in [Area::Ica, Area::Dca] {
            let stops = Instruction::decode(nibble << 28, area).stops();
            assert_eq!(stops, matches!(nibble, 0 | 3 | 5), "{nibble:X}");
        }
    }
}

#[test]
fn display_parameters_reach_the_processor_registers() {
    let mut chip = Mcd212::new();
    // CM = 1, MF = 10, FT = 11.
    let decoded = chip.execute(Channel::Two, Area::Ica, 0x7000_001b);
    assert_eq!(
        decoded,
        Instruction::Parameters(DisplayParameters {
            cm: true,
            mosaic: 2,
            file_type: 3
        })
    );
    let registers = chip.state().channel(Channel::Two);
    assert!(registers.four_bit());
    assert_eq!(registers.mosaic_code(), 2);
    assert_eq!(
        regs::FileType::from_code(registers.file_type()),
        regs::FileType::Mosaic
    );
    assert_eq!([0, 1, 2, 3].map(regs::mosaic_factor), [2, 4, 8, 16]);
}

#[test]
fn colour_table_banks_follow_the_loading_channel() {
    let mut chip = Mcd212::new();
    chip.execute(Channel::One, Area::Ica, 0x80ff_ffff);
    assert_eq!(chip.state().clut(0), 0x00fc_fcfc);
    chip.execute(Channel::One, Area::Ica, 0xc300_0003);
    chip.execute(Channel::One, Area::Ica, 0xbf10_2030);
    assert_eq!(chip.state().clut(255), 0x0010_2030);
    // Channel 2 starts at bank 2 and cannot leave banks 2 and 3.
    chip.execute(Channel::Two, Area::Ica, 0x8104_0404);
    assert_eq!(chip.state().clut(129), 0x0004_0404);
    chip.execute(Channel::Two, Area::Ica, 0xc300_0001);
    chip.execute(Channel::Two, Area::Ica, 0x8108_0808);
    assert_eq!(chip.state().clut(193), 0x0008_0808);
}

#[test]
fn a_register_is_loaded_only_by_its_listed_channel() {
    let mut chip = Mcd212::new();
    chip.execute(Channel::Two, Area::Dca, 0xd800_000f);
    assert_eq!(chip.state().backdrop(), 0);
    chip.execute(Channel::One, Area::Dca, 0xd800_000f);
    assert_eq!(chip.state().backdrop(), 15);
    chip.execute(Channel::One, Area::Dca, 0xdc00_003f);
    chip.execute(Channel::One, Area::Dca, 0xdb00_0020);
    assert_eq!(chip.state().weights(), [0x20, 0]);
    chip.execute(Channel::Two, Area::Dca, 0xdc00_003f);
    assert_eq!(chip.state().weights(), [0x20, 0x3f]);
}

#[test]
fn reserved_codes_have_no_owner() {
    for code in [0xc5_u32, 0xc8, 0xcc, 0xdd, 0xff] {
        let write = RegisterWrite::decode(code << 24);
        assert!(matches!(write, RegisterWrite::Reserved { .. }), "{code:X}");
        assert!(!write.listed_for(Channel::One) && !write.listed_for(Channel::Two));
    }
}

#[test]
fn matte_fields_and_operations() {
    let matte = Matte::from_parameter(0x00d1_fd55);
    assert_eq!(
        (matte.op, matte.flag, matte.weight, matte.x),
        (0xd, true, 63, 0x155)
    );
    assert_eq!(
        matte.operation(),
        Some(MatteOp::FlagAndWeight {
            set: true,
            plane: Plane::A
        })
    );
    let defined: [u8; 9] = [0x0, 0x4, 0x6, 0x8, 0x9, 0xc, 0xd, 0xe, 0xf];
    for code in 0..16 {
        assert_eq!(MatteOp::from_code(code).is_some(), defined.contains(&code));
    }
}

#[test]
fn cursor_fields() {
    let control = CursorControl::from_parameter(0x00aa_800c);
    assert!(control.enable && !control.blink_type && control.cuw);
    assert_eq!(
        (control.on_period, control.off_period, control.color),
        (5, 2, 12)
    );
    assert_eq!(
        RegisterWrite::decode(0xcd11_7180),
        RegisterWrite::CursorPosition { x: 0x180, y: 0x117 }
    );
}

#[test]
fn interrupt_flags_clear_on_the_channel_2_status_read() {
    let mut chip = Mcd212::new();
    assert!(!chip.interrupt());
    chip.execute(Channel::One, Area::Ica, 0x6000_0000);
    chip.execute(Channel::Two, Area::Ica, 0x6000_0000);
    chip.flag_bus_error();
    assert!(chip.interrupt());
    assert_eq!(chip.read_status(Channel::One), 0);
    assert_eq!(chip.peek_status(Channel::Two), 0x07);
    assert_eq!(chip.read_status(Channel::Two), 0x07);
    assert_eq!(chip.read_status(Channel::Two), 0);
    assert!(!chip.interrupt());
}

#[test]
fn each_disable_bit_masks_its_own_interrupt() {
    let mut chip = Mcd212::new();
    chip.execute(Channel::One, Area::Ica, 0x6000_0000);
    chip.write_word(0x004f_ffe0, regs::CSR2W_DI2);
    assert!(chip.interrupt());
    chip.write_word(0x004f_fff0, regs::CSR1W_DI1);
    assert!(!chip.interrupt());
}

#[test]
fn boot_overlay_covers_four_word_reads_after_each_reset() {
    let mut chip = Mcd212::new();
    for _ in 0..2 {
        for _ in 0..4 {
            assert!(chip.boot_overlay());
            chip.count_boot_access();
        }
        assert!(!chip.boot_overlay());
        chip.count_boot_access();
        assert!(!chip.boot_overlay());
        chip.reset();
    }
}

#[test]
fn display_enable_gates_both_control_areas() {
    let mut chip = Mcd212::new();
    chip.write_word(0x004f_ffe2, regs::DCR_IC | regs::DCR_DC);
    assert!(!chip.ica_enabled(Channel::Two));
    chip.write_word(0x004f_fff2, regs::DCR_DE | regs::DCR_DC);
    assert!(chip.ica_enabled(Channel::Two) && chip.dca_enabled(Channel::Two));
    // DC without IC does not run the DCA.
    assert!(!chip.dca_enabled(Channel::One));
}

#[test]
fn coding_codes_per_plane() {
    assert_eq!(Coding::from_code(Plane::A, 1), Some(Coding::Clut8));
    assert_eq!(Coding::from_code(Plane::B, 1), Some(Coding::Rgb555));
    assert_eq!(Coding::from_code(Plane::A, 4), Some(Coding::Clut77));
    assert_eq!(Coding::from_code(Plane::B, 4), None);
    assert_eq!(Coding::from_code(Plane::B, 11), Some(Coding::Clut4));
    assert!(!Coding::Dyuv.uses_clut() && Coding::Clut4.uses_clut());
}

#[test]
fn transparency_codes() {
    let flags = [true, false];
    for key in [false, true] {
        for bit in [false, true] {
            // Codes 0 to 6, then 8 to 14, written out from the Green Book.
            let expected = [
                (0, true),
                (1, key),
                (2, bit),
                (3, true),
                (4, false),
                (5, true),
                (6, key),
                (8, false),
                (9, !key),
                (10, !bit),
                (11, false),
                (12, true),
                (13, !key),
                (14, true),
            ];
            for (code, transparent) in expected {
                let test = Transparency::from_code(code).expect("defined");
                assert_eq!(
                    test.is_transparent(Some(key), Some(bit), flags),
                    transparent,
                    "{code} {key} {bit}"
                );
            }
        }
    }
    assert_eq!(Transparency::from_code(7), None);
    assert_eq!(Transparency::from_code(15), None);
}

#[test]
fn a_missing_input_meets_no_transparency_test() {
    for code in [1, 2, 9, 10] {
        let test = Transparency::from_code(code).expect("defined");
        assert!(!test.is_transparent(None, None, [true; 2]), "{code}");
    }
    // The matte half of a combined test still works.
    let combined = Transparency::from_code(5).expect("defined");
    assert!(combined.is_transparent(None, None, [true, false]));
    assert!(!combined.is_transparent(None, None, [false, true]));
}

#[test]
fn colour_key_ignores_masked_and_unstored_bits() {
    assert!(coding::color_key(0x0010_2030, 0x0013_2333, 0));
    assert!(!coding::color_key(0x0010_2030, 0x0014_2030, 0));
    assert!(coding::color_key(0x0010_2030, 0x0014_2030, 0x0004_0000));
}

#[test]
fn dyuv_deltas_are_symmetric_modulo_256() {
    for code in 1..8_usize {
        let sum = coding::DYUV_DELTA[code].wrapping_add(coding::DYUV_DELTA[16 - code]);
        assert_eq!(sum, 0, "{code}");
    }
    assert_eq!(coding::dyuv_step(250, 3), 3);
    assert_eq!(coding::dyuv_step(0, 15), 255);
}

#[test]
fn yuv_conversion_limits_and_greys() {
    for y in [0, 16, 128, 235, 255] {
        assert_eq!(coding::yuv_to_rgb(y, 128, 128), [y; 3]);
    }
    // R: 100 + 351*10/256 = 113.7; G: 100 - 1790/256 = 93.0; B: 100. Floored.
    assert_eq!(coding::yuv_to_rgb(100, 128, 138), [113, 93, 100]);
    assert_eq!(coding::yuv_to_rgb(255, 255, 255), [255, 123, 255]);
    assert_eq!(coding::yuv_to_rgb(0, 0, 0), [0, 132, 0]);
    // The decoder drops the lowest bit.
    assert_eq!(coding::dyuv_to_rgb(100, 128, 138), [112, 92, 100]);
}

#[test]
fn weights_scale_around_the_black_level() {
    assert_eq!(coding::weigh(235, 0), 16);
    assert_eq!(coding::weigh(16, 63), 16);
    // (80 - 16) * 32 / 64 + 16.
    assert_eq!(coding::weigh(80, 32), 48);
    assert_eq!(coding::mix(48, 48), 80);
    assert_eq!(coding::mix(230, 230), 255);
}

#[test]
fn four_bit_colours_and_rgb555() {
    assert_eq!(coding::yrgb(0b0000), [16, 16, 16]);
    assert_eq!(coding::yrgb(0b1100), [230, 16, 16]);
    assert_eq!(coding::yrgb(0b0011), [16, 122, 122]);
    assert_eq!(coding::rgb555(0x8000 | 0x1f), (true, [0, 0, 0xf8]));
    assert_eq!(coding::rgb555(0x7c00), (false, [0xf8, 0, 0]));
    assert_eq!(coding::rgb555(0x03e0), (false, [0, 0xf8, 0]));
}

#[test]
fn run_length_codes() {
    assert_eq!(Run::from_rl7(0x35), Run::Single(0x35));
    assert_eq!(Run::from_rl7(0xb5), Run::Repeat(0x35));
    assert_eq!(RunLength::from_byte(0), RunLength::ToEndOfLine);
    assert_eq!(RunLength::from_byte(1), RunLength::Forbidden);
    assert_eq!(RunLength::from_byte(255), RunLength::Count(255));
}

#[test]
fn line_rates_match_the_datasheet() {
    // 30 MHz: exactly 15 625 lines per second.
    let (num, den) = CRYSTAL_30_HZ;
    assert_eq!(num, 15_625 * den * u64::from(RASTER_50.clk_per_line()));
    // The 60 Hz crystal prints as 30.2097 MHz, the line rate as 15 734.27 Hz.
    let (num, den) = CRYSTAL_30_60HZ_HZ;
    assert_eq!((num + den * 50) / (den * 100), 302_098);
    assert_eq!(num * 100 / (den * 1920), 1_573_426);
}

#[test]
fn field_lengths() {
    assert_eq!(RASTER_50.clk_per_field(), 312 * 1920);
    assert_eq!(RASTER_60.clk_per_field(), 262 * 1920);
    let interlaced = Raster {
        sm: true,
        ..RASTER_60
    };
    assert_eq!(interlaced.clk_per_field() * 2, 525 * 1920);
    let slow = Raster::from_registers(0, 0);
    assert_eq!(
        (slow.clk_per_line(), slow.active_normal_pixels()),
        (1792, 360)
    );
    assert_eq!(
        (slow.dca_instructions(), RASTER_50.dca_instructions()),
        (8, 16)
    );
}

#[test]
fn dram_slots_fill_the_period() {
    let mut clock = 0;
    for (slot, start) in SLOTS {
        assert_eq!(start, clock);
        clock += match slot {
            Slot::System => SYSTEM_SLOT_CLK,
            Slot::Channel1 | Slot::Channel2 => VIDEO_SLOT_CLK,
        };
    }
    assert_eq!(clock, SLOT_PERIOD_CLK);
}

#[test]
fn reset_keeps_the_display_state() {
    let mut chip = Mcd212::new();
    chip.execute(Channel::One, Area::Ica, 0xd800_0005);
    chip.write_word(0x004f_fff2, regs::DCR_DE);
    chip.reset();
    assert!(!chip.display_enabled());
    assert_eq!(chip.state().backdrop(), 5);
    assert_ne!(*chip.state(), Mcd212State::power_on());
}
