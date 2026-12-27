// SPDX-License-Identifier: MPL-2.0
use super::*;
use top_bus::av::{
    FieldWriter, Parity, PixelLayout, SourceId, SourceLine, SourceSpan, VideoStandard,
};
use top_mc6847::{Colour, DOTS_PER_FIELD, DOTS_PER_LINE, LINES_PER_FIELD};

fn colour(c: Colour) -> PixelCode {
    PixelCode(SourceId::Mc6847.pixel_tag() | u32::from(c as u8))
}

#[test]
fn full_field_keeps_every_dot_and_the_visible_border() {
    for part in PARTS {
        let mut system = boot(part, PROGRAM);
        let mut slot = system.slot();
        let field = system.tvboy_field_target().unwrap();
        assert_eq!(field.target, Time::pcfx(441_568_512));
        let mut lines = vec![SourceLine::default(); LINES_PER_FIELD];
        let mut spans = vec![SourceSpan::default(); LINES_PER_FIELD];
        let mut codes = vec![PixelCode(0); DOTS_PER_FIELD as usize];
        let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
        for at in [
            1,
            HS,
            HS + 1,
            FETCH + 1,
            ACTIVE + 3,
            FS,
            FS + 1,
            FIELD_TICKS,
        ] {
            capture(&mut system, &mut slot, at, &mut writer);
        }
        let picture = system.tvboy_finish_field(field, writer).unwrap();
        assert_eq!(picture.source, SourceId::Mc6847);
        assert_eq!(picture.source.layout(), PixelLayout::Native);
        assert_eq!(picture.info.standard, VideoStandard::Ntsc);
        assert_eq!(picture.info.parity, Parity::Progressive);
        assert!(picture.info.aligned && picture.info.complete);
        assert!(picture.digest().is_some());
        assert_eq!(picture.lines.len(), 262);
        assert_eq!(picture.spans.len(), 262);
        assert_eq!(picture.codes.len(), 456 * 262);
        let mut visible = 0;
        for (index, &code) in picture.codes.iter().enumerate() {
            let (line, x) = (index / DOTS_PER_LINE, index % DOTS_PER_LINE);
            assert_eq!(code.source_tag(), SourceId::Mc6847 as u8);
            let outside = line >= 243 || !(36..408).contains(&x);
            assert_eq!(code.is_blank(picture.source), outside);
            visible += usize::from(!outside);
        }
        assert_eq!(visible, 372 * 243);
        let dot = |line: usize, x: usize| picture.codes[line * DOTS_PER_LINE + x];
        assert_eq!(dot(0, 36), colour(Colour::Black));
        assert_eq!(dot(25, 93), colour(Colour::Green));
        assert_eq!(dot(25, 94), colour(Colour::Red));
        assert_eq!(dot(25, 95), colour(Colour::Red));
        assert_eq!(dot(25, 96), colour(Colour::Green));
        assert_eq!(dot(216, 349), colour(Colour::Blue));
        assert_eq!(dot(216, 350), colour(Colour::Green));
        assert_eq!(system.machine().board().mcu().counter(), 14_934);
        assert_eq!(system.machine().board().peek(0x80), 0x5a);
    }
}

#[test]
fn partial_field_keeps_physical_offset_and_short_buffers_never_digest() {
    let mut system = boot(Mc6801U4, PROGRAM);
    let mut slot = system.slot();
    let mut lines = [SourceLine::default(); 1];
    let mut spans = [SourceSpan::default(); 1];
    let mut codes = [PixelCode(0); DOTS_PER_LINE];
    let full = system.tvboy_field_target().unwrap();
    let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
    capture(&mut system, &mut slot, FIELD_TICKS, &mut writer);
    assert!(
        system
            .tvboy_finish_field(full, writer)
            .unwrap()
            .digest()
            .is_none()
    );

    let start = 2 * FIELD_TICKS - LINE_TICKS + 3 * DOT_TICKS + 1;
    run(&mut system, start);
    let field = system.tvboy_field_target().unwrap();
    let writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
    assert!(system.tvboy_finish_field(field, writer).is_none());
    let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
    capture(&mut system, &mut slot, field.target.edge, &mut writer);
    let picture = system.tvboy_finish_field(field, writer).unwrap();
    assert_eq!(picture.info.index, 1);
    assert!(!picture.info.complete && !picture.info.aligned);
    let cut = picture.info.start_cut.unwrap();
    assert_eq!((cut.raster, cut.offset), (261, 3 * DOT_TICKS + 1));
    assert_eq!(picture.lines[0].origin, 2 * FIELD_TICKS - LINE_TICKS);
    assert_eq!(picture.spans[0].start, 4 * DOT_TICKS);
    assert_eq!(picture.spans[0].count, 452);
    assert!(picture.digest().is_none());
}

#[test]
fn right_edge_owns_the_sample_even_with_pixels_disabled() {
    struct Audio(Vec<[i16; 2]>);
    impl FrameSink for Audio {
        fn wants_pixels(&self) -> bool {
            false
        }

        fn span(&mut self, _: Span, _: &[PixelCode]) {
            panic!("unrequested picture")
        }

        fn pcm(&mut self, batch: PcmBatch<'_>) {
            assert_eq!(batch.first, self.0.len() as u64);
            self.0.extend_from_slice(batch.frames);
        }
    }
    let mut system = boot(Hd6801V0P, &[0x86, 0x60, 0x97, 2, 0x97, 0]);
    let mut slot = system.slot();
    let mut audio = Audio(Vec::new());
    capture(&mut system, &mut slot, SAMPLE_TICKS, &mut audio);
    assert!(audio.0.is_empty());
    assert_eq!(system.tvboy_audio_position(), 0);
    capture(&mut system, &mut slot, SAMPLE_TICKS + 1, &mut audio);
    let on = 10 * E_TICKS - CLOCK_TICKS;
    let gain = top_tvboy::FULL_GAIN;
    let mean = gain * (SAMPLE_TICKS - on) / SAMPLE_TICKS;
    assert_eq!(audio.0, [[i16::try_from(mean * 32_767 / gain).unwrap(); 2]]);
    capture(&mut system, &mut slot, 2 * SAMPLE_TICKS + 1, &mut audio);
    assert_eq!(audio.0[1], [i16::MAX; 2]);
    assert_eq!(system.tvboy_audio_position(), 2);
    system.tvboy_reset().unwrap();
    capture(&mut system, &mut slot, 3 * SAMPLE_TICKS + 1, &mut audio);
    // Reset releases P16. The program charges it again after vectoring.
    assert!(audio.0[2][0] > 0 && audio.0[2][0] < i16::MAX);
}

#[test]
fn irregular_splits_match_three_fields_and_a_partial_sample() {
    for part in PARTS {
        let end = 3 * FIELD_TICKS + 113;
        let mut one = boot(part, PROGRAM);
        let mut split = boot(part, PROGRAM);
        let mut slot = one.slot();
        let mut expected = Capture::default();
        capture(&mut one, &mut slot, end, &mut expected);
        let mut actual = Capture::default();
        let mut edges = vec![
            0,
            SAMPLE_TICKS,
            HS,
            LINE_TICKS,
            FETCH,
            ACTIVE,
            FS,
            FS + IRQ_TICKS,
            FIELD_TICKS,
            2 * FIELD_TICKS,
            3 * FIELD_TICKS,
        ];
        for clock in 0..=4 {
            edges.push(18 * E_TICKS + clock * CLOCK_TICKS);
        }
        for tick in (173..end).step_by(2_478_817) {
            edges.push(tick);
        }
        edges.sort_unstable();
        for edge in edges {
            for at in [edge.saturating_sub(1), edge, edge + 1] {
                if at >= split.cut().edge {
                    capture(&mut split, &mut slot, at, &mut actual);
                }
            }
        }
        capture(&mut split, &mut slot, end, &mut actual);
        assert!(one.machine().board() == split.machine().board());
        assert_eq!(actual.dots.len(), 3 * 119_472 + 1);
        assert_eq!(actual.pcm.len() as u64, split.tvboy_audio_position());
        assert!(
            actual
                .dots
                .iter()
                .zip(0_u64..)
                .all(|(&(tick, _), i)| tick == i * DOT_TICKS)
        );
        assert!(
            actual
                .pcm
                .iter()
                .zip(0_u64..)
                .all(|(&(index, [l, r]), i)| index == i && l == r)
        );
        assert!(actual.pcm[2].1[0] > actual.pcm[1000].1[0]);
        actual.assert_matches(&expected, end);
        let mut silent = boot(part, PROGRAM);
        run(&mut silent, end);
        assert!(silent.machine().board() == one.machine().board());
    }
}
