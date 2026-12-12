// SPDX-License-Identifier: MPL-2.0
//! One architectural example for each encoding family. Inputs and expected
//! destinations, flags, transfers and issue minima come from P §§5–7 (S-SH2).
use std::collections::HashSet;
use top_bus::{CycleKind, Size};
use top_sh7604::{
    decode::{Instruction, decode},
    isa::{Action, IsaHypotheses, Registers},
};
const H: IsaHypotheses = IsaHypotheses {
    reverse_mac_bus: false,
    macw_overflow_flag: false,
    untaken_slot: false,
};
fn initial() -> Registers {
    let mut r = [0; 16];
    r[0] = 16;
    r[1] = 0x100;
    r[2] = 0xffff_fff0;
    r[15] = 0x800;
    Registers {
        r,
        pc: 0x1000,
        sr: 0x103,
        pr: 0x108,
        gbr: 0x200,
        vbr: 0x300,
        mach: 1,
        macl: 2,
    }
}
#[derive(Debug, PartialEq)]
struct Beat(CycleKind, Size, u32, u32);
struct Rows(HashSet<std::mem::Discriminant<Instruction>>);
impl Rows {
    fn row(
        &mut self,
        word: u16,
        slots: u16,
        beats: &[Beat],
        expected: Registers,
        branch: Option<u32>,
    ) {
        self.0.insert(std::mem::discriminant(&decode(word)));
        let mut actual = initial();
        for (i, b) in beats.iter().enumerate() {
            let Action::Access(a) =
                actual.execute(word, None, u8::try_from(i).unwrap(), [0xffff_ff80, 0xf3], H)
            else {
                panic!("{word:04x} missing operand {i}")
            };
            assert_eq!(
                &Beat(a.kind, a.size, a.address, a.data),
                b,
                "{word:04x} operand {i}"
            );
        }
        match actual.execute(
            word,
            None,
            u8::try_from(beats.len()).unwrap(),
            [0xffff_ff80, 0xf3],
            H,
        ) {
            Action::Retire {
                slots: cost,
                slot_target,
            } => {
                assert_eq!((cost, slot_target), (slots, branch), "{word:04x}");
            }
            Action::Sleep => assert_eq!(word, 0x001b),
            Action::Exception { vector, saved_pc } => {
                assert_eq!((word, vector, saved_pc), (0xc320, 32, 0x1002));
            }
            Action::Access(_) => panic!("{word:04x} additional operand"),
        }
        assert_eq!(actual, expected, "{word:04x}");
    }
}
#[test]
#[allow(clippy::too_many_lines)]
fn manual_all_instruction_forms() {
    use Size::{Byte as B, Long as L, Word as W};
    let read = |size, addr| Beat(CycleKind::Read, size, addr, 0);
    let write = |size, addr, data| Beat(CycleKind::Write, size, addr, data);
    let mut rows = Rows(HashSet::new());
    let mut next = initial();
    next.pc += 2;
    // Register ALU, including flag preservation. Each tuple is opcode, R1, SR.
    for (word, r1, sr) in [
        (0xe1fe, 0xffff_fffe, 0x103),
        (0x6123, 0xffff_fff0, 0x103),
        (0x0129, 1, 0x103),
        (0x6128, 0xffff_f0ff, 0x103),
        (0x6129, 0xfff0_ffff, 0x103),
        (0x212d, 0xfff0_0000, 0x103),
        (0x312c, 240, 0x103),
        (0x71ff, 255, 0x103),
        (0x3128, 272, 0x103),
        (0x312e, 241, 0x103),
        (0x312a, 271, 0x103),
        (0x612a, 15, 0x103),
        (0x312f, 240, 0x102),
        (0x312b, 272, 0x102),
        (0x612b, 16, 0x103),
        (0x3120, 256, 0x102),
        (0x8810, 256, 0x103),
        (0x3122, 256, 0x102),
        (0x3126, 256, 0x102),
        (0x3123, 256, 0x103),
        (0x3127, 256, 0x103),
        (0x4111, 256, 0x103),
        (0x4115, 256, 0x103),
        (0x212c, 256, 0x102),
        (0x4110, 255, 0x102),
        (0x612c, 240, 0x103),
        (0x612d, 65520, 0x103),
        (0x612e, 0xffff_fff0, 0x103),
        (0x612f, 0xffff_fff0, 0x103),
        (0x0019, 256, 2),
        (0x2127, 256, 0x203),
        (0x3124, 497, 0x102),
        (0x2128, 256, 0x102),
        (0x2129, 256, 0x103),
        (0x212a, 0xffff_fef0, 0x103),
        (0x212b, 0xffff_fff0, 0x103),
        (0x6127, 15, 0x103),
        (0x4100, 512, 0x102),
        (0x4120, 512, 0x102),
        (0x4101, 128, 0x102),
        (0x4121, 128, 0x102),
        (0x4104, 512, 0x102),
        (0x4105, 128, 0x102),
        (0x4124, 513, 0x102),
        (0x4125, 0x8000_0080, 0x102),
        (0x4108, 1024, 0x103),
        (0x4118, 65536, 0x103),
        (0x4128, 0x0100_0000, 0x103),
        (0x4109, 64, 0x103),
        (0x4119, 1, 0x103),
        (0x4129, 0, 0x103),
        (0x0008, 256, 0x102),
        (0x0018, 256, 0x103),
        (0x0009, 256, 0x103),
    ] {
        let mut e = next;
        e.r[1] = r1;
        e.sr = sr;
        rows.row(word, 1, &[], e, None);
    }
    for (op, r0, sr) in [
        (0xc810, 16, 0x102),
        (0xc90f, 0, 0x103),
        (0xca11, 1, 0x103),
        (0xcb01, 17, 0x103),
        (0xc701, 0x1008, 0x103),
    ] {
        let mut e = next;
        e.r[0] = r0;
        e.sr = sr;
        rows.row(op, 1, &[], e, None);
    }
    for (op, hi, lo, slots) in [
        (0x212e, 1, 0x00ff_f000, 1),
        (0x212f, 1, 0xffff_f000, 1),
        (0x0127, 1, 0xffff_f000, 2),
        (0x3125, 255, 0xffff_f000, 2),
        (0x312d, u32::MAX, 0xffff_f000, 2),
        (0x0028, 0, 0, 1),
    ] {
        let mut e = next;
        e.mach = hi;
        e.macl = lo;
        rows.row(op, slots, &[], e, None);
    }
    for (op, size, addr, reg, increment) in [
        (0x6120, B, 0xffff_fff0, 1, 0),
        (0x6121, W, 0xffff_fff0, 1, 0),
        (0x6122, L, 0xffff_fff0, 1, 0),
        (0x6124, B, 0xffff_fff0, 1, 1),
        (0x6125, W, 0xffff_fff0, 1, 2),
        (0x6126, L, 0xffff_fff0, 1, 4),
        (0x012c, B, 0, 1, 0),
        (0x012d, W, 0, 1, 0),
        (0x012e, L, 0, 1, 0),
        (0x8422, B, 0xffff_fff2, 0, 0),
        (0x8522, W, 0xffff_fff4, 0, 0),
        (0x5122, L, 0xffff_fff8, 1, 0),
        (0xc402, B, 0x202, 0, 0),
        (0xc502, W, 0x204, 0, 0),
        (0xc602, L, 0x208, 0, 0),
        (0x9102, W, 0x1008, 1, 0),
        (0xd102, L, 0x100c, 1, 0),
    ] {
        let mut e = next;
        e.r[reg] = 0xffff_ff80;
        e.r[2] += increment;
        rows.row(op, 1, &[read(size, addr)], e, None);
    }
    for (op, size, addr, data, decrement) in [
        (0x2120, B, 256, 240, 0),
        (0x2121, W, 256, 65520, 0),
        (0x2122, L, 256, 0xffff_fff0, 0),
        (0x2124, B, 255, 240, 1),
        (0x2125, W, 254, 65520, 2),
        (0x2126, L, 252, 0xffff_fff0, 4),
        (0x0124, B, 272, 240, 0),
        (0x0125, W, 272, 65520, 0),
        (0x0126, L, 272, 0xffff_fff0, 0),
        (0x8012, B, 258, 16, 0),
        (0x8112, W, 260, 16, 0),
        (0x1122, L, 264, 0xffff_fff0, 0),
        (0xc002, B, 514, 16, 0),
        (0xc102, W, 516, 16, 0),
        (0xc202, L, 520, 16, 0),
    ] {
        let mut e = next;
        e.r[1] -= decrement;
        rows.row(op, 1, &[write(size, addr, data)], e, None);
    }
    for (op, val) in [
        (0xcc01, None),
        (0xcd01, Some(0)),
        (0xce01, Some(129)),
        (0xcf01, Some(129)),
    ] {
        let mut beats = vec![read(B, 528)];
        if let Some(v) = val {
            beats.push(write(B, 528, v));
        }
        rows.row(op, 3, &beats, next, None);
    }
    let mut e = next;
    e.sr &= !1;
    rows.row(
        0x411b,
        4,
        &[
            Beat(CycleKind::RmwRead, B, 256, 0),
            Beat(CycleKind::RmwWrite, B, 256, 128),
        ],
        e,
        None,
    );
    for (op, size, hi, lo) in [(0x412f, W, 1, 0xffff_8682), (0x012f, L, 0, 0xffff_8682)] {
        let mut e = next;
        e.r[1] += size as u32;
        e.r[2] += size as u32;
        e.mach = hi;
        e.macl = lo;
        rows.row(op, 3, &[read(size, 256), read(size, 0xffff_fff0)], e, None);
    }
    for (op, dest, link) in [
        (0xa002, 0x1008, false),
        (0xb002, 0x1008, true),
        (0x0123, 0x1104, false),
        (0x0103, 0x1104, true),
        (0x412b, 256, false),
        (0x410b, 256, true),
        (0x000b, 0x108, false),
        (0x8d02, 0x1008, false),
    ] {
        let mut e = next;
        if link {
            e.pr = 0x1004;
        }
        rows.row(op, 2, &[], e, Some(dest));
    }
    let mut e = next;
    e.pc = 0x1008;
    rows.row(0x8902, 3, &[], e, None);
    for op in [0x8b02, 0x8f02] {
        rows.row(op, 1, &[], next, None);
    }
    let mut e = next;
    e.r[15] += 8;
    e.sr = 0xf3;
    rows.row(
        0x002b,
        4,
        &[read(L, 0x800), read(L, 0x804)],
        e,
        Some(0xffff_ff80),
    );
    rows.row(0xc320, 8, &[], initial(), None);
    rows.row(0x001b, 3, &[], next, None);
    for (i, (direct, load, store, push, val)) in [
        (0x410e, 0x4107, 0x0102, 0x4103, 0x103),
        (0x411e, 0x4117, 0x0112, 0x4113, 0x200),
        (0x412e, 0x4127, 0x0122, 0x4123, 0x300),
        (0x410a, 0x4106, 0x010a, 0x4102, 1),
        (0x411a, 0x4116, 0x011a, 0x4112, 2),
        (0x412a, 0x4126, 0x012a, 0x4122, 0x108),
    ]
    .into_iter()
    .enumerate()
    {
        for (op, v, mem) in [(direct, 256, false), (load, 0xffff_ff80, true)] {
            let mut e = next;
            match i {
                0 => e.sr = v & 0x3f3,
                1 => e.gbr = v,
                2 => e.vbr = v,
                3 => e.mach = v,
                4 => e.macl = v,
                _ => e.pr = v,
            }
            if mem {
                e.r[1] += 4;
                rows.row(op, if i < 3 { 3 } else { 1 }, &[read(L, 256)], e, None);
            } else {
                rows.row(op, 1, &[], e, None);
            }
        }
        let mut e = next;
        e.r[1] = val;
        rows.row(store, 1, &[], e, None);
        e.r[1] = 252;
        rows.row(
            push,
            if i < 3 { 2 } else { 1 },
            &[write(L, 252, val)],
            e,
            None,
        );
    }
    assert_eq!(rows.0.len(), 142);
}
