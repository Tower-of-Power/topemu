// SPDX-License-Identifier: MPL-2.0
//! The picture that reaches the frame sink, in both vertical profiles.

extern crate alloc;

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_bus::av::{
    Field, FieldCut, FieldWriter, FrameSink, PixelCode, SourceId, SourceLine, SourceSpan, Span,
};
use top_core::{Play, RunOutcome, System};
use top_odyssey::{
    card::{Card, LinkSet},
    timing::{FREE_FIELD_TICKS, LINE_TICKS, LOCKED_FIELD_TICKS, VerticalLock},
};
use top_state::file::Directory;
use top_time::Time;

use crate::{Config, MAX_ROWS, MAX_SPANS, Odyssey, OdysseyExt};

const LOCKS: [(VerticalLock, u64); 2] = [
    (VerticalLock::Locked, LOCKED_FIELD_TICKS),
    (VerticalLock::Free, FREE_FIELD_TICKS),
];

struct Arena {
    lines: Vec<SourceLine>,
    spans: Vec<SourceSpan>,
    codes: Vec<PixelCode>,
}

impl Arena {
    fn new() -> Self {
        Self {
            lines: vec![SourceLine::default(); MAX_ROWS],
            spans: vec![SourceSpan::default(); MAX_SPANS],
            codes: vec![PixelCode(0); MAX_SPANS],
        }
    }
}

struct Sink<'a>(FieldWriter<'a>);

impl FrameSink for Sink<'_> {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.0.span(span, codes);
    }

    fn raster_span(&mut self, origin: u64, span: Span, codes: &[PixelCode]) {
        self.0.raster_span(origin, span, codes);
    }
}

fn power_on(links: LinkSet, lock: VerticalLock) -> System<Odyssey> {
    let config = Config {
        lock,
        links,
        ..Config::default()
    };
    Odyssey::power_on(config, NonZeroU64::MIN).unwrap()
}

fn power_on_with_rifle(links: LinkSet, lock: VerticalLock) -> System<Odyssey> {
    let config = Config {
        lock,
        links,
        rifle: true,
        ..Config::default()
    };
    Odyssey::power_on(config, NonZeroU64::MIN).unwrap()
}

/// Run without a picture.
fn skip_to(system: &mut System<Odyssey>, tick: u64) {
    let mut recovery = system.slot();
    let outcome = system.run_until(&mut Play, Time::md(tick), &mut recovery);
    assert!(matches!(outcome, RunOutcome::Reached(_)));
}

/// Capture up to the next vertical edge, with `cuts` on the way.
fn capture<'a>(system: &mut System<Odyssey>, cuts: &[u64], arena: &'a mut Arena) -> Field<'a> {
    let field = system.odyssey_field_target().unwrap();
    let mut sink = Sink(FieldWriter::new(
        &mut arena.lines,
        &mut arena.spans,
        &mut arena.codes,
    ));
    for target in cuts.iter().copied().chain([field.target.edge]) {
        let at = Time::md(target);
        let mut recovery = system.slot();
        let outcome = system.run_odyssey_with_output(&mut Play, at, &mut recovery, &mut sink);
        assert!(matches!(outcome, RunOutcome::Reached(reached) if reached == at));
    }
    system.odyssey_finish_field(field, sink.0).unwrap()
}

fn row_ticks(field: &Field<'_>, line: &SourceLine) -> u64 {
    let first = line.first_span as usize;
    field.spans[first..first + line.span_count as usize]
        .iter()
        .map(|span| span.period * u64::from(span.count))
        .sum()
}

/// Every code of the field as an amount of light, or `None` for blank.
fn lights(field: &Field<'_>) -> Vec<Option<u32>> {
    let source = SourceId::OdysseySummer;
    let light = |code: &PixelCode| (!code.is_blank(source)).then(|| code.light_amount(source));
    let lights = field.codes.iter().map(light);
    lights.map(|light| light.map(Option::unwrap)).collect()
}

#[test]
fn a_locked_field_has_262_whole_rows() {
    let mut system = power_on(Card::Card1.links(), VerticalLock::Locked);
    let mut arena = Arena::new();
    for index in 0..2 {
        let field = capture(&mut system, &[], &mut arena);
        assert_eq!((field.info.index, field.info.start_cut), (index, None));
        assert!(field.info.complete && field.info.aligned);
        assert_eq!(field.source, SourceId::OdysseySummer);
        assert_eq!(field.lines.len(), 262);
        assert!(
            field
                .lines
                .iter()
                .all(|l| row_ticks(&field, l) == LINE_TICKS)
        );
    }
}

#[test]
fn free_fields_cut_a_line_in_two() {
    let mut system = power_on(Card::Card1.links(), VerticalLock::Free);
    let mut arena = Arena::new();
    let mut last_part = 0;
    let mut offset = 0;
    let mut both = [false; 2];
    for _ in 0..12 {
        let field = capture(&mut system, &[], &mut arena);
        assert!(field.info.complete && field.info.aligned);
        let cut = (offset != 0).then_some(FieldCut {
            raster: 0,
            offset,
            line_ticks: LINE_TICKS,
        });
        assert_eq!(field.info.start_cut, cut);
        let rows = if offset <= 7_935 { 263 } else { 264 };
        both[usize::from(rows == 264)] = true;
        assert_eq!(field.lines.len(), rows, "offset {offset}");
        assert_eq!(field.spans[0].start, offset);
        if offset != 0 {
            let first_part = row_ticks(&field, &field.lines[0]);
            assert_eq!(last_part + first_part, LINE_TICKS);
        }
        last_part = row_ticks(&field, field.lines.last().unwrap());
        offset = (offset + 2_303) % LINE_TICKS;
    }
    assert_eq!(both, [true; 2]);
}

#[test]
fn the_offset_returns_to_zero_after_a_full_cycle() {
    // The last row of the last field is whole and the next opens on a line.
    let cycle = LINE_TICKS * FREE_FIELD_TICKS;
    let mut system = power_on(LinkSet::EMPTY, VerticalLock::Free);
    skip_to(&mut system, cycle - FREE_FIELD_TICKS);
    let mut arena = Arena::new();
    let field = capture(&mut system, &[], &mut arena);
    assert_eq!(field.info.start_cut.unwrap().offset, 7_935);
    assert_eq!(field.lines.len(), 263);
    assert_eq!(row_ticks(&field, field.lines.last().unwrap()), LINE_TICKS);
    let field = capture(&mut system, &[], &mut arena);
    assert_eq!((field.info.index, field.info.start_cut), (LINE_TICKS, None));
}

#[test]
fn stops_and_restores_do_not_change_the_picture() {
    for (lock, ticks) in LOCKS {
        let start = 3 * ticks;
        let end = start + ticks;
        let cuts = [
            // Inside the vertical sync pulse, inside a line, at a line start
            // and around the field edges.
            start + 1,
            start + 500,
            start - start % LINE_TICKS + 60 * LINE_TICKS + 700,
            start - start % LINE_TICKS + 100 * LINE_TICKS,
            start - start % LINE_TICKS + 100 * LINE_TICKS + 1,
            end - 1,
        ];
        let mut arena = Arena::new();
        let mut whole = power_on(Card::Card1.links(), lock);
        skip_to(&mut whole, start);
        let expected = capture(&mut whole, &[], &mut arena).digest().unwrap();

        let mut split = power_on(Card::Card1.links(), lock);
        skip_to(&mut split, start);
        let digest = capture(&mut split, &cuts, &mut arena).digest();
        assert_eq!(digest, Some(expected), "{lock:?}");

        // A save inside the last line of the field before.
        let mut saved = power_on(Card::Card1.links(), lock);
        skip_to(&mut saved, start - 300);
        let mut scratch = saved.state_scratch();
        let (length, entries) = saved.odyssey_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0; length];
        let written = saved
            .odyssey_save_file(&mut file, &mut scratch, &[])
            .unwrap();
        let mut loaded = power_on(Card::Card1.links(), lock);
        let mut scratch = loaded.state_scratch();
        let mut directory = Directory::new(entries);
        loaded
            .odyssey_load_file(&file[..written], &mut scratch, &mut directory)
            .unwrap();
        // The rest of that line is what the uninterrupted run delivers.
        let mut other = Arena::new();
        let rest = capture(&mut loaded, &[], &mut other);
        assert!(!rest.info.complete && rest.info.start_cut.is_some());
        let digest = capture(&mut loaded, &[], &mut arena).digest();
        assert_eq!(digest, Some(expected), "{lock:?}");
    }
}

#[test]
fn the_same_still_picture_at_another_offset_has_another_digest() {
    let mut system = power_on(Card::Card2.links(), VerticalLock::Free);
    // Nothing on this card moves by itself.
    skip_to(&mut system, 60 * FREE_FIELD_TICKS);
    let mut arena = Arena::new();
    let first = capture(&mut system, &[], &mut arena).digest().unwrap();
    let second = capture(&mut system, &[], &mut arena).digest().unwrap();
    assert_ne!(first, second);
}

#[test]
fn no_card_is_blank_and_dark_spots_are_grey() {
    for (lock, ticks) in LOCKS {
        let mut arena = Arena::new();
        let mut off = power_on(LinkSet::EMPTY, lock);
        skip_to(&mut off, ticks);
        let field = capture(&mut off, &[], &mut arena);
        assert!(field.info.complete);
        assert!(field.lines.iter().all(|line| line.span_count == 1));
        assert!(lights(&field).iter().all(Option::is_none));

        // Card 9 shows player 2 alone, and a rifle hit puts it out.
        // Its position capacitors are empty at power on and charge first.
        let mut on = power_on(Card::Card9.links(), lock);
        skip_to(&mut on, 60 * ticks);
        let field = capture(&mut on, &[], &mut arena);
        let lit = lights(&field);
        for level in [None, Some(1), Some(2)] {
            assert!(lit.contains(&level), "{level:?}");
        }
        // Below the vertical sync a row is sync, then grey, then maybe a spot.
        // The field edge can cut the last one anywhere.
        let whole = [None, Some(1), Some(2), Some(1)];
        let rows = &field.lines[10..];
        for (index, line) in rows.iter().enumerate() {
            let first = line.first_span as usize;
            let row = &lit[first..first + line.span_count as usize];
            assert!(whole.starts_with(row), "{row:?}");
            assert!(matches!(row.len(), 2 | 4) || index + 1 == rows.len());
        }

        let mut hit = power_on_with_rifle(Card::Card9.links(), lock);
        skip_to(&mut hit, 60 * ticks);
        assert!(hit.odyssey_rifle_trigger(u16::MAX).unwrap());
        let dark = lights(&capture(&mut hit, &[], &mut arena));
        assert!(dark.contains(&Some(1)) && !dark.contains(&Some(2)));
    }
}

#[test]
fn a_field_entered_part_way_is_incomplete() {
    let mut system = power_on(Card::Card1.links(), VerticalLock::Locked);
    skip_to(&mut system, 40 * LINE_TICKS + 9);
    let mut arena = Arena::new();
    let field = capture(&mut system, &[], &mut arena);
    assert!(!field.info.complete && !field.info.aligned);
    let cut = field.info.start_cut.unwrap();
    assert_eq!((cut.raster, cut.offset), (40, 9));
    assert_eq!(field.digest(), None);
}
