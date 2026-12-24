// SPDX-License-Identifier: MPL-2.0
//! The execution contract: one open transfer, a cut at any clock, and a
//! device that sees a read once.

use crate::bus::{FC_SUPERVISOR_PROGRAM, TRANSFER_CLOCKS};
use crate::cpu::Cpu;
use crate::ea::{Mode, Size};

const MEM: usize = 1 << 14;

struct Memory {
    bytes: [u8; MEM],
    reads: u32,
}

impl Memory {
    fn new() -> Self {
        Self {
            bytes: [0; MEM],
            reads: 0,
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
}

fn grant(cpu: &mut Cpu, memory: &mut Memory) {
    let transfer = cpu.waiting_transfer().expect("waiting transfer");
    assert!(!transfer.write);
    assert_eq!(transfer.size, 4);
    assert_eq!(transfer.function_code, FC_SUPERVISOR_PROGRAM);
    let data = memory.read_long(transfer.driven_address());
    cpu.complete_waiting_transfer(data);
}

#[test]
fn prefetch_reads_an_aligned_long_word() {
    let mut memory = Memory::new();
    memory.write_long(0x1000, 0x1111_2222);
    let mut cpu = Cpu::new(0x1000);
    let first = cpu.run(8);
    assert!(first.waiting);
    let transfer = cpu.waiting_transfer().unwrap();
    assert_eq!(transfer.address, 0x1000);
    assert_eq!(transfer.driven_address(), 0x1000);
    grant(&mut cpu, &mut memory);
    assert_eq!(memory.reads, 1);
    let run = cpu.run(u32::from(TRANSFER_CLOCKS));
    assert_eq!(run.clocks, u32::from(TRANSFER_CLOCKS));
    assert!(!run.waiting);
    assert!(cpu.bus.pipe.holding_valid);
    assert_eq!(cpu.bus.pipe.holding, 0x1111_2222);
    assert!(cpu.bus.transfer.is_none());
}

#[test]
fn at_most_one_transfer_is_open() {
    let mut cpu = Cpu::new(0x2000);
    cpu.start_effective_address(Mode::AbsoluteLong, Size::Long);
    let _ = cpu.run(32);
    assert!(cpu.waiting_transfer().is_some());
    let again = cpu.run(32);
    assert_eq!(again.clocks, 0);
    assert!(again.waiting);
    assert!(cpu.bus.transfer.is_some());
}

#[test]
fn a_cut_in_the_middle_of_a_transfer_resumes_without_a_second_read() {
    let mut memory = Memory::new();
    memory.write_long(0x3000, 0xABCD_EF01);
    let mut cpu = Cpu::new(0x3000);
    assert!(cpu.run(4).waiting);
    grant(&mut cpu, &mut memory);
    assert_eq!(memory.reads, 1);
    let partial = cpu.run(1);
    assert_eq!(partial.clocks, 1);
    assert!(!partial.waiting);
    assert_eq!(cpu.bus.transfer.unwrap().clocks_left, TRANSFER_CLOCKS - 1);

    let mut resumed = cpu;
    let rest = resumed.run(u32::from(TRANSFER_CLOCKS - 1));
    assert_eq!(rest.clocks, u32::from(TRANSFER_CLOCKS - 1));
    assert_eq!(memory.reads, 1);
    assert!(resumed.bus.pipe.holding_valid);
    assert_eq!(resumed.bus.pipe.holding, 0xABCD_EF01);
}

#[test]
fn a_cut_while_waiting_for_a_grant_does_not_touch_the_device() {
    let mut memory = Memory::new();
    memory.write_long(0x1800, 0x0102_0304);
    let mut cpu = Cpu::new(0x1800);
    assert!(cpu.run(2).waiting);
    assert_eq!(memory.reads, 0);
    let mut resumed = cpu;
    grant(&mut resumed, &mut memory);
    assert_eq!(memory.reads, 1);
    let _ = resumed.run(u32::from(TRANSFER_CLOCKS));
    assert_eq!(resumed.bus.pipe.holding, 0x0102_0304);
}

#[test]
fn an_odd_word_pc_still_fetches_the_aligned_long_word() {
    let mut memory = Memory::new();
    memory.write_long(0x2800, 0xAAAA_BBBB);
    let mut cpu = Cpu::new(0x2802);
    assert!(cpu.run(4).waiting);
    let transfer = cpu.waiting_transfer().unwrap();
    assert_eq!(transfer.address, 0x2800);
    grant(&mut cpu, &mut memory);
    let _ = cpu.run(u32::from(TRANSFER_CLOCKS));
    assert_eq!(memory.reads, 1);
    assert_eq!(cpu.bus.pipe.holding_address, 0x2800);
    let (word, address) = cpu.bus.pipe.peek().expect("pipe word");
    assert_eq!(address, 0x2802);
    assert_eq!(word, 0xBBBB);
}

#[test]
fn driven_address_wraps_at_24_bits() {
    let mut cpu = Cpu::new(0x0100_1000);
    assert!(cpu.run(1).waiting);
    let transfer = cpu.waiting_transfer().unwrap();
    assert_eq!(transfer.address, 0x0100_1000);
    assert_eq!(transfer.driven_address(), 0x0000_1000);
}
