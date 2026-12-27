// SPDX-License-Identifier: MPL-2.0
//! Tests of the slot allocator and the fetch patterns. The expected line
//! comes from the counts and the slot diagram of the hardware manual.

extern crate std;

use std::string::{String, ToString};
use std::vec::Vec;

use super::*;
use crate::lisa::{BPAGEM, BPL32, SPAGEM, SPR32};
use crate::planes::{Control, PlaneDma};

const ALL: u16 = DMAEN | BPLEN | COPEN | BLTEN | SPREN | DSKEN | 0x000F;
const LORES: u16 = 0;

/// The owners of a PAL line in low resolution, with a fetch between
/// `window` when there is one.
fn line(dmacon: u16, window: Option<(u16, u16)>, planes: u8, base: Requests) -> Vec<Owner> {
    let mut allocator = Allocator::default();
    let mut dma = PlaneDma::default();
    let (start, stop) = window.unwrap_or_default();
    let control = Control {
        pattern: Pattern::new(LORES, 0),
        planes,
        start,
        stop,
        dma: true,
        window: window.is_some(),
        unlimited: false,
    };
    (0..227)
        .map(|clock| {
            let slot = Slot::short(clock);
            let fetch = dma.advance(slot, control).fetch;
            allocator.grant(slot, dmacon, Requests { fetch, ..base })
        })
        .collect()
}

fn busy() -> Requests {
    Requests {
        disk: 0b111,
        audio: 0b1111,
        sprites: 0xFF,
        ..Requests::default()
    }
}

/// `DDFSTRT` and `DDFSTOP` of a normal picture.
const NORMAL: Option<(u16, u16)> = Some((0x38, 0xD0));

fn count(line: &[Owner], wanted: impl Fn(&Owner) -> bool) -> usize {
    line.iter().filter(|owner| wanted(owner)).count()
}

fn print(owners: &[Owner]) -> String {
    owners
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn the_line_has_the_counts_of_the_manual() {
    let line = line(ALL, NORMAL, 4, busy());
    assert_eq!(count(&line, |o| *o == Owner::Refresh), 4);
    assert_eq!(count(&line, |o| *o == Owner::Disk), 3);
    assert_eq!(count(&line, |o| matches!(o, Owner::Audio(_))), 4);
    assert_eq!(count(&line, |o| matches!(o, Owner::Sprite(..))), 16);
    assert_eq!(count(&line, |o| matches!(o, Owner::Plane(_))), 80);
}

#[test]
fn the_line_prints_as_the_diagram_of_the_manual() {
    let line = line(ALL, NORMAL, 6, busy());
    assert_eq!(
        print(&line[..0x48]),
        "-- RF -- RF -- RF -- DK -- DK -- DK -- A0 -- A1 \
         -- A2 -- A3 -- S0 -- S0 -- S1 -- S1 -- S2 -- S2 \
         -- S3 -- S3 -- S4 -- S4 -- S5 -- S5 -- S6 -- S6 \
         -- S7 -- S7 -- -- -- -- \
         -- P4 P6 P2 -- P3 P5 P1 -- P4 P6 P2 -- P3 P5 P1"
    );
    assert_eq!(
        print(&line[0xD0..]),
        "-- P4 P6 P2 -- P3 P5 P1 -- -- -- -- -- -- -- -- -- -- RF"
    );
}

#[test]
fn each_channel_goes_away_with_its_enable_and_with_the_master() {
    type Kind = fn(&Owner) -> bool;
    let channels: [(u16, Kind); 5] = [
        (BPLEN, |o| matches!(o, Owner::Plane(_))),
        (SPREN, |o| matches!(o, Owner::Sprite(..))),
        (DSKEN, |o| *o == Owner::Disk),
        (AUD0EN, |o| *o == Owner::Audio(0)),
        (AUD0EN << 3, |o| *o == Owner::Audio(3)),
    ];
    let full = line(ALL, NORMAL, 4, busy());
    for (enable, kind) in channels {
        let without = line(ALL & !enable, NORMAL, 4, busy());
        assert!(count(&full, kind) > 0);
        for (before, after) in full.iter().zip(&without) {
            let expected = if kind(before) { Owner::Free } else { *before };
            assert_eq!(*after, expected);
        }
    }
    let off = line(ALL & !DMAEN, NORMAL, 4, busy());
    assert_eq!(count(&off, |o| *o == Owner::Refresh), 4);
    assert_eq!(count(&off, |o| *o == Owner::Free), 223);
}

#[test]
fn the_copper_takes_free_even_clocks_only() {
    let requests = Requests {
        copper: true,
        ..busy()
    };
    let owners = line(ALL, NORMAL, 6, requests);
    for (clock, owner) in owners.iter().enumerate() {
        if *owner == Owner::Copper {
            assert!(clock % 2 == 0 || clock == 0xE1);
        }
    }
    // Two of the four even clocks of a six-plane block are left.
    assert_eq!(count(&owners[0x38..0xD8], |o| *o == Owner::Copper), 2 * 20);
    let off = line(ALL & !COPEN, NORMAL, 6, requests);
    assert_eq!(count(&off, |o| *o == Owner::Copper), 0);
}

#[test]
fn an_early_fetch_costs_sprites_even_in_unused_clocks() {
    let sprites = |start| {
        count(&line(ALL, Some((start, 0xD0)), 1, busy()), |o| {
            matches!(o, Owner::Sprite(..))
        })
    };
    assert_eq!(sprites(0x38), 16);
    assert_eq!(sprites(0x30), 14);
    assert_eq!(sprites(0x18), 2);
}

#[test]
fn the_processor_takes_one_clock_in_four_from_the_blitter() {
    let both = Requests {
        blitter: BlitterRequest::Access,
        processor: true,
        ..Requests::default()
    };
    let owners = line(ALL, None, 0, both);
    assert_eq!(
        print(&owners[0x41..0x51]),
        "BL BL BL CP BL BL BL CP BL BL BL CP BL BL BL CP"
    );
    let nasty = line(ALL | BLTPRI, None, 0, both);
    assert_eq!(count(&nasty, |o| *o == Owner::Processor), 0);
    let last = Requests {
        blitter: BlitterRequest::Final,
        ..both
    };
    assert_eq!(
        count(&line(ALL, None, 0, last), |o| *o == Owner::Processor),
        0
    );
    let alone = line(ALL & !BLTEN, None, 0, both);
    assert_eq!(count(&alone, |o| *o == Owner::Processor), 223);
}

#[test]
fn clocks_lost_to_any_user_count_as_waiting() {
    let mut allocator = Allocator::default();
    let requests = Requests {
        blitter: BlitterRequest::Access,
        processor: true,
        ..Requests::default()
    };
    let fetching = Requests {
        fetch: Fetch::Plane(0),
        ..requests
    };
    for _ in 0..5 {
        assert_eq!(
            allocator.grant(Slot::short(0x40), ALL, fetching),
            Owner::Plane(0)
        );
    }
    assert_eq!(
        allocator.grant(Slot::short(0x40), ALL, requests),
        Owner::Processor
    );
    assert_eq!(allocator.waited, 0);
    allocator.grant(Slot::short(0x40), ALL, requests);
    assert_eq!(allocator.waited, 1);
    let quiet = Requests {
        processor: false,
        ..requests
    };
    allocator.grant(Slot::short(0x40), ALL, quiet);
    assert_eq!(allocator.waited, 0);
}

/// One block as the table of the module header writes it.
fn block(pattern: Pattern, planes: u8) -> String {
    (0..pattern.block())
        .map(|offset| match pattern.at(offset, planes) {
            Fetch::Plane(plane) => char::from(b'1' + plane),
            Fetch::Idle | Fetch::Unused => '-',
        })
        .collect()
}

#[test]
fn every_pattern_matches_the_table() {
    let free = |used: &str, clocks: usize| String::from(used) + &"-".repeat(clocks);
    let table = [
        (LORES, 0, free("84627351", 0), 8),
        (HIRES, 0, free("4231", 0), 8),
        (SHRES, 0, free("21", 0), 8),
        (LORES, BPL32, free("84627351", 8), 16),
        (HIRES, BPL32, free("84627351", 0), 8),
        (SHRES, BPL32, free("4231", 0), 8),
        (LORES, BPL32 | BPAGEM, free("84627351", 24), 32),
        (HIRES, BPL32 | BPAGEM, free("84627351", 8), 16),
        (SHRES, BPL32 | BPAGEM, free("84627351", 0), 8),
    ];
    for (bplcon0, fmode, expected, unit) in table {
        let pattern = Pattern::new(bplcon0, fmode);
        assert_eq!(block(pattern, pattern.max_planes()), expected);
        assert_eq!(pattern.unit(), unit);
        if fmode == BPL32 {
            assert_eq!(Pattern::new(bplcon0, BPAGEM), pattern);
        }
    }
    assert_eq!(block(Pattern::new(LORES, 0), 5), "-4-2-351");
    assert_eq!(block(Pattern::new(HIRES, 0), 5), "----");
}

/// The programmed line can wrap on either parity, independently of LOL.
/// The extension of the fixed-line rule to these counts is U-4983.
#[test]
fn copper_retry_tracks_the_programmed_wrap() {
    use CopperTurn::{Lost, None, Open};
    let turns = |last, long_line| {
        [last - 2, last - 1, last].map(|clock| {
            copper_turn(
                Slot {
                    clock,
                    long_line,
                    last,
                },
                ALL,
                busy(),
            )
        })
    };
    assert_eq!(turns(0x70, true), [Lost, Open, None]);
    assert_eq!(turns(0x71, false), [None, Open, None]);
    assert_eq!(turns(0xFF, false), [None, Open, None]);
}

#[test]
fn the_copper_loses_the_slot_where_a_short_line_wraps() {
    let turn = |clock, long_line| {
        let slot = if long_line { Slot::long } else { Slot::short };
        copper_turn(slot(clock), ALL, busy())
    };
    let short: Vec<_> = (0xDD..=0xE2).map(|clock| turn(clock, false)).collect();
    assert_eq!(
        short,
        [
            CopperTurn::None,
            CopperTurn::Open,
            CopperTurn::None,
            CopperTurn::Lost,
            CopperTurn::Open,
            CopperTurn::None,
        ]
    );
    let long: Vec<_> = (0xDF..=0xE3).map(|clock| turn(clock, true)).collect();
    assert_eq!(
        long,
        [
            CopperTurn::None,
            CopperTurn::Open,
            CopperTurn::None,
            CopperTurn::Open,
            CopperTurn::None,
        ]
    );
    let requests = Requests {
        copper: true,
        blitter: BlitterRequest::Access,
        ..Requests::default()
    };
    let owners = line(ALL, None, 0, requests);
    assert_eq!(print(&owners[0xDD..]), "BL CO BL CX CO RF");
}

#[test]
fn fetch_mode_reads_every_width_and_alignment() {
    assert_eq!(FetchMode::bitplanes(0), FetchMode::Normal);
    assert_eq!(FetchMode::bitplanes(BPL32), FetchMode::Wide32);
    assert_eq!(FetchMode::bitplanes(BPAGEM), FetchMode::DoubleCas16);
    assert_eq!(FetchMode::bitplanes(BPL32 | BPAGEM), FetchMode::Wide64);
    assert_eq!(FetchMode::sprites(0), FetchMode::Normal);
    assert_eq!(FetchMode::sprites(SPR32), FetchMode::Wide32);
    assert_eq!(FetchMode::sprites(SPAGEM), FetchMode::DoubleCas16);
    assert_eq!(FetchMode::sprites(SPR32 | SPAGEM), FetchMode::Wide64);
    assert_eq!(
        [
            FetchMode::Normal.words(),
            FetchMode::Wide32.words(),
            FetchMode::DoubleCas16.words(),
            FetchMode::Wide64.words(),
        ],
        [1, 2, 2, 4]
    );
    assert_eq!(
        [
            FetchMode::Normal.bytes(),
            FetchMode::Wide32.bytes(),
            FetchMode::DoubleCas16.bytes(),
            FetchMode::Wide64.bytes(),
        ],
        [2, 4, 4, 8]
    );

    let read_long = |at: u32| {
        assert_eq!(at & 3, 0);
        match at {
            0x1000 => 0x1111_2222,
            0x1004 => 0x3333_4444,
            _ => panic!("unexpected long address {at:#x}"),
        }
    };

    for (mode, expected) in [
        (
            FetchMode::Normal,
            [
                0x1111_0000_0000_0000,
                0x2222_0000_0000_0000,
                0x3333_0000_0000_0000,
                0x4444_0000_0000_0000,
            ],
        ),
        (
            FetchMode::Wide32,
            [
                0x1111_2222_0000_0000,
                0x2222_2222_0000_0000,
                0x3333_4444_0000_0000,
                0x4444_4444_0000_0000,
            ],
        ),
        (
            FetchMode::DoubleCas16,
            [
                0x1111_1111_0000_0000,
                0x2222_2222_0000_0000,
                0x3333_3333_0000_0000,
                0x4444_4444_0000_0000,
            ],
        ),
        (
            FetchMode::Wide64,
            [
                0x1111_2222_3333_4444,
                0x2222_2222_4444_4444,
                0x3333_4444_3333_4444,
                0x4444_4444_4444_4444,
            ],
        ),
    ] {
        for (offset, want) in [0_u32, 2, 4, 6].into_iter().zip(expected) {
            assert_eq!(
                mode.read(0x1000 + offset, read_long),
                want,
                "{mode:?} +{offset}"
            );
        }
    }
}

#[test]
fn fetch_mode_pointer_arithmetic_suppresses_low_carries() {
    // Normal 16-bit mode: flat addition, bit 0 ignored, 2 MiB wrap.
    assert_eq!(FetchMode::Normal.advance_pointer(0x1002, 0), 0x1004);
    assert_eq!(FetchMode::Normal.advance_pointer(0x1002, 2), 0x1006);
    assert_eq!(FetchMode::Normal.advance_pointer(0x1002, -2), 0x1002);
    assert_eq!(FetchMode::Normal.advance_pointer(0x1F_FFFE, 0), 0);

    // 32-bit modes (1 and 2): no carry out of bits 1-0.
    for mode in [FetchMode::Wide32, FetchMode::DoubleCas16] {
        assert_eq!(mode.advance_pointer(0x1000, 0), 0x1004);
        assert_eq!(mode.advance_pointer(0x1002, 0), 0x1006);
        assert_eq!(mode.advance_pointer(0x1000, 4), 0x1008);
        assert_eq!(mode.advance_pointer(0x1000, -4), 0x1000);
        assert_eq!(mode.advance_pointer(0x1000, 2), 0x1006);
        assert_eq!(mode.advance_pointer(0x1000, -2), 0x1002);
        assert_eq!(mode.advance_pointer(0x1002, 2), 0x1004);
        assert_eq!(mode.advance_pointer(0x1002, 3), 0x1004);
        assert_eq!(mode.advance_pointer(0x1002, -2), 0x1000);
        assert_eq!(mode.advance_pointer(0x1002, -6), 0x0FFC);
        assert_eq!(mode.advance_pointer(0x1F_FFFE, 0), 0x00_0002);
        assert_eq!(mode.advance_pointer(0x1F_FFFE, 2), 0x00_0000);
    }

    // 64-bit mode (3): no carry out of bits 2-0.
    assert_eq!(FetchMode::Wide64.advance_pointer(0x1000, 0), 0x1008);
    assert_eq!(FetchMode::Wide64.advance_pointer(0x1002, 0), 0x100A);
    assert_eq!(FetchMode::Wide64.advance_pointer(0x1006, 0), 0x100E);
    assert_eq!(FetchMode::Wide64.advance_pointer(0x1000, 8), 0x1010);
    assert_eq!(FetchMode::Wide64.advance_pointer(0x1000, -8), 0x1000);
    assert_eq!(FetchMode::Wide64.advance_pointer(0x1006, 2), 0x1008);
    assert_eq!(FetchMode::Wide64.advance_pointer(0x1004, 4), 0x1008);
    assert_eq!(FetchMode::Wide64.advance_pointer(0x1004, -4), 0x1000);
    assert_eq!(FetchMode::Wide64.advance_pointer(0x1006, -2), 0x1004);
    assert_eq!(FetchMode::Wide64.advance_pointer(0x1002, 4), 0x100E);
    assert_eq!(FetchMode::Wide64.advance_pointer(0x1F_FFFA, 0), 0x00_0002);
    assert_eq!(FetchMode::Wide64.advance_pointer(0x1F_FFFE, 2), 0x00_0000);
}
