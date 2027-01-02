// SPDX-License-Identifier: MPL-2.0
//! Raster length, interrupt positions and status, with the register values
//! public software programs for the NTSC and VGA modes.
use top_holly::core_regs::{
    CoreRegs, SPG_CONTROL, SPG_HBLANK, SPG_HBLANK_INT, SPG_LOAD, SPG_TRIGGER_POS, SPG_VBLANK,
    SPG_VBLANK_INT, SpgStatus,
};
use top_holly::sb::{Interrupts, SB_ISTNRM, normal};
use top_holly::spg::Spg;

const LINE: u32 = 858;
const VBLANK_IN: u32 = 1 << normal::VBLANK_IN;
const VBLANK_OUT: u32 = 1 << normal::VBLANK_OUT;
const HBLANK_IN: u32 = 1 << normal::HBLANK_IN;

/// Two positions in the layout of `SpgPair`.
fn pair(high: u32, low: u32) -> u32 {
    (high << 16) | low
}

fn registers(rows: &[(u32, u32)]) -> CoreRegs {
    let mut regs = CoreRegs::power_on();
    for &(offset, value) in rows {
        regs.write(offset, value);
    }
    regs
}

/// 640 by 480 at 60 Hz: 525 lines, `VBlank` interrupts at 520 and 21.
fn vga() -> CoreRegs {
    registers(&[
        (SPG_LOAD, pair(524, 857)),
        (SPG_CONTROL, 0x100),
        (SPG_HBLANK, pair(126, 837)),
        (SPG_VBLANK, pair(36, 516)),
        (SPG_VBLANK_INT, pair(21, 520)),
        // `HBlank` on line 1023, which no field has.
        (SPG_HBLANK_INT, pair(837, 0x3FF)),
    ])
}

/// The same raster interlaced, with `VBlank` interrupts at 260 and 21.
fn ntsc() -> CoreRegs {
    let mut regs = vga();
    regs.write(SPG_CONTROL, 0x150);
    regs.write(SPG_VBLANK_INT, pair(21, 260));
    regs
}

/// Advances and returns the interrupts raised on the way.
fn go(spg: &mut Spg, regs: &CoreRegs, clocks: u32) -> u32 {
    let mut irq = Interrupts::default();
    spg.advance(regs, &mut irq, clocks);
    irq.read(SB_ISTNRM).unwrap()
}

#[test]
fn progressive_frame() {
    let regs = vga();
    let mut spg = Spg::default();
    assert_eq!(go(&mut spg, &regs, 21 * LINE - 1), 0);
    assert_eq!((spg.line(), spg.clock()), (20, 857));
    assert_eq!(go(&mut spg, &regs, 1), VBLANK_OUT);
    assert_eq!(go(&mut spg, &regs, 499 * LINE - 1), 0);
    assert_eq!(go(&mut spg, &regs, 1), VBLANK_IN);
    assert_eq!((spg.line(), spg.clock()), (520, 0));
    assert_eq!(go(&mut spg, &regs, 5 * LINE), 0);
    assert_eq!(spg, Spg::default());
}

#[test]
fn interlaced_frame() {
    let regs = ntsc();
    let mut spg = Spg::default();
    assert_eq!(go(&mut spg, &regs, 260 * LINE), VBLANK_IN | VBLANK_OUT);
    assert!(!spg.field2());
    go(&mut spg, &regs, 3 * LINE);
    assert_eq!((spg.line(), spg.field2()), (0, true));
    // Field 2 raises its own pair and is one line shorter.
    assert_eq!(go(&mut spg, &regs, 262 * LINE), VBLANK_IN | VBLANK_OUT);
    assert_eq!(spg, Spg::default());
}

#[test]
fn hblank_modes() {
    // (mode, compare, lines out of 0..=9 that raise)
    for (mode, compare, expected) in [
        (0, 3, vec![3]),
        (1, 4, vec![0, 4, 8]),
        (1, 0, vec![]),
        (2, 0, (0..10).collect()),
        (3, 3, vec![]),
    ] {
        for position in [0, 1, 837, 857] {
            let mut regs = vga();
            regs.write(SPG_HBLANK_INT, (position << 16) | (mode << 12) | compare);
            // Start one clock before line 0.
            let mut spg = Spg::default();
            go(&mut spg, &regs, 525 * LINE - 1);
            assert_eq!(go(&mut spg, &regs, 1) & HBLANK_IN != 0, {
                position == 0 && expected.contains(&0)
            });
            let mut raised = Vec::new();
            for line in 0..10 {
                assert_eq!((spg.line(), spg.clock()), (line, 0));
                // Position 0 was raised by the step that entered the line.
                let mut bits = u32::from(position == 0 && line == 0 && expected.contains(&0));
                if position > 0 {
                    assert_eq!(go(&mut spg, &regs, position - 1), 0);
                    bits = go(&mut spg, &regs, 1) & HBLANK_IN;
                    go(&mut spg, &regs, LINE - position);
                } else {
                    let next = go(&mut spg, &regs, LINE) & HBLANK_IN;
                    if next != 0 && line < 9 {
                        raised.push(line + 1);
                    }
                }
                if bits != 0 {
                    raised.push(line);
                }
            }
            raised.sort_unstable();
            assert_eq!(raised, expected, "mode {mode}, position {position}");
        }
    }
    // A position the line does not have never matches.
    let mut regs = vga();
    regs.write(SPG_HBLANK_INT, (858 << 16) | (2 << 12));
    let all = go(&mut Spg::default(), &regs, 525 * LINE);
    assert_eq!(all, VBLANK_IN | VBLANK_OUT);
}

#[test]
fn step_size_does_not_matter() {
    let mut regs = ntsc();
    regs.write(SPG_HBLANK_INT, (300 << 16) | (1 << 12) | 7);
    let total = 700 * LINE + 123;
    let mut whole = Spg::default();
    let raised = go(&mut whole, &regs, total);
    // In steps of the announced distance, no interrupt comes earlier.
    let (mut spg, mut left, mut seen) = (Spg::default(), total, 0);
    while left > 0 {
        let step = spg.clocks_to_event(&regs).min(left);
        if step > 1 {
            assert_eq!(go(&mut spg.clone(), &regs, step - 1), 0);
        }
        seen |= go(&mut spg, &regs, step);
        left -= step;
    }
    assert_eq!((spg, seen), (whole, raised));
}

/// A raster that moves alone stops in front of the point that raises something,
/// and otherwise moves as it does with its interrupts.
#[test]
fn a_raster_moves_alone_only_before_the_next_event() {
    let mut regs = ntsc();
    regs.write(SPG_HBLANK_INT, (300 << 16) | (1 << 12) | 7);
    let mut spg = Spg::default();
    for _ in 0..2_000 {
        let event = spg.clocks_to_event(&regs);
        for clocks in [event, event + 1, u32::MAX] {
            let before = spg;
            assert!(!spg.advance_before_event(&regs, clocks));
            assert_eq!(spg, before);
        }
        let mut whole = spg;
        assert_eq!(go(&mut whole, &regs, event - 1), 0);
        assert!(spg.advance_before_event(&regs, (event - 1) / 2));
        assert!(spg.advance_before_event(&regs, event - 1 - (event - 1) / 2));
        assert_eq!(spg, whole);
        go(&mut spg, &regs, 1);
    }
}

#[test]
fn status_bits() {
    let regs = vga();
    let at = |regs: &CoreRegs, line, clock| {
        let mut spg = Spg::default();
        go(&mut spg, regs, line * LINE + clock);
        SpgStatus(spg.status(regs))
    };
    // Visible from line 36 and clock 126, up to line 515 and clock 836.
    for (line, clock, blank) in [
        (36, 125, true),
        (36, 126, false),
        (515, 836, false),
        (515, 837, true),
        (516, 400, true),
        (35, 400, true),
    ] {
        let status = at(&regs, line, clock);
        assert_eq!((status.scanline(), status.blank()), (line, blank));
    }
    // The reset sync widths are 64 clocks and 3 lines.
    assert!(at(&regs, 2, 63).hsync() && at(&regs, 2, 63).vsync());
    assert!(!at(&regs, 3, 64).hsync() && !at(&regs, 3, 64).vsync());
    // Interlaced: blanking counts frame lines, the line field does not.
    let regs = ntsc();
    assert!(at(&regs, 17, 400).blank() && !at(&regs, 18, 400).blank());
    let second = at(&regs, 263 + 100, 400);
    assert_eq!((second.scanline(), second.field2()), (100, true));
}

#[test]
fn trigger_holds_both_counters_across_frame_wrap() {
    let mut regs = registers(&[(SPG_LOAD, pair(1023, 1023)), (SPG_CONTROL, 0)]);
    let mut spg = Spg::default();
    go(&mut spg, &regs, 1024 * 1024 - 1);
    spg.latch_trigger(&mut regs);
    assert_eq!(regs.read(SPG_TRIGGER_POS), 0x03FF_03FF);
    go(&mut spg, &regs, 1);
    assert_eq!(spg, Spg::default());
    assert_eq!(regs.read(SPG_TRIGGER_POS), 0x03FF_03FF);
    spg.latch_trigger(&mut regs);
    assert_eq!(regs.read(SPG_TRIGGER_POS), 0);
}

#[test]
fn trigger_uses_the_field_line_in_interlace() {
    let mut regs = ntsc();
    let mut spg = Spg::default();
    go(&mut spg, &regs, (263 + 100) * LINE + 625);
    assert!(spg.field2());
    let status = spg.status(&regs);
    spg.latch_trigger(&mut regs);
    assert_eq!(regs.read(SPG_TRIGGER_POS), pair(100, 625));
    assert_eq!(spg.status(&regs), status);
}

#[test]
fn a_shorter_line_wraps_at_the_next_clock() {
    let mut regs = vga();
    let mut spg = Spg::default();
    go(&mut spg, &regs, 800);
    regs.write(SPG_LOAD, pair(524, 99));
    assert_eq!(spg.clocks_to_event(&regs), 1);
    go(&mut spg, &regs, 1);
    assert_eq!((spg.line(), spg.clock()), (1, 0));
}
