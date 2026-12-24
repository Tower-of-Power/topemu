// SPDX-License-Identifier: MPL-2.0
//! Decode tables and interface registers.

use top_rsp::{Interrupt, LoadStore, Op, Ram, Registers, Sp, VectorOp, decode, offset, sp};

#[test]
fn decode_rows() {
    assert_eq!(decode(0), Op::Sll);
    assert_eq!(decode(13), Op::Break);
    // No multiply, divide or 64-bit operation exists on this core.
    for funct in [24, 26, 45, 56] {
        assert_eq!(decode(funct), Op::Rsvd);
    }
    assert_eq!(decode(39 << 26), Op::Lwu);
    assert_eq!(decode(16 << 26 | 4 << 21), Op::Mtc0);
    assert_eq!(decode(18 << 26 | 2 << 21), Op::Cfc2);
    assert_eq!(decode(18 << 26 | 1 << 25), Op::Vector(VectorOp::Vmulf));
    assert_eq!(
        decode(18 << 26 | 1 << 25 | 0x3f),
        Op::Vector(VectorOp::Vnull)
    );
    assert_eq!(decode(50 << 26 | 4 << 11), Op::Load(LoadStore::Quad));
    assert_eq!(decode(58 << 26 | 10 << 11), Op::Store(LoadStore::Wrap));
    assert_eq!(decode(50 << 26 | 12 << 11), Op::Rsvd);
    assert_eq!((offset(0x3f), offset(0x40), offset(0x7f)), (63, -64, -1));
}

#[test]
fn status_command_pairs() {
    let mut sp = Sp::default();
    assert_eq!(sp.status, sp::status::HALT);
    let both = sp::command::CLEAR_HALT | sp::command::SET_HALT;
    assert_eq!(sp.write_status(both), Interrupt::Unchanged);
    assert_eq!(sp.status, sp::status::HALT);
    sp.write_status(sp::command::CLEAR_HALT | sp::command::SET_SIGNAL0 << 14);
    assert_eq!(sp.status, sp::status::SIGNAL0 << 7);
    assert_eq!(
        sp.write_status(sp::command::SET_INTERRUPT),
        Interrupt::Raise
    );
    assert_eq!(
        sp.write_status(sp::command::CLEAR_INTERRUPT),
        Interrupt::Clear
    );
}

#[test]
fn only_break_sets_the_broke_bit() {
    let mut sp = Sp::default();
    sp.write_status(sp::command::SET_HALT | sp::command::SET_INTERRUPT_ON_BREAK);
    assert_eq!(sp.status & sp::status::BROKE, 0);
    assert!(sp.on_break());
    assert_eq!(
        sp.status,
        sp::status::HALT | sp::status::BROKE | sp::status::INTERRUPT_ON_BREAK
    );
}

#[test]
fn semaphore() {
    // sp_memory/mod.rs: any written value releases it.
    let mut sp = Sp::default();
    for value in [0, 1, u32::MAX] {
        sp.write(7, value);
        assert_eq!([sp.read(7), sp.read(7), sp.read(7)], [0, 1, 1]);
    }
}

/// Main memory of 128 KiB.
struct Dram(Vec<u8>);

impl Ram for Dram {
    fn read(&mut self, address: u32) -> [u8; 8] {
        let at = address as usize;
        self.0[at..at + 8].try_into().unwrap()
    }

    fn write(&mut self, address: u32, value: [u8; 8]) {
        let at = address as usize;
        self.0[at..at + 8].copy_from_slice(&value);
    }
}

/// Memory with a different byte at each address of the first pages.
fn dram() -> Dram {
    Dram((0..0x2_0000_u32).map(pattern).collect())
}

fn pattern(address: u32) -> u8 {
    (address ^ address >> 8).to_le_bytes()[0]
}

#[test]
fn transfers_align_and_wrap() {
    // sp_memory/dma.rs. (main address, core address, length, first byte
    // written, bytes, core address afterwards)
    for (ram, core, length, first, bytes, after) in [
        (0x100, 8, 7, 8, 8, 0x10),
        (0x100, 12, 7, 8, 8, 0x10),
        (0x100, 0x100b, 7, 0x1008, 8, 0x1010),
        (0x104, 8, 7, 8, 8, 0x10),
        (0x100, 8, 11, 8, 16, 0x18),
        (0x100, 0xff0, 15, 0xff0, 16, 0),
        (0x100, 0xff0, 31, 0xff0, 32, 0x10),
        (0x100, 0x1ff0, 31, 0x1ff0, 32, 0x1010),
    ] {
        let mut sp = Sp::default();
        let mut memories = [[0xaa; 0x1000]; 2];
        sp.write(0, core);
        sp.write(1, ram);
        assert_eq!((sp.read(0), sp.read(1)), (0, 0), "not visible yet");
        sp.write(2, length);
        assert_eq!((sp.read(0), sp.read(5), sp.read(6)), (core & !7, 0, 1));
        let [data, instructions] = &mut memories;
        assert!(!sp.transfer(data, instructions, &mut dram()));
        let mut expected = [[0xaa; 0x1000]; 2];
        let bank = (first >> 12) as usize;
        for index in 0..bytes {
            let at = ((first + index) & 0xfff) as usize;
            expected[bank][at] = pattern(0x100 + index);
        }
        assert!(memories == expected, "{core:x} {length}");
        assert_eq!((sp.read(0), sp.read(1)), (after, 0x100 + bytes));
        assert_eq!([sp.read(2), sp.read(3), sp.read(6)], [0xff8, 0xff8, 0]);
    }
}

#[test]
fn transfers_in_rows() {
    // Four whole rows from the data memory repeat it (sp_memory/dma.rs).
    let mut sp = Sp::default();
    let mut data = core::array::from_fn(|index| u8::try_from(index % 251).unwrap());
    let mut instructions = [0; 0x1000];
    let mut ram = Dram(vec![0; 0x2_0000]);
    sp.write(1, 0x4000);
    sp.write(3, 0x3fff);
    sp.transfer(&mut data, &mut instructions, &mut ram);
    for row in 4..8 {
        assert_eq!(ram.0[row << 12..(row + 1) << 12], data, "row {row}");
    }
    // The skip separates rows in main memory only.
    let mut ram = dram();
    sp.write(0, 0x1000);
    sp.write(1, 0x200);
    sp.write(2, 0x0180_200f);
    assert_eq!((sp.active.row_bytes(), sp.active.rows()), (16, 3));
    sp.transfer(&mut data, &mut instructions, &mut ram);
    for row in 0..3_u8 {
        for index in 0..16 {
            let source = 0x200 + u32::from(row) * 0x28 + index;
            let byte = instructions[usize::from(row) * 16 + index as usize];
            assert_eq!(byte, pattern(source));
        }
    }
    assert_eq!(instructions[48], 0);
    assert_eq!((sp.read(0), sp.read(1)), (0x1030, 0x260));
    assert_eq!(sp.read(2), 0x0180_0ff8, "the skip stays");
}

#[test]
fn one_transfer_waits_behind_another() {
    let mut sp = Sp::default();
    let mut memories = [[0; 0x1000]; 2];
    let [data, instructions] = &mut memories;
    let mut ram = dram();
    for core in [0x10, 0x20] {
        sp.write(0, core);
        sp.write(1, 0x100 + core);
        sp.write(2, 7);
    }
    assert_eq!((sp.read(0), sp.read(5), sp.read(6)), (0x10, 1, 1));
    // Halting the core does not stop the engine.
    sp.write(4, sp::command::SET_HALT);
    assert!(sp.transfer(data, instructions, &mut ram));
    assert_eq!((sp.read(0), sp.read(5), sp.read(6)), (0x20, 0, 1));
    assert_eq!(data[0x20], 0);
    assert!(!sp.transfer(data, instructions, &mut ram));
    assert_eq!((data[0x10], data[0x20]), (pattern(0x110), pattern(0x120)));
    assert_eq!(sp.status, sp::status::HALT);
    assert!(!sp.transfer(data, instructions, &mut ram));
}

#[test]
fn register_zero_stays_zero() {
    let mut registers = Registers::default();
    registers.set(0, 5);
    registers.set(31, 7);
    assert_eq!((registers.get(0), registers.get(31)), (0, 7));
}
