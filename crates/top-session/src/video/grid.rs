// SPDX-License-Identifier: MPL-2.0
//! The host width of a field whose lines may mix dot periods (ADR-0063 §5).
//!
//! One period in the window gives the native dot count. Several give the
//! common cell: the greatest common divisor of the periods and starts. If that
//! passes the width the session declared, dots are sampled at cell centres.

use core::ops::Range;
use top_core::av::{PixelCode, SourceSpan};

/// The columns of one host picture over a window of line ticks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct CellGrid {
    start: u64,
    ticks: u64,
    width: u32,
}

impl CellGrid {
    /// The caller selects the rasters and removes blank borders. Only dots
    /// inside the horizontal window choose the cell. Without any, keep the
    /// caller's idle width. The result is always in `1..=max_width`.
    pub(crate) fn new(
        spans: impl IntoIterator<Item = SourceSpan>,
        window: &Range<u64>,
        idle_width: u32,
        max_width: u32,
    ) -> Self {
        let ticks = window.end.saturating_sub(window.start).max(1);
        let max_width = max_width.max(1);
        let mut periods: Option<(u64, bool)> = None;
        let mut cell = ticks;
        for span in spans {
            if span.count == 0
                || span.period == 0
                || span.start >= window.end
                || span_end(&span) <= window.start
            {
                continue;
            }
            periods = Some(match periods {
                None => (span.period, true),
                Some((period, one)) => (period, one && period == span.period),
            });
            cell = gcd(cell, gcd(span.period, span.start.abs_diff(window.start)));
        }
        let cell = match periods {
            None => {
                return Self {
                    start: window.start,
                    ticks,
                    width: idle_width.clamp(1, max_width),
                };
            }
            Some((period, true)) => period,
            Some((_, false)) => cell,
        };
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
        spans: impl IntoIterator<Item = SourceSpan>,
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
            if let Some(cells) = self.whole_cells(&span) {
                cells.paint(codes, row, &colour);
                continue;
            }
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

    /// The cells of a span whose dots are whole numbers of cells. Each dot
    /// then starts at the same place inside a cell, so one rounding serves
    /// them all.
    fn whole_cells(self, span: &SourceSpan) -> Option<WholeCells> {
        let width = u64::from(self.width);
        let cell = self.ticks / width;
        if self.ticks % width != 0 || span.period == 0 || span.period % cell != 0 {
            return None;
        }
        let size = span.period / cell;
        // Halves round down, as in `column`.
        let (skip, hidden) = match span.start.checked_sub(self.start) {
            Some(after) => (after / cell + u64::from(after % cell > cell / 2), 0),
            None => {
                let before = self.start - span.start;
                let part = before % cell;
                (0, before / cell + u64::from(part >= cell - cell / 2))
            }
        };
        Some(WholeCells {
            skip: usize::try_from(skip).ok()?,
            dots: usize::try_from(hidden / size).ok()?,
            cut: usize::try_from(hidden % size).ok()?,
            size: usize::try_from(size).ok()?,
        })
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

/// Where the dots of a span go when each covers `size` cells.
struct WholeCells {
    /// Cells of the row before the first dot.
    skip: usize,
    /// Dots before the row, and the cells before it of the next dot.
    dots: usize,
    cut: usize,
    size: usize,
}

impl WholeCells {
    fn paint<T: Copy>(&self, codes: &[PixelCode], row: &mut [T], colour: &impl Fn(PixelCode) -> T) {
        let (Some(mut codes), Some(mut row)) = (codes.get(self.dots..), row.get_mut(self.skip..))
        else {
            return;
        };
        if self.cut > 0
            && let Some((&code, rest)) = codes.split_first()
        {
            let (cells, next) = row.split_at_mut(row.len().min(self.size - self.cut));
            cells.fill(colour(code));
            (codes, row) = (rest, next);
        }
        if self.size == 1 {
            for (cell, &code) in row.iter_mut().zip(codes) {
                *cell = colour(code);
            }
        } else {
            for (cells, &code) in row.chunks_mut(self.size).zip(codes) {
                cells.fill(colour(code));
            }
        }
    }
}

fn span_end(span: &SourceSpan) -> u64 {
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

    use super::*;

    fn span(start: u64, period: u64, count: u16, first: u32) -> SourceSpan {
        SourceSpan {
            start,
            period,
            count,
            first,
        }
    }

    fn grid(spans: &[SourceSpan], window: &Range<u64>, max_width: u32) -> CellGrid {
        CellGrid::new(spans.iter().copied(), window, 15, max_width)
    }

    fn row(grid: CellGrid, span: SourceSpan, codes: u32) -> Vec<u32> {
        let codes: Vec<_> = (1..=codes).map(PixelCode).collect();
        let mut row = vec![0; grid.width() as usize];
        grid.paint([span], &codes, &mut row, |code| code.0);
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

    /// The cells of whole dots against the centre rule, for every place of
    /// the first dot around the window.
    #[test]
    fn whole_dots_cover_the_cells_that_their_columns_name() {
        for cell in [1, 2, 5, 6] {
            let grid = CellGrid {
                start: 100,
                ticks: cell * 8,
                width: 8,
            };
            for size in 1..=3 {
                for start in 100 - 5 * cell..100 + 10 * cell {
                    let span = span(start, cell * size, 6, 0);
                    assert!(grid.whole_cells(&span).is_some());
                    let mut expected = vec![0; 8];
                    for code in 1..=6 {
                        let to = start + span.period * u64::from(code);
                        let cells = grid.column(to - span.period)..grid.column(to);
                        expected[cells].fill(code);
                    }
                    assert_eq!(row(grid, span, 6), expected, "{cell} {size} {start}");
                }
            }
            assert!(grid.whole_cells(&span(100, cell * 2 + 1, 6, 0)).is_none() || cell == 1);
        }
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
    fn an_empty_field_uses_the_bounded_idle_width() {
        assert_eq!(grid(&[], &(100..160), 640).width(), 15);
        assert_eq!(grid(&[], &(100..160), 5).width(), 5);
    }
}
