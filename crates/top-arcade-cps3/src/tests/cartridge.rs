// SPDX-License-Identifier: MPL-2.0
//! The keys and the firmware are made up for these tests. The expected masks
//! come from a separate implementation of the specification.
use super::*;
use crate::cartridge::mask;

const KEY: [u32; 2] = [0x0123_4567, 0x89ab_cdef];
const PROGRAM: u32 = 0x0600_0000;
const ARRAY: u32 = 0xc000_0000;
const LITERAL: u32 = 0x1357_9bdf;

fn seal(bytes: &mut [u8], base: u32) {
    for (address, pair) in (base..).step_by(2).zip(bytes.chunks_exact_mut(2)) {
        for (byte, pad) in pair.iter_mut().zip(mask(KEY, address).to_be_bytes()) {
            *byte ^= pad;
        }
    }
}

#[test]
fn mask_known_answers_for_made_up_keys() {
    let addresses = [0, 4, 0x7_fffc, 0x0600_0000, 0x06ff_fffc, ARRAY, 0xc000_03fc];
    for (key, expected) in [
        (
            [0, 0],
            [0x0537, 0x62fb, 0xb759, 0xfb36, 0x0210, 0xc5c5, 0xf01a],
        ),
        (
            KEY,
            [0x11e0, 0x08e1, 0x33bb, 0x63e3, 0x5c6d, 0x91d7, 0x620d],
        ),
        (
            [0xdead_beef, 0x0bad_f00d],
            [0xaf16, 0xe082, 0x8b86, 0x0516, 0x4877, 0x6f0a, 0x6f0f],
        ),
    ] {
        assert_eq!(addresses.map(|a| mask(key, a)), expected);
    }
    // One mask per longword, for both halves.
    assert_eq!([0, 1, 2, 3].map(|a| mask(KEY, a)), [0x11e0; 4]);
}

/// Boot firmware calls a routine in SIMM 1 twice with the cache on, then
/// copies a routine into the data array and calls that. Returns the board
/// with the words that it has to leave in RAM.
fn firmware(mode: Mode) -> (Board, [u32; 5]) {
    let mut line = [0; 16];
    for (out, op) in line.chunks_exact_mut(2).zip([
        0xd301_u16, // MOV.L @(8,PC),R3
        0x2432,     // MOV.L R3,@R4
        0x452b,     // JMP @R5
        0x0009,     // NOP
    ]) {
        out.copy_from_slice(&op.to_be_bytes());
    }
    line[8..12].copy_from_slice(&LITERAL.to_be_bytes());
    let enciphered = if mode == Mode::Program { 16 } else { 8 };
    seal(&mut line[..enciphered], PROGRAM);
    let mut chips = [0, 1, 2, 3].map(|n| chip(1, n));
    for (i, &byte) in line.iter().enumerate() {
        chips[i & 3].bytes[i >> 2] = byte;
    }

    let mut p = Program::new();
    p.byte(0xffff_fe92, 0x11); // purge, then enable
    for slot in [0, 4] {
        p.flush();
        let back = u32::try_from(p.pc + 10).unwrap();
        p.literal(4, RAM + THROUGH + slot);
        p.literal(5, back);
        p.literal(1, PROGRAM);
        p.op(0x412b); // JMP @R1
        p.op(9);
    }
    p.byte(0xffff_fe92, 0);
    let mut stub = *b"\xe3\x2a\x00\x0b\x00\x09\x00\x09"; // MOV #42,R3; RTS; NOP
    seal(&mut stub, ARRAY);
    let words = [0, 4].map(|i| u32::from_be_bytes(stub[i..i + 4].try_into().unwrap()));
    p.long(ARRAY, words[0]);
    p.long(ARRAY + 4, words[1]);
    p.literal(1, ARRAY);
    p.op(0x410b); // JSR @R1
    p.op(9);
    p.literal(1, RAM + THROUGH + 8);
    p.op(0x2132); // MOV.L R3,@R1
    p.read(ARRAY, 2, 12);
    for (register, value) in [
        (0x80, PROGRAM),
        (0x84, RAM + 16),
        (0x88, 1),
        (0x8c, 0xa01),
        (0xb0, 1),
    ] {
        p.long(0xffff_ff00 + register, value);
    }
    let mut boot = p.finish();
    seal(&mut boot, 0);
    let cart = Cartridge::keyed(KEY, mode);
    let b = Board::new(boot, chips.into(), Some(cart), TIMING, false).unwrap();
    let raw = u32::from_be_bytes(line[..4].try_into().unwrap());
    (b, [LITERAL, LITERAL, 42, words[0], raw])
}

fn run(mode: Mode) {
    let (mut b, expected) = firmware(mode);
    silent(&mut b, 2000);
    let b = replay(b, 60_000);
    assert_eq!([0, 4, 8, 12, 16].map(|i| result(&b, i)), expected);
}

/// Each part starts from a state that the previous setting saved.
#[test]
fn balanced_processor_matches_the_model_from_uneven_cuts() {
    const PARTS: [u64; 10] = [1, 6, 2003, 777, 1009, 5501, 350, 9_999, 20_011, 22_343];
    for mode in [Mode::Program, Mode::Fetch] {
        let (board, expected) = firmware(mode);
        let mut m = synced(board);
        let mut start = Slot::new(&m, m.sys.scalars());
        save(&mut m, &mut start).unwrap();
        let model = PARTS.map(|ticks| (trace(&mut m.sys, ticks), digest(&m.sys)));
        assert_eq!([0, 4, 8, 12, 16].map(|i| result(&m.sys, i)), expected);
        for switches in [!0_u32, 0x155, 0x2aa, 0x0f3] {
            load(&mut m, &mut start).unwrap();
            for (i, ticks) in PARTS.into_iter().enumerate() {
                let mut slot = Slot::new(&m, m.sys.scalars());
                save(&mut m, &mut slot).unwrap();
                let on = switches >> i & 1 != 0;
                m.sys.set_balanced(on);
                load(&mut m, &mut slot).unwrap();
                assert_eq!(m.sys.balanced(), on);
                assert_eq!(trace(&mut m.sys, ticks), model[i].0, "{switches:#x} {i}");
                assert_eq!(digest(&m.sys), model[i].1, "{switches:#x} {i}");
                m.set_cut(Time::arcade(m.sys.tick()));
            }
        }
    }
}

#[test]
fn program_cartridge_covers_instructions_and_operands() {
    run(Mode::Program);
}

#[test]
fn fetch_cartridge_leaves_operands_raw_in_a_shared_cache_line() {
    run(Mode::Fetch);
}
