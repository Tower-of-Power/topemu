// SPDX-License-Identifier: MPL-2.0
//! Effective-address calculation of the 68000 modes, the brief
//! extension word and the full extension word, run through the
//! continuation contract.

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

fn full_word(base_suppressed: bool, index_suppressed: bool, bd: u16, iis: u16) -> u16 {
    0x0100
        | (u16::from(base_suppressed) << 7)
        | (u16::from(index_suppressed) << 6)
        | (bd << 4)
        | iis
}

#[test]
fn full_base_displacement_adds_the_scaled_index() {
    let mut memory = Memory::new();
    // Full, D0.W, BD word, no indirect: 0000 000 1 00 0 0 10 0 000 = 0x0120
    memory.write_word(0x1000, full_word(false, false, 2, 0));
    memory.write_word(0x1002, 0x0010);
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.a[1] = 0x2000;
    cpu.registers.d[0] = 3;
    assert_eq!(
        resolve(&mut cpu, &memory, Mode::Indexed(1), Size::Long),
        Effective::Memory(0x2013)
    );
}

#[test]
fn suppressed_base_and_index_count_as_zero() {
    let mut memory = Memory::new();
    memory.write_word(0x1000, full_word(true, true, 2, 0));
    memory.write_word(0x1002, 0x0040);
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.a[1] = 0x2000;
    cpu.registers.d[0] = 3;
    assert_eq!(
        resolve(&mut cpu, &memory, Mode::Indexed(1), Size::Word),
        Effective::Memory(0x0040)
    );
}

#[test]
fn memory_indirect_preindex_reads_the_pointer_then_adds_the_outer_displacement() {
    let mut memory = Memory::new();
    // Preindexed, OD word: I/IS = 2
    memory.write_word(0x1000, full_word(false, false, 1, 2));
    memory.write_word(0x1002, 0x0008);
    memory.write_long(0x2004, 0x3000);
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.a[2] = 0x2000;
    cpu.registers.d[0] = 4;
    cpu.start_effective_address(Mode::Indexed(2), Size::Long);
    let mut saw_data_read = false;
    for _ in 0..256 {
        if cpu.effective_ready() {
            break;
        }
        if let Some(transfer) = cpu.waiting_transfer() {
            if transfer.purpose == crate::bus::PURPOSE_DATA {
                assert_eq!(transfer.function_code, crate::bus::FC_SUPERVISOR_DATA);
                saw_data_read = true;
            }
            grant(&mut cpu, &memory);
            continue;
        }
        let _ = cpu.run(8);
    }
    assert!(saw_data_read);
    assert_eq!(cpu.effective(), Some(Effective::Memory(0x3008)));
}

#[test]
fn memory_indirect_postindex_adds_the_index_after_the_pointer() {
    let mut memory = Memory::new();
    // Postindexed, OD word: I/IS = 6
    memory.write_word(0x1000, full_word(false, false, 1, 6));
    memory.write_word(0x1002, 0x0008);
    memory.write_long(0x2000, 0x3000);
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.a[2] = 0x2000;
    cpu.registers.d[0] = 4;
    assert_eq!(
        resolve(&mut cpu, &memory, Mode::Indexed(2), Size::Long),
        Effective::Memory(0x300C)
    );
}

#[test]
fn pc_relative_indirect_reads_program_space() {
    let mut memory = Memory::new();
    memory.write_word(0x1000, full_word(false, true, 2, 2));
    memory.write_word(0x1002, 0x0020);
    memory.write_word(0x1004, 0x0004);
    memory.write_long(0x1020, 0x2800);
    let mut cpu = Cpu::new(0x1000);
    cpu.start_effective_address(Mode::PcIndexed, Size::Long);
    let mut saw_program_read = false;
    for _ in 0..256 {
        if cpu.effective_ready() {
            break;
        }
        if let Some(transfer) = cpu.waiting_transfer() {
            if transfer.purpose == crate::bus::PURPOSE_DATA {
                assert_eq!(transfer.function_code, crate::bus::FC_SUPERVISOR_PROGRAM);
                saw_program_read = true;
            }
            grant(&mut cpu, &memory);
            continue;
        }
        let _ = cpu.run(8);
    }
    assert!(saw_program_read);
    assert_eq!(cpu.effective(), Some(Effective::Memory(0x2804)));
}

#[test]
fn every_legal_full_extension_computes_an_address() {
    let mut memory = Memory::new();
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.a[0] = 0x2000;
    cpu.registers.d[0] = 0x40;
    for pc in [false, true] {
        for base_suppressed in [false, true] {
            for index_suppressed in [false, true] {
                for bd in 1..=3u16 {
                    let selects: &[u16] = if index_suppressed {
                        &[0, 1, 2, 3]
                    } else {
                        &[0, 1, 2, 3, 5, 6, 7]
                    };
                    for &iis in selects {
                        memory.write_word(
                            0x1000,
                            full_word(base_suppressed, index_suppressed, bd, iis),
                        );
                        let mut cursor = 0x1002;
                        let bd_value = if bd == 1 { 0 } else { 0x0200 };
                        if bd == 2 {
                            memory.write_word(cursor, 0x0200);
                            cursor += 2;
                        } else if bd == 3 {
                            memory.write_long(cursor, 0x0000_0200);
                            cursor += 4;
                        }
                        if matches!(iis, 2 | 6) {
                            memory.write_word(cursor, 0x0008);
                        } else if matches!(iis, 3 | 7) {
                            memory.write_long(cursor, 8);
                        }
                        let base = if base_suppressed {
                            0
                        } else if pc {
                            0x1000
                        } else {
                            0x2000
                        };
                        let index = if index_suppressed { 0 } else { 0x40 };
                        let outer = match iis {
                            2 | 3 | 6 | 7 => 8,
                            _ => 0,
                        };
                        let intermediate = match iis {
                            0 => None,
                            1..=3 if !index_suppressed => Some(base + bd_value + index),
                            _ => Some(base + bd_value),
                        };
                        let expected = match iis {
                            0 => base + bd_value + index,
                            5..=7 => 0x3000 + index + outer,
                            _ => 0x3000 + outer,
                        };
                        cpu.registers.pc = 0x1000;
                        cpu.bus.pipe = crate::bus::Pipe::empty(0x1000);
                        cpu.bus.transfer = None;
                        let mode = if pc {
                            Mode::PcIndexed
                        } else {
                            Mode::Indexed(0)
                        };
                        cpu.start_effective_address(mode, Size::Long);
                        let mut got = None;
                        for _ in 0..256 {
                            if cpu.effective_ready() {
                                got = cpu.effective();
                                break;
                            }
                            if let Some(transfer) = cpu.waiting_transfer() {
                                if transfer.purpose == crate::bus::PURPOSE_DATA {
                                    assert_eq!(
                                        Some(transfer.driven_address()),
                                        intermediate,
                                        "pc {pc} bs {base_suppressed} is {index_suppressed} bd {bd} iis {iis}"
                                    );
                                    memory.write_long(transfer.driven_address(), 0x3000);
                                }
                                grant(&mut cpu, &memory);
                                continue;
                            }
                            let _ = cpu.run(8);
                        }
                        assert_eq!(
                            got,
                            Some(Effective::Memory(expected)),
                            "pc {pc} bs {base_suppressed} is {index_suppressed} bd {bd} iis {iis}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn a_reserved_full_extension_is_unsupported() {
    let mut memory = Memory::new();
    memory.write_word(0x1000, 0x0100);
    let mut cpu = Cpu::new(0x1000);
    cpu.start_effective_address(Mode::Indexed(0), Size::Long);
    for _ in 0..64 {
        if cpu.waiting_transfer().is_some() {
            grant(&mut cpu, &memory);
        } else {
            let _ = cpu.run(8);
        }
        if cpu.sequencer.place == 3 {
            break;
        }
    }
    assert_eq!(cpu.sequencer.place, 3);
    assert!(!cpu.effective_ready());
    assert!(cpu.effective().is_none());
}

#[test]
fn a_cut_during_the_indirect_read_resumes_the_same_address() {
    let mut memory = Memory::new();
    memory.write_word(0x1000, full_word(false, false, 1, 1));
    memory.write_long(0x2004, 0x3000);
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.a[0] = 0x2000;
    cpu.registers.d[0] = 4;
    cpu.start_effective_address(Mode::Indexed(0), Size::Long);
    for _ in 0..128 {
        if let Some(transfer) = cpu.waiting_transfer() {
            if transfer.purpose == crate::bus::PURPOSE_DATA {
                break;
            }
            grant(&mut cpu, &memory);
            continue;
        }
        let _ = cpu.run(8);
    }
    assert_eq!(
        cpu.waiting_transfer().unwrap().purpose,
        crate::bus::PURPOSE_DATA
    );
    let mut resumed = cpu;
    grant(&mut resumed, &memory);
    for _ in 0..64 {
        if resumed.effective_ready() {
            break;
        }
        if resumed.waiting_transfer().is_some() {
            grant(&mut resumed, &memory);
        } else {
            let _ = resumed.run(8);
        }
    }
    assert_eq!(resumed.effective(), Some(Effective::Memory(0x3000)));
}

#[test]
fn a_displacement_address_resolves_while_a_prefetch_waits() {
    let mut memory = Memory::new();
    memory.write_word(0x1000, 0x0010);
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.a[5] = 0x2200;
    cpu.start_effective_address(Mode::Displacement(5), Size::Word);
    for _ in 0..64 {
        if cpu.waiting_transfer().is_some() {
            grant(&mut cpu, &memory);
            break;
        }
        let _ = cpu.run(8);
    }
    for _ in 0..64 {
        if cpu.effective_ready() {
            break;
        }
        let _ = cpu.run(8);
    }
    assert!(cpu.effective_ready());
    assert_eq!(cpu.effective(), Some(Effective::Memory(0x2210)));
    let waiting = cpu
        .waiting_transfer()
        .expect("second prefetch still waiting");
    assert_eq!(waiting.purpose, crate::bus::PURPOSE_PREFETCH);
}

#[test]
fn a_negative_base_displacement_sign_extends() {
    let mut memory = Memory::new();
    memory.write_word(0x1000, full_word(false, true, 2, 0));
    memory.write_word(0x1002, 0xFFF0);
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.a[1] = 0x2000;
    assert_eq!(
        resolve(&mut cpu, &memory, Mode::Indexed(1), Size::Word),
        Effective::Memory(0x1FF0)
    );
}
