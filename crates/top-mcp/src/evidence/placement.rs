// SPDX-License-Identifier: MPL-2.0
//! Proof that a code span is one whole observed instruction, for any [`Isa`].
//! The Neo Geo and Mega Drive source units share it.

use std::collections::{BTreeMap, BTreeSet};

use top_host_api::{CdlFlags, evidence::ProducerId};
use top_probe::{
    analyze::Isa,
    layout::{AttachedLabel, SpanSpec},
};

use super::EXECUTED;
use crate::layout::ByteClaim;

#[derive(Default)]
pub(super) struct Placement {
    pub(super) cuts: BTreeSet<u64>,
    pub(super) labels: BTreeSet<AttachedLabel>,
    // Repeated fetch revisions by one CPU at the same PC agree. Overlapping
    // opcodes, aliases, another CPU and writes to previously executed bytes
    // cannot prove code.
    executed: BTreeMap<u64, Option<(ProducerId, u64, bool)>>,
    fetched: BTreeMap<u64, Fetch>,
    conflicts: BTreeSet<u64>,
}

/// The CPU with the logical index and lane of one executed byte. Unlike the
/// proof above, this holds for every instruction set.
type Fetch = (ProducerId, Option<(u64, u8)>);

impl Placement {
    /// Logical address that every execution of this byte agrees on.
    pub(super) fn pc(&self, offset: u64) -> Option<u64> {
        self.executed.get(&offset)?.map(|(_, pc, _)| pc)
    }

    /// Whether two CPUs or two addresses executed one byte of this span.
    pub(super) fn conflicts(&self, span: &SpanSpec) -> bool {
        self.conflicts.range(span.start..span.end).next().is_some()
    }

    pub(super) fn record(&mut self, claim: ByteClaim) {
        let opcode = claim.flags.intersects(CdlFlags::CODE);
        if opcode {
            self.cuts.insert(claim.start);
        }
        if claim.flags.intersects(EXECUTED) {
            let place = claim.logical.map(|(_, index, lane)| (index, lane));
            let fetch = (claim.producer, place);
            if *self.fetched.entry(claim.start).or_insert(fetch) != fetch {
                self.conflicts.insert(claim.start);
            }
        }
        if claim
            .flags
            .intersects(CdlFlags::MODIFIED_CODE | CdlFlags::DATA_READ)
            || claim.flags.contains(EXECUTED)
        {
            self.executed.insert(claim.start, None);
        } else if claim.flags.intersects(EXECUTED) {
            let next = claim
                .logical
                .and_then(|(_, pc, lane)| (lane == 0).then_some((claim.producer, pc, opcode)));
            let prior = self.executed.entry(claim.start).or_insert(next);
            if *prior != next {
                *prior = None;
            }
        }
    }

    pub(super) fn instruction(&self, span: &SpanSpec, isa: Isa, bytes: &[u8]) -> Option<u32> {
        let &(producer, pc, true) = self.executed.get(&span.start)?.as_ref()? else {
            return None;
        };
        let pc = u32::try_from(pc).ok()?;
        if span.producer != Some(producer)
            || bytes.len() > 16
            || u64::from(pc) % isa.alignment() != 0
            || isa.decode(pc, bytes)?.bytes.len() != bytes.len()
        {
            return None;
        }
        for at in span.start + 1..span.end {
            let logical = u64::from(pc) + (at - span.start);
            if self.executed.get(&at) != Some(&Some((producer, logical, false))) {
                return None;
            }
        }
        Some(pc)
    }

    pub(super) fn split(&self, spans: Vec<SpanSpec>) -> Vec<SpanSpec> {
        let mut result = Vec::new();
        for mut span in spans {
            for &cut in self.cuts.range(span.start + 1..span.end) {
                let mut left = span.clone();
                left.end = cut;
                result.push(left);
                span.start = cut;
                span.logical_start = None;
            }
            result.push(span);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_probe::{layout::SpanKind, symbols::Provenance};

    const NOP: [u8; 2] = [0x4e, 0x71];

    /// Record one two-byte instruction at offset zero for each execution.
    fn placement(runs: &[(u16, u64, u64)]) -> Placement {
        let mut placement = Placement::default();
        for &(cpu, mapping, pc) in runs {
            for (start, flags) in [(0, CdlFlags::CODE), (1, CdlFlags::OPERAND)] {
                placement.record(ByteClaim {
                    producer: ProducerId(cpu),
                    start,
                    logical: Some((mapping, pc + start, 0)),
                    flags,
                });
            }
        }
        placement
    }

    fn span(cpu: Option<u16>) -> SpanSpec {
        let mut span = SpanSpec::new(0, 2, SpanKind::Code, Provenance::Observed);
        span.producer = cpu.map(ProducerId);
        span
    }

    #[test]
    fn only_one_cpu_at_one_pc_proves_an_instruction() {
        // The same PC again, also after a bank switch.
        let same = placement(&[(1, 1, 0x200), (1, 1, 0x200), (1, 2, 0x200)]);
        assert_eq!(
            same.instruction(&span(Some(1)), Isa::M68k, &NOP),
            Some(0x200)
        );
        assert_eq!(same.pc(0), Some(0x200));
        assert!(!same.conflicts(&span(Some(1))));
        for owner in [None, Some(2)] {
            assert_eq!(same.instruction(&span(owner), Isa::M68k, &NOP), None);
        }
        // Each instruction set has its own decoder and alignment.
        for (pc, expected) in [(0x0600_0100, Some(0x0600_0100)), (0x0600_0101, None)] {
            let sdram = placement(&[(1, 1, pc)]);
            assert_eq!(
                sdram.instruction(&span(Some(1)), Isa::Sh2, &[0, 9]),
                expected
            );
        }
        // Two CPUs at one PC, then one CPU at two.
        for runs in [
            [(1, 1, 0x200), (2, 1, 0x200)],
            [(1, 1, 0x200), (1, 1, 0x8200)],
        ] {
            let shared = placement(&runs);
            for owner in [None, Some(1), Some(2)] {
                let span = span(owner);
                assert_eq!(shared.instruction(&span, Isa::M68k, &NOP), None);
                assert!(shared.conflicts(&span));
            }
            assert_eq!(shared.pc(0), None);
        }
    }

    #[test]
    fn a_conflict_needs_another_address_and_not_only_another_lane() {
        // A word-addressed CPU has one index for the two lanes of a word.
        let mut words = Placement::default();
        for _ in 0..2 {
            for start in 0..4 {
                words.record(ByteClaim {
                    producer: ProducerId(5),
                    start,
                    logical: Some((1, 0x400 + start / 2, u8::from(start % 2 == 1))),
                    flags: CdlFlags::CODE,
                });
            }
        }
        let mut next = span(Some(5));
        assert!(!words.conflicts(&next));
        (next.start, next.end) = (2, 4);
        assert!(!words.conflicts(&next));
        // Data accesses never compete with the address of the code.
        let mut other = ByteClaim {
            producer: ProducerId(1),
            start: 3,
            logical: Some((1, 0x807, 0)),
            flags: CdlFlags::DATA_READ,
        };
        words.record(other);
        assert!(!words.conflicts(&next));
        other.flags = CdlFlags::OPERAND;
        words.record(other);
        assert!(words.conflicts(&next));
        assert!(!words.conflicts(&span(Some(5))));
    }
}
