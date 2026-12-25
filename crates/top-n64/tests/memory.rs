// SPDX-License-Identifier: MPL-2.0
//! RDRAM, its interface and its module registers.

use top_n64::map::{ANSWERS, Region, Request, sp_memory_offset};
use top_n64::mi::Mi;
use top_n64::ram::Ram;
use top_n64::rdram::{DEVICE_TYPE, MODULE_BYTES, Rdram};
use top_n64::ri::{Ri, SELECT_ALTERNATE, SELECT_BOOT, error};
use top_rdp::{Dram, TextureSource};

/// Registers of one module, and those of all.
const MODULE: u32 = 0x03f0_0000;
const ALL: u32 = 0x03f8_0000;
const CURRENT_LOAD: u32 = 0x0470_0008;
const SELECT: u32 = 0x0470_000c;
const ERROR: u32 = 0x0470_0018;
const BANKS: u32 = 0x0470_001c;

fn booted(expansion_pak: bool) -> (Rdram, Mi) {
    let mut ram = Rdram::new(expansion_pak);
    ram.boot();
    (ram, Mi::default())
}

fn bytes<const N: usize>(ram: &mut Rdram, address: u32) -> [u8; N] {
    let mut bytes = [0; N];
    Ram::read(ram, address, &mut bytes);
    bytes
}

/// Memory with the same bytes and no errors.
fn booted_copy(ram: &Rdram) -> Rdram {
    let (mut copy, _) = booted(false);
    Ram::write(&mut copy, 0, ram.bytes());
    copy
}

#[test]
fn the_interface_keeps_its_fields() {
    let mut ri = Ri::default();
    assert_eq!((ri.read(0), ri.read(0x14)), (0xc, 0xf));
    for (offset, kept) in [
        (0x00, 0xf),
        (0x04, 0x7f),
        (0x0c, 0xff),
        (0x10, 0x007f_ffff),
        (0x14, 0xf),
    ] {
        ri.write(offset, u32::MAX);
        assert_eq!(ri.read(offset), kept, "{offset:x}");
    }
    // The current load register shows bits of others.
    assert_eq!(ri.read(CURRENT_LOAD), 0b1_1110);
    ri.report(error::MISSING_ACK | error::OVER_RANGE);
    assert_eq!((ri.read(ERROR), ri.read(CURRENT_LOAD)), (5, 0b1_1111));
    ri.write(ERROR, 7);
    assert_eq!(ri.read(ERROR), 0);
    ri.write(BANKS, 0x1234);
    assert_eq!(ri.read(BANKS), 0xff00);
}

#[test]
fn the_channel_needs_a_current_and_a_known_timing() {
    let mut ri = Ri::default();
    ri.write(SELECT, SELECT_BOOT);
    assert!(!ri.active());
    ri.write(CURRENT_LOAD, 0);
    assert!(ri.active());
    ri.write(SELECT, 0x11);
    assert!(!ri.active());
    ri.write(SELECT, SELECT_ALTERNATE);
    assert!(ri.active());
}

/// The register writes of the boot code, for a console with two modules.
#[test]
fn the_boot_sequence_places_the_modules() {
    let (mut ram, mut mi) = (Rdram::new(false), Mi::default());
    ram.write_interface(CURRENT_LOAD, 0);
    ram.write_interface(SELECT, SELECT_BOOT);
    // A plain write comes too late for the module. The repeated one gives it
    // the word with its halves exchanged.
    ram.write_register(ALL + 8, 0x2838_1808, 0);
    ram.write_register(ALL + 4, 0x8000_0000, 0);
    mi.write(0, 0x10f);
    let repeated = mi.take_repeat(ALL + 8).expect("the mode is on");
    ram.write_register(ALL + 8, 0x1808_2838, repeated);
    ram.write_register(ALL + 4, 0x8000_0000, 0);
    let top = MODULE + (32 << 10);
    for index in 0..2 {
        let place = MODULE + (index << 11);
        // Only the first module that is not enabled takes the identity.
        ram.write_register(top + 4, index << 27, 0);
        assert_eq!(ram.read_register(place), 0);
        ram.write_register(place + 0xc, 0xc600_0000, 0);
        assert_eq!(ram.read_register(place), DEVICE_TYPE);
        assert_eq!(ram.read_register(place + 4), index << 27);
        // The read shows the sizes of the delay fields.
        assert_eq!(ram.read_register(place + 8), 0x2b3b_1a0b);
        // No third module answers.
        assert_eq!(ram.read_register(top), 0);
    }
    Ram::write(&mut ram, 0x001f_fffe, &[1, 2, 3, 4]);
    assert_eq!(ram.bytes()[0x001f_fffe..0x0020_0002], [1, 2, 3, 4]);
    assert_eq!(bytes(&mut ram, 0x001f_fffe), [1, 2, 3, 4]);
    assert_eq!(ram.read_interface(ERROR), 0);
}

/// The fast way reads what single reads do, and leaves every address that is
/// not plain to them.
#[test]
fn halfwords_in_a_row_read_like_single_ones() {
    let (mut ram, _) = booted(false);
    for address in (0x001f_ff00_u32..0x0020_0100).step_by(2) {
        let value = (address >> 1).to_be_bytes();
        let value = u16::from_be_bytes([value[2], value[3]]);
        ram.write_half(address, value, value.to_be_bytes()[1] >> 2 & 3);
    }
    let mut halves = [(0, 0); 37];
    for address in [0x001f_ff02, 0x001f_fff0, 0x001f_fff1, 0x0020_0008] {
        assert!(ram.read_halves(address, &mut halves), "{address:x}");
        for (at, half) in (address..).step_by(2).zip(halves) {
            assert_eq!(ram.read_half(at), half, "{at:x}");
        }
    }
    ram.write_interface(ERROR, 0);
    let mut halves = [(0, 0); 4];
    // Behind the last module, over its end, and an address out of range.
    for address in [0x0040_0000, 0x003f_fffa, 0x0080_0000, 0x00ff_fff8] {
        assert!(!ram.read_halves(address, &mut halves), "{address:x}");
    }
    // The second module goes to 4 MiB, so nothing follows the first.
    ram.write_register(MODULE + (2 << 10) + 4, 2 << 27, 0);
    assert!(ram.read_halves(0x001f_fff8, &mut halves));
    assert!(!ram.read_halves(0x001f_fffa, &mut halves));
    assert!(ram.read_halves(0x0040_0000, &mut halves));
    assert_eq!(halves[0], ram.read_half(0x0040_0000));
    assert_eq!(ram.read_interface(ERROR), 0);
}

#[test]
fn a_module_that_moves_takes_its_memory_along() {
    let (mut ram, _) = booted(false);
    Ram::write(&mut ram, 0x10, &[7]);
    // Module 1 goes to 4 MiB, and module 0 to where module 1 was.
    ram.write_register(MODULE + (2 << 10) + 4, 2 << 27, 0);
    ram.write_register(MODULE + 4, 1 << 27, 0);
    assert_eq!(bytes(&mut ram, 0x0020_0010), [7]);
    assert_eq!(ram.read_interface(ERROR), 0);
    assert_eq!(bytes(&mut ram, 0x10), [0]);
    assert_eq!(ram.read_interface(ERROR), error::MISSING_ACK);
}

#[test]
fn the_mode_register_reads_back_its_current_inverted() {
    let (mut ram, _) = booted(false);
    Ram::write(&mut ram, 0, &[0xff]);
    ram.write_register(MODULE + 0xc, 0x4600_0000, 0);
    assert_eq!(ram.read_register(MODULE + 0xc), 0x06c0_c0c0);
    assert_eq!(bytes(&mut ram, 0), [0xff]);
    // The largest field value is the smallest current.
    ram.write_register(MODULE + 0xc, 0x46c0_c0c0, 0);
    assert_eq!(ram.read_register(MODULE + 0xc), 0x0600_0000);
    assert_eq!(bytes(&mut ram, 0), [0]);
    // The other module does not change.
    Ram::write(&mut ram, 0x0020_0000, &[0xee]);
    assert_eq!(bytes(&mut ram, 0x0020_0000), [0xee]);
}

#[test]
fn the_module_registers_repeat() {
    let (mut ram, _) = booted(false);
    ram.write_register(MODULE + 0x200, 0x1234, 0);
    assert_eq!(ram.read_register(MODULE + 0x240), 0x1234);
    for offset in [0, 0x40, 0x1c0] {
        assert_eq!(ram.read_register(MODULE + offset), DEVICE_TYPE);
    }
    assert_eq!(ram.read_register(MODULE + 0x224), 0x0500);
    ram.write_register(MODULE + 0x28, 0x5555, 0);
    assert_eq!(ram.read_register(MODULE + 0x28), 0);
    // The type cannot be written, and a broadcast address cannot be read.
    ram.write_register(ALL, 0, 0);
    assert_eq!(ram.read_register(MODULE), DEVICE_TYPE);
    assert_eq!(ram.read_register(ALL), 0);
}

#[test]
fn memory_that_is_not_there_reads_zero() {
    for (pak, first) in [(false, 0x0040_0000), (true, 0x0080_0000)] {
        let (mut ram, mut mi) = booted(pak);
        assert_eq!(ram.fitted() * MODULE_BYTES, first as usize);
        ram.processor_write(&mut mi, first - 4, 4, 0x1122_3344);
        assert_eq!(ram.processor_read(&mi, first - 4, 4), 0x1122_3344);
        assert_eq!(ram.read_interface(ERROR), 0);
        ram.processor_write(&mut mi, first, 4, 0x1122_3344);
        assert_eq!(ram.processor_read(&mi, first, 4), 0);
        assert_ne!(ram.read_interface(ERROR) & error::MISSING_ACK, 0);
        assert_eq!(ram.read_interface(ERROR) & error::OVER_RANGE != 0, pak);
        // It is no copy of the start.
        assert_eq!(ram.processor_read(&mi, 0, 4), 0);
    }
}

#[test]
fn the_processor_uses_every_size() {
    let (mut ram, mut mi) = booted(false);
    ram.processor_write(&mut mi, 0x100, 8, 0x0123_4567_89ab_cdef);
    assert_eq!(ram.processor_read(&mi, 0x100, 8), 0x0123_4567_89ab_cdef);
    assert_eq!(ram.processor_read(&mi, 0x104, 4), 0x89ab_cdef);
    assert_eq!(ram.processor_read(&mi, 0x102, 2), 0x4567);
    assert_eq!(ram.processor_read(&mi, 0x107, 1), 0xef);
    // Three bytes, as an unaligned store gives them.
    ram.processor_write(&mut mi, 0x101, 3, 0xffff_ffff_ff11_2233);
    assert_eq!(bytes(&mut ram, 0x100), [0x01, 0x11, 0x22, 0x33, 0x89]);
}

#[test]
fn ninth_bits_follow_the_lowest_bit_of_a_halfword() {
    let (mut ram, mut mi) = booted(false);
    ram.processor_write(&mut mi, 0, 8, 0x0001_0100_0203_0002);
    assert_eq!(ram.ninth()[0], 0b1100_1100);
    ram.processor_write(&mut mi, 0, 1, 1);
    ram.processor_write(&mut mi, 3, 1, 1);
    assert_eq!(ram.ninth()[0], 0b0101_1100);
    assert_eq!(ram.read_half(0), (0x0101, 0b01));
    assert_eq!(ram.read_half(4), (0x0203, 0b11));
    // The last halfword, by an odd address.
    assert_eq!(ram.read_half(0x003f_ffff), (0, 0));
    ram.write_half(6, 0xabcd, 0b10);
    ram.write_byte(4, 0x55, false);
    assert_eq!(ram.ninth()[0], 0b0101_0110);
    assert_eq!(TextureSource::read(&mut ram, 4)[..4], [0x55, 3, 0xab, 0xcd]);
}

#[test]
fn long_writes_set_the_ninth_bits_of_short_ones() {
    let (mut long, _) = booted(false);
    let (mut short, _) = booted(false);
    let data: Vec<u8> = (0..64_u8).map(|n| n.wrapping_mul(0x9d) ^ n >> 2).collect();
    for start in [0x100, 0x204] {
        Ram::write(&mut long, start, &data);
        for (at, pair) in (start..).step_by(2).zip(data.chunks_exact(2)) {
            Ram::write(&mut short, at, pair);
        }
        assert!(long.bytes() == short.bytes(), "{start:x}");
        assert!(long.ninth() == short.ninth(), "{start:x}");
    }
}

/// Eight bytes at once are what single bytes are, across the end of a module
/// and past the end of memory, where the read reports an error.
#[test]
fn eight_bytes_equal_single_ones() {
    let (mut ram, _) = booted(false);
    let module = 0x0020_0000;
    let end = 2 * module;
    for at in [module - 8, end - 8] {
        Ram::write(&mut ram, at, &[1, 2, 3, 4, 5, 6, 7, 8]);
    }
    for start in [module - 4, end - 8, end - 4, end] {
        let single: Vec<u8> = (start..start + 8)
            .map(|at| bytes::<1>(&mut booted_copy(&ram), at)[0])
            .collect();
        assert_eq!(ram.read_interface(ERROR), 0);
        assert_eq!(
            TextureSource::read(&mut ram, start)[..],
            single,
            "{start:x}"
        );
        assert_eq!(ram.read_interface(ERROR) != 0, start + 8 > end, "{start:x}");
        ram.write_interface(ERROR, 0);
    }
}

#[test]
fn the_ebus_mode_shows_the_ninth_bits() {
    let (mut ram, mut mi) = booted(false);
    ram.write_half(0, 0, 0b10);
    ram.write_half(2, 0, 0b11);
    ram.write_half(6, 0, 0b01);
    // Bit 10 sets the mode.
    mi.write(0, 1 << 10);
    assert_eq!(ram.processor_read(&mi, 0, 4), 0b1011);
    assert_eq!(ram.processor_read(&mi, 0, 8), 0xb_0000_0001);
    assert_eq!(ram.processor_read(&mi, 3, 1), 0b1011);
    assert_eq!(ram.processor_read(&mi, 2, 1), 0);
    ram.processor_write(&mut mi, 4, 4, 0xaabb_cc06);
    assert_eq!(ram.ninth()[0], 0b1011_0110);
    assert_eq!(bytes(&mut ram, 4), [0xaa, 0xbb, 0xcc, 0x06]);
}

#[test]
fn a_repeated_write_fills_a_block() {
    let (mut ram, mut mi) = booted(false);
    let repeat = |mi: &mut Mi, length: u32| mi.write(0, 0x100 | (length - 1));
    repeat(&mut mi, 16);
    ram.processor_write(&mut mi, 0x100, 4, 0x89ab_cdef);
    let word = [0x89, 0xab, 0xcd, 0xef];
    assert_eq!(bytes::<16>(&mut ram, 0x100), [word; 4].concat()[..]);
    assert_eq!(bytes(&mut ram, 0x110), [0]);
    // The mode ends with the write.
    ram.processor_write(&mut mi, 0x200, 4, 1);
    assert_eq!(bytes(&mut ram, 0x204), [0]);
    // A narrow write gives the whole word of the bus. The offset in the
    // 8 bytes comes off the length.
    repeat(&mut mi, 8);
    ram.processor_write(&mut mi, 0x302, 2, 0x89ab_cdef);
    assert_eq!(bytes(&mut ram, 0x300), [0, 0]);
    assert_eq!(
        bytes(&mut ram, 0x302),
        [0xcd, 0xef, 0x89, 0xab, 0xcd, 0xef, 0]
    );
    // At the end of a page it goes on at the start of the page.
    repeat(&mut mi, 32);
    ram.processor_write(&mut mi, 0xff0, 8, 0x0102_0304_0506_0708);
    assert_eq!(bytes(&mut ram, 0xff8), [1, 2, 3, 4, 5, 6, 7, 8, 0]);
    assert_eq!(bytes::<9>(&mut ram, 0x808), [1, 2, 3, 4, 5, 6, 7, 8, 0]);
}

#[test]
fn only_memory_answers_cached_and_wide_requests() {
    let answers = |region: Region| {
        [
            Request::Read,
            Request::WideRead,
            Request::Write,
            Request::LineRead,
            Request::LineWrite,
        ]
        .map(|request| region.answers(request))
    };
    for (row, (region, _)) in ANSWERS.into_iter().enumerate() {
        assert_eq!(row, region as usize);
        let wanted = match region {
            Region::Rdram => [true; 5],
            Region::RdramRegisters => [true, true, true, false, false],
            Region::Unmapped | Region::External => [false; 5],
            _ => [true, false, true, false, false],
        };
        assert_eq!(answers(region), wanted, "{region:?}");
    }
    assert_eq!(sp_memory_offset(0x0400_3004), 0x1004);
}
