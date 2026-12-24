// SPDX-License-Identifier: MPL-2.0
//! The execution contract: one open transfer, a cut at any clock, and a
//! device that sees an access once, at completion.

use top_state::{Pod, Put};

use crate::bus::{FC_SUPERVISOR_DATA, FC_SUPERVISOR_PROGRAM, TRANSFER_CLOCKS};
use crate::cpu::Cpu;
use crate::ea::{Mode, Size};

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
