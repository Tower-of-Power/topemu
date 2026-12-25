// SPDX-License-Identifier: MPL-2.0

use super::{BitOp, apply_memory, apply_register};
use crate::state::{CCR_C as C, CCR_N as N, CCR_V as V, CCR_X as X, CCR_Z as Z};

#[test]
fn register_bit_ops_match_all_positions_and_wrapping() {
    let preserved_cases = [0u16, X, N, V, C, X | N | V | C, Z, X | N | Z | V | C];
    let ops = [BitOp::Test, BitOp::Change, BitOp::Clear, BitOp::Set];
    for value in [0u32, 1, 0x8000_0000, 0x96a3_c87b, u32::MAX] {
        for bit in 0..64u32 {
            let mask = 1u32 << (bit % 32);
            let is_zero = value & mask == 0;
            for &ccr in &preserved_cases {
                let expected_ccr = if is_zero { ccr | Z } else { ccr & !Z };
                for op in ops {
                    let expected_value = match op {
                        BitOp::Test => value,
                        BitOp::Change => value ^ mask,
                        BitOp::Clear => value & !mask,
                        BitOp::Set => value | mask,
                    };
                    assert_eq!(
                        apply_register(op, value, bit, ccr),
                        (expected_value, expected_ccr),
                        "op={op:?} value={value:#010x} bit={bit} ccr={ccr:#06x}"
                    );
                }
            }
        }
    }
    assert_eq!(
        apply_register(BitOp::Test, 0x8000_0000, u32::MAX, Z),
        (0x8000_0000, 0)
    );
    assert_eq!(
        apply_register(BitOp::Set, 0, u32::MAX, X | N | V | C),
        (0x8000_0000, X | N | Z | V | C)
    );
}

#[test]
fn memory_bit_ops_mask_modulo_eight_and_preserve_other_flags() {
    let ops = [BitOp::Test, BitOp::Change, BitOp::Clear, BitOp::Set];
    let other = X | N | V | C;
    for value in [0u8, 0x01, 0x80, 0x5a, 0xff] {
        for bit in 0..32u32 {
            let mask = 1u8 << (bit % 8);
            let is_zero = value & mask == 0;
            for ccr in [other, other | Z] {
                let expected_ccr = if is_zero { ccr | Z } else { ccr & !Z };
                for op in ops {
                    let expected_value = match op {
                        BitOp::Test => value,
                        BitOp::Change => value ^ mask,
                        BitOp::Clear => value & !mask,
                        BitOp::Set => value | mask,
                    };
                    assert_eq!(
                        apply_memory(op, value, bit, ccr),
                        (expected_value, expected_ccr),
                        "op={op:?} value={value:#04x} bit={bit} ccr={ccr:#06x}"
                    );
                }
            }
        }
    }
    assert_eq!(apply_memory(BitOp::Change, 0x7f, u32::MAX, 0), (0xff, Z));
}
