// SPDX-License-Identifier: MPL-2.0
//! Module frames, including a cut in each split transfer.

use super::{C, Cpu, DATA, FC_USER_DATA, Memory, N, PROGRAM, Port, X, Z, run_to};
use crate::bus::{FC_USER_PROGRAM, Pipe};

#[test]
fn direct_call_stacks_the_complete_return_pc_and_leaves_arguments_in_place() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.d[3] = 0x9876_5432;
    cpu.registers.a[7] = 0x800;
    cpu.registers.set_ccr(X | Z);
    memory.write_long(0x7fc, 0xaaaa_aaaa);
    memory.write_long(0x800, 0xcafe_beef);
    memory.write_long(0x1104, 0x007e_0000); // Type zero ignores the access level.
    memory.write_long(0x1108, 0x2000);
    memory.write_long(0x110c, 0x1234_5678);
    memory.write_word(0x2000, 0x3000); // D3
    // CALLM #3,($100,PC). The displacement word is at $1004.
    let code = [0x06fa, 3, 0x100];
    let cycles = run_to(&mut cpu, &mut memory, &code, Port::Long, Some(0x2002), None);
    assert_eq!(
        cycles,
        [
            (0x1104, false, 4, PROGRAM),
            (0x1108, false, 4, PROGRAM),
            (0x2000, false, 2, PROGRAM),
            (0x110c, false, 4, PROGRAM),
            (0x7e8, true, 4, DATA),
            (0x7ec, true, 4, DATA),
            (0x7f0, true, 4, DATA),
            (0x7f4, true, 4, DATA),
            (0x7f8, true, 4, DATA),
        ]
    );
    assert_eq!(cpu.bus.pipe, Pipe::empty(0x2002));
    assert_eq!(cpu.registers.d[3], 0x1234_5678);
    assert_eq!(cpu.registers.a[7], 0x7e8);
    assert_eq!(cpu.registers.sr & 31, X | Z);
    assert_eq!(memory.read_long(0x7e8), u32::from(X | Z));
    assert_eq!(memory.read_word(0x7ec), 3);
    assert_eq!(memory.read_long(0x7f0), 0x1104);
    assert_eq!(memory.read_long(0x7f4), 0x1006);
    assert_eq!(memory.read_long(0x7f8), 0x9876_5432);
    assert_eq!(memory.read_long(0x7fc), 0xaaaa_aaaa);
    assert_eq!(memory.read_long(0x800), 0xcafe_beef);

    cpu.registers.set_ccr(N | C);
    let rtm = [0x06c3];
    let cycles = run_to(&mut cpu, &mut memory, &rtm, Port::Long, Some(0x1006), None);
    assert_eq!(
        cycles,
        [
            (0x7e8, false, 4, DATA),
            (0x7ec, false, 4, DATA),
            (0x7f4, false, 4, DATA),
            (0x7f8, false, 4, DATA),
        ]
    );
    assert_eq!(cpu.registers.a[7], 0x803);
    assert_eq!(cpu.registers.d[3], 0x9876_5432);
    assert_eq!(cpu.registers.sr, 0x2700 | X | Z);
}

#[test]
fn nested_calls_preserve_the_indirect_argument_pointer_and_a7_alias() {
    let mut cpu = Cpu::new(0x1002);
    let mut memory = Memory::new();
    cpu.registers.usp = 0x903;
    cpu.registers.set_sr(X | N);
    cpu.registers.a[1] = 0x201;
    // The EA base is also the module data register. Its new value
    // points at the descriptor of a second module.
    memory.write_long(0x201, 0x8000_0000);
    memory.write_long(0x205, 0x1500);
    memory.write_long(0x209, 0x301);
    memory.write_word(0x1500, 0x9000);
    memory.write_long(0x305, 0x1800);
    memory.write_long(0x309, 0xffff_ffff);
    memory.write_word(0x1800, 0xf000);
    let code = [0x06d1, 255];
    let cycles = run_to(&mut cpu, &mut memory, &code, Port::Byte, Some(0x1502), None);
    assert_eq!(cycles.len(), 14 + 24);
    for (address, _, size, space) in cycles {
        assert_eq!(size, 1);
        if (0x1500..0x1502).contains(&address) {
            assert_eq!(space, FC_USER_PROGRAM);
        } else {
            assert_eq!(space, FC_USER_DATA);
        }
    }
    assert_eq!(cpu.registers.a[1], 0x301);
    assert_eq!(cpu.registers.a[7], 0x8eb);
    assert_eq!(memory.read_word(0x8eb), 0x8000);
    assert_eq!(memory.read_long(0x8ff), 0x903);
    cpu.registers.set_ccr(C);
    let call = [0x06d1, 0];
    run_to(&mut cpu, &mut memory, &call, Port::Word, Some(0x1802), None);
    assert_eq!(cpu.registers.a[7], 0x8d3);
    assert_eq!(memory.read_long(0x8e3), 0x8eb);
    memory.write_long(0x8e3, 0xdead_beef); // RTM A7 must discard this value.
    cpu.registers.set_ccr(0);
    let rtm = [0x06cf];
    run_to(&mut cpu, &mut memory, &rtm, Port::Byte, Some(0x1506), None);
    assert_eq!(cpu.registers.a[7], 0x8eb);
    assert_eq!(cpu.registers.sr, C);
    let rtm = [0x06c9];
    run_to(&mut cpu, &mut memory, &rtm, Port::Byte, Some(0x1006), None);
    assert_eq!(cpu.registers.a[1], 0x201);
    assert_eq!(cpu.registers.a[7], 0xa02);
    assert_eq!(cpu.registers.sr, X | N);
}

#[test]
fn bad_options_types_and_absent_access_control_leave_the_caller_intact() {
    for header in [0x2000, 0x6000, 0xa000, 0x0200, 0x1000, 0x015a, 0x815a] {
        for (code, base) in [(&[0x06d0, 7][..], 0x300), (&[0x06c0], 0x800)] {
            let mut cpu = Cpu::new(0x1002);
            let mut memory = Memory::new();
            cpu.registers.a[0] = 0x300;
            cpu.registers.a[7] = 0x800;
            cpu.registers.d[0] = 0xfeed_face;
            cpu.registers.set_ccr(C);
            memory.write_word(base, header);
            memory.write_word(base + 2, Z);
            memory.write_long(base + 16, 0x1111_2222);
            memory.write_long(14 * 4, 0x2000);
            let cycles = run_to(&mut cpu, &mut memory, code, Port::Long, Some(0x2000), None);
            assert_eq!(cycles[0], (base, false, 4, DATA));
            let reads = if base == 0x800 && header & 0x100 != 0 {
                5
            } else {
                1
            };
            assert_eq!(cycles.len(), reads + 5);
            assert_eq!(cpu.registers.a[7], 0x7f8);
            assert_eq!(cpu.registers.d[0], 0xfeed_face);
            assert_eq!(memory.read_word(base), header);
            assert_eq!(memory.read_word(0x7f8), 0x2700 | C);
            assert_eq!(memory.read_long(0x7fa), 0x1002);
            assert_eq!(memory.read_word(0x7fe), 14 * 4);
        }
    }
}
