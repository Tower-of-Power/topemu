// SPDX-License-Identifier: MPL-2.0

use super::{SystemOutcome, execute_movec, execute_moves, execute_status_op, execute_system_trap};
use crate::decode::Mnemonic;
use crate::ea::{Effective, Size};
use crate::exception::{Frame, Vector};
use crate::second::{AlternateMove, GeneralRegister};
use crate::state::{
    CACR_C, CACR_CE, CACR_E, CACR_F, CCR_C, CCR_V, CCR_Z, Cache, Registers, SR_M, SR_S,
};

const PRIV: SystemOutcome = SystemOutcome::Exception {
    vector: Vector::PRIVILEGE,
    frame: Frame::Short,
};

const ILLEGAL: SystemOutcome = SystemOutcome::Exception {
    vector: Vector::ILLEGAL,
    frame: Frame::Short,
};

#[test]
fn privileged_instructions_trap_in_user_mode() {
    let mut regs = Registers::reset();
    regs.set_sr(0x0000);
    let mut cache = Cache::empty();
    assert_eq!(execute_movec(0x4E7A, 0x0801, &mut regs, &mut cache), PRIV);
    assert_eq!(
        execute_moves(
            Size::Byte,
            AlternateMove {
                register: GeneralRegister {
                    address: false,
                    number: 0,
                },
                to_memory: false,
            },
            Effective::Memory(0),
            &mut regs,
            |_, _| 0,
        )
        .unwrap(),
        PRIV
    );
    for (mnemonic, imm) in [
        (Mnemonic::MoveFromSr, None),
        (Mnemonic::MoveToSr, Some(0x2700)),
        (Mnemonic::MoveUsp, None),
        (Mnemonic::OriToSr, Some(0x0700)),
        (Mnemonic::AndiToSr, Some(0xF8FF)),
        (Mnemonic::EoriToSr, Some(0x0001)),
    ] {
        assert_eq!(
            execute_status_op(mnemonic, 0x4E60, imm, Effective::DataRegister(0), &mut regs)
                .unwrap()
                .0,
            PRIV,
            "{mnemonic:?}"
        );
    }
    assert_eq!(
        execute_system_trap(Mnemonic::Stop, 0x4E72, Some(0x2700), &mut regs).unwrap(),
        PRIV
    );
    assert_eq!(
        execute_system_trap(Mnemonic::Reset, 0x4E70, None, &mut regs).unwrap(),
        PRIV
    );
}

#[test]
fn movec_covers_every_register_cache_flags_and_illegal_codes() {
    let mut regs = Registers::reset();
    let mut cache = Cache::empty();
    cache.fill(0x1000, true, 0x1111_2222);
    cache.fill(0x1004, true, 0x3333_4444);

    // Every valid control register round-trips with documented masking.
    for (code, value, expected) in [
        (0x000u16, 0xFFFF_FFF5u32, 5u32),
        (0x001, 0xFFFF_FFF3, 3),
        (
            0x002,
            u32::from(CACR_E | CACR_F | 0xF0),
            u32::from(CACR_E | CACR_F),
        ),
        (0x800, 0x0011_2233, 0x0011_2233),
        (0x801, 0x0044_5566, 0x0044_5566),
        (0x802, 0x0000_0004, 0x0000_0004),
        (0x803, 0x0077_8899, 0x0077_8899),
    ] {
        regs.d[0] = value;
        assert_eq!(
            execute_movec(0x4E7B, code, &mut regs, &mut cache),
            SystemOutcome::Ok
        );
        regs.d[1] = 0xDEAD_BEEF;
        assert_eq!(
            execute_movec(0x4E7A, 0x1000 | code, &mut regs, &mut cache),
            SystemOutcome::Ok
        );
        assert_eq!(regs.d[1], expected, "MOVEC code={code:#05x}");
    }

    // CE clears only the entry at CAAR (0x04 -> index 1), leaving 0x1000.
    regs.d[0] = u32::from(CACR_E | CACR_CE);
    assert_eq!(
        execute_movec(0x4E7B, 0x0002, &mut regs, &mut cache),
        SystemOutcome::Ok
    );
    assert_eq!(cache.lookup(0x1000, true), Some(0x1111_2222));
    assert_eq!(cache.lookup(0x1004, true), None);
    assert_eq!(regs.cacr, CACR_E);

    // C clears the whole cache and reads back zero.
    regs.d[0] = u32::from(CACR_C);
    assert_eq!(
        execute_movec(0x4E7B, 0x0002, &mut regs, &mut cache),
        SystemOutcome::Ok
    );
    assert_eq!(cache.lookup(0x1000, true), None);
    assert_eq!(regs.cacr, 0);

    // ISP aliases A7 while M == 0; MSP aliases A7 while M == 1.
    regs.a[7] = 0xAAAA_0000;
    assert_eq!(
        execute_movec(0x4E7A, 0x2804, &mut regs, &mut cache),
        SystemOutcome::Ok
    );
    assert_eq!(regs.d[2], 0xAAAA_0000);
    regs.set_sr(SR_S | SR_M);
    regs.d[3] = 0xBBBB_0000;
    assert_eq!(
        execute_movec(0x4E7B, 0x3803, &mut regs, &mut cache),
        SystemOutcome::Ok
    );
    assert_eq!(regs.a[7], 0xBBBB_0000);

    // Illegal 68040 control register code raises Illegal Instruction.
    for bad in [0x003u16, 0x004, 0x805, 0xFFF] {
        assert_eq!(execute_movec(0x4E7A, bad, &mut regs, &mut cache), ILLEGAL);
    }
}

#[test]
fn moves_uses_sfc_dfc_and_sign_extends_address_register_loads() {
    let mut regs = Registers::reset();
    regs.sfc = 2;
    regs.dfc = 5;
    let mut mem = [0x80u8; 4];
    let outcome = execute_moves(
        Size::Byte,
        AlternateMove {
            register: GeneralRegister {
                address: true,
                number: 1,
            },
            to_memory: false,
        },
        Effective::Memory(0),
        &mut regs,
        |a, write| {
            assert!(write.is_none(), "unexpected write");
            mem[a as usize]
        },
    )
    .unwrap();
    assert_eq!(outcome, SystemOutcome::Moves { function_code: 2 });
    assert_eq!(regs.a[1], 0xFFFF_FF80);

    regs.d[2] = 0x1234_5678;
    let outcome = execute_moves(
        Size::Word,
        AlternateMove {
            register: GeneralRegister {
                address: false,
                number: 2,
            },
            to_memory: true,
        },
        Effective::Memory(2),
        &mut regs,
        |a, write| {
            let value = write.expect("expected write");
            mem[a as usize] = value;
            0
        },
    )
    .unwrap();
    assert_eq!(outcome, SystemOutcome::Moves { function_code: 5 });
    assert_eq!(&mem[2..4], &[0x56, 0x78]);
}

#[test]
fn traps_bkpt_stop_reset_and_ccr_ops_work() {
    let mut regs = Registers::reset();
    regs.set_sr(0x0000);
    // User-mode CCR ops succeed.
    assert_eq!(
        execute_status_op(
            Mnemonic::OriToCcr,
            0x003C,
            Some(CCR_V | CCR_Z),
            Effective::Immediate(0),
            &mut regs
        )
        .unwrap()
        .0,
        SystemOutcome::Ok
    );
    assert_eq!(regs.sr, CCR_V | CCR_Z);
    assert_eq!(
        execute_status_op(
            Mnemonic::MoveFromCcr,
            0x42C0,
            None,
            Effective::DataRegister(0),
            &mut regs
        )
        .unwrap(),
        (SystemOutcome::Ok, Some(CCR_V | CCR_Z))
    );
    assert_eq!(
        execute_system_trap(Mnemonic::Trap, 0x4E4A, None, &mut regs).unwrap(),
        SystemOutcome::Exception {
            vector: Vector::trap(10),
            frame: Frame::Short,
        }
    );
    assert_eq!(
        execute_system_trap(Mnemonic::Trapv, 0x4E76, None, &mut regs).unwrap(),
        SystemOutcome::Exception {
            vector: Vector::TRAPCC,
            frame: Frame::InstructionAddress,
        }
    );
    assert_eq!(
        execute_system_trap(Mnemonic::Trapcc, 0x57FA, None, &mut regs).unwrap(), // EQ (Z=1)
        SystemOutcome::Exception {
            vector: Vector::TRAPCC,
            frame: Frame::InstructionAddress,
        }
    );
    assert_eq!(
        execute_system_trap(Mnemonic::Trapcc, 0x56FA, None, &mut regs).unwrap(), // NE (Z=0)
        SystemOutcome::Ok
    );
    assert_eq!(
        execute_system_trap(Mnemonic::Bkpt, 0x4848, None, &mut regs).unwrap(),
        ILLEGAL
    );

    regs.set_sr(SR_S);
    assert_eq!(
        execute_system_trap(Mnemonic::Stop, 0x4E72, Some(0x2700 | CCR_C), &mut regs).unwrap(),
        SystemOutcome::Stopped
    );
    assert!(regs.stopped);
    assert_eq!(regs.sr, 0x2700 | CCR_C);
    assert_eq!(
        execute_system_trap(Mnemonic::Reset, 0x4E70, None, &mut regs).unwrap(),
        SystemOutcome::ResetPulse
    );
}
