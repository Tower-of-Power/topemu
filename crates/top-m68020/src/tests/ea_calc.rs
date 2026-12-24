// SPDX-License-Identifier: MPL-2.0
//! Effective-address calculation of the 68000 modes and the brief
//! extension word, run through the continuation contract.

use crate::cpu::Cpu;
use crate::ea::{Effective, Mode, Size, scaled_index, sign_extend_word, step_bytes};
use crate::ext::Index;

const MEM: usize = 1 << 14;

struct Memory {
    bytes: [u8; MEM],
}

impl Memory {
    fn new() -> Self {
        Self { bytes: [0; MEM] }
    }

    fn write_word(&mut self, address: u32, value: u16) {
        let address = (address as usize) & (MEM - 1);
        self.bytes[address..address + 2].copy_from_slice(&value.to_be_bytes());
    }

    fn write_long(&mut self, address: u32, value: u32) {
        let address = (address as usize) & (MEM - 1);
        self.bytes[address..address + 4].copy_from_slice(&value.to_be_bytes());
    }

    fn read_long(&self, address: u32) -> u32 {
        let address = (address as usize) & (MEM - 1);
        u32::from_be_bytes(self.bytes[address..address + 4].try_into().unwrap())
    }
}

fn grant(cpu: &mut Cpu, memory: &Memory) {
    let transfer = cpu.waiting_transfer().expect("waiting transfer");
    cpu.complete_waiting_transfer(
        memory.read_long(transfer.driven_address()),
        crate::bus::Port::Long,
    );
}

fn resolve(cpu: &mut Cpu, memory: &Memory, mode: Mode, size: Size) -> Effective {
    cpu.start_effective_address(mode, size);
    for _ in 0..256 {
        if cpu.effective_ready() {
            return cpu.effective().unwrap();
        }
        let run = cpu.run(8);
        if run.waiting || cpu.waiting_transfer().is_some() {
            grant(cpu, memory);
        }
    }
    panic!("effective address did not finish");
}

#[test]
fn helpers_cover_stack_step_sign_and_scale() {
    assert_eq!(step_bytes(0, Size::Byte), 1);
    assert_eq!(step_bytes(7, Size::Byte), 2);
    assert_eq!(step_bytes(7, Size::Word), 2);
    assert_eq!(step_bytes(7, Size::Long), 4);
    assert_eq!(sign_extend_word(0x8000), 0xFFFF_8000);
    assert_eq!(sign_extend_word(0x7FFF), 0x0000_7FFF);
    let mut registers = crate::state::Registers::reset();
    registers.d[1] = 0xFFFF_FFFE;
    let index = Index {
        address: false,
        register: 1,
        long: false,
        scale: 3,
    };
    assert_eq!(scaled_index(index, &registers), 0xFFFF_FFF0);
}

#[test]
fn register_direct_modes() {
    let memory = Memory::new();
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.d[3] = 0x1111_1111;
    cpu.registers.a[2] = 0x2222_2222;
    assert_eq!(
        resolve(&mut cpu, &memory, Mode::DataRegister(3), Size::Long),
        Effective::DataRegister(3)
    );
    assert_eq!(
        resolve(&mut cpu, &memory, Mode::AddressRegister(2), Size::Word),
        Effective::AddressRegister(2)
    );
}

#[test]
fn indirect_and_stepping_modes() {
    let memory = Memory::new();
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.a[1] = 0x2000;
    cpu.registers.a[7] = 0x3000;
    assert_eq!(
        resolve(&mut cpu, &memory, Mode::Indirect(1), Size::Word),
        Effective::Memory(0x2000)
    );
    assert_eq!(
        resolve(&mut cpu, &memory, Mode::PostIncrement(1), Size::Word),
        Effective::Memory(0x2000)
    );
    assert_eq!(cpu.registers.a[1], 0x2002);
    assert_eq!(
        resolve(&mut cpu, &memory, Mode::PostIncrement(7), Size::Byte),
        Effective::Memory(0x3000)
    );
    assert_eq!(cpu.registers.a[7], 0x3002);
    cpu.registers.a[7] = 0x3002;
    assert_eq!(
        resolve(&mut cpu, &memory, Mode::PreDecrement(7), Size::Byte),
        Effective::Memory(0x3000)
    );
    assert_eq!(cpu.registers.a[7], 0x3000);
    cpu.registers.a[1] = 0x2002;
    assert_eq!(
        resolve(&mut cpu, &memory, Mode::PreDecrement(1), Size::Long),
        Effective::Memory(0x1FFE)
    );
    assert_eq!(cpu.registers.a[1], 0x1FFE);
}

#[test]
fn displacement_absolute_and_immediate() {
    let mut memory = Memory::new();
    memory.write_word(0x1000, 0x0010);
    memory.write_word(0x1002, 0x8000);
    memory.write_long(0x1004, 0x0001_2340);
    memory.write_long(0x1008, 0xAABB_CCDD);
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.a[0] = 0x2000;
    assert_eq!(
        resolve(&mut cpu, &memory, Mode::Displacement(0), Size::Word),
        Effective::Memory(0x2010)
    );
    assert_eq!(cpu.registers.pc, 0x1002);
    assert_eq!(
        resolve(&mut cpu, &memory, Mode::AbsoluteShort, Size::Byte),
        Effective::Memory(0xFFFF_8000)
    );
    assert_eq!(
        resolve(&mut cpu, &memory, Mode::AbsoluteLong, Size::Long),
        Effective::Memory(0x0001_2340)
    );
    cpu.registers.pc = 0x1008;
    cpu.bus.pipe = crate::bus::Pipe::empty(0x1008);
    cpu.bus.pipe.holding_valid = false;
    assert_eq!(
        resolve(&mut cpu, &memory, Mode::Immediate, Size::Long),
        Effective::Immediate(0xAABB_CCDD)
    );
}

#[test]
fn immediate_byte_and_word() {
    let mut memory = Memory::new();
    memory.write_word(0x1000, 0x12AB);
    memory.write_word(0x1002, 0xCDEF);
    let mut cpu = Cpu::new(0x1000);
    assert_eq!(
        resolve(&mut cpu, &memory, Mode::Immediate, Size::Byte),
        Effective::Immediate(0xAB)
    );
    assert_eq!(
        resolve(&mut cpu, &memory, Mode::Immediate, Size::Word),
        Effective::Immediate(0xCDEF)
    );
}

#[test]
fn memory_modes_at_each_size() {
    let memory = Memory::new();
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.a[1] = 0x2000;
    for size in [Size::Byte, Size::Word, Size::Long] {
        cpu.registers.a[1] = 0x2000;
        assert_eq!(
            resolve(&mut cpu, &memory, Mode::Indirect(1), size),
            Effective::Memory(0x2000)
        );
        cpu.registers.a[1] = 0x2000;
        assert_eq!(
            resolve(&mut cpu, &memory, Mode::PostIncrement(1), size),
            Effective::Memory(0x2000)
        );
        assert_eq!(cpu.registers.a[1], 0x2000 + size.bytes());
    }
}

#[test]
fn brief_index_uses_scale_and_word_sign() {
    let mut memory = Memory::new();
    // Brief: D1.W, scale 4, displacement +4. Word 0x1404?
    // bits: D/A=0, reg=1 (001), W/L=0, scale=2 (10), bit8=0, d8=4
    // 0001 0 10 0 00000100 = 0x1404
    memory.write_word(0x1000, 0x1404);
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.a[2] = 0x2000;
    cpu.registers.d[1] = 0x0000_0003;
    assert_eq!(
        resolve(&mut cpu, &memory, Mode::Indexed(2), Size::Long),
        Effective::Memory(0x2000 + 4 + 3 * 4)
    );

    memory.write_word(0x1002, 0x1C04);
    // scale 8: bits 10-9 = 11, D1.W, d8=4 → 0001 0 11 0 00000100 = 0x1604
    memory.write_word(0x1002, 0x1604);
    cpu.registers.d[1] = 0xFFFF_FFFE;
    cpu.bus.pipe = crate::bus::Pipe::empty(0x1002);
    cpu.registers.pc = 0x1002;
    assert_eq!(
        resolve(&mut cpu, &memory, Mode::Indexed(2), Size::Word),
        Effective::Memory(
            0x2000u32
                .wrapping_add(4)
                .wrapping_add(0u32.wrapping_sub(2).wrapping_shl(3))
        )
    );
}

#[test]
fn every_scale_and_long_index() {
    let mut memory = Memory::new();
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.a[0] = 0x100;
    cpu.registers.a[3] = 5;
    for scale in 0..4u16 {
        // A3.L, given scale, d8=0: 1 011 1 ss 0 00000000
        let extension = 0xB800 | (scale << 9);
        memory.write_word(0x1000, extension);
        cpu.registers.pc = 0x1000;
        cpu.bus.pipe = crate::bus::Pipe::empty(0x1000);
        cpu.bus.transfer = None;
        let expected = 0x100 + (5u32 << scale);
        assert_eq!(
            resolve(&mut cpu, &memory, Mode::Indexed(0), Size::Byte),
            Effective::Memory(expected),
            "scale {scale}"
        );
    }
}

#[test]
fn pc_relative_uses_the_extension_word_address() {
    let mut memory = Memory::new();
    memory.write_word(0x1000, 0x0010);
    // brief PC index: D0.L, scale 1, d8=2 → 0 000 1 00 0 00000010 = 0x0802
    memory.write_word(0x1002, 0x0802);
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.d[0] = 4;
    assert_eq!(
        resolve(&mut cpu, &memory, Mode::PcDisplacement, Size::Word),
        Effective::Memory(0x1010)
    );
    assert_eq!(
        resolve(&mut cpu, &memory, Mode::PcIndexed, Size::Word),
        Effective::Memory(0x1002 + 2 + 4)
    );
}

#[test]
fn address_wraps_on_the_driven_bus() {
    let memory = Memory::new();
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.a[4] = 0x0100_0020;
    assert_eq!(
        resolve(&mut cpu, &memory, Mode::Indirect(4), Size::Long),
        Effective::Memory(0x0100_0020)
    );
    assert_eq!(0x0100_0020 & crate::bus::DRIVEN_ADDRESS_MASK, 0x0000_0020);
}

#[test]
fn a_cut_during_extension_fetch_resumes_the_same_address() {
    let mut memory = Memory::new();
    memory.write_word(0x1000, 0x0008);
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.a[5] = 0x2200;
    cpu.start_effective_address(Mode::Displacement(5), Size::Word);
    let opened = cpu.run(4);
    assert!(!opened.waiting);
    assert!(cpu.bus.transfer.is_some());
    for _ in 0..8 {
        if cpu.waiting_transfer().is_some() {
            break;
        }
        let _ = cpu.run(1);
    }
    assert!(cpu.waiting_transfer().is_some());
    let mut resumed = cpu;
    grant(&mut resumed, &memory);
    for _ in 0..64 {
        if resumed.effective_ready() {
            break;
        }
        let run = resumed.run(8);
        if run.waiting || resumed.waiting_transfer().is_some() {
            grant(&mut resumed, &memory);
        }
    }
    assert_eq!(resumed.effective(), Some(Effective::Memory(0x2208)));
}
