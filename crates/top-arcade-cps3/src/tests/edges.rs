// SPDX-License-Identifier: MPL-2.0
//! The CPU edges that the board skips, against the loop that visits all.
use super::*;

const COUNTS: u32 = RAM + THROUGH + 0x700;
/// Enough for the program of `timer_contest` to end.
const CONTEST: u64 = 600_000;

/// Keep R1 and R2 of the interrupted code, count the entry, acknowledge.
pub(super) fn handler(
    p: &mut Program,
    vector: usize,
    base: usize,
    count: u32,
    ack: impl Fn(&mut Program),
) {
    p.vector(vector, u32::try_from(base).unwrap());
    p.pc = base;
    p.op(0x2f16); // MOV.L R1,@-R15
    p.op(0x2f26); // MOV.L R2,@-R15
    p.literal(1, COUNTS + count);
    p.op(0x6212); // MOV.L @R1,R2
    p.op(0x7201); // ADD #1,R2
    p.op(0x2122); // MOV.L R2,@R1
    ack(p);
    p.op(0x62f6); // MOV.L @R15+,R2
    p.op(0x61f6); // MOV.L @R15+,R1
    p.op(0x002b); // RTE
    p.op(9);
    p.flush();
}

/// A cached loop with a multiply, a TAS, a store and a walking load, then
/// one that never leaves the chip.
pub(super) fn work(p: &mut Program, rounds: u32) {
    p.literal(7, rounds);
    p.literal(8, RAM + 0x600);
    p.literal(9, RAM + 0x604);
    p.literal(10, RAM + 0x3000);
    p.flush();
    let start = p.pc;
    p.op(0x0567); // MUL.L R6,R5
    p.op(0x051a); // STS MACL,R5
    p.op(0x481b); // TAS.B @R8
    p.op(0x2952); // MOV.L R5,@R9
    p.op(0x66a2); // MOV.L @R10,R6
    p.op(0x7a14); // ADD #20,R10
    p.op(0x4710); // DT R7
    back(p, start);
    p.literal(7, rounds * 4);
    p.flush();
    let start = p.pc;
    p.op(0x7501); // ADD #1,R5
    p.op(0x4710); // DT R7
    back(p, start);
}

/// BF to the start of a loop.
fn back(p: &mut Program, start: usize) {
    let words = (p.pc + 4 - start) / 2;
    p.op(0x8b00 | u16::try_from(256 - words).unwrap());
}

/// Load channel 1. The program has to see the end flag before it clears it.
pub(super) fn channel(p: &mut Program, source: u32, target: u32, count: u32, control: u32) {
    p.read(0xffff_ff9c, 2, 0x724);
    for (register, value) in [
        (0x90, source),
        (0x94, target),
        (0x98, count),
        (0x9c, control),
    ] {
        p.long(0xffff_ff00 + register, value);
    }
}

/// Stop the DMAC at many points of its four-longword units, then let a
/// serial edge start it: the first frame has to end before the second byte
/// leaves the transmit register and the register asks for data.
fn stopped_and_serial_transfers(p: &mut Program) {
    channel(p, RAM, RAM + 0x5800, 64, 0x5e01);
    for n in 0..10 {
        p.long(0xffff_ffb0, 0);
        p.pause(n);
        p.long(0xffff_ffb0, 1);
    }
    work(p, 60);
    p.long(RAM + THROUGH + 0x740, 0x1357_9bdf);
    p.long(RAM + THROUGH + 0x6000, 0);
    p.byte(0xffff_fe00, 0x80); // synchronous, 128 clocks for each bit
    p.byte(0xffff_fe01, 7);
    p.byte(0xffff_fe02, 0x20);
    for data in [0x55, 0xaa] {
        p.byte(0xffff_fe03, data);
        p.read(0xffff_fe04, 0, 0x724);
        p.byte(0xffff_fe04, 0x7f);
    }
    p.byte(0xffff_fe72, 2);
    channel(p, RAM + 0x740, RAM + 0x6000, 1, 0x5801);
    p.read(RAM + THROUGH + 0x6000, 2, 0x728);
    work(p, 60);
    p.read(RAM + THROUGH + 0x6000, 2, 0x72c);
}

fn firmware() -> Board {
    let mut p = Program::new();
    handler(&mut p, 69, 0x2000, 0, |p| p.long(0x0511_0000, 0));
    handler(&mut p, 70, 0x2100, 4, |p| p.long(0x0510_0000, 0));
    handler(&mut p, 74, 0x2200, 8, |p| {
        p.read(0xffff_fe11, 0, 0x720);
        p.byte(0xffff_fe11, 1);
    });
    handler(&mut p, 75, 0x2300, 12, |p| p.long(0xffff_ff8c, 0));
    p.pc = 0x200;
    p.op(0xe000); // MOV #0,R0
    p.op(0x400e); // LDC R0,SR
    p.byte(0xffff_fe92, 0x11); // purge, then enable
    // Compare A every 1600 clocks clears the timer and interrupts.
    p.word(0xffff_fe66, 74);
    p.word(0xffff_fe60, 0x0500);
    p.byte(0xffff_fe14, 0);
    p.byte(0xffff_fe15, 199);
    p.byte(0xffff_fe11, 1);
    p.byte(0xffff_fe10, 9);
    work(&mut p, 60);
    // Cycle stealing with an interrupt, then a burst of whole lines.
    p.word(0xffff_fee2, 0x0600);
    p.long(0xffff_ffa0, 75);
    for (register, value) in [
        (0x80, RAM),
        (0x84, RAM + 0x4000),
        (0x88, 96),
        (0x8c, 0x5a05),
        (0x90, RAM),
        (0x94, RAM + 0x5000),
        (0x98, 64),
        (0x9c, 0x5e11),
        (0xb0, 1),
    ] {
        p.long(0xffff_ff00 + register, value);
    }
    work(&mut p, 60);
    stopped_and_serial_transfers(&mut p);
    // Both video engines against the same code.
    for (i, word) in [31, 32, 0x20_0000, 1 << 24].into_iter().enumerate() {
        p.long(TILE + 4 * u32::try_from(i).unwrap(), word);
    }
    p.long(PPU + 0xa0, 0x20_0000);
    p.word(PPU + 0xac, 200);
    p.word(PPU + 0x82, 9);
    p.word(PPU + 0x82, 8);
    p.word(PPU + 0x98, 64);
    p.word(PPU + 0xae, 2);
    work(&mut p, 60);
    // Erase a sector and let its deadline pass inside the loop.
    for (offset, byte) in [
        (0x555, 0xaa),
        (0x2aa, 0x55),
        (0x555, 0x80),
        (0x555, 0xaa),
        (0x2aa, 0x55),
        (0, 0x30),
    ] {
        p.byte(0x0600_0000 + 4 * offset, byte);
    }
    work(&mut p, 60);
    for _ in 0..3 {
        p.op(0x001b); // SLEEP until the timer
    }
    // Reset the chip through the watchdog and start again.
    p.word(0xffff_fe82, 0x5a5f);
    p.word(0xffff_fe80, 0x5a00);
    p.word(0xffff_fe80, 0xa578);
    work(&mut p, 2000);
    let mut chips = pair(&[1, 2, 3, 4]);
    chips.push(chip(1, 0));
    chips.last_mut().unwrap().bytes[..4].fill(0);
    p.board(chips)
}

#[test]
fn skipped_cpu_edges_would_not_change_the_board() {
    let mut m = synced(firmware());
    let mut slot = Slot::new(&m, m.sys.scalars());
    save(&mut m, &mut slot).unwrap();
    for (ticks, rest) in [
        (900_000, 900_000),
        (123_457, 20_000),
        (123_460, 20_003),
        (250_001, 9_999),
        (400_005, 7),
    ] {
        load(&mut m, &mut slot).unwrap();
        let mut expected = every_tick(&mut m.sys, ticks);
        m.sys.reset();
        expected.extend(every_tick(&mut m.sys, rest));
        let reference = digest(&m.sys);
        for balanced in [false, true] {
            load(&mut m, &mut slot).unwrap();
            m.sys.set_balanced(balanced);
            let mut events = trace(&mut m.sys, ticks);
            m.sys.reset();
            events.extend(trace(&mut m.sys, rest));
            m.sys.set_balanced(false);
            let differs = events.iter().zip(&expected).position(|(a, b)| a != b);
            assert_eq!(differs, None, "{ticks} ticks, balanced {balanced}");
            assert_eq!(
                events.len(),
                expected.len(),
                "{ticks} ticks, balanced {balanced}"
            );
            assert_eq!(
                digest(&m.sys),
                reference,
                "{ticks} ticks, balanced {balanced}"
            );
        }
    }
}

/// The comparison above says nothing about a path the firmware misses.
#[test]
fn the_firmware_reaches_every_client_of_the_bus() {
    let mut b = firmware();
    let mut done = [false; 3];
    let mut vectors = 0;
    let mut dmac = 0;
    b.advance(3_000_000, |_, e| match e {
        Event::DmaComplete(Transfer::List) => done[0] = true,
        Event::DmaComplete(Transfer::Palette) => done[1] = true,
        Event::DmaComplete(Transfer::Character) => done[2] = true,
        Event::Strobe {
            kind: CycleKind::Read,
            address: 0,
            ..
        } => vectors += 1,
        Event::Strobe { master: 1, .. } => dmac += 1,
        _ => (),
    });
    assert_eq!(done, [true; 3]);
    assert!(vectors > 1, "the watchdog restarts the program");
    assert!(dmac >= 320, "{dmac} DMAC strobes");
    assert_eq!(
        [0x728, 0x72c].map(|i| result(&b, i)),
        [0, 0x1357_9bdf],
        "the DMAC waits for the serial edge"
    );
    assert_eq!(b.flash.cells.get(0), Some(255));
    for (i, name) in ["engine", "blank", "timer", "DMAC"].iter().enumerate() {
        assert_ne!(result(&b, 0x700 + 4 * i), 0, "{name} interrupt");
    }
}

/// Write the count, or compare A, at 32 distances from a compare match that
/// clears the timer. Each result is the count soon after the write.
fn timer_contest() -> Board {
    let mut p = Program::new();
    for (register, value) in [(0x14, 0), (0x15, 31), (0x12, 0), (0x13, 0), (0x11, 1)] {
        p.byte(0xffff_fe00 + register, value);
    }
    let mut slot = 0;
    for (register, value) in [(0x13, 16), (0x15, 31)] {
        for count in 0..32 {
            p.byte(0xffff_fe12, 0);
            p.byte(0xffff_fe13, count);
            p.byte(0xffff_fe00 + register, value);
            p.read(0xffff_fe12, 0, 0x7f0);
            p.read(0xffff_fe13, 0, slot);
            slot += 4;
        }
    }
    p.long(RAM + THROUGH + 0x7f4, 1);
    p.board(vec![])
}

/// A match inside the write cycle clears the count and the write is lost,
/// or compare A is written and the match does not count (SH7604 §11.7). No
/// visit of the board can make that cycle shorter.
#[test]
fn a_timer_write_contends_for_its_whole_cycle_at_any_cut() {
    let mut m = synced(timer_contest());
    let mut slot = Slot::new(&m, m.sys.scalars());
    save(&mut m, &mut slot).unwrap();
    let events = trace(&mut m.sys, CONTEST);
    let reference = digest(&m.sys);
    assert_eq!(result(&m.sys, 0x7f4), 1, "the program ends");
    let counts = |from: usize| (from..from + 128).step_by(4);
    let written = counts(0).filter(|&i| result(&m.sys, i) >= 16).count();
    assert!((1..32).contains(&written), "{written} counts written");
    let missed = counts(128).filter(|&i| result(&m.sys, i) >= 32).count();
    assert!((1..32).contains(&missed), "{missed} matches missed");
    for step in [2 * CLOCK, 3 * CLOCK + 2, 10 * CLOCK] {
        load(&mut m, &mut slot).unwrap();
        let mut cut = Vec::new();
        for from in (0..CONTEST).step_by(usize::try_from(step).unwrap()) {
            m.sys
                .advance(step.min(CONTEST - from), |at, e| cut.push((at, e)));
        }
        assert!(cut == events, "events at cuts of {step} ticks");
        assert_eq!(digest(&m.sys), reference, "cuts of {step} ticks");
    }
    load(&mut m, &mut slot).unwrap();
    assert!(
        every_tick(&mut m.sys, CONTEST) == events,
        "events at every tick"
    );
    assert_eq!(digest(&m.sys), reference, "every tick");
}

/// A save inside a timer write keeps what the write contends with.
#[test]
fn a_state_saved_inside_a_timer_write_continues_the_same() {
    let mut m = synced(timer_contest());
    let mut slot = Slot::new(&m, m.sys.scalars());
    save(&mut m, &mut slot).unwrap();
    silent(&mut m.sys, CONTEST);
    let reference = digest(&m.sys);
    load(&mut m, &mut slot).unwrap();
    let mut saves = 0;
    let mut last = None;
    while m.sys.tick() < CONTEST {
        let left = CONTEST - m.sys.tick();
        silent(&mut m.sys, left.min(4 * CLOCK));
        let inside = m.sys.cpu().state().pending_transfers()[0]
            .filter(|p| {
                p.granted
                    && p.req.kind == CycleKind::IoWrite
                    && [0xffff_fe13, 0xffff_fe15].contains(&p.req.addr)
            })
            .map(|p| p.req.seq);
        if inside.is_some() && inside != last {
            m.set_cut(Time::arcade(m.sys.tick()));
            save(&mut m, &mut slot).unwrap();
            silent(&mut m.sys, 300 * CLOCK);
            load(&mut m, &mut slot).unwrap();
            saves += 1;
        }
        last = inside;
    }
    assert!(saves >= 96, "{saves} saves inside a write");
    assert_eq!(digest(&m.sys), reference);
}
