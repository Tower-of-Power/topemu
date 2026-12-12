// SPDX-License-Identifier: MPL-2.0
//! Serial-driver cell census. Retains only cycle identities and edge intervals;
//! no guest addresses or data. It never grants or changes a transaction.
use alloc::{collections::BTreeMap, vec::Vec};

#[derive(Clone, Copy, Debug)]
pub struct CellCycle {
    pub master: u8,
    pub seq: u32,
    pub select: u64,
    pub grant: u64,
    pub end: Option<u64>,
    pub class: &'static str,
    /// Cartridge and the shared adapter transaction slot are separate resources.
    pub cart: bool,
    pub outward: bool,
}

#[derive(Default, Debug)]
pub struct CellCensus {
    cycles: BTreeMap<(u8, u32), CellCycle>,
}

#[derive(Default, Debug, PartialEq, Eq)]
pub struct CellCounts {
    pub posts: u64,
    pub uncontended: u64,
    pub tied: u64,
    pub incomplete: u64,
}

impl CellCensus {
    pub(super) fn record(&mut self, cycle: CellCycle) {
        let entry = self
            .cycles
            .entry((cycle.master, cycle.seq))
            .or_insert(cycle);
        assert_eq!((entry.select, entry.cart), (cycle.select, cycle.cart));
        if cycle.outward && !entry.outward {
            entry.outward = true;
            entry.class = cycle.class;
        }
        if cycle.end.is_some() {
            entry.grant = cycle.grant;
            entry.end = cycle.end;
        }
    }

    /// Distinct board posts whose resolved grant followed select, and pairs
    /// of different masters selecting the same resource on the same edge.
    /// Include owned video here. B0's admission census below excludes it.
    #[must_use]
    pub fn external_contention(&self, from: u64, until: u64) -> (u64, u64) {
        let mut holds = 0;
        let mut ties = 0;
        let mut cycles: Vec<_> = self
            .cycles
            .values()
            .filter(|c| (from..until).contains(&c.select))
            .collect();
        cycles.sort_unstable_by_key(|c| (c.select, c.cart));
        for group in cycles.chunk_by(|a, b| a.select == b.select && a.cart == b.cart) {
            for (i, c) in group.iter().enumerate() {
                holds += u64::from(c.end.is_some() && c.grant > c.select);
                ties += group[..i]
                    .iter()
                    .filter(|other| other.master != c.master)
                    .count() as u64;
            }
        }
        (holds, ties)
    }

    /// First/last cuts exclude carried-in posts from the denominators but retain
    /// them as blockers. Unresolved posts are conservatively not uncontended.
    #[must_use]
    pub fn counts(
        &self,
        from: u64,
        until: u64,
    ) -> BTreeMap<(&'static str, &'static str), CellCounts> {
        let mut totals = BTreeMap::new();
        for cart in [false, true] {
            let sides: [Vec<_>; 2] = core::array::from_fn(|side| {
                let mut cycles: Vec<_> = self
                    .cycles
                    .values()
                    .filter(|c| c.outward && c.cart == cart && usize::from(c.master >= 3) == side)
                    .collect();
                cycles.sort_unstable_by_key(|c| c.select);
                cycles
            });
            // Prefix maximum end includes a posted/granted hold that started
            // before a later transaction on the other side.
            let ends: [Vec<_>; 2] = core::array::from_fn(|side| {
                let mut end = 0;
                sides[side]
                    .iter()
                    .map(|c| {
                        end = end.max(c.end.unwrap_or(u64::MAX));
                        end
                    })
                    .collect()
            });
            for side in 0..2 {
                let other = &sides[side ^ 1];
                for c in &sides[side] {
                    if c.select < from || c.select >= until {
                        continue;
                    }
                    let counts = totals
                        .entry((if side == 0 { "md" } else { "pair" }, c.class))
                        .or_insert_with(CellCounts::default);
                    counts.posts += 1;
                    let left = other.partition_point(|p| p.select < c.select);
                    let right = other.partition_point(|p| p.select <= c.select);
                    counts.tied += u64::from(left != right);
                    counts.incomplete += u64::from(c.end.is_none());
                    let edge = if side == 0 {
                        c.end.unwrap_or(u64::MAX)
                    } else {
                        c.select.saturating_add(1)
                    };
                    let n = other.partition_point(|p| p.select < edge);
                    let overlap = n != 0 && ends[side ^ 1][n - 1] > c.select;
                    counts.uncontended += u64::from(c.end.is_some() && !overlap);
                }
            }
        }
        totals
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn cycle(master: u8, seq: u32, select: u64, end: Option<u64>) -> CellCycle {
        CellCycle {
            master,
            seq,
            select,
            grant: select,
            end,
            class: "cart",
            cart: true,
            outward: true,
        }
    }
    #[test]
    fn external_counts_include_owned_video_and_count_each_tied_pair_once() {
        let mut c = CellCensus::default();
        for (master, grant) in [(0, 7), (3, 10), (4, 12)] {
            let mut r = cycle(master, 0, 7, None);
            r.cart = false;
            r.outward = master < 3;
            c.record(r);
            c.record(CellCycle {
                grant,
                end: Some(grant + 2),
                ..r
            });
        }
        c.record(cycle(1, 0, 7, Some(11))); // independent cartridge resource
        assert_eq!(c.external_contention(7, 8), (2, 3));
        assert_eq!(c.external_contention(0, 7), (0, 0));
        assert_eq!(c.external_contention(8, 20), (0, 0));
        assert!(!c.counts(7, 8).keys().any(|(side, _)| *side == "pair"));
    }

    #[test]
    fn future_pair_select_blocks_md_but_future_md_select_does_not_block_pair() {
        let mut c = CellCensus::default();
        c.record(cycle(0, 0, 10, Some(20)));
        c.record(cycle(3, 0, 15, Some(25)));
        c.record(cycle(0, 1, 24, Some(30)));
        let counts = c.counts(0, 40);
        assert_eq!(counts[&("md", "cart")].uncontended, 0);
        assert_eq!(counts[&("pair", "cart")].uncontended, 0);
        let counts = c.counts(20, 40);
        assert_eq!(counts[&("md", "cart")].posts, 1);
        assert_eq!(counts[&("md", "cart")].uncontended, 0); // carried SH blocks
    }
    #[test]
    fn meet_checks_the_select_edge_and_resources_are_separate() {
        let mut c = CellCensus::default();
        c.record(cycle(3, 0, 10, Some(20)));
        c.record(cycle(0, 0, 15, Some(25)));
        let counts = c.counts(0, 30);
        assert_eq!(counts[&("pair", "cart")].uncontended, 1);
        assert_eq!(counts[&("md", "cart")].uncontended, 0);
        let mut adapter = cycle(0, 1, 10, Some(30));
        adapter.cart = false;
        adapter.class = "comm";
        c.record(adapter);
        assert_eq!(c.counts(0, 30)[&("pair", "cart")].uncontended, 1);
    }

    #[test]
    fn ties_end_edges_and_open_records_are_conservative() {
        let mut c = CellCensus::default();
        c.record(cycle(0, 0, 10, Some(20)));
        c.record(cycle(3, 0, 20, Some(30))); // end is exclusive
        c.record(cycle(0, 1, 30, None));
        c.record(cycle(3, 1, 30, Some(40))); // same-select tie
        let counts = c.counts(0, 50);
        assert_eq!(
            counts[&("md", "cart")],
            CellCounts {
                posts: 2,
                uncontended: 1,
                tied: 1,
                incomplete: 1
            }
        );
        assert_eq!(counts[&("pair", "cart")].uncontended, 1);
        c.record(cycle(0, 1, 30, Some(35)));
        assert_eq!(c.counts(0, 50)[&("md", "cart")].incomplete, 0);
    }
}
