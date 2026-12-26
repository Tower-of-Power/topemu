// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::MdOutput;
use alloc::vec;

#[derive(Debug, Default, PartialEq, Eq)]
struct Picture {
    spans: Vec<(Span, usize)>,
    codes: Vec<PixelCode>,
}

impl FrameSink for Picture {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.spans.push((span, codes.len()));
        self.codes.extend_from_slice(codes);
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Output {
    md: Picture,
    mars: Picture,
    composite: Picture,
    missing: Option<AdapterObservation>,
}

fn compose(capture: &mut Capture, spans: &[(Span, usize)], batch: bool, palette: bool) -> Output {
    let mut md = MdOutput::default();
    md.spans.extend_from_slice(spans);
    let count = spans.iter().map(|(_, len)| len).sum::<usize>();
    md.codes = (0..count)
        .map(|i| {
            PixelCode(if !palette && i % 3 == 0 {
                PixelCode::MD_TRANSPARENT
            } else {
                1
            })
        })
        .collect();
    if palette {
        md.palette = Some(
            (0..count)
                .map(|i| PixelCode(if i % 3 == 0 { 0x210 } else { 0x211 }))
                .collect(),
        );
    }
    let mut out = Output::default();
    capture.batch_lines = batch;
    out.missing = capture.compose(md, &mut out.composite, Some((&mut out.md, &mut out.mars)));
    out
}

fn line(raster: u16) -> Span {
    Span {
        start: u64::from(raster) * Video::LINE,
        period: DOT,
        raster,
    }
}

#[test]
fn whole_line_mux_matches_dots_in_every_bitmap_mode() {
    let mut video = Video::new(false);
    video.regs.synced = true;
    for i in 0..=255_u16 {
        let word = i | ((i & 1) << 15);
        assert!(video.cram.write(usize::from(i) * 2, &word.to_be_bytes()));
    }
    for pointer in [0x0200_u16, 0xfffe, 0xffff] {
        for i in 0..=320_u16 {
            let address = usize::from(pointer.wrapping_add(i)) * 2;
            let word = (i.wrapping_mul(257) ^ 0x8001).to_be_bytes();
            assert!(video.pages[0].write(address, &word));
        }
        assert!(video.pages[0].write(2, &pointer.to_be_bytes()));
        for mode in [0, 1, 2, 3, 0x80, 0x81, 0x82, 0x83] {
            video.regs.line_mode = mode;
            for shifted in [false, true] {
                video.regs.line_shift = shifted;
                let mut capture = Capture::new(Video::LINE);
                capture.advance(&video, 2 * Video::LINE);
                assert_eq!(capture.spans, [(line(1), WIDTH)]);
                let mut md = line(1);
                md.start -= 9 * DOT;
                for palette in [false, true] {
                    let spans = [(md, WIDTH + 24)];
                    let model = compose(&mut capture, &spans, false, palette);
                    assert_eq!(compose(&mut capture, &spans, true, palette), model);
                    let mut row = model.md.codes.clone();
                    let mut rows = Rows {
                        spans: &capture.spans,
                        codes: &capture.codes,
                    };
                    assert!(rows.blend_line(md, &mut row));
                    assert_eq!(row, model.composite.codes);
                    assert!(rows.spans.is_empty() && rows.codes.is_empty());
                }
            }
        }
    }
}

#[test]
fn split_rows_and_grid_changes_resume_the_dot_walk() {
    let mut video = Video::new(false);
    video.regs.synced = true;
    video.regs.line_mode = 0x81;
    let mut capture = Capture::new(0);
    let write = Video::LINE + 117 * DOT + 1;
    capture.advance(&video, write);
    assert!(video.cram.write(0, &0x1234_u16.to_be_bytes()));
    capture.advance(&video, 5 * Video::LINE);
    let mut shifted = line(3);
    shifted.start += 1;
    let spans = [
        (line(0), WIDTH),
        (line(1), WIDTH),
        (line(2), WIDTH),
        (shifted, WIDTH),
        (line(4), WIDTH),
    ];
    let model = compose(&mut capture, &spans, false, false);
    assert_eq!(compose(&mut capture, &spans, true, false), model);
    let row = &model.composite.codes[WIDTH..2 * WIDTH];
    assert_eq!(row[117].0 & 0x7fff, 0);
    assert_eq!(row[118].0 & 0x7fff, 0x1234);

    let mut rows = Rows {
        spans: &capture.spans,
        codes: &capture.codes,
    };
    for ((span, count), expected) in spans.into_iter().zip([true, false, true, false, true]) {
        let mut pixels = vec![PixelCode(1); count];
        assert_eq!(rows.blend_line(span, &mut pixels), expected);
        if !expected {
            assert!(pixels.iter().all(|p| p.0 == 1));
        }
    }
    let mut slow = line(0);
    slow.period += 6;
    for split in [
        vec![(slow, WIDTH)],
        vec![(line(0), WIDTH - 1), (line(1), WIDTH)],
        // A rephased source can start again before the MD span ends.
        vec![(line(0), 440)],
    ] {
        assert_eq!(
            compose(&mut capture, &split, true, true),
            compose(&mut capture, &split, false, true)
        );
    }
    video.regs.synced = false;
    capture.advance(&video, 6 * Video::LINE);
    let missing = compose(&mut capture, &spans, true, false);
    assert_eq!(missing.missing, Some(AdapterObservation::VdpPhase));
    assert_eq!(missing, compose(&mut capture, &spans, false, false));
}
