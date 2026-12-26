// SPDX-License-Identifier: MPL-2.0
//! Byte images from Motorola UM table 6-5 and fig. 7-43. The dispatch
//! harness cuts and restores the CPU on both sides of each grant.

use super::{Cpu, DATA, FC_USER_DATA, Memory, Port, X, Z, cut, run_to};
use crate::bus::{FC_CPU, Pipe};
use crate::exception::{CoprocessorFrame, Frame, Vector};
use crate::state::{SR_M, SR_S, SR_T1};

const RTE: u16 = 0x4e73;

#[test]
fn ordinary_frames_round_trip_through_a_fetched_rte_and_wrapping_vbr() {
    for (frame, image) in [
        (
            Frame::Short,
            &[0x31, 0x14, 0x12, 0x34, 0x56, 0x78, 0, 0x80][..],
        ),
        (
            Frame::InstructionAddress,
            &[
                0x31, 0x14, 0x12, 0x34, 0x56, 0x78, 0x20, 0x80, 0xab, 0xcd, 0xef, 2,
            ],
        ),
    ] {
        let mut cpu = Cpu::new(0x1000);
        let mut memory = Memory::new();
        cpu.registers.a[7] = 0x900;
        cpu.registers.msp = 0x801;
        cpu.registers.set_sr(0x3114);
        cpu.registers.vbr = 0xffff_ffc0;
        memory.write_long(0x40, 0x2002);
        memory.write_word(0x2002, RTE);
        memory.write_word(0x2004, 0x50c0);
        memory.write_word(0x2006, 0x50c1);
        cpu.take_exception(Vector::trap(0), frame, 0x1234_5678, 0xabcd_ef02);
        let cycles = run_to(&mut cpu, &mut memory, &[], Port::Byte, Some(0x2002), None);
        let start = 0x801 - image.len();
        assert_eq!(&memory.bytes[start..0x801], image);
        assert_eq!(cpu.registers.a[7] as usize, start);
        assert_eq!(cpu.registers.isp, 0x900);
        assert_eq!(cycles.len(), image.len() + 4);
        assert_eq!(cycles[image.len()], (0x40, false, 1, DATA));
        assert_eq!(cpu.bus.pipe.words, [RTE, 0x50c0, 0x50c1]);
        assert_eq!(cpu.bus.pipe.filled, 3);
        cpu.registers.set_ccr(0);
        let target = Some(0x1234_5678);
        run_to(&mut cpu, &mut memory, &[], Port::Word, target, None);
        assert_eq!(cpu.registers.sr, 0x3114);
        assert_eq!(cpu.registers.a[7], 0x801);
        assert_eq!(cpu.bus.pipe, Pipe::empty(0x1234_5678));
    }
}

#[test]
fn nested_interrupt_returns_via_the_throwaway_to_the_original_user_stack() {
    let mut cpu = Cpu::new(0x1234);
    let mut memory = Memory::new();
    cpu.registers.vbr = 0x200;
    cpu.registers.a[7] = 0x900;
    cpu.registers.msp = 0xa00;
    cpu.registers.usp = 0xb00;
    cpu.registers.set_sr(SR_T1 | SR_M | 0x100 | X | Z);
    memory.write_long(0x31c, 0x2002);
    memory.write_long(0x278, 0x2100);
    memory.write_word(0x2002, RTE);
    memory.write_word(0x2100, RTE);

    cpu.take_interrupt(3, Vector(0x47));
    let cycles = run_to(&mut cpu, &mut memory, &[], Port::Byte, Some(0x2002), None);
    assert_eq!(cycles.len(), 8 + 8 + 4);
    assert_eq!(cycles[0], (0x9fe, true, 1, DATA));
    assert_eq!(cycles[8], (0x8fe, true, 1, DATA));
    assert_eq!(cycles[16], (0x31c, false, 1, DATA));
    assert_eq!(
        &memory.bytes[0x9f8..0xa00],
        &[0x91, 0x14, 0, 0, 0x12, 0x34, 1, 0x1c]
    );
    assert_eq!(
        &memory.bytes[0x8f8..0x900],
        &[0xb1, 0x14, 0, 0, 0x12, 0x34, 0x11, 0x1c]
    );
    assert_eq!(cpu.registers.sr, 0x2314);
    assert_eq!(cpu.registers.msp, 0x9f8);
    assert_eq!(cpu.registers.a[7], 0x8f8);
    assert_eq!(cpu.registers.usp, 0xb00);

    cpu.take_interrupt(6, Vector::autovector(6));
    run_to(&mut cpu, &mut memory, &[], Port::Word, Some(0x2100), None);
    assert_eq!(
        &memory.bytes[0x8f0..0x8f8],
        &[0x23, 0x14, 0, 0, 0x20, 2, 0, 0x78]
    );
    assert_eq!(cpu.registers.sr, 0x2614);
    assert_eq!(cpu.registers.a[7], 0x8f0);
    run_to(&mut cpu, &mut memory, &[], Port::Word, Some(0x2002), None);
    assert_eq!(cpu.registers.a[7], 0x8f8);
    assert_eq!(cpu.registers.sr, 0x2314);
    memory.write_long(0x8fa, 0xdead_beef); // ignored throwaway PC
    run_to(&mut cpu, &mut memory, &[], Port::Byte, Some(0x1234), None);
    assert_eq!(cpu.registers.sr, 0x9114);
    assert_eq!(cpu.registers.a[7], 0xb00);
    assert_eq!(cpu.registers.msp, 0xa00);
    assert_eq!(cpu.registers.isp, 0x900);
}

#[test]
fn throwaways_can_chain_on_one_stack_and_then_select_usp() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[7] = 0x800;
    cpu.registers.usp = 0x900;
    memory.write_word(0x800, SR_S);
    memory.write_word(0x806, 0x1000);
    memory.write_word(0x808, 0);
    memory.write_word(0x80e, 0x1000);
    memory.write_word(0x900, X);
    memory.write_long(0x902, 0x1800);
    let code = [RTE];
    let reads = run_to(&mut cpu, &mut memory, &code, Port::Word, Some(0x1800), None);
    assert_eq!(reads[8], (0x900, false, 2, FC_USER_DATA));
    assert_eq!(cpu.registers.isp, 0x810);
    assert_eq!(cpu.registers.a[7], 0x908);
    assert_eq!(cpu.registers.sr, X);
}

#[test]
fn format_error_after_a_stack_switch_preserves_the_rejected_frame() {
    for format in [3_u16, 4, 5, 6, 7, 8, 12, 13, 14, 15] {
        let mut cpu = Cpu::new(0x1002);
        let mut memory = Memory::new();
        cpu.registers.a[7] = 0x800;
        cpu.registers.msp = 0x900;
        memory.write_word(0x800, SR_M | SR_S | Z);
        memory.write_word(0x806, 0x1064);
        memory.write_long(0x902, 0x1234_5678);
        memory.write_word(0x906, format << 12);
        memory.write_long(56, 0x2000);
        run_to(
            &mut cpu,
            &mut memory,
            &[RTE],
            Port::Byte,
            Some(0x2000),
            None,
        );
        assert_eq!(cpu.registers.isp, 0x808);
        assert_eq!(cpu.registers.a[7], 0x8f8);
        assert_eq!(memory.read_long(0x902), 0x1234_5678);
        assert_eq!(memory.read_word(0x906), format << 12);
        assert_eq!(
            &memory.bytes[0x8f8..0x900],
            &[0x30, 4, 0, 0, 0x10, 2, 0, 56]
        );
    }
}

#[test]
fn midinstruction_return_restores_the_response_read_before_its_bus_error() {
    let mut cpu = Cpu::new(0x1234_5678);
    let mut memory = Memory::new();
    cpu.registers.a[7] = 0x900;
    cpu.registers.msp = 0xa00;
    cpu.registers.set_sr(SR_M | SR_S | X);
    memory.write_long(0x70, 0x2000);
    memory.write_word(0x2000, RTE);
    memory.write_long(8, 0x3000);
    let suspended = CoprocessorFrame {
        scan_pc: 0x1234_5678,
        instruction_address: 0x1234_5670,
        internal: 0x1357,
        opcode: 0xf612,
        effective_address: 0x8765_4321,
    };
    cpu.take_coprocessor_exception(Vector::autovector(4), suspended, Some(4));
    run_to(&mut cpu, &mut memory, &[], Port::Byte, Some(0x2000), None);
    assert_eq!(
        &memory.bytes[0x9ec..0xa00],
        &[
            0x30, 0x10, 0x12, 0x34, 0x56, 0x78, 0x90, 0x70, 0x12, 0x34, 0x56, 0x70, 0x13, 0x57,
            0xf6, 0x12, 0x87, 0x65, 0x43, 0x21,
        ]
    );
    assert_eq!(
        &memory.bytes[0x8f8..0x900],
        &[0x30, 0x10, 0x12, 0x34, 0x56, 0x78, 0x10, 0x70]
    );
    assert_eq!(cpu.registers.sr, 0x2410);
    let mut bytes = 0;
    for _ in 0..192 {
        cut(&mut cpu);
        if cpu.unanswered_cpu_cycle().is_some() {
            break;
        }
        if let Some(read) = cpu.waiting_transfer() {
            assert!(!read.write);
            assert_eq!(read.function_code, DATA);
            bytes += 1;
            cpu.complete_waiting_transfer(memory.read_cycle(read, Port::Byte), Port::Byte);
        } else {
            cpu.run(1);
        }
    }
    let response = cpu.unanswered_cpu_cycle().unwrap();
    assert_eq!(bytes, 8 + 20);
    assert_eq!(cpu.registers.a[7], 0xa00);
    assert_eq!(cpu.registers.isp, 0x900);
    assert_eq!(cpu.registers.sr, 0x3010);
    assert_eq!(cpu.registers.pc, suspended.scan_pc);
    assert_eq!(
        cpu.pending.instruction_address,
        suspended.instruction_address
    );
    assert_eq!(cpu.sequencer.address, suspended.effective_address);
    assert_eq!(
        cpu.sequencer.words[..2],
        [suspended.opcode, suspended.internal]
    );
    assert_eq!(response.function_code, FC_CPU);
    assert_eq!(response.address, 0x2_6000);
    assert_eq!(response.size, 2);
    assert!(!response.write);

    run_to(&mut cpu, &mut memory, &[], Port::Byte, Some(0x3000), None);
    assert_eq!(cpu.registers.a[7], 0x9a4);
    assert_eq!(memory.read_long(0x9a6), suspended.instruction_address);
    assert_eq!(memory.read_word(0x9aa), 0xb008);
    assert_eq!(memory.read_word(0x9ae), 0x0167);
    assert_eq!(memory.read_long(0x9b4), response.address);
}

#[test]
fn user_rte_never_reads_the_user_stack() {
    let mut cpu = Cpu::new(0x1002);
    let mut memory = Memory::new();
    cpu.registers.a[7] = 0x900;
    cpu.registers.usp = 0xb00;
    cpu.registers.set_sr(X);
    memory.write_long(32, 0x2000);
    let code = [RTE];
    let cycles = run_to(&mut cpu, &mut memory, &code, Port::Long, Some(0x2000), None);
    assert_eq!(cycles.len(), 5);
    assert_eq!(cycles[0], (0x8fe, true, 2, DATA));
    assert_eq!(cpu.registers.usp, 0xb00);
    assert_eq!(memory.read_long(0x8fa), 0x1002);
    assert_eq!(memory.read_word(0x8fe), 32);
}

#[test]
fn odd_return_pc_faults_after_unstacking_and_before_prefetch() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[7] = 0x800;
    memory.write_word(0x800, SR_S | X);
    memory.write_long(0x802, 0x2345);
    memory.write_long(12, 0x2000);
    run_to(
        &mut cpu,
        &mut memory,
        &[RTE],
        Port::Long,
        Some(0x2000),
        None,
    );
    assert_eq!(cpu.registers.a[7], 0x7e8);
    assert_eq!(memory.read_word(0x7e8), SR_S | X);
    assert_eq!(memory.read_long(0x7ea), 0x2345);
    assert_eq!(memory.read_word(0x7ee), 0xa00c);
}

#[test]
fn odd_handler_targets_fault_once_then_halt_until_reset() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[7] = 0x800;
    memory.write_long(0x80, 0x1101);
    memory.write_long(12, 0x2201);
    memory.write_word(0x1000, 0x4e40);
    for _ in 0..192 {
        cut(&mut cpu);
        if cpu.registers.stopped {
            break;
        }
        if let Some(transfer) = cpu.waiting_transfer() {
            if transfer.write {
                let [hi, lo, ..] = transfer.cycle_write_bytes(Port::Word);
                memory.write_word(transfer.address, u16::from_be_bytes([hi, lo]));
            } else {
                assert!(matches!(transfer.address, 0x1000 | 0x80 | 12));
            }
            cpu.complete_waiting_transfer(memory.read_cycle(transfer, Port::Long), Port::Long);
        } else {
            cpu.run(1);
        }
    }
    assert!(cpu.registers.stopped);
    assert_eq!(cpu.registers.a[7], 0x7d8);
    assert_eq!(memory.read_long(0x7da), 0x1101);
    assert_eq!(memory.read_word(0x7de), 0xa00c);
    cpu.run_with_ipl(16, 7);
    assert!(cpu.bus.transfer.is_none());
    assert!(cpu.registers.stopped);
    cpu.begin_reset();
    assert!(!cpu.registers.stopped);
    cpu.run(1);
    assert_eq!(cpu.bus.transfer.unwrap().address, 0);
}
