// SPDX-License-Identifier: MPL-2.0
//! Position of every field of the second words and of the index extension
//! words. Each test reads all 65 536 words, writes the fields back at the
//! places the *M68000 Family Programmer's Reference Manual* draws them, and
//! compares: a field that moves in the decoder breaks the test.

use crate::ext::{Displacement, Extension, Index, Indirect};
use crate::second::{
    AlternateMove, BitField, BoundsCheck, CompareAndSwap, ControlMove, FieldValue, GeneralRegister,
    LongArithmetic, module_arguments,
};
use crate::state::ControlRegister;

fn flag(set: bool, bit: u16) -> u16 {
    u16::from(set) << bit
}

/// Bits 15 (`A/D`) and 14 to 12 (register).
fn general(register: GeneralRegister) -> u16 {
    flag(register.address, 15) | (u16::from(register.number) << 12)
}

#[test]
fn long_multiply_and_divide() {
    for word in 0..=u16::MAX {
        let fields = LongArithmetic::from_word(word);
        let drawn = (u16::from(fields.low) << 12)
            | flag(fields.signed, 11)
            | flag(fields.wide, 10)
            | u16::from(fields.high);
        assert_eq!(drawn, word & 0x7C07, "{word:#06X}");
    }
}

#[test]
fn bounds_and_alternate_moves() {
    for word in 0..=u16::MAX {
        let bounds = BoundsCheck::from_word(word);
        let drawn = general(bounds.register) | flag(bounds.trap, 11);
        assert_eq!(drawn, word & 0xF800, "{word:#06X}");
        let moves = AlternateMove::from_word(word);
        let drawn = general(moves.register) | flag(moves.to_memory, 11);
        assert_eq!(drawn, word & 0xF800, "{word:#06X}");
    }
}

#[test]
fn control_registers() {
    let codes = [
        (0x000, ControlRegister::Sfc),
        (0x001, ControlRegister::Dfc),
        (0x002, ControlRegister::Cacr),
        (0x800, ControlRegister::Usp),
        (0x801, ControlRegister::Vbr),
        (0x802, ControlRegister::Caar),
        (0x803, ControlRegister::Msp),
        (0x804, ControlRegister::Isp),
    ];
    for word in 0..=u16::MAX {
        let named = codes.iter().find(|(code, _)| *code == word & 0x0FFF);
        let decoded = ControlMove::from_word(word);
        assert_eq!(
            decoded.map(|fields| fields.control),
            named.map(|(_, register)| *register),
            "{word:#06X}"
        );
        if let Some(fields) = decoded {
            assert_eq!(general(fields.register), word & 0xF000, "{word:#06X}");
        }
    }
}

#[test]
fn compare_and_swap_and_module_calls() {
    for word in 0..=u16::MAX {
        let swap = CompareAndSwap::from_word(word);
        let drawn = (u16::from(swap.update) << 6) | u16::from(swap.compare);
        assert_eq!(drawn, word & 0x01C7, "{word:#06X}");
        // The address register of a CAS2 word.
        assert_eq!(general(GeneralRegister::from_word(word)), word & 0xF000);
        assert_eq!(u16::from(module_arguments(word)), word & 0x00FF);
    }
}

#[test]
fn bit_fields() {
    for word in 0..=u16::MAX {
        let fields = BitField::from_word(word);
        let mut mask = 0x7820;
        let offset = match fields.offset {
            FieldValue::Immediate(value) => {
                mask |= 0x07C0;
                u16::from(value) << 6
            }
            FieldValue::Register(number) => {
                mask |= 0x01C0;
                0x0800 | (u16::from(number) << 6)
            }
        };
        let width = match fields.width {
            FieldValue::Immediate(value) => {
                assert!((1..=32).contains(&value));
                mask |= 0x001F;
                u16::from(value) & 0x1F
            }
            FieldValue::Register(number) => {
                mask |= 0x0007;
                0x0020 | u16::from(number)
            }
        };
        let drawn = (u16::from(fields.register) << 12) | offset | width;
        assert_eq!(drawn, word & mask, "{word:#06X}");
    }
}

/// Bits 15 to 9 of an index extension word.
fn drawn_index(index: Index) -> u16 {
    flag(index.address, 15)
        | (u16::from(index.register) << 12)
        | flag(index.long, 11)
        | (u16::from(index.scale) << 9)
}

#[test]
fn index_extension_words() {
    use Displacement::{Long, Null, Word};
    // Table 2-2, by index suppression and I/IS.
    let actions = [
        [
            Some(Indirect::None),
            Some(Indirect::PreIndexed(Null)),
            Some(Indirect::PreIndexed(Word)),
            Some(Indirect::PreIndexed(Long)),
            None,
            Some(Indirect::PostIndexed(Null)),
            Some(Indirect::PostIndexed(Word)),
            Some(Indirect::PostIndexed(Long)),
        ],
        [
            Some(Indirect::None),
            Some(Indirect::Unindexed(Null)),
            Some(Indirect::Unindexed(Word)),
            Some(Indirect::Unindexed(Long)),
            None,
            None,
            None,
            None,
        ],
    ];
    let sizes = [None, Some(Null), Some(Word), Some(Long)];
    for word in 0..=u16::MAX {
        let decoded = Extension::decode(word);
        if word & 0x0100 == 0 {
            let Some(Extension::Brief {
                index,
                displacement,
            }) = decoded
            else {
                panic!("{word:#06X} is a brief word");
            };
            let [low] = displacement.to_be_bytes();
            assert_eq!(
                drawn_index(index) | u16::from(low),
                word & 0xFEFF,
                "{word:#06X}"
            );
            continue;
        }
        let suppressed = word & 0x0040 != 0;
        let action = actions[usize::from(suppressed)][usize::from(word & 7)];
        let size = sizes[usize::from((word >> 4) & 3)];
        let (Some(action), Some(size), 0) = (action, size, word & 0x0008) else {
            assert_eq!(decoded, None, "{word:#06X} is reserved");
            continue;
        };
        let Some(Extension::Full {
            index,
            base_suppressed,
            base_displacement,
            indirect,
        }) = decoded
        else {
            panic!("{word:#06X} is a full word");
        };
        assert_eq!(index.is_none(), suppressed, "{word:#06X}");
        if let Some(index) = index {
            assert_eq!(drawn_index(index), word & 0xFE00, "{word:#06X}");
        }
        assert_eq!(base_suppressed, word & 0x0080 != 0, "{word:#06X}");
        assert_eq!(base_displacement, size, "{word:#06X}");
        assert_eq!(indirect, action, "{word:#06X}");
    }
}
