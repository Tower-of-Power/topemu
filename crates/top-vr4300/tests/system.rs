// SPDX-License-Identifier: MPL-2.0
//! CP0, exceptions, the translation buffer and segments.
//!
//! Register masks repeat the expectations of the hardware-checked suite
//! n64-systemtest (reference 3 of the crate header). Reset state, vectors and
//! the exception rules are from NEC's user's manual U10504E ch. 5 and 6.

use top_vr4300::cp0::{RANDOM_TOP, cause, status};
use top_vr4300::segment::{Mode, Segment, allowed, segment};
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
    for _ in 0..10 {
        cp0.step_random();
    }
    assert_eq!(cp0.random, 21);
    cp0.step_random();
    cp0.step_random();
    assert_eq!(cp0.random, RANDOM_TOP);
    // Above 31 the counter passes through zero to 63.
    cp0.write(Register::Wired, 40);
    for _ in 0..32 {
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
        // frame 0x204.
        entry_lo0: (0x100 << 6) | 0b110,
        entry_lo1: (0x204 << 6) | 0b010,
        global: false,
    };
    assert_eq!(tlb.probe(0x0040_0012), Some(5));
    assert_eq!(tlb.probe(0x0040_0013), None);
    assert_eq!(tlb.translate(0x0040_0123, 0x12, true), Ok(0x0010_0123));
    assert_eq!(tlb.translate(0x0040_5678, 0x12, false), Ok(0x0020_5678));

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
    let kseg0 = 0xffff_ffff_8000_0400;
    assert_eq!(
        segment(kseg0),
        Segment::Direct {
            physical: 0x400,
            cached: true
        }
    );
    assert_eq!(
        segment(0xffff_ffff_a400_0040),
        Segment::Direct {
            physical: 0x0400_0040,
            cached: false
        }
    );
    assert_eq!(segment(0xffff_ffff_c000_0000), Segment::Mapped);
    assert!(allowed(Mode::Kernel, kseg0));
    assert!(!allowed(Mode::User, kseg0));
    assert!(allowed(Mode::Supervisor, 0xffff_ffff_c000_0000));
    assert!(!allowed(Mode::Supervisor, 0xffff_ffff_e000_0000));
    assert!(!allowed(Mode::Kernel, 0x8000_0400));
}
