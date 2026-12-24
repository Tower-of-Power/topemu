// SPDX-License-Identifier: MPL-2.0
//! Where a frame step ends on a raster machine whose program can make very
//! short fields (ADR-0063 §12.1).

/// Whether the end of a field also ends the frame step, the unit that one
/// `run_frame` call runs. Shorter fields join the one after them.
///
/// `start` and `end` are the ends of two consecutive fields, in ticks from the
/// zero of the time that the machine's cuts carry. `nominal` is the family's
/// nominal field in ticks. The answer needs no other history, so a run that
/// stops anywhere and resumes ends its frame steps on the same ticks.
///
/// A field of half the nominal length or more always ends one. There are never
/// more than two ends in one nominal field.
#[must_use]
pub const fn ends_frame_step(start: u64, end: u64, nominal: u64) -> bool {
    let cell = nominal / 2;
    // A nominal field of one tick or less has no cells to join.
    cell == 0 || start / cell != end / cell
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::ends_frame_step;

    /// A WonderSwan frame: 159 lines of 1024 ticks.
    const LINE: u64 = 1024;
    const NOMINAL: u64 = 159 * LINE;

    /// The ticks at which frame steps end, for fields of `length` ticks.
    fn ends(from: u64, length: u64, until: u64) -> Vec<u64> {
        (0..)
            .map(|n| from + n * length)
            .take_while(|start| start + length <= until)
            .filter(|&start| ends_frame_step(start, start + length, NOMINAL))
            .map(|start| start + length)
            .collect()
    }

    #[test]
    fn a_field_of_half_the_nominal_length_always_ends_a_frame_step() {
        for length in [NOMINAL / 2, 80 * LINE, 158 * LINE, NOMINAL, 256 * LINE] {
            for start in (0..2 * NOMINAL).step_by(97) {
                assert!(
                    ends_frame_step(start, start + length, NOMINAL),
                    "{start} + {length}"
                );
            }
        }
        // One tick less does not, when it fits in a cell.
        assert!(!ends_frame_step(0, NOMINAL / 2 - 1, NOMINAL));
        assert!(ends_frame_step(0, NOMINAL / 2, NOMINAL));
    }

    #[test]
    fn short_fields_give_two_frame_steps_in_a_nominal_field() {
        for lines in [1, 2, 7, 40, 79] {
            let ends = ends(0, lines * LINE, 100 * NOMINAL);
            assert!((199..=200).contains(&ends.len()), "{lines}: {}", ends.len());
            let longest = ends.windows(2).map(|pair| pair[1] - pair[0]).max();
            assert!(longest.unwrap() < NOMINAL / 2 + lines * LINE, "{lines}");
        }
    }

    #[test]
    fn a_run_that_resumes_at_any_field_ends_on_the_same_ticks() {
        let whole = ends(0, LINE, 4 * NOMINAL);
        for line in 0..2 * 159 {
            let resumed = ends(line * LINE, LINE, 4 * NOMINAL);
            let rest: Vec<_> = whole
                .iter()
                .copied()
                .filter(|&end| end > line * LINE)
                .collect();
            assert_eq!(resumed, rest, "line {line}");
        }
    }

    #[test]
    fn a_nominal_field_without_cells_joins_nothing() {
        assert!(ends_frame_step(5, 6, 0));
        assert!(ends_frame_step(5, 6, 1));
    }
}
