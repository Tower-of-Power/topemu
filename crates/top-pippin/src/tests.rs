// SPDX-License-Identifier: MPL-2.0
//! The board units, and the processor core running from this crate's ROM
//! and RAM.

use alloc::vec;

use top_ppc::{Access, Bus, BusFault, Cpu, Size, Step};
use top_state::MemId;

use crate::map::{DmaChannel, IO_BASE, Interrupt, ROM_BASE, ROM_BYTES, Region, Unit, decode};
use crate::memory::{Memory, MemoryError, MemoryIds};
use crate::model::{MIB, Model, TvStandard};
use crate::video::{
    ColourTable, Depth, WIDTH, direct15_to_rgb, first_pixel, row_bytes, scan_out_line,
};

const MB: u32 = MIB as u32;
/// The Atmark with a 2 MB module.
const BANKS: [u32; 4] = [4 * MB, MB, MB, MB];

/// Any identity serves here: nothing is saved.
const IDS: MemoryIds = MemoryIds {
    ram: MemId {
        path: *b"TEST",
        key: 1,
    },
    frame_buffer: MemId {
        path: *b"TEST",
        key: 2,
    },
};

fn memory(program: &[u32]) -> Memory {
    let mut rom = vec![0; ROM_BYTES];
    // The reset vector 0xFFF00100, seen from the first byte of the ROM.
    for (slot, word) in rom[0x30_0100..].chunks_exact_mut(4).zip(program) {
        slot.copy_from_slice(&word.to_be_bytes());
    }
    let [first, second] = Model::Atmark.onboard_banks().expect("documented");
    Memory::new(IDS, [first, second, 0, 0], rom.into_boxed_slice()).expect("valid sizes")
}

#[test]
fn physical_addresses_select_their_unit() {
    let device = |unit, offset| Region::Device(unit, offset);
    for (address, region) in [
        (0, Region::Ram(0)),
        (4 * MB - 1, Region::Ram(4 * MB - 1)),
        // The pages with which the ROM sizes a bank.
        (0x0040_0010, Region::Ram(0x210)),
        (0x0040_1000, Region::BankHole),
        (0x00C0_0FFF, Region::Ram(0x11FF)),
        (0x00C0_1000, Region::Ram(0x200)),
        (0x00C0_2000, Region::BankHole),
        (0x01C0_1004, Region::Ram(4 * MB + 4)),
        // Every bank has a window of 16 MiB; the block has no gaps.
        (0x0100_0000, Region::Ram(4 * MB)),
        (0x0110_0000, Region::BankHole),
        (0x0300_0004, Region::Ram(6 * MB + 4)),
        (0x0400_0000, Region::Unknown),
        (0x3FFF_FFFF, Region::Unknown),
        (0x4000_0004, device(Unit::Flash, 4)),
        (0x4007_FFFF, device(Unit::Flash, 0x7_FFFF)),
        (0x4008_0000, Region::Unknown),
        (0xEFFF_FFFF, Region::Unknown),
        (0xF000_0000, Region::FrameBuffer(0)),
        (0xF00F_FFFF, Region::FrameBuffer(MB - 1)),
        (0xF010_0000, Region::Unknown),
        (0xF080_0020, device(Unit::Video, 0x20)),
        (0xF080_0800, Region::Unknown),
        (0xF100_03FC, device(Unit::ColourTable, 0x3FC)),
        (0xF200_0000, device(Unit::PciIo, 0)),
        (0xF280_0000, device(Unit::PciConfigAddress, 0)),
        (0xF2C0_0002, device(Unit::PciConfigData, 2)),
        (0xF2E0_0000, device(Unit::PciSpecial, 0)),
        (0xF300_002C, device(Unit::IoController, 0x2C)),
        (0xF300_8800, device(Unit::IoController, 0x8800)),
        (0xF301_0010, device(Unit::Scsi, 0x10)),
        (0xF301_3020, device(Unit::Serial, 0x20)),
        (0xF301_4000, device(Unit::Audio, 0)),
        (0xF301_7E00, device(Unit::Via, 0x1E00)),
        (0xF301_A000, device(Unit::ChipSelect(1), 0)),
        (0xF301_FFFF, device(Unit::ChipSelect(6), 0xFFF)),
        (0xF302_0000, Region::Unknown),
        (0xF800_0018, device(Unit::MemoryController, 0x18)),
        (ROM_BASE - 1, Region::Unknown),
        (ROM_BASE, Region::Rom(0)),
        (u32::MAX, Region::Rom(ROM_BYTES as u32 - 1)),
    ] {
        assert_eq!(
            decode(address, &BANKS, Some(IO_BASE)),
            region,
            "{address:08x}"
        );
    }
}

#[test]
fn the_io_controller_answers_where_it_was_put() {
    let at = |address, base| decode(address, &BANKS, base);
    assert_eq!(at(IO_BASE, None), Region::Unknown);
    let moved = Some(0x8002_0000);
    assert_eq!(at(IO_BASE, moved), Region::Unknown);
    let mask = Region::Device(Unit::IoController, 0x24);
    assert_eq!(at(0x8002_0024, moved), mask);
    assert_eq!(at(0x8004_0000, moved), Region::Unknown);
}

#[test]
fn a_larger_bank_has_fewer_aliases() {
    let banks = [8 * MB, 16 * MB, 0, 0];
    for (address, region) in [
        (0x0040_0000, Region::Ram(0x0040_0000)),
        (0x00C0_0000, Region::Ram(0x600)),
        (0x00C0_1000, Region::Ram(0x600)),
        (0x01C0_0000, Region::Ram(8 * MB + 0x00C0_0000)),
        (0x01C0_1000, Region::Ram(8 * MB + 0x600)),
        (0x02C0_1000, Region::BankHole),
    ] {
        assert_eq!(decode(address, &banks, None), region, "{address:08x}");
    }
}

#[test]
fn video_registers_hold_their_field_at_the_top() {
    assert_eq!((first_pixel(0), first_pixel(0x1000_0000)), (0, 32));
    assert_eq!(row_bytes(0x2800_0000), WIDTH);
    assert_eq!(row_bytes(0x5000_0000), 2 * WIDTH);
}

#[test]
fn interrupt_bits_and_channel_registers() {
    assert_eq!(Interrupt::DmaAudioOut.mask(), 0x100);
    assert_eq!(Interrupt::Via.mask(), 0x0004_0000);
    assert_eq!(Interrupt::ExpansionE.mask(), 0x4000_0000);
    let first = IO_BASE + DmaChannel::Scsi.registers();
    let audio = IO_BASE + DmaChannel::AudioOut.registers();
    assert_eq!((first, audio), (0xF300_8000, 0xF300_8800));
}

#[test]
fn impossible_memory_sizes_are_refused() {
    let build = |banks: [u32; 4], rom: usize| {
        Memory::new(IDS, banks, vec![0; rom].into_boxed_slice()).map(|_| ())
    };
    assert_eq!(build(BANKS, ROM_BYTES), Ok(()));
    assert_eq!(build([4 * MB, MB, 16 * MB, 8 * MB], ROM_BYTES), Ok(()));
    for banks in [
        [0; 4],
        [0, MB, 0, 0],
        [4 * MB, 2 * MB, 0, 0],
        [4 * MB, MB + 1, 0, 0],
        [4 * MB, 1, 0, 0],
    ] {
        assert_eq!(build(banks, ROM_BYTES), Err(MemoryError::RamSize));
    }
    assert_eq!(build(BANKS, ROM_BYTES - 1), Err(MemoryError::RomSize));
}

#[test]
fn the_bus_is_big_endian_and_counts_what_nothing_answers() {
    let mut memory = memory(&[]);
    let read = |memory: &mut Memory, at, size| memory.read(at, size, Access::Read);
    for base in [0, 0x0100_0000, 0xF000_0000] {
        assert_eq!(memory.write(base + 8, Size::Word, 0x1122_3344), Ok(()));
        assert_eq!(memory.write(base + 0xB, Size::Byte, 0x55), Ok(()));
        assert_eq!(read(&mut memory, base + 8, Size::Half), Ok(0x1122));
        assert_eq!(
            read(&mut memory, base + 8, Size::Double),
            Ok(0x1122_3355_0000_0000)
        );
    }
    assert_eq!(memory.unanswered, 0);
    // Writes to ROM and to a hole are ignored; a hole reads as ones and
    // cannot be executed.
    assert_eq!(memory.write(ROM_BASE, Size::Word, 1), Ok(()));
    assert_eq!(read(&mut memory, ROM_BASE, Size::Word), Ok(0));
    assert_eq!(memory.write(0x8000_0000, Size::Word, 1), Ok(()));
    assert_eq!(read(&mut memory, 0x8000_0000, Size::Word), Ok(0xFFFF_FFFF));
    assert_eq!(read(&mut memory, 0x8000_0000, Size::Double), Ok(u64::MAX));
    let fetch = memory.read(0x8000_0000, Size::Word, Access::Fetch);
    assert_eq!(fetch, Err(BusFault));
    assert_eq!(memory.unanswered, 5);
    // Software gives the I/O controller its address through the bridge.
    for (register, value) in [(0x10, IO_BASE), (4, 2)] {
        let address = 0x2800 | register;
        assert_eq!(memory.write(0xF280_0000, Size::Word, address), Ok(()));
        let value = value.swap_bytes().into();
        assert_eq!(memory.write(0xF2C0_0000, Size::Word, value), Ok(()));
    }
    assert_eq!(memory.unanswered, 5);
    // A device that is not modelled ends the transfer with an error.
    assert_eq!(read(&mut memory, 0xF300_002C, Size::Word), Err(BusFault));
    assert_eq!(memory.write(0xF300_002C, Size::Word, 1), Err(BusFault));
    // The last bytes of a bank do not run on into the next one.
    assert_eq!(memory.write(0x0100_0000, Size::Word, 0), Ok(()));
    assert_eq!(read(&mut memory, 4 * MB - 2, Size::Word), Ok(0xFFFF_FFFF));
    assert_eq!(memory.unanswered, 8);
}

#[test]
fn the_processor_runs_from_the_reset_vector_in_rom() {
    // lis r3,0x1234 ; ori r3,r3,0x5678 ; stw r3,0x40(0) ; lhz r4,0x42(0)
    let program = [0x3C60_1234, 0x6063_5678, 0x9060_0040, 0xA080_0042];
    let mut memory = memory(&program);
    let mut cpu = Cpu::new(0);
    for _ in program {
        assert!(matches!(
            cpu.run_instruction(&mut memory),
            Step::Executed(_)
        ));
    }
    assert_eq!(memory.ram().bytes()[0x40..0x44], [0x12, 0x34, 0x56, 0x78]);
    assert_eq!(cpu.reg.gpr[4], 0x5678);
}

/// A table whose first 32 entries are the ramp that software loads.
fn ramp() -> ColourTable {
    let mut table = ColourTable::new();
    for (index, entry) in table.entry[..32].iter_mut().enumerate() {
        *entry = [(index << 3 | index >> 2) as u8; 3];
    }
    table
}

#[test]
fn a_direct_pixel_goes_through_the_colour_table() {
    let mut table = ramp();
    assert_eq!(direct15_to_rgb(0x7C00, &table), [255, 0, 0]);
    assert_eq!(direct15_to_rgb(0x83E0, &table), [0, 255, 0]);
    assert_eq!(direct15_to_rgb(0x001F, &table), [0, 0, 255]);
    table.entry[31] = [1, 2, 3];
    assert_eq!(direct15_to_rgb(0x7FFF, &table), [1, 2, 3]);
}

#[test]
fn a_line_is_converted_only_when_it_is_wholly_in_ram() {
    let mut table = ramp();
    table.entry[200] = [1, 2, 3];
    let mut ram = vec![0; 2 * WIDTH];
    ram[1] = 200;
    ram[2] = 0x7C;
    let mut out = [[9; 3]; 2];
    assert!(scan_out_line(&ram, 0, Depth::Indexed8, &table, &mut out));
    assert_eq!(out, [[0; 3], [1, 2, 3]]);
    assert!(scan_out_line(&ram, 0, Depth::Direct15, &table, &mut out));
    assert_eq!(out, [[0, 49, 66], [255, 0, 0]]);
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
    assert_eq!(out, [[0, 49, 66], [255, 0, 0]]);
}

#[test]
fn pippin_models_define_stable_ids_profiles_and_bank_layouts() {
    assert_eq!(Model::default(), Model::Atmark);
    assert_eq!(Model::ALL, [Model::Atmark, Model::AtWorld, Model::Kmp2000]);
    for (model, id, label, tv, stock_mib, roms, ext_scsi, stock_banks) in [
        (
            Model::Atmark,
            "atmark",
            "Pippin Atmark",
            TvStandard::Ntsc,
            0,
            &["1.0", "1.2"][..],
            false,
            [4 * MB, MB, 0, 0],
        ),
        (
            Model::AtWorld,
            "atworld",
            "Pippin @WORLD",
            TvStandard::Ntsc,
            0,
            &["1.2"][..],
            false,
            [4 * MB, MB, 0, 0],
        ),
        (
            Model::Kmp2000,
            "kmp2000",
            "Katz Media KMP 2000",
            TvStandard::Pal,
            2,
            &["1.3"][..],
            true,
            [4 * MB, MB, MB, MB],
        ),
    ] {
        assert_eq!(model.id(), id);
        assert_eq!(Model::from_id(id), Some(model));
        assert_eq!(model.label(), label);
        assert_eq!(model.tv_standard(), tv);
        assert_eq!(model.default_expansion_mib(), stock_mib);
        assert_eq!(model.shipped_rom_keys(), roms);
        assert_eq!(model.has_external_scsi(), ext_scsi);
        assert_eq!(model.onboard_banks(), Some([4 * MB, MB]));
        assert_eq!(model.banks(stock_mib), Some(stock_banks));
        for (module, expected) in [
            (0, [4 * MB, MB, 0, 0]),
            (2, [4 * MB, MB, MB, MB]),
            (4, [4 * MB, MB, 4 * MB, 0]),
            (8, [4 * MB, MB, 8 * MB, 0]),
            (16, [4 * MB, MB, 16 * MB, 0]),
        ] {
            assert_eq!(model.banks(module), Some(expected));
        }
        for bad in [1, 3, 6, 32] {
            assert_eq!(model.banks(bad), None);
        }
    }
    assert_eq!(TvStandard::Ntsc.lines_per_frame(), 525);
    assert_eq!(TvStandard::Ntsc.field_rate(), (60_000, 1001));
    assert_eq!(TvStandard::Pal.lines_per_frame(), 625);
    assert_eq!(TvStandard::Pal.field_rate(), (50, 1));
    for unknown in ["", "Atmark", "world", "mac"] {
        assert_eq!(Model::from_id(unknown), None);
    }
}
