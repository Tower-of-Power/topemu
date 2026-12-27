// SPDX-License-Identifier: MPL-2.0
//! The TLBs. Expected values are worked out by hand from chapter 3 of the
//! SH7750 hardware manual (crate reference 2).
use top_sh7750::exception::Exception;
use top_sh7750::mmu::{Access, Mmu};
use top_sh7750::peripherals::ccn::{MMUCR, PTEA, PTEH, PTEL, TTB};

const AT: u32 = 1;
const TI: u32 = 1 << 2;
const SV: u32 = 1 << 8;

const V: u32 = 1 << 8;
const D: u32 = 1 << 2;
const SH: u32 = 1 << 1;
/// Privileged read, privileged write, user read, user write.
const PR: [u32; 4] = [0, 1 << 5, 2 << 5, 3 << 5];
const KB1: u32 = 0;
const KB4: u32 = 1 << 4;
const KB64: u32 = 1 << 7;
const MB1: u32 = KB4 | KB64;
const OPEN: u32 = V | D | PR[3];

fn set(mmu: &mut Mmu, address: u32, value: u32) {
    assert_eq!(mmu.write(address, value), Ok(true));
}

fn on() -> Mmu {
    let mut mmu = Mmu::new();
    set(&mut mmu, MMUCR, AT);
    mmu
}

/// Writes entry `index` of the unified TLB through its arrays.
fn enter(mmu: &mut Mmu, index: u32, vpn_asid: u32, ptel: u32) {
    set(mmu, 0xF600_0000 | index << 8, vpn_asid);
    set(mmu, 0xF700_0000 | index << 8, ptel);
}

fn urc(mmu: &Mmu) -> u32 {
    mmu.read(MMUCR).unwrap() >> 10 & 0x3F
}

fn lrui(mmu: &Mmu) -> u32 {
    mmu.read(MMUCR).unwrap() >> 26
}

#[test]
fn registers_keep_their_bits() {
    let mut mmu = Mmu::new();
    for (address, kept) in [
        (PTEH, 0xFFFF_FCFF),
        (PTEL, 0x1FFF_FDFF),
        (PTEA, 0xF),
        (TTB, 0xFFFF_FFFF),
        (MMUCR, 0xFCFC_FF01),
    ] {
        set(&mut mmu, address, 0xFFFF_FFFF);
        assert_eq!(mmu.read(address), Some(kept), "{address:08X}");
    }
    assert_eq!(mmu.read(0xFF00_001C), None);
    assert_eq!(mmu.write(0xFF00_001C, 0), Ok(false));
    mmu.manual_reset();
    assert_eq!(mmu.read(MMUCR), Some(0));
    assert_eq!(mmu.read(PTEA), Some(0xF));
}

#[test]
fn page_sizes() {
    for (size, bits) in [(KB1, 10), (KB4, 12), (KB64, 16), (MB1, 20)] {
        let mut mmu = on();
        let page = 0x1234_5678 >> bits << bits;
        let frame = 0x0ABC_DEF0 >> bits << bits;
        enter(&mut mmu, 5, page, frame | OPEN | size);
        let last = (1 << bits) - 1;
        for offset in [0, last] {
            assert_eq!(
                mmu.data(page + offset, Access::Read, false),
                Ok(frame + offset)
            );
        }
        for outside in [page - 1, page + last + 1] {
            assert_eq!(
                mmu.data(outside, Access::Write, false),
                Err(Exception::DataTlbMissWrite)
            );
        }
    }
}

#[test]
fn protection_and_dirty() {
    use Exception as E;
    let read = E::DataTlbProtectionRead;
    let write = E::DataTlbProtectionWrite;
    // For each PR: privileged read, privileged write, user read, user write.
    let table = [
        [None, Some(write), Some(read), Some(write)],
        [None, None, Some(read), Some(write)],
        [None, Some(write), None, Some(write)],
        [None, None, None, None],
    ];
    for (pr, row) in PR.into_iter().zip(table) {
        for (index, fault) in row.into_iter().enumerate() {
            let access = [Access::Read, Access::Write][index & 1];
            let user = index >= 2;
            let mut mmu = on();
            enter(&mut mmu, 0, 0x4000, V | D | pr);
            let result = mmu.data(0x4000, access, user);
            assert_eq!(result.err(), fault, "{pr:X} {index}");
            // Without D a permitted write raises its own exception.
            enter(&mut mmu, 0, 0x4000, V | pr);
            let clean = fault.or((access == Access::Write).then_some(E::InitialPageWrite));
            let result = mmu.data(0x4000, access, user);
            assert_eq!(result.err(), clean, "{pr:X} {index}");
        }
    }
}

#[test]
fn address_spaces() {
    let ok = |mmu: &mut Mmu, user| mmu.data(0x4000, Access::Read, user).is_ok();
    let mut mmu = on();
    enter(&mut mmu, 0, 0x4000 | 7, OPEN);
    set(&mut mmu, PTEH, 7);
    assert!(ok(&mut mmu, true) && ok(&mut mmu, false));
    set(&mut mmu, PTEH, 8);
    assert!(!ok(&mut mmu, true) && !ok(&mut mmu, false));
    // Single virtual memory: only user mode is held to its space.
    set(&mut mmu, MMUCR, AT | SV);
    assert!(!ok(&mut mmu, true) && ok(&mut mmu, false));
    set(&mut mmu, MMUCR, AT);
    enter(&mut mmu, 0, 0x4000 | 7, OPEN | SH);
    assert!(ok(&mut mmu, true) && ok(&mut mmu, false));
}

#[test]
fn double_matches() {
    let mut mmu = on();
    enter(&mut mmu, 3, 0x4000, OPEN);
    enter(&mut mmu, 9, 0x4000, OPEN);
    let several = Err(Exception::DataTlbMultipleHit);
    assert_eq!(mmu.data(0x4000, Access::Read, false), several);
    // Also for a fetch, as long as the instruction TLB has nothing.
    assert_eq!(mmu.fetch(0x4000, false), several);
    let mut mmu = on();
    for index in 0..2 {
        set(&mut mmu, 0xF200_0000 | index << 8, 0x4000);
        set(&mut mmu, 0xF300_0000 | index << 8, V);
    }
    assert_eq!(
        mmu.fetch(0x4000, false),
        Err(Exception::InstructionTlbMultipleHit)
    );
}

#[test]
fn instruction_tlb_fills_and_replaces_the_oldest() {
    let mut mmu = on();
    assert_eq!(mmu.fetch(0, false), Err(Exception::InstructionTlbMiss));
    for page in 0..5 {
        enter(&mut mmu, page, page << 10, page << 10 | OPEN);
    }
    // From LRUI zero the places are 3, 2, 1 and 0, then 3 again.
    for (page, place) in [(0, 3), (1, 2), (2, 1), (3, 0), (4, 3)] {
        assert_eq!(mmu.fetch(page << 10 | 2, true), Ok(page << 10 | 2));
        let tag = mmu.read(0xF200_0000 | place << 8);
        assert_eq!(tag, Some(page << 10 | V), "page {page}");
    }
    // The LRUI bits after using 0 and then 3, by the table of the manual.
    let mut mmu = on();
    set(&mut mmu, MMUCR, 0b01_1100 << 26 | AT);
    set(&mut mmu, 0xF300_0000, V);
    set(&mut mmu, 0xF300_0300, 0x400 | V);
    set(&mut mmu, 0xF200_0300, 0x400 | V);
    assert_eq!(mmu.fetch(0, false), Ok(0));
    assert_eq!(lrui(&mmu), 0b00_0100);
    assert_eq!(mmu.fetch(0x400, false), Ok(0x400));
    assert_eq!(lrui(&mmu), 0b00_1111);
}

#[test]
fn instruction_protection() {
    for (pr, user) in PR.into_iter().zip([false, false, true, true]) {
        let mut mmu = on();
        enter(&mut mmu, 0, 0, V | pr);
        assert!(mmu.fetch(0, false).is_ok());
        let expected = if user {
            Ok(0)
        } else {
            Err(Exception::InstructionTlbProtection)
        };
        assert_eq!(mmu.fetch(0, true), expected);
    }
}

#[test]
fn replace_counter_and_ldtlb() {
    let mut mmu = on();
    enter(&mut mmu, 0, 0, OPEN);
    set(&mut mmu, MMUCR, 3 << 18 | 1 << 10 | AT);
    let counts: Vec<u32> = (0..4)
        .map(|_| {
            mmu.data(0, Access::Read, false).unwrap();
            urc(&mmu)
        })
        .collect();
    // Three is the boundary.
    assert_eq!(counts, [2, 0, 1, 2]);
    // Above the boundary the counter runs to its end first.
    set(&mut mmu, MMUCR, 3 << 18 | 63 << 10 | AT);
    mmu.data(0, Access::Read, false).unwrap();
    assert_eq!(urc(&mmu), 0);

    set(&mut mmu, MMUCR, 41 << 10 | AT);
    set(&mut mmu, PTEH, 0x8000 | 0x55);
    set(&mut mmu, PTEL, 0x0C00_0000 | OPEN);
    set(&mut mmu, PTEA, 0xA);
    mmu.load();
    assert_eq!(urc(&mmu), 41);
    let entry = 41 << 8;
    assert_eq!(
        mmu.read(0xF600_0000 | entry),
        Some(0x8000 | D << 7 | V | 0x55)
    );
    assert_eq!(mmu.read(0xF700_0000 | entry), Some(0x0C00_0000 | OPEN));
    assert_eq!(mmu.read(0xF780_0000 | entry), Some(0xA));
    assert_eq!(mmu.data(0x8123, Access::Write, true), Ok(0x0C00_0123));
}

#[test]
fn associative_write() {
    const A: u32 = 1 << 7;
    let mut mmu = on();
    enter(&mut mmu, 20, 0x4000 | 7, 0x9000 | OPEN);
    set(&mut mmu, PTEH, 7);
    mmu.fetch(0x4000, true).unwrap();
    // V stays, D goes; the entry number in the address does not count.
    set(&mut mmu, 0xF600_0000 | A, 0x4000 | V);
    assert_eq!(mmu.read(0xF700_1400), Some(0x9000 | V | PR[3]));
    assert_eq!(mmu.read(0xF600_0000), Some(0));
    // V goes from both TLBs.
    set(&mut mmu, 0xF600_0000 | A, 0x4000);
    assert_eq!(mmu.fetch(0x4000, true), Err(Exception::InstructionTlbMiss));
    // The instruction TLB alone, and no match at all.
    set(&mut mmu, 0xF300_0000, V);
    set(&mut mmu, 0xF200_0000, 0x4000 | V | 7);
    set(&mut mmu, 0xF600_0000 | A, 0x4000);
    assert_eq!(mmu.read(0xF200_0000), Some(0x4000 | 7));
    set(&mut mmu, 0xF600_0000 | A, 0x7000 | V);
    // Two matches raise an exception.
    enter(&mut mmu, 1, 0x4000 | 7, OPEN);
    enter(&mut mmu, 2, 0x4000 | 7, OPEN);
    assert_eq!(
        mmu.write(0xF600_0000 | A, 0x4000),
        Err(Exception::DataTlbMultipleHit)
    );
}

#[test]
fn invalidation_and_resets() {
    let full = || {
        let mut mmu = on();
        enter(&mut mmu, 0, 0x4000, OPEN);
        mmu.fetch(0x4000, false).unwrap();
        mmu
    };
    let valid =
        |mmu: &Mmu| [0xF700_0000, 0xF300_0300].map(|address| mmu.read(address).unwrap() & V != 0);
    let mut mmu = full();
    mmu.manual_reset();
    assert_eq!(valid(&mmu), [true; 2]);
    let mut mmu = full();
    set(&mut mmu, MMUCR, TI | AT);
    assert_eq!((valid(&mmu), mmu.read(MMUCR)), ([false; 2], Some(AT)));
    let mut mmu = full();
    mmu.reset();
    assert_eq!((valid(&mmu), mmu.on()), ([false; 2], false));
}

#[test]
fn accessors_expose_control_registers_and_both_tlb_arrays() {
    let mut mmu = on();
    set(&mut mmu, TTB, 0x8C02_0000);
    set(&mut mmu, PTEA, 0xB);
    set(&mut mmu, PTEH, 0x0001_0000 | 0x19);
    set(&mut mmu, PTEL, 0x0C00_4000 | OPEN | KB4);
    mmu.load();
    assert_eq!(mmu.fetch(0x0001_0010, true), Ok(0x0C00_4010));

    let before = mmu;
    assert_eq!(mmu.ttb(), 0x8C02_0000);
    assert_eq!(mmu.ptea(), 0xB);
    assert_eq!(mmu.pteh(), 0x0001_0000 | 0x19);
    assert_eq!(mmu.ptel(), 0x0C00_4000 | OPEN | KB4);
    assert_eq!(mmu.mmucr(), mmu.read(MMUCR).unwrap());
    let u0 = mmu.unified()[0];
    assert_eq!(u0.offset_mask(), 0xFFF);
    assert_eq!(u0.ptea, 0xB);
    assert!(mmu.instruction().iter().any(|entry| entry.ptel & V != 0));
    assert_eq!(mmu, before);
}
