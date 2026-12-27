// SPDX-License-Identifier: MPL-2.0
use top_marty::clock::{CPU, FIELD, MICROSECOND, TIMER};

use super::*;
use crate::board::tests::{
    DEMAND, SINGLE, Snapshot, assert_sector, next_unit, program, snapshot, with_sector,
};
use crate::testing::{Code, LAYERS, Log, PICTURE, launch, peek};

/// Counters of the handlers.
const TIMERS: u32 = 0x500;
const FIELDS: u32 = 0x502;
const SOUNDS: u32 = 0x504;
/// Counts of timer channel 0 in a period.
const PERIOD: u16 = 0x200;

const END_OF_INTERRUPT: u8 = 0x20;

pub fn run(machine: &mut Machine, target: u64, log: &mut Log) {
    machine.run(target, log).unwrap();
}

/// A console whose timer, field and FM interrupts change the picture and the
/// sound.
pub fn show() -> Machine {
    Machine::new(show_launch()).unwrap()
}

pub fn show_launch() -> Launch {
    let mut main = Code::default();
    main.start()
        .vector(0x40, 0x2000)
        .vector(0x4b, 0x2100)
        .vector(0x4d, 0x2200)
        .controllers([0x7e, 0xd7])
        .out(0xff81, 0x0f);
    for (register, value) in PICTURE {
        main.crtc(register, value);
    }
    for (port, value) in LAYERS {
        main.out(port, value);
    }
    // The sprite engine draws one entry in each field.
    for (register, value) in [(0, 0xff), (1, 0x83)] {
        main.out(0x0450, register).out(0x0452, value);
    }
    // Both gates of the mixer, the converter of FM, and timer A.
    main.out(0x04d5, 0x03).out(0x04ec, 0x40);
    main.out(0x04dc, 0xb6).pause(5).out(0x04de, 0xc0).pause(50);
    for (register, value) in [(0x2b, 0x80), (0x24, 0xc0), (0x25, 0x00), (0x27, 0x05)] {
        main.out(0x04d8, register).pause(5);
        main.out(0x04da, value).pause(50);
    }
    let [low, high] = PERIOD.to_le_bytes();
    main.out(0x0046, 0x36).out(0x0040, low).out(0x0040, high);
    main.out(0x0060, 0x81).wait_for_ever();

    let save: &[u8] = &[0x50, 0x52]; // PUSH AX; PUSH DX
    let restore: &[u8] = &[0x5a, 0x58, 0xcf]; // POP DX; POP AX; IRET
    // Colour 0 gets another blue.
    let mut timer = Code::default();
    timer.bytes(save).out(0x0060, 0x81).increment(0x500);
    timer.out(0xfd90, 0x00);
    // MOV AL, [500h]; SHL AL, 4; MOV DX, FD92h; OUT DX, AL
    timer.bytes(&[0xa0, 0x00, 0x05, 0xc0, 0xe0, 0x04, 0xba, 0x92, 0xfd, 0xee]);
    timer.out(0x0000, END_OF_INTERRUPT).bytes(restore);
    // Eight pixels change in the FM-R view.
    let mut field = Code::default();
    field.bytes(save).out(0x05ca, 0).increment(0x502);
    // PUSH ES; MOV AX, C000h; MOV ES, AX; MOV BX, [502h]; MOV ES:[BX], BL
    field.bytes(&[0x06, 0xb8, 0x00, 0xc0, 0x8e, 0xc0, 0x8b, 0x1e, 0x02, 0x05]);
    field.bytes(&[0x26, 0x88, 0x1f, 0x07]); // and POP ES
    field.out(0x0010, END_OF_INTERRUPT);
    field.out(0x0000, END_OF_INTERRUPT).bytes(restore);
    // Clear the flag of timer A and move the level of the converter.
    let mut sound = Code::default();
    sound.bytes(save).increment(0x504);
    sound.out(0x04d8, 0x27).pause(5).out(0x04da, 0x15).pause(50);
    sound.out(0x04d8, 0x2a).pause(5);
    // MOV AL, [504h]; SHL AL, 4; MOV DX, 04DAh; OUT DX, AL
    sound.bytes(&[0xa0, 0x04, 0x05, 0xc0, 0xe0, 0x04, 0xba, 0xda, 0x04, 0xee]);
    sound.out(0x0010, END_OF_INTERRUPT);
    sound.out(0x0000, END_OF_INTERRUPT).bytes(restore);
    let pieces = [
        (0, &main),
        (0x2000, &timer),
        (0x2100, &field),
        (0x2200, &sound),
    ];
    launch(&pieces)
}

pub fn everything(machine: &Machine) -> (Snapshot, Cpu, crate::step::State) {
    let steps = &machine.steps;
    (snapshot(&machine.board), *steps.processor(), steps.state())
}

/// Compare without a message of megabytes.
pub fn assert_same<T: PartialEq>(got: &T, expected: &T, what: &str) {
    let same = got == expected;
    assert!(same, "{what}");
}

#[test]
fn a_program_runs_from_the_reset_vector_and_takes_interrupts() {
    let (mut machine, mut log) = (show(), Log::default());
    let end = 4 * FIELD - FIELD / 2;
    run(&mut machine, end, &mut log);
    let count = |address| u64::from(peek(machine.memory(), address));
    assert_eq!(count(FIELDS), 3);
    let periods = end / (u64::from(PERIOD) * TIMER);
    // The setup takes less than two periods.
    assert!(
        (periods - 2..=periods).contains(&count(TIMERS)),
        "{periods}"
    );
    // 256 samples of 18 µs, and the end of the handler.
    assert!((10..=12).contains(&count(SOUNDS)));

    assert_eq!(log.fields, [1, 2, 3].map(|field| field * FIELD));
    let colours = |field| log.strips.iter().filter(move |strip| strip.0 == field);
    // 200 lines, and a cut where a timer changes the colour.
    assert!((200..220).contains(&colours(1).count()));
    let lines: alloc::collections::BTreeSet<u32> = colours(1).map(|strip| strip.1).collect();
    assert_eq!(lines, (30..230).collect());
    let blues: alloc::collections::BTreeSet<u32> = colours(1)
        .flat_map(|strip| &strip.3)
        .map(|colour| colour & 0xff)
        .collect();
    assert!(blues.len() >= 6, "{blues:?}");
    assert!(log.pairs.iter().any(|pair| pair.1[0] != 0));
    assert_eq!(log.pairs.len() as u64, (end - 1) / top_marty::mixer::PAIR);
}

#[test]
fn any_split_of_a_run_gives_the_same() {
    const END: u64 = 2 * FIELD + FIELD / 5;
    let (mut whole, mut expected) = (show(), Log::default());
    run(&mut whole, END, &mut expected);
    let expected_state = everything(&whole);

    for (seed, largest) in [(1_u64, 1 << 16), (2, 1 << 21), (3, 1 << 26)] {
        let (mut machine, mut log) = (show(), Log::default());
        let mut random = seed;
        let mut target = 0;
        while target < END {
            random = random
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            target += 1 + (random >> 33) % largest;
            run(&mut machine, target.min(END), &mut log);
        }
        let what = alloc::format!("seed {seed}");
        assert_same(&everything(&machine), &expected_state, &what);
        assert_same(&log, &expected, &what);
    }
    // The ticks around each wake of the board, and short steps through the
    // handlers after a field.
    let (mut machine, mut log) = (show(), Log::default());
    let mut wakes = 0;
    while machine.time() < END {
        let wake = machine.board.wake();
        let steps = if wake % FIELD == 0 { 40 } else { 1 };
        let handlers = (1..steps).map(|step| wake + step * 541);
        for target in (wake.max(1) - 1..wake + 3).chain(handlers) {
            // A target that is behind the machine does nothing.
            run(&mut machine, target.min(END), &mut log);
        }
        wakes += 1;
    }
    // Each period of the timer and each field, and more for the FM chip.
    let events = END / (u64::from(PERIOD) * TIMER) + 2;
    assert!(wakes > events, "{wakes}");
    assert_same(&everything(&machine), &expected_state, "the edges");
    assert_same(&log, &expected, "the edges");
}

#[test]
fn a_halted_processor_wakes_at_the_event() {
    let mut main = Code::default();
    main.start()
        .vector(0x4b, 0x100)
        .controllers([0x7f, 0xf7])
        .wait_for_ever();
    let mut field = Code::default();
    // MOV DX, 26h; IN AX, DX; MOV [502h], AX; HLT
    field.bytes(&[0xba, 0x26, 0, 0xed, 0xa3, 0x02, 0x05, 0xf4]);
    let mut machine = Machine::new(launch(&[(0, &main), (0x100, &field)])).unwrap();
    let mut log = Log::default();
    run(&mut machine, FIELD, &mut log);
    assert_eq!(machine.steps.boundary(), Some(FIELD.next_multiple_of(CPU)));
    assert_eq!(peek(machine.memory(), FIELDS), 0);
    run(&mut machine, FIELD + 100 * MICROSECOND, &mut log);
    let field = (FIELD / MICROSECOND) as u16;
    let late = peek(machine.memory(), FIELDS).wrapping_sub(field);
    assert!((1..20).contains(&late), "{late}");
}

/// A program that runs `again` until it was started `starts` times, and then
/// keeps the cause of the last reset and the mapping switch.
fn restarts(starts: u8, again: &[u8]) -> Machine {
    let mut main = Code::default();
    // CMP WORD [600h], starts; JAE over the rest
    main.start().increment(0x600);
    main.bytes(&[0x83, 0x3e, 0x00, 0x06, starts, 0x73, again.len() as u8]);
    main.bytes(again);
    // MOV [602h], AL and MOV [603h], AL
    main.input(0x0020).bytes(&[0xa2, 0x02, 0x06]);
    main.input(0x0404).bytes(&[0xa2, 0x03, 0x06, 0xf4]);
    Machine::new(launch(&[(0, &main)])).unwrap()
}

#[test]
fn software_resets_the_processor_at_the_next_boundary() {
    let mut again = Code::default();
    // Main memory instead of the windows; reset; then INC WORD [600h]
    again.out(0x0404, 0x80).out(0x0020, 0x01).increment(0x600);
    let mut machine = restarts(3, &again.0);
    run(&mut machine, 1000 * MICROSECOND, &mut Log::default());
    assert_eq!(peek(machine.memory(), 0x600), 3);
    // The software cause, and the windows are back.
    assert_eq!(peek(machine.memory(), 0x602), 0x0001);
}

#[test]
fn a_shutdown_becomes_a_reset() {
    // LIDT [610h] with a limit of zero; INT3
    let mut machine = restarts(2, &[0x0f, 0x01, 0x1e, 0x10, 0x06, 0xcc]);
    run(&mut machine, 1000 * MICROSECOND, &mut Log::default());
    assert_eq!(peek(machine.memory(), 0x600), 2);
    assert_eq!(peek(machine.memory(), 0x602), 0x0002);
}

#[test]
fn an_earlier_target_does_nothing() {
    let (mut machine, mut log) = (show(), Log::default());
    run(&mut machine, 5_000_001, &mut log);
    let before = everything(&machine);
    run(&mut machine, 4_000_000, &mut log);
    assert_same(&everything(&machine), &before, "an earlier target");
    assert_eq!(machine.time(), 5_000_001);
}

/// A console that starts at the tick at which a sector is ready. It sends it to
/// memory in a mode of the DMA controller, while the processor uses the bus in
/// every way.
pub fn copies(mode: u8) -> Machine {
    let mut main = Code::default();
    main.start();
    for (port, value) in program(mode) {
        main.out(port, value);
    }
    // XOR AX, AX; MOV ES, AX; CLD
    // L: XCHG [700h], AX; MOV [702h], EAX; ADD [703h], EAX; PUSHA; POPA;
    // MOV CX, 8; MOV SI, 700h; MOV DI, 740h; REP MOVSW; IN AL, 30h; JMP L
    main.bytes(&[0x31, 0xc0, 0x8e, 0xc0, 0xfc]);
    let around = main.0.len();
    main.bytes(&[0x87, 0x06, 0x00, 0x07, 0x66, 0xa3, 0x02, 0x07]);
    main.bytes(&[0x66, 0x01, 0x06, 0x03, 0x07, 0x60, 0x61]);
    main.bytes(&[0xb9, 8, 0, 0xbe, 0x00, 0x07, 0xbf, 0x40, 0x07, 0xf3, 0xa5]);
    main.bytes(&[0xe4, 0x30]);
    let back = around.wrapping_sub(main.0.len() + 2);
    main.bytes(&[0xeb, back as u8]);
    let launch = launch(&[(0, &main)]);
    let params = Parameters::new(&launch);
    let (board, now) = with_sector(launch);
    Machine {
        steps: Steps::new(Cpu::reset(), now.next_multiple_of(CPU), RECORD),
        board,
        params,
        reached: now,
    }
}

#[test]
fn any_split_of_a_transfer_gives_the_same() {
    for mode in [SINGLE, DEMAND, SINGLE | 1] {
        let (mut whole, mut expected) = (copies(mode), Log::default());
        let start = whole.time();
        let end = start + 5000 * MICROSECOND;
        run(&mut whole, end, &mut expected);
        assert_sector(whole.memory());
        assert_ne!(peek(whole.memory(), 0x740), 0);
        let expected_state = everything(&whole);

        for (seed, largest) in [(1_u64, 1 << 16), (2, 1 << 21)] {
            let (mut machine, mut log) = (copies(mode), Log::default());
            let mut random = seed;
            let mut target = start;
            while target < end {
                random = random
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                target += 1 + (random >> 33) % largest;
                run(&mut machine, target.min(end), &mut log);
            }
            let what = alloc::format!("mode {mode:02x}, seed {seed}");
            assert_same(&everything(&machine), &expected_state, &what);
            assert_same(&log, &expected, &what);
        }
        // The ticks around each unit.
        let (mut machine, mut log) = (copies(mode), Log::default());
        while machine.time() < end {
            let wake = machine.board.wake();
            for target in wake - 1..wake + 3 {
                run(&mut machine, target.min(end), &mut log);
            }
        }
        let what = alloc::format!("mode {mode:02x}, the edges");
        assert_same(&everything(&machine), &expected_state, &what);
        assert_same(&log, &expected, &what);
    }
}

#[test]
fn a_unit_at_the_target_belongs_to_the_next_run() {
    for mode in [SINGLE, DEMAND] {
        let (mut machine, mut log) = (copies(mode), Log::default());
        let mut units = 0;
        while units < 100 {
            let (Some(unit), left) = next_unit(&machine.board) else {
                let next = machine.time() + CPU;
                run(&mut machine, next, &mut log);
                continue;
            };
            run(&mut machine, unit, &mut log);
            assert_eq!(next_unit(&machine.board).1, left, "mode {mode:02x}");
            // A cycle of the processor before the target can move the unit.
            if next_unit(&machine.board).0 == Some(unit) {
                run(&mut machine, unit + 1, &mut log);
                let (next, after) = next_unit(&machine.board);
                if after == left {
                    // A cycle that waited for the unit before has the bus.
                    assert!(mode == SINGLE && next > Some(unit));
                } else {
                    assert_eq!(after, left - 1, "mode {mode:02x}");
                    units += 1;
                }
            }
        }
    }
}
