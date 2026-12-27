// SPDX-License-Identifier: MPL-2.0
//! Fetched instructions, including cuts before and after each bus grant.

use super::{Cpu, MEM, Memory, restore, save};
use crate::bus::{
    FC_SUPERVISOR_DATA as DATA, FC_SUPERVISOR_PROGRAM as PROGRAM, FC_USER_DATA, PURPOSE_DATA, Port,
};
use crate::cpu::Sequencer;
use crate::state::{CCR_C as C, CCR_N as N, CCR_V as V, CCR_X as X, CCR_Z as Z};
use crate::tests::std::vec::Vec;

mod arithmetic;
mod atomic;
mod bcd;
mod bit;
mod cache;
mod control;
mod coprocessor;
mod data_move;
mod frames;
mod interrupts;
mod logic;
mod modules;
mod muldiv;
mod system;
mod trace;

// Address, direction, number of bytes granted and function code.
type Cycle = (u32, bool, u8, u8);

fn cut(cpu: &mut Cpu) {
    let resumed = restore(&save(cpu));
    assert_eq!(resumed, *cpu);
    *cpu = resumed;
}

fn program(cpu: &mut Cpu, memory: &mut Memory, words: &[u16], port: Port) -> Vec<Cycle> {
    run_to(cpu, memory, words, port, None, None)
}

/// Stop at a chosen instruction boundary, defaulting to fall-through.
/// For a locked instruction check RMC at each grant and between cycles.
fn run_to(
    cpu: &mut Cpu,
    memory: &mut Memory,
    words: &[u16],
    port: Port,
    target: Option<u32>,
    locked_writes: Option<u8>,
) -> Vec<Cycle> {
    let mut remaining = locked_writes.unwrap_or(0);
    let mut end = cpu.registers.pc;
    for &word in words {
        memory.write_word(end, word);
        end = end.wrapping_add(2);
    }
    let end = target.unwrap_or(end);
    let mut cycles = Vec::new();
    for _ in 0..1024 {
        cut(cpu);
        if let Some(transfer) = cpu.bus.transfer {
            let locked = locked_writes.is_some() && transfer.purpose == PURPOSE_DATA;
            assert_eq!(cpu.rmw_locked(), locked);
        }
        if let Some(transfer) = cpu.waiting_transfer() {
            // Withhold the grant. An address or a write must not advance.
            let delay = cpu.run(2);
            assert_eq!(delay.clocks, 2);
            assert_eq!(cpu.waiting_transfer(), Some(transfer));
            cut(cpu);
            let count = transfer.cycle_bytes(port);
            if transfer.purpose == PURPOSE_DATA {
                cycles.push((
                    transfer.address,
                    transfer.write,
                    count,
                    transfer.function_code,
                ));
            }
            let data = if transfer.write {
                let bytes = transfer.cycle_write_bytes(port);
                for i in 0..count {
                    let address = transfer.address.wrapping_add(u32::from(i));
                    memory.bytes[address as usize & (MEM - 1)] = bytes[usize::from(i)];
                }
                0
            } else {
                memory.read_cycle(transfer, port)
            };
            cpu.complete_waiting_transfer(data, port);
            if locked_writes.is_some() && transfer.purpose == PURPOSE_DATA {
                if transfer.write && transfer.bytes_left == count {
                    remaining -= 1;
                }
                assert_eq!(cpu.rmw_locked(), !transfer.write || remaining > 0);
            }
        } else if cpu.registers.pc == end
            && cpu.sequencer == Sequencer::idle()
            && cpu.pending.exception_step == crate::pending::EXCEPTION_IDLE
            && cpu.bus.transfer.is_none()
        {
            assert!(!cpu.rmw_locked());
            assert_eq!(remaining, 0);
            return cycles;
        } else {
            cpu.run(1);
        }
    }
    panic!("instruction stream did not retire at {end:#x}: {cpu:?}");
}

#[test]
fn single_bits_consume_only_their_own_extensions() {
    let mut cpu = Cpu::new(0x1002);
    let mut memory = Memory::new();
    cpu.registers.set_ccr(X | N | V | C);
    cpu.registers.d[1] = 35;
    cpu.registers.d[2] = 0x8000_0000;
    cpu.registers.a[7] = 0x200;
    memory.bytes[0x200] = 0x08;
    let code = [
        0x03c2, // BSET D1,D2
        0x0882, 31, // BCLR #31,D2
        0x085f, 11, // BCHG #11,(A7)+
        0x033c, 0x0008, // BTST D1,#8
    ];
    let cycles = program(&mut cpu, &mut memory, &code, Port::Word);
    assert_eq!(cycles, [(0x200, false, 1, DATA), (0x200, true, 1, DATA)]);
    assert_eq!(cpu.registers.d[2], 8);
    assert_eq!(cpu.registers.a[7], 0x202);
    assert_eq!(memory.bytes[0x200], 0);
    assert_eq!(cpu.registers.sr & 31, X | N | V | C);
}

#[test]
fn program_relative_field_uses_the_ea_extension_address_and_program_space() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    memory.bytes[0x1024] = 0x82;
    // BFEXTS (32,PC){0:8},D3. The displacement is at $1004.
    let cycles = program(&mut cpu, &mut memory, &[0xebfa, 0x3008, 32], Port::Long);
    assert_eq!(cycles, [(0x1024, false, 1, PROGRAM)]);
    assert_eq!(cpu.registers.d[3], 0xffff_ff82);
    assert_eq!(cpu.registers.sr & 31, N);
}

#[test]
fn a_full_index_and_five_byte_field_survive_every_cut() {
    let mut cpu = Cpu::new(0x1002);
    let mut memory = Memory::new();
    cpu.registers.a[0] = 0x220;
    cpu.registers.d[1] = u32::MAX;
    cpu.registers.d[2] = 0;
    cpu.registers.d[3] = 0x8123_4567;
    cpu.registers.set_ccr(X | V | C);
    memory.write_long(0x230, 0x300);
    memory.bytes[0x303..0x308].copy_from_slice(&[0x5a, 0, 0, 0, 1]);
    // BFINS D3,([16.L,A0],4.L){D1:D2}. EA = $304, first bit = $303:7.
    let code = [0xeff0, 0x3862, 0x0173, 0, 16, 0, 4];
    let cycles = program(&mut cpu, &mut memory, &code, Port::Byte);
    let mut expected = Vec::new();
    for address in 0x230..0x234 {
        expected.push((address, false, 1, DATA));
    }
    for write in [false, true] {
        for address in 0x303..0x308 {
            expected.push((address, write, 1, DATA));
        }
    }
    assert_eq!(cycles, expected);
    assert_eq!(&memory.bytes[0x303..0x308], &[0x5b, 0x02, 0x46, 0x8a, 0xcf]);
    assert_eq!(cpu.registers.sr & 31, X | N);
}

#[test]
fn whole_byte_insert_and_extract_use_only_the_field_bytes() {
    for port in [Port::Byte, Port::Word, Port::Long] {
        for width in [8_u16, 16, 24, 32] {
            let mut cpu = Cpu::new(0x1000);
            let mut memory = Memory::new();
            cpu.registers.a[0] = 0x2ff;
            cpu.registers.d[1] = 0x89ab_cdef;
            memory.bytes[0x2ff..0x305].fill(0x55);
            // BFINS D1,(A0){8:width}, BFEXTU (A0){8:width},D2
            let field = 0x0200 | (width & 31);
            let code = [0xefd0, 0x1000 | field, 0xe9d0, 0x2000 | field];
            let cycles = program(&mut cpu, &mut memory, &code, port);
            let mut expected = Vec::new();
            let end = 0x300 + u32::from(width / 8);
            // BFINS reads and writes even whole bytes. BFEXTU only reads.
            for write in [false, true, false] {
                let mut address = 0x300;
                while address < end {
                    let moved = u32::from(port.bytes()).min(end - address);
                    expected.push((address, write, u8::try_from(moved).unwrap(), DATA));
                    address += moved;
                }
            }
            assert_eq!(cycles, expected);
            assert_eq!(cpu.registers.d[2], 0x89ab_cdef & (u32::MAX >> (32 - width)));
            assert_eq!(memory.bytes[0x2ff], 0x55);
            assert_eq!(memory.bytes[end as usize], 0x55);
        }
    }
}

#[test]
fn register_fields_wrap_and_sample_aliased_operands_before_writeback() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.d[0] = 0x8000_0000;
    cpu.registers.d[1] = 63;
    // BFFFO D0{D1:2},D1, BFCHG D0{31:2}, BFTST D0{0:31}
    let code = [0xedc0, 0x1842, 0xeac0, 0x07c2, 0xe8c0, 31];
    assert!(program(&mut cpu, &mut memory, &code, Port::Long).is_empty());
    assert_eq!(cpu.registers.d[1], 64);
    assert_eq!(cpu.registers.d[0], 1);
    assert_eq!(cpu.registers.sr & 31, Z);
}

#[test]
fn field_modifiers_test_the_old_bits_and_keep_both_edges() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[2] = 0x201;
    cpu.registers.set_ccr(X | V | C);
    memory.bytes[0x201..0x204].copy_from_slice(&[0x80, 0, 0x3f]);
    // BFSET (A2){1:17}, BFCLR (A2){2:16}
    let code = [0xeed2, 0x0051, 0xecd2, 0x0090];
    let cycles = program(&mut cpu, &mut memory, &code, Port::Long);
    assert_eq!(
        cycles,
        [
            (0x201, false, 3, DATA),
            (0x201, true, 3, DATA),
            (0x201, false, 3, DATA),
            (0x201, true, 3, DATA),
        ]
    );
    assert_eq!(&memory.bytes[0x201..0x204], &[0xc0, 0, 0x3f]);
    assert_eq!(cpu.registers.sr & 31, X | N);
}

#[test]
fn decimal_register_forms_keep_upper_bits_and_chain_the_extend_flag() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.d[0] = 0x01;
    cpu.registers.d[1] = 0xface_0099;
    cpu.registers.d[2] = 0xbeef_0002;
    cpu.registers.set_ccr(Z);
    // ABCD D0,D1 makes zero with carry. SBCD D0,D2 consumes that carry.
    // NBCD D0, UNPK D0,D3,#$3030, PACK D3,D4,#0.
    let code = [0xc300, 0x8500, 0x4800, 0x8780, 0x3030, 0x8943, 0];
    assert!(program(&mut cpu, &mut memory, &code, Port::Word).is_empty());
    assert_eq!(
        cpu.registers.d[..5],
        [0x99, 0xface_0000, 0xbeef_0000, 0x3939, 0x99]
    );
    assert_eq!(cpu.registers.sr & 31, N | X | C);
}

#[test]
fn decimal_memory_pairs_decrement_the_same_stack_twice_in_order() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.usp = 0x210;
    cpu.registers.set_sr(Z);
    memory.bytes[0x20e] = 0x08;
    memory.bytes[0x20c] = 0x92;
    memory.bytes[0x20a] = 0x04;
    memory.bytes[0x208] = 0x10;
    // ABCD -(A7),-(A7) then SBCD -(A7),-(A7) with incoming X.
    let cycles = program(&mut cpu, &mut memory, &[0xcf0f, 0x8f0f], Port::Long);
    assert_eq!(
        cycles,
        [
            (0x20e, false, 1, FC_USER_DATA),
            (0x20c, false, 1, FC_USER_DATA),
            (0x20c, true, 1, FC_USER_DATA),
            (0x20a, false, 1, FC_USER_DATA),
            (0x208, false, 1, FC_USER_DATA),
            (0x208, true, 1, FC_USER_DATA),
        ]
    );
    assert_eq!(cpu.registers.a[7], 0x208);
    assert_eq!(memory.bytes[0x20c], 0);
    assert_eq!(memory.bytes[0x208], 5);
    assert_eq!(cpu.registers.sr, 0);
}

#[test]
fn packed_words_split_at_the_port_boundary_and_nbcd_writes_back_once() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[0] = 0x205;
    cpu.registers.a[1] = 0x310;
    cpu.registers.a[2] = 0x405;
    cpu.registers.a[3] = 0x400;
    cpu.registers.set_ccr(V | Z);
    memory.write_word(0x203, 0x3431);
    // PACK -(A0),-(A1),#1, UNPK -(A1),-(A2),#$3030, NBCD 3(A3)
    memory.bytes[0x30e] = 0x59;
    let code = [0x8348, 1, 0x8589, 0x3030, 0x482b, 3];
    let cycles = program(&mut cpu, &mut memory, &code, Port::Long);
    assert_eq!(
        cycles,
        [
            (0x203, false, 1, DATA),
            (0x204, false, 1, DATA),
            (0x30f, true, 1, DATA),
            (0x30e, false, 1, DATA),
            (0x403, true, 1, DATA),
            (0x404, true, 1, DATA),
            (0x403, false, 1, DATA),
            (0x403, true, 1, DATA),
        ]
    );
    assert_eq!(memory.bytes[0x30f], 0x42);
    assert_eq!(memory.read_word(0x403), 0x6539);
    assert_eq!(cpu.registers.a[..3], [0x203, 0x30e, 0x403]);
    assert_eq!(cpu.registers.sr & 31, X | C);
}
