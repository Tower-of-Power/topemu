// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::execute::bench::{Bench, DATA};
use crate::regs::{CR0_ET, CR0_PE, VM};

/// `EM`, `MP`, `TS`; whether `WAIT` traps; whether an escape traps.
const COMBINATIONS: [(u32, bool, bool); 8] = [
    (0, false, false),
    (CR0_MP, false, false),
    (CR0_EM, false, true),
    (CR0_EM | CR0_MP, false, true),
    (CR0_TS, false, true),
    (CR0_TS | CR0_MP, true, true),
    (CR0_TS | CR0_EM, false, true),
    (CR0_TS | CR0_EM | CR0_MP, true, true),
];

fn check(code: &[u8], cr0: u32, trapped: bool) {
    let real = Bench::new(code);
    let protected = Bench::protected(code, 3);
    let mut virtual8086 = Bench::protected(code, 3);
    virtual8086.r.eflags |= VM;
    for mut b in [real, protected, virtual8086] {
        b.r.cr0 = b.r.cr0 & CR0_PE | cr0;
        let mut expected = b.r;
        if trapped {
            b.faults(Exception::CoprocessorNotAvailable);
        } else {
            b.done();
            expected.eip += code.len() as u32;
            assert_eq!(b.r, expected);
        }
        assert_eq!(b.ram.accesses, 0, "{code:x?} {cr0:x}");
    }
}

#[test]
fn every_control_combination() {
    for (bits, wait, escape) in COMBINATIONS {
        for extension in [0, CR0_ET] {
            let cr0 = bits | extension;
            check(&[0x9b], cr0, wait);
            for opcode in 0xd8..=0xdf {
                // Memory, also past the limit, and register forms.
                check(&[opcode, 0x06, 0x10, 0x00], cr0, escape);
                check(&[opcode, 0x3e, 0xff, 0xff], cr0, escape);
                check(&[opcode, 0xe3], cr0, escape);
            }
        }
    }
}

#[test]
fn a_trapped_status_read_leaves_the_board_alone() {
    for cr0 in [CR0_EM, CR0_TS] {
        let mut b = Bench::new(&[0xdf, 0xe0]);
        b.r.cr0 |= cr0;
        b.r.gpr[gpr::EAX] = 0x1234_5678;
        b.ram.operand_port = 0xffff;
        b.faults(Exception::CoprocessorNotAvailable);
        assert_eq!((b.r.gpr[gpr::EAX], b.ram.accesses), (0x1234_5678, 0));
    }
}

#[test]
fn a_program_that_looks_for_a_coprocessor_finds_none() {
    // FNINIT; FNSTSW [40h]; FNSTCW [42h]
    let mut b = Bench::new(&[0xdb, 0xe3, 0xdd, 0x3e, 0x40, 0, 0xd9, 0x3e, 0x42, 0]);
    b.poke(DATA, 0x40, 0x5a5a_5a5a, Width::Dword);
    for _ in 0..3 {
        b.done();
    }
    assert_eq!(b.peek(DATA, 0x40, Width::Dword), 0x5a5a_5a5a);

    // FNSTSW AX gives what the board puts on the operand port.
    b.code(&[0xdf, 0xe0]);
    b.r.gpr[gpr::EAX] = 0x1234_0000;
    b.ram.operand_port = 0xffff;
    b.done();
    assert_eq!(b.r.gpr[gpr::EAX], 0x1234_ffff);
    assert_eq!(b.ram.accesses, 1);
}

#[test]
fn lock_is_refused() {
    Bench::new(&[0xf0, 0x9b]).faults(Exception::InvalidOpcode);
    for opcode in 0xd8..=0xdf {
        let mut b = Bench::new(&[0xf0, opcode, 0x06, 0, 0]);
        b.r.cr0 |= CR0_EM;
        b.faults(Exception::InvalidOpcode);
    }
}
