// SPDX-License-Identifier: MPL-2.0

use super::{
    BranchDisplacement, ControlContext, ControlExecError, ControlOutcome,
    decode_branch_displacement, execute_branch, execute_control, execute_dbcc, execute_scc,
};
use crate::cond;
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
fn all_sixteen_conditions_drive_bcc_scc_and_dbcc() {
    for condition in 0u16..16 {
        for ccr in 0u16..32 {
            let expected = cond::test(condition, ccr);
            let mut regs = Registers::reset();
            regs.set_ccr(ccr);
            let bcc_op = 0x6000 | (condition << 8) | 0x06;
            let disp = decode_branch_displacement(bcc_op, None, None).unwrap();
            let outcome =
                execute_branch(Mnemonic::Bcc, bcc_op, 0x1000, disp, &mut regs, no_bus).unwrap();
            assert_eq!(outcome, ControlOutcome::Ok);
            assert_eq!(regs.pc, if expected { 0x1008 } else { 0x1002 });

            let mut regs_s = Registers::reset();
            regs_s.set_ccr(ccr);
            regs_s.d[0] = 0xDEAD_BE55;
            let scc_op = 0x50C0 | (condition << 8);
            execute_scc(
                scc_op,
                0x3002,
                Effective::DataRegister(0),
                &mut regs_s,
                |_, _| panic!("unexpected write"),
            )
            .unwrap();
            assert_eq!(
                regs_s.d[0],
                if expected { 0xDEAD_BEFF } else { 0xDEAD_BE00 }
            );
            assert_eq!(regs_s.pc, 0x3002);
            assert_eq!(regs_s.sr & 0x1F, ccr);

            let mut regs_d = Registers::reset();
            regs_d.set_ccr(ccr);
            regs_d.d[2] = 0xABCD_0002;
            let db_op = 0x50CA | (condition << 8);
            let db_out = execute_dbcc(db_op, 0x2000, -4, &mut regs_d);
            assert_eq!(db_out, ControlOutcome::Ok);
            if expected {
                assert_eq!((regs_d.d[2], regs_d.pc), (0xABCD_0002, 0x2004));
            } else {
                assert_eq!((regs_d.d[2], regs_d.pc), (0xABCD_0001, 0x1FFE));
            }
        }
    }
}

#[test]
fn branches_support_three_displacement_sizes_and_odd_target_errors() {
    let mut regs = Registers::reset();
    let mut mem = [0u8; 32];
    regs.a[7] = 16;

    // 8-bit BSR
    let d8 = decode_branch_displacement(0x6108, None, None).unwrap();
    assert_eq!(d8, BranchDisplacement::Byte(8));
    assert_eq!(
        execute_branch(
            Mnemonic::Bsr,
            0x6108,
            0x1000,
            d8,
            &mut regs,
            mem_cb(&mut mem)
        )
        .unwrap(),
        ControlOutcome::Ok
    );
    assert_eq!((regs.pc, regs.a[7]), (0x100A, 12));
    assert_eq!(&mem[12..16], &0x1002u32.to_be_bytes());

    // 16-bit BRA
    let d16 = decode_branch_displacement(0x6000, Some(0xFFF0), None).unwrap();
    assert_eq!(d16, BranchDisplacement::Word(-16));
    assert_eq!(
        execute_branch(Mnemonic::Bra, 0x6000, 0x1000, d16, &mut regs, no_bus).unwrap(),
        ControlOutcome::Ok
    );
    assert_eq!(regs.pc, 0x0FF2);

    // 32-bit BSR (0x61FF)
    let d32 = decode_branch_displacement(0x61FF, Some(0x0010), Some(0x0020)).unwrap();
    assert_eq!(d32, BranchDisplacement::Long(0x0010_0020));
    assert_eq!(
        execute_branch(
            Mnemonic::Bsr,
            0x61FF,
            0x1000,
            d32,
            &mut regs,
            mem_cb(&mut mem)
        )
        .unwrap(),
        ControlOutcome::Ok
    );
    assert_eq!((regs.pc, regs.a[7]), (0x0010_1022, 8));
    assert_eq!(&mem[8..12], &0x1006u32.to_be_bytes());

    // Odd target raises address error when taken, not when skipped.
    let odd = BranchDisplacement::Byte(1);
    assert_eq!(
        execute_branch(Mnemonic::Bra, 0x6001, 0x1000, odd, &mut regs, no_bus).unwrap(),
        ControlOutcome::AddressError {
            target: 0x1003,
            instruction_address: 0x1000,
        }
    );
    regs.set_ccr(Z);
    assert_eq!(
        execute_branch(Mnemonic::Bcc, 0x6601, 0x1000, odd, &mut regs, no_bus).unwrap(),
        ControlOutcome::Ok
    );
    assert_eq!(regs.pc, 0x1002);

    assert_eq!(
        decode_branch_displacement(0x60FF, Some(0x0001), None),
        Err(ControlExecError::MissingDisplacement)
    );
}

#[test]
fn dbcc_stops_at_minus_one_and_preserves_upper_word() {
    let mut regs = Registers::reset();
    regs.d[0] = 0x1234_0000;
    assert_eq!(
        execute_dbcc(0x51C8, 0x3000, -8, &mut regs),
        ControlOutcome::Ok
    );
    assert_eq!((regs.d[0], regs.pc), (0x1234_FFFF, 0x3004));

    regs.d[0] = 0x1234_0001;
    assert_eq!(
        execute_dbcc(0x51C8, 0x3000, -3, &mut regs),
        ControlOutcome::AddressError {
            target: 0x2FFF,
            instruction_address: 0x3000,
        }
    );
}

#[test]
fn jsr_rts_and_jmp_follow_stack_order_and_check_odd_targets() {
    let mut regs = Registers::reset();
    let mut mem = [0u8; 64];
    regs.a[7] = 40;

    // JSR to 0x4000 from 0x1000 (next_pc = 0x1006)
    assert_eq!(
        execute_control(
            Mnemonic::Jsr,
            0x4EB9,
            ControlContext {
                op_pc: 0x1000,
                next_pc: 0x1006,
                displacement: None,
            },
            Effective::Memory(0x4000),
            &mut regs,
            mem_cb(&mut mem),
        )
        .unwrap(),
        ControlOutcome::Ok
    );
    assert_eq!((regs.pc, regs.a[7]), (0x4000, 36));
    assert_eq!(
        execute_control(
            Mnemonic::Rts,
            0x4E75,
            ControlContext {
                op_pc: 0x4000,
                next_pc: 0x4002,
                displacement: None,
            },
            Effective::Immediate(0),
            &mut regs,
            mem_cb(&mut mem),
        )
        .unwrap(),
        ControlOutcome::Ok
    );
    assert_eq!((regs.pc, regs.a[7]), (0x1006, 40));

    // Odd target on JMP reports address error.
    assert_eq!(
        execute_control(
            Mnemonic::Jmp,
            0x4ED0,
            ControlContext {
                op_pc: 0x6000,
                next_pc: 0x6002,
                displacement: None,
            },
            Effective::Memory(0x6003),
            &mut regs,
            no_bus,
        )
        .unwrap(),
        ControlOutcome::AddressError {
            target: 0x6003,
            instruction_address: 0x6000,
        }
    );
}

#[test]
fn rtr_and_rtd_pop_in_order() {
    let mut regs = Registers::reset();
    let mut mem = [0u8; 64];

    // RTR restores CCR only, then pops PC.
    regs.set_sr(0x2700 | X | N);
    regs.a[7] = 34;
    mem[34..36].copy_from_slice(&(0xFF00u16 | C | V).to_be_bytes());
    mem[36..40].copy_from_slice(&0x5000u32.to_be_bytes());
    assert_eq!(
        execute_control(
            Mnemonic::Rtr,
            0x4E77,
            ControlContext {
                op_pc: 0x4000,
                next_pc: 0x4002,
                displacement: None,
            },
            Effective::Immediate(0),
            &mut regs,
            mem_cb(&mut mem),
        )
        .unwrap(),
        ControlOutcome::Ok
    );
    assert_eq!((regs.sr, regs.pc, regs.a[7]), (0x2700 | C | V, 0x5000, 40));

    // RTD pops PC then adds signed displacement to A7.
    regs.a[7] = 36;
    mem[36..40].copy_from_slice(&0x6000u32.to_be_bytes());
    assert_eq!(
        execute_control(
            Mnemonic::Rtd,
            0x4E74,
            ControlContext {
                op_pc: 0x5000,
                next_pc: 0x5004,
                displacement: Some(12),
            },
            Effective::Immediate(0),
            &mut regs,
            mem_cb(&mut mem),
        )
        .unwrap(),
        ControlOutcome::Ok
    );
    assert_eq!((regs.pc, regs.a[7]), (0x6000, 52));
}

#[test]
fn odd_target_calls_push_before_fault() {
    let mut regs = Registers::reset();
    let mut mem = [0u8; 64];
    regs.a[7] = 48;
    let odd = BranchDisplacement::Byte(1);
    assert_eq!(
        execute_branch(
            Mnemonic::Bsr,
            0x6101,
            0x1000,
            odd,
            &mut regs,
            mem_cb(&mut mem)
        )
        .unwrap(),
        ControlOutcome::AddressError {
            target: 0x1003,
            instruction_address: 0x1000,
        }
    );
    assert_eq!(regs.a[7], 44);
    assert_eq!(&mem[44..48], &0x1002u32.to_be_bytes());

    assert_eq!(
        execute_control(
            Mnemonic::Jsr,
            0x4ED0,
            ControlContext {
                op_pc: 0x2000,
                next_pc: 0x2002,
                displacement: None,
            },
            Effective::Memory(0x2005),
            &mut regs,
            mem_cb(&mut mem),
        )
        .unwrap(),
        ControlOutcome::AddressError {
            target: 0x2005,
            instruction_address: 0x2000,
        }
    );
    assert_eq!(regs.a[7], 40);
    assert_eq!(&mem[40..44], &0x2002u32.to_be_bytes());
}

#[test]
fn odd_target_returns_pop_before_fault() {
    let mut regs = Registers::reset();
    let mut mem = [0u8; 64];
    regs.a[7] = 40;
    mem[40..44].copy_from_slice(&0x3001u32.to_be_bytes());
    assert_eq!(
        execute_control(
            Mnemonic::Rts,
            0x4E75,
            ControlContext {
                op_pc: 0x3000,
                next_pc: 0x3002,
                displacement: None,
            },
            Effective::Immediate(0),
            &mut regs,
            mem_cb(&mut mem),
        )
        .unwrap(),
        ControlOutcome::AddressError {
            target: 0x3001,
            instruction_address: 0x3000,
        }
    );
    assert_eq!(regs.a[7], 44);

    regs.a[7] = 38;
    mem[38..40].copy_from_slice(&(0xFF00u16 | C).to_be_bytes());
    mem[40..44].copy_from_slice(&0x4003u32.to_be_bytes());
    assert_eq!(
        execute_control(
            Mnemonic::Rtr,
            0x4E77,
            ControlContext {
                op_pc: 0x4000,
                next_pc: 0x4002,
                displacement: None,
            },
            Effective::Immediate(0),
            &mut regs,
            mem_cb(&mut mem),
        )
        .unwrap(),
        ControlOutcome::AddressError {
            target: 0x4003,
            instruction_address: 0x4000,
        }
    );
    assert_eq!((regs.a[7], regs.sr & 0x1F), (44, C));

    regs.a[7] = 40;
    mem[40..44].copy_from_slice(&0x5005u32.to_be_bytes());
    assert_eq!(
        execute_control(
            Mnemonic::Rtd,
            0x4E74,
            ControlContext {
                op_pc: 0x5000,
                next_pc: 0x5004,
                displacement: Some(8),
            },
            Effective::Immediate(0),
            &mut regs,
            mem_cb(&mut mem),
        )
        .unwrap(),
        ControlOutcome::AddressError {
            target: 0x5005,
            instruction_address: 0x5000,
        }
    );
    assert_eq!(regs.a[7], 52);
}

#[test]
fn link_and_unlk_handle_long_displacement_and_a7_aliasing() {
    let mut regs = Registers::reset();
    let mut mem = [0u8; 64];
    regs.a[6] = 0x1122_3344;
    regs.a[7] = 48;

    execute_control(
        Mnemonic::LinkLong,
        0x480E,
        ControlContext {
            op_pc: 0x1000,
            next_pc: 0x1006,
            displacement: Some(-16),
        },
        Effective::Immediate(0),
        &mut regs,
        mem_cb(&mut mem),
    )
    .unwrap();
    assert_eq!((regs.a[6], regs.a[7]), (44, 28));
    assert_eq!(&mem[44..48], &0x1122_3344u32.to_be_bytes());

    execute_control(
        Mnemonic::Unlk,
        0x4E5E,
        ControlContext {
            op_pc: 0x1006,
            next_pc: 0x1008,
            displacement: None,
        },
        Effective::Immediate(0),
        &mut regs,
        mem_cb(&mut mem),
    )
    .unwrap();
    assert_eq!((regs.a[6], regs.a[7]), (0x1122_3344, 48));

    // LINK A7 pushes original A7; UNLK A7 restores popped A7 without +4.
    regs.a[7] = 48;
    execute_control(
        Mnemonic::Link,
        0x4E57,
        ControlContext {
            op_pc: 0x1008,
            next_pc: 0x100C,
            displacement: Some(-8),
        },
        Effective::Immediate(0),
        &mut regs,
        mem_cb(&mut mem),
    )
    .unwrap();
    assert_eq!(regs.a[7], 36);
    assert_eq!(&mem[44..48], &48u32.to_be_bytes());

    regs.a[7] = 44;
    execute_control(
        Mnemonic::Unlk,
        0x4E5F,
        ControlContext {
            op_pc: 0x100C,
            next_pc: 0x100E,
            displacement: None,
        },
        Effective::Immediate(0),
        &mut regs,
        mem_cb(&mut mem),
    )
    .unwrap();
    assert_eq!(regs.a[7], 48);
}
