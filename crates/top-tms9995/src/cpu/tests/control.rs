// SPDX-License-Identifier: MPL-2.0
//! Instruction formats, context switches and interrupt priority.

use super::{Access, CODE, Cycle, Interrupt, Rig, WORK, read, write};
use crate::{AGT, CARRY, EQ, LGT, OV, OV_ENABLE, Op, PARITY, Registers, X, decode};

#[test]
fn entire_opcode_space_matches_mid_list_on_ti_page_47() {
    for word in 0..=u16::MAX {
        let mid = matches!(word,
            0x0000..=0x007f | 0x00a0..=0x017f | 0x0210..=0x021f | 0x0230..=0x023f
            | 0x0250..=0x025f | 0x0270..=0x027f | 0x0290..=0x029f | 0x02b0..=0x02bf
            | 0x02d0..=0x02df | 0x02e1..=0x02ff | 0x0301..=0x033f | 0x0341..=0x035f
            | 0x0361..=0x037f | 0x0381..=0x039f | 0x03a1..=0x03bf | 0x03c1..=0x03df
            | 0x03e1..=0x03ff | 0x0780..=0x07ff | 0x0c00..=0x0fff);
        assert_eq!(decode(word) == Op::Mid, mid, "{word:04x}");
    }
}

#[test]
fn jump_conditions_include_unsigned_jle_and_signed_jlt() {
    for (opcode, take, fall) in [
        (0x1101, LGT, AGT),
        (0x1201, AGT, LGT),
        (0x1301, EQ, 0),
        (0x1401, EQ, AGT),
        (0x1501, AGT, LGT),
        (0x1601, 0, EQ),
        (0x1701, 0, CARRY),
        (0x1801, CARRY, 0),
        (0x1901, 0, OV),
        (0x1a01, 0, EQ),
        (0x1b01, LGT, LGT | EQ),
        (0x1c01, PARITY, 0),
    ] {
        for (st, pc) in [(take, CODE + 4), (fall, CODE + 2)] {
            let mut r = Rig::at(WORK, CODE, st, &[opcode, 0x0581, 0x0582]);
            assert_eq!(r.instruction(opcode), 4);
            assert_eq!(r.cpu.registers().pc, pc, "{opcode:04x}");
            assert_eq!(r.cpu.registers().st, st);
            assert_eq!(r.cpu.prefetched(), Some(r.word(pc)));
        }
    }
    let mut r = Rig::at(WORK, 0, 0, &[0x10fe]);
    r.put(0xfffe, 0x1000);
    r.instruction(0x10fe);
    assert_eq!(r.cpu.registers().pc, 0xfffe);
    assert_eq!(r.cpu.prefetched(), Some(0x1000));
}

#[test]
fn overwriting_the_next_word_preserves_the_acquired_instruction() {
    let mut r = Rig::new(&[0xc801, CODE + 4, 0x0582]);
    r.set(1, 0x04c2);
    r.instruction(0xc801);
    assert_eq!(r.word(CODE + 4), 0x04c2);
    assert_eq!(r.cpu.prefetched(), Some(0x0582));
    assert!(r.board.starts().ends_with(&[
        read(CODE + 4, true),
        read(CODE + 5, true),
        write(CODE + 4, 4),
        write(CODE + 5, 0xc2),
    ]));
    r.instruction(0x0582);
    assert_eq!(r.reg(2), 1);
}

#[test]
fn branch_link_and_execute_use_effective_address_and_callers_extensions() {
    let mut r = Rig::new(&[0x06a0, 0x0501, 0x04a0, 0x0600, 0xabcd]);
    r.put(0x0500, 0x045b);
    r.put(0x0600, 0x0491);
    r.put(0x0602, 0x0202);
    r.set(1, 0x0602);
    r.instruction(0x06a0);
    assert_eq!(r.reg(11), CODE + 4);
    assert_eq!(r.cpu.registers().pc, 0x0500);
    r.instruction(0x045b);
    assert_eq!(r.cpu.registers().pc, CODE + 4);
    r.instruction(0x04a0);
    assert_eq!(r.reg(2), 0xabcd);
    assert_eq!(r.cpu.registers().pc, CODE + 10);
    for address in 0x0600..=0x0603 {
        assert!(r.board.starts().contains(&read(address, false)));
        assert!(!r.board.starts().contains(&read(address, true)));
    }
}

#[test]
fn internal_register_loads_and_stores_use_the_current_workspace() {
    let mut r = Rig::new(&[
        0x0081,
        0x02c2,
        0x02a3,
        0x0094,
        0x0300,
        0xffff,
        0x02e0,
        WORK + 1,
    ]);
    r.set(1, 0xa5a0);
    r.set(4, 0x3101);
    for word in [0x0081, 0x02c2, 0x02a3] {
        r.instruction(word);
    }
    assert_eq!((r.reg(2), r.reg(3)), (0xa5a0, WORK));
    r.instruction(0x0094);
    assert_eq!(r.cpu.registers().wp, 0x3100);
    r.instruction(0x0300);
    assert_eq!(r.cpu.registers().st, 0xa5af);
    r.instruction(0x02e0);
    assert_eq!(r.cpu.registers().wp, WORK);
    assert_eq!(r.reg(3), WORK);
}

#[test]
fn nested_blwp_xop_and_two_returns_preserve_distinct_frames() {
    let st = 0xedff;
    let mut r = Rig::at(WORK, CODE, st, &[0x0420, 0x0100]);
    r.program(0x0100, &[0x3000, 0x0400]);
    r.program(0x0400, &[0x2ce0, 0x7101, 0x0380]);
    r.program(0x004c, &[WORK + 0x20, 0x0800]);
    r.put(0x0800, 0x0380);
    r.instruction(0x0420);
    assert_eq!((r.reg(13), r.reg(14), r.reg(15)), (WORK, CODE + 4, st));
    r.instruction(0x2ce0);
    assert_eq!(r.reg(11), 0x7101);
    assert_eq!((r.reg(13), r.reg(14), r.reg(15)), (0x3000, 0x0404, st));
    assert_eq!(r.cpu.registers().st, (st & 0xfe0f) | X);
    r.instruction(0x0380);
    assert_eq!(
        r.cpu.registers(),
        Registers {
            wp: 0x3000,
            pc: 0x0404,
            st
        }
    );
    r.instruction(0x0380);
    assert_eq!(
        r.cpu.registers(),
        Registers {
            wp: WORK,
            pc: CODE + 4,
            st
        }
    );
}

#[test]
fn mid_wins_then_nmi_enters_before_the_macro_handler_and_rearms_on_release() {
    let mut r = Rig::at(WORK, CODE, 0x81ff, &[0x0320]);
    r.program(8, &[WORK + 0x20, 0x0500]);
    r.program(0xfffc, &[WORK + 0x40, 0x0600]);
    r.program(0x0600, &[0x1000, 0x1000, 0x1000]);
    r.lines.int1 = true;
    r.lines.nmi = true;
    assert_eq!(r.interrupt(Interrupt::Mid), 17);
    assert!(r.cpu.mid());
    assert_eq!((r.reg(13), r.reg(14), r.reg(15)), (WORK, CODE + 2, 0x81ff));
    assert_eq!(r.cpu.registers().st, LGT | 1);
    assert_eq!(r.interrupt(Interrupt::Nmi), 15);
    assert_eq!(
        (r.reg(13), r.reg(14), r.reg(15)),
        (WORK + 0x20, 0x0500, LGT | 1)
    );
    assert_eq!(r.cpu.registers().st, LGT);
    r.instruction(0x1000);
    r.lines.nmi = false;
    r.instruction(0x1000);
    r.lines.nmi = true;
    r.instruction(0x1000);
    r.interrupt(Interrupt::Nmi);
}

#[test]
fn releasing_a_serviced_nmi_during_mid_requires_a_fresh_assertion() {
    for reassert in [false, true] {
        let mut r = Rig::new(&[0x1000, 0x0320]);
        r.program(0xfffc, &[WORK + 0x40, 0x0600]);
        r.put(0x0600, 0x0380);
        r.program(8, &[WORK + 0x20, 0x0500]);
        r.put(0x0500, 0x0581);

        r.lines.nmi = true;
        r.instruction(0x1000);
        r.interrupt(Interrupt::Nmi);
        r.instruction(0x0380);
        assert_eq!(r.cpu.registers().pc, CODE + 2);

        // Keep the original assertion through the first MID clock.
        assert_eq!(r.tick(), None);
        r.lines.nmi = false;
        assert_eq!(r.tick(), None);
        r.lines.nmi = reassert;
        assert_eq!(r.tick(), None);
        r.lines.nmi = false;
        r.interrupt(Interrupt::Mid);
        if reassert {
            r.interrupt(Interrupt::Nmi);
            assert_eq!(r.reg(14), 0x0500);
        } else {
            r.instruction(0x0581);
            assert_eq!(r.reg(1), 1);
        }
    }
}

#[test]
fn masked_pulses_survive_until_limi_and_each_service_clears_one_latch() {
    let mut r = Rig::new(&[0x1000, 0x0300, 4, 0x1000]);
    r.program(4, &[WORK + 0x20, 0x0500]);
    r.program(16, &[WORK + 0x40, 0x0600]);
    r.put(0x0500, 0x0380);
    r.put(0x0600, 0x0380);
    r.lines.int1 = true;
    r.lines.int4 = true;
    assert_eq!(r.tick(), None);
    r.lines.int1 = false;
    r.lines.int4 = false;
    r.instruction(0x1000);
    assert_eq!(r.cpu.flags(), 0x14);
    r.instruction(0x0300);
    r.interrupt(Interrupt::Int1);
    assert_eq!(r.cpu.flags(), 0x10);
    assert_eq!(r.cpu.registers().st, 0);
    r.instruction(0x0380);
    assert_eq!(r.cpu.registers().st, 4);
    r.interrupt(Interrupt::Int4);
    assert_eq!(r.cpu.flags(), 0);
    assert_eq!(r.cpu.registers().st, 3);
    r.instruction(0x0380);
    assert_eq!(
        r.cpu.registers(),
        Registers {
            wp: WORK,
            pc: CODE + 6,
            st: 4
        }
    );
}

#[test]
fn maskable_interrupt_waits_for_first_handler_instruction() {
    for (word, vector) in [(0x0420, 0x0100), (0x2c20, 0x0040)] {
        let mut r = Rig::at(WORK, CODE, 4, &[word, 0x0100]);
        r.program(vector, &[WORK + 0x20, 0x0600]);
        r.put(0x0600, 0x0581);
        r.program(4, &[WORK + 0x40, 0x0800]);
        r.lines.int1 = true;
        r.instruction(word);
        r.lines.int1 = false;
        r.instruction(0x0581);
        assert_eq!(r.reg(1), 1);
        r.interrupt(Interrupt::Int1);
        assert_eq!(r.reg(14), 0x0602);
    }
}

#[test]
fn overflow_erratum_and_optional_level_two_share_vector_but_not_mid_flag() {
    for enabled in [false, true] {
        let mut r = Rig::at(WORK, CODE, OV_ENABLE | 2, &[0x0581, 0x1000]);
        r.cpu.config.overflow_interrupt = enabled;
        r.set(1, 0x7fff);
        r.program(8, &[WORK + 0x20, 0x0700]);
        r.instruction(0x0581);
        assert_eq!(r.cpu.registers().st, LGT | OV | OV_ENABLE | 2);
        if enabled {
            r.interrupt(Interrupt::Overflow);
            assert_eq!(r.cpu.registers().st, LGT | OV | 1);
            assert_eq!(r.reg(15), LGT | OV | OV_ENABLE | 2);
            assert!(!r.cpu.mid());
        } else {
            r.instruction(0x1000);
        }
    }
}

#[test]
fn external_control_strobes_wait_once_and_idle_wakes_only_for_eligible_request() {
    use crate::External;
    let mut r = Rig::at(
        WORK,
        WORK + 0x40,
        EQ | 4,
        &[0x0360, 0x03a0, 0x03c0, 0x03e0, 0x0340],
    );
    r.program(0xfffc, &[WORK + 0x20, 0x0800]);
    for (op, code) in [
        (0x0360, External::Rset),
        (0x03a0, External::Ckon),
        (0x03c0, External::Ckof),
        (0x03e0, External::Lrex),
        (0x0340, External::Idle),
    ] {
        r.board.trace.clear();
        r.board.ready = false;
        assert_eq!(r.tick(), None);
        assert_eq!(r.tick(), None);
        r.board.ready = true;
        assert_eq!(r.instruction(op), 6);
        assert_eq!(r.board.starts()[0], Access::External(code));
        assert_eq!(r.board.starts().len(), 2);
        assert_eq!(r.cpu.registers().st, EQ);
    }
    r.lines.int1 = true;
    assert_eq!(r.tick(), None);
    assert_eq!(r.board.trace.last(), Some(&Cycle::Idle));
    r.lines.nmi = true;
    r.interrupt(Interrupt::Nmi);
    assert_eq!(r.reg(14), WORK + 0x4a);
}

#[test]
fn competing_latches_choose_the_highest_eligible_source_and_clear_only_it() {
    // All four maskable sources are pending. Remove each higher-priority
    // request in turn, retaining all unrelated latches across the vector.
    for (nmi, flags, overflow, selected, left, mask) in [
        (true, 0x1c, true, Interrupt::Nmi, 0x1c, 0),
        (false, 0x1c, true, Interrupt::Int1, 0x18, 0),
        (false, 0x18, true, Interrupt::Overflow, 0x18, 1),
        (false, 0x18, false, Interrupt::Decrementer, 0x10, 2),
        (false, 0x10, false, Interrupt::Int4, 0, 3),
    ] {
        let mut r = Rig::at(WORK, CODE, OV | OV_ENABLE | 4, &[0x1000]);
        for vector in [4, 8, 12, 16, 0xfffc] {
            r.program(vector, &[WORK + 0x20, 0x0800]);
        }
        r.cpu.config.overflow_interrupt = overflow;
        r.cpu.chip.flags = flags;
        r.lines.nmi = nmi;
        r.instruction(0x1000);
        r.lines.nmi = false;
        r.interrupt(selected);
        assert_eq!(r.cpu.flags(), left);
        assert_eq!(r.cpu.registers().st, OV | mask);
        assert_eq!(r.reg(15), OV | OV_ENABLE | 4);
    }
}

#[test]
fn interrupt_entry_guarantees_one_instruction_even_with_a_higher_level_pending() {
    let mut r = Rig::at(WORK, CODE, 4, &[0x1000]);
    r.program(16, &[WORK + 0x20, 0x0400]);
    r.program(4, &[WORK + 0x40, 0x0600]);
    r.put(0x0400, 0x0583);
    r.lines.int4 = true;
    r.instruction(0x1000);
    r.lines.int4 = false;
    r.lines.int1 = true;
    r.interrupt(Interrupt::Int4);
    r.lines.int1 = false;
    r.instruction(0x0583);
    assert_eq!(r.reg(3), 1);
    r.interrupt(Interrupt::Int1);
    assert_eq!(r.reg(14), 0x0402);
}
