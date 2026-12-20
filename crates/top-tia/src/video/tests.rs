// SPDX-License-Identifier: MPL-2.0
//! Spec-derived stock-chip tests (single-source timing, §§2, 4–9).
use super::*;
extern crate std;
use std::vec::Vec;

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

/// A strobe at h = 226 or 227 once left the origin past the line end, so a
/// reflected playfield looked up a cell below zero.
#[test]
fn a2600_late_rsync_with_reflected_playfield_stays_in_range() {
    for strobe in 220..228 {
        for control in [0, 1] {
            let mut tia = Tia::COLD;
            tia.control = control;
            tia.pf = [0xf0, 0xff, 0xff];
            for _ in 0..strobe {
                tick(&mut tia, None);
            }
            assert_eq!(tia.timing.h(), strobe);
            tick(&mut tia, Some((3, 0)));
            assert!(tia.timing.position() < 228, "strobe at {strobe}");
            while tia.timing.h() != 0 {
                tick(&mut tia, None);
                assert!(tia.timing.position() < 228, "strobe at {strobe}");
            }
        }
    }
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

// Catch-up equivalence under random schedules (PERF1). `reference_run` is
// the one-colour-clock loop that `Tia::run` must match for every cut
// pattern, write mix and chip revision.

#[derive(Default)]
struct Record(Vec<(u64, u32)>);

impl FrameSink for Record {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        assert!(codes.iter().all(|code| code.0 & 0xf000_0000 == 0));
        for (i, code) in codes.iter().enumerate() {
            self.0
                .push((span.start + i as u64 * u64::from(span.period), code.0));
        }
    }
}

/// A sink that asks for tags. Its colour trace must equal the plain one.
#[derive(Default)]
struct Tagged {
    codes: Record,
    tags: Vec<u32>,
    pending: Vec<u32>,
}

impl FrameSink for Tagged {
    fn wants_palette(&self) -> bool {
        true
    }

    fn palette_span(&mut self, codes: &[PixelCode]) {
        assert!(self.pending.is_empty(), "a tag span with no colour span");
        self.pending.extend(codes.iter().map(|code| code.0));
    }

    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        assert_eq!(self.pending.len(), codes.len());
        self.tags.append(&mut self.pending);
        self.codes.span(span, codes);
    }
}

enum Run {
    Crossed,
    Done(Option<FieldBoundary>),
}

/// `Crossed` when the interval crosses a line wrap.
fn reference_run(
    tia: &mut Tia,
    from: u64,
    to: u64,
    mut pending: Option<(u8, u8)>,
    rev: Revision,
    out: &mut Record,
) -> Run {
    let period = u64::from(PERIOD);
    let mut at = from - from % period;
    let mut boundary = None;
    while at < to {
        if at >= from {
            out.0.push((at, tia.start_clock(pending.take(), rev).0));
        }
        at += period;
        if at <= to {
            boundary = tia.timing.end_clock(at, None);
            if tia.timing.h == 0 && at != to {
                return Run::Crossed;
            }
        }
    }
    Run::Done(boundary)
}

/// The end of a cut from `cursor` that leaves `tia`, undisturbed by writes, on
/// clock `target` (h = 226 or 227) at a clock boundary. A cursor inside a
/// clock first completes it, so the cut still ends on a boundary.
fn cut_to_late_clock(tia: &Tia, cursor: u64, target: u64) -> u64 {
    let period = u64::from(PERIOD);
    let (base, h) = if cursor % period == 0 {
        (cursor, u64::from(tia.timing.h()))
    } else {
        (
            cursor.div_ceil(period) * period,
            u64::from(tia.timing.h()) + 1,
        )
    };
    base + (target - h) * period
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

#[allow(clippy::cast_possible_truncation, reason = "bounded generator values")]
#[allow(
    clippy::too_many_lines,
    reason = "one loop drives every cut and its checks"
)]
/// Drive random cuts, writes and revisions. Compare `run` with the
/// reference after every cut and fold everything observable into a hash.
/// Returns the hash and the number of RSYNC strobes delivered at h >= 226
/// (always zero unless `late_rsync` is set).
fn fuzz(seed: u64, trials: u64, check: bool, late_rsync: bool) -> (u64, u64) {
    let mut rng = Rng(seed);
    let mut late_strobes = 0_u64;
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let fold = |hash: &mut u64, value: u64| {
        *hash = (*hash ^ value).wrapping_mul(0x0100_0000_01b3);
    };
    for trial in 0..trials {
        let bits = rng.next();
        let rev = Revision {
            inverted: [bits & 1 != 0, bits & 2 != 0, bits & 4 != 0],
            late_reset: [bits & 8 != 0, bits & 16 != 0, bits & 32 != 0],
            short_late_motion: bits & 64 != 0,
            slow_pf: bits & 128 != 0,
            slow_colupf: bits & 256 != 0,
            slow_colubk: bits & 512 != 0,
            early_score: bits & 1024 != 0,
            slow_capture: bits & 2048 != 0,
        };
        // Sparse trials leave long idle stretches between writes.
        let density = [2, 6, 24, 80][trial as usize % 4];
        let mut tia = Tia::COLD;
        let mut cursor = 0_u64;
        // Light the objects and the playfield first, so the picture clocks
        // exercise sprites, missiles, the ball and every priority.
        let mut setup: Vec<(u8, u8)> = [
            0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f, 0x10, 0x11,
            0x12, 0x13, 0x14, 0x1b, 0x1c, 0x1d, 0x1e, 0x1f, 0x25, 0x26, 0x27, 0x28, 0x29,
        ]
        .iter()
        .map(|&register| (register, rng.next() as u8))
        .collect();
        let end = 6 * u64::from(crate::LINE_TICKS);
        while cursor < end {
            let span = [40, 700, 700, 4000][rng.below(4) as usize];
            let mut to = cursor + 1 + rng.below(span);
            // A late-strobe seed sometimes aims a write-free cut at h = 226 or
            // 227; the next cut then opens with an RSYNC strobe there. Random
            // cuts alone reach those two clocks only about once a run.
            let late_aim = late_rsync
                && setup.is_empty()
                && tia.timing.rsync_origin.is_none()
                && tia.timing.h() < 226
                && rng.below(16) == 0;
            if late_aim {
                to = cut_to_late_clock(&tia, cursor, 226 + rng.below(2));
            }
            let write = if let Some(write) = setup.pop() {
                Some(write)
            } else if late_aim {
                None
            } else if late_rsync && tia.timing.h() >= 226 && tia.timing.rsync_origin.is_none() {
                late_strobes += 1;
                Some((3, rng.next() as u8))
            } else if rng.below(100) < density {
                let register = match rng.below(8) {
                    0 => 0x2a,
                    1 => 0x10 + rng.below(5) as u8,
                    2 => 0x20 + rng.below(6) as u8,
                    3 => 0x04 + rng.below(2) as u8,
                    _ => rng.below(0x2d) as u8,
                };
                // The pinned-hash run keeps its pre-fix stream, so it still
                // trades a strobe near the line end for WSYNC.
                let register = if register == 3 && !late_rsync && tia.timing.h() >= 222 {
                    2
                } else {
                    register
                };
                Some((register, rng.next() as u8))
            } else {
                None
            };
            let (outcome, want, trace) = loop {
                let (mut want, mut trace) = (tia, Record::default());
                if let Run::Done(boundary) =
                    reference_run(&mut want, cursor, to, write, rev, &mut trace)
                {
                    break (boundary, want, trace);
                }
                to = cursor + (to - cursor) / 2;
            };
            let mut actual = Record::default();
            let mut after = tia;
            let boundary = after.run(cursor, to, write, rev, &mut actual);
            if check {
                let (mut again, mut tagged) = (tia, Tagged::default());
                let tagged_boundary = again.run(cursor, to, write, rev, &mut tagged);
                assert_eq!(tagged_boundary, outcome, "trial {trial} cut {cursor}..{to}");
                assert_eq!(tagged.codes.0, trace.0, "trial {trial} cut {cursor}..{to}");
                assert_eq!(again, want, "trial {trial} cut {cursor}..{to}");
                assert_eq!(tagged.tags.len(), trace.0.len());
                assert!(
                    tagged
                        .tags
                        .iter()
                        .all(|&tag| tag & !(TAG_SOURCES | TAG_PRIORITY | TAG_SCORE) == 0)
                );
                assert_eq!(boundary, outcome, "trial {trial} cut {cursor}..{to}");
                assert_eq!(actual.0, trace.0, "trial {trial} cut {cursor}..{to}");
                assert_eq!(after, want, "trial {trial} cut {cursor}..{to}");
            }
            for (at, code) in &actual.0 {
                fold(&mut hash, *at);
                fold(&mut hash, u64::from(*code));
            }
            fold(&mut hash, u64::from(boundary.is_some()));
            fold(&mut hash, after.collisions);
            fold(&mut hash, u64::from(after.timing.h()));
            for object in [after.players[0].obj, after.players[1].obj, after.ball.obj] {
                fold(&mut hash, u64::from(object.c));
            }
            tia = after;
            cursor = to;
        }
    }
    (hash, late_strobes)
}

#[test]
fn a2600_run_matches_the_one_clock_loop_under_random_cuts() {
    assert!(fuzz(0x2600_0990, 1200, true, false).0 != 0);
    // Strobes at every phase, including h >= 226: the counter proves the seed
    // really delivers RSYNC at the last two clocks of a line.
    let (hash, late_strobes) = fuzz(0x2600_1069, 1200, true, true);
    assert!(hash != 0);
    assert!(late_strobes > 0, "no RSYNC strobe at h >= 226");
}

// Recorded on the chip model before PERF1. Any change is a behaviour change.
#[test]
fn a2600_run_output_is_stable_across_optimisation() {
    assert_eq!(
        fuzz(0x2600_0991, 600, false, false).0,
        0xf200_a14f_773c_3d77
    );
}

#[test]
fn a2600_tags_name_the_lit_sources_and_the_priority_bit() {
    for (control, priority) in [(0, 0), (2, TAG_SCORE), (4, TAG_PRIORITY)] {
        let mut tia = Tia::COLD;
        tia.control = control;
        tia.colours = [1, 2, 3, 4];
        tia.pf = [0xf0, 0, 0];
        let mut out = Tagged::default();
        let to = u64::from(crate::LINE_TICKS);
        tia.run(0, to, None, Revision::default(), &mut out);
        assert_eq!(out.tags.len(), 228);
        // The playfield starts at colour clock 68 and nothing else is lit.
        assert!(out.tags[..68].iter().all(|&tag| tag & TAG_SOURCES == 0));
        assert_eq!(out.tags[68], (1 << 5) | priority);
        assert_eq!(out.tags[227] & TAG_SOURCES, 0);
    }
}
