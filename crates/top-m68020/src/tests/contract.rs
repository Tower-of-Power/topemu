// SPDX-License-Identifier: MPL-2.0
//! The execution contract: one open transfer, a cut at any clock, and a
//! device that sees an access once, at completion.

use top_state::{Pod, Put};

use crate::bus::{FC_SUPERVISOR_DATA, FC_SUPERVISOR_PROGRAM, TRANSFER_CLOCKS};
use crate::cpu::Cpu;
use crate::ea::{Mode, Size};

mod dispatch;

const MEM: usize = 1 << 14;

struct Memory {
    bytes: [u8; MEM],
    reads: u32,
    writes: u32,
}

impl Memory {
    fn new() -> Self {
        Self {
            bytes: [0; MEM],
            reads: 0,
            writes: 0,
        }
    }

    fn write_long(&mut self, address: u32, value: u32) {
        let address = (address as usize) & (MEM - 1);
        self.bytes[address..address + 4].copy_from_slice(&value.to_be_bytes());
    }

    fn read_long(&mut self, address: u32) -> u32 {
        self.reads += 1;
        let address = (address as usize) & (MEM - 1);
        u32::from_be_bytes(self.bytes[address..address + 4].try_into().unwrap())
    }

    fn store_long(&mut self, address: u32, value: u32) {
        self.writes += 1;
        self.write_long(address, value);
    }

    fn read_word(&mut self, address: u32) -> u16 {
        let address = (address as usize) & (MEM - 1);
        u16::from_be_bytes(self.bytes[address..address + 2].try_into().unwrap())
    }

    fn write_word(&mut self, address: u32, value: u16) {
        let address = (address as usize) & (MEM - 1);
        self.bytes[address..address + 2].copy_from_slice(&value.to_be_bytes());
    }

    /// Data bus value for this cycle of `transfer` on a 32-bit port.
    fn read_cycle(&self, transfer: crate::bus::Transfer, port: crate::bus::Port) -> u32 {
        let moved = transfer.cycle_bytes(port);
        let first_lane = match port {
            crate::bus::Port::Byte => 0,
            crate::bus::Port::Word => transfer.address & 1,
            crate::bus::Port::Long => transfer.address & 3,
        };
        let mut bus = 0u32;
        for index in 0..moved {
            let address = transfer.address.wrapping_add(u32::from(index));
            let byte = self.bytes[(address as usize) & (MEM - 1)];
            let lane = first_lane + u32::from(index);
            bus |= u32::from(byte) << (8 * (3 - lane));
        }
        bus
    }
}

fn serve(cpu: &mut Cpu, memory: &mut Memory) {
    for _ in 0..32 {
        if cpu.pending.exception_step == crate::pending::EXCEPTION_IDLE
            && cpu.pending.reset_step == crate::pending::RESET_IDLE
            && cpu.waiting_transfer().is_some()
        {
            return;
        }
        if let Some(transfer) = cpu.waiting_transfer() {
            if cpu.pending.exception_step != crate::pending::EXCEPTION_IDLE {
                assert_eq!(transfer.function_code, FC_SUPERVISOR_DATA);
            }
            if transfer.write {
                let bytes = transfer.cycle_write_bytes(crate::bus::Port::Long);
                let address = (transfer.driven_address() as usize) & (MEM - 1);
                let count = usize::from(transfer.cycle_bytes(crate::bus::Port::Long));
                memory.bytes[address..address + count].copy_from_slice(&bytes[..count]);
                cpu.complete_waiting_transfer(0, crate::bus::Port::Long);
            } else {
                let data = memory.read_cycle(transfer, crate::bus::Port::Long);
                cpu.complete_waiting_transfer(data, crate::bus::Port::Long);
            }
            continue;
        }
        let _ = cpu.run(8);
    }
    panic!("bus did not settle");
}

const SAVE: usize = 4096;

struct Bytes {
    data: [u8; SAVE],
    len: usize,
}

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        let end = self.len + bytes.len();
        self.data[self.len..end].copy_from_slice(bytes);
        self.len = end;
    }
}

fn save(cpu: &Cpu) -> Bytes {
    let mut bytes = Bytes {
        data: [0; SAVE],
        len: 0,
    };
    cpu.put_file(&mut bytes);
    bytes
}

fn restore(bytes: &Bytes) -> Cpu {
    let mut cpu = Cpu::new(0);
    let mut input = &bytes.data[..bytes.len];
    cpu.get_file(&mut input).expect("saved cpu");
    cpu
}

fn run_until_waiting(cpu: &mut Cpu) {
    for _ in 0..64 {
        if cpu.waiting_transfer().is_some() {
            return;
        }
        let run = cpu.run(8);
        if run.clocks == 0 && cpu.bus.transfer.is_none() {
            break;
        }
    }
    panic!("transfer did not wait");
}

fn grant(cpu: &mut Cpu, memory: &mut Memory) {
    let transfer = cpu.waiting_transfer().expect("waiting transfer");
    assert!(!transfer.write);
    assert_eq!(transfer.size, 4);
    assert_eq!(transfer.function_code, FC_SUPERVISOR_PROGRAM);
    let data = memory.read_long(transfer.driven_address());
    cpu.complete_waiting_transfer(data, crate::bus::Port::Long);
}

#[test]
fn prefetch_reads_an_aligned_long_word() {
    let mut memory = Memory::new();
    memory.write_long(0x1000, 0x1111_2222);
    let mut cpu = Cpu::new(0x1000);
    let first = cpu.run(8);
    assert_eq!(first.clocks, 0);
    assert!(cpu.bus.transfer.is_some());
    run_until_waiting(&mut cpu);
    assert_eq!(memory.reads, 0);
    let transfer = cpu.waiting_transfer().unwrap();
    assert_eq!(transfer.address, 0x1000);
    assert_eq!(transfer.driven_address(), 0x1000);
    grant(&mut cpu, &mut memory);
    assert_eq!(memory.reads, 1);
    assert!(cpu.bus.transfer.is_none());
    assert!(cpu.bus.pipe.holding_valid);
    assert_eq!(cpu.bus.pipe.holding, 0x1111_2222);
}

#[test]
fn at_most_one_transfer_is_open() {
    let mut cpu = Cpu::new(0x2000);
    cpu.start_effective_address(Mode::AbsoluteLong, Size::Long);
    let _ = cpu.run(32);
    assert!(cpu.bus.transfer.is_some());
    run_until_waiting(&mut cpu);
    let again = cpu.run(32);
    assert_eq!(again.clocks, 32);
    assert!(again.waiting);
    assert!(cpu.bus.transfer.is_some());
}

#[test]
fn a_cut_in_the_middle_of_a_transfer_resumes_without_a_second_read() {
    let mut memory = Memory::new();
    memory.write_long(0x3000, 0xABCD_EF01);
    let mut cpu = Cpu::new(0x3000);
    let _ = cpu.run(1);
    assert!(cpu.bus.transfer.is_some());
    let partial = cpu.run(1);
    assert_eq!(partial.clocks, 1);
    assert!(!partial.waiting);
    assert_eq!(cpu.bus.transfer.unwrap().clocks_left, TRANSFER_CLOCKS - 1);

    let mut resumed = restore(&save(&cpu));
    run_until_waiting(&mut resumed);
    grant(&mut resumed, &mut memory);
    assert_eq!(memory.reads, 1);
    assert!(resumed.bus.pipe.holding_valid);
    assert_eq!(resumed.bus.pipe.holding, 0xABCD_EF01);
}

#[test]
fn a_cut_while_waiting_for_a_grant_does_not_touch_the_device() {
    let mut memory = Memory::new();
    memory.write_long(0x1800, 0x0102_0304);
    let mut cpu = Cpu::new(0x1800);
    run_until_waiting(&mut cpu);
    assert_eq!(memory.reads, 0);
    let waited = cpu.run(4);
    assert_eq!(waited.clocks, 4);
    assert!(waited.waiting);
    let mut resumed = restore(&save(&cpu));
    grant(&mut resumed, &mut memory);
    assert_eq!(memory.reads, 1);
    assert_eq!(resumed.bus.pipe.holding, 0x0102_0304);
}

#[test]
fn an_odd_word_pc_still_fetches_the_aligned_long_word() {
    let mut memory = Memory::new();
    memory.write_long(0x2800, 0xAAAA_BBBB);
    let mut cpu = Cpu::new(0x2802);
    run_until_waiting(&mut cpu);
    let transfer = cpu.waiting_transfer().unwrap();
    assert_eq!(transfer.address, 0x2800);
    grant(&mut cpu, &mut memory);
    assert_eq!(memory.reads, 1);
    assert_eq!(cpu.bus.pipe.holding_address, 0x2800);
    let (word, address) = cpu.bus.pipe.peek().expect("pipe word");
    assert_eq!(address, 0x2802);
    assert_eq!(word, 0xBBBB);
}

#[test]
fn driven_address_wraps_at_24_bits() {
    let mut cpu = Cpu::new(0x0100_1000);
    let _ = cpu.run(1);
    let transfer = cpu.bus.transfer.expect("open transfer");
    assert_eq!(transfer.address, 0x0100_1000);
    assert_eq!(transfer.driven_address(), 0x0000_1000);
}

#[test]
fn a_waiting_write_reaches_the_device_at_completion() {
    let mut memory = Memory::new();
    let mut cpu = Cpu::new(0x1000);
    cpu.bus.open(crate::bus::BusUnit::write_request(
        0x0400,
        Size::Long,
        FC_SUPERVISOR_DATA,
        0xA1B2_C3D4,
    ));
    run_until_waiting(&mut cpu);
    let transfer = cpu.waiting_transfer().unwrap();
    assert!(transfer.write);
    assert_eq!(transfer.driven_address(), 0x0400);
    assert_eq!(transfer.size, 4);
    assert_eq!(transfer.data, 0xA1B2_C3D4);
    assert_eq!(memory.writes, 0);
    memory.store_long(transfer.driven_address(), transfer.data);
    cpu.complete_waiting_transfer(0, crate::bus::Port::Long);
    assert_eq!(memory.writes, 1);
    assert!(cpu.bus.transfer.is_none());
    assert_eq!(memory.read_long(0x0400), 0xA1B2_C3D4);
}

#[test]
fn cycle_bytes_match_the_port_table() {
    use crate::bus::{Port, cycle_bytes};
    assert_eq!(cycle_bytes(0x1000, 4, Port::Long), 4);
    assert_eq!(cycle_bytes(0x1001, 4, Port::Long), 3);
    assert_eq!(cycle_bytes(0x1003, 2, Port::Long), 1);
    assert_eq!(cycle_bytes(0x1000, 4, Port::Word), 2);
    assert_eq!(cycle_bytes(0x1001, 4, Port::Word), 1);
    assert_eq!(cycle_bytes(0x1000, 4, Port::Byte), 1);
}

fn split_cycle_count(address: u32, size: u8, port: crate::bus::Port) -> u8 {
    let mut address = address;
    let mut left = size;
    let mut cycles = 0;
    while left > 0 {
        let moved = crate::bus::cycle_bytes(address, left, port);
        assert!(moved > 0);
        address = address.wrapping_add(u32::from(moved));
        left -= moved;
        cycles += 1;
    }
    cycles
}

#[test]
fn split_counts_match_table_5_6() {
    use crate::bus::Port;
    // Operand size, then A1,A0 = 00, 01, 10, 11. Each triple is
    // 32-bit, 16-bit and 8-bit port. (Official [1] table 5-6.)
    let cases = [
        (1, [[1, 1, 1], [1, 1, 1], [1, 1, 1], [1, 1, 1]]),
        (2, [[1, 1, 2], [1, 2, 2], [1, 1, 2], [2, 2, 2]]),
        (4, [[1, 2, 4], [2, 3, 4], [2, 2, 4], [2, 3, 4]]),
    ];
    for (size, rows) in cases {
        for (offset, ports) in rows.into_iter().enumerate() {
            let address = 0x1000 + u32::try_from(offset).unwrap();
            assert_eq!(split_cycle_count(address, size, Port::Long), ports[0]);
            assert_eq!(split_cycle_count(address, size, Port::Word), ports[1]);
            assert_eq!(split_cycle_count(address, size, Port::Byte), ports[2]);
        }
    }
    assert_eq!(split_cycle_count(0x1000, 4, Port::Long), 1);
    assert_eq!(split_cycle_count(0x1000, 4, Port::Word), 2);
    assert_eq!(split_cycle_count(0x1000, 4, Port::Byte), 4);
}

#[test]
fn a_sixteen_bit_port_splits_an_aligned_prefetch() {
    let mut cpu = Cpu::new(0x1000);
    let _ = cpu.run(1);
    run_until_waiting(&mut cpu);
    cpu.complete_waiting_transfer(0x1111_0000, crate::bus::Port::Word);
    assert!(cpu.bus.transfer.is_some());
    assert_eq!(cpu.bus.transfer.unwrap().bytes_left, 2);
    run_until_waiting(&mut cpu);
    cpu.complete_waiting_transfer(0x2222_0000, crate::bus::Port::Word);
    assert!(cpu.bus.transfer.is_none());
    assert_eq!(cpu.bus.pipe.holding, 0x1111_2222);
    assert_eq!(cpu.bus.pipe.holding_address, 0x1000);
}

#[test]
fn an_eight_bit_port_splits_an_aligned_prefetch() {
    let mut cpu = Cpu::new(0x1000);
    let _ = cpu.run(1);
    run_until_waiting(&mut cpu);
    cpu.complete_waiting_transfer(0x1100_0000, crate::bus::Port::Byte);
    assert_eq!(cpu.bus.transfer.unwrap().bytes_left, 3);
    run_until_waiting(&mut cpu);
    cpu.complete_waiting_transfer(0x2200_0000, crate::bus::Port::Byte);
    run_until_waiting(&mut cpu);
    cpu.complete_waiting_transfer(0x3300_0000, crate::bus::Port::Byte);
    run_until_waiting(&mut cpu);
    cpu.complete_waiting_transfer(0x4400_0000, crate::bus::Port::Byte);
    assert!(cpu.bus.transfer.is_none());
    assert_eq!(cpu.bus.pipe.holding, 0x1122_3344);
}

#[test]
fn a_misaligned_long_read_on_a_long_port_takes_two_cycles() {
    let mut cpu = Cpu::new(0x1000);
    cpu.bus.open(crate::bus::BusUnit::read_request(
        0x0403,
        Size::Long,
        FC_SUPERVISOR_DATA,
    ));
    run_until_waiting(&mut cpu);
    let first = cpu.waiting_transfer().unwrap();
    assert_eq!(first.driven_address(), 0x0403);
    assert_eq!(first.cycle_bytes(crate::bus::Port::Long), 1);
    cpu.complete_waiting_transfer(0x0000_00A1, crate::bus::Port::Long);
    assert_eq!(cpu.bus.transfer.unwrap().data, 0xA100_0000);
    run_until_waiting(&mut cpu);
    let second = cpu.waiting_transfer().unwrap();
    assert_eq!(second.driven_address(), 0x0404);
    assert_eq!(second.bytes_left, 3);
    cpu.complete_waiting_transfer(0xB2C3_D400, crate::bus::Port::Long);
    assert!(cpu.bus.transfer.is_none());
}

#[test]
fn a_split_write_exposes_the_bytes_of_each_cycle() {
    let mut cpu = Cpu::new(0x1000);
    cpu.bus.open(crate::bus::BusUnit::write_request(
        0x0400,
        Size::Long,
        FC_SUPERVISOR_DATA,
        0xA1B2_C3D4,
    ));
    run_until_waiting(&mut cpu);
    let first = cpu.waiting_transfer().unwrap();
    assert_eq!(
        first.cycle_write_bytes(crate::bus::Port::Word),
        [0xA1, 0xB2, 0, 0]
    );
    cpu.complete_waiting_transfer(0, crate::bus::Port::Word);
    run_until_waiting(&mut cpu);
    let second = cpu.waiting_transfer().unwrap();
    assert_eq!(second.driven_address(), 0x0402);
    assert_eq!(
        second.cycle_write_bytes(crate::bus::Port::Word),
        [0xC3, 0xD4, 0, 0]
    );
    cpu.complete_waiting_transfer(0, crate::bus::Port::Word);
    assert!(cpu.bus.transfer.is_none());
}

#[test]
fn a_cut_between_split_cycles_resumes_the_same_operand() {
    let mut cpu = Cpu::new(0x1000);
    let _ = cpu.run(1);
    run_until_waiting(&mut cpu);
    cpu.complete_waiting_transfer(0x1111_0000, crate::bus::Port::Word);
    let saved = save(&cpu);
    let mut resumed = restore(&saved);
    assert_eq!(resumed.bus.transfer.unwrap().bytes_left, 2);
    assert_eq!(resumed.bus.transfer.unwrap().address, 0x1002);
    run_until_waiting(&mut resumed);
    resumed.complete_waiting_transfer(0x2222_0000, crate::bus::Port::Word);
    assert_eq!(resumed.bus.pipe.holding, 0x1111_2222);
}

#[test]
fn the_rmw_lock_holds_with_no_transfer_open() {
    let mut cpu = Cpu::new(0x1000);
    cpu.lock_rmw();
    cpu.bus.open(crate::bus::BusUnit::read_request(
        0x0400,
        Size::Byte,
        FC_SUPERVISOR_DATA,
    ));
    run_until_waiting(&mut cpu);
    assert!(cpu.rmw_locked());
    cpu.complete_waiting_transfer(0x8000_0000, crate::bus::Port::Long);
    assert!(cpu.bus.transfer.is_none());
    assert!(cpu.rmw_locked());
    let run = cpu.run(8);
    assert_eq!(run.clocks, 8);
    assert!(cpu.bus.transfer.is_none());
    assert!(cpu.rmw_locked());
    cpu.bus.open(crate::bus::BusUnit::write_request(
        0x0400,
        Size::Byte,
        FC_SUPERVISOR_DATA,
        0x80,
    ));
    run_until_waiting(&mut cpu);
    assert!(cpu.rmw_locked());
    cpu.complete_waiting_transfer(0, crate::bus::Port::Long);
    cpu.unlock_rmw();
    assert!(!cpu.rmw_locked());
}

#[test]
fn a_cut_while_the_rmw_lock_is_held_keeps_the_lock() {
    let mut cpu = Cpu::new(0x1000);
    cpu.lock_rmw();
    let saved = save(&cpu);
    let resumed = restore(&saved);
    assert!(resumed.rmw_locked());
    assert!(resumed.bus.transfer.is_none());
}

#[test]
fn a_cut_keeps_the_default_pending_fields() {
    let cpu = Cpu::new(0x1000);
    let resumed = restore(&save(&cpu));
    assert_eq!(resumed.pending, crate::pending::Pending::idle());
}

#[test]
fn a_cut_keeps_the_pending_fields_later_steps_need() {
    let mut cpu = Cpu::new(0x1000);
    cpu.pending.ipl = 6;
    cpu.pending.ipl_previous = 3;
    cpu.pending.interrupt_pending = true;
    cpu.pending.trace_pending = true;
    cpu.pending.reset_step = crate::pending::RESET_SSP;
    cpu.pending.exception_step = crate::pending::EXCEPTION_STACK;
    cpu.pending.vector = 25;
    cpu.pending.frame = 2;
    cpu.pending.frame_left = 4;
    cpu.pending.saved_sr = 0x2700;
    cpu.pending.saved_pc = 0x2000;
    cpu.pending.instruction_address = 0x2100;
    cpu.pending.vector_data = 0x0000_1234;
    cpu.pending.pending_clocks = 300;
    cpu.pending.cas2_address = 0x3000;
    cpu.pending.cas_compare = 0x1111_1111;
    cpu.pending.cas2_compare = 0x2222_2222;
    cpu.pending.cas_update = 0x3333_3333;
    cpu.pending.cas2_update = 0x4444_4444;
    cpu.sequencer.words[4] = 0xABCD;
    cpu.sequencer.word_addresses[4] = 0x1008;
    cpu.sequencer.word_count = 5;
    let resumed = restore(&save(&cpu));
    assert_eq!(resumed.pending, cpu.pending);
    assert_eq!(resumed.sequencer.words[4], 0xABCD);
    assert_eq!(resumed.sequencer.word_addresses[4], 0x1008);
    assert_eq!(resumed.sequencer.word_count, 5);
}

#[test]
fn prefetch_does_not_start_while_the_rmw_lock_is_held() {
    let mut cpu = Cpu::new(0x1000);
    cpu.lock_rmw();
    let run = cpu.run(16);
    assert_eq!(run.clocks, 16);
    assert!(cpu.bus.transfer.is_none());
    cpu.unlock_rmw();
    let _ = cpu.run(1);
    assert!(cpu.bus.transfer.is_some());
}

#[test]
fn reset_reads_the_stack_pointer_and_the_program_counter() {
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.d[0] = 0x1111_1111;
    cpu.registers.a[0] = 0x2222_2222;
    cpu.registers.sr |= 0x001F;
    cpu.registers.vbr = 0x8000;
    cpu.registers.cacr = 1;
    cpu.registers.stopped = true;
    cpu.lock_rmw();
    cpu.begin_reset();
    assert_eq!(cpu.registers.sr, 0x271F);
    assert_eq!(cpu.registers.d[0], 0x1111_1111);
    assert_eq!(cpu.registers.a[0], 0x2222_2222);
    assert_eq!(cpu.registers.vbr, 0);
    assert_eq!(cpu.registers.cacr, 0);
    assert!(!cpu.registers.stopped);
    assert!(!cpu.rmw_locked());
    assert_eq!(cpu.pending.reset_step, crate::pending::RESET_SSP);
    run_until_waiting(&mut cpu);
    let first = cpu.waiting_transfer().unwrap();
    assert_eq!(first.driven_address(), 0);
    assert_eq!(first.function_code, FC_SUPERVISOR_PROGRAM);
    assert!(!first.write);
    cpu.complete_waiting_transfer(0x0000_2000, crate::bus::Port::Long);
    assert_eq!(cpu.registers.a[7], 0x0000_2000);
    assert_eq!(cpu.pending.reset_step, crate::pending::RESET_PC);
    run_until_waiting(&mut cpu);
    let second = cpu.waiting_transfer().unwrap();
    assert_eq!(second.driven_address(), 4);
    cpu.complete_waiting_transfer(0x0000_0400, crate::bus::Port::Long);
    assert_eq!(cpu.registers.pc, 0x0000_0400);
    assert_eq!(cpu.pending.reset_step, crate::pending::RESET_IDLE);
    run_until_waiting(&mut cpu);
    let fetch = cpu.waiting_transfer().unwrap();
    assert_eq!(fetch.driven_address(), 0x0000_0400);
    assert_eq!(fetch.purpose, crate::bus::PURPOSE_PREFETCH);
}

#[test]
fn a_cut_between_the_reset_vector_reads_resumes_the_second_read() {
    let mut cpu = Cpu::new(0x1000);
    cpu.begin_reset();
    run_until_waiting(&mut cpu);
    cpu.complete_waiting_transfer(0x0000_2000, crate::bus::Port::Long);
    let mut resumed = restore(&save(&cpu));
    assert_eq!(resumed.pending.reset_step, crate::pending::RESET_PC);
    assert_eq!(resumed.registers.a[7], 0x0000_2000);
    run_until_waiting(&mut resumed);
    assert_eq!(resumed.waiting_transfer().unwrap().driven_address(), 4);
}

#[test]
fn reset_from_user_state_keeps_the_user_stack_pointer() {
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.set_sr(0x0000);
    cpu.registers.a[7] = 0x2000;
    cpu.begin_reset();
    assert_eq!(cpu.registers.usp, 0x2000);
    run_until_waiting(&mut cpu);
    cpu.complete_waiting_transfer(0x0000_3000, crate::bus::Port::Long);
    assert_eq!(cpu.registers.a[7], 0x0000_3000);
    assert_eq!(cpu.registers.usp, 0x2000);
}

#[test]
fn reset_from_master_state_keeps_the_master_stack_pointer() {
    let mut cpu = Cpu::new(0x1000);
    cpu.registers
        .set_sr(crate::state::SR_S | crate::state::SR_M | crate::state::SR_I);
    cpu.registers.a[7] = 0x4000;
    cpu.begin_reset();
    assert_eq!(cpu.registers.msp, 0x4000);
    run_until_waiting(&mut cpu);
    cpu.complete_waiting_transfer(0x0000_3000, crate::bus::Port::Long);
    assert_eq!(cpu.registers.a[7], 0x0000_3000);
    assert_eq!(cpu.registers.msp, 0x4000);
}

#[test]
fn a_short_frame_is_stacked_and_the_vector_is_read_through_vbr() {
    let mut memory = Memory::new();
    memory.write_long(0x0080, 0x0000_0500);
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.a[7] = 0x2000;
    cpu.registers.sr = 0x2700;
    cpu.take_exception(
        crate::exception::Vector(32),
        crate::exception::Frame::Short,
        0x0000_1234,
        0,
    );
    serve(&mut cpu, &mut memory);
    assert_eq!(cpu.registers.a[7], 0x1FF8);
    assert_eq!(memory.read_word(0x1FF8), 0x2700);
    assert_eq!(memory.read_long(0x1FFA), 0x0000_1234);
    assert_eq!(memory.read_word(0x1FFE), 0x0080);
    assert_eq!(cpu.registers.pc, 0x0000_0500);
    assert!(cpu.registers.supervisor());
}

#[test]
fn rte_restores_a_short_frame() {
    let mut memory = Memory::new();
    memory.write_word(0x1FF8, 0x2700);
    memory.write_long(0x1FFA, 0x0000_1234);
    memory.write_word(0x1FFE, 0x0080);
    let mut cpu = Cpu::new(0x0500);
    cpu.registers.a[7] = 0x1FF8;
    cpu.registers.set_sr(0x2700);
    cpu.begin_rte(0x0500);
    serve(&mut cpu, &mut memory);
    assert_eq!(cpu.registers.sr, 0x2700);
    assert_eq!(cpu.registers.pc, 0x0000_1234);
    assert_eq!(cpu.registers.a[7], 0x2000);
    assert!(cpu.registers.supervisor());
}

#[test]
fn a_six_word_frame_stacks_the_instruction_address() {
    let mut memory = Memory::new();
    memory.write_long(0x0024, 0x0000_0600);
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.a[7] = 0x2000;
    cpu.registers.set_sr(0x2700);
    cpu.take_exception(
        crate::exception::Vector::TRACE,
        crate::exception::Frame::InstructionAddress,
        0x0000_1236,
        0x0000_1234,
    );
    serve(&mut cpu, &mut memory);
    assert_eq!(cpu.registers.a[7], 0x1FF4);
    assert_eq!(memory.read_word(0x1FF4), 0x2700);
    assert_eq!(memory.read_long(0x1FF6), 0x0000_1236);
    assert_eq!(memory.read_word(0x1FFA), 0x2024);
    assert_eq!(memory.read_long(0x1FFC), 0x0000_1234);
    assert_eq!(cpu.registers.pc, 0x0000_0600);
}

#[test]
fn rte_restores_an_instruction_address_frame() {
    let mut memory = Memory::new();
    memory.write_word(0x1FF4, 0x2700);
    memory.write_long(0x1FF6, 0x0000_1236);
    memory.write_word(0x1FFA, 0x2024);
    memory.write_long(0x1FFC, 0x0000_1234);
    let mut cpu = Cpu::new(0x0500);
    cpu.registers.a[7] = 0x1FF4;
    cpu.registers.set_sr(0x2700);
    cpu.begin_rte(0x0500);
    serve(&mut cpu, &mut memory);
    assert_eq!(cpu.registers.sr, 0x2700);
    assert_eq!(cpu.registers.pc, 0x0000_1236);
    assert_eq!(cpu.registers.a[7], 0x2000);
}

#[test]
fn an_unknown_rte_format_starts_a_format_error() {
    let mut memory = Memory::new();
    memory.write_word(0x1FF8, 0x2700);
    memory.write_long(0x1FFA, 0x0000_1234);
    memory.write_word(0x1FFE, 0x3000);
    memory.write_long(0x0038, 0x0000_0700);
    let mut cpu = Cpu::new(0x0502);
    cpu.registers.a[7] = 0x1FF8;
    cpu.registers.set_sr(0x2700);
    cpu.begin_rte(0x0500);
    serve(&mut cpu, &mut memory);
    assert_eq!(cpu.registers.a[7], 0x1FF0);
    assert_eq!(memory.read_word(0x1FF8), 0x2700);
    assert_eq!(memory.read_long(0x1FFA), 0x0000_1234);
    assert_eq!(memory.read_word(0x1FFE), 0x3000);
    assert_eq!(memory.read_word(0x1FF0), 0x2700);
    assert_eq!(memory.read_long(0x1FF2), 0x0000_0500);
    assert_eq!(memory.read_word(0x1FF6), 0x0038);
    assert_eq!(cpu.registers.pc, 0x0000_0700);
}

#[test]
fn a_nonzero_vbr_offsets_the_vector_read() {
    let mut memory = Memory::new();
    memory.write_long(0x0180, 0x0000_0500);
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.a[7] = 0x2000;
    cpu.registers.vbr = 0x0100;
    cpu.registers.set_sr(0x2700);
    cpu.take_exception(
        crate::exception::Vector(32),
        crate::exception::Frame::Short,
        0x0000_1234,
        0,
    );
    serve(&mut cpu, &mut memory);
    assert_eq!(cpu.registers.pc, 0x0000_0500);
}

#[test]
fn a_cut_while_stacking_resumes_the_next_word() {
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.a[7] = 0x2000;
    cpu.registers.set_sr(0x2700);
    cpu.take_exception(
        crate::exception::Vector(32),
        crate::exception::Frame::Short,
        0x0000_1234,
        0,
    );
    run_until_waiting(&mut cpu);
    cpu.complete_waiting_transfer(0, crate::bus::Port::Long);
    let mut resumed = restore(&save(&cpu));
    assert_eq!(
        resumed.pending.exception_step,
        crate::pending::EXCEPTION_STACK
    );
    assert_eq!(resumed.pending.frame_left, 3);
    assert_eq!(resumed.registers.a[7], 0x1FFE);
    run_until_waiting(&mut resumed);
    assert_eq!(resumed.waiting_transfer().unwrap().driven_address(), 0x1FFC);
}

#[test]
fn rte_in_user_state_stacks_the_rte_address() {
    let mut memory = Memory::new();
    memory.write_long(0x0020, 0x0000_0800);
    let mut cpu = Cpu::new(0x0502);
    cpu.registers.set_sr(0x0000);
    cpu.registers.a[7] = 0x2000;
    cpu.registers.isp = 0x3000;
    cpu.begin_rte(0x0500);
    serve(&mut cpu, &mut memory);
    assert!(cpu.registers.supervisor());
    assert_eq!(cpu.registers.usp, 0x2000);
    assert_eq!(cpu.registers.a[7], 0x2FF8);
    assert_eq!(memory.read_word(0x2FF8), 0x0000);
    assert_eq!(memory.read_long(0x2FFA), 0x0000_0500);
    assert_eq!(memory.read_word(0x2FFE), 0x0020);
    assert_eq!(cpu.registers.pc, 0x0000_0800);
}

#[test]
fn exception_entry_clears_trace_and_keeps_it_on_the_stacked_sr() {
    let mut memory = Memory::new();
    memory.write_long(0x0080, 0x0000_0500);
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.a[7] = 0x2000;
    cpu.registers
        .set_sr(0x2700 | crate::state::SR_T1 | crate::state::SR_T0);
    cpu.take_exception(
        crate::exception::Vector(32),
        crate::exception::Frame::Short,
        0x0000_1234,
        0,
    );
    serve(&mut cpu, &mut memory);
    assert_eq!(
        memory.read_word(0x1FF8),
        0x2700 | crate::state::SR_T1 | crate::state::SR_T0
    );
    assert_eq!(
        cpu.registers.sr & (crate::state::SR_T1 | crate::state::SR_T0),
        0
    );
}

#[test]
fn a_cut_during_rte_resumes_the_next_read() {
    let mut memory = Memory::new();
    memory.write_word(0x1FF8, 0x2700);
    memory.write_long(0x1FFA, 0x0000_1234);
    memory.write_word(0x1FFE, 0x0080);
    let mut cpu = Cpu::new(0x0500);
    cpu.registers.a[7] = 0x1FF8;
    cpu.registers.set_sr(0x2700);
    cpu.begin_rte(0x0500);
    run_until_waiting(&mut cpu);
    let word = memory.read_cycle(cpu.waiting_transfer().unwrap(), crate::bus::Port::Long);
    cpu.complete_waiting_transfer(word, crate::bus::Port::Long);
    let mut resumed = restore(&save(&cpu));
    assert_eq!(
        resumed.pending.exception_step,
        crate::pending::EXCEPTION_RTE
    );
    assert_eq!(resumed.pending.frame_left, 3);
    assert_eq!(resumed.registers.a[7], 0x1FF8);
    run_until_waiting(&mut resumed);
    assert_eq!(resumed.waiting_transfer().unwrap().driven_address(), 0x1FFA);
}
