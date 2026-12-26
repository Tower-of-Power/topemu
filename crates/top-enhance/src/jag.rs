// SPDX-License-Identifier: MPL-2.0
//! Jaguar Object Processor line replay (ADR-0044).
//!
//! A physical bank lasts one pass. Recompose from its uniform background,
//! independently keep the accepted stores, and compare both with scanout.
//! No line or witness survives a replay. See top-tom/src/op.rs, notes 2–4.
//!
//! Vertical phase (U-3821) is a presentation convention. Subdivide the
//! integer distance to the next row chosen by the machine, rounding down.
//! Holding or advancing one row therefore holds this row for all samples.
//! A two-row advance uses rows 0,0,1,1 at 4×. The remainder is already
//! accounted for in the advance. Never step beyond the captured height.

use alloc::vec::Vec;
use top_bus::av::draw::{BitmapSpan, DrawRecord};

use crate::Scale;

const WORDS: usize = 720;

#[derive(Default)]
pub struct Line {
    samples: Vec<[u16; 16]>,
    native: Vec<u16>,
    stores: Vec<u16>,
    valid: Vec<bool>,
    scaled: Vec<bool>,
    side: usize,
}

impl Line {
    /// Replay one pass. `during_scan` covers the interval after the swap,
    /// when a CPU can still write the bank being displayed.
    #[must_use]
    pub fn replay(
        &mut self,
        scale: Scale,
        surface: u32,
        pass: &[DrawRecord],
        during_scan: &[DrawRecord],
    ) -> bool {
        self.compose(scale.factor(), surface, pass, during_scan)
    }

    fn compose(
        &mut self,
        side: usize,
        surface: u32,
        pass: &[DrawRecord],
        during_scan: &[DrawRecord],
    ) -> bool {
        let [
            DrawRecord::Target(target),
            DrawRecord::Background(bg),
            records @ ..,
        ] = pass
        else {
            return false;
        };
        if target.surface != surface || usize::from(target.width) != WORDS || target.height != 1 {
            return false;
        }
        if !records.iter().any(|record| matches!(record, DrawRecord::Bitmap(span) if span.step != 32 || span.advance > 1)) {
            return false;
        }
        self.side = side;
        self.samples.clear();
        self.samples.resize(WORDS, [*bg; 16]);
        self.native.clear();
        self.native.resize(WORDS, *bg);
        self.stores.clear();
        self.stores.resize(WORDS, *bg);
        self.valid.clear();
        self.valid.resize(WORDS, true);
        self.scaled.clear();
        self.scaled.resize(WORDS, false);

        for record in records {
            match *record {
                DrawRecord::Bitmap(span) if span.step != 0 => self.paint(&span),
                DrawRecord::Dot(dot) => {
                    let Some(store) = self.stores.get_mut(usize::from(dot.x)) else {
                        return false;
                    };
                    let Ok(code) = u16::try_from(dot.code) else {
                        return false;
                    };
                    *store = code;
                }
                DrawRecord::Clear(clear) => self.invalidate(surface, clear),
                _ => return false,
            }
        }
        for record in during_scan {
            if let DrawRecord::Clear(clear) = record {
                self.invalidate(surface, *clear);
            }
        }
        self.valid
            .iter()
            .zip(&self.scaled)
            .any(|(&valid, &scaled)| valid && scaled)
    }

    fn invalidate(&mut self, surface: u32, clear: top_bus::av::draw::Clear) {
        if clear.surface == surface {
            let [start, end] = clear.x.map(usize::from);
            if let Some(range) = self.valid.get_mut(start..end) {
                range.fill(false);
            }
        }
    }

    fn paint(&mut self, span: &BitmapSpan) {
        let side = self.side;
        let width = usize::from(span.step) * side;
        let first = usize::from(span.first);
        let start = (first * width).div_ceil(32);
        let end = ((first + span.codes.len()) * width).div_ceil(32);
        for offset in start..end {
            let source = offset * 32 / width - first;
            if span.opaque & (1 << source) == 0 {
                continue;
            }
            let Ok(delta) = i32::try_from(offset / side) else {
                continue;
            };
            let x = i32::from(span.x) + if span.reflect { -delta } else { delta };
            let Ok(x) = usize::try_from(x) else { continue };
            let Some(tile) = self.samples.get_mut(x) else {
                continue;
            };
            let code = span.codes[source];
            // Reflection reverses the order within a dot as well as the
            // dots. Check the native phase before reflection, independently
            // of which side of a tile earlier objects were sampled from.
            let column = offset % side;
            let compose = |dst| {
                if span.additive {
                    add_cry(dst, code)
                } else {
                    code
                }
            };
            if span.row == 0 && column == 0 {
                self.native[x] = compose(self.native[x]);
            }
            let column = if span.reflect {
                side - 1 - column
            } else {
                column
            };
            for y in 0..side {
                if y * usize::from(span.advance) / side != usize::from(span.row) {
                    continue;
                }
                let dst = &mut tile[y * side + column];
                *dst = compose(*dst);
                self.scaled[x] |= span.step != 32 || span.advance > 1;
            }
        }
    }

    /// Check the independently replayed native phase against the last committed
    /// store and the display read. An invalidated dot stays native.
    ///
    /// # Errors
    /// A disagreement rejects this field, even when other dots agree.
    pub fn tile(&self, x: usize, scanned: u16) -> Result<Option<&[u16]>, Mismatch> {
        if !self.valid.get(x).copied().unwrap_or(false) {
            return Ok(None);
        }
        if self.stores[x] != scanned || self.native[x] != scanned {
            return Err(Mismatch);
        }
        Ok(self.scaled[x].then_some(&self.samples[x][..self.side * self.side]))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Mismatch;

// RMW adds three signed deltas to unsigned C, R and Y, independently.
fn add_cry(dst: u16, delta: u16) -> u16 {
    let component = |shift: u32, bits: u32| {
        let mask = (1 << bits) - 1;
        let sign = 1 << (bits - 1);
        let value = i32::from(dst >> shift) & mask;
        let change = ((i32::from(delta >> shift) & mask) ^ sign) - sign;
        u16::from((value + change).clamp(0, mask).to_le_bytes()[0]) << shift
    };
    component(12, 4) | component(8, 4) | component(0, 8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_bus::av::draw::{Clear, Dot, Target};

    const TARGET: DrawRecord = DrawRecord::Target(Target {
        surface: 1,
        width: 720,
        height: 1,
        clip: [719, 0],
        frac_bits: 5,
    });

    fn span(codes: &[u16]) -> BitmapSpan {
        let mut data = [0; 16];
        data[..codes.len()].copy_from_slice(codes);
        BitmapSpan {
            x: 0,
            first: 0,
            step: 16,
            row: 0,
            advance: 1,
            reflect: false,
            additive: false,
            opaque: u16::MAX >> (16 - codes.len()),
            codes: data,
        }
    }

    fn dot(x: u16, code: u32) -> DrawRecord {
        DrawRecord::Dot(Dot { x, y: 0, code })
    }

    #[test]
    fn one_two_and_four_times_keep_the_native_phase_and_recover_skipped_rows() {
        let first = BitmapSpan {
            advance: 2,
            ..span(&[1, 2, 3, 4])
        };
        let second = BitmapSpan {
            row: 1,
            advance: 2,
            ..span(&[5, 6, 7, 8])
        };
        let records = [
            TARGET,
            DrawRecord::Background(0),
            DrawRecord::Bitmap(first),
            DrawRecord::Bitmap(second),
            dot(0, 1),
            dot(1, 3),
        ];
        let mut line = Line::default();
        for n in [1, 2, 4] {
            assert!(line.compose(n, 1, &records, &[]));
            for x in 0..2 {
                let code = [1, 3][x];
                let tile = line.tile(x, code).unwrap().unwrap();
                for y in 0..n {
                    for i in 0..n {
                        let offset = 4 * (y * 2 / n) + i * 2 / n;
                        assert_eq!(tile[y * n + i], code + u16::try_from(offset).unwrap());
                    }
                }
            }
        }
    }

    #[test]
    fn reflected_transparent_and_additive_objects_compose_in_list_order() {
        let sprite = BitmapSpan {
            x: 1,
            reflect: true,
            opaque: 0b1101,
            ..span(&[1, 0, 2, 3])
        };
        let delta = BitmapSpan {
            step: 32,
            additive: true,
            ..span(&[0x1fff])
        };
        let records = [
            TARGET,
            DrawRecord::Background(9),
            DrawRecord::Bitmap(sprite),
            dot(1, 1),
            dot(0, 2),
            DrawRecord::Bitmap(delta),
            dot(0, 0x1001),
        ];
        let mut line = Line::default();
        assert!(line.replay(Scale::Two, 1, &records, &[]));
        assert_eq!(line.tile(1, 1).unwrap().unwrap(), [9, 1, 9, 1]);
        assert_eq!(
            line.tile(0, 0x1001).unwrap().unwrap(),
            [0x1002, 0x1001, 0x1002, 0x1001]
        );
        assert_eq!(add_cry(0xfaf0, 0x771f), 0xffff);
        assert_eq!(add_cry(0x1101, 0x8880), 0);
    }

    #[test]
    fn reflection_reverses_the_whole_row_but_preserves_the_native_witness() {
        let sprite = BitmapSpan {
            x: 1,
            reflect: true,
            ..span(&[1, 2, 3, 4])
        };
        let mut pass = [
            TARGET,
            DrawRecord::Background(0),
            DrawRecord::Bitmap(sprite),
            dot(1, 1),
            dot(0, 3),
        ];
        let mut line = Line::default();
        for scale in [Scale::Two, Scale::Four] {
            assert!(line.replay(scale, 1, &pass, &[]));
            let side = scale.factor();
            let left = line.tile(0, 3).unwrap().unwrap();
            let right = line.tile(1, 1).unwrap().unwrap();
            for (a, b) in left.chunks_exact(side).zip(right.chunks_exact(side)) {
                let pixels = a.iter().chain(b).step_by(side / 2);
                assert!(pixels.copied().eq([4, 3, 2, 1]));
            }
        }
        // Even a store that matches the displayed leftmost sample cannot
        // stand in for the native sample on the right.
        pass[4] = dot(0, 4);
        assert!(line.replay(Scale::Two, 1, &pass, &[]));
        assert_eq!(line.tile(0, 4), Err(Mismatch));
    }

    #[test]
    fn cutoffs_and_identical_external_stores_cannot_revalidate_pixels() {
        let clear = |x| {
            DrawRecord::Clear(Clear {
                surface: 1,
                x,
                y: [0, 1],
            })
        };
        let pass = [
            TARGET,
            DrawRecord::Background(0),
            DrawRecord::Bitmap(span(&[1, 2, 3, 4, 5, 6])),
            dot(0, 1),
            dot(1, 3),
            clear([2, 720]),
        ];
        let mut line = Line::default();
        assert!(line.replay(Scale::Two, 1, &pass, &[clear([0, 1])]));
        assert_eq!(line.tile(0, 1), Ok(None));
        assert_eq!(line.tile(2, 0), Ok(None));
        assert_eq!(line.tile(1, 3).unwrap().unwrap(), [3, 4, 3, 4]);
        assert_eq!(line.tile(1, 2), Err(Mismatch));
        assert!(!line.replay(Scale::Two, 1, &pass, &[clear([0, 720])]));
        assert!(!line.replay(Scale::Two, 1, &pass[1..], &[]));
    }

    #[test]
    fn fractional_scale_carries_across_spans_and_holds_a_single_row() {
        let first = BitmapSpan {
            x: -23,
            step: 48,
            advance: 0,
            ..span(&[7; 16])
        };
        let next = BitmapSpan {
            first: 16,
            codes: [9; 16],
            ..first
        };
        let pass = [
            TARGET,
            DrawRecord::Background(0),
            DrawRecord::Bitmap(first),
            DrawRecord::Bitmap(next),
            dot(0, 7),
            dot(1, 9),
        ];
        let mut line = Line::default();
        assert!(line.replay(Scale::Four, 1, &pass, &[]));
        assert_eq!(line.tile(0, 7).unwrap().unwrap(), [7; 16]);
        assert_eq!(line.tile(1, 9).unwrap().unwrap(), [9; 16]);
    }
}
