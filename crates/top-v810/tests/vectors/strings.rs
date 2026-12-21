// SPDX-License-Identifier: MPL-2.0

use super::{Asm, Machine, START, compare_cuts};
use top_v810::{Event, InterruptLines, Space, WordBus, psw::*};

fn bstr(selector: u8, src: (u32, u32), dst: (u32, u32), count: u32) -> Machine {
    let mut m = Machine::one(0x1f, selector, 31, None, 0, 0, CY | Z);
    for (reg, value) in [
        (30, src.0),
        (27, src.1),
        (29, dst.0),
        (26, dst.1),
        (28, count),
    ] {
        assert!(m.cpu.set_register(reg, value));
    }
    m
}

#[test]
fn search_four_directions_and_bits_publish_cursor_after_match() {
    for selector in 0..4 {
        let down = selector & 1 != 0;
        let wanted = selector & 2 != 0;
        let (start, count, next_offset, remaining, skipped) = if down {
            (20, 80, 12, 72, 7)
        } else {
            (3, 200, 14, 125, 74)
        };
        let mut m = bstr(
            selector,
            (if down { 0x2008 } else { 0x2000 }, start),
            (0, 17),
            count,
        );
        let blank = if wanted { 0 } else { u32::MAX };
        for offset in [0, 4, 8] {
            m.board.word(0x2000 + offset, blank);
        }
        m.board.word(0x2008, blank ^ (1 << 13));
        if down {
            m.board.read = WordBus::Split16;
        }
        let m = compare_cuts(m);
        assert_eq!(
            (m.reg(30), m.reg(27), m.reg(28), m.reg(29), m.reg(26)),
            (0x2008, next_offset, remaining, skipped, 17)
        );
        assert_eq!(m.status(), CY);
        assert_eq!(m.clocks, if down { 6 } else { 10 });
    }
    let mut m = bstr(1, (0, 0), (u32::MAX, 17), 2);
    m.board.word(0, u32::MAX);
    m.board.word(0xffff_fffc, u32::MAX);
    let m = compare_cuts(m);
    assert_eq!(
        (m.reg(30), m.reg(27), m.reg(28), m.reg(29), m.status()),
        (0xffff_fffc, 30, 0, 1, CY | Z)
    );
    let m = compare_cuts(bstr(2, (0x2003, 99), (7, 9), 0));
    assert_eq!(
        (
            m.reg(30),
            m.reg(27),
            m.reg(29),
            m.status(),
            m.board.effects.len()
        ),
        (0x2003, 99, 7, CY | Z, 1)
    );
}

#[test]
fn all_transfer_forms_preserve_bits_outside_the_span() {
    for (selector, expected) in [
        (8, 0xffff_fffe),
        (9, 0xffff_fff4),
        (10, 0xffff_fffa),
        (11, 0xffff_fffc),
        (12, 0xffff_fff6),
        (13, 0xffff_fff2),
        (14, 0xffff_fff4),
        (15, 0xffff_fff2),
    ] {
        // Source bits 1..3 are 110 and destination bits 1..3 are 011.
        // Bit zero remains clear, and bits 4..31 remain set.
        let mut m = bstr(selector, (0x2000, 1), (0x3000, 1), 3);
        m.board.word(0x2000, 0x0c);
        m.board.word(0x3000, 0xffff_fff6);
        let m = compare_cuts(m);
        assert_eq!(m.board.inspect(0x3000), expected, "selector {selector}");
        assert_eq!(
            (m.reg(27), m.reg(26), m.reg(28), m.status()),
            (4, 4, 0, CY | Z)
        );
        assert_eq!(m.clocks, 7);
    }
    let m = compare_cuts(bstr(11, (0x2003, 35), (0x3001, 39), 0));
    assert_eq!(
        (
            m.reg(30),
            m.reg(27),
            m.reg(29),
            m.reg(26),
            m.board.effects.len()
        ),
        (0x2000, 3, 0x3000, 7, 1)
    );
}

#[test]
fn overlap_observes_completed_writes_and_retains_source_latch() {
    for (src, dst, first, second) in [(0x2000, 0x2004, 0x55, 0x55), (0x2004, 0x2000, 0x66, 0x77)] {
        let mut m = bstr(11, (src, 0), (dst, 0), 64);
        m.board.word(0x2000, 0x55);
        m.board.word(0x2004, 0x66);
        m.board.word(0x2008, 0x77);
        let m = compare_cuts(m);
        assert_eq!(
            (m.board.inspect(dst), m.board.inspect(dst + 4), m.clocks),
            (first, second, 9)
        );
        let ordered: Vec<_> = m
            .board
            .effects
            .iter()
            .filter(|(_, b, _)| b.space == Space::Memory)
            .map(|&(_, b, _)| (b.address, b.write))
            .collect();
        assert_eq!(
            ordered,
            [
                (src, None),
                (dst, Some(first)),
                (src + 4, None),
                (dst + 4, Some(second))
            ]
        );
    }
    let mut m = bstr(11, (0x2000, 0), (0x2000, 1), 32);
    m.board.word(0x2000, 0x8000_0000);
    let m = compare_cuts(m);
    assert_eq!((m.board.inspect(0x2000), m.board.inspect(0x2004)), (0, 1));
}

#[test]
fn interrupt_between_halves_defers_until_write_progress_and_reti_refetches() {
    for count in [32, 36] {
        let mut m = bstr(11, (0x2000, 0), (0x3000, 0), count);
        m.board.read = WordBus::Split16;
        m.board.write = WordBus::Split16;
        m.board.word(0x2000, 0x1122_3344);
        m.board.word(0x2004, 0xf0f0_0003);
        m.board.word(0x3004, 0x55aa_55a0);
        loop {
            if let Event::Request(beat) = m.next() {
                if beat.write.is_some() {
                    assert_eq!(beat.address, 0x3000);
                    break;
                }
            }
        }
        m.round_trip();
        assert_eq!(m.reg(28), count);
        m.cpu.set_interrupts(InterruptLines {
            irq: Some(4),
            nmi: false,
        });
        loop {
            if let Event::StringProgress = m.next() {
                break;
            }
        }
        assert_eq!(
            (m.board.inspect(0x3000), m.reg(28), m.reg(30), m.reg(29)),
            (0x1122_3344, count - 32, 0x2004, 0x3004)
        );
        if count == 32 {
            assert!(matches!(m.next(), Event::Retired(_)));
        }
        assert!(matches!(m.next(), Event::Exception(e) if e.code == 0xfe40
            && e.return_pc == START + if count == 32 { 4 } else { 2 }));
        if count == 36 {
            m.cpu.set_interrupts(InterruptLines::default());
            let mut reti = Asm::new();
            reti.op16(0x19, 0, 0);
            m.board.program(0xffff_fe40, reti);
            assert_eq!(m.retire().next_pc, START + 2);
            m.retire();
            assert_eq!(m.board.inspect(0x3004), 0x55aa_55a3);
            assert_eq!(
                m.board
                    .effects
                    .iter()
                    .filter(|(_, b, _)| b.space == Space::Fetch && b.address == START + 2)
                    .count(),
                2
            );
        }
    }
}

#[test]
fn upward_search_exhausts_through_address_wrap() {
    let mut m = bstr(2, (0xffff_fffc, 31), (10, 123), 2);
    m.board.word(0xffff_fffc, 0);
    m.board.word(0, 0);
    let m = compare_cuts(m);
    assert_eq!(
        (
            m.reg(30),
            m.reg(27),
            m.reg(28),
            m.reg(29),
            m.reg(26),
            m.status()
        ),
        (0, 1, 0, 12, 123, CY | Z)
    );
    assert_eq!(m.clocks, 7);
}
