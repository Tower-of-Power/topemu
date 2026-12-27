// SPDX-License-Identifier: MPL-2.0
//! Single-step vectors for the SCU DSP, written from the instruction pages of
//! Sega's *SCU User's Manual*, document ST-097-R5-072694, §4.5.
//!
//! A vector has the printed page, the instruction word as the page's figure
//! draws it, what is set before the step, and every change the page
//! describes. The whole state is compared, so a change that the page does not
//! describe fails the vector. Where a page is silent the vector follows the
//! list of choices in the header of `exec.rs` (U-4832) and says so.

use top_scu::dsp::{DspState, Transfer, control};
use top_scu::exec::Event;

type Change = fn(&mut DspState);

struct Vector {
    page: u16,
    word: &'static str,
    before: Change,
    after: Change,
    event: Event,
}

const fn vector(page: u16, word: &'static str, before: Change, after: Change) -> Vector {
    Vector {
        page,
        word,
        before,
        after,
        event: Event::None,
    }
}

const fn transfer(page: u16, word: &'static str, before: Change, after: Change) -> Vector {
    Vector {
        page,
        word,
        before,
        after,
        event: Event::Transfer,
    }
}

/// The 32 digits of a figure. `x` marks a "don't care" field, as zero.
fn encode(figure: &str) -> u32 {
    let mut digits = 0;
    let word = figure
        .bytes()
        .filter(|byte| *byte != b' ')
        .fold(0, |word, digit| {
            digits += 1;
            word << 1 | u32::from(digit == b'1')
        });
    assert_eq!(digits, 32, "{figure}");
    word
}

/// Registers with values that tell them apart. Data RAM holds its own page
/// and word number, page 3 with the sign bit set.
fn base() -> DspState {
    let mut dsp = DspState::power_on();
    for (page, words) in (0_u32..).zip(dsp.data.iter_mut()) {
        for (at, word) in (0_u32..).zip(words) {
            *word = page << 8 | at | if page == 3 { 0x8000_0000 } else { 0 };
        }
    }
    dsp.ct = [0x10, 0x11, 0x12, 0x3F];
    dsp.rx = 7;
    dsp.ry = 0xFFFF_FFFB;
    dsp.p = 0x0000_1234_5678;
    dsp.ac = 0x1234_0000_0101;
    dsp.ra0 = 0x0010_0000;
    dsp.wa0 = 0x0020_0000;
    dsp.lop = 5;
    dsp.top = 0x40;
    dsp.flags = control::EXECUTE;
    dsp
}

fn check(vectors: &[Vector]) {
    for vector in vectors {
        let mut dsp = base();
        dsp.program[0] = encode(vector.word);
        (vector.before)(&mut dsp);
        let mut expected = dsp;
        expected.pc = 1;
        (vector.after)(&mut expected);
        let event = dsp.step();
        let name = (vector.page, vector.word);
        assert_eq!(event, vector.event, "p. {name:?}");
        assert_eq!(dsp, expected, "p. {name:?}");
    }
}

fn nothing(_: &mut DspState) {}

fn set(dsp: &mut DspState, flags: u32) {
    dsp.flags |= flags;
}

const S: u32 = control::S;
const Z: u32 = control::Z;
const C: u32 = control::C;
const V: u32 = control::V;
const T0: u32 = control::T0;

/// Every ALU vector also has `MOV ALU,A` (p. 114), which shows the result.
#[test]
#[allow(clippy::too_many_lines, reason = "one table, a vector per command")]
fn alu_commands() {
    check(&[
        // NOP: the flags stay.
        vector(
            93,
            "00 0000 0 00 000 0 10 000 00 0000 00000000",
            |d| set(d, S | C | V),
            nothing,
        ),
        // AND: C is 0. That V stays is read from its absence on the page.
        vector(
            94,
            "00 0001 0 00 000 0 10 000 00 0000 00000000",
            |d| {
                set(d, C | V);
                d.ac = 0x1234_F0F0_FF00;
                d.p = 0xFFFF_8000_0FF0;
            },
            |d| {
                d.ac = 0x1234_8000_0F00;
                d.flags = control::EXECUTE | S | V;
            },
        ),
        vector(
            95,
            "00 0010 0 00 000 0 10 000 00 0000 00000000",
            |d| {
                set(d, C | Z);
                d.ac = 0x1234_0000_FF00;
                d.p = 0xFFFF_0000_0FF0;
            },
            |d| {
                d.ac = 0x1234_0000_FFF0;
                d.flags = control::EXECUTE;
            },
        ),
        vector(
            96,
            "00 0011 0 00 000 0 10 000 00 0000 00000000",
            |d| {
                set(d, C);
                d.ac = 0x1234_5555_5555;
                d.p = 0xFFFF_5555_5555;
            },
            |d| {
                d.ac = 0x1234_0000_0000;
                d.flags = control::EXECUTE | Z;
            },
        ),
        vector(
            97,
            "00 0100 0 00 000 0 10 000 00 0000 00000000",
            |d| {
                d.ac = 0x1234_8000_0000;
                d.p = 0x0000_8000_0001;
            },
            |d| {
                d.ac = 0x1234_0000_0001;
                set(d, C | V);
            },
        ),
        vector(
            98,
            "00 0101 0 00 000 0 10 000 00 0000 00000000",
            |d| {
                set(d, V);
                d.ac = 0x1234_0000_0002;
                d.p = 3;
            },
            |d| {
                d.ac = 0x1234_FFFF_FFFF;
                // R-07 consensus (M5/Y3/F3): V latches until PPAF read.
                d.flags = control::EXECUTE | S | C | V;
            },
        ),
        // AD2 adds all 48 bits.
        vector(
            99,
            "00 0110 0 00 000 0 10 000 00 0000 00000000",
            |d| {
                d.ac = 0x7FFF_FFFF_FFFF;
                d.p = 0x0000_0000_0002;
            },
            |d| {
                d.ac = 0x8000_0000_0001;
                set(d, S | V);
            },
        ),
        // The shifts name S, Z and C only, so V stays.
        vector(
            100,
            "00 1000 0 00 000 0 10 000 00 0000 00000000",
            |d| {
                set(d, V);
                d.ac = 0x1234_8000_0003;
            },
            |d| {
                d.ac = 0x1234_C000_0001;
                set(d, S | C);
            },
        ),
        vector(
            101,
            "00 1001 0 00 000 0 10 000 00 0000 00000000",
            |d| d.ac = 0x1234_0000_0002,
            |d| d.ac = 0x1234_0000_0001,
        ),
        vector(
            102,
            "00 1010 0 00 000 0 10 000 00 0000 00000000",
            |d| d.ac = 0x1234_C000_0001,
            |d| {
                d.ac = 0x1234_8000_0002;
                set(d, S | C);
            },
        ),
        vector(
            103,
            "00 1011 0 00 000 0 10 000 00 0000 00000000",
            |d| d.ac = 0x1234_8000_0001,
            |d| {
                d.ac = 0x1234_0000_0003;
                set(d, C);
            },
        ),
        // RL8: C is bit 24 of the input.
        vector(
            104,
            "00 1111 0 00 000 0 10 000 00 0000 00000000",
            |d| d.ac = 0x1234_8100_0042,
            |d| {
                d.ac = 0x1234_0000_4281;
                set(d, C);
            },
        ),
    ]);
}

#[test]
fn x_bus_commands() {
    check(&[
        vector(
            106,
            "00 0000 0 00 000 0 00 000 00 0000 00000000",
            nothing,
            nothing,
        ),
        // MOV M1,X and MOV MC3,X; the counter has six bits and wraps.
        vector(
            107,
            "00 0000 1 00 001 0 00 000 00 0000 00000000",
            nothing,
            |d| d.rx = 0x0111,
        ),
        vector(
            107,
            "00 0000 1 00 111 0 00 000 00 0000 00000000",
            nothing,
            |d| {
                d.rx = 0x8000_033F;
                d.ct[3] = 0;
            },
        ),
        // MOV MUL,P: 7 times -5.
        vector(
            108,
            "00 0000 0 10 000 0 00 000 00 0000 00000000",
            nothing,
            |d| d.p = 0xFFFF_FFFF_FFDD,
        ),
        // MOV M3,P extends the sign into PH; MOV MC0,P clears PH.
        vector(
            109,
            "00 0000 0 11 011 0 00 000 00 0000 00000000",
            nothing,
            |d| d.p = 0xFFFF_8000_033F,
        ),
        vector(
            109,
            "00 0000 0 11 100 0 00 000 00 0000 00000000",
            |d| d.p = 0xFFFF_0000_0000,
            |d| {
                d.p = 0x10;
                d.ct[0] = 0x11;
            },
        ),
    ]);
}

#[test]
fn y_bus_commands() {
    check(&[
        vector(
            112,
            "00 0000 0 00 000 1 00 010 00 0000 00000000",
            nothing,
            |d| d.ry = 0x0212,
        ),
        vector(
            112,
            "00 0000 0 00 000 1 00 110 00 0000 00000000",
            nothing,
            |d| {
                d.ry = 0x0212;
                d.ct[2] = 0x13;
            },
        ),
        vector(
            113,
            "00 0000 0 00 000 0 01 000 00 0000 00000000",
            nothing,
            |d| d.ac = 0,
        ),
        vector(
            115,
            "00 0000 0 00 000 0 11 011 00 0000 00000000",
            nothing,
            |d| d.ac = 0xFFFF_8000_033F,
        ),
        vector(
            115,
            "00 0000 0 00 000 0 11 101 00 0000 00000000",
            nothing,
            |d| {
                d.ac = 0x0111;
                d.ct[1] = 0x12;
            },
        ),
    ]);
}

/// `MOV SImm,[d]` to every destination of the table on p. 118.
#[test]
fn d1_bus_immediate() {
    check(&[
        vector(
            118,
            "00 0000 0 00 000 0 00 000 01 0000 11111110",
            nothing,
            |d| {
                d.data[0][0x10] = 0xFFFF_FFFE;
                d.ct[0] = 0x11;
            },
        ),
        vector(
            118,
            "00 0000 0 00 000 0 00 000 01 0011 01111111",
            nothing,
            |d| {
                d.data[3][0x3F] = 0x7F;
                d.ct[3] = 0;
            },
        ),
        vector(
            118,
            "00 0000 0 00 000 0 00 000 01 0100 10000000",
            nothing,
            |d| {
                d.rx = 0xFFFF_FF80;
            },
        ),
        // The page does not say what PH becomes: choice of `exec.rs`.
        vector(
            118,
            "00 0000 0 00 000 0 00 000 01 0101 10000000",
            nothing,
            |d| {
                d.p = 0xFFFF_FFFF_FF80;
            },
        ),
        vector(
            118,
            "00 0000 0 00 000 0 00 000 01 0110 00100001",
            nothing,
            |d| {
                d.ra0 = 0x21;
            },
        ),
        vector(
            118,
            "00 0000 0 00 000 0 00 000 01 0111 00100010",
            nothing,
            |d| {
                d.wa0 = 0x22;
            },
        ),
        // The two codes marked "unused".
        vector(
            118,
            "00 0000 0 00 000 0 00 000 01 1000 00100010",
            nothing,
            nothing,
        ),
        vector(
            118,
            "00 0000 0 00 000 0 00 000 01 1001 00100010",
            nothing,
            nothing,
        ),
        vector(
            118,
            "00 0000 0 00 000 0 00 000 01 1010 11111111",
            nothing,
            |d| {
                d.lop = 0x0FFF;
            },
        ),
        vector(
            118,
            "00 0000 0 00 000 0 00 000 01 1011 10000001",
            nothing,
            |d| {
                d.top = 0x81;
            },
        ),
        vector(
            118,
            "00 0000 0 00 000 0 00 000 01 1100 00000101",
            nothing,
            |d| {
                d.ct[0] = 5;
            },
        ),
        vector(
            118,
            "00 0000 0 00 000 0 00 000 01 1111 00000110",
            nothing,
            |d| {
                d.ct[3] = 6;
            },
        ),
    ]);
}

/// `MOV [s],[d]`, p. 119.
#[test]
fn d1_bus_moves() {
    check(&[
        vector(
            117,
            "00 0000 0 00 000 0 00 000 00 0100 00000001",
            nothing,
            nothing,
        ),
        // M1 to RX, and MC2 to MC0.
        vector(
            119,
            "00 0000 0 00 000 0 00 000 11 0100 00000001",
            nothing,
            |d| {
                d.rx = 0x0111;
            },
        ),
        vector(
            119,
            "00 0000 0 00 000 0 00 000 11 0000 00000110",
            nothing,
            |d| {
                d.data[0][0x10] = 0x0212;
                d.ct[0] = 0x11;
                d.ct[2] = 0x13;
            },
        ),
        // ALL is bits 31 to 0 and ALH bits 47 to 16 of the ALU, here of AD2.
        vector(
            119,
            "00 0110 0 00 000 0 00 000 11 0110 00001001",
            |d| {
                d.ac = 0x1234_5678_9ABC;
                d.p = 1;
            },
            |d| d.ra0 = 0x5678_9ABD,
        ),
        vector(
            119,
            "00 0110 0 00 000 0 00 000 11 0111 00001010",
            |d| {
                d.ac = 0x1234_5678_9ABC;
                d.p = 1;
            },
            |d| d.wa0 = 0x1234_5678,
        ),
    ]);
}

/// All fields of one command work on the state before it (p. 91).
#[test]
fn parallel_fields() {
    check(&[vector(
        91,
        // AD2  MOV MC0,X  MOV MUL,P  MOV MC1,Y  MOV ALU,A  MOV ALL,MC2
        "00 0110 1 10 100 1 10 101 11 0010 00001001",
        |d| {
            d.ac = 0x64;
            d.p = 0x14;
        },
        |d| {
            d.rx = 0x0010;
            d.ry = 0x0111;
            d.p = 0xFFFF_FFFF_FFDD;
            d.ac = 0x78;
            d.data[2][0x12] = 0x78;
            d.ct = [0x11, 0x12, 0x13, 0x3F];
        },
    )]);
}

/// `MVI Imm,[d]`: 25 bits with sign, without a condition.
#[test]
fn load_immediate() {
    check(&[
        vector(121, "10 0001 0 1000000000000000000000001", nothing, |d| {
            d.data[1][0x11] = 0xFF00_0001;
            d.ct[1] = 0x12;
        }),
        vector(121, "10 0100 0 0111111111111111111111111", nothing, |d| {
            d.rx = 0x00FF_FFFF;
        }),
        vector(121, "10 0101 0 1111111111111111111111110", nothing, |d| {
            d.p = 0xFFFF_FFFF_FFFE;
        }),
        vector(121, "10 0110 0 0000000000000000000000011", nothing, |d| {
            d.ra0 = 3;
        }),
        vector(121, "10 0111 0 0000000000000000000000100", nothing, |d| {
            d.wa0 = 4;
        }),
        vector(121, "10 1010 0 0000000000000111111111111", nothing, |d| {
            d.lop = 0x0FFF;
        }),
        // To PC: TOP takes the address of the next command, which still runs.
        vector(121, "10 1100 0 0000000000000000010000000", nothing, |d| {
            d.top = 1;
            d.branch = true;
            d.branch_target = 0x80;
        }),
    ]);
}

/// Page of `MVI`, page of `JMP`, the condition bits, the flags with which it
/// holds and those with which it does not.
type Condition = (u16, u16, &'static str, &'static [u32], &'static [u32]);

/// The ten conditions of `MVI`, pp. 122 to 131, and of `JMP`, pp. 143 to
/// 152: both pages, the seven condition bits, flags that hold and flags that
/// do not.
const CONDITIONS: [Condition; 10] = [
    (122, 143, "1100001", &[Z, Z | S | C | T0], &[0, S | C | T0]),
    (123, 144, "1000001", &[0, S | C | T0], &[Z]),
    (124, 145, "1100010", &[S], &[0, Z | C | T0]),
    (125, 146, "1000010", &[0, Z | C | T0], &[S]),
    (126, 147, "1100100", &[C], &[0, Z | S | T0]),
    (127, 148, "1000100", &[0, Z | S | T0], &[C]),
    (128, 149, "1101000", &[T0], &[0, Z | S | C]),
    (129, 150, "1001000", &[0, Z | S | C], &[T0]),
    (130, 151, "1100011", &[Z, S, Z | S], &[0, C | T0]),
    (131, 152, "1000011", &[0, C | T0], &[Z, S, Z | S]),
];

/// Runs `figure` with each set of flags and gives the state before and after.
fn step_with(figure: &str, flags: u32) -> (DspState, DspState) {
    let mut dsp = base();
    dsp.program[0] = encode(figure);
    set(&mut dsp, flags);
    if flags & T0 != 0 {
        dsp.transfer.remaining = 1;
    }
    let mut expected = dsp;
    expected.pc = 1;
    assert_eq!(dsp.step(), Event::None);
    (dsp, expected)
}

#[test]
fn conditional_loads_and_jumps() {
    for (load_page, jump_page, bits, holds, fails) in CONDITIONS {
        // 19 bits with sign, here -2 to RX.
        let load = format!("10 0100 {bits} 1111111111111111110");
        let jump = format!("1101 00 {bits} 00000000000 10000010");
        for (flags, taken) in holds
            .iter()
            .map(|flags| (*flags, true))
            .chain(fails.iter().map(|flags| (*flags, false)))
        {
            let (dsp, mut expected) = step_with(&load, flags);
            if taken {
                expected.rx = 0xFFFF_FFFE;
            }
            assert_eq!(dsp, expected, "p. {load_page}, flags {flags:X}");
            let (dsp, mut expected) = step_with(&jump, flags);
            if taken {
                expected.branch = true;
                expected.branch_target = 0x82;
            }
            assert_eq!(dsp, expected, "p. {jump_page}, flags {flags:X}");
        }
    }
}

#[test]
#[allow(clippy::too_many_lines, reason = "one table, a vector per command")]
fn dma_commands() {
    check(&[
        // DMA32 D0,[M2],12
        transfer(
            133,
            "1100 xxxxxxxxxx 110 0 0 0 00 10 00001100",
            nothing,
            |d| {
                set(d, T0);
                d.transfer = Transfer {
                    address: 0x0010_0000,
                    add: 32,
                    hold: false,
                    to_bus: false,
                    ram: 2,
                    program_word: 0,
                    remaining: 12,
                };
            },
        ),
        // DMA2 [M1],D0,3
        transfer(
            134,
            "1100 xxxxxxxxxx 010 0 0 1 00 01 00000011",
            nothing,
            |d| {
                set(d, T0);
                d.transfer = Transfer {
                    address: 0x0020_0000,
                    add: 2,
                    hold: false,
                    to_bus: true,
                    ram: 1,
                    program_word: 0,
                    remaining: 3,
                };
            },
        ),
        // DMA1 D0,[PRG],[MC0]: the count is the word at CT0.
        transfer(
            135,
            "1100 xxxxxxxxxx 001 0 1 0 01 00 00000 100",
            nothing,
            |d| {
                set(d, T0);
                d.ct[0] = 0x11;
                d.transfer = Transfer {
                    address: 0x0010_0000,
                    add: 1,
                    hold: false,
                    to_bus: false,
                    ram: 4,
                    program_word: 0,
                    remaining: 0x10,
                };
            },
        ),
        // DMA64 [M3],D0,[M0]
        transfer(
            136,
            "1100 xxxxxxxxxx 111 0 1 1 00 11 00000 000",
            nothing,
            |d| {
                set(d, T0);
                d.transfer = Transfer {
                    address: 0x0020_0000,
                    add: 64,
                    hold: false,
                    to_bus: true,
                    ram: 3,
                    program_word: 0,
                    remaining: 0x10,
                };
            },
        ),
        // DMAH1 D0,[M0],1
        transfer(
            137,
            "1100 xxxxxxxxxx 001 1 0 0 00 00 00000001",
            nothing,
            |d| {
                set(d, T0);
                d.transfer = Transfer {
                    address: 0x0010_0000,
                    add: 1,
                    hold: true,
                    to_bus: false,
                    ram: 0,
                    program_word: 0,
                    remaining: 1,
                };
            },
        ),
        // DMAH0 [M0],D0,255
        transfer(
            138,
            "1100 xxxxxxxxxx 000 1 0 1 00 00 11111111",
            nothing,
            |d| {
                set(d, T0);
                d.transfer = Transfer {
                    address: 0x0020_0000,
                    add: 0,
                    hold: true,
                    to_bus: true,
                    ram: 0,
                    program_word: 0,
                    remaining: 255,
                };
            },
        ),
        // DMAH1 D0,[M1],[M1] and DMAH8 [M2],D0,[MC2]
        transfer(
            139,
            "1100 xxxxxxxxxx 001 1 1 0 00 01 00000 001",
            nothing,
            |d| {
                set(d, T0);
                d.transfer = Transfer {
                    address: 0x0010_0000,
                    add: 1,
                    hold: true,
                    to_bus: false,
                    ram: 1,
                    program_word: 0,
                    remaining: 0x11,
                };
            },
        ),
        transfer(
            140,
            "1100 xxxxxxxxxx 100 1 1 1 00 10 00000 110",
            nothing,
            |d| {
                set(d, T0);
                d.ct[2] = 0x13;
                d.transfer = Transfer {
                    address: 0x0020_0000,
                    add: 8,
                    hold: true,
                    to_bus: true,
                    ram: 2,
                    program_word: 0,
                    remaining: 0x12,
                };
            },
        ),
    ]);
}

#[test]
fn jump_loop_and_end_commands() {
    check(&[
        vector(142, "1101 00 0000000 00000000000 01000001", nothing, |d| {
            d.branch = true;
            d.branch_target = 0x41;
        }),
        vector(154, "1110 0 000000000000000000000000000", nothing, |d| {
            d.lop = 4;
            d.branch = true;
            d.branch_target = 0x40;
        }),
        vector(
            154,
            "1110 0 000000000000000000000000000",
            |d| d.lop = 0,
            // R-07 consensus (M6/Y4/F4): BTM decrements 0 to FFFh without branching.
            |d| d.lop = 0x0FFF,
        ),
        vector(155, "1110 1 000000000000000000000000000", nothing, |d| {
            d.repeat = true;
        }),
        vector(157, "1111 0 000000000000000000000000000", nothing, |d| {
            d.flags = 0;
        }),
        Vector {
            page: 158,
            word: "1111 1 000000000000000000000000000",
            before: nothing,
            after: |d| d.flags = control::E,
            event: Event::EndInterrupt,
        },
    ]);
}

/// "PC executes LOP+1 time" (p. 155), counted with `MOV MC0,X`.
#[test]
fn a_repeated_step_runs_once_more_than_the_count() {
    let mut dsp = base();
    dsp.program[0] = encode("1110 1 000000000000000000000000000");
    dsp.program[1] = encode("00 0000 1 00 100 0 00 000 00 0000 00000000");
    dsp.lop = 3;
    for _ in 0..5 {
        dsp.step();
    }
    assert_eq!((dsp.ct[0], dsp.pc, dsp.lop), (0x14, 2, 0));
}
