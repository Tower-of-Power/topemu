// SPDX-License-Identifier: MPL-2.0
//! Bounded instruction and function cost accounting by logical address and optional bank.

use alloc::{collections::BTreeMap, vec::Vec};
use core::cmp::Reverse;
use top_host_api::{
    MAX_PROFILE_CALL_NODES, MAX_PROFILE_FUNCTIONS, MAX_PROFILE_PCS, ProfileAddress,
    ProfileCallNode, ProfileCallTree, ProfileCost, ProfileCpu, ProfileFunction, ProfileLoss,
    ProfilePc,
};

/// The parent of a call path that starts a tree.
const PATH_START: usize = usize::MAX;

/// One node of the call tree: a function reached through one chain of callers.
#[derive(Clone, Copy)]
struct CallPath {
    /// The caller's node, or [`PATH_START`].
    parent: usize,
    entry: ProfileAddress,
    own: ProfileCost,
}

#[derive(Clone, Default)]
pub(crate) struct CpuProfile {
    root: Option<ProfileAddress>,
    total: ProfileCost,
    pcs: BTreeMap<ProfileAddress, ProfileCost>,
    functions: BTreeMap<ProfileAddress, ProfileFunction>,
    /// The call tree, in first-seen order: a parent precedes its children.
    paths: Vec<CallPath>,
    /// Finds a node from its parent and entry.
    path_index: BTreeMap<(usize, ProfileAddress), usize>,
    /// Cost of the paths the full tree left out.
    omitted_paths: ProfileCost,
    loss: ProfileLoss,
    resets: u64,
}

fn add(cost: &mut ProfileCost, ticks: u64) {
    cost.executions = cost.executions.saturating_add(1);
    cost.ticks = cost.ticks.saturating_add(ticks);
}

const fn address(pc: u32) -> ProfileAddress {
    ProfileAddress {
        context: None,
        pc,
        bank: None,
    }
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

    /// The call path of `entry` under `parent`, added when the tree has room.
    /// A parent the tree left out leaves its callees out too.
    fn path(&mut self, parent: Option<usize>, entry: ProfileAddress) -> Option<usize> {
        let parent = parent?;
        if let Some(&path) = self.path_index.get(&(parent, entry)) {
            return Some(path);
        }
        if self.paths.len() >= MAX_PROFILE_CALL_NODES {
            return None;
        }
        let path = self.paths.len();
        self.paths.push(CallPath {
            parent,
            entry,
            own: ProfileCost::default(),
        });
        self.path_index.insert((parent, entry), path);
        Some(path)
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
        // The chain of this instruction, walked from its start to the function that ran it.
        let mut path = Some(PATH_START);
        if at_root || self.root.is_some() {
            let root = *self.root.get_or_insert(pc);
            self.charge(root, ticks, at_root, true);
            path = self.path(path, root);
        }
        while let Some(entry) = frames.next() {
            self.charge(entry, ticks, frames.peek().is_none(), false);
            path = self.path(path, entry);
        }
        if let Some(path) = path
            && let Some(node) = self.paths.get_mut(path)
        {
            add(&mut node.own, ticks);
        } else {
            add(&mut self.omitted_paths, ticks);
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
        // Calls are not counted per path here: the callers report an entry by
        // its address alone, so `entries` stays zero.
        let calls = ProfileCallTree {
            nodes: self
                .paths
                .iter()
                .map(|path| ProfileCallNode {
                    parent: (path.parent != PATH_START).then_some(path.parent),
                    entry: path.entry,
                    symbol: None,
                    entries: 0,
                    self_cost: path.own,
                })
                .collect(),
            omitted: self.omitted_paths,
        };
        ProfileCpu {
            contexts: top_host_api::evidence::ContextDictionary::default(),
            total: self.total,
            pcs,
            functions,
            calls,
            resets: self.resets,
            loss: self.loss.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn call_tree_follows_the_reported_chain_and_keeps_the_total() {
        let mut profile = CpuProfile::default();
        // The root alone, then two different chains that end in the same function.
        profile.retire(Some((0x100, 4)), []);
        profile.retire(Some((0x300, 5)), [0x200, 0x300]);
        profile.retire(Some((0x304, 6)), [0x400, 0x300]);
        profile.retire(Some((0x302, 7)), [0x200, 0x300]);
        let view = profile.view();
        let calls = &view.calls;
        let shape: Vec<(Option<usize>, u32, u64)> = calls
            .nodes
            .iter()
            .map(|node| (node.parent, node.entry.pc, node.self_cost.ticks))
            .collect();
        assert_eq!(
            shape,
            [
                (None, 0x100, 4),
                (Some(0), 0x200, 0),
                (Some(1), 0x300, 12),
                (Some(0), 0x400, 0),
                (Some(3), 0x300, 6),
            ]
        );
        assert_eq!(calls.omitted, ProfileCost::default());
        assert_eq!(view.total.ticks, 22);
        assert_eq!(
            calls.folded(4),
            "$0100 4\n$0100;$0200;$0300 12\n$0100;$0400;$0300 6\n"
        );
    }

    #[test]
    fn call_tree_is_bounded() {
        let mut profile = CpuProfile::default();
        for index in 0..MAX_PROFILE_CALL_NODES + 2 {
            let entry = 0x1000 + u32::try_from(index).unwrap();
            profile.retire(Some((entry, 3)), [entry]);
        }
        let view = profile.view();
        // No instruction ran outside a frame, so each chain is one node of its own.
        assert_eq!(view.calls.nodes.len(), MAX_PROFILE_CALL_NODES);
        assert_eq!(view.calls.omitted.ticks, 6);
        let kept: u64 = view
            .calls
            .nodes
            .iter()
            .map(|node| node.self_cost.ticks)
            .sum();
        assert_eq!(kept + view.calls.omitted.ticks, view.total.ticks);
    }
}
