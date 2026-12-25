// SPDX-License-Identifier: MPL-2.0
//! Unit tests for the decode tables and the programming model.

extern crate std;

use crate::cond;
use crate::decode::{Mnemonic, decode};
use crate::ea::{Mode, Size};
use crate::exception::{Frame, Vector};
use crate::ext::{Displacement, Extension, Index, Indirect};
use crate::second::{
    AlternateMove, BitField, BoundsCheck, CompareAndSwap, ControlMove, FieldValue, GeneralRegister,
    LongArithmetic,
};
use crate::state::{CCR_C, CCR_N, CCR_V, CCR_Z, Cache, ControlRegister, Registers};

mod contract;
mod ea_calc;
mod opmap;
mod words;

fn check(cases: &[(u16, Mnemonic)]) {
    for &(op, expected) in cases {
        assert_eq!(decode(op), expected, "operation word {op:#06X}");
    }
}

#[test]
fn decode_line_0() {
    check(&[
        (0x003C, Mnemonic::OriToCcr),
        (0x007C, Mnemonic::OriToSr),
        (0x023C, Mnemonic::AndiToCcr),
        (0x0A7C, Mnemonic::EoriToSr),
        (0x0600, Mnemonic::Addi),
        (0x0C00, Mnemonic::Cmpi),
        (0x0800, Mnemonic::Btst),
        (0x08C0, Mnemonic::Bset),
        (0x0100, Mnemonic::Btst),
        (0x0108, Mnemonic::Movep),
        (0x06C0, Mnemonic::Rtm),
        (0x06D0, Mnemonic::Callm),
        (0x00D0, Mnemonic::Chk2Cmp2),
        (0x0AD0, Mnemonic::Cas),
        (0x0CFC, Mnemonic::Cas2),
        (0x0EFC, Mnemonic::Cas2),
        (0x0AFC, Mnemonic::Undefined),
        (0x0E10, Mnemonic::Moves),
    ]);
}

#[test]
fn decode_moves() {
    check(&[
        (0x1000, Mnemonic::Move),
        (0x1040, Mnemonic::Undefined),
        (0x2040, Mnemonic::Movea),
        (0x3040, Mnemonic::Movea),
        (0x2000, Mnemonic::Move),
        (0x7000, Mnemonic::Moveq),
        (0x7100, Mnemonic::Undefined),
    ]);
}

#[test]
fn decode_line_4() {
    check(&[
        (0x4E71, Mnemonic::Nop),
        (0x4E75, Mnemonic::Rts),
        (0x4E73, Mnemonic::Rte),
        (0x4E74, Mnemonic::Rtd),
        (0x4E7A, Mnemonic::Movec),
        (0x4E40, Mnemonic::Trap),
        (0x4E50, Mnemonic::Link),
        (0x4E58, Mnemonic::Unlk),
        (0x4E60, Mnemonic::MoveUsp),
        (0x4E90, Mnemonic::Jsr),
        (0x4ED0, Mnemonic::Jmp),
        (0x4AFC, Mnemonic::Illegal),
        (0x4AC0, Mnemonic::Tas),
        (0x4A80, Mnemonic::Tst),
        (0x49C0, Mnemonic::Extb),
        (0x41D0, Mnemonic::Lea),
        (0x4180, Mnemonic::Chk),
        (0x4100, Mnemonic::Chk),
        (0x4808, Mnemonic::LinkLong),
        (0x4840, Mnemonic::Swap),
        (0x4848, Mnemonic::Bkpt),
        (0x4850, Mnemonic::Pea),
        (0x4880, Mnemonic::Ext),
        (0x48C0, Mnemonic::Ext),
        (0x48E7, Mnemonic::MovemToMemory),
        (0x4CDF, Mnemonic::MovemToRegisters),
        (0x4C00, Mnemonic::MulLong),
        (0x4C40, Mnemonic::DivLong),
        (0x40C0, Mnemonic::MoveFromSr),
        (0x42C0, Mnemonic::MoveFromCcr),
        (0x44C0, Mnemonic::MoveToCcr),
        (0x46C0, Mnemonic::MoveToSr),
    ]);
}

#[test]
fn decode_lines_5_to_f() {
    check(&[
        (0x51C8, Mnemonic::Dbcc),
        (0x50FA, Mnemonic::Trapcc),
        (0x50C0, Mnemonic::Scc),
        (0x5080, Mnemonic::Addq),
        (0x5180, Mnemonic::Subq),
        (0x6000, Mnemonic::Bra),
        (0x6100, Mnemonic::Bsr),
        (0x6600, Mnemonic::Bcc),
        (0x80C0, Mnemonic::Divu),
        (0x81C0, Mnemonic::Divs),
        (0x8100, Mnemonic::Sbcd),
        (0x8140, Mnemonic::Pack),
        (0x8180, Mnemonic::Unpk),
        (0x8150, Mnemonic::Or),
        (0x90C0, Mnemonic::Suba),
        (0x9100, Mnemonic::Subx),
        (0x9110, Mnemonic::Sub),
        (0xA000, Mnemonic::LineA),
        (0xB0C0, Mnemonic::Cmpa),
        (0xB000, Mnemonic::Cmp),
        (0xB108, Mnemonic::Cmpm),
        (0xB100, Mnemonic::Eor),
        (0xC0C0, Mnemonic::Mulu),
        (0xC1C0, Mnemonic::Muls),
        (0xC100, Mnemonic::Abcd),
        (0xC140, Mnemonic::Exg),
        (0xC148, Mnemonic::Exg),
        (0xC188, Mnemonic::Exg),
        (0xC190, Mnemonic::And),
        (0xD1C0, Mnemonic::Adda),
        (0xD108, Mnemonic::Addx),
        (0xE8C0, Mnemonic::Bftst),
        (0xEFC0, Mnemonic::Bfins),
        (0xE0D0, Mnemonic::ShiftMemory),
        (0xE148, Mnemonic::ShiftRegister),
        (0xF200, Mnemonic::LineF),
    ]);
}

#[test]
fn second_words() {
    let register = |address, number| GeneralRegister { address, number };
    // MULS.L D1,D3:D2 and DIVUL.L D1,D3:D2.
    let words = [
        (0x2C03, true, true),
        (0x2803, true, false),
        (0x2403, false, true),
        (0x2003, false, false),
    ];
    for (word, signed, wide) in words {
        let expected = LongArithmetic {
            low: 2,
            high: 3,
            signed,
            wide,
        };
        assert_eq!(LongArithmetic::from_word(word), expected);
    }
    let bounds = |register, trap| BoundsCheck { register, trap };
    assert_eq!(
        BoundsCheck::from_word(0x9800),
        bounds(register(true, 1), true)
    );
    assert_eq!(
        BoundsCheck::from_word(0x5000),
        bounds(register(false, 5), false)
    );
    let moves = AlternateMove::from_word(0xF800);
    assert_eq!((moves.register, moves.to_memory), (register(true, 7), true));
    let control = ControlMove {
        register: register(false, 1),
        control: ControlRegister::Vbr,
    };
    assert_eq!(ControlMove::from_word(0x1801), Some(control));
    // The 68040 has a register at this code, the 68020 has not.
    assert_eq!(ControlMove::from_word(0x1003), None);
    let swap = CompareAndSwap {
        update: 5,
        compare: 2,
    };
    assert_eq!(CompareAndSwap::from_word(0x0142), swap);
}

#[test]
fn bit_field_words() {
    let field = |register, offset, width| BitField {
        register,
        offset,
        width,
    };
    let immediate = FieldValue::Immediate;
    let by_register = FieldValue::Register;
    assert_eq!(
        BitField::from_word(0x37C1),
        field(3, immediate(31), immediate(1))
    );
    assert_eq!(
        BitField::from_word(0x0000),
        field(0, immediate(0), immediate(32))
    );
    assert_eq!(
        BitField::from_word(0x7926),
        field(7, by_register(4), by_register(6))
    );
    // Only three bits of a register number count.
    assert_eq!(
        BitField::from_word(0x0FBF),
        field(0, by_register(6), by_register(7))
    );
}

#[test]
fn extension_words() {
    assert_eq!(
        Extension::decode(0xBE80),
        Some(Extension::Brief {
            index: Index {
                address: true,
                register: 3,
                long: true,
                scale: 3
            },
            displacement: -128
        })
    );
    assert_eq!(
        Extension::decode(0x0170),
        Some(Extension::Full {
            index: None,
            base_suppressed: false,
            base_displacement: Displacement::Long,
            indirect: Indirect::None
        })
    );
    let indirect = |word| match Extension::decode(word) {
        Some(Extension::Full { indirect, .. }) => Some(indirect),
        _ => None,
    };
    assert_eq!(
        indirect(0x0122),
        Some(Indirect::PreIndexed(Displacement::Word))
    );
    assert_eq!(
        indirect(0x0126),
        Some(Indirect::PostIndexed(Displacement::Word))
    );
    assert_eq!(
        indirect(0x0161),
        Some(Indirect::Unindexed(Displacement::Null))
    );
    for reserved in [0x0100, 0x0128, 0x0124, 0x0165] {
        assert_eq!(Extension::decode(reserved), None, "{reserved:#06X}");
    }
}

#[test]
fn condition_tests() {
    assert!(cond::test(0x0, 0));
    assert!(!cond::test(0x1, 0));
    assert!(cond::test(0x2, 0));
    assert!(!cond::test(0x2, CCR_C));
    assert!(cond::test(0x3, CCR_Z));
    assert!(!cond::test(0x6, CCR_Z));
    assert!(cond::test(0x7, CCR_Z));
    assert!(cond::test(0xC, CCR_N | CCR_V));
    assert!(cond::test(0xD, CCR_N));
    assert!(cond::test(0xE, 0));
    assert!(!cond::test(0xE, CCR_Z));
    assert!(cond::test(0xF, CCR_Z));
    assert!(!cond::test(0xF, 0));
}

#[test]
fn addressing_modes_and_sizes() {
    assert_eq!(Mode::decode(0x00), Some(Mode::DataRegister(0)));
    assert_eq!(Mode::decode(0x1F), Some(Mode::PostIncrement(7)));
    assert_eq!(Mode::decode(0x3A), Some(Mode::PcDisplacement));
    assert_eq!(Mode::decode(0x3C), Some(Mode::Immediate));
    assert_eq!(Mode::decode(0x3D), None);
    assert!(Mode::Immediate.is_data() && !Mode::Immediate.is_alterable());
    assert!(!Mode::AddressRegister(0).is_data() && Mode::AddressRegister(0).is_alterable());
    assert!(Mode::PostIncrement(0).is_memory() && !Mode::PostIncrement(0).is_control());
    assert!(Mode::PcIndexed.is_control() && !Mode::PcIndexed.is_alterable());
    assert!(Mode::PcIndexed.has_index_extension());
    assert_eq!(Size::from_field(3), None);
    assert_eq!(Size::from_move_field(1), Some(Size::Byte));
    assert_eq!(Size::from_move_field(3), Some(Size::Word));
    assert_eq!(Size::from_move_field(2), Some(Size::Long));
    assert_eq!(Size::from_move_field(0), None);
    assert_eq!(Size::Word.sign_bit(), 0x8000);
}

#[test]
fn status_register_switches_stacks() {
    let mut registers = Registers::reset();
    assert!(registers.supervisor());
    assert_eq!(registers.interrupt_mask(), 7);
    registers.a[7] = 0x1000;
    registers.usp = 0x2000;
    registers.set_sr(0x0000);
    assert_eq!((registers.a[7], registers.isp), (0x2000, 0x1000));
    registers.set_sr(0x3000);
    assert_eq!((registers.a[7], registers.usp), (0, 0x2000));
    registers.set_sr(0xFFFF);
    assert_eq!(registers.sr, 0xF71F);
    registers.set_ccr(0x00FF);
    assert_eq!(registers.sr, 0xF71F);
}

#[test]
fn instruction_cache_entries() {
    let mut cache = Cache::empty();
    assert_eq!(Cache::index(0x0012_3456), 0x15);
    assert_eq!(Cache::tag_of(0x0012_3456, true), 0x0100_1234);
    assert_eq!(cache.lookup(0x0012_3456, true), None);
    cache.fill(0x0012_3456, true, 0xDEAD_BEEF);
    assert_eq!(cache.lookup(0x0012_3454, true), Some(0xDEAD_BEEF));
    assert_eq!(cache.lookup(0x0012_3456, false), None);
    assert_eq!(cache.lookup(0x0013_3456, true), None);
    cache.clear_entry(0x56);
    assert_eq!(cache.lookup(0x0012_3456, true), None);
}

#[test]
fn exception_frames() {
    assert_eq!(
        Frame::InstructionAddress.format_word(Vector::ZERO_DIVIDE),
        0x2014
    );
    assert_eq!(Vector::autovector(3), Vector(27));
    assert_eq!(Vector::trap(15), Vector(47));
    assert_eq!(Frame::from_code(0xB), Some(Frame::LongBusFault));
    assert_eq!(Frame::LongBusFault.words(), 46);
    assert_eq!(Frame::from_code(0x3), None);
}
