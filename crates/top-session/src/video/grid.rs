// SPDX-License-Identifier: MPL-2.0
//! The host width of a field whose lines may mix dot periods (ADR-0063 §5).
//!
//! One period in the window gives the native dot count. Several give the
//! common cell: the greatest common divisor of the periods and starts. If that
//! passes the width the session declared, dots are sampled at cell centres.

use core::ops::Range;
use top_host_api::{Field, PixelCode, Span};

/// The columns of one host picture over a window of line ticks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct CellGrid {
    start: u64,
    ticks: u64,
    width: u32,
}

impl CellGrid {
    /// The grid for the spans of `field` inside the window, which is a tick
    /// range of each line and a range of raster numbers. A field with nothing
    /// there gets one dot per `idle` ticks. The width is from 1 to `max_width`.
    pub(crate) fn new(
        field: &Field<'_>,
        window: &Range<u64>,
        rasters: &Range<u16>,
        idle: u64,
        max_width: u32,
    ) -> Self {
        let ticks = window.end.saturating_sub(window.start).max(1);
        let mut periods: Option<(u64, bool)> = None;
        let mut cell = ticks;
        let visible = field
            .lines
            .iter()
            .filter(|line| rasters.contains(&line.raster))
            .filter_map(|line| {
                field
                    .spans
                    .get(line.spans.start as usize..line.spans.end as usize)
            })
            .flatten()
            .filter(|span| {
                span.period != 0 && span.start < window.end && span_end(span) > window.start
            });
        for span in visible {
            periods = Some(match periods {
                None => (span.period, true),
                Some((period, one)) => (period, one && period == span.period),
            });
            cell = gcd(cell, gcd(span.period, span.start.abs_diff(window.start)));
        }
        let cell = match periods {
            None => idle.max(1),
            Some((period, true)) => period,
            Some((_, false)) => cell,
        };
        let max_width = max_width.max(1);
        match u32::try_from(ticks.div_ceil(cell)) {
            // A last dot cut by the window keeps its full width.
            Ok(width) if width <= max_width => Self {
                start: window.start,
                ticks: cell.saturating_mul(u64::from(width)),
                width,
            },
            _ => Self {
                start: window.start,
                ticks,
                width: max_width,
            },
        }
    }

    pub(crate) fn width(self) -> u32 {
        self.width
    }

    /// Write one line's dots over `row`, which holds `width` blank cells.
    pub(crate) fn paint<T: Copy>(
        self,
        spans: &[Span],
        codes: &[PixelCode],
        row: &mut [T],
        colour: impl Fn(PixelCode) -> T,
    ) {
        for span in spans {
            let first = span.first as usize;
            let Some(codes) = first
                .checked_add(usize::from(span.count))
                .and_then(|end| codes.get(first..end))
            else {
                continue;
            };
            let mut left = span.start;
            let mut from = self.column(left);
            for &code in codes {
                left = left.saturating_add(span.period);
                let to = self.column(left);
                if let Some(cells) = row.get_mut(from..to) {
                    cells.fill(colour(code));
                }
                from = to;
            }
        }
    }

    /// The first cell whose centre is at or after `tick`.
    fn column(self, tick: u64) -> usize {
        let offset = u128::from(tick.saturating_sub(self.start).min(self.ticks));
        let ticks = u128::from(self.ticks);
        let column = (offset * 2 * u128::from(self.width))
            .saturating_sub(ticks)
            .div_ceil(2 * ticks);
        usize::try_from(column).unwrap_or(usize::MAX)
    }
}

fn span_end(span: &Span) -> u64 {
    span.period
        .saturating_mul(u64::from(span.count))
        .saturating_add(span.start)
}

const fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

#[cfg(test)]
mod tests {
    use alloc::{vec, vec::Vec};
    use top_host_api::{Aperture, FieldInfo, Line, Parity, SourceId, Time, VideoStandard};

    use super::*;

    const RASTERS: Range<u16> = 0..8;

    fn span(start: u64, period: u64, count: u16, first: u32) -> Span {
        Span {
            start,
            period,
            count,
            first,
        }
    }

    /// One line per span, on rasters from zero.
    fn grid(spans: &[Span], window: &Range<u64>, max_width: u32) -> CellGrid {
        let lines: Vec<_> = (0..)
            .zip(spans)
            .map(|(index, _)| Line {
                raster: index,
                source: SourceId(0),
                origin: Time::default(),
                spans: u32::from(index)..u32::from(index) + 1,
            })
            .collect();
        let field = Field {
            info: FieldInfo {
                index: 0,
                aperture: Aperture::FullRaster,
                start: Time::default(),
                end: Time::default(),
                standard: VideoStandard::Ntsc,
                parity: Parity::Progressive,
                aligned: true,
                complete: true,
                start_cut: None,
            },
            lines: &lines,
            spans,
            codes: &[],
            select: &[],
        };
        CellGrid::new(&field, window, &RASTERS, 4, max_width)
    }

    fn row(grid: CellGrid, span: Span, codes: u32) -> Vec<u32> {
        let codes: Vec<_> = (1..=codes).map(PixelCode).collect();
        let mut row = vec![0; grid.width() as usize];
        grid.paint(&[span], &codes, &mut row, |code| code.0);
        row
    }

    #[test]
    fn one_period_gives_the_native_width() {
        let spans = [span(100, 10, 6, 0), span(110, 10, 5, 0)];
        let grid = grid(&spans, &(100..160), 640);
        assert_eq!(grid.width(), 6);
        assert_eq!(row(grid, spans[0], 6), [1, 2, 3, 4, 5, 6]);
        assert_eq!(row(grid, spans[1], 5), [0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn periods_10_and_8_on_different_lines_cover_whole_cells() {
        let spans = [span(100, 10, 4, 0), span(100, 8, 5, 0)];
        let grid = grid(&spans, &(100..140), 640);
        assert_eq!(grid.width(), 20);
        for (span, dots, cells) in [(spans[0], 4, 5), (spans[1], 5, 4)] {
            let expected: Vec<_> = (1..=dots)
                .flat_map(|code| core::iter::repeat_n(code, cells))
                .collect();
            assert_eq!(row(grid, span, dots), expected);
        }
    }

    #[test]
    fn a_common_cell_past_the_bound_is_sampled_at_centres() {
        let spans = [span(100, 10, 4, 0), span(100, 8, 5, 0)];
        let grid = grid(&spans, &(100..140), 5);
        assert_eq!(grid.width(), 5);
        assert_eq!(row(grid, spans[1], 5), [1, 2, 3, 4, 5]);
        // Centres 4, 12, 20, 28 and 36 of dots that start at 0, 10, 20, 30.
        assert_eq!(row(grid, spans[0], 4), [1, 2, 3, 3, 4]);
    }

    #[test]
    fn dots_outside_the_window_do_not_choose_the_cell() {
        let spans = [span(0, 10, 16, 0), span(0, 7, 14, 0)];
        let grid = grid(&spans, &(100..160), 640);
        assert_eq!(grid.width(), 6);
        assert_eq!(row(grid, spans[0], 16), [11, 12, 13, 14, 15, 16]);
        assert_eq!(row(grid, spans[1], 14), [0; 6]);
    }

    #[test]
    fn an_empty_field_uses_the_idle_period() {
        assert_eq!(grid(&[], &(100..160), 640).width(), 15);
    }
}
