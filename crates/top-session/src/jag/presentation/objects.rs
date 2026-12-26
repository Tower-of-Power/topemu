// SPDX-License-Identifier: MPL-2.0
//! Presentation-only Object Processor capture (ADR-0005 §7, ADR-0044).
//! The session keeps a cut in the record stream for each bank exchange.
//! A discarded scheduler pass truncates both streams. A change of timeline
//! drops both and the painted frame, leaving the native raster intact.

use alloc::vec::Vec;
use core::convert::Infallible;
use top_core::{
    Apply, Event, Flow, Observer, ProbeEvent, Rewind,
    av::{
        draw::{DrawRecord, Scan},
        jag::JagSample,
    },
};
use top_enhance::{DrawList, Mark, Scale, jag::Line};
use top_host_api::FrameRef;

use super::Raster;

const MAX_RECORDS: usize = 1 << 18;
const MAX_SCANS: usize = 2048;
const MAX_PIXELS: usize = 16 * 1024 * 1024;

#[derive(Default)]
pub(in crate::jag) struct Journal {
    field: Batch,
    prefix: Batch,
    closed: bool,
    pub(in crate::jag) scale: Option<Scale>,
}

#[derive(Default)]
struct Batch {
    list: DrawList,
    ends: Vec<usize>,
    overflow: bool,
}

type BatchMark = (Mark, usize, bool);

impl Batch {
    fn mark(&self) -> BatchMark {
        (self.list.mark(), self.ends.len(), self.overflow)
    }

    fn rewind(&mut self, (mark, scans, overflow): BatchMark) {
        self.list.rewind(&mark);
        self.ends.truncate(scans);
        self.overflow = overflow;
    }

    fn clear(&mut self) {
        self.list.clear();
        self.ends.clear();
        self.overflow = false;
    }
}

impl Journal {
    pub(in crate::jag) fn begin(&mut self, scale: Option<Scale>) {
        self.field.clear();
        self.prefix.clear();
        self.closed = false;
        self.scale = scale;
    }

    fn active(&mut self) -> &mut Batch {
        if self.closed {
            &mut self.prefix
        } else {
            &mut self.field
        }
    }

    /// Play can cross a field boundary before its next publication cut.
    /// Retain only the new field's prefix, like the canonical raster.
    pub(in crate::jag) fn finish(&mut self, predicting: bool) {
        if predicting || !self.closed || self.scale.is_none() {
            self.begin(None);
            return;
        }
        self.field.clear();
        if !self.prefix.ends.is_empty() || !self.prefix.list.is_empty() || self.prefix.overflow {
            core::mem::swap(&mut self.field, &mut self.prefix);
        }
        self.closed = false;
    }
}

pub(in crate::jag) struct Tap<'a>(pub(in crate::jag) &'a mut Journal);

impl Rewind for Tap<'_> {
    type Mark = (BatchMark, BatchMark, bool);

    fn mark(&mut self) -> Self::Mark {
        (self.0.field.mark(), self.0.prefix.mark(), self.0.closed)
    }

    fn rewind(&mut self, &(field, prefix, closed): &Self::Mark) {
        self.0.field.rewind(field);
        self.0.prefix.rewind(prefix);
        self.0.closed = closed;
    }
}

impl Observer for Tap<'_> {
    type Reason = Infallible;
    const ENABLED: bool = true;
    const BUS_STREAMS: bool = false;
    const DRAW_LIST: bool = true;

    fn draw(&mut self, record: DrawRecord) {
        if record == DrawRecord::FieldEnd {
            self.0.prefix.overflow |= self.0.closed;
            self.0.closed = true;
            return;
        }
        let batch = self.0.active();
        batch.overflow |= batch.list.len() >= MAX_RECORDS;
        if !batch.overflow {
            batch.list.push(record);
        }
    }

    fn scan(&mut self, scan: Scan, codes: &[u8]) {
        let batch = self.0.active();
        batch.overflow |= batch.ends.len() >= MAX_SCANS || codes.len() > 720 * 2;
        if !batch.overflow {
            batch.ends.push(batch.list.len());
            batch.list.scan(scan, codes);
        }
    }

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}
    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<Infallible> {
        Flow::Continue
    }
}

#[derive(Default)]
pub(super) struct Picture {
    line: Line,
    pixels: Vec<u8>,
    witnesses: Vec<(u16, [u8; 4])>,
    dots: Vec<(u16, usize, usize)>,
    factor: Option<u32>,
}

impl Picture {
    pub(super) fn clear(&mut self) {
        self.factor = None;
    }

    pub(super) fn frame<'a>(&'a self, native: FrameRef<'a>) -> FrameRef<'a> {
        let Some(n) = self.factor else { return native };
        FrameRef {
            pixels: &self.pixels,
            width: native.width * n,
            height: native.height * n,
            pitch: native.width * n * 4,
            ..native
        }
    }

    pub(super) fn render(
        &mut self,
        journal: &Journal,
        raster: &Raster,
        period: u64,
        native: FrameRef<'_>,
    ) {
        let Some(scale) = journal.scale else { return };
        let journal = &journal.field;
        let side = scale.factor();
        let area = native.width as usize * native.height as usize;
        if journal.overflow
            || area > MAX_PIXELS / (side * side)
            || !native.field.is_some_and(|field| field.complete)
        {
            return;
        }
        let records = journal.list.records();
        let mut start = 0;
        let mut painted = false;
        let mut last = None;
        for (i, (scan, codes)) in journal.list.scans().enumerate() {
            let end = journal.ends[i];
            let after = journal.ends.get(i + 1).copied().unwrap_or(records.len());
            let pass = &records[start..end];
            start = end;
            if scan.dots == 0 {
                continue;
            }
            // A repeated raster number within this field is ambiguous.
            if last.is_some_and(|y| y >= scan.line) {
                return;
            }
            last = Some(scan.line);
            if !self
                .line
                .replay(scale, scan.address, pass, &records[end..after])
            {
                continue;
            }
            let y = usize::from(scan.line);
            if !self.locate(raster, period, native, y) {
                continue;
            }
            if !painted {
                enlarge(native, side, &mut self.pixels);
            }
            if !self.paint(native.width as usize, y, side, codes) {
                return;
            }
            painted = true;
        }
        if painted {
            self.factor = u32::try_from(side).ok();
        }
    }

    // Only the active 16-bit words consume OP positions. Borders and
    // blanking have distinct tags. A split active interval has no unique
    // word index after the gap. A dot may cover several host grid cells.
    fn locate(&mut self, raster: &Raster, period: u64, native: FrameRef<'_>, y: usize) -> bool {
        let Some(line) = raster
            .lines
            .iter()
            .find(|line| usize::from(line.raster) == y)
        else {
            return false;
        };
        if y >= native.height as usize {
            return false;
        }
        let row = &native.pixels[y * native.pitch as usize..];
        self.witnesses.clear();
        self.dots.clear();
        let mut ended = false;
        for span in &raster.spans[line.spans.start as usize..line.spans.end as usize] {
            let first = span.first as usize;
            let Ok(width) = usize::try_from(span.period / period) else {
                return false;
            };
            let Ok(left) = usize::try_from(span.start / period) else {
                return false;
            };
            for (i, &pixel) in raster.codes[first..first + usize::from(span.count)]
                .iter()
                .enumerate()
            {
                let Some(JagSample::Cry16(code) | JagSample::Rgb16(code) | JagSample::Mixed(code)) =
                    JagSample::decode(pixel)
                else {
                    ended |= !self.dots.is_empty();
                    continue;
                };
                let x = left + i * width;
                if ended || width == 0 || x + width > native.width as usize {
                    return false;
                }
                let Ok(colour) = row[x * 4..x * 4 + 4].try_into() else {
                    return false;
                };
                self.dots.push((code, x, width));
                self.witnesses.push((code, colour));
            }
        }
        self.witnesses.sort_unstable();
        self.witnesses.dedup();
        !self.dots.is_empty()
    }

    fn paint(&mut self, pitch: usize, y: usize, side: usize, codes: &[u8]) -> bool {
        for (word, &(code, x, width)) in self.dots.iter().enumerate() {
            let Ok(tile) = self.line.tile(word, code) else {
                return false;
            };
            let Some(tile) = tile else { continue };
            if codes.get(2 * word..2 * word + 2) != Some(code.to_be_bytes().as_slice()) {
                return false;
            }
            for (i, &sample) in tile.iter().enumerate() {
                if sample == code {
                    continue;
                }
                // Rule 20. Use only a unique colour witnessed on this line.
                let at = self.witnesses.partition_point(|&(other, _)| other < sample);
                let Some(&(found, colour)) = self.witnesses.get(at) else {
                    continue;
                };
                if found != sample
                    || self
                        .witnesses
                        .get(at + 1)
                        .is_some_and(|&(next, _)| next == sample)
                {
                    continue;
                }
                let dst = ((y * side + i / side) * pitch + x) * side + (i % side) * width;
                for out in self.pixels[4 * dst..4 * (dst + width)].chunks_exact_mut(4) {
                    out.copy_from_slice(&colour);
                }
            }
        }
        true
    }
}

fn enlarge(native: FrameRef<'_>, side: usize, pixels: &mut Vec<u8>) {
    pixels.clear();
    for row in native
        .pixels
        .chunks_exact(native.pitch as usize)
        .take(native.height as usize)
    {
        let start = pixels.len();
        for pixel in row.chunks_exact(4).take(native.width as usize) {
            for _ in 0..side {
                pixels.extend_from_slice(pixel);
            }
        }
        let end = pixels.len();
        for _ in 1..side {
            pixels.extend_from_within(start..end);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_core::av::draw::{BitmapSpan, Dot, Target};

    #[test]
    fn discarded_object_pass_restores_records_scans_and_overflow() {
        let mut journal = Journal::default();
        journal.begin(Some(Scale::Two));
        let mut tap = Tap(&mut journal);
        tap.draw(DrawRecord::Background(7));
        let mark = tap.mark();
        let scan = Scan {
            line: 1,
            address: 0,
            dots: 1,
            code_bytes: 2,
            big_endian: true,
        };
        tap.scan(scan, &[0, 7]);
        tap.draw(DrawRecord::Background(8));
        tap.scan(scan, &[0; 1442]);
        assert!(tap.0.field.overflow);
        tap.draw(DrawRecord::FieldEnd);
        tap.draw(DrawRecord::Background(9));
        tap.scan(scan, &[0, 9]);
        tap.rewind(&mark);
        assert!(!tap.0.closed);
        assert!(tap.0.prefix.ends.is_empty());
        assert!(tap.0.prefix.list.is_empty());
        assert!(!tap.0.field.overflow);
        assert_eq!(tap.0.field.list.records(), [DrawRecord::Background(7)]);
        assert!(tap.0.field.ends.is_empty());
        assert_eq!(tap.0.field.list.scans().count(), 0);
    }

    #[test]
    fn only_the_retained_field_keeps_its_next_scanout_prefix() {
        let scan = Scan {
            line: 0,
            address: 1,
            dots: 1,
            code_bytes: 2,
            big_endian: true,
        };
        for predicting in [false, true] {
            let mut journal = Journal::default();
            journal.begin(Some(Scale::Two));
            let mut tap = Tap(&mut journal);
            tap.draw(DrawRecord::Background(7));
            tap.draw(DrawRecord::FieldEnd);
            tap.scan(scan, &[0, 7]);
            tap.draw(DrawRecord::Background(9));
            assert_eq!(journal.field.list.records(), [DrawRecord::Background(7)]);
            assert!(journal.field.ends.is_empty());
            journal.finish(predicting);
            if predicting {
                assert!(journal.field.ends.is_empty());
                assert!(journal.field.list.is_empty());
            } else {
                assert_eq!(journal.field.ends, [0]);
                assert_eq!(journal.field.list.records(), [DrawRecord::Background(9)]);
                assert_eq!(journal.field.list.scans().next(), Some((scan, &[0, 7][..])));
                let mut tap = Tap(&mut journal);
                tap.scan(scan, &[0, 9]);
                assert_eq!(journal.field.ends, [0, 1]);
            }
            assert!(journal.prefix.list.is_empty());
            assert!(journal.prefix.ends.is_empty());
            assert!(!journal.closed);
        }
    }

    #[test]
    fn unwitnessed_or_ambiguous_colours_fall_back_and_a_mismatch_rejects_the_field() {
        let mut picture = Picture::default();
        let mut codes = [0; 16];
        codes[..2].copy_from_slice(&[7, 9]);
        let records = [
            DrawRecord::Target(Target {
                surface: 1,
                width: 720,
                height: 1,
                clip: [719, 0],
                frac_bits: 5,
            }),
            DrawRecord::Background(0),
            DrawRecord::Bitmap(BitmapSpan {
                x: 0,
                first: 0,
                step: 16,
                row: 0,
                advance: 1,
                reflect: false,
                additive: false,
                opaque: 3,
                codes,
            }),
            DrawRecord::Dot(Dot {
                x: 0,
                y: 0,
                code: 7,
            }),
        ];
        assert!(picture.line.replay(Scale::Two, 1, &records, &[]));
        picture.pixels.resize(16, 7);
        picture.dots.push((7, 0, 1));
        picture.witnesses.push((7, [7; 4]));
        assert!(picture.paint(1, 0, 2, &[0, 7]));
        assert_eq!(picture.pixels, [7; 16]);
        picture.witnesses.extend([(9, [8; 4]), (9, [9; 4])]);
        assert!(picture.paint(1, 0, 2, &[0, 7]));
        assert_eq!(picture.pixels, [7; 16]);
        picture.witnesses.pop();
        assert!(picture.paint(1, 0, 2, &[0, 7]));
        assert_eq!(&picture.pixels[4..8], &[8; 4]);
        assert!(!picture.paint(1, 0, 2, &[0, 6]));
        picture.dots[0].0 = 5;
        assert!(!picture.paint(1, 0, 2, &[0, 5]));
    }
}
