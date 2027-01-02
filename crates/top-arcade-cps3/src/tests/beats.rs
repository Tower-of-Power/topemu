// SPDX-License-Identifier: MPL-2.0
//! Beats of the video engine in a CPU run, against the loop that visits each.
use super::{
    edges::{channel, handler, work},
    *,
};

/// Waits, idle clocks and a narrow boot ROM.
const SLOW: Timing = Timing {
    ports: [
        Port {
            width: 2,
            waits: [0, 1, 2, 3],
            idle: [0, 1, 2, 4],
            undriven: [255; 4],
        },
        Port {
            width: 4,
            waits: [0, 1, 2, 3],
            idle: [0, 1, 2, 4],
            undriven: [255; 4],
        },
        TIMING.ports[2],
        TIMING.ports[3],
    ],
    dma_cycles: 3,
    ..TIMING
};
/// Enough for several rounds of the program in the visible lines.
const SPAN: u64 = 420_000;

/// Commands in tile RAM, from an offset in the first page.
fn list(p: &mut Program, offset: u32, commands: &[[u32; 3]]) {
    for (i, word) in (0..).zip(commands.as_flattened()) {
        p.long(TILE + offset + 4 * i, *word);
    }
}

fn start_list(p: &mut Program, offset: u32) {
    p.word(PPU + 0x96, u16::try_from(offset / 4).unwrap());
    p.word(PPU + 0x98, 64);
}

/// Colours from entry 0 on, which is the background of the picture.
fn palette(p: &mut Program, source: u32, count: u16) {
    p.long(PPU + 0xa0, source);
    p.long(PPU + 0xa4, 0);
    p.word(PPU + 0xac, count);
    p.word(PPU + 0xae, 2);
}

/// Both engines against cached and uncached code, TAS, sleep, the DMAC and
/// the timer. One list stops at an unknown mode, and one writes its own end.
fn firmware(cached: bool, timing: Timing) -> Board {
    let mut p = Program::new();
    handler(&mut p, 69, 0x2000, 0, |p| p.long(0x0511_0000, 0));
    handler(&mut p, 70, 0x2100, 4, |p| p.long(0x0510_0000, 0));
    handler(&mut p, 74, 0x2200, 8, |p| {
        p.read(0xffff_fe11, 0, 0x720);
        p.byte(0xffff_fe11, 1);
    });
    p.pc = 0x200;
    p.op(0xe000); // MOV #0,R0
    p.op(0x400e); // LDC R0,SR
    if cached {
        p.byte(0xffff_fe92, 0x11); // purge, then enable
    }
    // Compare A every 1600 clocks ends each sleep.
    p.word(0xffff_fe66, 74);
    p.word(0xffff_fe60, 0x0500);
    p.byte(0xffff_fe14, 0);
    p.byte(0xffff_fe15, 199);
    p.byte(0xffff_fe11, 1);
    p.byte(0xffff_fe10, 9);
    p.long(0xffff_ffb0, 1);
    let mut commands = vec![
        [4 << 21, 0, 0x20_0000],
        [(2 << 21) | 3, 32, 0x20_0002],
        [(3 << 21) | 1, 64, 0x20_0104],
    ];
    commands.extend((0..12).map(|n| [n % 3, 32 + 4 * n, 0x20_0008 + n]));
    commands.push([1 << 24, 0, 0]);
    list(&mut p, 0x2000, &commands);
    list(
        &mut p,
        0x2800,
        &[[0, 0x400, 0x20_0000], [7 << 21, 32, 0x20_0000]],
    );
    list(
        &mut p,
        0x3000,
        &[[0, 0x603, 0x20_0400], [0, 0x800, 0x20_0000]],
    );
    p.flush();
    let start = p.pc;
    palette(&mut p, 0x20_0000, 300);
    start_list(&mut p, 0x2000);
    work(&mut p, 12);
    p.read(TILE + 256, 2, 0x730);
    p.op(0x001b); // SLEEP
    palette(&mut p, 0x20_0100, 97);
    start_list(&mut p, 0x2800);
    channel(&mut p, RAM, RAM + 0x5800, 16, 0x5e01);
    work(&mut p, 6);
    // The first command turns this one into the end of the list.
    list(&mut p, 0x3018, &[[63, 0x900, 0x20_0000], [1 << 24, 0, 0]]);
    start_list(&mut p, 0x3000);
    work(&mut p, 6);
    palette(&mut p, 0x20_0200, 41);
    p.flush();
    let words = (p.pc + 4 - start) / 2;
    p.op(0xa000 | u16::try_from(4096 - words).unwrap()); // BRA to the start
    p.op(9);
    let mut bytes: Vec<u8> = (0..0x1000_u32)
        .map(|i| i.wrapping_mul(0x9e37_79b1).to_be_bytes()[0])
        .collect();
    bytes[0x800..0x808].copy_from_slice(&[1, 0, 0, 0, 0, 0, 0, 0]);
    Board::new(p.finish(), pair(&bytes), Some(test_cart()), timing, true).unwrap()
}

fn boards() -> impl Iterator<Item = Board> {
    [(false, TIMING), (true, TIMING), (true, SLOW)]
        .into_iter()
        .map(|(cached, timing)| firmware(cached, timing))
}

#[test]
fn beats_in_a_run_leave_the_same_events_picture_and_state() {
    for (n, board) in boards().enumerate() {
        let mut m = synced(board);
        let mut slot = Slot::new(&m, m.sys.scalars());
        save(&mut m, &mut slot).unwrap();
        let expected = every_tick(&mut m.sys, SPAN);
        let reference = digest(&m.sys);
        let count = |event: Event| expected.iter().filter(|(_, e)| *e == event).count();
        assert!(
            count(Event::DmaComplete(Transfer::Palette)) > 2,
            "board {n}"
        );
        assert!(
            count(Event::UnsupportedCharacterCommand(7)) > 0,
            "board {n}"
        );
        assert!(
            count(Event::DmaComplete(Transfer::Character)) > 2,
            "board {n}"
        );
        assert!(count(Event::Irq(10)) > 2, "board {n}");
        for balanced in [false, true] {
            load(&mut m, &mut slot).unwrap();
            m.sys.set_balanced(balanced);
            let events = trace(&mut m.sys, SPAN);
            m.sys.set_balanced(false);
            let differs = events.iter().zip(&expected).position(|(a, b)| a != b);
            assert_eq!(differs, None, "board {n}, balanced {balanced}");
            assert_eq!(events.len(), expected.len());
            assert_eq!(digest(&m.sys), reference, "board {n}, balanced {balanced}");
        }
    }
}

/// Cuts at uneven distances, with a save and a load at each that finds a
/// beat half done.
#[test]
fn a_state_saved_inside_a_beat_continues_the_same() {
    for board in boards() {
        let mut m = synced(board);
        let mut slot = Slot::new(&m, m.sys.scalars());
        save(&mut m, &mut slot).unwrap();
        silent(&mut m.sys, SPAN);
        let reference = digest(&m.sys);
        load(&mut m, &mut slot).unwrap();
        let mut saves = 0;
        while m.sys.tick() < SPAN {
            let rest = SPAN - m.sys.tick();
            silent(&mut m.sys, rest.min(997));
            if m.sys.video.regs.occupied() {
                m.set_cut(Time::arcade(m.sys.tick()));
                save(&mut m, &mut slot).unwrap();
                silent(&mut m.sys, 2000);
                load(&mut m, &mut slot).unwrap();
                saves += 1;
            }
        }
        assert!(saves > 20, "{saves} saves inside a beat");
        assert_eq!(digest(&m.sys), reference);
    }
}

/// The reset finds an access of the CPU that waits for the open beat.
#[test]
fn a_reset_with_a_beat_open_gives_the_port_back_at_the_same_edge() {
    for board in boards() {
        let mut m = synced(board);
        silent(&mut m.sys, 200_000);
        let waits = |b: &Board| {
            b.video.regs.occupied()
                && b.cpu().state().pending_transfers()[0].is_some_and(|p| !p.granted)
        };
        let found = (0..20_000).any(|_| {
            silent(&mut m.sys, CLOCK);
            waits(&m.sys)
        });
        assert!(found);
        m.set_cut(Time::arcade(m.sys.tick()));
        let mut slot = Slot::new(&m, m.sys.scalars());
        save(&mut m, &mut slot).unwrap();
        m.sys.reset();
        let expected = every_tick(&mut m.sys, 30_000);
        let reference = digest(&m.sys);
        for balanced in [false, true] {
            load(&mut m, &mut slot).unwrap();
            m.sys.set_balanced(balanced);
            m.sys.reset();
            assert!(trace(&mut m.sys, 30_000) == expected, "events");
            m.sys.set_balanced(false);
            assert_eq!(digest(&m.sys), reference, "balanced {balanced}");
        }
    }
}

/// The comparisons above also hold if the board visits each beat.
#[test]
fn one_visit_passes_many_beats_unless_the_dmac_can_start() {
    for dmac in [false, true] {
        let mut p = Program::new();
        // Both engines are busy to the end of the test.
        let mut commands = [[511, 0x1000, 0x20_0000]; 16];
        commands[15] = [1 << 24, 0, 0];
        list(&mut p, 0x2000, &commands);
        start_list(&mut p, 0x2000);
        if dmac {
            channel(&mut p, RAM, RAM + 0x2_0000, 0x4000, 0x5e01);
            p.long(0xffff_ffb0, 1);
        }
        p.flush();
        p.op(0xaffe); // BRA .
        p.op(9);
        let mut b = p.board(pair(&[]));
        let pens = |b: &Board| {
            let cells = &b.video.chars.bytes()[0x8000..0x9000];
            cells
                .iter()
                .map(|&pen| usize::from(pen == 255))
                .sum::<usize>()
        };
        assert!((0..20_000).any(|_| {
            silent(&mut b, CLOCK);
            let copies = b.cpu().state().pending_transfers()[1].is_some();
            b.video.read(0x040c_000d, 0) & 2 != 0 && copies == dmac
        }));
        let before = pens(&b);
        let last = b.tick() + 1000 * CLOCK;
        // Some visits can be short: the CPU may wait for an open beat.
        let mut visits = 0;
        while b.tick() < last {
            b.regs.tick = b.bus_edge(last, &mut |_, _| ());
            visits += 1;
        }
        let beats = pens(&b) - before;
        assert_eq!(b.video.read(0x040c_000d, 0) & 2, 2);
        if dmac {
            assert!(visits > 100, "{visits} visits");
        } else {
            assert!(visits * 5 < beats, "{visits} visits, {beats} beats");
        }
    }
}
