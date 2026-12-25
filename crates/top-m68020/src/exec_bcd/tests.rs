// SPDX-License-Identifier: MPL-2.0

use super::{BcdExecError, execute_bcd};
use crate::decode::Mnemonic;
use crate::ea::Effective;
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
fn abcd_and_sbcd_register_and_predecrement_modes() {
    let mut regs = Registers::reset();
    regs.set_ccr(Z);
    regs.d[0] = 0x1234_5619;
    regs.d[1] = 0xABCD_EF28;
    // ABCD D0, D1
    execute_bcd(
        Mnemonic::Abcd,
        0xC300,
        None,
        Effective::DataRegister(1),
        &mut regs,
        no_bus,
    )
    .unwrap();
    assert_eq!(regs.d[1], 0xABCD_EF47);
    assert_eq!(regs.sr & 0x1F, 0);

    // SBCD -(A0), -(A1) with X set and carry into Z preservation check
    let mut mem = [0u8; 8];
    mem[3] = 0x20;
    mem[7] = 0x21;
    regs.a[0] = 4;
    regs.a[1] = 8;
    regs.set_ccr(X | Z);
    execute_bcd(
        Mnemonic::Sbcd,
        0x8308,
        None,
        Effective::Memory(0),
        &mut regs,
        mem_cb(&mut mem),
    )
    .unwrap();
    assert_eq!((regs.a[0], regs.a[1]), (3, 7));
    assert_eq!(mem[7], 0x00);
    assert_eq!(regs.sr & 0x1F, Z);
}

#[test]
fn abcd_and_sbcd_step_a7_by_two_for_bytes() {
    let mut regs = Registers::reset();
    let mut mem = [0u8; 16];
    mem[10] = 0x05;
    mem[12] = 0x07;
    regs.a[7] = 14;
    regs.set_ccr(Z);
    // ABCD -(A7), -(A7): reads 12 (0x07), then reads 10 (0x05), writes 10 (0x12)
    execute_bcd(
        Mnemonic::Abcd,
        0xCF0F,
        None,
        Effective::Memory(0),
        &mut regs,
        mem_cb(&mut mem),
    )
    .unwrap();
    assert_eq!(regs.a[7], 10);
    assert_eq!(mem[10], 0x12);
    assert_eq!(regs.sr & 0x1F, 0);
}

#[test]
fn nbcd_updates_register_and_memory_and_rejects_bad_targets() {
    let mut regs = Registers::reset();
    regs.d[3] = 0xDEAD_0001;
    regs.set_ccr(Z);
    execute_bcd(
        Mnemonic::Nbcd,
        0x4803,
        None,
        Effective::DataRegister(3),
        &mut regs,
        no_bus,
    )
    .unwrap();
    assert_eq!(regs.d[3], 0xDEAD_0099);
    assert_eq!(regs.sr & 0x1F, N | X | C);

    let mut mem = [0u8; 4];
    mem[1] = 0x00;
    regs.set_ccr(Z | V);
    execute_bcd(
        Mnemonic::Nbcd,
        0x4810,
        None,
        Effective::Memory(1),
        &mut regs,
        mem_cb(&mut mem),
    )
    .unwrap();
    assert_eq!(mem[1], 0x00);
    assert_eq!(regs.sr & 0x1F, Z);

    assert_eq!(
        execute_bcd(
            Mnemonic::Nbcd,
            0x483C,
            None,
            Effective::Immediate(0),
            &mut regs,
            |_, _| 0,
        ),
        Err(BcdExecError::InvalidTarget)
    );
}

#[test]
fn pack_and_unpk_preserve_upper_bits_and_ccr_and_handle_a7() {
    let mut regs = Registers::reset();
    let initial_ccr = X | N | Z | V | C;
    regs.set_ccr(initial_ccr);
    regs.d[0] = 0xAAAA_3432;
    regs.d[1] = 0xBBBB_CCCC;
    execute_bcd(
        Mnemonic::Pack,
        0x8340,
        Some(0x0000),
        Effective::DataRegister(1),
        &mut regs,
        no_bus,
    )
    .unwrap();
    assert_eq!(regs.d[1], 0xBBBB_CC42);
    assert_eq!(regs.sr & 0x1F, initial_ccr);

    execute_bcd(
        Mnemonic::Unpk,
        0x8181,
        Some(0x3030),
        Effective::DataRegister(0),
        &mut regs,
        no_bus,
    )
    .unwrap();
    assert_eq!(regs.d[0], 0xAAAA_3432);
    assert_eq!(regs.sr & 0x1F, initial_ccr);

    // UNPK -(A7), -(A7), #$3030: byte pop decrements A7 by 2, word push by 2
    let mut mem = [0u8; 16];
    mem[14] = 0x59;
    regs.a[7] = 16;
    execute_bcd(
        Mnemonic::Unpk,
        0x8F8F,
        Some(0x3030),
        Effective::Memory(0),
        &mut regs,
        mem_cb(&mut mem),
    )
    .unwrap();
    assert_eq!(regs.a[7], 12);
    assert_eq!(&mem[12..14], &[0x35, 0x39]);

    // PACK -(A0), -(A1), #$0000: word pop steps by 2, byte push steps by 1
    regs.a[0] = 8;
    regs.a[1] = 4;
    mem[6] = 0x37;
    mem[7] = 0x38;
    execute_bcd(
        Mnemonic::Pack,
        0x8348,
        Some(0x0000),
        Effective::Memory(0),
        &mut regs,
        mem_cb(&mut mem),
    )
    .unwrap();
    assert_eq!((regs.a[0], regs.a[1]), (6, 3));
    assert_eq!(mem[3], 0x78);
    assert_eq!(regs.sr & 0x1F, initial_ccr);

    assert_eq!(
        execute_bcd(
            Mnemonic::Pack,
            0x8140,
            None,
            Effective::DataRegister(0),
            &mut regs,
            |_, _| 0,
        ),
        Err(BcdExecError::MissingAdjustment)
    );
}
