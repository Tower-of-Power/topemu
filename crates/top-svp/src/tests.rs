// SPDX-License-Identifier: MPL-2.0
//! Synthetic programs derived from the SVP header in crates/top-svp/src/lib.rs. Comments mark
//! model-dependent expectations, including E-class timing and host lanes.

extern crate std;

use core::num::NonZeroU64;
use std::vec::Vec;
use top_bus::{CycleKind, CycleReq, Size};
use top_state::{Form, MachineIdentity, Scratch, Stateful, Synced, decode, encode};

use crate::{
    ConditionZero, Config, DSP_TICKS, Event, Halt, IROM_BYTES, PmcReadback, Request, Resource,
    Scalars, Svp, word,
};

const PATH: [u8; 4] = *b"SVP ";
const L: u16 = 0x1000;
const Z: u16 = 0x2000;
const OV: u16 = 0x4000;
const N: u16 = 0x8000;

fn media(code: &[u16]) -> [u8; IROM_BYTES] {
    let mut result = [0; IROM_BYTES];
    for (i, opcode) in code.iter().enumerate() {
        put(&mut result, i, *opcode);
    }
    put(&mut result, 0x3fc, 0xfc00);
    result
}

fn put(bytes: &mut [u8], index: usize, value: u16) {
    bytes[index * 2..index * 2 + 2].copy_from_slice(&value.to_be_bytes());
}

fn start<'a>(irom: &'a [u8], rom: &'a [u8], config: Config) -> Svp<'a> {
    let mut svp = Svp::new(config, rom, irom, PATH, 0).unwrap();
    assert_eq!(tick(&mut svp), Event::Reset);
    svp
}

fn tick(svp: &mut Svp<'_>) -> Event {
    svp.clock(u64::MAX, |_| true)
}

fn step(svp: &mut Svp<'_>, opcode: u16, slots: u8, clocks: u64) {
    let first = svp.next_edge().edge;
    for _ in 1..clocks {
        assert_eq!(tick(svp), Event::Running, "{opcode:04x}");
    }
    assert_eq!(tick(svp), Event::Instruction { opcode, slots });
    assert_eq!(svp.next_edge().edge - first, clocks * DSP_TICKS);
}

fn data(svp: &Svp<'_>, i: usize) -> u16 {
    word(svp.data.bytes(), i)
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

fn read(svp: &mut Svp<'_>, addr: u32) -> u16 {
    svp.host_effect(&req(addr, CycleKind::Read, Size::Word, 0))
        .data
}

fn write(svp: &mut Svp<'_>, addr: u32, data: u16) {
    assert!(
        svp.host_effect(&req(addr, CycleKind::Write, Size::Word, data))
            .acknowledged
    );
}

#[test]
fn load_rows_and_register_widths() {
    let code = [
        0x0000, 0x0810, 0x8001, 0x0820, 0xfffd, 0x0870, 0xbeef, 0x0027, 0x0820, 0xfffd, 0x0830,
        0x1234, 0x08f0, 0x351f, 0x0037, 0x0030, 0x0040, 0x0e10, 0x0f11, 0x0610, 0x0711, 0x180f,
        0x1c0f, 0x041c, 0x052c, 0x0204, 0x0324, 0x0c03, 0xbeef, 0x0d0f, 0xa55a, 0x1210, 0x1320,
        0x1412, 0x1522, 0x0056, 0x0015, 0x0014,
    ];
    let irom = media(&code);
    let mut s = start(&irom, &[], Config::BASELINE);
    step(&mut s, 0, 1, 1);
    step(&mut s, 0x0810, 2, 2);
    step(&mut s, 0x0820, 2, 2);
    step(&mut s, 0x0870, 2, 2); // P write is discarded (single-source).
    step(&mut s, 0x0027, 1, 1);
    assert_eq!(s.s.y, 2);
    step(&mut s, 0x0820, 2, 2);
    s.s.a = 0x1234_bead;
    step(&mut s, 0x0830, 2, 2);
    assert_eq!(s.s.a, 0x1234_bead);
    step(&mut s, 0x08f0, 2, 2);
    assert_eq!(s.s.a, 0x1234_351f);
    step(&mut s, 0x0037, 1, 1);
    assert_eq!(s.s.a, 0x0002_fffa);
    step(&mut s, 0x0030, 1, 1);
    assert_eq!(s.s.a, 0xffff_fffa);
    step(&mut s, 0x0040, 1, 1);
    assert_eq!(s.s.st, 0xf3ff);
    // Keep the tested RB=0 short-address row independent of ST write masking.
    s.s.st = N | 3;
    step(&mut s, 0x0e10, 1, 1);
    s.s.a = 0xa41e_7733;
    step(&mut s, 0x0f11, 1, 1);
    assert_eq!((data(&s, 0x10), data(&s, 0x111)), (0xffff, 0xa41e));
    step(&mut s, 0x0610, 1, 1);
    assert_eq!(s.s.a, 0xffff_7733);
    step(&mut s, 0x0711, 1, 1);
    assert_eq!(s.s.a, 0xa41e_7733);
    assert_eq!(s.s.st, N | 3);
    for op in [0x180f, 0x1c0f, 0x041c, 0x052c, 0x0204, 0x0324] {
        step(&mut s, op, 1, 1);
    }
    assert_eq!((data(&s, 0x0f), data(&s, 0x10f)), (0x8001, 0xfffd));
    assert_eq!(&s.s.pointers[..5], &[9, 0, 0, 0, 9]);
    step(&mut s, 0x0c03, 2, 2);
    step(&mut s, 0x0d0f, 2, 2);
    assert_eq!((data(&s, 0), data(&s, 259)), (0xbeef, 0xa55a));
    for op in [0x1210, 0x1320, 0x1412, 0x1522, 0x0056, 0x0015] {
        step(&mut s, op, 1, 1);
    }
    assert_eq!(s.s.x, s.s.pc.wrapping_sub(1)); // Advanced PC.
    assert_eq!((s.s.pointers[2], s.s.pointers[6], s.s.depth), (9, 9, 0));
    s.set_user_inputs(2);
    s.s.st |= 0x80;
    step(&mut s, 0x0014, 1, 1);
    assert_eq!(s.s.x, N | 0x0803);
}

#[test]
fn pointer_windows_banks_and_short_offsets() {
    for bank in 0..2_u16 {
        for rpl in 0..=7_u16 {
            for modifier in 0..4_u16 {
                let op = 0x0210 | bank << 8 | modifier << 2;
                let irom = media(&[op, 0x0430 | bank << 8 | modifier << 2]);
                let mut s = start(&irom, &[], Config::BASELINE);
                for offset in 0..256_u16 {
                    s.s.pc = 0xfc00;
                    s.s.st = rpl;
                    let pointer = usize::from(bank) * 4;
                    let index = usize::from(bank * 256 + offset);
                    let offset = offset.to_le_bytes()[0];
                    s.s.pointers[pointer] = offset;
                    assert!(s.data.set16w(index, 0x99c1));
                    step(&mut s, op, 1, 1);
                    assert_eq!(s.s.x, 0x99c1);
                    let window = if modifier == 1 || rpl == 0 {
                        256
                    } else {
                        1_u16 << rpl
                    };
                    let delta = [0, 1, -1, 1][usize::from(modifier)];
                    let expected = (u16::from(offset) / window) * window
                        + (u16::from(offset) % window).wrapping_add_signed(delta) % window;
                    assert_eq!(u16::from(s.s.pointers[pointer]), expected);
                    s.s.pointers[pointer] = offset;
                    s.s.a = 0x6543_0000;
                    step(&mut s, 0x0430 | bank << 8 | modifier << 2, 1, 1);
                    assert_eq!(data(&s, index), 0x6543);
                    assert_eq!(u16::from(s.s.pointers[pointer]), expected);
                }
                let op = op | 3;
                let irom = media(&[op]);
                let mut s = start(&irom, &[], Config::BASELINE);
                assert!(s.data.set16w(usize::from(bank * 256 + modifier), 0x6789));
                step(&mut s, op, 1, 1);
                assert_eq!(s.s.x, 0x6789);
                s.s.pc = 0xfc00;
                s.s.st = 8;
                assert_eq!(tick(&mut s), Event::Unresolved(op));
            }
        }
    }
}

#[test]
fn alu_matrix_independent_results_and_flags() {
    for (base, expected, flag_expectation) in [
        (0x2000, 0x0002_001a, 0),
        (0x6000, 0x0005_001a, 0),
        (0x8000, 0x0008_001a, 0),
        (0xa000, 0x0001_0000, L | OV), // Logical L/OV retention hypothesis.
        (0xc000, 0x0007_001a, L | OV),
        (0xe000, 0x0006_001a, L | OV),
    ] {
        for (low, slots, extra) in [
            (0x0001, 1, 0),
            (0x0200, 1, 0),
            (0x0300, 1, 0),
            (0x0620, 1, 0),
            (0x0720, 1, 0),
            (0x0800, 2, 3),
            (0x0a01, 3, 0),
            (0x0b01, 3, 0),
            (0x1200, 1, 0),
            (0x1300, 1, 0),
            (0x1803, 1, 0),
        ] {
            let op = base | low;
            let irom = media(&[op, extra, 0, 3, 0x77e0]);
            let mut s = start(&irom, &[], Config::BASELINE);
            s.s.a = 0x0005_001a;
            s.s.st = L | OV | N | Z;
            s.s.x = if low == 0x0001 { 3 } else { 0xa110 };
            s.s.pointers[0] = if low == 0x1200 { 3 } else { 0x19 };
            s.s.pointers[4] = if low == 0x1300 { 3 } else { 0x2d };
            s.s.pointers[1] = 0x30;
            s.s.pointers[5] = 0x40;
            for (form, index) in [
                (0x0200, 0x19),
                (0x0300, 0x12d),
                (0x0620, 0x20),
                (0x0720, 0x120),
            ] {
                assert!(s.data.set16w(index, if low == form { 3 } else { 0x8119 }));
            }
            assert!(
                s.data
                    .set16w(0x30, if low == 0x0a01 { 0xfc03 } else { 0xfc04 })
            );
            assert!(
                s.data
                    .set16w(0x140, if low == 0x0b01 { 0xfc03 } else { 0xfc04 })
            );
            step(&mut s, op, slots, u64::from(slots));
            assert_eq!(s.s.a, expected, "{op:04x}");
            assert_eq!(s.s.st, flag_expectation, "{op:04x}");
        }
    }
}

#[test]
fn alu_boundaries_and_full_width_sources() {
    for (op, initial, x, y, st, expected_a, expected_st) in [
        (0x2003, 0x8765_4321, 0, 0, OV | N, 0, Z),
        (0x8007, 0x0000_0001, 2, 3, 0x0200, 7, 0x0200),
        (0x8010, 0, 0, 0, 0, 0, 0), // unallocated low nibble field below
        (0x8001, 0xffff_0000, 1, 0, 0, 0, L | Z),
        (0x8001, 0x7fff_1234, 1, 0, 0, 0x8000_1234, N | OV),
        (0x8001, 0x7fff_1234, 1, 0, 0x0100, 0x7fff_1234, 0x0100 | OV),
        (0x2001, 0, 1, 0, 0, 0xffff_0000, N | L),
        (0x6001, 0, 1, 0, 0, 0, N | L),
        (0xa800, 0x0000_0001, 0, 0, 0, 0, Z),
        (0x800f, 0x0000_0001, 0, 0, 0, 0x0001_0001, 0),
        (0x8001, 0x0000_0001, 0, 0, Z, 0x0000_0001, 0),
    ] {
        let irom = media(&[op, 0x1234]);
        let mut s = start(&irom, &[], Config::BASELINE);
        s.s.a = initial;
        s.s.x = x;
        s.s.y = y;
        s.s.st = st;
        match op {
            0x8010 => assert_eq!(tick(&mut s), Event::Unresolved(op)),
            0xa800 => step(&mut s, op, 2, 2),
            _ => step(&mut s, op, 1, 1),
        }
        assert_eq!((s.s.a, s.s.st), (expected_a, expected_st), "{op:04x}");
    }
    let irom = media(&[0x8001]);
    let mut s = start(
        &irom,
        &[],
        Config {
            suppress_overflow: false,
            ..Config::BASELINE
        },
    );
    s.s.a = 0x7fff_1234;
    s.s.x = 1;
    s.s.st = 0x0100;
    step(&mut s, 0x8001, 1, 1);
    assert_eq!(s.s.a, 0x7fff_ffff);
}

#[test]
fn branch_call_ret_conditions_and_stack_limits() {
    let irom = media(&[0x4800, 0xfc04, 0x4c00, 0xfc08, 0x0065]);
    let mut s = start(&irom, &[], Config::BASELINE);
    step(&mut s, 0x4800, 2, 2);
    assert_eq!((s.s.pc, s.s.depth, s.s.stack[0]), (0xfc04, 1, 0xfc02));
    step(&mut s, 0x0065, 2, 2);
    assert_eq!((s.s.pc, s.s.depth), (0xfc02, 0));
    step(&mut s, 0x4c00, 2, 2);
    assert_eq!(s.s.pc, 0xfc08);
    for (selector, flags, inputs) in [
        (2, 0, 1),
        (3, 0, 2),
        (4, L, 0),
        (5, Z, 0),
        (6, OV, 0),
        (7, N, 0),
    ] {
        for sense in 0..2_u16 {
            for asserted in [false, true] {
                for base in [0x4800, 0x4c00] {
                    let op = base | (sense << 8) | (selector << 4);
                    let irom = media(&[op, 0xfc07]);
                    let mut s = start(&irom, &[], Config::BASELINE);
                    if asserted {
                        s.s.st = flags;
                        s.set_user_inputs(inputs);
                    }
                    step(&mut s, op, 2, 2);
                    let taken = asserted == (sense == 1);
                    assert_eq!(s.s.pc, if taken { 0xfc07 } else { 0xfc02 });
                    assert_eq!(s.s.depth, u8::from(taken && base == 0x4800));
                }
            }
        }
    }
    let irom = media(&[
        0x4910, 0xfc08, 0x4900, 0xfc08, 0x4c80, 0xfc08, 0x0065, 0, 0x0050,
    ]);
    // R3h: the baseline for condition 0 with F=1 is now Always; keep the
    // A model here so the not-taken CALL path stays covered.
    let never = Config {
        condition_zero: ConditionZero::Never,
        ..Config::BASELINE
    };
    let mut s = start(&irom, &[], never);
    step(&mut s, 0x4910, 2, 2);
    step(&mut s, 0x4900, 2, 2);
    assert_eq!(s.s.pc, 0xfc04);
    assert_eq!(tick(&mut s), Event::Running);
    assert_eq!(tick(&mut s), Event::Unresolved(0x4c80));
    assert_eq!(s.s.pc, 0xfc06);
    // Circular empty pop and full push are single-source.
    s.s.stack[5] = 0xfc08;
    step(&mut s, 0x0065, 2, 2);
    assert_eq!(s.s.depth, 5);
    step(&mut s, 0x0050, 1, 1);
    assert_eq!((s.s.depth, s.s.stack[5]), (6, 0xffff));
    s.s.pc = 0xfc08;
    step(&mut s, 0x0050, 1, 1);
    assert_eq!((s.s.depth, s.s.stack[0]), (1, 0xffff));
    for (condition_zero, taken) in [
        (ConditionZero::Always, true),
        (ConditionZero::Unresolved, false),
    ] {
        let irom = media(&[0x4d00, 0xfc08]);
        let mut s = start(
            &irom,
            &[],
            Config {
                condition_zero,
                ..Config::BASELINE
            },
        );
        if taken {
            step(&mut s, 0x4d00, 2, 2);
            assert_eq!(s.s.pc, 0xfc08);
        } else {
            assert_eq!(tick(&mut s), Event::Running);
            assert_eq!(tick(&mut s), Event::Unresolved(0x4d00));
            assert_eq!(s.s.pc, 0xfc02);
        }
    }
}

#[test]
fn mod_rows_and_conditional_no_effect() {
    for (op, input, expected, nz) in [
        (2, 0x8000_0001, 0xc000_0000, N),
        (2, 5, 2, 0),
        (3, 0x8000_0000, 0, Z),
        (3, 0x4000_0001, 0x8000_0002, N),
        (6, 7, 0xffff_fff9, N),
        (6, 0x8000_0000, 0x8000_0000, N),
        (7, 0xffff_fff9, 7, 0),
        (7, 0x8000_0000, 0x8000_0000, N),
    ] {
        let irom = media(&[0x9150 | op, 0x9000 | op]);
        let mut s = start(&irom, &[], Config::BASELINE);
        s.s.a = input;
        s.s.st = L | OV;
        step(&mut s, 0x9150 | op, 1, 1);
        assert_eq!((s.s.a, s.s.st), (input, L | OV));
        step(&mut s, 0x9000 | op, 1, 1);
        assert_eq!((s.s.a, s.s.st), (expected, L | OV | nz));
    }
    for (clear, mask) in [(2, L), (4, 0x80), (8, 0x100), (14, L | 0x180)] {
        let irom = media(&[0x9401 | clear, 0x9400 | clear]);
        let mut s = start(&irom, &[], Config::BASELINE);
        s.s.st = N | Z | OV;
        let initial = s.s.st;
        step(&mut s, 0x9401 | clear, 1, 1);
        assert_eq!(s.s.st, initial | mask);
        step(&mut s, 0x9400 | clear, 1, 1);
        assert_eq!(s.s.st, initial);
    }
    let unknown = [
        0x9000, 0x9001, 0x9004, 0x9005, 0x900a, 0x9400, 0x9401, 0x9406, 0x9407, 0x940a, 0x940b,
        0x940c, 0x940d, 0x9412, 0x9502, 0x3600, 0x9600, 0xb600,
    ];
    let irom = media(&unknown);
    let mut s = start(&irom, &[], Config::BASELINE);
    for op in unknown {
        assert_eq!(tick(&mut s), Event::Unresolved(op));
    }
}

#[test]
fn mac_uses_previous_signed_product_and_independent_operands() {
    let irom = media(&[0x37db, 0x97db, 0xb7db]);
    let mut s = start(&irom, &[], Config::BASELINE);
    s.s.x = 0xfffd;
    s.s.y = 2;
    s.s.a = 8;
    s.s.st = L | OV;
    s.s.pointers[5] = 4;
    for (index, data) in [(2, 7), (0x104, 5), (0x105, 0xffff), (0x106, 9)] {
        assert!(s.data.set16w(index, data));
    }
    step(&mut s, 0x37db, 1, 1);
    assert_eq!((s.s.a, s.s.x, s.s.y, s.s.st), (20, 7, 5, 0));
    assert_eq!(s.s.pointers[5], 5);
    s.s.st |= 0x200;
    step(&mut s, 0x97db, 1, 1);
    assert_eq!((s.s.a, s.s.x, s.s.y), (55, 7, 0xffff));
    assert_eq!(s.s.pointers[5], 6);
    step(&mut s, 0xb7db, 1, 1);
    assert_eq!((s.s.a, s.s.x, s.s.y, s.s.st), (0, 7, 9, 0x0200 | Z));
    assert_eq!(s.s.pointers[5], 7);
}

#[test]
fn mixed_fetch_program_data_and_pc_wrap() {
    let mut rom = [0; 0x808];
    put(&mut rom, 0x400, 0x0a10);
    put(&mut rom, 0x401, 0x4a20);
    put(&mut rom, 0x402, 0x0000);
    put(&mut rom, 0x403, 0x4321);
    let mut irom = media(&[0; 2]);
    put(&mut irom, 0x3fc, 0x0400);
    put(&mut irom, 0x3ff, 0x0810);
    let mut s = start(&irom, &rom, Config::BASELINE);
    assert!(s.iram.set16w(7, 0x1234));
    assert!(s.data.set16w(0, 7));
    let mut requests = Vec::new();
    for _ in 0..10 {
        assert_eq!(
            s.clock(u64::MAX, |request| {
                requests.push(request);
                true
            }),
            Event::Running
        );
    }
    assert_eq!(
        tick(&mut s),
        Event::Instruction {
            opcode: 0x0a10,
            slots: 3
        }
    );
    assert_eq!((s.s.x, data(&s, 0)), (0x1234, 8));
    assert_eq!(
        requests
            .iter()
            .map(|r| (r.word, r.kind, r.at.edge))
            .collect::<Vec<_>>(),
        [(0x400, CycleKind::Fetch, 42), (0x401, CycleKind::Fetch, 77)]
    );
    s.s.a = 0x0403_0000;
    step(&mut s, 0x4a20, 3, 15);
    assert_eq!(s.s.y, 0x4321);
    s.s.pc = 0xffff;
    assert!(s.iram.set16w(0, 0xdef0));
    step(&mut s, 0x0810, 2, 2);
    assert_eq!((s.s.x, s.s.pc), (0xdef0, 1));
    s.s.pc = 0x03ff;
    assert!(s.iram.set16w(0x3ff, 0x0820));
    step(&mut s, 0x0820, 2, 6);
    assert_eq!(s.s.y, 0x0a10);
}

fn pm_program(s: &mut Svp<'_>, port: u16, low: u16, mode: u16, write_dir: bool) {
    use crate::state::PmcPhase;
    let instructions = [
        0x08e0,
        low,
        0x08e0,
        mode,
        if write_dir { port << 4 } else { port },
    ];
    let old_pc = s.s.pc;
    assert!(
        s.iram
            .write(0x100, &instructions.map(u16::to_be_bytes).concat())
    );
    s.s.pc = 0x80;
    // Use the canonical two LDI PMC writes plus a blind access.
    s.s.pmc.phase = PmcPhase::Address;
    step(s, 0x08e0, 2, 2);
    step(s, 0x08e0, 2, 2);
    step(s, instructions[4], 1, 1);
    s.s.pc = old_pc;
}

#[test]
fn pm_reads_and_writes_have_independent_cursors_and_publish_pmc() {
    let irom = media(&[0x001c, 0x00c1, 0x002c, 0x003e, 0x004e, 0x000f, 0x002c]);
    let mut s = start(&irom, &[], Config::BASELINE);
    write(&mut s, 0x30_2468, 0x2030);
    write(&mut s, 0x30_246a, 0x9876);
    write(&mut s, 0x31_ffe0, 0xa1bc);
    pm_program(&mut s, 0xc, 0x1234, 0x0818, false);
    pm_program(&mut s, 0xc, 0xfff0, 0x9418, true);
    step(&mut s, 0x001c, 1, 1);
    assert_eq!(s.s.x, 0x2030);
    step(&mut s, 0x00c1, 1, 1);
    assert_eq!(read(&mut s, 0x31_ffe0), 0x213c);
    assert_eq!(s.s.writes[4].cursor, 0x18_ffee);
    step(&mut s, 0x002c, 1, 1);
    assert_eq!(s.s.y, 0x9876);
    assert_eq!(s.s.reads[4].cursor, 0x18_1236);
    step(&mut s, 0x003e, 1, 1);
    assert_eq!(s.s.a >> 16, 0x1236);
    step(&mut s, 0x004e, 1, 1);
    assert_eq!(s.s.st, 0x2361);
    step(&mut s, 0x000f, 1, 1);
    step(&mut s, 0x002c, 1, 1); // Read is a transfer after AL abort.
    assert_eq!(s.s.y, 0);
    assert_eq!(s.s.reads[4].cursor, 0x18_1237);
}

#[test]
fn pm_ordinary_steps_raster_and_reserved_bits() {
    let irom = media(&[0x00c1, 0x001c]);
    let mut s = start(&irom, &[], Config::BASELINE);
    for (selector, amount) in [0, 1, 2, 4, 8, 16, 32, 128].into_iter().enumerate() {
        for direction in [0, 0x8000] {
            let mode = 0x0018 | (u16::try_from(selector).unwrap() << 11) | direction;
            pm_program(&mut s, 0xc, 0x0200, mode, true);
            s.s.x = 0xabc1;
            s.s.pc = 0xfc00;
            step(&mut s, 0x00c1, 1, 1);
            assert_eq!(
                s.s.writes[4].cursor,
                0x18_0200_u32.wrapping_add_signed(if direction == 0 { amount } else { -amount })
            );
            assert_eq!(read(&mut s, 0x30_0400), 0xabc1);
        }
    }
    for (mode, start, sequence) in [
        (0x4018, 0x0098, [0x0098_u16, 0x0099, 0x00b8]),
        (0xc018, 0x0099, [0x0099, 0x0098, 0x0079]), // HE measured decrement parity.
    ] {
        pm_program(&mut s, 0xc, start, mode, true);
        for (offset, value) in sequence.into_iter().zip([0x8102, 0xabc4, 0x8374]) {
            s.s.x = value;
            s.s.pc = 0xfc00;
            step(&mut s, 0x00c1, 1, 1);
            assert_eq!(read(&mut s, 0x30_0000 + 2 * u32::from(offset)), value);
        }
    }
    let previous = s.s.writes[4];
    for bit in 5..=9 {
        pm_program(&mut s, 0xc, 0x1234, 0x0018 | (1 << bit), true);
        assert_eq!(s.s.writes[4], previous); // HE measured rejection.
    }
    for mask in 0..16_u16 {
        let mut source = 0;
        let mut expected = 0;
        for (i, old) in [12, 11, 1, 10].into_iter().enumerate() {
            let value = if mask & (1 << i) == 0 { 0 } else { 3 };
            source |= value << (i * 4);
            expected |= (if value == 0 { old } else { value }) << (i * 4);
        }
        pm_program(&mut s, 0xc, 0, 0x0418, true);
        write(&mut s, 0x30_0000, 0xa1bc);
        s.s.pc = 0xfc00;
        s.s.x = source;
        step(&mut s, 0x00c1, 1, 1);
        assert_eq!(read(&mut s, 0x30_0000), expected);
    }
    pm_program(&mut s, 0xc, 0, 0x0418, false);
    s.s.pc = 0xfc01;
    step(&mut s, 0x001c, 1, 1); // HE measured no overwrite on read.
    assert_eq!(s.s.x, 0x3333);
}

#[test]
fn ext_matrix_and_mailbox() {
    for either_pm_pin in [false, true] {
        for pins in [0, 0x20, 0x40, 0x60] {
            let ops = [
                0x0018, 0x0029, 0x003a, 0x001b, 0x002c, 0x003d, 0x0080, 0x0090, 0x00a0, 0x00b0,
                0x00c0, 0x00d0,
            ];
            let irom = media(&ops);
            let mut s = start(
                &irom,
                &[],
                Config {
                    either_pm_pin,
                    ..Config::BASELINE
                },
            );
            // Descriptor contents are independently exercised by pm_program tests.
            for port in 0..6_u16 {
                s.s.reads[usize::from(port)].cursor = 0x18_0000 + u32::from(port);
                s.s.writes[usize::from(port)].cursor = 0x18_0010 + u32::from(port);
                write(&mut s, 0x30_0000 + 2 * u32::from(port), 0x7000 + port);
            }
            s.s.st = pins;
            write(&mut s, 0xa1_5000, 0x1234);
            let pm = |pin| {
                if either_pm_pin {
                    pins != 0
                } else {
                    pins & pin != 0
                }
            };
            let mut value = |reg, index| {
                step(&mut s, ops[index], 1, 1);
                match reg {
                    1 => s.s.x,
                    2 => s.s.y,
                    _ => (s.s.a >> 16) as u16,
                }
            };
            assert_eq!(value(1, 0), if pm(0x20) { 0x7000 } else { 2 });
            assert_eq!(
                value(2, 1),
                if pm(0x20) || pins == 0 {
                    0x7001
                } else {
                    0xffff
                }
            );
            assert_eq!(value(3, 2), if pm(0x40) { 0x7002 } else { 0xffff });
            assert_eq!(value(1, 3), if pm(0x40) { 0x7003 } else { 0x1234 });
            assert_eq!(value(2, 4), 0x7004);
            assert_eq!(value(3, 5), 0xffff); // Baseline EXT5 read fallback.
            assert_eq!(s.s.status, if pm(0x20) { 2 } else { 0 });
            for (i, enabled) in [
                pm(0x20),
                pm(0x20),
                pm(0x40),
                pm(0x40),
                true,
                pins & 0x20 != 0,
            ]
            .into_iter()
            .enumerate()
            {
                step(&mut s, ops[i + 6], 1, 1);
                assert_eq!(data_dram(&s, i + 16), if enabled { 0xffff } else { 0 });
            }
            if !pm(0x40) {
                assert_eq!(read(&mut s, 0xa1_5002), 0xffff);
                assert_eq!(read(&mut s, 0xa1_5004) & 1, 1);
                assert_eq!(read(&mut s, 0xa1_5004) & 1, 0);
            }
        }
    }
    let irom = media(&[0x001b, 0x0028, 0x00b1, 0x0038]);
    let mut s = start(&irom, &[], Config::BASELINE);
    write(&mut s, 0xa1_5002, 0x4961);
    step(&mut s, 0x001b, 1, 1);
    assert_eq!((s.s.x, s.s.status), (0x4961, 2));
    step(&mut s, 0x0028, 1, 1);
    assert_eq!((s.s.y, s.s.status), (2, 0));
    step(&mut s, 0x00b1, 1, 1);
    assert_eq!(
        s.host_peek(&req(0xa1_5004, CycleKind::Read, Size::Word, 0))
            .data,
        1
    );
    step(&mut s, 0x0038, 1, 1);
    assert_eq!(s.s.status, 1);
    assert_eq!(read(&mut s, 0xa1_5004), 1);
    assert_eq!(read(&mut s, 0xa1_5004), 0);
    write(&mut s, 0xa1_5000, 0);
    assert_eq!(read(&mut s, 0xa1_5004), 2);
}

fn data_dram(svp: &Svp<'_>, index: usize) -> u16 {
    word(svp.dram.bytes(), index)
}

#[test]
fn pmc_models_wrap_displacement_and_armed_nonblind() {
    let mut rom = [0; 4];
    put(&mut rom, 0, 0xdead);
    let irom = media(&[
        0x001e, 0x002e, 0x000f, 0x08e0, 0xffff, 0x000f, 0x00c1, 0x001c,
    ]);
    for (pmc_readback, expected) in [
        (PmcReadback::RotateWord, 0x2341),
        (PmcReadback::DuplicateMiddleNibble, 0x2343),
        (PmcReadback::SwapByteNibbles, 0x2143),
    ] {
        let mut s = start(
            &irom,
            &rom,
            Config {
                pmc_readback,
                custom_step: true,
                ..Config::BASELINE
            },
        );
        pm_program(&mut s, 0xc, 0x1234, 0x3818, true);
        step(&mut s, 0x001e, 1, 1);
        step(&mut s, 0x002e, 1, 1);
        assert_eq!((s.s.x, s.s.y), (0x1234, expected));
        step(&mut s, 0x000f, 1, 1);
        step(&mut s, 0x08e0, 2, 2);
        step(&mut s, 0x000f, 1, 1);
        step(&mut s, 0x00c1, 1, 1);
        assert_eq!(s.s.writes[4].cursor, 0x18_1233);
        assert_eq!(data_dram(&s, 0x1234), 0x1234);
        // An armed non-blind read performs the old read descriptor.
        s.s.pmc.phase = crate::state::PmcPhase::Armed;
        s.s.pmc.address = 0x1111;
        s.s.pmc.mode = 0x0818;
        step(&mut s, 0x001c, 1, 1);
        assert_eq!(s.s.x, 0xdead);
        assert_eq!(s.s.reads[4].cursor, 0);
    }
    for preserve_pm_bus_bit in [false, true] {
        let mut s = start(
            &irom,
            &[],
            Config {
                preserve_pm_bus_bit,
                ..Config::BASELINE
            },
        );
        pm_program(&mut s, 0xc, 0, 0x8810, true);
        s.s.pc = 0xfc06;
        step(&mut s, 0x00c1, 1, 1);
        assert_eq!(
            s.s.writes[4].cursor,
            if preserve_pm_bus_bit {
                0x1f_ffff
            } else {
                0x0f_ffff
            }
        );
    }
}

#[test]
fn pm_program_space_overlay_writes_and_reads() {
    let irom = media(&[0x001c, 0x00c2, 0x001c, 0x4a30, 0x00c2, 0x001c]);
    let mut rom = std::vec![0; 0x1f_802];
    put(&mut rom, 0xfc00, 0x7a5d);
    let mut s = start(&irom, &rom, Config::BASELINE);
    pm_program(&mut s, 0xc, 0xfc00, 0x0800, false);
    step(&mut s, 0x001c, 1, 1);
    assert_eq!(s.s.x, 0x7a5d);
    assert_eq!(s.s.reads[4].cursor, 0x00_fc01);
    pm_program(&mut s, 0xc, 0x8000, 0x081c, true);
    s.s.y = 0xa55a;
    step(&mut s, 0x00c2, 1, 1);
    assert_eq!(word(s.iram.bytes(), 0), 0xa55a);
    assert_eq!(s.s.writes[4].cursor, 0x1c_8001);
    pm_program(&mut s, 0xc, 0x8000, 0x001c, false);
    step(&mut s, 0x001c, 1, 1);
    assert_eq!(s.s.x, 0xa55a);
    s.s.a = 0xfc00_0000;
    step(&mut s, 0x4a30, 3, 3);
    assert_eq!(s.s.a >> 16, 0x001c);
    pm_program(&mut s, 0xc, 0xfc00, 0, true);
    step(&mut s, 0x00c2, 1, 1); // ROM write keeps the array unchanged.
    pm_program(&mut s, 0xc, 0xfc00, 0, false);
    step(&mut s, 0x001c, 1, 1);
    assert_eq!(s.s.x, 0x7a5d);
}

#[test]
fn host_rom_requires_a_complete_word_inside_the_window() {
    let irom = media(&[]);
    let mut rom = std::vec![0; 0x20_0002];
    rom[0x1f_fffe..].copy_from_slice(&[0x91, 0x5d, 0x33, 0x44]);
    let s = start(&irom, &rom, Config::BASELINE);
    for address in [0x1f_fffe, 0x1f_ffff] {
        let bytes = s.host_rom(address).unwrap();
        let sample = s.host_peek(&req(address, CycleKind::Read, Size::Byte, 0));
        assert_eq!(sample.data, u16::from(bytes[address as usize]));
    }
    assert!(s.host_rom(0x20_0000).is_none());
    let short = start(&irom, &rom[..0x1f_ffff], Config::BASELINE);
    for address in [0x1f_fffe, 0x1f_ffff] {
        assert!(short.host_rom(address).is_none());
        let sample = short.host_peek(&req(address, CycleKind::Read, Size::Byte, 0));
        assert_eq!((sample.data, sample.mask), (0xff, 0xff));
    }
}

#[test]
fn host_decode_lanes_cells_and_halt_models() {
    let irom = media(&[0x0000]);
    let mut s = start(&irom, &[0x91, 0x5d], Config::BASELINE);
    assert_eq!(read(&mut s, 0), 0x915d);
    write(&mut s, 0, 0);
    assert_eq!(read(&mut s, 0), 0x915d);
    for address in [
        0x20_0000, 0x2f_fffe, 0x38_0000, 0x38_fffe, 0x40_0000, 0xa1_5010,
    ] {
        assert!(
            !s.host_peek(&req(address, CycleKind::Read, Size::Word, 0))
                .acknowledged
        );
    }
    for address in [0x3b_0000, 0x3f_fffe] {
        assert_eq!(read(&mut s, address), 0xffff);
    }
    for address in [0xa1_5006, 0xa1_5008, 0xa1_500a, 0xa1_500c, 0xa1_500e] {
        let response = s.host_peek(&req(address, CycleKind::Read, Size::Word, 0));
        assert!(response.acknowledged);
        assert_eq!(response.mask, 0);
        if address != 0xa1_5006 {
            write(&mut s, address, 0x000a);
        }
    }
    step(&mut s, 0, 1, 1);
    for (address, mask, data) in [(0x30_0004, 0, 0x12), (0x36_0005, 0, 0x3a)] {
        assert_eq!(
            s.host_effect(&req(address, CycleKind::Write, Size::Byte, data))
                .mask,
            mask
        );
    }
    for mirror in [0x30_0004, 0x32_0004, 0x34_0004, 0x36_0004] {
        assert_eq!(read(&mut s, mirror), 0x123a);
        assert_eq!(
            s.host_peek(&req(mirror + 1, CycleKind::Read, Size::Byte, 0))
                .data,
            0x3a
        );
    }
    let rmw = req(0x30_0031, CycleKind::RmwRead, Size::Byte, 0);
    assert_eq!(s.host_effect(&rmw).mask, 0xff);
    let rmw = req(0x30_0031, CycleKind::RmwWrite, Size::Byte, 0x81);
    assert!(s.host_effect(&rmw).acknowledged);
    assert_eq!(read(&mut s, 0x30_0030), 0x0081);
    write(&mut s, 0x30_0100, 0x9b85);
    write(&mut s, 0x30_0102, 0xdaa7);
    for (base, other) in [(0x39_0000, 0x80), (0x3a_0000, 0x40)] {
        assert_eq!(read(&mut s, base + 4), 0x9b85);
        assert_eq!(read(&mut s, base + 6), 0xdaa7);
        assert_eq!(read(&mut s, base + other), 0x123a);
        assert_eq!(
            s.host_peek(&req(base + 5, CycleKind::Read, Size::Byte, 0))
                .data,
            0x85
        );
        write(&mut s, base + 4, 0);
        assert_eq!(read(&mut s, base + 4), 0x9b85);
    }
    for halt in [Halt::ExactWord, Halt::LowNibble, Halt::Ignore] {
        let mut s = start(
            &irom,
            &[],
            Config {
                halt,
                host_upper_dram_write: false,
                ..Config::BASELINE
            },
        );
        write(&mut s, 0x30_0000, 0x1188);
        s.host_effect(&req(0x30_0000, CycleKind::Write, Size::Byte, 0xfb));
        assert_eq!(read(&mut s, 0x30_0000), 0x1188);
        write(&mut s, 0xa1_5006, 0x100a);
        assert_eq!(tick(&mut s) == Event::Halted, halt == Halt::LowNibble);
        write(&mut s, 0xa1_5006, 0x000a);
        assert_eq!(tick(&mut s) == Event::Halted, halt != Halt::Ignore);
        write(&mut s, 0xa1_5006, 0);
        step(&mut s, 0, 1, 1);
    }
}

#[test]
fn dma_delay_persists_and_qualified_beats_only() {
    let irom = media(&[]);
    let mut s = start(&irom, &[0x12, 0x34, 0x56, 0x78], Config::BASELINE);
    write(&mut s, 0x30_0000, 0xcafe);
    write(&mut s, 0x30_0002, 0xabcd);
    write(&mut s, 0x30_0004, 0xfedc);
    let dma = |s: &mut Svp<'_>, addr| {
        s.dma_source(&req(addr, CycleKind::Read, Size::Word, 0))
            .data
    };
    assert_eq!(
        [
            dma(&mut s, 0x30_0000),
            dma(&mut s, 0x30_0002),
            dma(&mut s, 0x30_0004)
        ],
        [0, 0xcafe, 0xabcd]
    );
    assert_eq!(read(&mut s, 0), 0x1234);
    assert_eq!(dma(&mut s, 0x20_0000), 0);
    assert_eq!(dma(&mut s, 0x39_0000), 0xcafe);
    assert_eq!(
        s.dma_source(&req(0, CycleKind::Read, Size::Byte, 0)).data,
        0x12
    );
    assert_eq!(dma(&mut s, 0), 0xfedc);
    assert_eq!(dma(&mut s, 2), 0x1234);
    assert_eq!(dma(&mut s, 0x36_0000), 0x5678);
    let mut s = start(
        &irom,
        &[],
        Config {
            dma_cells: true,
            ..Config::BASELINE
        },
    );
    write(&mut s, 0x30_0100, 0xeeba);
    assert_eq!(dma(&mut s, 0x39_0004), 0);
    assert_eq!(dma(&mut s, 0x3a_0004), 0xeeba);
}

#[test]
fn reset_executes_supplied_boot_and_interrupt_vectors() {
    // A small independent boot program demonstrates the mechanism. The
    // caller's IROM is responsible for the actual header checks and handlers.
    let mut irom = media(&[
        0x0840, 0, 0x08e0, 0x8000, 0x08e0, 0x081c, 0x00c0, 0x08c0, 0x0810, 0x08c0, 0x1234, 0x4c00,
        0,
    ]);
    put(&mut irom, 0x3fd, 0xfc10);
    put(&mut irom, 0x3fe, 0xfc11);
    put(&mut irom, 0x3ff, 0xfc12);
    for offset in 0x10..=0x12 {
        put(&mut irom, offset, 0x0065);
    }
    assert!(Svp::new(Config::BASELINE, &[], &irom[1..], PATH, 0).is_err());
    let mut s = start(&irom, &[], Config::BASELINE);
    for (opcode, slots) in [
        (0x0840, 2),
        (0x08e0, 2),
        (0x08e0, 2),
        (0x00c0, 1),
        (0x08c0, 2),
        (0x08c0, 2),
        (0x4c00, 2),
        (0x0810, 2),
    ] {
        step(&mut s, opcode, slots, u64::from(slots));
    }
    assert_eq!((s.s.x, s.s.pc), (0x1234, 2));
    s.interrupt(0b111);
    step(&mut s, 0, 1, 1);
    for line in 0..3 {
        s.s.st |= 0x80;
        assert_eq!(tick(&mut s), Event::Interrupt(line));
        assert_eq!(
            (s.s.pc, s.s.depth, s.s.stack[0], s.s.st & 0x80),
            (0xfc10 + u16::from(line), 1, 3, 0)
        );
        step(&mut s, 0x0065, 2, 2);
        assert_eq!((s.s.pc, s.s.depth), (3, 0));
    }
    for retain_on_reset in [false, true] {
        let mut s = start(
            &irom,
            &[],
            Config {
                retain_on_reset,
                ..Config::BASELINE
            },
        );
        write(&mut s, 0x30_0000, 0xcafe);
        write(&mut s, 0xa1_5006, 0x000a);
        s.s.st |= 0x80;
        s.interrupt(7);
        assert_eq!(tick(&mut s), Event::Halted);
        s.reset();
        let edge = s.next_edge().edge;
        assert_eq!(s.clock(edge, |_| true), Event::Outside);
        assert_eq!(tick(&mut s), Event::Reset);
        assert_eq!((s.s.pc, s.s.st & 0x80, s.s.pending), (0xfc00, 0, 0));
        assert_eq!(
            read(&mut s, 0x30_0000),
            if retain_on_reset { 0xcafe } else { 0 }
        );
    }
}

const IDENTITY: MachineIdentity<'static> = MachineIdentity {
    fingerprint: [0; 16],
    behaviour_epoch: 0,
    tables: 0,
    continuations: &[],
    host_event_capacity: 0,
};

fn save(machine: &Synced<Svp<'_>>) -> Vec<u8> {
    let mut bytes = std::vec![0; top_state::size_bound(machine)];
    let mut scratch = Scratch::new(Scalars::power(0));
    encode(machine, Form::Positional, &mut bytes[..], &mut scratch).unwrap();
    bytes
}

fn restore(machine: &mut Synced<Svp<'_>>, bytes: &[u8]) {
    let mut scratch = Scratch::new(Scalars::power(0));
    decode(machine, Form::Positional, bytes, &mut scratch).unwrap();
}

#[test]
fn boot_without_irom_roundtrips_in_the_rejection_loop_and_default_handler() {
    for accepted in [false, true] {
        let mut rom = std::vec![0; 0x1000];
        if accepted {
            put(&mut rom, 0xe4, 0x5356);
            put(&mut rom, 0xe7, 0x0010); // IRAM NOPs
        }
        let machine = |id| {
            Synced::new(
                Svp::without_irom(Config::BASELINE, rom.clone(), PATH, 0),
                NonZeroU64::new(id).unwrap(),
                &IDENTITY,
            )
            .unwrap()
        };
        let (mut a, mut b) = (machine(1), machine(2));
        assert_eq!(tick(&mut a.sys), Event::Reset);
        if accepted {
            a.sys.s.st |= 0x80;
            a.sys.interrupt(1);
        }
        // Covers the nine-clock handler path or three turns of the loop.
        for _ in 0..9 {
            a.set_cut(a.sys.next_edge());
            let saved = save(&a);
            restore(&mut b, &saved);
            assert_eq!(save(&b), saved);
            assert_eq!(tick(&mut a.sys), tick(&mut b.sys));
        }
        a.set_cut(a.sys.next_edge());
        b.set_cut(b.sys.next_edge());
        assert_eq!(save(&a), save(&b));
        assert_eq!(a.sys.s.pc, if accepted { 0x0010 } else { 0xfc00 });
    }
}

#[test]
fn denied_effects_resume_without_repeating_reads_or_mailbox_clear() {
    let irom = media(&[0x00c8, 0x00cc]);
    let mut s = start(&irom, &[], Config::BASELINE);
    pm_program(&mut s, 0xc, 0x1234, 0x0818, true);
    pm_program(&mut s, 0xc, 0x4321, 0x0818, false);
    write(&mut s, 0xa1_5000, 0x1205);
    let at = s.next_edge();
    let Event::Waiting(request) = s.clock(u64::MAX, |_| false) else {
        panic!("expected blocked write")
    };
    assert_eq!(
        request,
        Request {
            resource: Resource::Dram,
            kind: CycleKind::Write,
            word: 0x18_1234,
            data: 2,
            at
        }
    );
    assert_eq!(s.s.status, 0);
    assert_eq!(s.s.writes[4].cursor, 0x18_1234);
    write(&mut s, 0xa1_5000, 0x4355);
    let mut machine = Synced::new(s, NonZeroU64::MIN, &IDENTITY).unwrap();
    machine.set_cut(at);
    let before = save(&machine);
    let mut copy = Synced::new(
        start(&irom, &[], Config::BASELINE),
        NonZeroU64::new(2).unwrap(),
        &IDENTITY,
    )
    .unwrap();
    restore(&mut copy, &before);
    assert_eq!(save(&copy), before);
    for s in [&mut machine.sys, &mut copy.sys] {
        let at = s.next_edge();
        assert_eq!(
            s.clock(at.edge, |_| panic!("exclusive cut")),
            Event::Outside
        );
        assert_eq!(
            s.clock(u64::MAX, |actual| {
                assert_eq!(actual, Request { at, ..request });
                true
            }),
            Event::Instruction {
                opcode: 0x00c8,
                slots: 1
            }
        );
        assert_eq!(s.s.status, 2);
        assert_eq!(s.s.writes[4].cursor, 0x18_1235);
        assert_eq!(data_dram(s, 0x1234), 2);
        write(s, 0x30_8642, 0x4567);
        let mut accesses = Vec::new();
        assert!(matches!(
            s.clock(u64::MAX, |request| {
                accesses.push(request);
                request.kind == CycleKind::Read
            }),
            Event::Waiting(_)
        ));
        assert_eq!(accesses.len(), 2);
        assert_eq!(s.s.reads[4].cursor, 0x18_4322);
        assert_eq!(s.s.writes[4].cursor, 0x18_1235);
        write(s, 0x30_8642, 0x9999);
        assert_eq!(
            s.clock(u64::MAX, |request| {
                assert_eq!(request.kind, CycleKind::Write);
                true
            }),
            Event::Instruction {
                opcode: 0x00cc,
                slots: 1
            }
        );
        assert_eq!(data_dram(s, 0x1235), 0x4567);
    }
    assert_eq!(save(&machine), save(&copy));
}

fn rng(state: &mut u32) -> u32 {
    *state ^= *state << 13;
    *state ^= *state >> 17;
    *state ^= *state << 5;
    *state
}

#[test]
fn all_first_words_execute_or_report_unresolved_without_a_guest_panic() {
    let irom = media(&[]);
    let mut s = start(&irom, &[], Config::BASELINE);
    let mut seed = 0xe9da_f0b4;
    for op in 0..=u16::MAX {
        s.s = Scalars::power(7);
        s.s.pipe = crate::Pipeline::at(crate::Phase::Boundary);
        s.s.a = rng(&mut seed);
        let [lo, hi, _, _] = rng(&mut seed).to_le_bytes();
        s.s.x = u16::from_le_bytes([lo, hi]);
        s.s.y = op;
        s.s.st = op & !0x0c98; // Hold RB=0 and keep IE and input bits clear.
        s.s.pointers = [rng(&mut seed).to_le_bytes()[0]; 8];
        s.s.depth = rng(&mut seed).to_le_bytes()[0] % 7;
        assert!(s.iram.set16w(0, op));
        assert!(s.iram.set16w(1, 0x1000));
        let outcome = (0..18)
            .map(|_| {
                let event = tick(&mut s);
                Svp::validate(&s.s, &Config::BASELINE).unwrap();
                event
            })
            .find(|event| matches!(event, Event::Instruction { .. } | Event::Unresolved(_)));
        assert!(outcome.is_some(), "{op:04x}");
    }
}

#[test]
fn random_programs_and_state_roundtrip_at_arbitrary_dsp_edges() {
    let mut seed = 0xa018_6fa4;
    let mut rom = std::vec![0; 0x2_0000];
    for chunk in rom.chunks_exact_mut(4) {
        chunk.copy_from_slice(&rng(&mut seed).to_be_bytes());
    }
    let mut irom = media(&[]);
    for chunk in irom.chunks_exact_mut(4) {
        chunk.copy_from_slice(&rng(&mut seed).to_be_bytes());
    }
    put(&mut irom, 0x3fc, 0x7000);
    let mut a = Synced::new(
        start(&irom, &rom, Config::BASELINE),
        NonZeroU64::MIN,
        &IDENTITY,
    )
    .unwrap();
    let mut b = Synced::new(
        start(&irom, &rom, Config::BASELINE),
        NonZeroU64::new(2).unwrap(),
        &IDENTITY,
    )
    .unwrap();
    for batch in 0..128 {
        if batch % 16 == 0 {
            a.sys.reset();
            assert_eq!(tick(&mut a.sys), Event::Reset);
            a.sys.s.a = rng(&mut seed);
            a.sys.s.pointers = rng(&mut seed).to_be_bytes().repeat(2).try_into().unwrap();
            a.sys.s.st = u16::try_from(rng(&mut seed) & 0xf37f).unwrap();
        }
        a.set_cut(a.sys.next_edge());
        let before = save(&a);
        restore(&mut b, &before);
        assert_eq!(save(&b), before);
        for _ in 0..64 {
            let random = rng(&mut seed);
            for machine in [&mut a, &mut b] {
                let s = &mut machine.sys;
                let offset = (random >> 8) & 0x1_fffe;
                let data = u16::try_from(random & 0xffff).unwrap();
                if random & 0x30 == 0 {
                    write(s, 0x30_0000 + offset, data);
                    write(s, 0xa1_5002, data);
                }
                if random & 0xf0 == 0 {
                    s.dma_source(&req(0x30_0000 + offset, CycleKind::Read, Size::Word, 0));
                    s.interrupt(random.to_le_bytes()[0]);
                }
            }
            let grant = |request: Request| (request.word ^ random) & 3 != 0;
            assert_eq!(a.sys.clock(u64::MAX, grant), b.sys.clock(u64::MAX, grant));
        }
        a.set_cut(a.sys.next_edge());
        b.set_cut(b.sys.next_edge());
        assert_eq!(save(&a), save(&b));
    }
}

#[test]
fn selected_isa_and_pm_edge_hypotheses() {
    let irom = media(&[0x1b94, 0x1213, 0x022f, 0x041c, 0x001c, 0x001c]);
    let mut s = start(
        &irom,
        &[],
        Config {
            direct_short_storage: true,
            ignore_rb: true,
            store_rpl: false,
            pm_raster_reads: true,
            pm_iram_reads: false,
            ..Config::BASELINE
        },
    );
    s.s.st = 0x0b;
    s.s.pointers[0] = 0xa7;
    assert!(s.data.set16w(3, 0xabcd));
    for opcode in [0x1b94, 0x1213, 0x022f, 0x041c] {
        step(&mut s, opcode, 1, 1);
    }
    assert_eq!(
        (s.s.x, s.s.y, s.s.pointers[0], data(&s, 0xa7)),
        (0x94, 0xabcd, 0xa8, 0x94)
    );
    pm_program(&mut s, 0xc, 0x0099, 0xc018, false);
    write(&mut s, 0x30_0132, 0xab01);
    step(&mut s, 0x001c, 1, 1);
    assert_eq!((s.s.x, s.s.reads[4].cursor), (0xab01, 0x18_0098));
    pm_program(&mut s, 0xc, 0x8000, 0x001c, false);
    assert!(s.iram.set16w(0, 0x1234));
    step(&mut s, 0x001c, 1, 1);
    assert_eq!(s.s.x, 0xffff);
}

#[test]
fn pmc_partial_programming_preserves_the_other_half() {
    // T RG X.02 single-source lead. The incomplete pair is only consumed
    // by an assignment after the intervening PMC read, not an ordinary AL read.
    let irom = media(&[
        0x08e0, 0x4321, 0x001f, 0x000e, 0x00c0, 0x000e, 0x08e0, 0x1018, 0x00c0,
    ]);
    let mut s = start(&irom, &[], Config::BASELINE);
    pm_program(&mut s, 0xc, 0x1234, 0x0818, true);
    s.s.a = 0x1000_6789;
    step(&mut s, 0x08e0, 2, 2);
    step(&mut s, 0x001f, 1, 1);
    assert_eq!(s.s.x, 0x6789);
    step(&mut s, 0x000e, 1, 1);
    step(&mut s, 0x00c0, 1, 1);
    assert_eq!(
        (s.s.writes[4].cursor, s.s.writes[4].mode),
        (0x18_4321, 0x0800)
    );
    step(&mut s, 0x000e, 1, 1);
    step(&mut s, 0x08e0, 2, 2);
    step(&mut s, 0x00c0, 1, 1);
    assert_eq!(
        (s.s.writes[4].cursor, s.s.writes[4].mode),
        (0x18_4321, 0x1000)
    );
}

#[test]
fn cell_address_basis_and_byte_mailbox() {
    let irom = media(&[0x0018, 0x00b1]);
    let mut s = start(&irom, &[], Config::BASELINE);
    for (base, destination_bits) in [
        (
            0x39_0000,
            [0, 7, 8, 9, 10, 11, 1, 2, 3, 4, 5, 6, 12, 13, 14],
        ),
        (
            0x3a_0000,
            [0, 7, 8, 9, 10, 1, 2, 3, 4, 5, 6, 11, 12, 13, 14],
        ),
    ] {
        for (input, output) in destination_bits.into_iter().enumerate() {
            let address = base + (2 << input);
            let data = u16::try_from(input).unwrap() | 0xf570;
            write(&mut s, 0x30_0000 + (2 << output), data);
            assert_eq!(read(&mut s, address), data, "{address:06x}");
        }
    }
    for (address, data) in [(0xa1_5000, 0x81), (0xa1_5003, 0x57)] {
        s.host_effect(&req(address, CycleKind::Write, Size::Byte, data));
    }
    assert_eq!(read(&mut s, 0xa1_5000), 0x8157);
    step(&mut s, 0x0018, 1, 1);
    assert_eq!(s.s.x, 2);
    step(&mut s, 0x00b1, 1, 1);
    assert_eq!(
        s.host_effect(&req(0xa1_5005, CycleKind::Read, Size::Byte, 0))
            .data,
        1
    );
    assert_eq!(read(&mut s, 0xa1_5004), 0);
    write(&mut s, 0xa1_5004, 0x1234);
    assert_eq!(read(&mut s, 0xa1_5004), 0);
}

#[test]
fn hardware_clock_golden() {
    // Synthetic NOP/branch loop. Goldens captured before clock changes on
    // origin/main 32f43b2c (2026-12-10), using the existing scalar encoding.
    let irom = media(&[0x0000, 0x4c00, 0xfc00]);
    let mut svp = Svp::new(Config::BASELINE, &[], &irom, PATH, 0).unwrap();
    for (before, expected) in [
        (3420 * 262, 0x2af6_4a30_87e1_fd83),
        (3420 * 524, 0xed9a_175e_b780_6335),
    ] {
        while svp.next_edge().edge < before {
            svp.clock(before, |_| true);
        }
        assert_eq!(
            top_state::scalar_hash(PATH, Svp::CHUNK, &svp.scalars()),
            expected
        );
    }
}

#[test]
fn clock_multiplier_scales_instructions_per_field() {
    use crate::ClockMultiplier::{Double, Hardware, OneAndHalf, Quadruple, Triple};
    let irom = media(&[0x0000, 0x4c00, 0xfc00]);
    let field = 3420 * 262;
    let mut baseline = 0;
    for multiplier in [Hardware, OneAndHalf, Double, Triple, Quadruple] {
        let config = Config {
            clock_multiplier: multiplier,
            ..Config::BASELINE
        };
        let mut svp = Svp::new(config, &[], &irom, PATH, 0).unwrap();
        let mut instructions = 0_u64;
        for before in [field, field * 2] {
            instructions = 0;
            while svp.next_edge().edge < before {
                if matches!(svp.clock(before, |_| true), Event::Instruction { .. }) {
                    instructions += 1;
                }
            }
        }
        if multiplier == Hardware {
            baseline = instructions;
        }
        // A field can cut the three-clock loop at either of its instructions.
        assert!((instructions * 2).abs_diff(baseline * multiplier as u64) <= 4);
        assert!(svp.next_edge().edge >= field * 2);
    }
}

#[test]
fn accelerated_clock_phase_survives_split_restore_reset_and_denial() {
    use crate::ClockMultiplier::{Double, OneAndHalf, Quadruple, Triple};
    let irom = media(&[0x0000, 0x4c00, 0xfc00]);
    for multiplier in [OneAndHalf, Double, Triple, Quadruple] {
        let config = Config {
            clock_multiplier: multiplier,
            ..Config::BASELINE
        };
        let mut svp = Svp::new(config, &[0; 2050], &irom, PATH, 19).unwrap();
        let mut restored = Svp::new(config, &[], &irom, PATH, 19).unwrap();
        for before in 20..200 {
            while svp.next_edge().edge < before {
                svp.clock(before, |_| true);
            }
            let saved = svp.scalars();
            Svp::validate(&saved, svp.config()).unwrap();
            restored.load_scalars(&saved);
            assert_eq!(
                svp.clock(before + 1, |_| true),
                restored.clock(before + 1, |_| true)
            );
            assert_eq!(
                top_state::scalar_hash(PATH, Svp::CHUNK, &svp.scalars()),
                top_state::scalar_hash(PATH, Svp::CHUNK, &restored.scalars())
            );
        }
        let before = svp.next_edge();
        svp.reset();
        assert_eq!(svp.next_edge(), before);
        assert_eq!(svp.clock(u64::MAX, |_| false), Event::Reset);
        // Force an external opcode fetch after the internal vector read.
        // Denial consumes a clock without changing PC or the pending fetch.
        svp.s.pc = 0x0400;
        let pc = svp.scalars().pc;
        let waiting_at = loop {
            let at = svp.next_edge();
            if matches!(svp.clock(u64::MAX, |_| false), Event::Waiting(_)) {
                break at;
            }
        };
        assert_eq!(svp.scalars().pc, pc);
        assert_eq!(svp.next_edge().edge, multiplier.after(waiting_at.edge));
        assert!(matches!(
            svp.clock(u64::MAX, |_| true),
            Event::Instruction { .. }
        ));
    }
}

/// Split an external LDI at every tick through the two fetches and the
/// denied PM write. An interrupt arriving at the split must wait until
/// after the write, even if an opcode fetch still has four clocks left.
#[test]
fn split_rom_fetches_match_clock() {
    let irom = media(&[]);
    let mut rom = std::vec![0; 0x804];
    put(&mut rom, 0x400, 0x08c0); // LDI PM4, immediate
    put(&mut rom, 0x401, 0xbeef);
    let build = || {
        let mut s = start(&irom, &rom, Config::BASELINE);
        pm_program(&mut s, 0xc, 0x1234, 0x0818, true);
        s.s.pc = 0x0400;
        s.s.st = crate::dsp::IE;
        s
    };
    for split in 1..=12 * DSP_TICKS {
        let (mut one, mut many) = (build(), build());
        let start = one.next_edge().edge;
        // Deny the fifth clock of both fetches, then the write on the
        // same edge as the successful extension fetch.
        let allow = |r: Request| {
            !matches!(
                (r.kind, (r.at.edge - start) / DSP_TICKS),
                (CycleKind::Fetch, 4 | 10) | (CycleKind::Write, 11)
            )
        };
        for before in [start + split, start + 13 * DSP_TICKS] {
            let mut expected = Vec::new();
            let mut edges = 0;
            while one.next_edge().edge < before {
                one.clock(before, |r| {
                    expected.push(r);
                    allow(r)
                });
                edges += 1;
            }
            let mut actual = Vec::new();
            let batch = many.run(before, false, |r| {
                actual.push(r);
                allow(r)
            });
            assert_eq!(batch.edges, edges, "split {split}");
            assert_eq!(actual, expected, "split {split}");
            assert_eq!(
                top_state::scalar_hash(PATH, Svp::CHUNK, &many.s),
                top_state::scalar_hash(PATH, Svp::CHUNK, &one.s),
                "split {split}"
            );
            assert_eq!(many.dram.bytes(), one.dram.bytes(), "split {split}");
            if before == start + split {
                one.interrupt(1);
                many.interrupt(1);
            }
        }
        assert_eq!(data_dram(&many, 0x1234), 0xbeef);
        assert_eq!(many.s.writes[4].cursor, 0x18_1235);
        assert_eq!(tick(&mut many), Event::Interrupt(0));
    }
}

/// The two reservations expire independently, including between DSP clocks.
/// A successful PM read followed by a stalled write must advance only once.
#[test]
fn reserved_bus_matches_single_edges_at_every_cut() {
    let irom = media(&[]);
    let mut rom = std::vec![0; 0x810];
    put(&mut rom, 0, 0xabcd);
    put(&mut rom, 0x400, 0x00cc); // LD PM4,PM4
    put(&mut rom, 0x401, 0x4c00); // BRA $0400
    put(&mut rom, 0x402, 0x0400);
    let build = || {
        let mut s = start(&irom, &rom, Config::BASELINE);
        pm_program(&mut s, 0xc, 0, 0x0800, false);
        pm_program(&mut s, 0xc, 0, 0x0818, true);
        s.s.pc = 0x0400;
        s
    };
    for split in 1..=34 * DSP_TICKS {
        let (mut one, mut many) = (build(), build());
        let start = one.next_edge().edge;
        let free = |r: Request| match r.resource {
            Resource::Rom | Resource::RomOverlay => start + 9 * DSP_TICKS + 1,
            Resource::Dram => start + 20 * DSP_TICKS,
        };
        for before in [start + split, start + 35 * DSP_TICKS] {
            let mut expected = Vec::new();
            let mut edges = 0;
            while one.next_edge().edge < before {
                one.clock(before, |r| {
                    let granted = r.at.edge >= free(r);
                    if granted {
                        expected.push(r);
                    }
                    granted
                });
                edges += 1;
            }
            let mut actual = Vec::new();
            let batch = many.run_reserved(before, false, |r| {
                let at = free(r);
                if r.at.edge >= at {
                    actual.push(r);
                }
                at
            });
            assert_eq!(batch.edges, edges, "split {split}");
            assert_eq!(actual, expected, "split {split}");
            assert_eq!(
                std::format!("{:?}", many.scalars()),
                std::format!("{:?}", one.scalars()),
                "split {split}"
            );
            assert_eq!(many.dram.bytes(), one.dram.bytes(), "split {split}");
        }
        assert_eq!(data_dram(&many, 0), 0xabcd);
    }
}

/// An open reservation only promises denial until the scheduler cut.
/// Re-query on resume, even if the previous release was unknown.
#[test]
fn reserved_pm_read_rechecks_an_open_wait_after_the_cut() {
    let irom = media(&[0x001c]); // LD X,PM4
    let rom = [0x12, 0x34];
    for clock_multiplier in [
        crate::ClockMultiplier::Hardware,
        crate::ClockMultiplier::Double,
    ] {
        let config = Config {
            clock_multiplier,
            ..Config::BASELINE
        };
        let mut one = start(&irom, &rom, config);
        let mut many = start(&irom, &rom, config);
        let cut = one.next_edge().edge + 100;
        let mut edges = 0;
        while one.next_edge().edge < cut {
            assert!(matches!(one.clock(cut, |_| false), Event::Waiting(_)));
            edges += 1;
        }
        let mut attempts = 0;
        let batch = many.run_reserved(cut, false, |_| {
            attempts += 1;
            u64::MAX
        });
        assert_eq!(batch.edges, edges);
        let fold = !cfg!(feature = "svp-reference")
            && clock_multiplier == crate::ClockMultiplier::Hardware;
        assert_eq!(attempts, if fold { 1 } else { edges });
        assert_eq!(many.next_edge(), one.next_edge());
        let before = one.next_edge().edge + 1;
        assert!(matches!(
            one.clock(before, |_| true),
            Event::Instruction { .. }
        ));
        assert_eq!(many.run_reserved(before, false, |_| 0).edges, 1);
        assert_eq!(many.s.x, 0x1234);
        assert_eq!(
            std::format!("{:?}", many.scalars()),
            std::format!("{:?}", one.scalars())
        );
    }
}

/// `run` must equal one `clock` per edge at every cut, with the same requests
/// in the same order, over random programs, bounds, denials and host beats.
#[test]
#[allow(clippy::too_many_lines)] // One differential driver for both paths.
fn run_equals_single_edges_at_every_bound() {
    use crate::ClockMultiplier::{Double, Hardware, OneAndHalf};
    let mut seed = 0x51f0_a3c7;
    let mut rom = std::vec![0; 0x2_0000];
    for chunk in rom.chunks_exact_mut(4) {
        chunk.copy_from_slice(&rng(&mut seed).to_be_bytes());
    }
    let mut irom = media(&[]);
    for chunk in irom.chunks_exact_mut(4) {
        chunk.copy_from_slice(&rng(&mut seed).to_be_bytes());
    }
    put(&mut irom, 0x3fc, 0x7000);
    let entries = [
        0x0000, 0x0010, 0x03f0, 0x0400, 0x7000, 0xfbf0, 0xfc00, 0xfff0,
    ];
    let mut reached = [false; 6];
    for round in 0..384_usize {
        let config = Config {
            clock_multiplier: [Hardware, Hardware, OneAndHalf, Double][round % 4],
            ..Config::BASELINE
        };
        let supplied = round % 8 < 5;
        let build = || {
            if supplied {
                Svp::new(config, &rom, &irom, PATH, 0).unwrap()
            } else {
                Svp::without_irom(config, rom.clone(), PATH, 0)
            }
        };
        let (mut one, mut many) = (build(), build());
        let overlay = round % 3 != 0;
        let st = u16::try_from(rng(&mut seed) & 0xf3e7).unwrap();
        let pointers: [u8; 8] = rng(&mut seed).to_be_bytes().repeat(2).try_into().unwrap();
        let code: Vec<u16> = (0..0x400)
            .map(|_| u16::try_from(rng(&mut seed) >> 16).unwrap())
            .collect();
        let mut before = 0;
        for window in 0..96 {
            let random = rng(&mut seed);
            for s in [&mut one, &mut many] {
                if window == 1 {
                    s.s.st = st;
                    s.s.pointers = pointers;
                    s.s.pc = entries[round / 8 % entries.len()];
                    s.s.pipe = crate::Pipeline::at(crate::Phase::Boundary);
                    for (i, value) in code.iter().enumerate() {
                        assert!(s.iram.set16w(i, *value));
                    }
                }
                if random % 8 == 0 {
                    write(s, 0x30_0000 + (random >> 8 & 0x1_fffe), 0x0100);
                    write(s, 0xa1_5002, 0x55aa);
                    s.interrupt(random.to_le_bytes()[3]);
                }
                // Stop for one window in 32, then resume.
                if random & 31 == 9 {
                    write(s, 0xa1_5006, 0x000a);
                } else if s.s.halted {
                    write(s, 0xa1_5006, 0);
                }
                if random & 63 == 11 {
                    s.reset();
                }
            }
            before += u64::from(random >> 24);
            let allow =
                |r: &Request| (r.word ^ random ^ u32::try_from(r.at.edge / 7).unwrap()) & 3 != 0;
            let (mut asked, mut expected) = (Vec::new(), crate::Batch::default());
            while one.next_edge().edge < before {
                let halted = one.s.halted;
                let event = one.clock_with_irom_overlay(before, overlay, |r| {
                    asked.push(r);
                    allow(&r)
                });
                expected.edges += 1;
                reached[0] |= halted;
                reached[1] |= matches!(event, Event::Waiting(_));
                reached[2] |= matches!(event, Event::Interrupt(_));
                reached[3] |= matches!(event, Event::Unresolved(_));
                match event {
                    Event::Reset => expected.reset = true,
                    Event::MissingIrom { .. } => {
                        expected.missing_irom = true;
                        break;
                    }
                    _ => {}
                }
            }
            reached[4] |= expected.reset;
            reached[5] |= expected.missing_irom;
            let mut requests = Vec::new();
            let batch = many.run(before, overlay, |r| {
                requests.push(r);
                allow(&r)
            });
            assert_eq!(batch, expected, "round {round} window {window}");
            assert_eq!(requests, asked, "round {round} window {window}");
            assert_eq!(
                std::format!("{:?}", many.scalars()),
                std::format!("{:?}", one.scalars()),
                "round {round} window {window}"
            );
            Svp::validate(&many.s, many.config()).unwrap();
            for (a, b) in [
                (&one.data, &many.data),
                (&one.iram, &many.iram),
                (&one.dram, &many.dram),
            ] {
                assert!(a.bytes() == b.bytes(), "round {round} window {window}");
            }
            if expected.missing_irom {
                break;
            }
        }
    }
    assert_eq!(reached, [true; 6], "cases reached");
}

#[test]
fn instruction_start_excludes_reset_halt_interrupt_and_fetch_retries() {
    let mut irom = media(&[]);
    put(&mut irom, 0x3fc, 0x0400);
    put(&mut irom, 0x3fd, 0xfc10);
    let mut s = Svp::new(Config::BASELINE, &[0; 0x802], &irom, PATH, 0).unwrap();
    assert_eq!(s.instruction_start(), None);
    assert_eq!(tick(&mut s), Event::Reset);
    write(&mut s, 0xa1_5006, 0x000a);
    assert_eq!(s.instruction_start(), None);
    assert_eq!(tick(&mut s), Event::Halted);
    write(&mut s, 0xa1_5006, 0);
    assert_eq!(s.instruction_start(), Some(0x0400));
    for _ in 0..4 {
        assert_eq!(tick(&mut s), Event::Running);
        assert_eq!(s.instruction_start(), None);
    }
    assert!(matches!(s.clock(u64::MAX, |_| false), Event::Waiting(_)));
    assert_eq!(s.instruction_start(), None);
    assert!(matches!(tick(&mut s), Event::Instruction { .. }));
    s.s.st |= crate::dsp::IE;
    s.interrupt(1);
    assert_eq!(s.instruction_start(), None);
    assert_eq!(tick(&mut s), Event::Interrupt(0));
    assert_eq!(s.instruction_start(), Some(0xfc10));
}

#[test]
fn observed_words_exclude_denied_retries_and_speculative_program_reads() {
    use top_bus::observe::svp::{Access, DRAM, IROM, PROGRAM};
    let irom = media(&[0x00cc, 0x4a30]);
    let mut rom = std::vec![0; 0x1f802];
    put(&mut rom, 0xfc00, 0xaabb);
    let mut s = start(&irom, &rom, Config::BASELINE);
    pm_program(&mut s, 0xc, 0xfc00, 0, false);
    pm_program(&mut s, 0xc, 3, 0x0818, true);
    let mut words = Vec::new();
    let mut record =
        |w: top_bus::observe::svp::Word| words.push((w.access, w.store, w.offset, w.data));
    assert!(matches!(
        s.clock_observed(u64::MAX, false, |r| r.kind == CycleKind::Read, &mut record),
        Event::Waiting(_)
    ));
    assert!(matches!(
        s.clock_observed(u64::MAX, false, |_| true, &mut record),
        Event::Instruction { .. }
    ));
    s.s.a = 0xfc00_0000;
    for _ in 0..3 {
        s.clock_observed(u64::MAX, false, |_| true, &mut record);
    }
    assert_eq!(
        words,
        [
            (Access::Opcode, Some(IROM), 0, 0x00cc),
            (Access::Read, Some(PROGRAM), 0x1f800, 0xaabb),
            (Access::Write, Some(DRAM), 6, 0xaabb),
            (Access::Opcode, Some(IROM), 2, 0x4a30),
            (Access::Read, Some(IROM), 0, 0x00cc),
        ]
    );
}

#[test]
fn observed_overlay_and_host_aliases_use_physical_byte_offsets() {
    use top_bus::observe::{
        MdCartByte,
        svp::{Access, DRAM, PROGRAM},
    };
    let mut rom = std::vec![0; 0x20000];
    put(&mut rom, 0xfc02, 0x0810);
    put(&mut rom, 0xfc03, 0x3456);
    let mut s = Svp::without_irom(
        Config {
            host_upper_dram_write: false,
            ..Config::BASELINE
        },
        rom,
        PATH,
        0,
    );
    assert_eq!(tick(&mut s), Event::Reset);
    s.s.pc = 0xfc02;
    let mut words = Vec::new();
    for _ in 0..11 {
        s.clock_observed(
            u64::MAX,
            true,
            |_| true,
            |w| {
                words.push((w.access, w.store, w.offset, w.data));
            },
        );
    }
    assert_eq!(
        words,
        [
            (Access::Opcode, Some(PROGRAM), 0x1_f804, 0x0810),
            (Access::Extension, Some(PROGRAM), 0x1_f806, 0x3456),
            // The next NOP is a synthetic bootstrap constant, even with overlay enabled.
            (Access::Opcode, None, 0, 0),
        ]
    );
    for address in [0x30_0101, 0x32_0101, 0x39_0005, 0x3a_0005] {
        assert!(matches!(
            s.host_origins(&req(address, CycleKind::Read, Size::Byte, 0))[0],
            MdCartByte::Storage(DRAM, 0x101)
        ));
    }
    for address in [0x30_0000, 0x39_0005] {
        assert!(matches!(
            s.host_origins(&req(address, CycleKind::Write, Size::Byte, 0))[0],
            MdCartByte::IgnoredWrite
        ));
    }
}
