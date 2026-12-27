// SPDX-License-Identifier: MPL-2.0
//! The speed of loops, against the times that a console takes. The ranges are
//! those of the hardware tests, `disc5-pass-fail/c13_bus.c` in \[2] of
//! [`top_marty`]. The loops are written for this test.
use alloc::vec::Vec;

use top_marty::clock;

use super::*;
use crate::testing::{Code, Log, launch, peek};

/// Where the loop runs, the source and the target of its strings.
const LOOP: u32 = 0x1_0000;
const SOURCE: u32 = 0x2_0000;
const TARGET: u32 = 0x2_1000;
/// Counts of the timer before and after, and the mark of the end.
const BEFORE: u32 = 0x500;
const AFTER: u32 = 0x504;
const DONE: u32 = 0x508;

/// An instruction with a doubleword behind it.
fn with(code: &mut Code, opcode: u8, value: u32) {
    code.bytes(&[opcode]).bytes(&value.to_le_bytes());
}

/// Read the timer into memory.
fn stamp(code: &mut Code, address: u32) {
    // Latch channel 0; read it into AX; MOVZX EAX, AX
    code.bytes(&[0xb0, 0, 0xe6, 0x46, 0xe4, 0x40, 0x88, 0xc4, 0xe4, 0x40]);
    code.bytes(&[0x86, 0xc4, 0x0f, 0xb7, 0xc0]);
    with(code, 0xa3, address);
}

/// The timer counts, of 3.255 µs, that `count` passes of a loop take. EDI has
/// `address` and EDX `port`.
fn time(body: &[u8], count: u32, address: u32, port: u32) -> u32 {
    let mut main = Code::default();
    // Channel 0 of the timer counts down from 65536; settings memory is open.
    main.bytes(&[0xb0, 0x34, 0xe6, 0x46, 0xb0, 0, 0xe6, 0x40, 0xe6, 0x40]);
    main.bytes(&[0xb0, 0x01, 0x66, 0xba, 0x80, 0x04, 0xee]);
    with(&mut main, 0xbf, address);
    with(&mut main, 0xba, port);
    with(&mut main, 0xbd, count);
    with(&mut main, 0xbc, 0x9000);
    stamp(&mut main, BEFORE);
    main.bytes(&[0x31, 0xc0, 0x31, 0xdb]);
    // CALL the loop, which starts on a paragraph.
    let after = main.0.len() as u32 + 5;
    with(&mut main, 0xe8, 0x100 - after);
    stamp(&mut main, AFTER);
    main.bytes(&[0xb0, 1]);
    with(&mut main, 0xa2, DONE);
    main.bytes(&[0xeb, 0xfe]);
    main.0.resize(0x100, 0x90);
    // DEC EBP; JNZ back; RET
    main.bytes(body).bytes(&[0x4d, 0x0f, 0x85]);
    let back = 0x100_u32.wrapping_sub(main.0.len() as u32 + 4);
    main.bytes(&back.to_le_bytes()).bytes(&[0xc3]);

    // CLI; LGDT; set PE; jump to 32-bit code.
    let mut boot = Code::default();
    boot.bytes(&[0xfa, 0x2e, 0x0f, 0x01, 0x16, 0x20, 0x01]);
    boot.bytes(&[0x0f, 0x20, 0xc0, 0x0c, 1, 0x0f, 0x22, 0xc0]);
    boot.bytes(&[0x66, 0xea, 0x40, 0x81, 0x0f, 0, 8, 0]);
    // Flat code and data, and the pointer to the table.
    let mut flat = Code::default();
    flat.bytes(&[0; 8]);
    flat.bytes(&[0xff, 0xff, 0, 0, 0, 0x9a, 0xcf, 0]);
    flat.bytes(&[0xff, 0xff, 0, 0, 0, 0x92, 0xcf, 0]);
    flat.0.resize(0x20, 0);
    flat.bytes(&[23, 0, 0, 0x81, 0x0f, 0]);
    flat.0.resize(0x40, 0);
    // Load the data segments; copy 4 KiB to LOOP; jump there.
    flat.bytes(&[0x66, 0xb8, 16, 0, 0x8e, 0xd8, 0x8e, 0xc0, 0x8e, 0xd0, 0xfc]);
    with(&mut flat, 0xbe, 0xf_9000);
    with(&mut flat, 0xbf, LOOP);
    with(&mut flat, 0xb9, 0x400);
    flat.bytes(&[0xf3, 0xa5]);
    with(&mut flat, 0xea, LOOP);
    flat.bytes(&[8, 0]);

    let pieces = [(0, &boot), (0x100, &flat), (0x1000, &main)];
    let mut machine = Machine::new(launch(&pieces)).unwrap();
    let mut target = 0;
    while peek(machine.memory(), DONE) & 1 == 0 {
        target += clock::MICROSECOND * 1000;
        assert!(target < clock::GRID_HZ, "no end");
        machine.run(target, &mut Log::default()).unwrap();
    }
    let [before, after] = [BEFORE, AFTER].map(|address| peek(machine.memory(), address));
    before.wrapping_sub(after).into()
}

/// The time of an instruction, 16 times in a loop of 1024 passes.
fn sixteen(code: &[u8], address: u32, port: u32) -> u32 {
    time(&code.repeat(16), 1024, address, port)
}

/// The time of 32 passes of a string instruction.
fn string(code: [u8; 2], count: u32) -> u32 {
    let mut body = Code::default();
    with(&mut body, 0xbe, SOURCE);
    with(&mut body, 0xbf, TARGET);
    with(&mut body, 0xb9, count);
    body.bytes(&code);
    time(&body.0, 32, 0, 0)
}

fn check(list: &[(&str, u32, core::ops::RangeInclusive<u32>)]) {
    let bad: Vec<_> = list
        .iter()
        .filter(|(_, time, range)| !range.contains(time))
        .collect();
    assert!(bad.is_empty(), "{bad:?}");
}

const LOAD_BYTE: &[u8] = &[0x8a, 0x07];
const LOAD_WORD: &[u8] = &[0x66, 0x8b, 0x07];
const STORE_BYTE: &[u8] = &[0x88, 0x07];
const STORE_WORD: &[u8] = &[0x66, 0x89, 0x07];
const IN: &[u8] = &[0xec];
const OUT: &[u8] = &[0xee];

#[test]
fn code_in_main_memory_has_the_speed_of_a_console() {
    check(&[
        ("NOP", sixteen(&[0x90], 0, 0), 1170..=1250),
        ("MOV EAX, EBX", sixteen(&[0x89, 0xd8], 0, 0), 935..=1005),
        ("JMP", sixteen(&[0xeb, 0], 0, 0), 3700..=3940),
    ]);
}

#[test]
fn data_in_main_memory_has_the_speed_of_a_console() {
    check(&[
        ("load a word", sixteen(LOAD_WORD, SOURCE, 0), 3050..=3250),
        ("store a word", sixteen(STORE_WORD, SOURCE, 0), 2290..=2435),
        (
            "load two words",
            sixteen(&[0x8b, 7], SOURCE, 0),
            3260..=3610,
        ),
        ("REP MOVSD", string([0xf3, 0xa5], 1024), 7780..=8270),
        ("REP MOVSB", string([0xf3, 0xa4], 4096), 20_700..=22_000),
    ]);
}

#[test]
fn other_memory_has_the_speed_of_a_console() {
    let wave = 0xf8_0000;
    check(&[
        ("video", sixteen(LOAD_WORD, 0xa3_e000, 0), 3370..=3650),
        ("FM-R view", sixteen(STORE_WORD, 0xc_7d00, 0), 4880..=5190),
        ("ROM", sixteen(LOAD_WORD, 0xfc_0000, 0), 3690..=3995),
        ("settings", sixteen(LOAD_BYTE, 0xd_8000, 0), 3440..=3665),
        ("wave", sixteen(LOAD_BYTE, wave, 0), 18_600..=19_770),
        ("to wave", sixteen(STORE_BYTE, wave, 0), 18_300..=19_450),
    ]);
}

#[test]
fn ports_have_the_speed_of_a_console() {
    let free = 0x0b70;
    let (read, written) = (sixteen(IN, 0, free), sixteen(OUT, 0, free));
    check(&[
        ("IN 30h", sixteen(&[0xe4, 0x30], 0, 0), 4070..=4325),
        ("IN free", read, 4320..=4630),
        // How much longer the wait port takes than one without an owner.
        ("OUT 6Ch", sixteen(OUT, 0, 0x6c) - written, 2900..=3400),
    ]);
    assert!(sixteen(IN, 0, 0x6c).abs_diff(read) <= 40);
}
