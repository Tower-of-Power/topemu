// SPDX-License-Identifier: MPL-2.0
//! Proof that a code span is one whole observed instruction. The Neo Geo and
//! Mega Drive source units share it.

use std::collections::{BTreeMap, BTreeSet};

use top_host_api::CdlFlags;
use top_probe::{
    layout::{AttachedLabel, SpanSpec},
    listing::{self, Cpu},
};

use super::EXECUTED;
use crate::layout::ByteClaim;

#[derive(Default)]
pub(super) struct Placement {
    pub(super) cuts: BTreeSet<u64>,
    pub(super) labels: BTreeSet<AttachedLabel>,
    // Repeated fetch revisions at the same PC agree. Overlapping opcodes,
    // aliases and writes to previously executed bytes cannot prove code.
    executed: BTreeMap<u64, Option<(u64, bool)>>,
}

impl Placement {
    /// Logical address that every execution of this byte agrees on.
    pub(super) fn pc(&self, offset: u64) -> Option<u64> {
        self.executed.get(&offset)?.map(|(pc, _)| pc)
    }

    pub(super) fn record(&mut self, claim: ByteClaim) {
        let opcode = claim.flags.intersects(CdlFlags::CODE);
        if opcode {
            self.cuts.insert(claim.start);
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
                .and_then(|(_, pc, lane)| (lane == 0).then_some((pc, opcode)));
            let prior = self.executed.entry(claim.start).or_insert(next);
            if *prior != next {
                *prior = None;
            }
        }
    }

    pub(super) fn instruction(&self, span: &SpanSpec, cpu: Cpu, bytes: &[u8]) -> Option<u32> {
        let &(pc, true) = self.executed.get(&span.start)?.as_ref()? else {
            return None;
        };
        let pc = u32::try_from(pc).ok()?;
        if span.producer.is_none()
            || bytes.len() > 16
            || (cpu == Cpu::M68k && pc & 1 != 0)
            || listing::decode(cpu, pc, bytes)?.bytes.len() != bytes.len()
        {
            return None;
        }
        for at in span.start + 1..span.end {
            let logical = u64::from(pc) + (at - span.start);
            if self.executed.get(&at) != Some(&Some((logical, false))) {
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
