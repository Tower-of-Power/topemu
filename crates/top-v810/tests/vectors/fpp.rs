// SPDX-License-Identifier: MPL-2.0

use super::{Machine, START, Vector, check_vector, compare_cuts};
use top_v810::psw::*;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "keep the complete vector table with its assertions"
)]
fn fp_edge_cases_from_the_integer_rounding_contract() {
    // All values are literal binary32 encodings or integer words. Low
    // extension bits are intentionally set in every vector.
    for (selector, a, b, result, input_flags, flags, trap, fpu_clocks) in [
        (
            2,
            0xeeee_eeee,
            0x0100_0001,
            0x4b80_0000,
            CY | OV,
            FPR,
            None,
            6,
        ),
        (2, 0, 0x0100_0003, 0x4b80_0002, CY, FPR, None, 6),
        (2, 0, 0xfeff_fffd, 0xcb80_0002, OV, S | CY | FPR, None, 6),
        (2, 0, 0x8000_0000, 0xcf00_0000, Z | OV, S | CY, None, 6),
        (2, 0, 0, 0, FUD | OV, FUD | Z, None, 6),
        (3, 42, 0x3fc0_0000, 2, CY | OV, CY | FPR, None, 9),
        (3, 42, 0x4020_0000, 2, 0, FPR, None, 9),
        (3, 42, 0xbfc0_0000, 0xffff_fffe, CY, CY | S | FPR, None, 9),
        (3, 42, 0xc020_0000, 0xffff_fffe, 0, S | FPR, None, 9),
        (3, 42, 0xcf00_0000, 0x8000_0000, CY, CY | S, None, 9),
        (3, 42, 0x4eff_ffff, 0x7fff_ff80, OV, 0, None, 9),
        (
            3,
            42,
            0x4f00_0000,
            42,
            Z | OV,
            FIV | Z | OV,
            Some(0xff70),
            9,
        ),
        (3, 42, 0x0080_0000, 0, CY, CY | FPR | Z, None, 9),
        (11, 42, 0x3fc0_0000, 1, CY | OV, CY | FPR, None, 8),
        (11, 42, 0xbfc0_0000, u32::MAX, Z, S | FPR, None, 8),
        (
            11,
            42,
            0xcf00_0001,
            42,
            S | FRO,
            S | FRO | FIV,
            Some(0xff70),
            8,
        ),
        (
            4,
            0x3f80_0000,
            0x3380_0000,
            0x3f80_0000,
            S | OV,
            FPR,
            None,
            9,
        ),
        (4, 0x3f80_0001, 0x3380_0000, 0x3f80_0002, 0, FPR, None, 9),
        (4, 0x3f80_0000, 0x0080_0000, 0x3f80_0000, 0, FPR, None, 9),
        (
            4,
            0x8000_0000,
            0x8000_0000,
            0x8000_0000,
            CY | S | OV,
            Z,
            None,
            9,
        ),
        (4, 0x8000_0000, 0, 0, S, Z, None, 9),
        (5, 0x3f80_0000, 0x3f80_0000, 0, 0, Z, None, 12),
        (5, 0x8000_0000, 0, 0x8000_0000, 0, Z, None, 12),
        (5, 0x0080_0001, 0x0080_0000, 0, 0, FUD | FPR | Z, None, 12),
        (
            6,
            0x8080_0000,
            0x3f00_0000,
            0x8000_0000,
            CY | OV,
            FUD | FPR | Z,
            None,
            8,
        ),
        (6, 0x0080_0000, 0x3f80_0000, 0x0080_0000, FRO, FRO, None, 8),
        (
            6,
            0x7f00_0000,
            0x4000_0000,
            0x1f80_0000,
            CY,
            FOV,
            Some(0xff64),
            8,
        ),
        (
            6,
            0x7f7f_ffff,
            0x3f80_0001,
            0x1f80_0000,
            FUD,
            FUD | FOV | FPR,
            Some(0xff64),
            8,
        ),
        (6, 0x8000_0000, 0x4000_0000, 0x8000_0000, 0, Z, None, 8),
        (7, 0x3f80_0000, 0x4040_0000, 0x3eaa_aaab, 0, FPR, None, 44),
        (7, 0x4040_0000, 0x4000_0000, 0x3fc0_0000, FIV, FIV, None, 44),
        (7, 0x0080_0000, 0x4000_0000, 0, 0, FUD | FPR | Z, None, 44),
        (7, 0, 0xc000_0000, 0x8000_0000, 0, Z, None, 44),
        (
            7,
            0x7f80_0000,
            0,
            0x7f80_0000,
            CY | OV,
            FRO | CY | OV,
            Some(0xff60),
            44,
        ),
        (
            7,
            0x7f80_0001,
            0x8000_0000,
            0x7f80_0001,
            Z,
            FRO | Z,
            Some(0xff60),
            44,
        ),
        (
            7,
            0x8000_0000,
            0,
            0x8000_0000,
            FUD | S,
            FUD | FIV | S,
            Some(0xff70),
            44,
        ),
        (
            7,
            0x3f80_0000,
            0x8000_0000,
            0x3f80_0000,
            CY | S,
            FZD | CY | S,
            Some(0xff68),
            44,
        ),
        (7, 0x3f80_0000, 1, 0x3f80_0000, S, FRO | S, Some(0xff60), 44),
        (
            0,
            0x8000_0000,
            0,
            0x8000_0000,
            CY | OV | FUD,
            Z | FUD,
            None,
            7,
        ),
        (0, 0x0080_0000, 0x0080_0001, 0x0080_0000, Z, S | CY, None, 7),
        (0, 0xbf80_0000, 0xc000_0000, 0xbf80_0000, S | CY, 0, None, 7),
        (
            0,
            0x0080_0000,
            0x007f_ffff,
            0x0080_0000,
            CY,
            FRO | CY,
            Some(0xff60),
            7,
        ),
    ] {
        let machine = Machine::one(
            0x3e,
            1,
            2,
            Some((selector << 10) | 0x3ff),
            a,
            b,
            input_flags,
        );
        check_vector(
            machine.clone(),
            &Vector {
                next_pc: if trap.is_some() {
                    0xffff_ff60
                } else {
                    START + 6
                },
                psw: flags | if trap.is_some() { EP | ID } else { 0 },
                exception: trap,
                registers: &[(2, result)],
                clocks: Some(fpu_clocks + 2),
                beats: None,
            },
        );
        let result = compare_cuts(machine);
        if trap.is_some() {
            assert_eq!(result.cpu.system_register(0), START + 2);
            assert_eq!(result.cpu.system_register(1), flags);
        }
    }
}
