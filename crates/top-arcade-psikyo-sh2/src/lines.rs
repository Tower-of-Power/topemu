// SPDX-License-Identifier: MPL-2.0
//! Objects of each visible line, in the order of their list. It is found
//! again from the memories of a chip, so it is no state.

use alloc::{boxed::Box, vec, vec::Vec};
use core::ops::Range;

pub(crate) struct Lines {
    /// Where the members of each line start, and where the last ones end.
    first: Box<[u32]>,
    members: Vec<u16>,
}

impl Lines {
    pub(crate) fn new(height: usize) -> Self {
        Self {
            first: vec![0; height + 1].into_boxed_slice(),
            members: Vec::new(),
        }
    }

    pub(crate) const fn height(&self) -> usize {
        self.first.len() - 1
    }

    /// Sort objects by the visible lines that each one covers.
    pub(crate) fn sort<I>(&mut self, spans: I)
    where
        I: Clone + DoubleEndedIterator<Item = Range<usize>> + ExactSizeIterator,
    {
        let height = self.height();
        self.first.fill(0);
        for span in spans.clone() {
            for line in span {
                self.first[line + 1] += 1;
            }
        }
        for line in 0..height {
            self.first[line + 1] += self.first[line];
        }
        self.members.clear();
        self.members.resize(self.first[height] as usize, 0);
        // Fill each line from its end, so that `first` ends up right.
        for (order, span) in spans.enumerate().rev() {
            let order = u16::try_from(order).unwrap_or(u16::MAX);
            for line in span {
                let next = &mut self.first[line + 1];
                *next -= 1;
                self.members[*next as usize] = order;
            }
        }
        // Each entry moved down to the start of its line.
        self.first.copy_within(1.., 0);
        self.first[height] = u32::try_from(self.members.len()).unwrap_or(u32::MAX);
    }

    pub(crate) fn at(&self, line: usize) -> &[u16] {
        &self.members[self.first[line] as usize..self.first[line + 1] as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_line_has_its_objects_in_list_order() {
        let mut lines = Lines::new(4);
        for _ in 0..2 {
            lines.sort([1..3, 0..4, 2..2, 2..3].into_iter());
            let found: Vec<&[u16]> = (0..4).map(|line| lines.at(line)).collect();
            assert_eq!(found, [&[1][..], &[0, 1], &[0, 1, 3], &[1]]);
        }
        lines.sort([0..0; 0].into_iter());
        assert!((0..4).all(|line| lines.at(line).is_empty()));
    }
}
