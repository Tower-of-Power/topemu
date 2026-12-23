// SPDX-License-Identifier: MPL-2.0
//! Review R3h: one test per row of the SVP header in `crates/top-svp/src/lib.rs`, written from the
//! spec text and its check values. Each test name starts with the spec
//! section it pins. Tests whose expectation is a model choice for an open
//! question carry the unknown's id in their name (`u0190_…`), and the
//! unknown's "Current implementation choice" names the test back.
//!
//! Every program here is synthetic. No IROM or cartridge data is used: the
//! boot test runs an independently written routine that follows the boot
//! steps the spec describes, not the recovered IROM code.
// Fixture indices and tags are bounded by construction (< 2^16).
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

extern crate std;

use std::vec;
use std::vec::Vec;
use top_bus::{CycleKind, CycleReq, Size};
use top_state::Stateful;
use top_time::Time;

use crate::state::{Descriptor, Pmc, PmcPhase};
use crate::{ConditionZero, Config, DSP_TICKS, Event, Halt, IROM_BYTES, PmcReadback, Request};
use crate::{Resource, Svp, word};

const X: u16 = 1;
const Y: u16 = 2;
const A: u16 = 3;
const ST: u16 = 4;
const STACK: u16 = 5;
const PC: u16 = 6;
const P: u16 = 7;
const PM0: u16 = 8;
const XST: u16 = 11;
const PM4: u16 = 12;
const PMC: u16 = 14;
const AL: u16 = 15;

const L: u16 = 0x1000;
const Z: u16 = 0x2000;
const OV: u16 = 0x4000;
const N: u16 = 0x8000;
const IE: u16 = 0x0080;
const OP: u16 = 0x0100;
const MACS: u16 = 0x0200;

const fn ld(d: u16, s: u16) -> u16 {
    (d << 4) | s
}
const fn ldi(d: u16) -> u16 {
    0x0800 | (d << 4)
}
/// `LD d,(ri)`, pointer `ri` = 4·j + pp.
const fn ld_ri(d: u16, ri: u16, mm: u16) -> u16 {
    0x0200 | ((ri >> 2) << 8) | (d << 4) | (mm << 2) | (ri & 3)
}
const fn st_ri(s: u16, ri: u16, mm: u16) -> u16 {
    0x0400 | ((ri >> 2) << 8) | (s << 4) | (mm << 2) | (ri & 3)
}
const fn bra(f: u16, sel: u16) -> u16 {
    0x4c00 | (f << 8) | (sel << 4)
}
const fn call(f: u16, sel: u16) -> u16 {
    0x4800 | (f << 8) | (sel << 4)
}
const fn modc(f: u16, sel: u16, op: u16) -> u16 {
    0x9000 | (f << 8) | (sel << 4) | op
}

/// IROM with `code` at `$FC00` and RESET vector `$FFFC` → `$FC00`.
fn image(code: &[u16]) -> [u8; IROM_BYTES] {
    let mut out = [0; IROM_BYTES];
    for (i, w) in code.iter().enumerate() {
        out[i * 2..i * 2 + 2].copy_from_slice(&w.to_be_bytes());
    }
    out[0x3fc * 2..0x3fc * 2 + 2].copy_from_slice(&0xfc00u16.to_be_bytes());
    out
}

fn put(bytes: &mut [u8], index: usize, value: u16) {
    bytes[index * 2..index * 2 + 2].copy_from_slice(&value.to_be_bytes());
}

fn boot<'a>(irom: &'a [u8], rom: &'a [u8], config: Config) -> Svp<'a> {
    let mut s = Svp::new(config, rom, irom, *b"R3h ", 0).unwrap();
    assert_eq!(s.clock(u64::MAX, |_| true), Event::Reset);
    s
}

/// Run to the next retirement, returning the event and DSP clocks used.
fn exec(s: &mut Svp<'_>) -> (Event, u64) {
    let mut clocks = 0;
    loop {
        clocks += 1;
        match s.clock(u64::MAX, |_| true) {
            Event::Running => {}
            event => return (event, clocks),
        }
    }
}

fn run(s: &mut Svp<'_>, count: usize) {
    for _ in 0..count {
        let (event, _) = exec(s);
        assert!(matches!(event, Event::Instruction { .. }), "{event:?}");
    }
}

/// Load `code` into IRAM at word 0 and point PC at it.
fn prog(s: &mut Svp<'_>, code: &[u16]) {
    for (i, w) in code.iter().enumerate() {
        assert!(s.iram.set16w(i, *w));
    }
    s.s.pc = 0;
}

fn ram(s: &Svp<'_>, i: usize) -> u16 {
    word(s.data.bytes(), i)
}
fn dram(s: &Svp<'_>, i: usize) -> u16 {
    word(s.dram.bytes(), i)
}
fn iram(s: &Svp<'_>, i: usize) -> u16 {
    word(s.iram.bytes(), i)
}

fn req(addr: u32, kind: CycleKind, size: Size, data: u16) -> CycleReq {
    CycleReq {
        addr,
        kind,
        size,
        data: u32::from(data),
        ..CycleReq::default()
    }
}
fn host_read(s: &mut Svp<'_>, addr: u32) -> (bool, u16, u16) {
    let r = s.host_effect(&req(addr, CycleKind::Read, Size::Word, 0));
    (r.acknowledged, r.data, r.mask)
}
fn host_write(s: &mut Svp<'_>, addr: u32, size: Size, data: u16) -> bool {
    s.host_effect(&req(addr, CycleKind::Write, size, data))
        .acknowledged
}

fn blank() -> [u8; IROM_BYTES] {
    image(&[])
}

// ---------------------------------------------------------------------------
// Programmer's model
// ---------------------------------------------------------------------------

#[test]
fn model_selector_0_reads_ffff_discards_writes_and_nop() {
    let irom = image(&[ld(X, 0), ld(0, X), 0x0000]);
    let mut s = boot(&irom, &[], Config::BASELINE);
    s.s.x = 0x1234;
    run(&mut s, 1);
    assert_eq!(s.s.x, 0xffff);
    let before = s.s;
    run(&mut s, 2);
    assert_eq!(
        (s.s.x, s.s.y, s.s.a, s.s.st, s.s.depth),
        (before.x, before.y, before.a, before.st, before.depth)
    );
    assert_eq!(s.s.pc, 0xfc03);
}

#[test]
fn model_x_y_signed_product_with_macs_shift() {
    // (X, Y, MACS) → P. Signed 16 × 16, doubled when MACS = 0.
    for (x, y, macs, product) in [
        (0x8000, 0x8000, false, 0x8000_0000_u32), // 2^30 doubled wraps to 2^31.
        (0x8000, 0x8000, true, 0x4000_0000),
        (0x7fff, 0xffff, true, 0xffff_8001),
        (0x7fff, 0xffff, false, 0xffff_0002),
        (0x0003, 0xfffe, false, 0xffff_fff4),
    ] {
        let irom = image(&[ld(A, P), ld(Y, P)]);
        let mut s = boot(&irom, &[], Config::BASELINE);
        s.s.x = x;
        s.s.y = y;
        s.s.st = if macs { MACS } else { 0 };
        run(&mut s, 1);
        assert_eq!(s.s.a, product, "{x:04x}·{y:04x}");
        run(&mut s, 1);
        assert_eq!(s.s.y, (product >> 16) as u16, "P read is its high word");
    }
}

#[test]
fn model_a_high_word_writes_preserve_al_and_ld_a_p_copies_32_bits() {
    let irom = image(&[
        ldi(A),
        0xabcd,
        ldi(AL),
        0x5555,
        ld(X, A),
        ld(Y, AL),
        ld(A, P),
    ]);
    let mut s = boot(&irom, &[], Config::BASELINE);
    s.s.a = 0x1111_2222;
    run(&mut s, 1);
    assert_eq!(s.s.a, 0xabcd_2222);
    run(&mut s, 1);
    assert_eq!(s.s.a, 0xabcd_5555);
    run(&mut s, 2);
    assert_eq!((s.s.x, s.s.y), (0xabcd, 0x5555));
    s.s.x = 0x0001;
    s.s.y = 0x0003;
    s.s.st = MACS;
    run(&mut s, 1);
    assert_eq!(s.s.a, 3, "LD A,P replaces both words");
    assert_eq!(s.s.st, MACS, "LD has no flag update");
}

#[test]
fn u0191_st_write_masks_inputs_and_read_reports_ie_zero_with_pins() {
    let irom = image(&[ldi(ST), 0xffff, ld(X, ST), ldi(ST), 0x0000, ld(Y, ST)]);
    let mut s = boot(&irom, &[], Config::BASELINE);
    s.set_user_inputs(1);
    run(&mut s, 1);
    assert_eq!(s.s.st, 0xf3ff, "USR0/USR1 are inputs, not writable");
    run(&mut s, 1);
    assert_eq!(s.s.x, 0xf77f, "IE reads as zero, USR0 reflects pin");
    s.set_user_inputs(2);
    run(&mut s, 2);
    assert_eq!(s.s.y, 0x0800);
}

#[test]
fn u0190_stack_six_frames_wraps_push_and_empty_pop() {
    let mut code = Vec::new();
    for v in 1..=7 {
        code.extend([ldi(STACK), v]);
    }
    code.extend([ld(X, STACK), ld(Y, STACK)]);
    let irom = image(&code);
    let mut s = boot(&irom, &[], Config::BASELINE);
    run(&mut s, 6);
    assert_eq!((s.s.stack, s.s.depth), ([1, 2, 3, 4, 5, 6], 6));
    run(&mut s, 1);
    assert_eq!((s.s.stack, s.s.depth), ([7, 2, 3, 4, 5, 6], 1));
    run(&mut s, 1);
    assert_eq!((s.s.x, s.s.depth), (7, 0), "pop returns most recent frame");
    run(&mut s, 1);
    assert_eq!((s.s.y, s.s.depth), (6, 5), "empty pop wraps to slot five");
}

#[test]
fn u0190_pc_read_is_advanced_and_pc_write_redirects_with_one_extra_clock() {
    let irom = image(&[0x0000, ld(X, PC), ldi(PC), 0xfc10]);
    let mut s = boot(&irom, &[], Config::BASELINE);
    run(&mut s, 1);
    run(&mut s, 1);
    assert_eq!(s.s.x, 0xfc02);
    let (event, clocks) = exec(&mut s);
    assert_eq!(
        event,
        Event::Instruction {
            opcode: ldi(PC),
            slots: 3
        }
    );
    assert_eq!((s.s.pc, clocks), (0xfc10, 3));
}

#[test]
fn u0190_p_write_is_discarded() {
    let irom = image(&[ldi(P), 0x7777, ld(A, P)]);
    let mut s = boot(&irom, &[], Config::BASELINE);
    s.s.x = 2;
    s.s.y = 3;
    s.s.st = MACS;
    run(&mut s, 2);
    assert_eq!(s.s.a, 6);
}

#[test]
fn u0192_al_write_low_word_and_only_blind_al_read_ends_pmc_sequence() {
    let irom = image(&[
        ldi(PMC),
        0x1234,
        ld(X, AL), // ordinary AL read: PMC stays in mode phase
        ld(0, AL), // blind AL read: back to address phase
        ld(Y, PMC),
    ]);
    let mut s = boot(&irom, &[], Config::BASELINE);
    s.s.a = 0x0000_4321;
    run(&mut s, 1);
    assert_eq!(s.s.pmc.phase, PmcPhase::Mode);
    run(&mut s, 1);
    assert_eq!((s.s.x, s.s.pmc.phase), (0x4321, PmcPhase::Mode));
    run(&mut s, 1);
    assert_eq!(s.s.pmc.phase, PmcPhase::Address);
    run(&mut s, 1);
    assert_eq!(s.s.y, 0x1234, "address-phase read returns the latch");
}

// ---------------------------------------------------------------------------
// Data RAM and pointer operands
// ---------------------------------------------------------------------------

fn seeded_ram(s: &mut Svp<'_>) {
    for i in 0..512 {
        assert!(s.data.set16w(i, 0x4000 | i as u16));
    }
}

fn expected_pointer(o: u8, mm: u16, rpl: u16) -> u8 {
    let mask: u8 = if rpl == 0 { 0xff } else { (1 << rpl) - 1 };
    match mm {
        0 => o,
        1 => o.wrapping_add(1),
        2 => (o & !mask) | (o.wrapping_sub(1) & mask),
        _ => (o & !mask) | (o.wrapping_add(1) & mask),
    }
}

#[test]
fn pointers_modifier_table_every_rpl_both_banks_reads_and_stores() {
    let irom = blank();
    for store_rpl in [true, false] {
        let config = Config {
            store_rpl,
            ..Config::BASELINE
        };
        let mut s = boot(&irom, &[], config);
        seeded_ram(&mut s);
        for rpl in 0..8 {
            for o in [0x00_u8, 0x07, 0x80, 0xa7, 0x5a, 0xff, 0xf8] {
                for mm in 0..4 {
                    for ri in [1_u16, 6] {
                        let bank = usize::from(ri >> 2) * 256;
                        // Read form.
                        s.s.st = rpl;
                        s.s.pointers[usize::from(ri)] = o;
                        prog(&mut s, &[ld_ri(X, ri, mm)]);
                        run(&mut s, 1);
                        assert_eq!(s.s.x, ram(&s, bank + usize::from(o)), "{rpl} {o:02x} {mm}");
                        assert_eq!(
                            s.s.pointers[usize::from(ri)],
                            expected_pointer(o, mm, rpl),
                            "read rpl {rpl} o {o:02x} mm {mm}"
                        );
                        // Store form.
                        s.s.pointers[usize::from(ri)] = o;
                        s.s.y = 0xbe00 | u16::from(o);
                        prog(&mut s, &[st_ri(Y, ri, mm)]);
                        run(&mut s, 1);
                        assert_eq!(ram(&s, bank + usize::from(o)), 0xbe00 | u16::from(o));
                        let store = if store_rpl { rpl } else { 0 };
                        assert_eq!(
                            s.s.pointers[usize::from(ri)],
                            expected_pointer(o, mm, store),
                            "store rpl {rpl} o {o:02x} mm {mm} store_rpl {store_rpl}"
                        );
                        assert!(s.data.set16w(
                            bank + usize::from(o),
                            0x4000 | (bank + usize::from(o)) as u16
                        ));
                    }
                }
            }
        }
    }
    // The spec's worked example: $A7 with RPL = 3 and `+` becomes $A0.
    assert_eq!(expected_pointer(0xa7, 3, 3), 0xa0);
}

#[test]
fn pointers_short_r3_r7_select_bank_offset_by_modifier() {
    let irom = blank();
    let mut s = boot(&irom, &[], Config::BASELINE);
    seeded_ram(&mut s);
    for ri in [3_u16, 7] {
        for mm in 0..4 {
            prog(&mut s, &[ld_ri(X, ri, mm)]);
            run(&mut s, 1);
            let bank = usize::from(ri >> 2) * 256;
            assert_eq!(s.s.x, ram(&s, bank + usize::from(mm)));
            assert_eq!(s.s.pointers[usize::from(ri)], 0);
        }
    }
}

#[test]
fn u0190_nonzero_rb_short_forms_are_unresolved_unless_configured() {
    let irom = blank();
    for (ignore_rb, resolved) in [(false, false), (true, true)] {
        let mut s = boot(
            &irom,
            &[],
            Config {
                ignore_rb,
                ..Config::BASELINE
            },
        );
        seeded_ram(&mut s);
        s.s.st = 0x0008; // RB = 1
        prog(&mut s, &[ld_ri(X, 3, 2)]);
        let (event, _) = exec(&mut s);
        if resolved {
            assert_eq!(s.s.x, ram(&s, 2));
        } else {
            assert_eq!(event, Event::Unresolved(ld_ri(X, 3, 2)));
        }
        // Ordinary pointers are unaffected by RB.
        s.s.pointers[0] = 9;
        prog(&mut s, &[ld_ri(X, 0, 0)]);
        run(&mut s, 1);
        assert_eq!(s.s.x, ram(&s, 9));
    }
}

#[test]
fn u0190_direct_pointer_loads_low_byte_and_short_pointers_read_zero() {
    let irom = blank();
    for direct_short_storage in [false, true] {
        let mut s = boot(
            &irom,
            &[],
            Config {
                direct_short_storage,
                ..Config::BASELINE
            },
        );
        s.s.x = 0x12ab;
        // LD r0,X ; LD Y,r0 ; LD r3,X ; LD A,r3 ; LDI r5,$C3 ; LD X,r5 ; LDI r7,$11
        prog(
            &mut s,
            &[0x1410, 0x1220, 0x1413, 0x1233, 0x1dc3, 0x1311, 0x1f11],
        );
        run(&mut s, 2);
        assert_eq!((s.s.pointers[0], s.s.y), (0xab, 0x00ab));
        run(&mut s, 2);
        let short = if direct_short_storage { 0xab } else { 0 };
        assert_eq!(
            (s.s.pointers[3], (s.s.a >> 16) as u16),
            (short, u16::from(short))
        );
        run(&mut s, 2);
        assert_eq!((s.s.pointers[5], s.s.x), (0xc3, 0x00c3));
        run(&mut s, 1);
        assert_eq!(s.s.pointers[7], if direct_short_storage { 0x11 } else { 0 });
    }
}

#[test]
fn pointers_double_indirect_reads_program_word_and_increments_cell() {
    let mut irom = blank();
    put(&mut irom, 0x3ff, 0x5aa5);
    let mut s = boot(&irom, &[], Config::BASELINE);
    assert!(s.iram.set16w(0x0040, 0xcafe));
    s.s.pointers[0] = 5;
    assert!(s.data.set16w(5, 0x0040));
    prog(&mut s, &[0x0a10, 0x0a10, 0x0a17, 0x0b2f, 0x0a14]);
    let (event, clocks) = exec(&mut s);
    assert_eq!(
        (event, clocks),
        (
            Event::Instruction {
                opcode: 0x0a10,
                slots: 3
            },
            3
        )
    );
    assert_eq!((s.s.x, ram(&s, 5), s.s.pointers[0]), (0xcafe, 0x0041, 5));
    assert!(s.data.set16w(5, 0xffff));
    run(&mut s, 1);
    assert_eq!((s.s.x, ram(&s, 5)), (0x5aa5, 0), "cell wraps modulo 65,536");
    // r3 with modifier 1 selects cell RAM0[1]; r7 with modifier 3 RAM1[3].
    assert!(s.data.set16w(1, 0x0040));
    assert!(s.data.set16w(259, 0xffff));
    run(&mut s, 1);
    assert_eq!((s.s.x, ram(&s, 1)), (0xcafe, 0x0041));
    run(&mut s, 1);
    assert_eq!((s.s.y, ram(&s, 259)), (0x5aa5, 0));
    // A nonzero modifier on an ordinary pointer is unresolved (U-0190).
    assert_eq!(exec(&mut s).0, Event::Unresolved(0x0a14));
}

// ---------------------------------------------------------------------------
// Instruction encoding, effects and cost
// ---------------------------------------------------------------------------

struct Row {
    words: &'static [u16],
    slots: u8,
    /// DSP clocks when fetched from IROM / from cartridge ROM.
    internal: u64,
    rom: u64,
}

const ROWS: &[Row] = &[
    Row {
        words: &[0x0000],
        slots: 1,
        internal: 1,
        rom: 5,
    }, // LD d,s / NOP
    Row {
        words: &[0x0065],
        slots: 2,
        internal: 2,
        rom: 6,
    }, // RET (PC write)
    Row {
        words: &[ld_ri(X, 0, 1)],
        slots: 1,
        internal: 1,
        rom: 5,
    }, // 02–03
    Row {
        words: &[st_ri(X, 4, 3)],
        slots: 1,
        internal: 1,
        rom: 5,
    }, // 04–05
    Row {
        words: &[0x0712],
        slots: 1,
        internal: 1,
        rom: 5,
    }, // 06–07
    Row {
        words: &[0x0810, 0x1234],
        slots: 2,
        internal: 2,
        rom: 10,
    }, // 08
    Row {
        words: &[0x0a10],
        slots: 3,
        internal: 3,
        rom: 11,
    }, // 0A–0B, IRAM data
    Row {
        words: &[0x0c01, 0x5678],
        slots: 2,
        internal: 2,
        rom: 10,
    }, // 0C–0D
    Row {
        words: &[0x0e33],
        slots: 1,
        internal: 1,
        rom: 5,
    }, // 0E–0F
    Row {
        words: &[0x1311],
        slots: 1,
        internal: 1,
        rom: 5,
    }, // 12–13
    Row {
        words: &[0x1512],
        slots: 1,
        internal: 1,
        rom: 5,
    }, // 14–15
    Row {
        words: &[0x1e44],
        slots: 1,
        internal: 1,
        rom: 5,
    }, // 18–1F
    Row {
        words: &[0x3755],
        slots: 1,
        internal: 1,
        rom: 5,
    }, // MPYS
    Row {
        words: &[0x4800, 0x0000],
        slots: 2,
        internal: 2,
        rom: 10,
    }, // CALL
    Row {
        words: &[0x4a10],
        slots: 3,
        internal: 3,
        rom: 11,
    }, // LD d,prog[AH]
    Row {
        words: &[0x4c00, 0x0000],
        slots: 2,
        internal: 2,
        rom: 10,
    }, // BRA taken
    Row {
        words: &[0x4d00, 0x0000],
        slots: 2,
        internal: 2,
        rom: 10,
    }, // BRA F=1 sel 0
    Row {
        words: &[0x4c10, 0x0000],
        slots: 2,
        internal: 2,
        rom: 10,
    }, // BRA not taken
    Row {
        words: &[0x9002],
        slots: 1,
        internal: 1,
        rom: 5,
    }, // MOD
    Row {
        words: &[0x9408],
        slots: 1,
        internal: 1,
        rom: 5,
    }, // MOD F
    Row {
        words: &[0x9755],
        slots: 1,
        internal: 1,
        rom: 5,
    }, // MPYA
    Row {
        words: &[0xb755],
        slots: 1,
        internal: 1,
        rom: 5,
    }, // MLD
    Row {
        words: &[0x8001],
        slots: 1,
        internal: 1,
        rom: 5,
    }, // ALU reg
    Row {
        words: &[0x8301],
        slots: 1,
        internal: 1,
        rom: 5,
    }, // ALU (ri)
    Row {
        words: &[0x8710],
        slots: 1,
        internal: 1,
        rom: 5,
    }, // ALU RAMj[a]
    Row {
        words: &[0x8800, 0x0001],
        slots: 2,
        internal: 2,
        rom: 10,
    }, // ALU next word
    Row {
        words: &[0x8a00],
        slots: 3,
        internal: 3,
        rom: 11,
    }, // ALU ((ri))
    Row {
        words: &[0x9301],
        slots: 1,
        internal: 1,
        rom: 5,
    }, // ALU ri
    Row {
        words: &[0x9801],
        slots: 1,
        internal: 1,
        rom: 5,
    }, // ALU imm8
    Row {
        words: &[0x0860, 0x0000],
        slots: 3,
        internal: 3,
        rom: 11,
    }, // LDI PC
];

#[test]
fn encoding_rows_slots_and_fetch_region_clocks() {
    let irom_blank = blank();
    for row in ROWS {
        // From IROM.
        let mut code = row.words.to_vec();
        code.resize(4, 0);
        let irom = image(&code);
        let mut s = boot(&irom, &[], Config::BASELINE);
        s.s.a = 0x0040_0000; // AH → IRAM for LD d,prog[AH]
        assert!(s.data.set16w(0, 0x0040)); // ((r0)) cell → IRAM
        let (event, clocks) = exec(&mut s);
        assert_eq!(
            (event, clocks),
            (
                Event::Instruction {
                    opcode: row.words[0],
                    slots: row.slots
                },
                row.internal
            ),
            "IROM {:04x}",
            row.words[0]
        );
        // From cartridge ROM at program word $0400 (bytes $800, $801).
        let mut rom = vec![0; 0x1000];
        for (i, w) in row.words.iter().enumerate() {
            put(&mut rom, 0x400 + i, *w);
        }
        let mut s = boot(&irom_blank, &rom, Config::BASELINE);
        s.s.a = 0x0040_0000;
        assert!(s.data.set16w(0, 0x0040));
        s.s.pc = 0x0400;
        let (event, clocks) = exec(&mut s);
        assert_eq!(
            (event, clocks),
            (
                Event::Instruction {
                    opcode: row.words[0],
                    slots: row.slots
                },
                row.rom
            ),
            "ROM {:04x}",
            row.words[0]
        );
    }
}

#[test]
fn u0194_program_data_read_charges_each_region_separately() {
    // ((r0)) executed from ROM with a ROM data target: opcode, discarded
    // speculative fetch and data read, all external (HT, three slots).
    let mut rom = vec![0; 0x1000];
    put(&mut rom, 0x400, 0x0a10);
    put(&mut rom, 0x500, 0x7e57);
    let irom = blank();
    let mut s = boot(&irom, &rom, Config::BASELINE);
    assert!(s.data.set16w(0, 0x0500));
    s.s.pc = 0x0400;
    let mut fetches = Vec::new();
    let mut clocks = 0;
    let event = loop {
        clocks += 1;
        match s.clock(u64::MAX, |r| {
            fetches.push((r.kind, r.word));
            true
        }) {
            Event::Running => {}
            event => break event,
        }
    };
    assert_eq!(
        event,
        Event::Instruction {
            opcode: 0x0a10,
            slots: 3
        }
    );
    assert_eq!((clocks, s.s.x), (15, 0x7e57));
    assert_eq!(
        fetches,
        [
            (CycleKind::Fetch, 0x400),
            (CycleKind::Fetch, 0x401),
            (CycleKind::Read, 0x500)
        ]
    );
    // The next instruction refetches $0401 as its own opcode.
    assert_eq!(s.s.pc, 0x0401);
}

#[test]
fn program_space_regions_rom_word_bytes_and_pc_wrap() {
    let mut rom = vec![0; 0x1000];
    rom[0x800] = 0x00; // program word $0400 = bytes $800/$801
    rom[0x801] = 0x12; // LD X,Y
    let mut irom = blank();
    put(&mut irom, 0x3ff, ld(Y, X)); // $FFFF
    let mut s = boot(&irom, &rom, Config::BASELINE);
    s.s.y = 0x3333;
    s.s.pc = 0x0400;
    let (_, clocks) = exec(&mut s);
    assert_eq!((s.s.x, clocks), (0x3333, 5));
    s.s.pc = 0xffff;
    s.s.x = 0x4444;
    prog(&mut s, &[ld(A, X)]);
    s.s.pc = 0xffff;
    let (_, clocks) = exec(&mut s);
    assert_eq!(
        (s.s.y, s.s.pc, clocks),
        (0x4444, 0x0000, 1),
        "PC wraps to IRAM"
    );
    run(&mut s, 1);
    assert_eq!(s.s.a >> 16, 0x4444);
    // Program word $FC00 is IROM; a PM read of external $00FC00 is ROM.
    let mut big = vec![0; 0x2_0000];
    put(&mut big, 0xfc00, 0xabcd);
    let mut irom = image(&[0x0000]);
    put(&mut irom, 0, 0x1357);
    let mut s = boot(&irom, &big, Config::BASELINE);
    s.s.pointers[0] = 0;
    assert!(s.data.set16w(0, 0xfc00));
    // LD X,((r0)) ; PMC=$FC00, mode $0800 ; LD -,PM4 ; LD Y,PM4
    prog(
        &mut s,
        &[
            0x0a10,
            ldi(PMC),
            0xfc00,
            ldi(PMC),
            0x0800,
            ld(0, PM4),
            ld(Y, PM4),
        ],
    );
    run(&mut s, 5);
    assert_eq!((s.s.x, s.s.y), (0x1357, 0xabcd));
}

// ---------------------------------------------------------------------------
// ALU
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
enum Kind {
    Sub,
    Cmp,
    Add,
    And,
    Or,
    Eor,
}

#[test]
fn alu_every_operation_by_every_source_form() {
    let ops = [
        (0x20, Kind::Sub),
        (0x60, Kind::Cmp),
        (0x80, Kind::Add),
        (0xa0, Kind::And),
        (0xc0, Kind::Or),
        (0xe0, Kind::Eor),
    ];
    let a0 = 0x1234_5678_u32;
    let x = 0x00f0;
    // P = X·Y·2 with X = $00F0, Y = $0100 and MACS = 0.
    let product = 0x0001_e000_u32;
    for (base, kind) in ops {
        // (encoding words, rhs as a 32-bit operand)
        let forms: [(Vec<u16>, u32); 10] = [
            (vec![base << 8 | X], u32::from(x) << 16),
            (vec![base << 8 | A], a0),
            (vec![base << 8 | P], product),
            (vec![base << 8 | AL], 0x5678 << 16),
            (vec![(base + 0x03) << 8 | 0x01], 0x0f0f << 16), // (r5) bank 1
            (vec![(base + 0x06) << 8 | 0x20], 0x3333 << 16), // RAM0[$20]
            (vec![(base + 0x08) << 8, 0x8001], 0x8001 << 16),
            (vec![(base + 0x0a) << 8], 0x7e57 << 16), // ((r0)) → IRAM
            (vec![(base + 0x12) << 8 | 2], 0x00c4 << 16), // r2
            (vec![(base + 0x18) << 8 | 0xfe], 0x00fe << 16),
        ];
        for (words, rhs) in forms {
            let irom = blank();
            let mut s = boot(&irom, &[], Config::BASELINE);
            s.s.a = a0;
            s.s.x = x;
            s.s.y = 0x0100;
            s.s.st = 0;
            s.s.pointers[5] = 0x10;
            assert!(s.data.set16w(256 + 0x10, 0x0f0f));
            assert!(s.data.set16w(0x20, 0x3333));
            s.s.pointers[0] = 0;
            assert!(s.data.set16w(0, 0x0040));
            assert!(s.iram.set16w(0x40, 0x7e57));
            s.s.pointers[2] = 0xc4;
            let mut code = words.clone();
            code.resize(3, 0);
            for (i, w) in code.iter().enumerate() {
                assert!(s.iram.set16w(0x100 + i, *w));
            }
            s.s.pc = 0x100;
            let (event, _) = exec(&mut s);
            assert!(
                matches!(event, Event::Instruction { .. }),
                "{:04x} {event:?}",
                words[0]
            );
            let result = match kind {
                Kind::Sub | Kind::Cmp => a0.wrapping_sub(rhs),
                Kind::Add => a0.wrapping_add(rhs),
                Kind::And => a0 & rhs,
                Kind::Or => a0 | rhs,
                Kind::Eor => a0 ^ rhs,
            };
            let expect_a = if matches!(kind, Kind::Cmp) {
                a0
            } else {
                result
            };
            assert_eq!(s.s.a, expect_a, "{kind:?} {:04x}", words[0]);
            assert_eq!(
                s.s.st & N != 0,
                result >> 31 != 0,
                "N {kind:?} {:04x}",
                words[0]
            );
            assert_eq!(s.s.st & Z != 0, result == 0, "Z {kind:?} {:04x}", words[0]);
        }
    }
}

#[test]
fn alu_zero_needs_all_32_bits_and_16_bit_sources_clear_al() {
    // SUB leaves only AL nonzero: Z must stay clear.
    let irom = image(&[0x3801, 0xb800, 0xa800, 0xffff]);
    let mut s = boot(&irom, &[], Config::BASELINE);
    s.s.a = 0x0001_0001;
    run(&mut s, 1);
    assert_eq!((s.s.a, s.s.st & Z), (0x0000_0001, 0));
    // AND with zero-extended imm8 $00: bits 31:16 of operand only.
    s.s.a = 0xffff_ffff;
    run(&mut s, 1);
    assert_eq!((s.s.a, s.s.st & Z), (0, Z));
    // AND with next word $FFFF clears AL: the operand's low word is zero.
    s.s.a = 0x1234_5678;
    run(&mut s, 1);
    assert_eq!(s.s.a, 0x1234_0000);
}

#[test]
fn u0191_l_and_ov_equations_for_add_sub_cmp_and_logic() {
    // (opcode, A, operand word (imm next word), result A, flags L|OV|N|Z)
    let cases: [(u16, u32, u16, u32, u16); 8] = [
        (0x8800, 0xffff_0000, 0x0001, 0x0000_0000, L | Z),
        (0x8800, 0x7fff_0000, 0x0001, 0x8000_0000, OV | N),
        (0x8800, 0x8000_0000, 0x8000, 0x0000_0000, L | OV | Z),
        (0x2800, 0x8000_0000, 0x0001, 0x7fff_0000, OV),
        (0x2800, 0x0000_0000, 0x0001, 0xffff_0000, L | N),
        (0x6800, 0x0000_1234, 0x0001, 0x0000_1234, L | N),
        (0x6800, 0x1234_0000, 0x1234, 0x1234_0000, Z),
        (0x2800, 0x0005_0000, 0x0003, 0x0002_0000, 0),
    ];
    for (op, a, w, result, flags) in cases {
        let irom = image(&[op, w]);
        let mut s = boot(&irom, &[], Config::BASELINE);
        s.s.a = a;
        s.s.st = L | OV; // must be recomputed, not merged
        run(&mut s, 1);
        assert_eq!(
            (s.s.a, s.s.st & (L | OV | N | Z)),
            (result, flags),
            "{op:04x} {a:08x}"
        );
    }
    // Logical operations and MOD preserve L and OV (model choice).
    let irom = image(&[0xa800, 0x0000, modc(0, 0, 6)]);
    let mut s = boot(&irom, &[], Config::BASELINE);
    s.s.a = 0x0001_0000;
    s.s.st = L | OV;
    run(&mut s, 2);
    assert_eq!(s.s.st & (L | OV), L | OV);
}

#[test]
fn u0191_op_overflow_suppresses_by_default_and_saturates_when_configured() {
    for (suppress, op, a, w, expect) in [
        (true, 0x8800, 0x7fff_1234_u32, 0x0001, 0x7fff_1234_u32),
        (false, 0x8800, 0x7fff_1234, 0x0001, 0x7fff_ffff),
        (true, 0x2800, 0x8000_1234, 0x0001, 0x8000_1234),
        (false, 0x2800, 0x8000_1234, 0x0001, 0x8000_0000),
        (true, 0x8800, 0x1000_0000, 0x0001, 0x1001_0000), // no overflow
    ] {
        let irom = image(&[0x9409, op, w]); // MOD F: set OP
        let mut s = boot(
            &irom,
            &[],
            Config {
                suppress_overflow: suppress,
                ..Config::BASELINE
            },
        );
        s.s.a = a;
        run(&mut s, 2);
        assert_eq!(s.s.a, expect, "{suppress} {op:04x} {a:08x}");
        assert_eq!(s.s.st & OV != 0, a != 0x1000_0000, "OV still reports");
    }
}

// ---------------------------------------------------------------------------
// MAC
// ---------------------------------------------------------------------------

#[test]
fn mac_uses_previous_product_then_loads_x_y_with_both_modifiers_once() {
    // MPYA (r0+!),(r4+!) ; MPYS same ; MLD (r0),(r4) ; LD A,P
    let irom = image(&[0x9744, 0x3744, 0xb700, ld(A, P)]);
    let mut s = boot(&irom, &[], Config::BASELINE);
    s.s.x = 10;
    s.s.y = 20;
    s.s.a = 0x0000_1000;
    s.s.st = L | OV;
    s.s.pointers[0] = 2;
    s.s.pointers[4] = 1;
    for (i, v) in [(2, 3), (3, 5), (4, 0x1111)] {
        assert!(s.data.set16w(i, v));
    }
    for (i, v) in [(1, 7), (2, 0xfffe), (3, 0x2222)] {
        assert!(s.data.set16w(256 + i, v));
    }
    run(&mut s, 1);
    assert_eq!((s.s.a, s.s.x, s.s.y), (0x1000 + 400, 3, 7));
    assert_eq!((s.s.pointers[0], s.s.pointers[4]), (3, 2));
    assert_eq!(s.s.st & (L | OV), 0, "MAC clears L/OV (model choice)");
    run(&mut s, 1);
    assert_eq!((s.s.a, s.s.x, s.s.y), (0x1000 + 400 - 42, 5, 0xfffe));
    run(&mut s, 1);
    assert_eq!((s.s.a, s.s.st & (N | Z)), (0, Z));
    assert_eq!(
        (s.s.x, s.s.y),
        (0x1111, 0x2222),
        "MLD loads with pointers at 4/3"
    );
    s.s.x = 5;
    s.s.y = 0xfffe;
    run(&mut s, 1);
    assert_eq!(s.s.a, 0xffff_ffec);
    // MPYS to a negative result sets N.
    let irom = image(&[0x3700]);
    let mut s = boot(&irom, &[], Config::BASELINE);
    s.s.x = 1;
    s.s.y = 1;
    run(&mut s, 1);
    assert_eq!((s.s.a, s.s.st & (N | Z)), (0xffff_fffe, N));
}

#[test]
fn u0190_bit8_clear_mac_forms_are_unresolved() {
    for op in [0x3600, 0x9600, 0xb600] {
        let irom = image(&[op]);
        let mut s = boot(&irom, &[], Config::BASELINE);
        assert_eq!(exec(&mut s).0, Event::Unresolved(op));
    }
}

// ---------------------------------------------------------------------------
// Conditions, MOD and MOD F
// ---------------------------------------------------------------------------

fn branch_taken(config: Config, opcode: u16, st: u16, inputs: u8) -> Option<bool> {
    let irom = image(&[opcode, 0xfc20]);
    let mut s = boot(&irom, &[], config);
    s.s.st = st;
    s.set_user_inputs(inputs);
    match exec(&mut s).0 {
        Event::Instruction { .. } => Some(s.s.pc == 0xfc20),
        Event::Unresolved(_) => {
            assert_eq!(s.s.pc, 0xfc02, "extension word consumed");
            None
        }
        e => panic!("{e:?}"),
    }
}

#[test]
fn conditions_selector_table() {
    let b = Config::BASELINE;
    assert_eq!(branch_taken(b, bra(0, 0), 0, 0), Some(true));
    for f in [0, 1] {
        assert_eq!(
            branch_taken(b, bra(f, 1), 0xf000, 3),
            Some(false),
            "sel 1 F={f}"
        );
        assert_eq!(branch_taken(b, bra(f, 1), 0, 0), Some(false), "sel 1 F={f}");
    }
    // 2/3: USR0/USR1 input pins, not ST5/ST6.
    for (sel, pin) in [(2, 1_u8), (3, 2)] {
        assert_eq!(branch_taken(b, bra(1, sel), 0, pin), Some(true));
        assert_eq!(branch_taken(b, bra(0, sel), 0, pin), Some(false));
        assert_eq!(branch_taken(b, bra(1, sel), 0x0060, 0), Some(false));
        assert_eq!(branch_taken(b, bra(0, sel), 0x0060, 0), Some(true));
    }
    for (sel, flag) in [(4, L), (5, Z), (6, OV), (7, N)] {
        let others = (L | Z | OV | N) & !flag;
        assert_eq!(branch_taken(b, bra(1, sel), flag, 0), Some(true));
        assert_eq!(branch_taken(b, bra(1, sel), others, 3), Some(false));
        assert_eq!(branch_taken(b, bra(0, sel), others, 3), Some(true));
        assert_eq!(branch_taken(b, bra(0, sel), flag, 0), Some(false));
    }
    for sel in 8..16 {
        for f in [0, 1] {
            assert_eq!(branch_taken(b, bra(f, sel), 0, 0), None, "sel {sel:x}");
        }
    }
}

#[test]
fn u0191_condition_zero_with_f1_follows_config() {
    for (condition_zero, expect) in [
        (ConditionZero::Always, Some(true)),
        (ConditionZero::Never, Some(false)),
        (ConditionZero::Unresolved, None),
    ] {
        let config = Config {
            condition_zero,
            ..Config::BASELINE
        };
        assert_eq!(branch_taken(config, bra(1, 0), 0, 0), expect);
    }
    // Baseline follows HF's tentative hardware reading and F: always.
    assert_eq!(branch_taken(Config::BASELINE, bra(1, 0), 0, 0), Some(true));
}

#[test]
fn branch_call_pushes_pc_after_extension_only_when_taken() {
    let irom = image(&[call(1, 5), 0xfc10, call(0, 5), 0xfc20]);
    let mut s = boot(&irom, &[], Config::BASELINE);
    s.s.st = 0; // Z clear
    run(&mut s, 1);
    assert_eq!((s.s.pc, s.s.depth), (0xfc02, 0));
    run(&mut s, 1);
    assert_eq!((s.s.pc, s.s.depth, s.s.stack[0]), (0xfc20, 1, 0xfc04));
}

#[test]
fn mod_operations_and_false_condition() {
    for (op, a, result, nz) in [
        (2, 0x8000_0003_u32, 0xc000_0001_u32, N),
        (2, 0x0000_0001, 0x0000_0000, Z),
        (3, 0x8000_0001, 0x0000_0002, 0),
        (3, 0x8000_0000, 0x0000_0000, Z),
        (3, 0x4000_0000, 0x8000_0000, N),
        (6, 0x0000_0001, 0xffff_ffff, N),
        (6, 0x8000_0000, 0x8000_0000, N),
        (6, 0x0000_0000, 0x0000_0000, Z),
        (7, 0xffff_fffb, 0x0000_0005, 0),
        (7, 0x8000_0000, 0x8000_0000, N),
        (7, 0x0001_0000, 0x0001_0000, 0),
    ] {
        let irom = image(&[modc(0, 0, op), modc(1, 5, op)]);
        let mut s = boot(&irom, &[], Config::BASELINE);
        s.s.a = a;
        s.s.st = Z | N; // stale flags
        run(&mut s, 1);
        assert_eq!((s.s.a, s.s.st & (N | Z)), (result, nz), "op {op} {a:08x}");
        // Condition Z = 1 is now false unless the result was zero.
        let st = s.s.st;
        run(&mut s, 1);
        if nz & Z == 0 {
            assert_eq!((s.s.a, s.s.st), (result, st), "false condition: no change");
        }
    }
}

#[test]
fn u0190_unimplemented_mod_operations_are_unresolved() {
    for op in [0, 1, 4, 5, 8, 0xa, 0xf] {
        let irom = image(&[modc(0, 0, op)]);
        let mut s = boot(&irom, &[], Config::BASELINE);
        s.s.a = 0x1234_5678;
        assert_eq!(exec(&mut s).0, Event::Unresolved(modc(0, 0, op)));
        assert_eq!(s.s.a, 0x1234_5678);
    }
}

#[test]
fn mod_f_flag_actions() {
    for (low, mask, set) in [
        (2, L, false),
        (3, L, true),
        (4, IE, false),
        (5, IE, true),
        (8, OP, false),
        (9, OP, true),
        (0xe, L | IE | OP, false),
        (0xf, L | IE | OP, true),
    ] {
        for initial in [0, L | IE | OP | N | Z | OV | 7] {
            let irom = image(&[0x9400 | low]);
            let mut s = boot(&irom, &[], Config::BASELINE);
            s.s.st = initial;
            run(&mut s, 1);
            let expect = if set { initial | mask } else { initial & !mask };
            assert_eq!(s.s.st, expect, "{low:x} from {initial:04x}");
        }
    }
    for low in [0, 1, 6, 7, 0xa, 0xb, 0xc, 0xd, 0x12, 0x83] {
        let irom = image(&[0x9400 | low]);
        let mut s = boot(&irom, &[], Config::BASELINE);
        assert_eq!(exec(&mut s).0, Event::Unresolved(0x9400 | low), "{low:x}");
    }
}

// ---------------------------------------------------------------------------
// Gate array ports
// ---------------------------------------------------------------------------

/// Does `port` act as a programmable DRAM port for this ST and direction?
fn port_is_memory(config: Config, st: u16, port: u16, write: bool) -> bool {
    let irom = blank();
    let mut s = boot(&irom, &[], config);
    s.s.st = st;
    s.s.status = 0x1111;
    s.s.xst = 0x2222;
    s.s.a = 0x3333_4444;
    assert!(s.dram.set16w(0x100, 0xc0de));
    let reg = PM0 + port;
    if write {
        prog(
            &mut s,
            &[
                ldi(PMC),
                0x0100,
                ldi(PMC),
                0x0018,
                ld(reg, 0),
                ldi(X),
                0xbeef,
                ld(reg, X),
            ],
        );
        run(&mut s, 5);
        dram(&s, 0x100) == 0xbeef
    } else {
        prog(
            &mut s,
            &[ldi(PMC), 0x0100, ldi(PMC), 0x0018, ld(0, reg), ld(X, reg)],
        );
        run(&mut s, 4);
        s.s.x == 0xc0de
    }
}

#[test]
fn u0192_ext_pin_matrix_split_baseline_and_either_pin_option() {
    for st in [0, 0x20, 0x40, 0x60] {
        let st5 = st & 0x20 != 0;
        let st6 = st & 0x40 != 0;
        let any = st != 0;
        for write in [false, true] {
            let baseline = [st5, st5 || (!write && !any), st6, st6, true, write && st5];
            let either = [any, any || !write, any, any, true, write && st5];
            for port in 0..6 {
                assert_eq!(
                    port_is_memory(Config::BASELINE, st, port, write),
                    baseline[usize::from(port)],
                    "baseline st {st:02x} EXT{port} write {write}"
                );
                let either_config = Config {
                    either_pm_pin: true,
                    ..Config::BASELINE
                };
                assert_eq!(
                    port_is_memory(either_config, st, port, write),
                    either[usize::from(port)],
                    "either st {st:02x} EXT{port} write {write}"
                );
            }
        }
    }
}

#[test]
fn mailbox_pm0_status_and_xst_between_dsp_and_host() {
    let irom = blank();
    let mut s = boot(&irom, &[], Config::BASELINE);
    // Host command: sets bit 1. XST read by DSP keeps both flags.
    assert!(host_write(&mut s, 0xa1_5000, Size::Word, 0x1234));
    assert_eq!(s.s.status & 3, 2);
    prog(
        &mut s,
        &[ld(X, XST), ld(Y, PM0), ld(A, PM0), ldi(XST), 0x5678],
    );
    run(&mut s, 1);
    assert_eq!((s.s.x, s.s.status & 3), (0x1234, 2));
    run(&mut s, 1);
    assert_eq!(
        (s.s.y & 3, s.s.status & 3),
        (2, 0),
        "read returns pre-clear status"
    );
    run(&mut s, 1);
    assert_eq!((s.s.a >> 16) & 3, 0);
    run(&mut s, 1);
    assert_eq!(
        (s.s.xst, s.s.status & 3),
        (0x5678, 1),
        "DSP write sets bit 0"
    );
    // Host XST reads at both aliases preserve flags; peek has no effect.
    assert_eq!(host_read(&mut s, 0xa1_5000).1, 0x5678);
    assert_eq!(host_read(&mut s, 0xa1_5002).1, 0x5678);
    let peek = s.host_peek(&req(0xa1_5004, CycleKind::Read, Size::Word, 0));
    assert_eq!((peek.data & 1, s.s.status & 1), (1, 1));
    assert_eq!(host_read(&mut s, 0xa1_5004).1 & 1, 1);
    assert_eq!(s.s.status & 1, 0, "status read clears bit 0");
    // Second alias $A15002 is the same command latch.
    assert!(host_write(&mut s, 0xa1_5002, Size::Word, 0x9abc));
    assert_eq!((s.s.xst, s.s.status & 2), (0x9abc, 2));
    // PM0 in memory mode is an external read, without the mailbox clear.
    s.s.st = 0x0020;
    prog(&mut s, &[ld(X, PM0)]);
    run(&mut s, 1);
    assert_eq!(s.s.status & 2, 2);
}

#[test]
fn u0193_zero_command_sets_flag_and_byte_status_reads_clear() {
    let irom = blank();
    let mut s = boot(&irom, &[], Config::BASELINE);
    assert!(host_write(&mut s, 0xa1_5000, Size::Word, 0));
    assert_eq!(s.s.status & 2, 2);
    for addr in [0xa1_5004, 0xa1_5005] {
        s.s.status = 3;
        let r = s.host_effect(&req(addr, CycleKind::Read, Size::Byte, 0));
        assert_eq!((r.mask, s.s.status), (0xff, 2), "{addr:x}");
    }
    // Byte writes to the command latch merge one lane.
    s.s.xst = 0x1122;
    assert!(host_write(&mut s, 0xa1_5001, Size::Byte, 0x00ab));
    assert_eq!(s.s.xst, 0x11ab);
    assert!(host_write(&mut s, 0xa1_5002, Size::Byte, 0x00cd));
    assert_eq!(s.s.xst, 0xcdab);
}

#[test]
fn u0196_raw_ext0_write_replaces_status_latch() {
    let irom = blank();
    let mut s = boot(&irom, &[], Config::BASELINE);
    s.s.status = 3;
    prog(&mut s, &[ldi(PM0), 0xfc00]);
    run(&mut s, 1);
    assert_eq!(s.s.status, 0xfc00);
}

// ---------------------------------------------------------------------------
// PMC sequence, mode word and external decode
// ---------------------------------------------------------------------------

#[test]
fn pmc_programs_independent_read_and_write_descriptors_and_publishes_cursor() {
    let irom = blank();
    let mut s = boot(&irom, &[], Config::BASELINE);
    for i in 0..8 {
        assert!(s.dram.set16w(0x200 + i, 0xa000 + i as u16));
    }
    assert!(s.dram.set16w(0x300, 0x1111));
    prog(
        &mut s,
        &[
            ldi(PMC),
            0x0200,
            ldi(PMC),
            0x0818,
            ld(0, PM4), // arm read descriptor
            ldi(PMC),
            0x0300,
            ldi(PMC),
            0x0818,
            ld(PM4, 0), // arm write descriptor: does not store $FFFF
            ld(X, PM4),
            ld(Y, PM4),
            ld(PM4, X),
            ld(PM4, Y),
            ld(A, PMC),
            ld(X, PMC),
        ],
    );
    run(&mut s, 6);
    assert_eq!(dram(&s, 0x300), 0x1111);
    run(&mut s, 2);
    assert_eq!((s.s.x, s.s.y), (0xa000, 0xa001));
    run(&mut s, 2);
    assert_eq!((dram(&s, 0x300), dram(&s, 0x301)), (0xa000, 0xa001));
    run(&mut s, 2);
    assert_eq!((s.s.a >> 16) as u16, 0x0302, "PMC publishes last cursor");
    assert_eq!(s.s.x, 0x3020, "mode-phase read is the rotated address");
}

#[test]
fn u0192_pmc_mode_phase_readback_permutations() {
    for (readback, unequal) in [
        (PmcReadback::RotateWord, 0x2341),
        (PmcReadback::DuplicateMiddleNibble, 0x2343),
        (PmcReadback::SwapByteNibbles, 0x2143),
    ] {
        for (address, expect) in [(0x1234, unequal), (0xabab, 0xbaba)] {
            let irom = image(&[ldi(PMC), address, ld(0, AL), ld(X, PMC), ld(Y, PMC)]);
            let mut s = boot(
                &irom,
                &[],
                Config {
                    pmc_readback: readback,
                    ..Config::BASELINE
                },
            );
            run(&mut s, 4);
            assert_eq!((s.s.x, s.s.y), (address, expect), "{readback:?}");
        }
    }
    // Baseline: T's 4-bit rotation (agrees with J).
    assert_eq!(Config::BASELINE.pmc_readback, PmcReadback::RotateWord);
}

#[test]
fn u0192_non_blind_access_on_armed_pmc_consumes_without_programming() {
    let irom = blank();
    let mut s = boot(&irom, &[], Config::BASELINE);
    assert!(s.dram.set16w(0x10, 0x0010));
    assert!(s.dram.set16w(0x20, 0x0020));
    prog(
        &mut s,
        &[
            ldi(PMC),
            0x0010,
            ldi(PMC),
            0x0018,
            ld(0, PM4),
            ldi(PMC),
            0x0020,
            ldi(PMC),
            0x0018,
            ld(X, PM4),
            ld(Y, PM4),
        ],
    );
    run(&mut s, 6);
    assert_eq!(s.s.x, 0x0010, "old descriptor used");
    assert_eq!(s.s.pmc.phase, PmcPhase::Address);
    run(&mut s, 1);
    assert_eq!(s.s.y, 0x0010);
}

/// Program a write descriptor on PM4 at `address`/`mode`, then write
/// 1, 2, …, `count`. Returns the DRAM image.
fn pm4_writes(config: Config, address: u16, mode: u16, count: u16) -> Vec<(usize, u16)> {
    let irom = blank();
    let mut s = boot(&irom, &[], config);
    let mut code = vec![ldi(PMC), address, ldi(PMC), mode, ld(PM4, 0)];
    for v in 1..=count {
        code.extend([ldi(PM4), v]);
    }
    prog(&mut s, &code);
    run(&mut s, 3 + usize::from(count));
    (0..0x1_0000)
        .map(|i| (i, dram(&s, i)))
        .filter(|(_, v)| *v != 0)
        .collect()
}

#[test]
fn mode_word_ordinary_steps_and_direction() {
    for sel in 0..8_u16 {
        let step: i32 = [0, 1, 2, 4, 8, 16, 32, 128][usize::from(sel)];
        for decrement in [false, true] {
            let mode = (u16::from(decrement) << 15) | (sel << 11) | 0x0018;
            let out = pm4_writes(Config::BASELINE, 0x4000, mode, 3);
            let mut expect: Vec<(usize, u16)> = if step == 0 {
                vec![(0x4000, 3)]
            } else {
                (0..3_i32)
                    .map(|k| {
                        let off = if decrement { -(k * step) } else { k * step };
                        ((0x4000 + off) as usize, k as u16 + 1)
                    })
                    .collect()
            };
            expect.sort_unstable();
            assert_eq!(out, expect, "sel {sel} dec {decrement}");
        }
    }
}

#[test]
fn mode_word_raster_steps_both_directions() {
    // Positive from an even offset: +1, +31, +1, +31.
    let out = pm4_writes(Config::BASELINE, 0x0040, 0x4018, 4);
    assert_eq!(out, [(0x40, 1), (0x41, 2), (0x60, 3), (0x61, 4)]);
    // HE's negative example: $0099 → $0098 → $0079.
    let out = pm4_writes(Config::BASELINE, 0x0099, 0xc018, 3);
    assert_eq!(out, [(0x79, 3), (0x98, 2), (0x99, 1)]);
}

#[test]
fn u0192_raster_takes_precedence_and_applies_to_dram_writes_only() {
    // Raster with a nonzero ordinary step: raster wins.
    let out = pm4_writes(Config::BASELINE, 0x0040, 0x5018, 3);
    assert_eq!(out, [(0x40, 1), (0x41, 2), (0x60, 3)]);
    // Reads with raster bit: ordinary step (baseline), raster when configured.
    for pm_raster_reads in [false, true] {
        let irom = blank();
        let mut s = boot(
            &irom,
            &[],
            Config {
                pm_raster_reads,
                ..Config::BASELINE
            },
        );
        for i in 0..0x100 {
            assert!(s.dram.set16w(i, i as u16));
        }
        prog(
            &mut s,
            &[
                ldi(PMC),
                0x0041,
                ldi(PMC),
                0x4818,
                ld(0, PM4),
                ld(X, PM4),
                ld(Y, PM4),
            ],
        );
        run(&mut s, 5);
        let expect = if pm_raster_reads { 0x0060 } else { 0x0042 };
        assert_eq!(
            (s.s.x, s.s.y),
            (0x0041, expect),
            "raster reads {pm_raster_reads}"
        );
    }
}

#[test]
fn mode_word_overwrite_merges_nibbles_on_writes_only() {
    let irom = blank();
    let mut s = boot(&irom, &[], Config::BASELINE);
    assert!(s.dram.set16w(0x500, 0xa1bc));
    assert!(s.dram.set16w(0x600, 0x0f0f));
    prog(
        &mut s,
        &[
            ldi(PMC),
            0x0500,
            ldi(PMC),
            0x0418,
            ld(PM4, 0),
            ldi(PM4),
            0x2030,
            ldi(PMC),
            0x0600,
            ldi(PMC),
            0x0418,
            ld(0, PM4),
            ld(X, PM4),
        ],
    );
    run(&mut s, 8);
    assert_eq!(dram(&s, 0x500), 0x213c);
    assert_eq!(s.s.x, 0x0f0f);
}

#[test]
fn mode_word_bits_9_5_block_reprogramming() {
    for bit in 5..10 {
        let irom = blank();
        let mut s = boot(&irom, &[], Config::BASELINE);
        prog(
            &mut s,
            &[
                ldi(PMC),
                0x0600,
                ldi(PMC),
                0x0818,
                ld(PM4, 0),
                ldi(PMC),
                0x0700,
                ldi(PMC),
                0x0818 | (1 << bit),
                ld(PM4, 0),
                ldi(PM4),
                0x7777,
            ],
        );
        run(&mut s, 7);
        assert_eq!((dram(&s, 0x600), dram(&s, 0x700)), (0x7777, 0), "bit {bit}");
    }
}

#[test]
fn external_decode_rom_dram_iram_and_unmapped() {
    let mut rom = vec![0; 0x2_0000];
    for i in 0..0x10 {
        put(&mut rom, 0x8000 + i, 0x9000 + i as u16);
    }
    let irom = blank();
    let mut s = boot(&irom, &rom, Config::BASELINE);
    let mut requests = Vec::new();
    prog(
        &mut s,
        &[
            // ROM read, canonical mode $0800: increments by one.
            ldi(PMC),
            0x8000,
            ldi(PMC),
            0x0800,
            ld(0, PM4),
            ld(X, PM4),
            ld(Y, PM4),
            // ROM write: no array effect, request is a ROM write.
            ldi(PMC),
            0x8000,
            ldi(PMC),
            0x0800,
            ld(PM4, 0),
            ldi(PM4),
            0x1234,
            // IRAM write through mode $081C at $1C8000 + $200.
            ldi(PMC),
            0x8200,
            ldi(PMC),
            0x081c,
            ld(PM4, 0),
            ldi(PM4),
            0x0abc,
            ldi(PM4),
            0x0def,
            // Unmapped external $100000: reads $FFFF.
            ldi(PMC),
            0x0000,
            ldi(PMC),
            0x0010,
            ld(0, PM4),
            ld(A, PM4),
        ],
    );
    for _ in 0..18 {
        let (event, ()) = loop {
            match s.clock(u64::MAX, |r| {
                requests.push((r.resource, r.kind, r.word, r.data));
                true
            }) {
                Event::Running => {}
                e => break (e, ()),
            }
        };
        assert!(matches!(event, Event::Instruction { .. }), "{event:?}");
    }
    assert_eq!((s.s.x, s.s.y), (0x9000, 0x9001));
    assert_eq!((iram(&s, 0x200), iram(&s, 0x201)), (0x0abc, 0x0def));
    assert_eq!((s.s.a >> 16) as u16, 0xffff);
    assert_eq!(word(&rom, 0x8000), 0x9000);
    assert!(requests.contains(&(Resource::Rom, CycleKind::Write, 0x8000, 0x1234)));
    assert!(
        !requests
            .iter()
            .any(|r| r.2 >= 0x1c_8000 || (0x10_0000..0x18_0000).contains(&r.2)),
        "internal IRAM and unmapped accesses post no ROM/DRAM request"
    );
}

#[test]
fn u0192_pm_iram_reads_and_cursor_wrap_models() {
    for pm_iram_reads in [true, false] {
        let irom = blank();
        let mut s = boot(
            &irom,
            &[],
            Config {
                pm_iram_reads,
                ..Config::BASELINE
            },
        );
        assert!(s.iram.set16w(0x20, 0x4321));
        prog(
            &mut s,
            &[ldi(PMC), 0x8020, ldi(PMC), 0x001c, ld(0, PM4), ld(X, PM4)],
        );
        run(&mut s, 4);
        assert_eq!(s.s.x, if pm_iram_reads { 0x4321 } else { 0xffff });
    }
    // A 21-bit cursor wraps $1FFFFF → $000000 (baseline); F keeps bit 20.
    for (preserve, after) in [(false, 0x00_0000_u32), (true, 0x10_0000)] {
        let irom = blank();
        let mut s = boot(
            &irom,
            &[],
            Config {
                preserve_pm_bus_bit: preserve,
                ..Config::BASELINE
            },
        );
        prog(
            &mut s,
            &[ldi(PMC), 0xffff, ldi(PMC), 0x081f, ld(0, PM4), ld(X, PM4)],
        );
        run(&mut s, 4);
        assert_eq!(s.s.reads[4].cursor, after, "preserve {preserve}");
    }
}

#[test]
fn u0192_custom_step_seven_is_128_or_programmed_displacement() {
    let out = pm4_writes(Config::BASELINE, 0x1000, 0x3818, 2);
    assert_eq!(out, [(0x1000, 1), (0x1080, 2)]);
    // T: assign the port, write the displacement to PMC, blind AL read.
    let irom = blank();
    let mut s = boot(
        &irom,
        &[],
        Config {
            custom_step: true,
            ..Config::BASELINE
        },
    );
    prog(
        &mut s,
        &[
            ldi(PMC),
            0x1000,
            ldi(PMC),
            0x3818,
            ld(PM4, 0),
            ldi(PMC),
            0x0005,
            ld(0, AL),
            ldi(PM4),
            1,
            ldi(PM4),
            2,
        ],
    );
    run(&mut s, 7);
    assert_eq!((dram(&s, 0x1000), dram(&s, 0x1005)), (1, 2));
}

// ---------------------------------------------------------------------------
// Reset, interrupts and a synthetic boot routine
// ---------------------------------------------------------------------------

/// An independently written boot routine following the spec's ordered
/// steps (header marker, flag check, raw EXT0 write, discard, entry).
fn synthetic_boot() -> [u8; IROM_BYTES] {
    let fail = 0xfc1b;
    image(&[
        ldi(ST),
        0x0000,
        ldi(PMC),
        0x00e4, // byte $1C8
        ldi(PMC),
        0x0800,
        ld(0, PM4),
        ld(A, PM4),
        0x6800,
        0x5356, // CMP A,#'SV'
        bra(0, 5),
        fail, // Z = 0 → fail
        ld(X, PM4),
        ld(A, X),
        0xa800,
        0x03fe,
        bra(0, 5),
        fail,
        ld(A, X),
        0xa800,
        0x1c00,
        0xc800,
        0xe000,
        ld(PM0, A), // raw EXT0
        ld(X, PM4), // $1CC, discarded
        ld(A, PM4), // $1CE entry word address
        ld(PC, A),
        bra(0, 0), // fail: loop
        fail,
    ])
}

fn header_rom(marker: u16, flags: u16) -> Vec<u8> {
    let mut rom = vec![0; 0x1000];
    put(&mut rom, 0xe4, marker);
    put(&mut rom, 0xe5, flags);
    put(&mut rom, 0xe6, 0xffff);
    put(&mut rom, 0xe7, 0x0400);
    put(&mut rom, 0x400, ld(Y, 0));
    rom
}

#[test]
fn reset_runs_supplied_irom_boot_checks_from_the_vector() {
    let irom = synthetic_boot();
    for (marker, flags, enters) in [
        (0x5356, 0x0001, true),
        (0x5356, 0x1c00, true),
        (0x5357, 0x0000, false),
        (0x5356, 0x0002, false),
        (0x5356, 0x0200, false),
    ] {
        let rom = header_rom(marker, flags);
        let mut s = boot(&irom, &rom, Config::BASELINE);
        let mut entered = false;
        for _ in 0..40 {
            run(&mut s, 1);
            if s.s.pc == 0x0400 {
                entered = true;
                break;
            }
        }
        assert_eq!(entered, enters, "{marker:04x} {flags:04x}");
        if enters {
            assert_eq!(s.s.status, 0xe000 | (flags & 0x1c00), "raw EXT0 write");
            run(&mut s, 1);
            assert_eq!(s.s.y, 0xffff, "executes cartridge code at $0400");
        } else {
            assert_eq!(s.s.pc & 0xfff0, 0xfc10, "stays in failure loop");
        }
    }
}

// ---------------------------------------------------------------------------
// Boot result without an IROM image (HACK-0010; boot header and note 5)
// ---------------------------------------------------------------------------

/// `LD PC,#$FC04` in each of the three stubs at $03FA, $03FC and $03FE.
const STUBS: [u16; 6] = [0x0860, 0xfc04, 0x0860, 0xfc04, 0x0860, 0xfc04];

fn stubs(s: &Svp<'_>) -> [u16; 6] {
    core::array::from_fn(|i| iram(s, 0x3fa + i))
}

fn without_irom(rom: Vec<u8>) -> Svp<'static> {
    Svp::without_irom(Config::BASELINE, rom, *b"R3h ", 0)
}

/// One edge that must not reach the cartridge bus or the missing library.
fn internal_edge(s: &mut Svp<'_>) -> Event {
    let event = s.clock(u64::MAX, |_| unreachable!("internal access"));
    assert!(!matches!(event, Event::MissingIrom { .. }), "{event:?}");
    Svp::validate(&s.s, s.config()).unwrap();
    event
}

fn exec_internal(s: &mut Svp<'_>) -> (Event, u64) {
    let mut clocks = 0;
    loop {
        clocks += 1;
        match internal_edge(s) {
            Event::Running => {}
            event => return (event, clocks),
        }
    }
}

/// Recognizable values for all that the boot result sets or preserves.
fn dirty(s: &mut Svp<'_>) {
    s.s.x = 0x1111;
    s.s.y = 0x2222;
    s.s.a = 0x3333_4444;
    s.s.st = N | IE | 0x0063;
    s.s.pointers = [0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17];
    s.s.stack = [1, 2, 3, 4, 5, 6];
    s.s.depth = 3;
    s.s.pending = 5;
    s.s.inputs = 2;
    s.s.status = 3;
    s.s.xst = 0x5555;
    s.s.halt_word = 0x6666;
    s.s.dma_word = 0x7777;
    s.s.reads[2].cursor = 0x18_1234;
    s.s.writes[1].cursor = 0x18_4321;
    s.s.pmc = Pmc {
        phase: PmcPhase::Armed,
        address: 0x8888,
        mode: 0x9999,
        displacement: -3,
    };
    assert!(s.data.set16w(0x1ff, 0xaaaa));
    assert!(s.iram.set16w(0x3f9, 0xbbbb));
    assert!(s.dram.set16w(9, 0xcccc));
}

fn check_common_boot(s: &Svp<'_>, read_cursor: u16) {
    assert_eq!((s.s.st, s.s.a, stubs(s)), (0, 0, STUBS));
    // PM4 mode word $081C without its address bits; three stubs from
    // $1C83FA end at $1C8400.
    assert_eq!(
        s.s.writes[4],
        Descriptor {
            cursor: 0x1c_8400,
            mode: 0x0800
        }
    );
    assert_eq!(
        s.s.reads[4],
        Descriptor {
            cursor: u32::from(read_cursor),
            mode: 0x0800
        }
    );
    assert_eq!(
        s.s.pmc,
        Pmc {
            phase: PmcPhase::Address,
            address: read_cursor,
            mode: 0x0800,
            displacement: -3
        }
    );
    assert_eq!((s.s.pointers[3], s.s.pointers[7]), (0x13, 0x17));
    assert_eq!((s.s.stack, s.s.depth), ([1, 2, 3, 4, 5, 6], 3));
    assert_eq!((s.s.pending, s.s.inputs), (5, 2));
    assert_eq!(
        (s.s.xst, s.s.halt_word, s.s.halted, s.s.dma_word),
        (0x5555, 0x6666, false, 0x7777)
    );
    assert_eq!(
        (s.s.reads[2].cursor, s.s.writes[1].cursor),
        (0x18_1234, 0x18_4321)
    );
    assert_eq!(
        (ram(s, 0x1ff), iram(s, 0x3f9), dram(s, 9)),
        (0xaaaa, 0xbbbb, 0xcccc)
    );
}

#[test]
fn u0197_boot_without_irom_accepts_the_header_in_one_internal_edge() {
    for (flags, entry, status) in [
        (0x0000, 0x0400, 0xe000),
        (0x0001, 0x0480, 0xe000),
        (0x1c00, 0x0400, 0xfc00),
        (0x0401, 0x0010, 0xe400),
        (0xe001, 0xffff, 0xe000), // Bits 15:13 are not copied.
    ] {
        let mut rom = header_rom(0x5356, flags);
        put(&mut rom, 0xe7, entry);
        let mut s = without_irom(rom);
        dirty(&mut s);
        assert_eq!(internal_edge(&mut s), Event::Reset);
        assert_eq!(s.next_edge().edge, 2 * DSP_TICKS);
        check_common_boot(&s, 0x00e8);
        assert_eq!((s.s.pc, s.s.status), (entry, status), "{flags:04x}");
        assert_eq!((s.s.x, s.s.y), (0, 0));
        assert_eq!(s.s.pointers, [0, 0, 0, 0x13, 0, 0, 0xfc, 0x17]);
    }
    // Execution then starts at the header entry.
    let mut s = without_irom(header_rom(0x5356, 0));
    assert_eq!(internal_edge(&mut s), Event::Reset);
    run(&mut s, 1);
    assert_eq!((s.s.y, s.s.pc), (0xffff, 0x0401));
}

#[test]
fn u0197_boot_without_irom_spins_internally_on_a_rejected_header() {
    let short = |words: usize| {
        let mut rom = header_rom(0x5356, 0);
        rom.truncate(words * 2);
        rom
    };
    for (rom, read_cursor) in [
        (header_rom(0x5357, 0), 0x00e5),
        (header_rom(0x5356, 0x0002), 0x00e6),
        (header_rom(0x5356, 0x0200), 0x00e6),
        (header_rom(0x5356, 0x1c02), 0x00e6),
        (Vec::new(), 0x00e5), // Reads past the image return $FFFF.
        (short(0xe5), 0x00e6),
    ] {
        let mut s = without_irom(rom);
        dirty(&mut s);
        assert_eq!(internal_edge(&mut s), Event::Reset);
        check_common_boot(&s, read_cursor);
        assert_eq!((s.s.pc, s.s.status), (0xfc00, 0));
        for _ in 0..20 {
            // LD PC,#$FC00: opcode, extension and PC-write slots.
            for (event, pc) in [
                (Event::Running, 0xfc01),
                (Event::Running, 0xfc00),
                (
                    Event::Instruction {
                        opcode: 0x0860,
                        slots: 3,
                    },
                    0xfc00,
                ),
            ] {
                assert_eq!((internal_edge(&mut s), s.s.pc), (event, pc));
            }
        }
        check_common_boot(&s, read_cursor);
        assert_eq!((s.s.status, s.s.x, s.s.y), (0, 0x1111, 0x2222));
        assert_eq!(
            s.s.pointers,
            [0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17]
        );
    }
}

#[test]
fn u0197_default_interrupts_without_irom_return_with_ie_set() {
    let mut s = without_irom(header_rom(0x5356, 0));
    assert_eq!(internal_edge(&mut s), Event::Reset);
    s.s.pc = 0x0010; // IRAM NOPs
    s.s.st = IE;
    for line in 0..3_u8 {
        s.interrupt(1 << line);
        assert_eq!(exec_internal(&mut s), (Event::Interrupt(line), 1));
        assert_eq!(
            (s.s.pc, s.s.st, s.s.depth, s.s.stack[0]),
            (0x03fa + 2 * u16::from(line), 0, 1, 0x0010)
        );
        // Stub, NOP, NOP, set IE, RET.
        for (opcode, slots, pc, st) in [
            (0x0860, 3, 0xfc04, 0),
            (0x0000, 1, 0xfc05, 0),
            (0x0000, 1, 0xfc06, 0),
            (0x9405, 1, 0xfc07, IE),
            (0x0065, 2, 0x0010, IE),
        ] {
            assert_eq!(
                exec_internal(&mut s),
                (Event::Instruction { opcode, slots }, u64::from(slots))
            );
            assert_eq!((s.s.pc, s.s.st), (pc, st));
        }
        assert_eq!((s.s.depth, s.s.pending), (0, 0));
    }
}

#[test]
fn u0197_boot_words_are_internal_program_data() {
    let mut s = without_irom(header_rom(0x5356, 0));
    assert_eq!(internal_edge(&mut s), Event::Reset);
    for (address, value) in [
        (0xfc00, 0x0860),
        (0xfc01, 0xfc00),
        (0xfc04, 0x0000),
        (0xfc05, 0x0000),
        (0xfc06, 0x9405),
        (0xfc07, 0x0065),
        (0xfffc, 0xfc08),
        (0xfffd, 0x03fa),
        (0xfffe, 0x03fc),
        (0xffff, 0x03fe),
    ] {
        prog(&mut s, &[0x4a10]); // LD X,program[AH]
        s.s.a = address << 16;
        s.s.x = 0x5555;
        let expected = Event::Instruction {
            opcode: 0x4a10,
            slots: 3,
        };
        assert_eq!(exec_internal(&mut s), (expected, 3), "{address:04x}");
        assert_eq!(s.s.x, value, "{address:04x}");
    }
}

#[test]
fn u0197_other_missing_irom_words_still_need_the_overlay() {
    for address in [0xfc02, 0xfc03, 0xfc08, 0xfc10, 0xfffb_u16] {
        let mut rom = header_rom(0x5356, 0);
        rom.resize(0x2_0000, 0); // NOP at every overlay word
        let mut s = without_irom(rom);
        assert_eq!(internal_edge(&mut s), Event::Reset);
        s.s.pc = address;
        // Five external fetch clocks; the last needs the word.
        for _ in 0..4 {
            assert_eq!(s.clock(u64::MAX, |_| true), Event::Running);
        }
        let at = s.next_edge();
        let missing = Event::MissingIrom {
            address,
            kind: CycleKind::Fetch,
        };
        for _ in 0..2 {
            assert_eq!(s.clock(u64::MAX, |_| true), missing);
            assert_eq!((s.next_edge(), s.s.pc), (at, address));
        }
        let mut requests = Vec::new();
        let event = s.clock_with_irom_overlay(u64::MAX, true, |request| {
            requests.push(request);
            true
        });
        assert_eq!(
            event,
            Event::Instruction {
                opcode: 0,
                slots: 1
            }
        );
        assert_eq!(
            requests,
            [Request {
                resource: Resource::RomOverlay,
                kind: CycleKind::Fetch,
                word: u32::from(address),
                data: 0,
                at,
            }]
        );
    }
}

#[test]
fn u0197_warm_reset_without_irom_restores_overwritten_stubs() {
    for retain_on_reset in [true, false] {
        let config = Config {
            retain_on_reset,
            ..Config::BASELINE
        };
        let rom = header_rom(0x5356, 0x0400);
        let mut s = Svp::without_irom(config, rom, *b"R3h ", 0);
        assert_eq!(internal_edge(&mut s), Event::Reset);
        for i in 0x3f9..0x400 {
            assert!(s.iram.set16w(i, 0xaaaa));
        }
        assert!(s.data.set16w(3, 0xbbbb));
        s.s.status = 1;
        s.s.pc = 0x0010;
        s.s.st = IE;
        s.reset();
        assert_eq!(internal_edge(&mut s), Event::Reset);
        assert_eq!(stubs(&s), STUBS);
        assert_eq!((s.s.pc, s.s.st, s.s.status), (0x0400, 0, 0xe400));
        assert_eq!(
            (iram(&s, 0x3f9), ram(&s, 3)),
            if retain_on_reset {
                (0xaaaa, 0xbbbb)
            } else {
                (0, 0)
            }
        );
    }
}

#[test]
fn u0196_interrupt_vectors_ie_gate_and_lowest_line_first() {
    let mut irom = image(&[0x0000, 0x0000, 0x0000, 0x0000]);
    put(&mut irom, 0x3fd, 0x03fa);
    put(&mut irom, 0x3fe, 0x03fc);
    put(&mut irom, 0x3ff, 0x03fe);
    let mut s = boot(&irom, &[], Config::BASELINE);
    s.interrupt(0b110);
    run(&mut s, 1); // IE clear: no entry
    assert_eq!((s.s.pc, s.s.pending), (0xfc01, 0b110));
    s.s.st |= IE;
    let (event, clocks) = exec(&mut s);
    assert_eq!((event, clocks), (Event::Interrupt(1), 1));
    assert_eq!(
        (s.s.pc, s.s.st & IE, s.s.depth, s.s.stack[0], s.s.pending),
        (0x03fc, 0, 1, 0xfc01, 0b100)
    );
    s.s.st |= IE;
    assert_eq!(exec(&mut s).0, Event::Interrupt(2));
    assert_eq!(s.s.pc, 0x03fe);
    s.interrupt(1);
    s.s.st |= IE;
    assert_eq!(exec(&mut s).0, Event::Interrupt(0));
    assert_eq!((s.s.pc, s.s.depth), (0x03fa, 3));
}

#[test]
fn u0196_reset_ignores_ie_and_warm_reset_retains_ram_and_latches() {
    let irom = image(&[0x0000]);
    for retain_on_reset in [true, false] {
        let mut s = boot(
            &irom,
            &[],
            Config {
                retain_on_reset,
                ..Config::BASELINE
            },
        );
        s.s.st = 0x0003;
        s.s.xst = 0x1234;
        s.s.dma_word = 0x5555;
        s.interrupt(7);
        assert!(s.iram.set16w(0, 0xaaaa));
        assert!(s.data.set16w(3, 0xbbbb));
        assert!(s.dram.set16w(9, 0xcccc));
        assert!(host_write(&mut s, 0xa1_5006, Size::Word, 0x000a));
        assert_eq!(exec(&mut s).0, Event::Halted);
        s.reset();
        assert_eq!(exec(&mut s).0, Event::Reset);
        assert_eq!(
            (s.s.pc, s.s.st & IE, s.s.pending, s.s.halted),
            (0xfc00, 0, 0, false)
        );
        let kept = if retain_on_reset {
            (0xaaaa, 0xbbbb, 0xcccc, 0x1234, 0x5555)
        } else {
            (0, 0, 0, 0, 0)
        };
        assert_eq!(
            (iram(&s, 0), ram(&s, 3), dram(&s, 9), s.s.xst, s.s.dma_word),
            kept
        );
    }
}

// ---------------------------------------------------------------------------
// Host address map
// ---------------------------------------------------------------------------

#[test]
fn host_map_rom_dram_mirrors_holes_and_unused() {
    let mut rom = vec![0; 0x40_0000];
    put(&mut rom, 0x0f_fffe, 0x1357);
    let irom = blank();
    let mut s = boot(&irom, &rom, Config::BASELINE);
    assert_eq!(host_read(&mut s, 0x1f_fffc), (true, 0x1357, 0xffff));
    assert!(host_write(&mut s, 0x1f_fffc, Size::Word, 0));
    assert_eq!(host_read(&mut s, 0x1f_fffc).1, 0x1357, "ROM write ignored");
    for hole in [
        0x20_0000, 0x2f_fffe, 0x38_0000, 0x38_fffe, 0x40_0000, 0xa1_5010,
    ] {
        assert!(!host_read(&mut s, hole).0, "{hole:x} delegated");
        assert!(!host_write(&mut s, hole, Size::Word, 1), "{hole:x}");
    }
    assert!(host_write(&mut s, 0x31_fffe, Size::Word, 0x4242));
    assert_eq!(dram(&s, 0xffff), 0x4242);
    for mirror in [0x30_0000, 0x32_0000, 0x34_0000, 0x36_0000] {
        assert_eq!(host_read(&mut s, mirror + 0x1_fffe).1, 0x4242, "{mirror:x}");
        assert!(host_write(
            &mut s,
            mirror + 2,
            Size::Word,
            (mirror >> 16) as u16
        ));
        assert_eq!(dram(&s, 1), (mirror >> 16) as u16);
    }
    for unused in [0x3b_0000, 0x3f_fffe] {
        assert_eq!(host_read(&mut s, unused), (true, 0xffff, 0xffff));
        assert!(host_write(&mut s, unused, Size::Word, 0));
    }
    assert_eq!(dram(&s, 0), 0);
}

#[test]
fn host_cell_windows_check_values_and_read_only() {
    let irom = blank();
    let mut s = boot(&irom, &[], Config::BASELINE);
    for i in 0..0x1_0000 {
        assert!(s.dram.set16w(i, i as u16 ^ 0x8000));
    }
    // Cell 1: w=$0002 → $0080, w=$0040 → $0002; bit 0 unchanged.
    for (w, dram_word) in [
        (0x0002_u32, 0x0080_u16),
        (0x0040, 0x0002),
        (0x0003, 0x0081),
        (0x7000, 0x7000),
    ] {
        assert_eq!(
            host_read(&mut s, 0x39_0000 + 2 * w).1,
            dram_word ^ 0x8000,
            "cell1 {w:x}"
        );
    }
    // Cell 2: w=$0002 → $0080, w=$0020 → $0002.
    for (w, dram_word) in [(0x0002_u32, 0x0080_u16), (0x0020, 0x0002), (0x0801, 0x0801)] {
        assert_eq!(
            host_read(&mut s, 0x3a_0000 + 2 * w).1,
            dram_word ^ 0x8000,
            "cell2 {w:x}"
        );
    }
    // Bit 14:12 / 14:11 pass straight through.
    assert_eq!(host_read(&mut s, 0x39_0000 + 2 * 0x4000).1, 0x4000 ^ 0x8000);
    // Byte read takes the requested byte of the translated word.
    let r = s.host_effect(&req(0x39_0005, CycleKind::Read, Size::Byte, 0));
    assert_eq!((r.data, r.mask), (0x0080 & 0xff, 0xff));
    // Cell windows are read aliases: a write is acknowledged and dropped.
    assert!(host_write(&mut s, 0x39_0004, Size::Word, 0xdead));
    assert!(host_write(&mut s, 0x3a_0004, Size::Word, 0xdead));
    assert_eq!(dram(&s, 0x80), 0x8080);
    assert_eq!(dram(&s, 2), 0x8002);
}

#[test]
fn u0193_host_byte_lanes_and_upper_store_wiring() {
    for host_upper_dram_write in [true, false] {
        let irom = blank();
        let mut s = boot(
            &irom,
            &[],
            Config {
                host_upper_dram_write,
                ..Config::BASELINE
            },
        );
        assert!(s.dram.set16w(0, 0x1122));
        assert!(host_write(&mut s, 0x30_0001, Size::Byte, 0x00bb));
        assert_eq!(dram(&s, 0), 0x11bb, "odd byte → lower lane");
        assert!(host_write(&mut s, 0x30_0000, Size::Byte, 0x00aa));
        let upper = if host_upper_dram_write {
            0xaabb
        } else {
            0x11bb
        };
        assert_eq!(dram(&s, 0), upper);
        let even = s.host_effect(&req(0x30_0000, CycleKind::Read, Size::Byte, 0));
        let odd = s.host_effect(&req(0x30_0001, CycleKind::Read, Size::Byte, 0));
        assert_eq!((even.data, odd.data), (upper >> 8, 0xbb));
        assert!(host_write(&mut s, 0x30_0000, Size::Word, 0x1234));
        assert_eq!(dram(&s, 0), 0x1234, "word writes always store both lanes");
    }
}

#[test]
fn u0193_control_offsets_and_bus_forms() {
    let irom = blank();
    let mut s = boot(&irom, &[], Config::BASELINE);
    for addr in [0xa1_5006, 0xa1_5008, 0xa1_500a, 0xa1_500c, 0xa1_500e] {
        let (ack, data, mask) = host_read(&mut s, addr);
        assert_eq!((ack, data, mask), (true, 0, 0), "{addr:x} drives no lanes");
    }
    // Long and odd-word requests are not answered by the board.
    let long = s.host_effect(&req(0x30_0000, CycleKind::Read, Size::Long, 0));
    let odd = s.host_effect(&req(0x30_0001, CycleKind::Read, Size::Word, 0));
    assert!(!long.acknowledged && !odd.acknowledged);
}

#[test]
fn u0016_halt_register_models() {
    for (halt, word, halts) in [
        (Halt::ExactWord, 0x000a, true),
        (Halt::ExactWord, 0x001a, false),
        (Halt::ExactWord, 0x000b, false),
        (Halt::LowNibble, 0x001a, true),
        (Halt::LowNibble, 0x000b, false),
        (Halt::Ignore, 0x000a, false),
    ] {
        let irom = image(&[0x0000, 0x0000]);
        let mut s = boot(
            &irom,
            &[],
            Config {
                halt,
                ..Config::BASELINE
            },
        );
        assert!(host_write(&mut s, 0xa1_5006, Size::Word, word));
        let event = s.clock(u64::MAX, |_| true);
        assert_eq!(event == Event::Halted, halts, "{halt:?} {word:04x}");
        if halts {
            let pc = s.s.pc;
            assert_eq!(exec(&mut s).0, Event::Halted);
            assert_eq!(s.s.pc, pc);
            assert!(host_write(&mut s, 0xa1_5006, Size::Word, 0));
            assert!(matches!(exec(&mut s).0, Event::Instruction { .. }));
        }
    }
    // A byte write to $A15007 completes the exact word.
    let irom = image(&[0x0000]);
    let mut s = boot(&irom, &[], Config::BASELINE);
    assert!(host_write(&mut s, 0xa1_5007, Size::Byte, 0x0a));
    assert_eq!(s.clock(u64::MAX, |_| true), Event::Halted);
}

// ---------------------------------------------------------------------------
// VDP DMA source delay
// ---------------------------------------------------------------------------

fn dma(s: &mut Svp<'_>, addr: u32) -> u16 {
    s.dma_source(&req(addr, CycleKind::Read, Size::Word, 0))
        .data
}

#[test]
fn u0195_dma_stream_is_previous_word_with_persistent_shared_latch() {
    let mut rom = vec![0; 0x1000];
    for i in 0..0x800 {
        put(&mut rom, i, 0x1000 + i as u16);
    }
    for dma_cells in [false, true] {
        let irom = blank();
        let mut s = boot(
            &irom,
            &rom,
            Config {
                dma_cells,
                ..Config::BASELINE
            },
        );
        for i in 0..0x100 {
            assert!(s.dram.set16w(i, 0xd000 + i as u16));
        }
        // Three beats from ROM byte $200: [initial, data(S), data(S+2)].
        let beats: Vec<u16> = [0x200, 0x202, 0x204]
            .iter()
            .map(|a| dma(&mut s, *a))
            .collect();
        assert_eq!(beats, [0, 0x1100, 0x1101]);
        assert_eq!(s.s.dma_word, 0x1102);
        // Ordinary host reads and byte DMA reads leave the latch alone.
        assert_eq!(host_read(&mut s, 0x300).1, 0x1180);
        let byte = s.dma_source(&req(0x30_0000, CycleKind::Read, Size::Byte, 0));
        assert_eq!(byte.data, 0xd0);
        // The latch survives into the next transfer and is shared with DRAM.
        assert_eq!(dma(&mut s, 0x30_0000), 0x1102);
        assert_eq!(
            dma(&mut s, 0x36_0002),
            0xd000,
            "mirror is a qualified source"
        );
        // Cell windows: delayed only when configured.
        let cell = dma(&mut s, 0x39_0004);
        if dma_cells {
            assert_eq!((cell, s.s.dma_word), (0xd001, 0xd080));
        } else {
            assert_eq!((cell, s.s.dma_word), (0xd080, 0xd001));
        }
        // Unanswered addresses never touch the latch.
        let latch = s.s.dma_word;
        let open = s.dma_source(&req(0x20_0000, CycleKind::Read, Size::Word, 0));
        assert_eq!((open.mask, s.s.dma_word), (0, latch));
    }
}

// ---------------------------------------------------------------------------
// Clocking, grants and state
// ---------------------------------------------------------------------------

#[test]
fn u0194_dsp_clock_is_seven_md_ticks_with_exclusive_bound() {
    let irom = image(&[0x0000]);
    let mut s = Svp::new(Config::BASELINE, &[], &irom, *b"R3h ", 100).unwrap();
    assert_eq!(s.next_edge(), Time::md(107));
    assert_eq!(s.clock(107, |_| true), Event::Outside);
    assert_eq!(s.clock(108, |_| true), Event::Reset);
    assert_eq!(s.next_edge(), Time::md(114));
    assert_eq!(
        s.clock(u64::MAX, |_| true),
        Event::Instruction {
            opcode: 0,
            slots: 1
        }
    );
    assert_eq!(s.next_edge().edge, 100 + 3 * DSP_TICKS);
}

#[test]
fn u0194_denied_requests_retry_unchanged_without_repeating_effects() {
    let mut rom = vec![0; 0x1000];
    put(&mut rom, 0x400, ld_ri(PM4, 0, 1)); // LD PM4,(r0+!)
    let irom = blank();
    let mut s = boot(&irom, &rom, Config::BASELINE);
    s.s.writes[4].cursor = 0x18_0123;
    s.s.writes[4].mode = 0x0800;
    s.s.pointers[0] = 7;
    assert!(s.data.set16w(7, 0xfeed));
    s.s.pc = 0x0400;
    let mut seen: Vec<Request> = Vec::new();
    let (mut rom_deny, mut dram_deny) = (2, 2);
    let mut events = Vec::new();
    loop {
        let event = s.clock(u64::MAX, |r| {
            seen.push(r);
            let left = match r.resource {
                Resource::Rom | Resource::RomOverlay => &mut rom_deny,
                Resource::Dram => &mut dram_deny,
            };
            if *left > 0 {
                *left -= 1;
                false
            } else {
                true
            }
        });
        events.push(event);
        if matches!(event, Event::Instruction { .. }) {
            break;
        }
        assert!(events.len() < 40);
    }
    // Two denied fetches retry the same request on later DSP edges.
    assert_eq!(
        (seen[0].resource, seen[0].kind, seen[0].word),
        (Resource::Rom, CycleKind::Fetch, 0x400)
    );
    assert_eq!(
        (seen[1].resource, seen[1].word, seen[1].data),
        (seen[0].resource, seen[0].word, seen[0].data)
    );
    assert_eq!(seen[1].at.edge, seen[0].at.edge + DSP_TICKS);
    let dram_requests: Vec<&Request> = seen
        .iter()
        .filter(|r| r.resource == Resource::Dram)
        .collect();
    assert_eq!(dram_requests.len(), 3, "two denials then the grant");
    for r in &dram_requests {
        assert_eq!(
            (r.kind, r.word, r.data),
            (CycleKind::Write, 0x18_0123, 0xfeed)
        );
    }
    assert_eq!(s.s.pointers[0], 8, "post-increment applied once");
    assert_eq!(dram(&s, 0x123), 0xfeed);
    assert_eq!(s.s.writes[4].cursor, 0x18_0124, "cursor advanced once");
    assert!(events.iter().any(|e| matches!(e, Event::Waiting(_))));
}

#[test]
fn state_validation_rejects_impossible_scalars() {
    let irom = blank();
    let s = boot(&irom, &[], Config::BASELINE);
    let good = s.s;
    assert!(Svp::validate(&good, &Config::BASELINE).is_ok());
    let mut bad = good;
    bad.depth = 7;
    assert!(Svp::validate(&bad, &Config::BASELINE).is_err());
    let mut bad = good;
    bad.st |= 0x0400;
    assert!(Svp::validate(&bad, &Config::BASELINE).is_err());
    let mut bad = good;
    bad.halt_word = 0x000a; // halted flag inconsistent
    assert!(Svp::validate(&bad, &Config::BASELINE).is_err());
    let mut bad = good;
    bad.reads[2].cursor = 0x20_0000;
    assert!(Svp::validate(&bad, &Config::BASELINE).is_err());
    let mut bad = good;
    bad.pipe.left = 0;
    assert!(Svp::validate(&bad, &Config::BASELINE).is_err());
}

#[test]
fn u0190_short_pointer_direct_read_is_zero_even_with_stored_value() {
    // A restored state may carry a nonzero r3/r7 byte; the baseline still
    // reads zero (J), the option reads the stored byte (A).
    for (direct_short_storage, expect) in [(false, 0), (true, 0x55)] {
        let irom = image(&[0x1223, 0x1333]);
        let mut s = boot(
            &irom,
            &[],
            Config {
                direct_short_storage,
                ..Config::BASELINE
            },
        );
        s.s.pointers[3] = 0x55;
        s.s.pointers[7] = 0x55;
        run(&mut s, 2);
        assert_eq!((s.s.y, (s.s.a >> 16) as u16), (expect, expect));
    }
}

#[test]
fn external_decode_dram_covers_all_64k_words() {
    let irom = blank();
    let mut s = boot(&irom, &[], Config::BASELINE);
    assert!(s.dram.set16w(0xc001, 0x600d));
    assert!(s.dram.set16w(0x4001, 0xbad0));
    prog(
        &mut s,
        &[
            ldi(PMC),
            0xc001,
            ldi(PMC),
            0x0018,
            ld(0, PM4),
            ld(X, PM4),
            ldi(PMC),
            0xfffe,
            ldi(PMC),
            0x0018,
            ld(PM4, 0),
            ldi(PM4),
            0x1234,
        ],
    );
    run(&mut s, 8);
    assert_eq!(
        (s.s.x, dram(&s, 0xfffe), dram(&s, 0x7ffe)),
        (0x600d, 0x1234, 0)
    );
    // Host view of the same words through linear DRAM.
    assert_eq!(host_read(&mut s, 0x31_fffc).1, 0x1234);
}

#[test]
fn u0192_blind_access_without_armed_pmc_is_an_ordinary_access() {
    // Model choice: with no armed pair, `LD PMx,-` stores the `-` value
    // ($FFFF) and `LD -,PMx` advances the read cursor.
    let irom = blank();
    let mut s = boot(&irom, &[], Config::BASELINE);
    s.s.writes[4].cursor = 0x18_0010;
    s.s.writes[4].mode = 0x0800;
    s.s.reads[4].cursor = 0x18_0020;
    s.s.reads[4].mode = 0x0800;
    prog(&mut s, &[ld(PM4, 0), ld(0, PM4)]);
    run(&mut s, 2);
    assert_eq!(dram(&s, 0x10), 0xffff);
    assert_eq!(
        (s.s.writes[4].cursor, s.s.reads[4].cursor),
        (0x18_0011, 0x18_0021)
    );
}
