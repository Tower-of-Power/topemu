// SPDX-License-Identifier: MPL-2.0
//! The cost table against rows of the manual.

use top_ppc::timing::Unit;
use top_ppc::{Insn, Op, cost, decode};

use super::{d, x};

#[test]
fn every_instruction_has_a_cost() {
    let mut without = Vec::new();
    for primary in 0..64_u32 {
        for extended in 0..1024 {
            let word = primary << 26 | extended << 1;
            let op = decode(word);
            match cost(op, Insn(word)) {
                Some(cost) => {
                    assert!(cost.latency >= 1 && cost.interval >= 1, "{op:?}");
                    assert!(cost.longest >= cost.latency, "{op:?}");
                    assert!(cost.interval <= cost.latency, "{op:?}");
                }
                None if op != Op::Illegal => without.push(op),
                None => {}
            }
        }
    }
    assert_eq!(without, [Op::Tlbia]);
}

#[test]
fn rows_of_the_manual() {
    let double = |extended: u32| 63 << 26 | extended << 1;
    for (word, unit, latency, longest, interval) in [
        (0x4800_0008, Unit::Branch, 1, 1, 1),
        (0x4400_0002, Unit::SystemRegister, 3, 3, 3),
        // The 603 adds in the integer unit only.
        (d(14, 3, 4, 0), Unit::Integer, 1, 1, 1),
        (x(11, 3, 4, 5), Unit::Integer, 2, 6, 2),
        (x(491, 3, 4, 5), Unit::Integer, 37, 37, 37),
        (double(18), Unit::FloatingPoint, 33, 33, 33),
        (double(25), Unit::FloatingPoint, 4, 4, 2),
        (double(21), Unit::FloatingPoint, 3, 3, 1),
        (d(32, 3, 4, 0), Unit::LoadStore, 2, 2, 1),
        // A store: two clocks each on the 603, one on the 603e.
        (d(36, 3, 4, 0), Unit::LoadStore, 2, 2, 2),
        (x(1014, 0, 4, 5), Unit::LoadStore, 10, 10, 10),
    ] {
        let cost = cost(decode(word), Insn(word)).expect("executed");
        let numbers = (cost.latency, cost.longest, cost.interval);
        assert_eq!((cost.unit, numbers), (unit, (latency, longest, interval)));
    }
    // lmw and stmw: a clock for each word on top.
    for (opcode, latency) in [(46, 2), (47, 1)] {
        let word = d(opcode, 20, 4, 0);
        let cost = cost(decode(word), Insn(word)).expect("executed");
        assert_eq!((cost.latency, cost.per_word), (latency, true));
    }
}

#[test]
fn register_moves_depend_on_the_register() {
    let field = |number: u32| (number & 31) << 16 | (number >> 5) << 11;
    // (extended opcode, register, clocks, serialises)
    for (extended, number, latency, serialises) in [
        (339, 8, 1, false),
        (339, 528, 3, true),
        (339, 543, 3, true),
        (467, 8, 2, false),
        (467, 1, 2, true),
        (467, 535, 2, true),
        (467, 536, 2, false),
        (467, 284, 1, false),
    ] {
        let word = x(extended, 3, 0, 0) | field(number);
        let cost = cost(decode(word), Insn(word)).expect("executed");
        assert_eq!(
            (cost.latency, cost.serialises),
            (latency, serialises),
            "{number}"
        );
    }
}
