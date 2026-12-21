// SPDX-License-Identifier: MPL-2.0
use super::*;
use alloc::{
    format,
    string::{String, ToString},
};
use top_core::observe::{
    CLAIM_RASTER_LINE, Cause, Detail, KIND_LINE_START, ObservationFact, SOURCE_VDP,
};

// Independent printer for the generated grammar. Canonical decimal leaves
// and full parenthesization preserve the structure of the parsed tree.
fn canonical(expr: &Expression, i: usize) -> String {
    match expr.nodes[i].op {
        Op::Constant(n) => n.to_string(),
        Op::Binary(op, lhs, rhs) => {
            let symbol = match op {
                Binary::Sub => "-",
                Binary::Mul => "*",
                Binary::Xor => "^",
                Binary::Lt => "<",
                Binary::LogicalOr => "||",
                _ => panic!("unexpected generated operator {op:?}"),
            };
            format!(
                "({} {symbol} {})",
                canonical(expr, usize::from(lhs)),
                canonical(expr, usize::from(rhs))
            )
        }
        op => panic!("unexpected generated operand {op:?}"),
    }
}

#[test]
fn seeded_expression_trees_round_trip_through_source() {
    fn next(state: &mut u32) -> u32 {
        *state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *state
    }
    fn generate(seed: &mut u32, depth: u8) -> (String, i64) {
        let choice = next(seed);
        if depth == 0 || choice % 7 < 2 {
            let n = next(seed);
            return (
                match choice % 3 {
                    0 => format!("0b{n:b}"),
                    1 => format!("${n:x}"),
                    _ => n.to_string(),
                },
                i64::from(n),
            );
        }
        let (left, a) = generate(seed, depth - 1);
        let (right, b) = generate(seed, depth - 1);
        let (op, value) = match choice % 7 {
            2 => ("-", a.wrapping_sub(b)),
            3 => ("*", a.wrapping_mul(b)),
            4 => ("^", a ^ b),
            5 => ("<", i64::from(a < b)),
            _ => ("||", i64::from(a != 0 || b != 0)),
        };
        (format!("({left} {op} {right})"), value)
    }
    let fact = ObservationFact::new(
        CLAIM_RASTER_LINE,
        KIND_LINE_START,
        SOURCE_VDP,
        SOURCE_VDP,
        top_core::Time::md(0),
        Cause::Device,
        Detail::Unavailable,
    );
    let ctx = Context::Event {
        fact: &fact,
        field: None,
        operands: EventOperands::default(),
    };
    let mut seed = 0xc0_ffee;
    for _ in 0..1500 {
        let (text, expected) = generate(&mut seed, 5);
        let parsed = Expression::compile(&text).unwrap();
        assert_eq!(parsed.evaluate(&ctx), Ok(expected), "{text}");
        let rendered = canonical(&parsed, parsed.nodes.len() - 1);
        let reparsed = Expression::compile(&rendered).unwrap();
        assert_eq!(canonical(&reparsed, reparsed.nodes.len() - 1), rendered);
        assert_eq!(reparsed.evaluate(&ctx), Ok(expected));
        let broken = format!("{text} +");
        assert_eq!(
            Expression::compile(&broken).unwrap_err().offset,
            broken.len()
        );
    }
}

#[test]
fn a7800_inspection_uses_captured_device_and_position_operands() {
    struct View;

    impl top_bus::a7800::A7800Probe for View {
        fn byte(&self, device: top_bus::a7800::A7800Device, address: u32) -> Option<u8> {
            (device == top_bus::a7800::A7800Device::Maria && address == 2).then_some(0x35)
        }

        fn beam(&self) -> Option<(u16, u16)> {
            Some((5, 6))
        }

        fn zone(&self) -> Option<u16> {
            None
        }
    }

    let context = Context::A7800(&View);
    let partial =
        Expression::compile_for("peek8(maria, 2) + beam_x + beam_y", Selector::A7800, None)
            .unwrap();
    assert_eq!(partial.evaluate(&context), Ok(64));
    let unavailable = Expression::compile_for("zone", Selector::A7800, None).unwrap();
    assert_eq!(
        unavailable.evaluate(&context).unwrap_err().reason,
        Unavailable::NotCaptured
    );
}
