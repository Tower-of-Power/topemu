// SPDX-License-Identifier: MPL-2.0
//! The board units, and the processor core running from this crate's ROM
//! and RAM.

use alloc::vec;

use top_ppc::{Access, Bus, BusFault, Cpu, Size, Step};
use top_state::MemId;

use crate::map::{ROM_BASE, ROM_BYTES, Region, decode};
use crate::memory::{Memory, MemoryError};
use crate::model::{MIB, Model, RAM_LIMIT};
use crate::video::{ColourTable, Depth, WIDTH, direct15_to_rgb, scan_out_line, widen5};

/// Any identity serves here: nothing is saved.
const RAM: MemId = MemId {
    path: *b"TEST",
    key: 1,
};

fn memory(program: &[u32]) -> Memory {
    let mut rom = vec![0; ROM_BYTES];
    // The reset vector 0xFFF00100, seen from the first byte of the ROM.
    for (slot, word) in rom[0x30_0100..].chunks_exact_mut(4).zip(program) {
        slot.copy_from_slice(&word.to_be_bytes());
    }
    let ram_bytes = Model::Atmark.onboard_ram().expect("documented");
    Memory::new(RAM, ram_bytes, rom.into_boxed_slice()).expect("valid sizes")
}

#[test]
fn physical_addresses_select_their_unit() {
    let ram = 6 * MIB as u32;
    assert_eq!(decode(0, ram), Region::Ram(0));
    assert_eq!(decode(ram - 1, ram), Region::Ram(ram - 1));
    assert_eq!(decode(ram, ram), Region::Unknown);
    assert_eq!(decode(ROM_BASE - 1, ram), Region::Unknown);
    assert_eq!(decode(ROM_BASE, ram), Region::Rom(0));
    assert_eq!(decode(u32::MAX, ram), Region::Rom(ROM_BYTES as u32 - 1));
}

#[test]
fn impossible_memory_sizes_are_refused() {
    let build =
        |ram: usize, rom: usize| Memory::new(RAM, ram, vec![0; rom].into_boxed_slice()).map(|_| ());
    assert_eq!(build(RAM_LIMIT, ROM_BYTES), Ok(()));
    assert_eq!(build(RAM_LIMIT + 1, ROM_BYTES), Err(MemoryError::RamSize));
    assert_eq!(build(0, ROM_BYTES), Err(MemoryError::RamSize));
    assert_eq!(build(MIB, ROM_BYTES - 1), Err(MemoryError::RomSize));
}

#[test]
fn the_bus_is_big_endian_and_counts_what_nothing_answers() {
    let mut memory = memory(&[]);
    let read = |memory: &mut Memory, at, size| memory.read(at, size, Access::Read);
    assert_eq!(memory.write(8, Size::Word, 0x1122_3344), Ok(()));
    assert_eq!(memory.write(0xB, Size::Byte, 0x55), Ok(()));
    assert_eq!(read(&mut memory, 8, Size::Half), Ok(0x1122));
    assert_eq!(
        read(&mut memory, 8, Size::Double),
        Ok(0x1122_3355_0000_0000)
    );
    assert_eq!(memory.unanswered, 0);
    // A write to ROM is ignored; other addresses end with an error.
    assert_eq!(memory.write(ROM_BASE, Size::Word, 1), Ok(()));
    assert_eq!(read(&mut memory, ROM_BASE, Size::Word), Ok(0));
    assert_eq!(read(&mut memory, 0xF000_0000, Size::Word), Err(BusFault));
    assert_eq!(memory.write(0xF000_0000, Size::Word, 1), Err(BusFault));
    // The last bytes of RAM do not run on into the hole behind them.
    let end = 6 * MIB as u32;
    assert_eq!(read(&mut memory, end - 2, Size::Word), Err(BusFault));
    assert_eq!(memory.unanswered, 4);
}

#[test]
fn the_processor_runs_from_the_reset_vector_in_rom() {
    // lis r3,0x1234 ; ori r3,r3,0x5678 ; stw r3,0x40(0) ; lhz r4,0x42(0)
    let program = [0x3C60_1234, 0x6063_5678, 0x9060_0040, 0xA080_0042];
    let mut memory = memory(&program);
    let mut cpu = Cpu::new(0);
    for _ in program {
        assert!(matches!(cpu.step(&mut memory), Step::Executed(_)));
    }
    assert_eq!(memory.ram().bytes()[0x40..0x44], [0x12, 0x34, 0x56, 0x78]);
    assert_eq!(cpu.reg.gpr[4], 0x5678);
}

#[test]
fn five_bit_components_cover_the_whole_range() {
    assert_eq!(widen5(0), 0);
    assert_eq!(widen5(31), 255);
    assert_eq!(widen5(16), 0x84);
    assert_eq!(direct15_to_rgb(0x7C00), [255, 0, 0]);
    assert_eq!(direct15_to_rgb(0x83E0), [0, 255, 0]);
    assert_eq!(direct15_to_rgb(0x001F), [0, 0, 255]);
}

#[test]
fn a_line_is_converted_only_when_it_is_wholly_in_ram() {
    let mut table = ColourTable::new();
    table.entry[7] = [1, 2, 3];
    let mut ram = vec![0; 2 * WIDTH];
    ram[1] = 7;
    ram[2] = 0x7C;
    let mut out = [[9; 3]; 2];
    assert!(scan_out_line(&ram, 0, Depth::Indexed8, &table, &mut out));
    assert_eq!(out, [[0; 3], [1, 2, 3]]);
    assert!(scan_out_line(&ram, 0, Depth::Direct15, &table, &mut out));
    assert_eq!(out, [[0, 0, 57], [255, 0, 0]]);
    let end = ram.len();
    assert!(!scan_out_line(
        &ram,
        end - 3,
        Depth::Direct15,
        &table,
        &mut out
    ));
    assert!(!scan_out_line(
        &ram,
        usize::MAX,
        Depth::Indexed8,
        &table,
        &mut out
    ));
    assert_eq!(out, [[0, 0, 57], [255, 0, 0]]);
}
