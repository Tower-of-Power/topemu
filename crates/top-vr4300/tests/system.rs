// SPDX-License-Identifier: MPL-2.0
//! CP0, exceptions, the translation buffer and segments.
//!
//! Register masks repeat the expectations of the hardware-checked suite
//! n64-systemtest (reference 3 of the crate header). Reset state, vectors and
//! the exception rules are from NEC's user's manual U10504E ch. 5 and 6.

use top_vr4300::cp0::{RANDOM_TOP, cause, status};
use top_vr4300::segment::{Cache, Mode, Segment, segment};
use top_vr4300::{Cp0, Exception, RESET_VECTOR, Register, Tlb, TlbEntry, Vector};

#[test]
fn write_masks() {
    for (register, ones) in [
        (Register::Index, 0xffff_ffff_8000_003f),
        (Register::EntryLo0, 0x3fff_ffff),
        (Register::EntryLo1, 0x3fff_ffff),
        (Register::Context, 0xffff_ffff_ff80_0000),
        (Register::PageMask, 0x01ff_e000),
        (Register::Wired, 0x3f),
        (Register::BadVAddr, 0),
        (Register::EntryHi, 0xc000_00ff_ffff_e0ff),
        (Register::Status, 0xffff_ffff_ff57_ffff),
        (Register::Cause, 0x300),
        (Register::Epc, u64::MAX),
        (Register::PrId, 0),
        (Register::LlAddr, u64::MAX),
        (Register::XContext, 0xffff_fffe_0000_0000),
        (Register::ParityError, 0xff),
        (Register::CacheError, 0),
        (Register::TagHi, 0),
        (Register::ErrorEpc, u64::MAX),
    ] {
        let mut cp0 = Cp0::default();
        cp0.write(register, u64::MAX);
        assert_eq!(cp0.read(register), ones, "{register:?}");
        cp0.write(register, 0);
        assert_eq!(cp0.read(register), 0, "{register:?} cleared");
    }
}

#[test]
fn config_keeps_its_constant_fields() {
    let mut cp0 = Cp0::default();
    cp0.cold_reset();
    assert_eq!(cp0.config, 0x7006_e460);
    cp0.write(Register::Config, u64::MAX);
    assert_eq!(cp0.config, 0x7f06_e46f);
    cp0.write(Register::Config, 0);
    assert_eq!(cp0.config, 0x7006_6460);
}

#[test]
fn reserved_registers_read_the_last_write() {
    let mut cp0 = Cp0::default();
    cp0.write(Register::Reserved, 0x1317_1a1e);
    assert_eq!(cp0.read(Register::from_index(7)), 0x1317_1a1e);
    cp0.write(Register::Compare, 0x0bad_f00d);
    for index in [7, 21, 25, 31] {
        assert_eq!(cp0.read(Register::from_index(index)), 0x0bad_f00d);
    }
}

#[test]
fn random_counts_down_to_wired() {
    let mut cp0 = Cp0::default();
    cp0.write(Register::Wired, 20);
    // The write, one instruction before the reset, and ten.
    for _ in 0..12 {
        cp0.step_random();
    }
    assert_eq!(cp0.random, 21);
    cp0.step_random();
    cp0.step_random();
    assert_eq!(cp0.random, RANDOM_TOP);
    // Above 31 the counter passes through zero to 63.
    cp0.write(Register::Wired, 40);
    for _ in 0..34 {
        cp0.step_random();
    }
    assert_eq!(cp0.random, 63);
}

#[test]
fn resets() {
    let mut cp0 = Cp0 {
        status: status::TS | status::SR | status::RP,
        ..Cp0::default()
    };
    cp0.cold_reset();
    assert_eq!(cp0.status, status::ERL | status::BEV);

    // At error level a soft reset keeps ErrorEPC; an NMI replaces it.
    cp0.error_epc = 0x10;
    assert_eq!(cp0.soft_reset(0x20), RESET_VECTOR);
    assert_eq!(cp0.error_epc, 0x10);
    assert_eq!(cp0.status, status::ERL | status::BEV | status::SR);
    cp0.non_maskable_interrupt(0x20);
    assert_eq!(cp0.error_epc, 0x20);
}

#[test]
fn exception_entry_and_return() {
    let mut cp0 = Cp0::default();
    let pc = 0xffff_ffff_8000_1000;
    let handler = cp0.enter(Exception::TlbLoad, Vector::Refill32, pc, true, 0);
    assert_eq!(handler, 0xffff_ffff_8000_0000);
    assert_eq!(cp0.epc, pc - 4);
    assert_eq!(cp0.cause, cause::BD | (2 << cause::EXC_CODE_SHIFT));

    // Nested: general vector, and EPC and BD keep the first exception.
    let handler = cp0.enter(Exception::TlbStore, Vector::Refill32, 0x40, false, 0);
    assert_eq!(handler, 0xffff_ffff_8000_0180);
    assert_eq!(cp0.epc, pc - 4);
    assert_ne!(cp0.cause & cause::BD, 0);

    assert_eq!(cp0.eret(), pc - 4);
    assert_eq!(cp0.status & status::EXL, 0);

    cp0.status |= status::BEV;
    let handler = cp0.enter(Exception::CoprocessorUnusable, Vector::General, 0, false, 1);
    assert_eq!(handler, 0xffff_ffff_bfc0_0380);
    assert_eq!(cp0.cause & cause::CE, 1 << cause::CE_SHIFT);
}

#[test]
fn timer_counts_every_second_clock() {
    let mut cp0 = Cp0::default();
    cp0.write(Register::Compare, 3);
    assert!(!cp0.advance(5));
    assert_eq!(cp0.count, 2);
    assert!(cp0.advance(1));
    assert_eq!(cp0.count, 3);
    assert!(!cp0.interrupt_pending());
    cp0.status = status::IE | cause::IP7;
    assert!(cp0.interrupt_pending());
    cp0.write(Register::Compare, 3);
    assert!(!cp0.interrupt_pending());
}

#[test]
fn page_sizes() {
    for (mask, bytes) in [
        (0, 4 << 10),
        (0x6000, 16 << 10),
        (0x1_e000, 64 << 10),
        (0x7_e000, 256 << 10),
        (0x1f_e000, 1 << 20),
        (0x7f_e000, 4 << 20),
        (0x1ff_e000, 16 << 20),
    ] {
        let entry = TlbEntry {
            page_mask: mask,
            ..TlbEntry::default()
        };
        assert_eq!(entry.page_bytes(), bytes);
    }
}

#[test]
fn translation() {
    let mut tlb = Tlb::default();
    for entry in &mut tlb.entries {
        // Move the unused entries out of the way of address zero.
        entry.entry_hi = 0x7000_0000;
    }
    tlb.entries[5] = TlbEntry {
        page_mask: 0x6000,
        entry_hi: 0x0040_0000 | 0x12,
        // Even page: valid, writable, frame 0x100. Odd page: valid only,
        // uncached, frame 0x204.
        entry_lo0: (0x100 << 6) | 0b110,
        entry_lo1: (0x204 << 6) | 0b01_0010,
        global: false,
    };
    assert_eq!(tlb.find(0x0040_0012), Some(5));
    assert_eq!(tlb.find(0x0040_0013), None);
    let even = tlb.translate(0x0040_0123, 0x12, true).unwrap();
    assert_eq!((even.physical, even.cached), (0x0010_0123, true));
    let odd = tlb.translate(0x0040_5678, 0x12, false).unwrap();
    assert_eq!((odd.physical, odd.cached), (0x0020_5678, false));

    let miss = tlb.translate(0x0040_0123, 0x13, false).unwrap_err();
    assert_eq!((miss.exception, miss.miss), (Exception::TlbLoad, true));
    let write = tlb.translate(0x0040_4000, 0x12, true).unwrap_err();
    assert_eq!(
        (write.exception, write.miss),
        (Exception::TlbModification, false)
    );
    tlb.entries[5].entry_lo0 = 0;
    let invalid = tlb.translate(0x0040_0000, 0x12, true).unwrap_err();
    assert_eq!(
        (invalid.exception, invalid.miss),
        (Exception::TlbStore, false)
    );
}

#[test]
fn modes_and_segments() {
    assert_eq!(Mode::from_status(2 << status::KSU_SHIFT), Mode::User);
    assert_eq!(
        Mode::from_status((2 << status::KSU_SHIFT) | status::EXL),
        Mode::Kernel
    );
    assert_eq!(
        Mode::from_status((2 << status::KSU_SHIFT) | status::ERL),
        Mode::Kernel
    );
}

/// `Status` values that select each mode with 32-bit and 64-bit addresses.
const KERNEL: [u32; 2] = [0, status::KX];
const SUPERVISOR: [u32; 2] = [1 << status::KSU_SHIFT, 1 << status::KSU_SHIFT | status::SX];
const USER: [u32; 2] = [2 << status::KSU_SHIFT, 2 << status::KSU_SHIFT | status::UX];

/// Whether an access is an address error (`E`), mapped (`M`), or direct with
/// the cache used (`C`), not used (`U`) or configured (`K`).
fn kind(status: u32, address: u64) -> char {
    match segment(status, address) {
        None => 'E',
        Some(Segment::Mapped) => 'M',
        Some(Segment::Direct { cache, .. }) => match cache {
            Cache::Used => 'C',
            Cache::NotUsed => 'U',
            Cache::Configured => 'K',
        },
    }
}

#[test]
fn segments_of_each_mode() {
    // n64-systemtest, src/tests/privilege/mod.rs, "SegmentMapDataDriven";
    // the cache column is table 5-5 of the manual. The columns are kernel,
    // supervisor and user mode, each with 32-bit and 64-bit addresses.
    for (address, expected) in [
        (0x0000_0000_0000_1000, "MMMMMM"),
        (0x0000_0000_7fff_f000, "MMMMMM"),
        (0x0000_0000_8000_1000, "EMEMEM"),
        (0x0000_00ff_ffff_f000, "EMEMEM"),
        (0x0000_0100_0000_0000, "EEEEEE"),
        (0x4000_0000_0000_1000, "EMEMEE"),
        (0x4000_00ff_ffff_f000, "EMEMEE"),
        (0x4000_0100_0000_0000, "EEEEEE"),
        (0xc000_0000_0000_1000, "EMEEEE"),
        (0xc000_00ff_7fff_fffc, "EMEEEE"),
        (0xc000_00ff_8000_0000, "EEEEEE"),
        (0xc000_0100_0000_0000, "EEEEEE"),
        (0xffff_ffff_8000_1000, "KKEEEE"),
        (0xffff_ffff_9000_1000, "KKEEEE"),
        (0xffff_ffff_a000_1000, "UUEEEE"),
        (0xffff_ffff_c000_1000, "MMMMEE"),
        (0xffff_ffff_e000_1000, "MMEEEE"),
    ] {
        let found: String = [KERNEL, SUPERVISOR, USER]
            .into_iter()
            .flatten()
            .map(|status| kind(status, address))
            .collect();
        assert_eq!(found, expected, "{address:x}");
    }
}

#[test]
fn windows_on_physical_memory() {
    let window = |status, address| match segment(status, address) {
        Some(Segment::Direct { physical, .. }) => physical,
        other => panic!("{address:x}: {other:?}"),
    };
    assert_eq!(window(0, 0xffff_ffff_8000_0400), 0x400);
    assert_eq!(window(0, 0xffff_ffff_a400_0040), 0x0400_0040);
    // Eight windows of 4 GiB; only number 2 is not cached.
    for number in 0..8 {
        let start = 0x8000_0000_0000_0000 | number << 59;
        let cache = if number == 2 { 'U' } else { 'C' };
        assert_eq!(kind(status::KX, start), cache);
        assert_eq!(window(status::KX, start | 0xa400_0040), 0xa400_0040);
        assert_eq!(kind(status::KX, start | 1 << 32), 'E');
        assert_eq!(kind(status::KX, start | 1 << 58), 'E');
        assert_eq!(kind(0, start), 'E');
        assert_eq!(kind(SUPERVISOR[1], start), 'E');
        assert_eq!(kind(USER[1], start), 'E');
    }
}

#[test]
fn error_level_opens_the_lower_segment() {
    // Manual, section 5.2.4: 2 GiB, not mapped and not cached.
    for wide in [0, status::KX] {
        let bits = status::ERL | wide;
        assert_eq!(kind(bits, 0x1000), 'U');
        assert_eq!(kind(bits, 0x7fff_fffc), 'U');
        assert_eq!(kind(bits, 0xffff_ffff_c000_0000), 'M');
    }
    assert_eq!(kind(status::ERL | status::KX, 0x8000_0000), 'M');
}

#[test]
fn entries_written_and_read_back() {
    // n64-systemtest, src/tests/tlb/mod.rs: page mask pairs, in units of
    // bit 13.
    let mut cp0 = Cp0::default();
    let mut tlb = Tlb::default();
    for (written, kept) in [
        (0, 0),
        (0b11, 0b11),
        (0b11_1111_1111, 0b11_1111_1111),
        (0b1, 0),
        (0b111, 0b11),
        (0b10, 0b11),
        (0b100, 0),
        (0b1000, 0b1100),
        (0b1100_0110_1001, 0b1100_0011_1100),
    ] {
        cp0.write(Register::PageMask, written << 13);
        tlb.write_entry(3, &cp0);
        tlb.read_entry(3, &mut cp0);
        assert_eq!(u64::from(cp0.page_mask), kept << 13, "{written:b}");
    }
    // The global bit needs both halves; the frame number keeps 20 bits.
    let mut round_trip = |mask: u64, low: [u64; 2], high: u64| {
        cp0.write(Register::PageMask, mask << 13);
        cp0.write(Register::EntryLo0, low[0]);
        cp0.write(Register::EntryLo1, low[1]);
        cp0.write(Register::EntryHi, high);
        tlb.write_entry(0, &cp0);
        cp0.write(Register::EntryHi, u64::MAX);
        tlb.read_entry(0, &mut cp0);
        (cp0.entry_lo0, cp0.entry_lo1, cp0.entry_hi)
    };
    let (all, one) = (0x3fff_ffff, 0x03ff_ffff);
    assert_eq!(round_trip(0, [all, 0], 0), (one - 1, 0, 0));
    assert_eq!(
        round_trip(0b11, [all, all], 0xffff_e0ff),
        (one, one, 0xffff_80ff)
    );
    assert_eq!(
        round_trip(0b11_1111_1001, [all, all], 0xffff_e0ff),
        (one, one, 0xff80_60ff)
    );
}
