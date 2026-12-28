// SPDX-License-Identifier: MPL-2.0
//! The bounded call tree an instruction profiler keeps next to its flat
//! tables: one node per function reached through one chain of callers.
//!
//! A profiler that follows its own stack charges every retired instruction
//! with the chain that was live when it ran. Host-only session metadata.

use alloc::{collections::BTreeMap, vec::Vec};
use top_host_api::{
    MAX_PROFILE_CALL_NODES, ProfileAddress, ProfileCallNode, ProfileCallTree, ProfileCost,
};

/// The parent of a call path that starts a tree.
const PATH_START: usize = usize::MAX;

/// One node of the call tree.
#[derive(Clone, Copy)]
struct CallPath {
    /// The caller's node, or [`PATH_START`].
    parent: usize,
    entry: ProfileAddress,
    own: ProfileCost,
}

#[derive(Clone, Default)]
pub(crate) struct CallPaths {
    /// First-seen order: a parent precedes its children.
    paths: Vec<CallPath>,
    /// Finds a node from its parent and entry.
    index: BTreeMap<(usize, ProfileAddress), usize>,
    /// Cost of the chains the full tree left out.
    omitted: ProfileCost,
}

impl CallPaths {
    /// The call path of `entry` under `parent`, added when the tree has room.
    /// A parent the tree left out leaves its callees out too.
    fn path(&mut self, parent: Option<usize>, entry: ProfileAddress) -> Option<usize> {
        let parent = parent?;
        if let Some(&path) = self.index.get(&(parent, entry)) {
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
        self.index.insert((parent, entry), path);
        Some(path)
    }

    /// Charge one instruction of `ticks` to the chain `frames`, given from the
    /// path start to the function that ran the instruction. An empty chain
    /// counts as left out.
    pub(crate) fn charge(&mut self, frames: impl IntoIterator<Item = ProfileAddress>, ticks: u64) {
        let mut path = Some(PATH_START);
        for entry in frames {
            path = self.path(path, entry);
        }
        let cost = if let Some(path) = path
            && let Some(node) = self.paths.get_mut(path)
        {
            &mut node.own
        } else {
            &mut self.omitted
        };
        cost.executions = cost.executions.saturating_add(1);
        cost.ticks = cost.ticks.saturating_add(ticks);
    }

    /// The tree as the host API carries it. Calls are not counted per path, so
    /// every node reports zero entries.
    pub(crate) fn view(&self) -> ProfileCallTree {
        ProfileCallTree {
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
            omitted: self.omitted,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn at(pc: u32, bank: Option<u16>) -> ProfileAddress {
        ProfileAddress {
            context: None,
            pc,
            bank,
        }
    }

    #[test]
    fn chains_share_their_common_start_and_banks_split_nodes() {
        let mut calls = CallPaths::default();
        calls.charge([at(0x150, Some(0))], 4);
        calls.charge([at(0x150, Some(0)), at(0x4000, Some(1))], 6);
        calls.charge([at(0x150, Some(0)), at(0x4000, Some(2))], 8);
        calls.charge([at(0x150, Some(0)), at(0x4000, Some(1))], 2);
        let tree = calls.view();
        let shape: Vec<(Option<usize>, Option<u16>, u64)> = tree
            .nodes
            .iter()
            .map(|node| (node.parent, node.entry.bank, node.self_cost.ticks))
            .collect();
        assert_eq!(
            shape,
            [
                (None, Some(0), 4),
                (Some(0), Some(1), 8),
                (Some(0), Some(2), 8)
            ]
        );
        assert_eq!(tree.nodes[1].self_cost.executions, 2);
        assert_eq!(tree.omitted, ProfileCost::default());
    }

    #[test]
    fn a_full_tree_counts_what_it_leaves_out() {
        let mut calls = CallPaths::default();
        for index in 0..MAX_PROFILE_CALL_NODES + 2 {
            calls.charge([at(u32::try_from(index).unwrap(), None)], 3);
        }
        calls.charge([], 5);
        let tree = calls.view();
        assert_eq!(tree.nodes.len(), MAX_PROFILE_CALL_NODES);
        assert_eq!(
            tree.omitted,
            ProfileCost {
                executions: 3,
                ticks: 11
            }
        );
    }
}
