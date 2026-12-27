// SPDX-License-Identifier: MPL-2.0
//! Bus order, clock counts and addressing costs from TI tables 8–11.

use super::{Access, CODE, Control, Cycle, Interrupt, Rig, WORK, held, read, start, write};
use crate::{AGT, LGT, Registers, Width};

#[test]
fn reset_release_vector_frame_and_opcode_order() {
    let mut r = Rig::cold();
    r.program(0, &[0x3001, CODE + 1]);
    r.put(CODE, 0x1000);
    assert_eq!(r.interrupt(Interrupt::Reset), 21);
    assert_eq!(
        r.cpu.registers(),
        Registers {
            wp: 0x3000,
            pc: CODE,
            st: 0
        }
    );
    assert_eq!(r.cpu.prefetched(), Some(0x1000));
    r.trace(&[
        Cycle::Release,
        start(read(0, false)),
        start(read(1, false)),
        start(read(2, false)),
        start(read(3, false)),
        start(write(0x301a, 0)),
        start(write(0x301b, 0)),
        start(write(0x301c, 0)),
        start(write(0x301d, 0)),
        start(write(0x301e, 0)),
        start(write(0x301f, 0)),
        Cycle::Compute,
        Cycle::Compute,
        Cycle::Compute,
        Cycle::Compute,
        Cycle::Compute,
        Cycle::Compute,
        Cycle::Compute,
        Cycle::Compute,
        start(read(CODE, true)),
        start(read(CODE + 1, true)),
    ]);
}

#[test]
fn warm_reset_aborts_a_wait_and_preserves_old_context_and_ram() {
    let mut r = Rig::at(WORK, CODE, 0xffff, &[0x0202, 0x1234]);
    r.put(WORK + 0x10, 0x7654);
    r.program(0, &[WORK + 0x20, CODE + 0x40]);
    r.cpu.chip.flags = 0xffff;
    r.cpu.chip.mid = true;
    r.board.ready = false;
    assert_eq!(r.tick(), None);
    r.lines.control = Control::Reset;
    for _ in 0..4 {
        assert_eq!(r.tick(), None);
        assert_eq!(r.board.trace.last(), Some(&Cycle::Reset));
    }
    r.lines.control = Control::Hold;
    assert_eq!(r.tick(), None);
    assert_eq!(r.tick(), None);
    assert_eq!(r.board.trace.last(), Some(&Cycle::Hold));
    r.lines.control = Control::Run;
    r.board.ready = true;
    assert_eq!(r.interrupt(Interrupt::Reset), 17);
    assert_eq!(r.word(WORK + 0x10), 0x7654);
    assert_eq!((r.reg(13), r.reg(14), r.reg(15)), (WORK, CODE + 4, 0xffff));
    assert_eq!(r.cpu.registers().st, 0);
    assert_eq!(r.cpu.flags(), 0xffe0);
    assert!(!r.cpu.mid());
}

#[test]
fn add_placements_and_automatic_wait_per_external_byte() {
    for (wp, pc, without, with) in [
        (WORK, WORK + 0x40, 4, 4),
        (WORK, CODE, 5, 7),
        (0x3000, CODE, 8, 16),
    ] {
        for strap in [false, true] {
            let mut r = Rig::cold();
            r.board.strap = strap;
            r.program(0, &[wp, pc]);
            r.put(pc, 0xa081);
            r.put(wp + 2, 7);
            r.put(wp + 4, 35);
            r.interrupt(Interrupt::Reset);
            r.board.trace.clear();
            assert_eq!(r.instruction(0xa081), if strap { with } else { without });
            assert_eq!(r.reg(2), 42);
            assert_eq!(r.cpu.registers().st, LGT | AGT);
            if wp == 0x3000 && !strap {
                r.trace(&[
                    start(read(wp + 2, false)),
                    start(read(wp + 3, false)),
                    start(read(wp + 4, false)),
                    start(read(wp + 5, false)),
                    start(read(pc + 2, true)),
                    start(read(pc + 3, true)),
                    start(write(wp + 4, 0)),
                    start(write(wp + 5, 42)),
                ]);
            }
        }
    }
}

#[test]
fn table_eleven_move_modes_on_and_off_chip() {
    for (opcode, local, mixed, external, waited) in [
        (0xc081, 3, 4, 6, 12),
        (0xc481, 4, 5, 8, 16),
        (0xcc81, 6, 7, 11, 21),
        (0xc801, 4, 6, 8, 16),
        (0xc881, 6, 8, 11, 21),
        (0xc832, 7, 9, 13, 25),
        (0xc820, 5, 8, 10, 20),
    ] {
        for (wp, pc, wait, clocks) in [
            (WORK, WORK + 0x80, false, local),
            (WORK, CODE, false, mixed),
            (0x3000, CODE, false, external),
            (0x3000, CODE, true, waited),
        ] {
            let dest = wp + 0x60;
            let source = wp + 0x40;
            let offset = match opcode {
                0xc881 => 0x20,
                0xc820 => source,
                _ => dest,
            };
            let mut r = Rig::at(wp, pc, 0, &[opcode, offset, dest]);
            r.cpu.auto_wait = wait;
            r.set(1, 0x5467);
            r.set(2, source);
            r.put(source, 0x5467);
            assert_eq!(
                r.instruction(opcode),
                clocks,
                "opcode {opcode:04x} WP {wp:04x}"
            );
            let target = match opcode {
                0xc081 => wp + 4,
                0xc481 | 0xcc81 => source,
                _ => dest,
            };
            assert_eq!(r.word(target), 0x5467);
            if matches!(opcode, 0xcc81 | 0xc832) {
                assert_eq!(r.reg(2), source + 2);
            }
        }
    }
}

#[test]
fn odd_word_alignment_byte_lanes_index_wrap_and_pointer_alias() {
    let mut r = Rig::new(&[0xc0b1, 0xd0f1, 0xd131, 0xc162, 0xfffe, 0xc1b6]);
    r.set(1, 0x4301);
    r.set(2, 4);
    r.set(3, 0x00ee);
    r.set(4, 0x00ff);
    r.set(6, 0x4340);
    r.program(0x4300, &[0x0004, 0x55aa, 0x9922]);
    r.put(2, 0x7777);
    r.put(0x4340, 0x8888);
    r.instruction(0xc0b1);
    assert_eq!((r.reg(1), r.reg(2)), (0x4303, 4));
    r.instruction(0xd0f1);
    r.instruction(0xd131);
    assert_eq!((r.reg(1), r.reg(3), r.reg(4)), (0x4305, 0xaaee, 0x99ff));
    r.instruction(0xc162);
    assert_eq!(r.reg(5), 0x7777);
    r.instruction(0xc1b6);
    assert_eq!(r.reg(6), 0x8888);
}

#[test]
fn auto_increment_happens_before_resolving_destination() {
    let mut r = Rig::new(&[0xdc71]);
    r.set(1, 0x5001);
    r.program(0x5000, &[0x00af, 0x1234]);
    r.instruction(0xdc71);
    assert_eq!(r.reg(1), 0x5003);
    assert_eq!(r.word(0x5002), 0xaf34);
    assert_eq!(
        r.board
            .starts()
            .iter()
            .filter(|access| matches!(access, Access::Write { .. }))
            .count(),
        1
    );
}

#[test]
fn ram_seams_and_single_internal_cycle_with_ready_low() {
    let mut r = Rig::at(WORK, WORK + 0x40, 0, &[0xd091, 0xc0a0, 0xfffc]);
    for (address, internal) in [
        (0xefff, false),
        (0xf000, true),
        (0xf0fb, true),
        (0xf0fc, false),
        (0xfff9, false),
        (0xfffa, true),
        (0xfffb, true),
        (0xfffc, true),
        (0xffff, true),
    ] {
        assert_eq!(
            r.cpu.peek(address, Width::Byte).is_some(),
            internal,
            "{address:04x}"
        );
    }
    r.put(0xf0fa, 0x12ab);
    r.put(0xfffc, 0xcafe);
    r.put(0xfffe, 0xbabe);
    r.set(1, 0xf0fb);
    r.board.ready = false;
    assert_eq!(r.instruction(0xd091), 4);
    assert_eq!(r.reg(2), 0xab00);
    assert_eq!(r.instruction(0xc0a0), 4);
    assert_eq!(r.reg(2), 0xcafe);
    assert_eq!(r.cpu.peek(0xffff, Width::Byte), Some(0xbe));
    assert!(
        r.board
            .starts()
            .iter()
            .all(|a| matches!(a, Access::Internal { .. }))
    );
}

#[test]
fn dynamic_wait_and_hold_never_split_an_external_word() {
    let mut r = Rig::at(0x3000, CODE, 0, &[0xc081]);
    r.set(1, 0x1234);
    r.board.ready = false;
    assert_eq!(r.tick(), None);
    r.lines.control = Control::Hold;
    assert_eq!(r.tick(), None);
    r.board.ready = true;
    for _ in 0..3 {
        assert_eq!(r.tick(), None);
    }
    r.trace(&[
        start(read(0x3002, false)),
        held(read(0x3002, false)),
        held(read(0x3002, false)),
        start(read(0x3003, false)),
        Cycle::Hold,
    ]);
    r.lines.control = Control::Run;
    assert_eq!(r.instruction(0xc081), 4);
    assert_eq!(r.reg(2), 0x1234);
}

#[test]
fn both_unsigned_multiply_silicon_timings() {
    for (early, expected) in [(false, 28), (true, 29)] {
        let mut r = Rig::at(0x3000, CODE, 0, &[0x3881]);
        r.cpu.config.through_revision_b = early;
        r.set(1, 7);
        r.set(2, 13);
        assert_eq!(r.instruction(0x3881), expected);
        assert_eq!((r.reg(2), r.reg(3)), (0, 91));
    }
}

#[test]
fn stretched_write_has_one_effect_even_when_resumed_mid_strobe() {
    let mut r = Rig::at(WORK, WORK + 0x40, 0, &[0xc801, 0x5000]);
    r.set(1, 0x1234);
    r.board.ready = false;
    for _ in 0..4 {
        assert_eq!(r.tick(), None);
    }
    assert_eq!(r.word(0x5000), 0x1200);
    let mut resumed = r.clone();
    for rig in [&mut r, &mut resumed] {
        assert_eq!(rig.tick(), None);
        rig.board.ready = true;
        assert_eq!(rig.instruction(0xc801), 2);
        assert_eq!(rig.word(0x5000), 0x1234);
        assert_eq!(
            &rig.board.trace[3..],
            &[
                start(write(0x5000, 0x12)),
                held(write(0x5000, 0x12)),
                held(write(0x5000, 0x12)),
                start(write(0x5001, 0x34)),
            ]
        );
    }
    assert_eq!(r.cpu, resumed.cpu);
}
