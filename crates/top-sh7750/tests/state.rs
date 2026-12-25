// SPDX-License-Identifier: MPL-2.0
//! Register banks, reset values, exception entry and store queues.
use top_sh7750::exception::{self, Exception, Interrupt, Outcome, Vector};
use top_sh7750::peripherals::{self, StoreQueues, tmu};
use top_sh7750::regs::{RESET_PC, Registers, fpscr, sr};

const RESETS: [Exception; 5] = [
    Exception::PowerOnReset,
    Exception::ManualReset,
    Exception::HudiReset,
    Exception::InstructionTlbMultipleHit,
    Exception::DataTlbMultipleHit,
];

#[test]
fn reset_values() {
    let regs = Registers::power_on();
    assert_eq!(regs.pc, 0xA000_0000);
    assert_eq!(regs.sr, 0x7000_00F0);
    assert_eq!(regs.fpscr, 0x0004_0001);
    assert_eq!(regs.vbr, 0);
    assert_eq!(regs.imask(), 15);
    assert!(regs.privileged());
}

#[test]
fn status_register_bits_and_bank_rule() {
    let mut regs = Registers::power_on();
    regs.set_sr(0xFFFF_FFFF);
    assert_eq!(regs.sr, 0x7000_83F3);
    // Bank 1 is visible in privileged mode with RB set, and only then.
    assert!(Registers::bank1_visible(sr::MD | sr::RB));
    assert!(!Registers::bank1_visible(sr::RB));
    assert!(!Registers::bank1_visible(sr::MD));

    regs.r[0] = 1;
    regs.r[8] = 8;
    regs.r_bank[0] = 2;
    regs.set_sr(sr::RB); // User mode: bank 0.
    assert_eq!((regs.r[0], regs.r_bank[0], regs.r[8]), (2, 1, 8));
    regs.set_sr(sr::MD); // Still bank 0.
    assert_eq!((regs.r[0], regs.r_bank[0]), (2, 1));
}

#[test]
fn fpu_banks_and_pairs() {
    let mut regs = Registers::power_on();
    regs.set_dr(1, 1.0_f64.to_bits());
    // The high word of a double is in the even register.
    assert_eq!((regs.fr[2], regs.fr[3]), (0x3FF0_0000, 0));
    regs.set_fpscr(regs.fpscr | fpscr::FR);
    assert_eq!(regs.dr(1), 0);
    assert_eq!(regs.xd(1), 1.0_f64.to_bits());
    // A write that keeps FR does not swap, and unused bits read zero.
    regs.set_fpscr(0xFFFF_FFFF);
    assert_eq!(regs.fpscr, 0x003F_FFFF);
    assert_eq!(regs.xd(1), 1.0_f64.to_bits());
}

#[test]
fn general_exception_entry_and_return() {
    let mut regs = Registers::power_on();
    regs.set_sr(sr::T);
    regs.vbr = 0x8C00_0000;
    regs.r[0] = 5;
    regs.r[15] = 0x8D00_0000;
    let outcome = exception::enter(&mut regs, Exception::IllegalInstruction, 0x100, None);
    assert_eq!(outcome, Outcome::Entered { code: 0x180 });
    assert_eq!(regs.pc, 0x8C00_0100);
    assert_eq!((regs.spc, regs.ssr, regs.sgr), (0x100, sr::T, 0x8D00_0000));
    assert_eq!(regs.sr, sr::MD | sr::RB | sr::BL | sr::T);
    assert_eq!(regs.r_bank[0], 5);
    assert_eq!(exception::rte(&mut regs), 0x100);
    assert_eq!((regs.sr, regs.r[0]), (sr::T, 5));
}

#[test]
fn saved_program_counter_in_a_delay_slot() {
    let start = |exception| {
        let mut regs = Registers::power_on();
        regs.set_sr(sr::MD);
        exception::enter(&mut regs, exception, 0x102, Some(0x100));
        regs.spc
    };
    // Re-execution type: the branch runs again. Completion type: it does not.
    assert_eq!(start(Exception::DataTlbMissRead), 0x100);
    assert_eq!(start(Exception::SlotIllegalInstruction), 0x100);
    assert_eq!(start(Exception::UserBreakAfter), 0x102);
}

#[test]
fn vectors_and_resets() {
    let vbr = 0x8C00_0000;
    for (exception, target) in [
        (Exception::InstructionTlbMiss, 0x8C00_0400),
        (Exception::DataTlbMissWrite, 0x8C00_0400),
        (Exception::DataTlbProtectionRead, 0x8C00_0100),
        (Exception::Trapa, 0x8C00_0100),
        (Exception::FpuException, 0x8C00_0100),
    ] {
        assert_eq!(exception.vector().address(vbr), target, "{exception:?}");
        assert!(!exception.is_reset());
    }
    assert_eq!(Vector::Interrupt.address(vbr), 0x8C00_0600);
    for exception in RESETS {
        let mut regs = Registers::power_on();
        regs.set_sr(sr::BL); // A reset is accepted with BL set too.
        regs.vbr = vbr;
        regs.spc = 0x44;
        let code = exception.code();
        assert_eq!(
            exception::enter(&mut regs, exception, 0x100, None),
            Outcome::Entered { code }
        );
        assert_eq!((regs.pc, regs.vbr, regs.sr), (RESET_PC, 0, sr::RESET));
        assert_eq!(regs.spc, 0x44);
    }
}

#[test]
fn blocked_exception_changes_nothing() {
    let mut regs = Registers::power_on();
    let before = regs;
    let outcome = exception::enter(&mut regs, Exception::Trapa, 0x100, None);
    assert_eq!(outcome, Outcome::BlockedReset { code: 0x160 });
    assert_eq!(regs, before);
    let outcome = exception::enter_interrupt(&mut regs, Interrupt::Nmi.code(), 0x100);
    assert_eq!(outcome, Outcome::BlockedReset { code: 0x1C0 });
    assert_eq!(regs, before);
}

#[test]
fn interrupt_levels() {
    // The encoded pins count down: 0 is level 15, 14 is level 1.
    assert_eq!(exception::irl_code(0), Some(0x200));
    assert_eq!(exception::irl_code(14), Some(0x3C0));
    assert_eq!(exception::irl_code(15), None);
    assert_eq!((exception::irl_level(0), exception::irl_level(15)), (15, 0));

    let mask = |level: u32| level << sr::IMASK_SHIFT;
    assert!(exception::accepts(mask(5), 6));
    assert!(!exception::accepts(mask(6), 6));
    assert!(!exception::accepts(sr::BL, 15));

    let mut regs = Registers::power_on();
    regs.set_sr(sr::MD | mask(3));
    regs.vbr = 0x8C00_0000;
    exception::enter_interrupt(&mut regs, 0x320, 0x200);
    assert_eq!((regs.pc, regs.spc, regs.imask()), (0x8C00_0600, 0x200, 3));
}

#[test]
fn priorities_follow_the_documented_order() {
    let order = [
        Exception::PowerOnReset,
        Exception::ManualReset,
        Exception::InstructionTlbMultipleHit,
        Exception::DataTlbMultipleHit,
        Exception::UserBreakBefore,
        Exception::InstructionAddressError,
        Exception::InstructionTlbMiss,
        Exception::InstructionTlbProtection,
        Exception::IllegalInstruction,
        Exception::DataAddressErrorRead,
        Exception::DataTlbMissRead,
        Exception::DataTlbProtectionRead,
        Exception::FpuException,
        Exception::InitialPageWrite,
        Exception::UserBreakAfter,
    ];
    assert!(order.is_sorted_by_key(|exception| exception.priority()));
    assert_eq!(exception::tra(0xFF), 0x3FC);
}

#[test]
fn store_queue_addressing() {
    assert!(peripherals::is_store_queue(0xE000_0000));
    assert!(peripherals::is_store_queue(0xE3FF_FFFF));
    assert!(!peripherals::is_store_queue(0xE400_0000));
    let mut queues = StoreQueues::new();
    queues.write(0xE000_0004, 1);
    queues.write(0xE000_003C, 2);
    assert_eq!((queues.sq[0][1], queues.sq[1][7]), (1, 2));
    // QACR holds address bits 28:26 in its bits 4:2: 0x10 selects area 4.
    assert_eq!(
        peripherals::store_queue_target(0xE200_0024, 0x10),
        0x1200_0020
    );
    assert_eq!(tmu::prescaler(0), Some(4));
    assert_eq!(tmu::prescaler(4), Some(1024));
    assert_eq!(tmu::prescaler(7), None);
}
