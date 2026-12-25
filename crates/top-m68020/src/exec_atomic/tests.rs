// SPDX-License-Identifier: MPL-2.0

use super::{
    CheckOutcome, RmwCheckError, cas_size, execute_cas, execute_cas2, execute_chk,
    execute_chk2_cmp2, execute_tas,
};
use crate::ea::{Effective, Size};
use crate::second::{BoundsCheck, CompareAndSwap, GeneralRegister};
use crate::state::{CCR_C as C, CCR_N as N, CCR_V as V, CCR_X as X, CCR_Z as Z, Registers};

fn no_bus(_addr: u32, _write: Option<u8>) -> u8 {
    panic!("unexpected bus access");
}

fn mem_cb(mem: &mut [u8]) -> impl FnMut(u32, Option<u8>) -> u8 + '_ {
    move |addr, write| match write {
        None => mem[addr as usize],
        Some(value) => {
            mem[addr as usize] = value;
            0
        }
    }
}

#[test]
fn tas_tests_old_value_and_sets_bit_seven() {
    let mut regs = Registers::reset();
    regs.set_ccr(X | V | C);
    regs.d[0] = 0x1234_5600;
    execute_tas(Effective::DataRegister(0), &mut regs, no_bus).unwrap();
    assert_eq!(regs.d[0], 0x1234_5680);
    assert_eq!(regs.sr & 0x1F, X | Z);

    let mut mem = [0x85u8; 4];
    execute_tas(Effective::Memory(2), &mut regs, mem_cb(&mut mem)).unwrap();
    assert_eq!(mem[2], 0x85);
    assert_eq!(regs.sr & 0x1F, X | N);
}

#[test]
fn cas_swaps_on_match_and_loads_dc_on_mismatch() {
    let mut regs = Registers::reset();
    let mut mem = [0u8; 8];
    mem[0..4].copy_from_slice(&0x1234_5678u32.to_be_bytes());
    regs.d[1] = 0x1234_5678;
    regs.d[2] = 0xDEAD_BEEF;
    regs.set_ccr(X | C | V);
    let spec = CompareAndSwap {
        update: 2,
        compare: 1,
    };
    assert!(
        execute_cas(
            Size::Long,
            spec,
            Effective::Memory(0),
            &mut regs,
            mem_cb(&mut mem),
        )
        .unwrap()
    );
    assert_eq!(&mem[0..4], &0xDEAD_BEEFu32.to_be_bytes());
    assert_eq!(regs.sr & 0x1F, X | Z);

    // Mismatch on word preserves upper 16 bits of Dc and leaves memory untouched.
    regs.d[1] = 0xAAAA_1000;
    mem[4..6].copy_from_slice(&0x2000u16.to_be_bytes());
    assert!(
        !execute_cas(
            Size::Word,
            spec,
            Effective::Memory(4),
            &mut regs,
            mem_cb(&mut mem),
        )
        .unwrap()
    );
    assert_eq!(regs.d[1], 0xAAAA_2000);
    assert_eq!(&mem[4..6], &0x2000u16.to_be_bytes());
    assert_eq!(regs.sr & 0x1F, X);

    // Byte-size match updates only the single byte.
    mem[6] = 0x3C;
    regs.d[1] = 0x5555_553C;
    regs.d[2] = 0x7777_77A5;
    assert!(
        execute_cas(
            Size::Byte,
            spec,
            Effective::Memory(6),
            &mut regs,
            mem_cb(&mut mem),
        )
        .unwrap()
    );
    assert_eq!(mem[6], 0xA5);
    assert_eq!(regs.sr & 0x1F, X | Z);
}

#[test]
fn cas2_handles_both_equal_first_fail_and_second_fail() {
    let mut regs = Registers::reset();
    let mut mem = [0u8; 16];
    mem[0..4].copy_from_slice(&10u32.to_be_bytes());
    mem[8..12].copy_from_slice(&20u32.to_be_bytes());
    regs.a[0] = 0;
    regs.a[1] = 8;
    regs.d[0] = 10;
    regs.d[1] = 20;
    regs.d[2] = 99;
    regs.d[3] = 88;
    let p1 = (
        GeneralRegister {
            address: true,
            number: 0,
        },
        CompareAndSwap {
            update: 2,
            compare: 0,
        },
    );
    let p2 = (
        GeneralRegister {
            address: true,
            number: 1,
        },
        CompareAndSwap {
            update: 3,
            compare: 1,
        },
    );
    regs.set_ccr(X);
    assert!(execute_cas2(Size::Long, p1, p2, &mut regs, mem_cb(&mut mem)).unwrap());
    assert_eq!(&mem[0..4], &99u32.to_be_bytes());
    assert_eq!(&mem[8..12], &88u32.to_be_bytes());
    assert_eq!(regs.sr & 0x1F, X | Z);

    // Word-size swap updates only the low 16 bits.
    mem[0..2].copy_from_slice(&0x1111u16.to_be_bytes());
    mem[8..10].copy_from_slice(&0x2222u16.to_be_bytes());
    regs.d[0] = 0xAAAA_1111;
    regs.d[1] = 0xBBBB_2222;
    regs.d[2] = 0xCCCC_3333;
    regs.d[3] = 0xDDDD_4444;
    regs.set_ccr(X);
    assert!(execute_cas2(Size::Word, p1, p2, &mut regs, mem_cb(&mut mem)).unwrap());
    assert_eq!(&mem[0..2], &0x3333u16.to_be_bytes());
    assert_eq!(&mem[8..10], &0x4444u16.to_be_bytes());
    assert_eq!(regs.sr & 0x1F, X | Z);
    mem[0..4].copy_from_slice(&99u32.to_be_bytes());
    mem[8..12].copy_from_slice(&88u32.to_be_bytes());

    // First fails: neither memory location updates, both Dc loaded, flags from op1.
    regs.d[0] = 50;
    regs.d[1] = 123;
    regs.set_ccr(X);
    assert!(!execute_cas2(Size::Long, p1, p2, &mut regs, mem_cb(&mut mem)).unwrap());
    assert_eq!(&mem[0..4], &99u32.to_be_bytes());
    assert_eq!(&mem[8..12], &88u32.to_be_bytes());
    assert_eq!((regs.d[0], regs.d[1]), (99, 88));
    assert_eq!(regs.sr & (X | Z), X);

    // Second fails: neither memory location updates, both Dc loaded.
    regs.d[0] = 99;
    regs.d[1] = 77;
    assert!(!execute_cas2(Size::Long, p1, p2, &mut regs, mem_cb(&mut mem)).unwrap());
    assert_eq!(&mem[0..4], &99u32.to_be_bytes());
    assert_eq!(&mem[8..12], &88u32.to_be_bytes());
    assert_eq!((regs.d[0], regs.d[1]), (99, 88));

    // Byte size rejected.
    assert_eq!(
        execute_cas2(Size::Byte, p1, p2, &mut regs, mem_cb(&mut mem)),
        Err(RmwCheckError::InvalidSize)
    );
}

#[test]
fn chk_checks_signed_bounds_and_sets_n_on_negative() {
    let mut regs = Registers::reset();
    regs.set_ccr(X | C | V | Z);
    regs.d[0] = 5;
    assert_eq!(
        execute_chk(0x4180, Size::Word, 10, &mut regs).unwrap(),
        CheckOutcome::Ok
    );
    assert_eq!(regs.sr & 0x1F, X);

    regs.d[0] = 0xFFFF_FFFF; // -1
    assert_eq!(
        execute_chk(0x4180, Size::Word, 10, &mut regs).unwrap(),
        CheckOutcome::TrapChk
    );
    assert_eq!(regs.sr & 0x1F, X | N);

    regs.d[0] = 10;
    assert_eq!(
        execute_chk(0x4180, Size::Word, 10, &mut regs).unwrap(),
        CheckOutcome::Ok
    );
    assert_eq!(regs.sr & 0x1F, X);

    regs.d[0] = 11;
    assert_eq!(
        execute_chk(0x4100, Size::Long, 10, &mut regs).unwrap(),
        CheckOutcome::TrapChk
    );
    assert_eq!(regs.sr & 0x1F, X);
}

#[test]
fn cas_size_and_chk2_size_encodings_match_manual() {
    assert_eq!(cas_size(0x08FC), None);
    assert_eq!(cas_size(0x0AFC), Some(Size::Byte));
    assert_eq!(cas_size(0x0CFC), Some(Size::Word));
    assert_eq!(cas_size(0x0EFC), Some(Size::Long));
    assert_eq!(Size::from_field(0x00D0 >> 9), Some(Size::Byte));
    assert_eq!(Size::from_field(0x02D0 >> 9), Some(Size::Word));
    assert_eq!(Size::from_field(0x04D0 >> 9), Some(Size::Long));
    assert_eq!(Size::from_field(0x06D0 >> 9), None);
}

#[test]
fn chk2_handles_word_and_long_sizes() {
    let mut regs = Registers::reset();
    let check_d0 = BoundsCheck {
        register: GeneralRegister {
            address: false,
            number: 0,
        },
        trap: true,
    };
    let word_mem = [0xFF, 0xF0, 0x00, 0x10]; // [-16, 16]
    regs.d[0] = 0x1234_FFF0;
    regs.set_ccr(X);
    assert_eq!(
        execute_chk2_cmp2(Size::Word, check_d0, Effective::Memory(0), &mut regs, |a| {
            word_mem[a as usize]
        })
        .unwrap(),
        CheckOutcome::Ok
    );
    assert_eq!(regs.sr & 0x1F, X | Z);

    let long_mem = [
        0x00, 0x00, 0x01, 0x00, // 0x100
        0x00, 0x00, 0x02, 0x00, // 0x200
    ];
    regs.d[0] = 0x0000_0201;
    regs.set_ccr(X);
    assert_eq!(
        execute_chk2_cmp2(Size::Long, check_d0, Effective::Memory(0), &mut regs, |a| {
            long_mem[a as usize]
        })
        .unwrap(),
        CheckOutcome::TrapChk
    );
    assert_eq!(regs.sr & 0x1F, X | C);
}

#[test]
fn chk2_and_cmp2_handle_signed_and_address_register_bounds() {
    let mut regs = Registers::reset();
    let mem = [0xFB, 0x05, 0, 0, 0, 0, 0, 0];
    let cmp_d0 = BoundsCheck {
        register: GeneralRegister {
            address: false,
            number: 0,
        },
        trap: false,
    };
    let check_d0 = BoundsCheck {
        trap: true,
        ..cmp_d0
    };
    for (val, expected_z, expected_c) in [
        (0xFAu32, false, true),
        (0xFB, true, false),
        (0x00, false, false),
        (0x05, true, false),
        (0x06, false, true),
    ] {
        regs.d[0] = val;
        regs.set_ccr(X);
        let outcome =
            execute_chk2_cmp2(Size::Byte, check_d0, Effective::Memory(0), &mut regs, |a| {
                mem[a as usize]
            })
            .unwrap();
        assert_eq!(
            outcome,
            if expected_c {
                CheckOutcome::TrapChk
            } else {
                CheckOutcome::Ok
            }
        );
        let expected = X | if expected_z { Z } else { 0 } | if expected_c { C } else { 0 };
        assert_eq!(regs.sr & 0x1F, expected, "val={val:#x}");
    }

    regs.d[0] = 0x10;
    assert_eq!(
        execute_chk2_cmp2(Size::Byte, cmp_d0, Effective::Memory(0), &mut regs, |a| {
            mem[a as usize]
        })
        .unwrap(),
        CheckOutcome::Ok
    );
    assert_eq!(regs.sr & C, C);

    let addr_check = BoundsCheck {
        register: GeneralRegister {
            address: true,
            number: 0,
        },
        trap: false,
    };
    regs.a[0] = 0xFFFF_FFFC; // -4 in 32-bit, inside [-5, 5]
    execute_chk2_cmp2(
        Size::Byte,
        addr_check,
        Effective::Memory(0),
        &mut regs,
        |a| mem[a as usize],
    )
    .unwrap();
    assert_eq!(regs.sr & (Z | C), 0);
}

#[test]
fn chk2_and_cmp2_handle_unsigned_and_equal_bounds() {
    let mut regs = Registers::reset();
    let mut mem = [0x10u8, 0xF0];
    let cmp_d0 = BoundsCheck {
        register: GeneralRegister {
            address: false,
            number: 0,
        },
        trap: false,
    };
    for (val, outside) in [(0x0Fu32, true), (0x80, false), (0xF1, true)] {
        regs.d[0] = val;
        regs.set_ccr(X);
        execute_chk2_cmp2(Size::Byte, cmp_d0, Effective::Memory(0), &mut regs, |a| {
            mem[a as usize]
        })
        .unwrap();
        assert_eq!(regs.sr & C != 0, outside, "unsigned val={val:#x}");
    }
    mem = [0x42, 0x42];
    regs.d[0] = 0x42;
    regs.set_ccr(0);
    execute_chk2_cmp2(
        Size::Byte,
        BoundsCheck {
            trap: true,
            ..cmp_d0
        },
        Effective::Memory(0),
        &mut regs,
        |a| mem[a as usize],
    )
    .unwrap();
    assert_eq!(regs.sr & (Z | C), Z);
}
