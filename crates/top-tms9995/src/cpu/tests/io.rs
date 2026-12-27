// SPDX-License-Identifier: MPL-2.0
//! Serial bit order, internal flags, timer and a complete interrupt program.

use super::{Access, CODE, Control, Cycle, Interrupt, Rig, WORK, held, start};
use crate::{AGT, Boundary, EQ, LGT, PARITY, Width};

fn cru(bit: u16, output: Option<bool>) -> Access {
    Access::Cru {
        bit,
        output,
        internal: false,
    }
}

#[test]
fn signed_displacement_wrap_single_bit_and_hold_during_ready_wait() {
    let mut r = Rig::new(&[0x1dff, 0x1fff, 0x1eff, 0x1fff]);
    r.set(12, 1);
    assert_eq!(r.tick(), None);
    assert_eq!(r.tick(), None);
    r.lines.control = Control::Hold;
    r.board.ready = false;
    assert_eq!(r.tick(), None);
    r.board.ready = true;
    assert_eq!(r.tick(), None);
    assert_eq!(r.tick(), None);
    let access = cru(0x7fff, Some(true));
    assert_eq!(
        &r.board.trace[1..],
        &[start(access), held(access), held(access), Cycle::Hold]
    );
    r.lines.control = Control::Run;
    r.instruction(0x1dff);
    assert!(r.board.bits[0x7fff]);
    r.instruction(0x1fff);
    assert_eq!(r.cpu.registers().st, EQ);
    r.instruction(0x1eff);
    r.instruction(0x1fff);
    assert!(!r.board.bits[0x7fff]);
    assert_eq!(r.cpu.registers().st, 0);
    assert_eq!(r.reg(12), 1);
}

#[test]
fn serial_fields_wrap_and_zero_fill_in_both_widths() {
    for (count, data, result, flags, store_clocks) in [
        (1, 0x8100, 0x01aa, LGT | AGT | PARITY, 20),
        (8, 0x9700, 0x97aa, LGT | PARITY, 27),
        (9, 0xfe55, 0x0055, LGT | AGT, 36),
        (16, 0xa581, 0xa581, LGT, 43),
    ] {
        let ldcr = 0x3001 | ((count & 15) << 6);
        let stcr = 0x3402 | ((count & 15) << 6);
        let mut r = Rig::at(WORK, WORK + 0x40, 0, &[ldcr, stcr]);
        r.set(12, 0xfffd);
        r.set(1, data);
        r.set(2, 0xaaaa);
        assert_eq!(r.instruction(ldcr), 9 + 2 * usize::from(count));
        if count == 1 {
            // LDCR flags describe the full source byte, not just bit zero.
            assert_eq!(r.cpu.registers().st, LGT);
        }
        let source = if count <= 8 { data >> 8 } else { data };
        let starts = r.board.starts();
        for n in 0..count {
            let bit = (0x7ffe + n) & 0x7fff;
            let value = source & (1 << n) != 0;
            assert_eq!(starts[2 + usize::from(n)], cru(bit, Some(value)));
            assert_eq!(r.board.bits[usize::from(bit)], value);
        }
        assert_eq!(r.instruction(stcr), store_clocks);
        assert_eq!(r.reg(2), result);
        assert_eq!(r.reg(12), 0xfffd);
        assert_eq!(r.cpu.registers().st, flags);
    }
}

#[test]
fn field_autoincrement_uses_byte_or_word_and_preserves_odd_lane_neighbor() {
    let mut r = Rig::new(&[0x3231, 0x3631, 0x3032, 0x3432]);
    r.set(1, 0x4000);
    r.set(2, 0x4010);
    r.put(0x4000, 0xa588);
    r.put(0x4010, 0x55aa);
    for op in [0x3231, 0x3631, 0x3032, 0x3432] {
        r.instruction(op);
    }
    assert_eq!(r.reg(1), 0x4002);
    assert_eq!(r.reg(2), 0x4014);
    assert_eq!(r.word(0x4000), 0xa5a5);
    assert_eq!(r.word(0x4012), 0x55aa);
}

#[test]
fn internal_flags_ignore_ready_and_cruin_and_pending_bits_ignore_writes() {
    let mut r = Rig::at(
        WORK,
        WORK + 0x40,
        0,
        &[0x1d05, 0x1f05, 0x1e02, 0x1d03, 0x1e05, 0x1f05],
    );
    r.set(12, 0x1ee0);
    r.board.ready = false;
    r.lines.int1 = true;
    r.instruction(0x1d05);
    r.lines.int1 = false;
    assert_eq!(r.cpu.flags(), 0x24);
    r.instruction(0x1f05);
    assert_eq!(r.cpu.registers().st, EQ);
    r.instruction(0x1e02);
    r.instruction(0x1d03);
    assert_eq!(r.cpu.flags(), 0x24);
    r.instruction(0x1e05);
    r.instruction(0x1f05);
    assert_eq!(r.cpu.registers().st, 0);
    assert_eq!(r.cpu.flags(), 4);
    assert!(!r.board.bits[0x0f75]);
}

#[test]
fn software_mid_flag_does_not_vector() {
    let mut r = Rig::new(&[0x1d00, 0x1f00, 0x1e00]);
    r.set(12, 0x1fda);
    r.instruction(0x1d00);
    assert!(r.cpu.mid());
    r.instruction(0x1f00);
    assert_eq!(r.cpu.registers().st, EQ);
    r.instruction(0x1e00);
    assert!(!r.cpu.mid());
}

#[test]
fn decrementer_byte_writes_duplicate_both_lanes_single_source_m7() {
    let mut r = Rig::new(&[0xd801, 0xfffa, 0xd802, 0xfffb, 0xc803, 0xfffa]);
    r.set(1, 0x5a00);
    r.set(2, 0xc300);
    r.set(3, 0x3456);
    r.instruction(0xd801);
    assert_eq!(r.word(0xfffa), 0x5a5a);
    r.instruction(0xd802);
    assert_eq!(r.word(0xfffa), 0xc3c3);
    r.instruction(0xc803);
    assert_eq!(r.cpu.peek(0xfffa, Width::Byte), Some(0x34));
    assert_eq!(r.cpu.peek(0xfffb, Width::Byte), Some(0x56));
}

#[test]
fn timer_runs_through_wait_reloads_at_zero_and_stops_on_zero_write() {
    let mut r = Rig::new(&[0xc081, 0x04e0, 0xfffa, 0x1000]);
    r.put(0xfffa, 2);
    r.cpu.chip.flags = 2;
    r.board.ready = false;
    for tick in 1..=8 {
        assert_eq!(r.tick(), None);
        assert_eq!(r.word(0xfffa), if (4..8).contains(&tick) { 1 } else { 2 });
        assert_eq!(r.cpu.flags() & 8 != 0, tick == 8);
    }
    r.board.ready = true;
    r.instruction(0xc081);
    r.instruction(0x04e0);
    assert_eq!(r.word(0xfffa), 0);
    r.lines.control = Control::Hold;
    for _ in 0..16 {
        assert_eq!(r.tick(), None);
    }
    assert_eq!(r.word(0xfffa), 0);
}

#[test]
fn event_counter_uses_falling_edges_and_excludes_int4() {
    let mut r = Rig::new(&[0x1d00, 0x1d01, 0x1000]);
    r.set(12, 0x1ee0);
    r.put(0xfffa, 2);
    r.instruction(0x1d00);
    r.instruction(0x1d01);
    r.lines.control = Control::Hold;
    r.lines.int4 = true;
    for _ in 0..12 {
        assert_eq!(r.tick(), None);
    }
    assert_eq!(r.word(0xfffa), 1);
    assert_eq!(r.cpu.flags(), 3);
    r.lines.int4 = false;
    assert_eq!(r.tick(), None);
    r.lines.int4 = true;
    assert_eq!(r.tick(), None);
    assert_eq!(r.word(0xfffa), 2);
    assert_eq!(r.cpu.flags(), 11);
}

fn timer_program() -> Rig {
    let mut r = Rig::cold();
    r.program(0, &[WORK, CODE]);
    r.program(12, &[WORK + 0x40, 0x0600]);
    r.program(0x0100, &[WORK + 0x20, 0x0400]);
    // Call a workspace that enables the timer and sleeps until the interrupt.
    r.program(CODE, &[0x0420, 0x0100, 0x0340]);
    r.program(
        0x0400,
        &[
            0x020c, 0x1ee0, 0x0202, 16, 0xc802, 0xfffa, 0x0300, 3, 0x1d01, 0x0340, 0x0380,
        ],
    );
    // Disable, loop a byte through the serial pins, return to the caller.
    r.program(
        0x0600,
        &[
            0x020c, 0x1ee0, 0x1e01, 0x020c, 0xfffc, 0x0203, 0x9600, 0x3203, 0x3604, 0x0380,
        ],
    );
    r
}

fn advance(r: &mut Rig) -> Option<Boundary> {
    r.board.ready = r.board.trace.len() % 5 != 2;
    r.tick()
}

#[test]
fn resume_at_every_clkout_of_timer_program_including_cru_and_ready() {
    let mut baseline = timer_program();
    let mut interrupts = 0;
    for _ in 0..600 {
        match advance(&mut baseline) {
            Some(Boundary::Interrupt(Interrupt::Decrementer)) => {
                interrupts += 1;
                assert_eq!(baseline.cpu.registers().st & 15, 2);
                assert_eq!(baseline.reg(14), 0x0414);
            }
            Some(Boundary::Instruction(0x0340)) if baseline.cpu.registers().wp == WORK => break,
            _ => {}
        }
    }
    assert_eq!(interrupts, 1);
    assert_eq!(baseline.cpu.registers().pc, CODE + 6);
    assert_eq!(baseline.word(WORK + 0x48), 0x9600);
    assert_eq!(baseline.cpu.flags(), 0);
    assert!(baseline.board.trace.contains(&Cycle::Idle));

    let mut stepped = timer_program();
    for cut in 0..baseline.board.trace.len() {
        let mut resumed = stepped.clone();
        for _ in cut..baseline.board.trace.len() {
            let _ = advance(&mut resumed);
        }
        resumed.trace(&baseline.board.trace);
        assert_eq!(resumed.cpu, baseline.cpu, "cut {cut}");
        assert!(resumed.board == baseline.board, "board at cut {cut}");
        let _ = advance(&mut stepped);
    }
    assert_eq!(stepped.cpu, baseline.cpu);
}
