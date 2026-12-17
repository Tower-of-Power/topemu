// SPDX-License-Identifier: MPL-2.0
//! Spec-derived stock-chip tests (single-source timing, §§2, 4–9).
use super::*;

fn tick(tia: &mut Tia, write: Option<(u8, u8)>) -> u32 {
    let code = tia.start_clock(write, Revision::default());
    tia.timing.end_clock(u64::from(PERIOD), None);
    code.0 & 0x00ff_ffff
}

fn line(tia: &mut Tia, writes: &[(u16, u8, u8)]) -> [u32; 228] {
    assert_eq!(tia.timing.h(), 0);
    core::array::from_fn(|_| {
        let write = writes
            .iter()
            .find(|&&(h, _, _)| h == tia.timing.h())
            .map(|&(_, r, d)| (r, d));
        tick(tia, write)
    })
}

#[test]
fn a2600_pf_sampling_score_and_priority() {
    for (x, start) in [(43, 48), (46, 48), (49, 52)] {
        let mut tia = Tia::COLD;
        let row = line(&mut tia, &[(0, 8, 0x33), (68 + x, 15, 0xff)]);
        assert_eq!(&row[68 + start - 1..=68 + start], &[0, 0x19]);
    }
    for (at, right) in [(147, 156), (148, 80)] {
        let mut tia = Tia::COLD;
        let row = line(
            &mut tia,
            &[(0, 13, 16), (3, 6, 2), (6, 7, 4), (9, 10, 2), (at, 10, 3)],
        );
        assert_eq!(&row[68..72], &[1; 4]);
        assert_eq!(&row[68 + right..72 + right], &[2; 4]);
        assert_eq!(row[68..].iter().filter(|&&c| c != 0).count(), 8);
    }
    let mut tia = Tia::COLD;
    tia.colours = [1, 2, 3, 4];
    for (mode, front) in [(0, 2), (2, 1), (4, 3), (6, 3)] {
        tia.control = mode;
        assert_eq!(tia.colour(0x22, 68, Revision::default()), front);
    }
}

#[test]
fn a2600_nusiz_copies_stretch_reflection_and_lock() {
    for (mode, starts, scale) in [
        (0, &[0][..], 1),
        (1, &[0, 16], 1),
        (2, &[0, 32], 1),
        (3, &[0, 16, 32], 1),
        (4, &[0, 64], 1),
        (5, &[0], 2),
        (6, &[0, 32, 64], 1),
        (7, &[0], 4),
    ] {
        let mut tia = Tia::COLD;
        line(
            &mut tia,
            &[
                (0, 4, mode),
                (3, 6, 0x42),
                (6, 0x1b, 1),
                (9, 11, 8),
                (12, 16, 0),
            ],
        );
        let row = line(&mut tia, &[]);
        let first = if scale == 1 { 3 } else { 4 };
        for x in 0..160 {
            let on = starts
                .iter()
                .any(|offset| (first + offset..first + offset + scale).contains(&x));
            assert_eq!(row[68 + x], if on { 0x21 } else { 0 }, "mode {mode} x={x}");
        }
    }
    for (mode, offset) in [(0, 4), (5, 6), (7, 10)] {
        let mut tia = Tia::COLD;
        line(
            &mut tia,
            &[
                (0, 4, mode),
                (3, 6, 2),
                (6, 16, 0),
                (9, 0x28, 2),
                (12, 0x1d, 2),
            ],
        );
        assert_eq!(line(&mut tia, &[])[68..], [0; 160]);
        let row = line(&mut tia, &[(0, 0x28, 0)]);
        assert_eq!(row[68 + if mode == 0 { 3 } else { 4 } + offset], 1);
    }
}

#[test]
fn a2600_cross_latches_and_live_changes() {
    let mut tia = Tia::COLD;
    line(
        &mut tia,
        &[
            (0, 0x1b, 0xff),
            (3, 0x1f, 2),
            (6, 0x1c, 0x55),
            (9, 0x1b, 0),
            (12, 0x1f, 0),
            (15, 0x25, 1),
            (18, 0x27, 1),
            (21, 6, 2),
            (24, 16, 0),
        ],
    );
    assert_eq!(tia.players[1].old, 0x55);
    assert!(tia.ball.old && !tia.ball.live);
    let row = line(&mut tia, &[(75, 0x25, 0)]);
    assert_eq!(&row[71..77], &[1, 1, 1, 1, 0, 0]);
}

#[test]
fn a2600_motion_train_blank_and_late_rewrite() {
    for nibble in 0..16 {
        let mut tia = Tia::COLD;
        let row = line(&mut tia, &[(0, 0x20, nibble << 4), (9, 0x2a, 0)]);
        assert!(row[..76].iter().all(|c| c & HBLANK != 0));
        assert_eq!(row[76], 0);
        assert_eq!(tia.players[0].obj.c, (152 + (nibble ^ 8)) % 160);
    }
    for (t, clocks, stuck) in [(69, 14, false), (72, 15, true), (75, 15, false)] {
        let mut tia = Tia::COLD;
        line(&mut tia, &[(0, 0x20, 0x70), (9, 0x2a, 0), (t, 0x20, 0x60)]);
        assert_eq!(tia.players[0].obj.c, (152 + clocks) % 160);
        assert_eq!(tia.players[0].obj.moving, stuck);
        line(&mut tia, &[]);
        assert_eq!(
            tia.players[0].obj.c,
            (152 + clocks + if stuck { 17 } else { 0 }) % 160
        );
    }
    for (t, bar) in [(219, false), (222, false), (225, true)] {
        let mut tia = Tia::COLD;
        line(&mut tia, &[(0, 0x2b, 0), (t, 0x2a, 0)]);
        let row = line(&mut tia, &[]);
        assert_eq!(row[68] & HBLANK != 0, bar);
        assert_eq!(tia.ball.obj.c, if bar { 0 } else { 8 });
    }
}

#[test]
fn a2600_sticky_pairs_clear_rehit_blank_and_bus_residue() {
    let mut tia = Tia::COLD;
    // Wide missiles and ball overlap both players and the first PF cell.
    line(
        &mut tia,
        &[
            (0, 4, 0x30),
            (3, 5, 0x30),
            (6, 10, 0x30),
            (9, 13, 0x10),
            (12, 0x1b, 255),
            (15, 0x1c, 255),
            (18, 0x1d, 2),
            (21, 0x1e, 2),
            (24, 0x1f, 2),
            (27, 16, 0),
            (30, 17, 0),
            (33, 18, 0),
            (36, 19, 0),
            (39, 20, 0),
        ],
    );
    for _ in 0..71 {
        tick(&mut tia, None);
    }
    assert_eq!(tia.read(7, 0) & 0x80, 0);
    tick(&mut tia, Some((CXCLR, 0)));
    for addr in 0..16 {
        let expected = match addr {
            0..=5 | 7 => 0xff,
            6 | 12 | 13 => 0xbf,
            _ => 0x3f,
        };
        assert_eq!(tia.read(addr | 0x70, 255), expected);
    }
    // Inject both strobes at the same clock, impossible on a single 6507 bus.
    tia.write(CXCLR, 0, Revision::default());
    assert_eq!(tia.collisions, 0);
    tick(&mut tia, Some((1, 2)));
    assert_eq!(tia.read(7, 0), 0xc0); // t still sees a fresh overlap.
    // VBLANK inhibits new hits from t+1, but does not clear a sticky hit.
    assert_eq!(
        tick(&mut tia, Some((CXCLR, 0))),
        PixelCode::SOURCE_BLANK | VBLANK
    );
    assert_eq!(tia.collisions, 0);
    for _ in 74..79 {
        tick(&mut tia, None);
        assert_eq!(tia.collisions, 0);
    }
}

#[test]
fn a2600_two_pending_writes_require_an_older_hmove() {
    let mut tia = Tia::COLD;
    tia.queue = [Some([HMOVE, 0, 3]), Some([PF0, 0, 2])];
    assert!(tia.valid());
    tia.queue[0] = Some([HMOVE, 0, 4]);
    assert!(!tia.valid());
    tia.queue[0] = Some([PF0, 0, 2]);
    assert!(!tia.valid());
}

#[test]
#[should_panic(expected = "TIA run crossed line wrap")]
fn a2600_catch_up_rejects_crossing_a_line() {
    let mut tia = Tia::COLD;
    tia.run(
        0,
        u64::from(crate::LINE_TICKS) + 1,
        None,
        Revision::default(),
        &mut (),
    );
}

#[test]
fn a2600_resp_and_hmove_clock_order() {
    for h in [0u8, 3, 66, 69, 72, 225] {
        let mut tia = Tia::COLD;
        for _ in 0..h {
            tick(&mut tia, None);
        }
        let before = tia.players[0].obj.c;
        assert_eq!(before, h.saturating_sub(68));
        tick(&mut tia, Some((0x10, 0)));
        assert_eq!(tia.players[0].obj.c, if h < 68 { 159 } else { 158 });
        tick(&mut tia, None);
        assert_eq!(tia.players[0].obj.c, 159);
    }
    // A one-clock train (signed -7), aligned to h=24. The next
    // comparison at h=28 stops the object before delivering a pulse.
    let mut tia = Tia::COLD;
    for h in 0..=29 {
        tick(
            &mut tia,
            match h {
                0 => Some((0x20, 0x90)),
                18 => Some((0x2a, 0)),
                _ => None,
            },
        );
        assert_eq!(tia.players[0].obj.c, u8::from(h >= 24));
        assert_eq!(tia.players[0].obj.moving, (24..28).contains(&h));
    }
}

#[test]
fn a2600_collision_map_one_pair_at_a_time() {
    // Enumerate the upper triangle of P0 P1 M0 M1 BL PF.
    let mut pairs = [
        (7, 7),
        (0, 6),
        (1, 7),
        (2, 6),
        (2, 7),
        (0, 7),
        (1, 6),
        (3, 6),
        (3, 7),
        (7, 6),
        (4, 6),
        (4, 7),
        (5, 6),
        (5, 7),
        (6, 7),
    ]
    .into_iter();
    for a in 0..6 {
        for b in a + 1..6 {
            let (reg, bit) = pairs.next().unwrap();
            assert_eq!(HITS[(1 << a) | (1 << b)], 1 << (reg * 8 + bit));
        }
    }
}

#[test]
fn a2600_revision_delay_is_independent_of_live_graphics() {
    let mut tia = Tia::COLD;
    let rev = Revision {
        slow_colubk: true,
        slow_pf: true,
        slow_capture: true,
        ..Revision::default()
    };
    tia.players[1].live = 0x40;
    for h in 0..=73 {
        let code = tia.start_clock(
            match h {
                60 => Some((0x1b, 0xaa)),
                66 => Some((13, 0x10)),
                69 => Some((9, 0x3e)),
                _ => None,
            },
            rev,
        );
        if h >= 61 {
            assert_eq!(tia.players[0].live, 0xaa);
            assert_eq!(tia.players[1].old, if h == 61 { 0 } else { 0x40 });
        }
        if h >= 68 {
            assert_eq!(code.0 & 127, if h < 70 { 0 } else { 31 });
        }
        tia.timing.end_clock(u64::from(PERIOD), None);
    }
}
