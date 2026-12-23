// SPDX-License-Identifier: MPL-2.0
//! Bounded instruction and function cost accounting by logical address and optional bank.

use alloc::{collections::BTreeMap, vec::Vec};
use core::cmp::Reverse;
use top_host_api::{
    MAX_PROFILE_FUNCTIONS, MAX_PROFILE_PCS, ProfileAddress, ProfileCost, ProfileCpu,
    ProfileFunction, ProfileLoss, ProfilePc,
};

#[derive(Clone, Default)]
pub(crate) struct CpuProfile {
    root: Option<ProfileAddress>,
    total: ProfileCost,
    pcs: BTreeMap<ProfileAddress, ProfileCost>,
    functions: BTreeMap<ProfileAddress, ProfileFunction>,
    loss: ProfileLoss,
    resets: u64,
}

fn add(cost: &mut ProfileCost, ticks: u64) {
    cost.executions = cost.executions.saturating_add(1);
    cost.ticks = cost.ticks.saturating_add(ticks);
}

const fn address(pc: u32) -> ProfileAddress {
    ProfileAddress { pc, bank: None }
}

impl CpuProfile {
    fn function(&mut self, pc: ProfileAddress) -> Option<&mut ProfileFunction> {
        if self.functions.len() >= MAX_PROFILE_FUNCTIONS && !self.functions.contains_key(&pc) {
            return None;
        }
        Some(self.functions.entry(pc).or_insert_with(|| ProfileFunction {
            entry: pc,
            symbol: None,
            entries: 0,
            self_cost: ProfileCost::default(),
            inclusive_cost: ProfileCost::default(),
            approximate_self: ProfileCost::default(),
            approximate_inclusive: ProfileCost::default(),
        }))
    }

    pub(crate) fn entered(&mut self, pc: u32) {
        self.entered_at(address(pc));
    }

    pub(crate) fn entered_at(&mut self, pc: ProfileAddress) {
        if let Some(row) = self.function(pc) {
            row.entries = row.entries.saturating_add(1);
        } else {
            self.loss.omitted_function_entries =
                self.loss.omitted_function_entries.saturating_add(1);
        }
    }

    fn charge(&mut self, pc: ProfileAddress, ticks: u64, own: bool, inferred: bool) {
        if let Some(row) = self.function(pc) {
            add(&mut row.inclusive_cost, ticks);
            if inferred {
                add(&mut row.approximate_inclusive, ticks);
            }
            if own {
                add(&mut row.self_cost, ticks);
                if inferred {
                    add(&mut row.approximate_self, ticks);
                }
            }
        } else {
            add(&mut self.loss.omitted_function_inclusive, ticks);
            if own {
                add(&mut self.loss.omitted_function_self, ticks);
            }
        }
    }

    pub(crate) fn retire(
        &mut self,
        instruction: Option<(u32, u64)>,
        frames: impl IntoIterator<Item = u32>,
    ) {
        self.retire_at(
            instruction.map(|(pc, ticks)| (address(pc), ticks)),
            frames.into_iter().map(address),
        );
    }

    pub(crate) fn retire_at(
        &mut self,
        instruction: Option<(ProfileAddress, u64)>,
        frames: impl IntoIterator<Item = ProfileAddress>,
    ) {
        let Some((pc, ticks)) = instruction else {
            self.loss.unpaired_boundaries = self.loss.unpaired_boundaries.saturating_add(1);
            return;
        };
        add(&mut self.total, ticks);
        if self.pcs.len() < MAX_PROFILE_PCS || self.pcs.contains_key(&pc) {
            add(self.pcs.entry(pc).or_default(), ticks);
        } else {
            add(&mut self.loss.omitted_pcs, ticks);
        }
        let mut frames = frames.into_iter().peekable();
        let at_root = frames.peek().is_none();
        if at_root || self.root.is_some() {
            let root = *self.root.get_or_insert(pc);
            self.charge(root, ticks, at_root, true);
        }
        while let Some(entry) = frames.next() {
            self.charge(entry, ticks, frames.peek().is_none(), false);
        }
    }

    pub(crate) fn abandon_instruction(&mut self) {
        self.loss.abandoned_starts = self.loss.abandoned_starts.saturating_add(1);
    }

    pub(crate) fn stack_overflow(&mut self) {
        self.loss.stack_overflows = self.loss.stack_overflows.saturating_add(1);
        self.discontinuity();
    }

    pub(crate) fn reset(&mut self) {
        self.root = None;
        self.resets = self.resets.saturating_add(1);
    }

    pub(crate) fn discontinuity(&mut self) {
        self.root = None;
        self.loss.stack_discontinuities = self.loss.stack_discontinuities.saturating_add(1);
    }

    pub(crate) fn view(&self) -> ProfileCpu {
        let mut pcs: Vec<_> = self
            .pcs
            .iter()
            .map(|(&pc, &cost)| ProfilePc { address: pc, cost })
            .collect();
        pcs.sort_unstable_by_key(|row| {
            (
                Reverse(row.cost.ticks),
                Reverse(row.cost.executions),
                row.address,
            )
        });
        let mut functions: Vec<_> = self.functions.values().cloned().collect();
        functions.sort_unstable_by_key(|row| {
            (
                Reverse(row.self_cost.ticks),
                Reverse(row.self_cost.executions),
                row.entry,
            )
        });
        ProfileCpu {
            total: self.total,
            pcs,
            functions,
            resets: self.resets,
            loss: self.loss.clone(),
            ..ProfileCpu::default()
        }
    }
}
