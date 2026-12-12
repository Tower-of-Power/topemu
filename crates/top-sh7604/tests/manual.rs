// SPDX-License-Identifier: MPL-2.0
use top_bus::{CycleKind, Size};
use top_sh7604::{
    cache::{CacheControl, fill_address},
    decode::{Instruction, decode},
    isa::{Action, IsaHypotheses, Registers},
    pipeline::Interlocks,
};
const H: IsaHypotheses = IsaHypotheses {
    reverse_mac_bus: false,
    macw_overflow_flag: false,
    untaken_slot: false,
};
fn regs() -> Registers {
    Registers {
        r: [0; 16],
        pc: 0x1000,
        sr: 0,
        pr: 0,
        gbr: 0,
        vbr: 0,
        mach: 0,
        macl: 0,
    }
}
#[test]
fn spec_derived_all_encodings_and_slot_legality() {
    let mut illegal = 0;
    for w in 0..=u16::MAX {
        let mut r = regs();
        let bad = matches!(decode(w), Instruction::Illegal);
        illegal += u32::from(bad);
        if bad {
            assert!(matches!(
                r.execute(w, None, 0, [0; 2], H),
                Action::Exception {
                    vector: 4,
                    saved_pc: 0x1000
                }
            ));
        }
        let slot_forbidden = bad
            || matches!(w,0x000b|0x002b|0x8900..=0x89ff|0x8b00..=0x8bff|0x8d00..=0x8dff|0x8f00..=0x8fff|0xa000..=0xbfff|0xc300..=0xc3ff)
            || matches!(w & 0xf0ff, 0x0003 | 0x0023 | 0x400b | 0x402b);
        assert_eq!(
            matches!(
                r.execute(w, Some(72), 0, [0; 2], H),
                Action::Exception {
                    vector: 6,
                    saved_pc: 72
                }
            ),
            slot_forbidden,
            "{w:04x}"
        );
    }
    assert_eq!(illegal, 11784);
}
#[test]
fn manual_alu_flags() {
    for (w, a, b, flags, expected, out) in [
        (0x312e, u32::MAX, 0, 1, 0, 1),
        (0x312a, 0, 0, 1, u32::MAX, 1),
        (0x612a, 55, 0, 1, u32::MAX, 1),
        (0x312f, 0x7fff_ffff, 1, 0, 0x8000_0000, 1),
        (0x312b, 0x8000_0000, 1, 0, 0x7fff_ffff, 1),
        (0x3126, 0x8000_0000, 1, 0, 0x8000_0000, 1),
        (0x3127, 0x8000_0000, 1, 1, 0x8000_0000, 0),
        (0x3124, 0, 1, 0, u32::MAX, 0x100),
        (0x3114, 0x8000_0001, 0, 0, 0, 0x100),
        (0x6128, 0, 0xff34_5678, 1, 0xff34_7856, 1),
        (0x212d, 0x1234_5678, 0x9abc_def0, 0, 0xdef0_1234, 0),
        (0x4124, 0x8000_0000, 0, 1, 1, 1),
        (0x4125, 2, 0, 1, 0x8000_0001, 0),
    ] {
        let mut r = regs();
        r.r[1] = a;
        r.r[2] = b;
        r.sr = flags | 2;
        let action = r.execute(w, None, 0, [0; 2], H);
        assert!(matches!(action, Action::Retire { slots: 1, .. }));
        assert_eq!((r.r[1], r.sr), (expected, out | 2), "{w:04x}");
    }
}
#[test]
fn manual_mac_alias_and_signed_saturation() {
    for (hi, lo, left, right, expected) in [
        (0x0000_7fff, 0xffff_ffff, 1, 1, (0x0000_7fff, 0xffff_ffff)),
        (0xffff_8000, 0, u32::MAX, 1, (0xffff_8000, 0)),
    ] {
        let mut r = regs();
        r.r[1] = 100;
        r.mach = hi;
        r.macl = lo;
        r.sr = 2;
        for beat in 0..2 {
            let Action::Access(a) = r.execute(0x011f, None, beat, [0; 2], H) else {
                panic!()
            };
            assert_eq!(a.address, 100 + 4 * u32::from(beat));
            assert_eq!(a.size, Size::Long);
        }
        assert_eq!(r.r[1], 108);
        assert!(matches!(
            r.execute(0x011f, None, 2, [left, right], H),
            Action::Retire { slots: 3, .. }
        ));
        assert_eq!((r.mach, r.macl), expected);
    }
}
#[test]
fn hypothesis_word_mac_and_untaken_delayed_branch() {
    for select in [false, true] {
        let h = IsaHypotheses {
            reverse_mac_bus: false,
            macw_overflow_flag: select,
            untaken_slot: select,
        };
        let mut r = regs();
        r.sr = 2;
        r.macl = 0x7fff_ffff;
        r.execute(0x412f, None, 2, [2, 1], h);
        assert_eq!(r.macl, 0x7fff_ffff);
        assert_eq!(r.mach, u32::from(select));
        let Action::Retire { slot_target, slots } = r.execute(0x8d10, None, 0, [0; 2], h) else {
            panic!()
        };
        assert_eq!(slots, 1);
        assert_eq!(slot_target, select.then_some(0x1006));
    }
}
#[test]
fn manual_alias_stores_loads_and_redirected_pc() {
    let mut r = regs();
    r.r[1] = 0x100;
    let Action::Access(a) = r.execute(0x2116, None, 0, [0; 2], H) else {
        panic!()
    };
    assert_eq!((a.address, a.data, a.kind), (0xfc, 0x100, CycleKind::Write));
    let Action::Access(a) = r.execute(0x6114, None, 0, [0; 2], H) else {
        panic!()
    };
    assert_eq!(a.address, 0xfc);
    assert_eq!(r.r[1], 0xfc);
    r.execute(0x6114, None, 1, [0x80, 0], H);
    assert_eq!(r.r[1], 0xffff_ff80);
    let Action::Access(a) = r.execute(0xd102, Some(0x2012), 0, [0; 2], H) else {
        panic!()
    };
    assert_eq!(a.address, 0x201c);
}
#[test]
fn manual_cache_lru_fill_direct_array_and_two_way() {
    let mut c = CacheControl::POWER;
    c.configure(1);
    for (i, way) in [3, 2, 1, 0].into_iter().enumerate() {
        let addr = u32::try_from(i).unwrap() * 1024;
        assert_eq!(c.allocate(addr), Some(way));
        assert_eq!(c.lookup(addr), Some(way));
    }
    c.configure(0x19);
    assert_eq!(c.ccr, 9);
    for way in [3, 2, 3, 2] {
        assert_eq!(c.allocate(0x4000), Some(way));
    }
    c.configure(0xc0);
    c.set_address_array(0x6000_0814, 0x3f0);
    assert_eq!(c.address_array(0x6000_0010), 0xbf4);
    c.purge(0x810, false);
    assert_eq!(c.address_array(0x10), 0xbf0);
    for addr in [0, 4, 8, 12] {
        let seq = [0, 1, 2, 3].map(|b| fill_address(addr, b));
        assert_eq!(
            seq,
            [(addr + 4) % 16, (addr + 8) % 16, (addr + 12) % 16, addr]
        );
    }
}
#[test]
fn hypothesis_load_use_and_multiplier_spacing() {
    for source in [false, true] {
        let mut h = Interlocks::EMPTY;
        h.issue(0x6122, 0, source, false, false);
        assert_eq!(h.issue(0x321c, 7, source, false, false), u16::from(source));
        h.issue(0x3125, 14, source, false, false);
        assert_eq!(h.issue(0x010a, 28, source, false, false), 3);
    }
}
#[test]
fn manual_rte_masks_reserved_bits_after_two_reads() {
    let mut r = regs();
    r.r[15] = 0x600;
    for (beat, addr) in [(0, 0x600), (1, 0x604)] {
        let Action::Access(a) = r.execute(0x002b, None, beat, [0x42, u32::MAX], H) else {
            panic!()
        };
        assert_eq!(a.address, addr);
    }
    let Action::Retire { slot_target, .. } = r.execute(0x002b, None, 2, [0x42, u32::MAX], H) else {
        panic!()
    };
    assert_eq!((slot_target, r.sr, r.r[15]), (Some(0x42), 0x3f3, 0x608));
}
#[test]
fn hypothesis_logical_mac_alias_survives_reverse_bus_order() {
    let h = IsaHypotheses {
        reverse_mac_bus: true,
        ..H
    };
    let mut r = regs();
    r.r[1] = 0x100;
    for (beat, addr) in [(0, 0x104), (1, 0x100)] {
        let Action::Access(a) = r.execute(0x011f, None, beat, [0; 2], h) else {
            panic!()
        };
        assert_eq!(a.address, addr);
    }
    assert_eq!(r.r[1], 0x108);
    r.execute(0x011f, None, 2, [3, 4], h);
    assert_eq!(r.macl, 12);
}
