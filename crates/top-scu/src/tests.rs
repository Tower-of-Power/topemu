// SPDX-License-Identifier: MPL-2.0
//! Values pinned against the SCU User's Manual (ST-097-R5-072694). Page
//! numbers are the printed ones.

use super::dsp::{
    ALoad, Alu, Condition, D1, D1Source, Destination, DmaCount, DmaRam, DspState, Instruction,
    PLoad, Ram, control, decode,
};
use super::*;

fn scu() -> Scu {
    Scu::new(Config { version: 4 })
}

/// Table 2.1, p. 27: (status bit, vector, level).
const TABLE_2_1: [(u32, u8, u8); 30] = [
    (0, 0x40, 0xF),
    (1, 0x41, 0xE),
    (2, 0x42, 0xD),
    (3, 0x43, 0xC),
    (4, 0x44, 0xB),
    (5, 0x45, 0xA),
    (6, 0x46, 0x9),
    (7, 0x47, 0x8),
    (8, 0x48, 0x8),
    (9, 0x49, 0x6),
    (10, 0x4A, 0x6),
    (11, 0x4B, 0x5),
    (12, 0x4C, 0x3),
    (13, 0x4D, 0x2),
    (16, 0x50, 0x7),
    (17, 0x51, 0x7),
    (18, 0x52, 0x7),
    (19, 0x53, 0x7),
    (20, 0x54, 0x4),
    (21, 0x55, 0x4),
    (22, 0x56, 0x4),
    (23, 0x57, 0x4),
    (24, 0x58, 0x1),
    (25, 0x59, 0x1),
    (26, 0x5A, 0x1),
    (27, 0x5B, 0x1),
    (28, 0x5C, 0x1),
    (29, 0x5D, 0x1),
    (30, 0x5E, 0x1),
    (31, 0x5F, 0x1),
];

#[test]
fn every_interrupt_source_has_the_manual_vector_and_level() {
    for (bit, vector, level) in TABLE_2_1 {
        let request = highest_request(1 << bit, 0);
        assert_eq!(
            request,
            Some(Request {
                level,
                vector,
                status_bit: 1 << bit
            })
        );
    }
}

#[test]
fn mask_register_hides_internal_sources_singly_and_external_ones_together() {
    for (bit, ..) in TABLE_2_1 {
        let mask = if bit < 16 { 1 << bit } else { IMS_EXTERNAL };
        assert_eq!(highest_request(1 << bit, mask), None);
        assert!(highest_request(1 << bit, !mask & IMS_MASK).is_some());
    }
}

#[test]
fn the_highest_level_wins() {
    let status = Source::SpriteDrawEnd.bit() | Source::Timer0.bit() | 1 << 16;
    let vector = highest_request(status, 0).map(|request| request.vector);
    assert_eq!(vector, Some(0x43));
    let vector = highest_request(status, Source::Timer0.bit()).map(|request| request.vector);
    assert_eq!(vector, Some(0x50));
}

#[test]
fn status_register_clears_on_zero_and_keeps_on_one() {
    let mut scu = scu();
    scu.raise(Source::VBlankIn);
    scu.raise(Source::Timer1);
    scu.raise_external(3);
    // Table 3.8, p. 59.
    scu.write(reg::IST, !Source::VBlankIn.bit());
    assert_eq!(scu.read(reg::IST), Some(Source::Timer1.bit() | 1 << 19));
}

#[test]
fn power_on_values_follow_the_register_figures() {
    let mut scu = scu();
    assert_eq!(scu.read(reg::DSTA), Some(0));
    let state = scu.state();
    for level in state.dma {
        assert_eq!((level.add, level.enable, level.mode), (0x101, 0, 7));
    }
    assert_eq!(state.mask, 0xBFFF);
    assert_eq!(state.status, 0);
    assert_eq!(scu.request(), None);
}

#[test]
fn write_only_registers_do_not_answer_reads() {
    let mut scu = scu();
    let readable: [u32; 15] = [
        0x00, 0x04, 0x08, 0x20, 0x24, 0x28, 0x40, 0x44, 0x48, 0x7C, 0x80, 0x8C, 0xA4, 0xA8, 0xC4,
    ];
    for offset in (0..0xD0).step_by(4) {
        let expected = readable.contains(&offset) || offset == reg::VER;
        assert_eq!(scu.read(offset).is_some(), expected, "offset {offset:02X}");
    }
    assert_eq!(scu.read(reg::VER), Some(4));
}

#[test]
fn dma_registers_keep_their_documented_bits() {
    let mut scu = scu();
    for level in 0..3 {
        let base = level * reg::LEVEL_STRIDE;
        for offset in (0..=reg::DNMD).step_by(4) {
            assert_eq!(scu.write(base + offset, 0xFFFF_FFFE), Effect::None);
        }
    }
    for (index, level) in scu.state().dma.iter().enumerate() {
        assert_eq!(level.read_address, 0x07FF_FFFE);
        assert_eq!(level.write_address, 0x07FF_FFFE);
        assert_eq!(level.count, if index == 0 { 0xF_FFFE } else { 0xFFE });
        assert_eq!(
            (level.add, level.enable, level.mode),
            (0x106, 0x100, 0x0101_0106)
        );
        assert!(level.indirect() && level.keeps_read_address() && level.keeps_write_address());
        assert_eq!(level.factor(), StartFactor::SpriteDrawEnd);
    }
}

#[test]
fn dma_write_add_follows_table_3_3() {
    let mut level = ScuState::power_on().dma[0];
    for (code, bytes) in [0, 2, 4, 8, 16, 32, 64, 128].into_iter().enumerate() {
        level.add = u32::try_from(code).unwrap_or(0);
        assert_eq!(level.write_add(), bytes);
        assert_eq!(level.read_add(), 0);
    }
    level.add = 0x100;
    assert_eq!(level.read_add(), 4);
}

#[test]
fn a_zero_count_is_the_maximum() {
    let level = ScuState::power_on().dma[0];
    assert_eq!(level.bytes(0), 0x10_0000);
    assert_eq!(level.bytes(1), 0x1000);
}

#[test]
fn the_start_bit_acts_only_with_factor_seven() {
    let mut scu = scu();
    scu.write(reg::DNR, 0x0200_0000);
    scu.write(reg::DNW, 0x05C0_0000);
    assert_eq!(scu.write(0x10, 0x101), Effect::DmaStart(0));
    assert_eq!(scu.write(0x30, 0x100), Effect::None);
    scu.write(0x54, 3);
    assert_eq!(scu.write(0x50, 0x101), Effect::None);
}

const NO_RAM: Ram = Ram {
    page: 0,
    increment: false,
};

#[test]
fn alu_codes_follow_the_command_pages() {
    // Pages 93..104.
    let codes = [
        (0b0000, Alu::Nop),
        (0b0001, Alu::And),
        (0b0010, Alu::Or),
        (0b0011, Alu::Xor),
        (0b0100, Alu::Add),
        (0b0101, Alu::Sub),
        (0b0110, Alu::Ad2),
        (0b1000, Alu::Sr),
        (0b1001, Alu::Rr),
        (0b1010, Alu::Sl),
        (0b1011, Alu::Rl),
        (0b1111, Alu::Rl8),
    ];
    for (code, expected) in codes {
        assert_eq!(
            decode(code << 26),
            Instruction::Operation {
                alu: expected,
                load_x: false,
                p: PLoad::None,
                x_source: NO_RAM,
                load_y: false,
                a: ALoad::None,
                y_source: NO_RAM,
                d1: D1::None,
            }
        );
    }
}

#[test]
fn operation_buses_decode_together() {
    // MOV MC2,X  MOV MUL,P  MOV M1,Y  MOV MC1... each field on its own bits.
    let word = 1 << 25 | 0b10 << 23 | 0b110 << 20 // p. 107, p. 108
        | 1 << 19 | 0b11 << 17 | 0b001 << 14 // p. 111, p. 115
        | 0b11 << 12 | 0xB << 8 | 0xA; // p. 119: ALH to TOP
    assert_eq!(
        decode(word),
        Instruction::Operation {
            alu: Alu::Nop,
            load_x: true,
            p: PLoad::Multiplier,
            x_source: Ram {
                page: 2,
                increment: true
            },
            load_y: true,
            a: ALoad::Source,
            y_source: Ram {
                page: 1,
                increment: false
            },
            d1: D1::Move {
                destination: Destination::Top,
                source: D1Source::AluHigh
            },
        }
    );
}

#[test]
fn d1_short_immediate_is_signed() {
    let Instruction::Operation { d1, .. } = decode(0b01 << 12 | 0xE << 8 | 0x80) else {
        panic!("class 00 is an operation");
    };
    assert_eq!(
        d1,
        D1::Immediate {
            destination: Destination::Ct(2),
            value: -128
        }
    );
}

#[test]
fn load_immediate_forms() {
    // Page 121: 25-bit signed, PC is destination 1100.
    assert_eq!(
        decode(0b10 << 30 | 0b1100 << 26 | 0x1FF_FFFF),
        Instruction::LoadImmediate {
            destination: Destination::Pc,
            condition: None,
            value: -1
        }
    );
    // Page 130: MVI Imm,[LOP],ZS carries 1 1 0 0 0 1 1 in bits 25..19.
    assert_eq!(
        decode(0b10 << 30 | 0b1010 << 26 | 0b110_0011 << 19 | 0x4_0000),
        Instruction::LoadImmediate {
            destination: Destination::Lop,
            condition: Some(Condition {
                flags: 0b0011,
                when_set: true
            }),
            value: -0x4_0000
        }
    );
}

#[test]
fn control_commands() {
    // Page 133: DMA D0,[M3],SImm with add 64.
    assert_eq!(
        decode(0b1100 << 28 | 0b111 << 15 | 3 << 8 | 0x40),
        Instruction::Dma {
            add: 7,
            hold: false,
            to_bus: false,
            ram: DmaRam::Page(3),
            count: DmaCount::Immediate(0x40)
        }
    );
    // Page 135: DMA D0,[PRG],[MC1].
    assert_eq!(
        decode(0b1100 << 28 | 1 << 15 | 1 << 13 | 4 << 8 | 0b101),
        Instruction::Dma {
            add: 1,
            hold: false,
            to_bus: false,
            ram: DmaRam::Program,
            count: DmaCount::Ram(Ram {
                page: 1,
                increment: true
            })
        }
    );
    // Pages 142 and 152.
    assert_eq!(
        decode(0b1101 << 28 | 0x12),
        Instruction::Jump {
            condition: None,
            address: 0x12
        }
    );
    assert_eq!(
        decode(0b1101 << 28 | 0b100_0011 << 19 | 0xFF),
        Instruction::Jump {
            condition: Some(Condition {
                flags: 0b0011,
                when_set: false
            }),
            address: 0xFF
        }
    );
    // Pages 154, 155, 157 and 158.
    assert_eq!(decode(0b1_1100 << 27), Instruction::LoopBottom);
    assert_eq!(decode(0b1_1101 << 27), Instruction::LoopSingle);
    assert_eq!(
        decode(0b1_1110 << 27),
        Instruction::End { interrupt: false }
    );
    assert_eq!(decode(0b1_1111 << 27), Instruction::End { interrupt: true });
    assert_eq!(decode(1 << 30), Instruction::Undefined(1 << 30));
}

#[test]
fn control_port_read_clears_overflow_and_end() {
    let mut dsp = DspState::power_on();
    dsp.flags = control::V | control::E | control::C;
    dsp.pc = 0x21;
    // Pages 51 and 52.
    assert_eq!(
        dsp.control_read(),
        control::V | control::E | control::C | 0x21
    );
    assert_eq!(dsp.control_read(), control::C | 0x21);
}

#[test]
fn control_port_conditions_on_the_execute_flag() {
    let mut dsp = DspState::power_on();
    dsp.control_write(control::PAUSE);
    assert!(!dsp.paused);
    // EP also bypasses EX when written while stopped, while LE still loads PC.
    dsp.control_write(control::PAUSE | control::EXECUTE | control::LOAD | 0x33);
    assert!(!dsp.executing() && !dsp.paused);
    assert_eq!(dsp.pc, 0x33);
    dsp.control_write(control::LOAD | control::EXECUTE | 0x10);
    assert!(dsp.executing());
    assert_eq!(dsp.pc, 0x10);
    dsp.control_write(control::LOAD | control::EXECUTE | control::PAUSE | 0x20);
    assert_eq!((dsp.pc, dsp.paused), (0x10, true));
    // Paused readback reports EX clear while keeping internal execution state.
    assert_eq!(dsp.control_read(), 0x10);
    assert!(dsp.executing() && dsp.paused);
    // EP wins over PR when both bits are written together.
    dsp.control_write(control::PAUSE | control::PAUSE_RELEASE);
    assert!(dsp.executing() && dsp.paused);
    // PR alone resumes without needing bit 16 set.
    dsp.control_write(control::PAUSE_RELEASE);
    assert!(dsp.executing() && !dsp.paused);
    assert_eq!(dsp.control_read(), control::EXECUTE | 0x10);
    // EP alone pauses without clearing internal execution state.
    dsp.control_write(control::PAUSE);
    assert!(dsp.executing() && dsp.paused);
    assert_eq!(dsp.control_read(), 0x10);
    dsp.control_write(control::EXECUTE | control::PAUSE_RELEASE);
    assert!(!dsp.paused);
    // Writing ES while running unpaused stops EX without arming a single step.
    dsp.control_write(control::STEP);
    assert!(!dsp.step && !dsp.executing());
    // Once stopped, ES arms a single step.
    dsp.control_write(control::STEP);
    assert!(dsp.step && !dsp.executing());
}

#[test]
fn running_ppd_and_pdd_accesses_are_blocked_while_pda_updates() {
    let mut scu = scu();
    scu.write(reg::PPAF, control::LOAD | 0x05);
    scu.write(reg::PPD, 0x1234_5678);
    scu.write(reg::PDA, 0x10);
    scu.write(reg::PDD, 0xCAFE_BABE);
    // Start executing at PC 0x20.
    scu.write(reg::PPAF, control::LOAD | control::EXECUTE | 0x20);
    assert!(scu.state().dsp.running());
    // PPD and PDD writes are ignored and pointers do not advance.
    scu.write(reg::PPD, 0xDEAD_BEEF);
    assert_eq!(scu.state().dsp.pc, 0x20);
    assert_eq!(scu.state().dsp.program[0x20], 0);
    // PDA still updates while running.
    scu.write(reg::PDA, 0x10);
    assert_eq!(scu.state().dsp.data_address, 0x10);
    scu.write(reg::PDD, 0x1111_2222);
    assert_eq!(scu.state().dsp.data[0][0x10], 0xCAFE_BABE);
    assert_eq!(scu.state().dsp.data_address, 0x10);
    // Running PDD reads return all ones without advancing PDA.
    assert_eq!(scu.read(reg::PDD), Some(u32::MAX));
    assert_eq!(scu.state().dsp.data_address, 0x10);
    // Once paused, EX reads clear and PPD/PDD access works again.
    scu.write(reg::PPAF, control::PAUSE);
    assert_eq!(scu.read(reg::PPAF), Some(0x20));
    assert_eq!(scu.read(reg::PDD), Some(0xCAFE_BABE));
    assert_eq!(scu.state().dsp.data_address, 0x11);
    scu.write(reg::PPD, 0xAAAA_5555);
    assert_eq!(scu.state().dsp.program[0x20], 0xAAAA_5555);
    assert_eq!(scu.state().dsp.pc, 0x21);
}

#[test]
fn ram_ports_advance() {
    let mut scu = scu();
    scu.write(reg::PPAF, control::LOAD | 0xFF);
    scu.write(reg::PPD, 0x1111_1111);
    scu.write(reg::PPD, 0x2222_2222);
    scu.write(reg::PDA, 0x7F);
    scu.write(reg::PDD, 0x3333_3333);
    scu.write(reg::PDD, 0x4444_4444);
    let dsp = &scu.state().dsp;
    assert_eq!(
        (dsp.program[255], dsp.program[0]),
        (0x1111_1111, 0x2222_2222)
    );
    assert_eq!(
        (dsp.data[1][63], dsp.data[2][0]),
        (0x3333_3333, 0x4444_4444)
    );
    scu.write(reg::PDA, 0x7F);
    assert_eq!(scu.read(reg::PDD), Some(0x3333_3333));
    assert_eq!(scu.read(reg::PDD), Some(0x4444_4444));
}

#[test]
fn scalars_round_trip_and_reject_absent_bits() {
    let mut source = scu();
    source.write(reg::T0C, 0x123);
    source.raise(Source::HBlankIn);
    let mut scalars = ScuState::power_on();
    source.save_scalars(&mut scalars);
    let mut copy = scu();
    copy.load_scalars(&scalars);
    assert_eq!(copy.state(), source.state());
    assert!(Scu::validate(&scalars, copy.config()).is_ok());
    scalars.mask = 0x4000;
    assert!(Scu::validate(&scalars, copy.config()).is_err());
}

#[test]
fn timer_0_counts_lines_from_v_blank_out() {
    let timer0 = Source::Timer0.bit();
    let mut chip = scu();
    chip.write(reg::T0C, 2);
    chip.write(reg::T1MD, 1);
    chip.v_blank_out();
    assert_eq!(chip.state().status, Source::VBlankOut.bit());
    chip.h_blank_in();
    assert_eq!(chip.state().status & timer0, 0);
    chip.h_blank_in();
    assert_ne!(chip.state().status & timer0, 0);
    // A compare value of 0 matches with V-blank-out itself.
    chip.write(reg::T0C, 0);
    chip.write(reg::IST, 0);
    chip.v_blank_out();
    assert_ne!(chip.state().status & timer0, 0);
}

#[test]
fn timer_1_counts_down_from_h_blank_in() {
    let timer1 = Source::Timer1.bit();
    let mut chip = scu();
    chip.write(reg::T1S, 100);
    chip.h_blank_in();
    assert_eq!(chip.state().timer1, 0, "the timers are off");
    chip.write(reg::T1MD, 1);
    chip.h_blank_in();
    chip.advance_timer1(99);
    assert_eq!(chip.state().status & timer1, 0);
    // It loads only when it is stopped.
    chip.h_blank_in();
    assert_eq!(chip.state().timer1, 1);
    chip.advance_timer1(1);
    assert_ne!(chip.state().status & timer1, 0);
    chip.write(reg::T1S, 0);
    chip.h_blank_in();
    assert_eq!(chip.state().timer1, 512);
}

#[test]
fn timer_1_can_be_limited_to_the_line_of_timer_0() {
    let mut chip = scu();
    chip.write(reg::T0C, 2);
    chip.write(reg::T1S, 10);
    chip.write(reg::T1MD, 0x101);
    chip.v_blank_out();
    for (line, expected) in [(1, false), (2, true), (3, false)] {
        chip.write(reg::IST, 0);
        chip.h_blank_in();
        chip.advance_timer1(10);
        let raised = chip.state().status & Source::Timer1.bit() != 0;
        assert_eq!(raised, expected, "line {line}");
    }
}

#[test]
fn an_a_bus_interrupt_waits_for_the_acknowledge_register() {
    let mut scu = scu();
    scu.write(reg::IMS, 0);
    scu.raise_external(0);
    assert_eq!(scu.request(), None, "AIACK is 0 at power-on");
    for (source, level) in [(0, 7), (4, 4), (8, 1)] {
        scu.raise_external(source);
        scu.write(reg::AIACK, 1);
        let request = scu.request();
        assert_eq!(request.map(|request| request.level), Some(level));
        assert_eq!(scu.acknowledge(), request);
        // Everything is masked until the handler writes the register.
        assert_eq!(scu.state().mask, IMS_MASK);
        scu.write(reg::IMS, 0);
        assert_eq!(scu.read(reg::AIACK), Some(0));
        // The next one stays pending; an internal source is not held back.
        scu.raise_external(15);
        assert_eq!(scu.request(), None);
        scu.raise(Source::SpriteDrawEnd);
        let internal = scu.acknowledge();
        assert_eq!(internal.map(|request| request.vector), Some(0x4D));
        scu.write(reg::IST, 0);
        scu.write(reg::IMS, 0);
    }
}

#[test]
fn a_bus_settings_keep_their_bits_and_reset() {
    let mut scu = scu();
    for offset in [reg::ASR0, reg::ASR1, reg::AREF, reg::RSEL, reg::AIACK] {
        scu.write(offset, 0xFFFF_FFFF);
    }
    let state = *scu.state();
    assert_eq!(state.abus_set, [0xFFFD_FFFD, 0xF00D_FFFD]);
    assert_eq!((state.abus_refresh, state.sdram_select), (0x1F, 1));
    assert_eq!(state.abus_ack, 1);
    scu.reset();
    assert_eq!(*scu.state(), ScuState::power_on());
    assert_eq!(
        (scu.state().abus_refresh, scu.state().sdram_select),
        (0x10, 0)
    );
}

#[test]
fn a_request_stays_on_the_pins_until_the_acknowledge() {
    let mut scu = scu();
    let vector = |request: Option<Request>| request.map(|request| request.vector);
    let valid = |scu: &Scu| Scu::validate(scu.state(), scu.config()).is_ok();
    scu.raise(Source::SpriteDrawEnd);
    assert_eq!(scu.request(), None);
    scu.write(reg::IMS, 0);
    assert_eq!(vector(scu.request()), Some(0x4D));
    assert_eq!(scu.read(reg::IST), Some(0));
    // Software masks it, clears it, and a higher level arrives.
    scu.write(reg::IMS, IMS_MASK);
    scu.write(reg::IST, 0);
    assert_eq!(vector(scu.request()), Some(0x4D));
    scu.write(reg::IMS, 0);
    scu.raise(Source::VBlankIn);
    assert_eq!(vector(scu.request()), Some(0x4D));
    assert!(valid(&scu));
    assert_eq!(vector(scu.acknowledge()), Some(0x4D));
    assert_eq!((scu.request(), scu.state().mask), (None, IMS_MASK));
    assert_eq!(scu.acknowledge(), None);
    assert!(valid(&scu));
    // The other one had to wait in the status register.
    assert_eq!(scu.read(reg::IST), Some(Source::VBlankIn.bit()));
    scu.write(reg::IMS, 0);
    assert_eq!(vector(scu.request()), Some(0x40));
}

#[test]
fn a_state_with_impossible_pins_is_refused() {
    let mut scu = scu();
    scu.write(reg::IMS, 0);
    let refused = |forge: fn(&mut ScuState)| {
        let mut state = *scu.state();
        forge(&mut state);
        Scu::validate(&state, scu.config()).is_err()
    };
    assert!(!refused(|state| state.presented = 0x4D));
    assert!(!refused(|state| state.presented = 0x5F));
    for forge in [
        |state: &mut ScuState| state.presented = 0x3F,
        |state: &mut ScuState| state.presented = 0x4E,
        |state: &mut ScuState| state.presented = 0x60,
        // Pending and not masked, but not on the pins.
        |state: &mut ScuState| state.status = 1,
    ] {
        assert!(refused(forge));
    }
}

#[test]
fn the_registered_layout_is_the_one_of_the_chip() {
    use top_state::{Pod, Xxh64};

    let mut hash = Xxh64::new(0);
    ScuState::describe(&mut hash);
    let tag = u32::from_be_bytes(Scu::CHUNK);
    let digest = hash.finish();
    let lock = include_str!("../../../schemas/saturn.lock");
    let mut row = lock
        .lines()
        .rfind(|line| line.starts_with("53414355 "))
        .unwrap()
        .split(' ');
    assert_eq!(u32::from_str_radix(row.next().unwrap(), 16), Ok(tag));
    assert_eq!(row.next().unwrap().parse(), Ok(Scu::VERSION));
    assert_eq!(u64::from_str_radix(row.next().unwrap(), 16), Ok(digest));
}

#[test]
fn peek_matches_read_without_clearing_flags_or_advancing_pda() {
    let mut scu = scu();
    scu.write(reg::DNR, 0x0200_0004);
    scu.write(reg::DNW, 0x05C0_0008);
    scu.write(reg::DNC, 0x100);
    scu.write(reg::AIACK, 1);
    scu.write(reg::RSEL, 1);
    scu.raise(Source::Timer0);
    scu.write(reg::PPAF, control::LOAD | 0x12);
    scu.write(reg::PDA, 0x05);
    scu.write(reg::PDD, 0xDEAD_BEEF);
    scu.write(reg::PDA, 0x05);
    scu.dsp_mut().flags |= control::V | control::E;

    let before = *scu.state();
    for offset in (0..0xD0).step_by(4) {
        let peeked = scu.peek(offset);
        if matches!(offset, reg::PPAF | reg::PDD) {
            assert!(peeked.is_some());
        } else {
            assert_eq!(peeked, scu.read(offset), "offset {offset:02X}");
        }
    }
    assert_eq!(
        scu.peek(reg::PPAF),
        Some(control::V | control::E | 0x12),
        "PPAF peek must preserve V and E"
    );
    assert_eq!(scu.peek(reg::PDD), Some(0xDEAD_BEEF));
    assert_eq!(*scu.state(), before);
    // Bus reads still clear V/E and advance PDA afterwards.
    assert_eq!(scu.read(reg::PPAF), Some(control::V | control::E | 0x12));
    assert_eq!(scu.peek(reg::PPAF), Some(0x12));
    assert_eq!(scu.read(reg::PDD), Some(0xDEAD_BEEF));
    assert_eq!(scu.state().dsp.data_address, 0x06);
}
