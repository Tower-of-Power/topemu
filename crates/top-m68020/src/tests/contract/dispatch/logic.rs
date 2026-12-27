// SPDX-License-Identifier: MPL-2.0
//! Fetched logic, shifts and rotates. The harness delays grants and
//! round-trips the saved CPU at every clock, including split accesses.

use super::{C, Cpu, DATA, FC_USER_DATA, Memory, N, PROGRAM, Port, V, X, Z, program, run_to};
use crate::ea::Size;
use crate::kernel::logic;
use crate::state::{SR_S, SR_T1};

#[test]
fn logical_register_forms_select_the_destination_and_replace_only_sized_bits() {
    for (code, before, result, flags) in [
        (&[0xc405][..], 0xffff_00f0, 0xffff_0000, X | Z), // AND.B D5,D2
        (&[0x8445][..], 0x1234_8000, 0x1234_8f0f, X | N), // OR.W D5,D2
        (&[0xbb82][..], 0x8012_0f0f, 0, X | Z),           // EOR.L D5,D2
        (&[0xb502][..], 0xabcd_ffff, 0xabcd_ff00, X | Z), // EOR.B D2,D2
        (&[0x4602][..], 0x1234_5600, 0x1234_56ff, X | N), // NOT.B D2
        (&[0x0202, 0xab0f][..], 0x1234_56ff, 0x1234_560f, X),
        (&[0x0042, 0x8001][..], 0x1234_0020, 0x1234_8021, X | N),
        (&[0x0a82, 0xffff, 0x5555][..], 0xaaaa_5555, 0x5555_0000, X),
        // Ordinary AND and OR can themselves have immediate source EAs.
        (&[0xc4bc, 0x8000, 0x0001][..], u32::MAX, 0x8000_0001, X | N),
        (&[0x843c, 0xab80][..], 0xface_0012, 0xface_0092, X | N),
    ] {
        let mut cpu = Cpu::new(0x1002);
        cpu.registers.d[2] = before;
        cpu.registers.d[5] = 0x8012_0f0f;
        cpu.registers.set_ccr(X | N | Z | V | C);
        assert!(program(&mut cpu, &mut Memory::new(), code, Port::Word).is_empty());
        assert_eq!(cpu.registers.d[2], result, "{code:x?}");
        assert_eq!(cpu.registers.d[5], 0x8012_0f0f);
        assert_eq!(cpu.registers.sr, 0x2700 | flags, "{code:x?}");
    }
}

#[test]
fn all_zero_ori_prefix_retires_and_updates_the_ccr() {
    let mut cpu = Cpu::new(0);
    cpu.registers.d[0] = 0x1234_5600;
    cpu.registers.set_ccr(N | V | C);
    // ORI.B #0,D0 then SEQ D1, starting at address zero.
    let code = [0, 0, 0x57c1];
    assert!(program(&mut cpu, &mut Memory::new(), &code, Port::Byte).is_empty());
    assert_eq!(cpu.registers.d[..2], [0x1234_5600, 0xff]);
    assert_eq!(cpu.registers.sr, 0x2700 | Z);
}

#[test]
fn logical_sources_use_program_and_data_space_without_writing_back() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[3] = 0x200;
    cpu.registers.d[2] = 0x0010_0100;
    memory.write_long(0x1022, 0x8000_00ff);
    memory.write_word(0x200, 0x00f0);
    // OR.L (32,PC),D2 then AND.W (A3)+,D2.
    let code = [0x84ba, 32, 0xc45b];
    let cycles = program(&mut cpu, &mut memory, &code, Port::Word);
    assert_eq!(
        cycles,
        [
            (0x1022, false, 2, PROGRAM),
            (0x1024, false, 2, PROGRAM),
            (0x200, false, 2, DATA),
        ]
    );
    assert_eq!(cpu.registers.d[2], 0x8010_00f0);
    assert_eq!(cpu.registers.a[3], 0x202);
    assert_eq!(cpu.registers.sr, 0x2700);
}

#[test]
fn logical_memory_destinations_read_and_write_the_same_bytes_once() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[0] = 0x200;
    cpu.registers.d[3] = 0x8070_550f;
    cpu.registers.set_ccr(X | C | V);
    memory.write_long(0x200, 0xf0f0_f0f0);
    memory.write_word(0x204, 0x8001);
    memory.bytes[0x206] = 0x30;
    let code = [
        0xc798, // AND.L D3,(A0)+
        0x8758, // OR.W D3,(A0)+
        0xb718, // EOR.B D3,(A0)+
        0x4620, // NOT.B -(A0)
    ];
    let cycles = program(&mut cpu, &mut memory, &code, Port::Long);
    let expected = [(0x200, 4), (0x204, 2), (0x206, 1), (0x206, 1)]
        .map(|(at, size)| [(at, false, size, DATA), (at, true, size, DATA)]);
    assert_eq!(cycles, expected.as_flattened());
    assert_eq!(cpu.registers.a[0], 0x206);
    assert_eq!(cpu.registers.d[3], 0x8070_550f);
    assert_eq!(memory.read_long(0x200), 0x8070_5000);
    assert_eq!(memory.read_word(0x204), 0xd50f);
    assert_eq!(memory.bytes[0x206], 0xc0);
    assert_eq!(cpu.registers.sr & 31, X | N);
}

#[test]
fn immediate_logic_steps_the_user_stack_once_per_byte() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.usp = 0x200;
    cpu.registers.set_sr(X | V | C);
    memory.bytes[0x200..0x202].copy_from_slice(&[0x73, 0xaa]);
    // ANDI.B #$0f,(A7)+ then ORI.B #$80,-(A7).
    let code = [0x021f, 0xff0f, 0x0027, 0xab80];
    let cycles = program(&mut cpu, &mut memory, &code, Port::Long);
    assert_eq!(
        cycles,
        [false, true, false, true].map(|write| (0x200, write, 1, FC_USER_DATA))
    );
    assert_eq!(&memory.bytes[0x200..0x202], &[0x83, 0xaa]);
    assert_eq!(cpu.registers.a[7], 0x200);
    assert_eq!(cpu.registers.sr, X | N);
}

#[test]
fn eori_long_keeps_both_immediate_words_across_indirection_and_split_cycles() {
    let mut cpu = Cpu::new(0x1002);
    let mut memory = Memory::new();
    cpu.registers.a[0] = 0x200;
    memory.write_long(0x210, 0x300);
    memory.write_long(0x303, 0x1234_5678);
    // EORI.L #$a5a55a5a,([16.L,A0],3.L)
    let code = [0x0ab0, 0xa5a5, 0x5a5a, 0x0173, 0, 16, 0, 3];
    let cycles = program(&mut cpu, &mut memory, &code, Port::Long);
    assert_eq!(
        cycles,
        [
            (0x210, false, 4, DATA),
            (0x303, false, 1, DATA),
            (0x304, false, 3, DATA),
            (0x303, true, 1, DATA),
            (0x304, true, 3, DATA),
        ]
    );
    assert_eq!(memory.read_long(0x303), 0xb791_0c22);
    assert_eq!(cpu.pending.cas_update, 0);
    assert_eq!(cpu.registers.sr & 31, N);
}

#[test]
fn tst_accepts_ec020_sources_and_never_issues_a_write() {
    for (code, flags) in [
        (&[0x4a02][..], N),            // TST.B D2
        (&[0x4a4b][..], Z),            // TST.W A3
        (&[0x4a8b][..], N),            // TST.L A3
        (&[0x4a3c, 0xff00][..], Z),    // TST.B #0
        (&[0x4abc, 0x0001, 0][..], 0), // TST.L #$10000
    ] {
        let mut cpu = Cpu::new(0x1000);
        cpu.registers.d[2] = 0x1280;
        cpu.registers.a[3] = 0x8000_0000;
        cpu.registers.set_ccr(X | V | C);
        assert!(program(&mut cpu, &mut Memory::new(), code, Port::Byte).is_empty());
        assert_eq!(cpu.registers.d[2], 0x1280);
        assert_eq!(cpu.registers.a[3], 0x8000_0000);
        assert_eq!(cpu.registers.sr & 31, X | flags, "{code:x?}");
    }
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[1] = 0x204;
    memory.write_word(0x1024, 0x8000);
    // TST.L (A1)+ then TST.W (32,PC).
    let cycles = program(&mut cpu, &mut memory, &[0x4a99, 0x4a7a, 32], Port::Long);
    assert_eq!(
        cycles,
        [(0x204, false, 4, DATA), (0x1024, false, 2, PROGRAM)]
    );
    assert_eq!(cpu.registers.a[1], 0x208);
    assert_eq!(cpu.registers.sr & 31, N);
}

// These are the individual kernels checked against one-bit step models
// in kernel/logic/tests.rs. Pair each with a literal encoding for Dy = D2.
type Shift = fn(u32, u32, Size, u16) -> (u32, u16);
const SHIFTS: [(u16, Shift); 8] = [
    (0xe002, logic::asr),
    (0xe102, logic::asl),
    (0xe00a, logic::lsr),
    (0xe10a, logic::lsl),
    (0xe012, logic::roxr),
    (0xe112, logic::roxl),
    (0xe01a, logic::ror),
    (0xe11a, logic::rol),
];

fn check_shift(op: u16, count: u32, size: Size, shift: Shift, extend: u16) {
    let mut cpu = Cpu::new(0x1000);
    let value = 0xa581_c183;
    let flags = extend | N | Z | V | C;
    cpu.registers.d[2] = value;
    cpu.registers.d[5] = 0xffff_ffc0 | count;
    cpu.registers.set_ccr(flags);
    assert!(program(&mut cpu, &mut Memory::new(), &[op], Port::Long).is_empty());
    assert_eq!(
        (cpu.registers.d[2], cpu.registers.sr & 31),
        shift(value, count, size, flags),
        "opcode {op:#06x}, count {count}, X = {extend}"
    );
    assert_eq!(cpu.registers.d[5], 0xffff_ffc0 | count);
}

#[test]
fn fetched_shifts_and_rotates_cover_every_register_and_immediate_count() {
    for (base, shift) in SHIFTS {
        for (bits, size) in [(0, Size::Byte), (0x40, Size::Word), (0x80, Size::Long)] {
            let op = base | bits;
            for extend in [0, X] {
                for count in 0..64 {
                    // Count in D5 with all bits above bit 5 set.
                    check_shift(op | 0x0a20, count, size, shift, extend);
                }
                for count in 1_u16..=8 {
                    let encoded = (count & 7) << 9;
                    check_shift(op | encoded, u32::from(count), size, shift, extend);
                }
            }
        }
    }
}

#[test]
fn aliased_shift_count_and_intermediate_sign_changes_use_the_original_operand() {
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.d[2] = 0xface_0042;
    // ASL.B D2,D2 shifts twice. The sign changes twice, ending clear.
    assert!(program(&mut cpu, &mut Memory::new(), &[0xe522], Port::Long).is_empty());
    assert_eq!(cpu.registers.d[2], 0xface_0008);
    assert_eq!(cpu.registers.sr & 31, X | V | C);
}

#[test]
fn memory_shifts_and_rotates_split_one_word_and_increment_once() {
    // All eight forms use (A2)+ at an odd address on a 32-bit port.
    for (op, before, extend, result, flags) in [
        (0xe0da, 0x8001, 0, 0xc000, X | N | C), // ASR
        (0xe1da, 0x4000, X, 0x8000, N | V),     // ASL
        (0xe2da, 0x8000, X, 0x4000, 0),         // LSR
        (0xe3da, 0x8000, 0, 0x0000, X | Z | C), // LSL
        (0xe4da, 0x0002, X, 0x8001, N),         // ROXR
        (0xe5da, 0x8001, 0, 0x0002, X | C),     // ROXL
        (0xe6da, 0x0001, 0, 0x8000, N | C),     // ROR
        (0xe7da, 0x8000, 0, 0x0001, C),         // ROL
    ] {
        let mut cpu = Cpu::new(0x1000);
        let mut memory = Memory::new();
        cpu.registers.a[2] = 0x303;
        cpu.registers.set_ccr(extend | V | C);
        memory.write_word(0x303, before);
        let cycles = program(&mut cpu, &mut memory, &[op], Port::Long);
        assert_eq!(
            cycles,
            [
                (0x303, false, 1, DATA),
                (0x304, false, 1, DATA),
                (0x303, true, 1, DATA),
                (0x304, true, 1, DATA),
            ]
        );
        assert_eq!(cpu.registers.a[2], 0x305);
        assert_eq!(memory.read_word(0x303), result, "{op:#06x}");
        assert_eq!(cpu.registers.sr & 31, flags, "{op:#06x}");
    }
}

#[test]
fn trace_observes_shift_flags_after_the_last_write_grant() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[0] = 0x302;
    cpu.registers.a[7] = 0x800;
    cpu.registers.set_sr(SR_S | SR_T1);
    memory.write_long(36, 0x2000);
    memory.write_word(0x300, 0x8000);
    let code = [0xe1e0]; // ASL.W -(A0)
    let cycles = run_to(&mut cpu, &mut memory, &code, Port::Byte, Some(0x2000), None);
    assert_eq!(
        cycles[..4],
        [
            (0x300, false, 1, DATA),
            (0x301, false, 1, DATA),
            (0x300, true, 1, DATA),
            (0x301, true, 1, DATA),
        ]
    );
    assert_eq!(memory.read_word(0x300), 0);
    assert_eq!(cpu.registers.a[0], 0x300);
    assert_eq!(memory.read_word(0x7f4), SR_S | SR_T1 | X | Z | V | C);
    assert_eq!(memory.read_long(0x7f6), 0x1002);
    assert_eq!(memory.read_long(0x7fc), 0x1000);
}
