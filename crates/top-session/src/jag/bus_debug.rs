// SPDX-License-Identifier: MPL-2.0
//! Bounded timeline of committed arbiter phases. Field boundaries and
//! occupancy are shared with the load map.

use alloc::{sync::Arc, vec::Vec};

use top_core::jag::BUS_MASTERS;
use top_host_api::{JagBusEntry, JagBusField, JagBusLoad};

const ENTRIES: usize = 8192;

#[derive(Default)]
pub(super) struct Timeline {
    pub waiting: u8,
    pub last: Option<Arc<JagBusField>>,
    entries: Vec<JagBusEntry>,
    truncated: bool,
}

impl Timeline {
    pub fn span(&mut self, start: u64, end: u64, owner: Option<u8>) {
        if start >= end || self.truncated {
            return;
        }
        let waiting = self.waiting;
        if let Some(JagBusEntry::Span {
            end: last_end,
            owner: last_owner,
            waiting: last_waiting,
            ..
        }) = self.entries.last_mut()
            && (*last_end, *last_owner, *last_waiting) == (start, owner, waiting)
        {
            *last_end = end;
            return;
        }
        self.push(JagBusEntry::Span {
            start,
            end,
            owner,
            waiting,
        });
    }

    pub fn push(&mut self, entry: JagBusEntry) {
        if self.entries.len() == ENTRIES {
            self.truncated = true;
        } else {
            self.entries.push(entry);
        }
    }

    pub fn complete(&mut self, start: u64, end: u64, rows: [JagBusLoad; BUS_MASTERS.len()]) {
        self.last = Some(Arc::new(JagBusField {
            start,
            end,
            entries: core::mem::take(&mut self.entries),
            truncated: core::mem::take(&mut self.truncated),
            masters: BUS_MASTERS.into_iter().zip(rows).collect(),
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_prefix_preserves_occupancy_and_recovers_next_field() {
        let mut timeline = Timeline::default();
        for at in 0..ENTRIES as u64 {
            timeline.push(JagBusEntry::Page {
                at,
                bank: 0,
                row: 1,
                address: 0,
            });
        }
        timeline.span(ENTRIES as u64, ENTRIES as u64 + 1, Some(0));
        let rows = [JagBusLoad {
            busy: 9,
            ..JagBusLoad::default()
        }; BUS_MASTERS.len()];
        timeline.complete(0, ENTRIES as u64 + 1, rows);
        let field = timeline.last.as_ref().unwrap();
        assert_eq!(field.entries.len(), ENTRIES);
        assert!(field.truncated);
        assert_eq!(field.masters[0].1.busy, 9);
        timeline.span(20_000, 20_001, None);
        timeline.complete(20_000, 20_001, rows);
        assert!(!timeline.last.unwrap().truncated);
    }
}
