// SPDX-License-Identifier: MPL-2.0
//! No responder in CPU space, including cuts before BERR.

use super::{Cpu, DATA, Memory, PROGRAM, Port, X, cut, run_to};
use crate::bus::{FC_CPU, TRANSFER_CLOCKS};

#[test]
fn line_f_and_privilege_use_the_opcode_pc_and_relocated_four_word_frame() {
    for (op, user, vector) in [
        (0xf200, true, 11),  // cpGEN
        (0xf248, true, 11),  // cpDBcc
        (0xffff, true, 11),  // unassigned type
        (0xf000, false, 11), // no PMMU
        (0xf000, true, 8),
        (0xf320, true, 8),  // cpSAVE -(A0)
        (0xf358, true, 8),  // cpRESTORE (A0)+
        (0xf300, true, 11), // invalid save EA
        (0xf360, true, 11), // invalid restore EA
        (0xf320, false, 11),
    ] {
        let mut cpu = Cpu::new(0x1002);
        let mut memory = Memory::new();
        cpu.registers.vbr = 0x200;
        cpu.registers.a[7] = 0x800;
        cpu.registers.usp = 0x900;
        cpu.registers.a[0] = 0x400;
        let sr = if user { X } else { 0x2700 | X };
        cpu.registers.set_sr(sr);
        let offset: u16 = vector * 4;
        let address = 0x200 + u32::from(offset);
        memory.write_long(address, 0x2000);
        let code = [op, 0x1234];
        let cycles = run_to(&mut cpu, &mut memory, &code, Port::Long, Some(0x2000), None);
        assert_eq!(cycles.len(), 5, "opcode {op:#06x}");
        assert_eq!(cycles[4], (address, false, 4, DATA));
        assert_eq!(cpu.registers.a[0], 0x400);
        assert_eq!(cpu.registers.a[7], 0x7f8);
        assert_eq!(cpu.registers.usp, 0x900);
        assert_eq!(memory.read_word(0x7f8), sr);
        assert_eq!(memory.read_long(0x7fa), 0x1002);
        assert_eq!(memory.read_word(0x7fe), offset);
    }
}

#[test]
fn restore_fetches_only_the_format_word_before_the_absent_device_trap() {
    for (code, address, space) in [
        (&[0xf358][..], 0x401, DATA),
        (&[0xf37a, 0x100], 0x1102, PROGRAM),
    ] {
        let mut cpu = Cpu::new(0x1000);
        let mut memory = Memory::new();
        cpu.registers.a[0] = 0x401;
        cpu.registers.a[7] = 0x800;
        memory.write_long(44, 0x2000);
        memory.write_word(address, 0x0110);
        let cycles = run_to(&mut cpu, &mut memory, code, Port::Byte, Some(0x2000), None);
        assert_eq!(cycles.len(), 2 + 8 + 4);
        assert_eq!(cycles[0], (address, false, 1, space));
        assert_eq!(cycles[1], (address + 1, false, 1, space));
        assert_eq!(cpu.registers.a[0], 0x401);
        assert_eq!(memory.read_long(0x7fa), 0x1000);
        assert_eq!(memory.read_word(0x7fe), 44);
    }
}

#[test]
fn failed_cpu_space_cycles_keep_their_pins_and_never_request_a_ram_grant() {
    for (op, address, write, data, size) in [
        (0xf200, 0x2_200a, true, 0x0034, 2), // command
        (0xf47c, 0x2_400e, true, 0x0034, 2), // conditional trap
        (0xfe82, 0x2_e00e, true, 0xfe82, 2), // branch
        (0xf310, 0x2_2004, false, 0, 2),     // save
        (0xf350, 0x2_2006, true, 0x0110, 2), // restore
        (0x06d0, 0x1_0000, false, 0, 1),     // CALLM reads CAL
        (0x06c0, 0x1_000c, true, 0x5a, 1),   // RTM writes DAL
    ] {
        let mut cpu = Cpu::new(0x1000);
        let mut memory = Memory::new();
        cpu.registers.a[0] = 0x400;
        cpu.registers.a[7] = 0x800;
        memory.write_word(0x1000, op);
        memory.write_word(0x1002, 0x0034);
        memory.write_word(0x400, 0x0110);
        memory.write_word(0x800, 0x015a);
        for _ in 0..128 {
            cut(&mut cpu);
            if cpu.unanswered_cpu_cycle().is_some() {
                break;
            }
            if let Some(read) = cpu.waiting_transfer() {
                assert!(!read.write);
                let value = memory.read_cycle(read, Port::Long);
                cpu.complete_waiting_transfer(value, Port::Long);
            } else {
                cpu.run(1);
            }
        }
        for left in (1..=TRANSFER_CLOCKS).rev() {
            cut(&mut cpu);
            let cycle = cpu.unanswered_cpu_cycle().unwrap();
            assert_eq!(cycle.address, address);
            assert_eq!(cycle.function_code, FC_CPU);
            assert_eq!((cycle.write, cycle.data, cycle.size), (write, data, size));
            assert_eq!(cycle.clocks_left, left);
            assert!(cpu.bus.transfer.is_none());
            cpu.run(1);
        }
        assert!(cpu.unanswered_cpu_cycle().is_none());
        assert_eq!(cpu.pending.saved_pc, 0x1000);
        assert_eq!(cpu.pending.vector, if op < 0xf000 { 14 } else { 11 });
    }
}
