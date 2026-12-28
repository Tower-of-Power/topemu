// SPDX-License-Identifier: MPL-2.0
//! Guest instruction profiling data: flat tables, the call tree and its export.

use alloc::{string::String, vec::Vec};
use core::fmt::Write as _;

use crate::{SourceId, Time};

/// Distinct PC keys admitted per CPU, including bank identity.
pub const MAX_PROFILE_PCS: usize = 4096;
/// Distinct function entry keys admitted per CPU.
pub const MAX_PROFILE_FUNCTIONS: usize = 1024;
/// Live call, exception, and interrupt frames kept per CPU.
pub const MAX_PROFILE_STACK_DEPTH: usize = 64;
/// Callbacks staged per CPU in one scheduler pass.
pub const MAX_PROFILE_PASS_EVENTS: usize = 32_768;
/// Callbacks per CPU with timestamps beyond the last retained cut.
pub const MAX_PROFILE_PENDING_EVENTS: usize = 8;
/// UTF-8 bytes copied per function label in a view.
pub const MAX_PROFILE_SYMBOL_BYTES: usize = 128;
/// Distinct call paths (nodes of the call tree) admitted per CPU.
pub const MAX_PROFILE_CALL_NODES: usize = 4096;

/// A logical address on the CPU whose profile owns this row.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ProfileAddress {
    /// Local to the owning CPU's retained profile.
    pub context: Option<super::evidence::ContextId>,
    pub pc: u32,
    /// Compatibility bank when representable (MD Z80 register at $8000–$FFFF).
    pub bank: Option<u16>,
}

/// Completed instruction executions and elapsed MD reference ticks from
/// instruction start to its stack boundary. Elapsed time can include bus waits.
/// The two CPUs can overlap. Idle time between instructions and interrupt
/// entry without an instruction are outside this measurement.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ProfileCost {
    pub executions: u64,
    pub ticks: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProfilePc {
    pub address: ProfileAddress,
    pub cost: ProfileCost,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProfileFunction {
    pub entry: ProfileAddress,
    /// Optional label at the entry, truncated to [`MAX_PROFILE_SYMBOL_BYTES`].
    /// Banked Z80 entries use labels at the translated 68000 bus address.
    pub symbol: Option<String>,
    /// Observed calls and handler entries that pushed a tracked return frame.
    pub entries: u64,
    pub self_cost: ProfileCost,
    /// Includes descendants, with one contribution per active frame. Recursion
    /// can contribute several times to this row for a single instruction.
    pub inclusive_cost: ProfileCost,
    /// Subset of `self_cost` inferred without a matching observed entry frame.
    /// The inference uses the nearest preceding label or the first observed PC.
    pub approximate_self: ProfileCost,
    /// Subset of `inclusive_cost` inferred from the same root.
    pub approximate_inclusive: ProfileCost,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ProfileLoss {
    /// Cost of PCs and function contributions excluded by the table limits.
    pub omitted_pcs: ProfileCost,
    pub omitted_function_self: ProfileCost,
    pub omitted_function_inclusive: ProfileCost,
    /// Observed function entries excluded by the function table limit.
    pub omitted_function_entries: u64,
    /// Callbacks excluded by the per-pass or pending-event limit.
    pub dropped_events: u64,
    /// Ticks of the instructions behind `dropped_events`, when the profiler knows them. The
    /// totals leave those ticks out, so a total plus this is the whole of the observed run.
    /// Zero for profilers that cannot tell.
    pub dropped_ticks: u64,
    /// Instruction boundaries with no observed instruction start.
    pub unpaired_boundaries: u64,
    /// Starts invalidated before a matching boundary was observed.
    pub abandoned_starts: u64,
    /// Context lost to an unmatched return, stack change, bank change, or
    /// handler entry without a known return frame.
    pub stack_discontinuities: u64,
    /// Times the live stack was discarded on reaching its depth limit.
    pub stack_overflows: u64,
}

/// One call path: a function reached through the chain of its ancestors.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProfileCallNode {
    /// Index of the caller's node in [`ProfileCallTree::nodes`], always lower
    /// than this node's own index. `None` for a path that starts here: the
    /// function that was running when the capture, or the context after a
    /// stack discontinuity, began.
    pub parent: Option<usize>,
    pub entry: ProfileAddress,
    /// Optional label at the entry, truncated to [`MAX_PROFILE_SYMBOL_BYTES`].
    pub symbol: Option<String>,
    /// Observed calls and handler entries that reached this path. Zero for a
    /// path start, which is inferred and never entered by an observed call,
    /// and for every node of a profiler that does not count calls per path.
    pub entries: u64,
    /// Cost of the instructions executed in this function on this path,
    /// callees excluded.
    pub self_cost: ProfileCost,
}

/// One bar of a flame graph: a call path placed under its caller.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProfileFlameBar {
    /// Index of the node in [`ProfileCallTree::nodes`].
    pub node: usize,
    /// Row of the bar. A path start is row zero.
    pub depth: usize,
    /// Ticks from the left edge of the graph to the start of the bar.
    pub start: u64,
    /// Width of the bar: the node's ticks with its callees.
    pub ticks: u64,
}

/// The call tree of one CPU, built from observed call, exception, interrupt
/// and return boundaries. The same function reached through two different
/// chains of callers is two nodes. A recursive call is a deeper node, so the
/// depth is bounded by [`MAX_PROFILE_STACK_DEPTH`] plus the path start.
///
/// The self costs of all nodes plus `omitted` add up to [`ProfileCpu::total`].
/// Empty for a profiler that keeps no call tree.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ProfileCallTree {
    /// First-seen admission. A parent always precedes its children.
    pub nodes: Vec<ProfileCallNode>,
    /// Cost of the paths excluded by [`MAX_PROFILE_CALL_NODES`].
    pub omitted: ProfileCost,
}

impl ProfileCallTree {
    /// Whether the profiler recorded no call path.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// The cost of each node with its descendants, in node order.
    #[must_use]
    pub fn inclusive(&self) -> Vec<ProfileCost> {
        let mut costs: Vec<ProfileCost> = self.nodes.iter().map(|node| node.self_cost).collect();
        for index in (0..self.nodes.len()).rev() {
            // A parent precedes its children, so a child is final when visited.
            if let Some(parent) = self.nodes[index].parent.filter(|&parent| parent < index) {
                let child = costs[index];
                let total = &mut costs[parent];
                total.executions = total.executions.saturating_add(child.executions);
                total.ticks = total.ticks.saturating_add(child.ticks);
            }
        }
        costs
    }

    /// The depth of each node, in node order. A path start has depth zero.
    #[must_use]
    pub fn depths(&self) -> Vec<usize> {
        let mut depths: Vec<usize> = Vec::with_capacity(self.nodes.len());
        for (index, node) in self.nodes.iter().enumerate() {
            let depth = node
                .parent
                .filter(|&parent| parent < index)
                .map_or(0, |parent| depths[parent] + 1);
            depths.push(depth);
        }
        depths
    }

    /// Node indices in depth-first order, the children of one node by
    /// descending inclusive ticks. This is the row order of a tree listing
    /// and the left-to-right order of a flame graph.
    #[must_use]
    pub fn depth_first(&self) -> Vec<usize> {
        fn children<'a>(
            order: &'a [usize],
            parents: &[Option<usize>],
            parent: Option<usize>,
        ) -> &'a [usize] {
            let first = order.partition_point(|&index| parents[index] < parent);
            let end = order.partition_point(|&index| parents[index] <= parent);
            &order[first..end]
        }

        let inclusive = self.inclusive();
        let parents: Vec<Option<usize>> = self
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| node.parent.filter(|&parent| parent < index))
            .collect();
        // Group siblings, heaviest first. Path starts share the `None` parent.
        let mut order: Vec<usize> = (0..self.nodes.len()).collect();
        order.sort_unstable_by_key(|&index| {
            (
                parents[index],
                core::cmp::Reverse(inclusive[index].ticks),
                index,
            )
        });
        let mut rows = Vec::with_capacity(order.len());
        let mut pending: Vec<usize> = children(&order, &parents, None)
            .iter()
            .rev()
            .copied()
            .collect();
        while let Some(index) = pending.pop() {
            rows.push(index);
            pending.extend(
                children(&order, &parents, Some(index))
                    .iter()
                    .rev()
                    .copied(),
            );
        }
        rows
    }

    /// The layout of a flame graph, in depth-first order: every node is a bar
    /// as wide as its inclusive ticks, its callees start at its left edge,
    /// heaviest first, and what is left on the right is its own cost. Path
    /// starts sit side by side on row zero.
    #[must_use]
    pub fn flame(&self) -> Vec<ProfileFlameBar> {
        let inclusive = self.inclusive();
        let depths = self.depths();
        // Where the next callee of each node starts.
        let mut next = alloc::vec![0_u64; self.nodes.len()];
        let mut top = 0_u64;
        let mut bars = Vec::with_capacity(self.nodes.len());
        for index in self.depth_first() {
            let ticks = inclusive[index].ticks;
            let slot = match self.nodes[index].parent.filter(|&parent| parent < index) {
                Some(parent) => &mut next[parent],
                None => &mut top,
            };
            let start = *slot;
            *slot = start.saturating_add(ticks);
            next[index] = start;
            bars.push(ProfileFlameBar {
                node: index,
                depth: depths[index],
                start,
                ticks,
            });
        }
        bars
    }

    /// The frame name of one node in an export: its label, or its address in
    /// hexadecimal with `digits` digits. A bank is written before the address.
    /// Separators of the folded format inside a label become underscores.
    #[must_use]
    pub fn frame(&self, index: usize, digits: usize) -> String {
        let Some(node) = self.nodes.get(index) else {
            return String::new();
        };
        let mut frame = String::new();
        if let Some(symbol) = &node.symbol {
            frame.extend(symbol.chars().map(|character| {
                if character == ';' || character.is_whitespace() {
                    '_'
                } else {
                    character
                }
            }));
        }
        if frame.is_empty() {
            // Writing to a `String` cannot fail.
            let _ = match node.entry.bank {
                Some(bank) => write!(frame, "bank{bank:03X}:${:0digits$X}", node.entry.pc),
                None => write!(frame, "${:0digits$X}", node.entry.pc),
            };
        }
        if let Some(context) = node.entry.context {
            // A label alone can repeat across windows and logical aliases.
            let _ = write!(frame, "@{}:{:0digits$X}", context.index(), node.entry.pc);
        }
        frame
    }

    /// The tree in the folded stack format read by flame graph tools: one
    /// line per call path with a self cost, the frames from the path start to
    /// the function joined by `;`, then a space and the self ticks. Paths
    /// excluded by the node limit are one `[omitted]` line, so the lines add
    /// up to the CPU's total ticks.
    #[must_use]
    pub fn folded(&self, digits: usize) -> String {
        let frames: Vec<String> = (0..self.nodes.len())
            .map(|index| self.frame(index, digits))
            .collect();
        let mut text = String::new();
        let mut path = Vec::new();
        for (index, node) in self.nodes.iter().enumerate() {
            if node.self_cost.ticks == 0 {
                continue;
            }
            path.clear();
            let mut at = Some(index);
            while let Some(current) = at {
                path.push(current);
                at = self.nodes[current]
                    .parent
                    .filter(|&parent| parent < current);
            }
            for (position, &frame) in path.iter().rev().enumerate() {
                if position != 0 {
                    text.push(';');
                }
                text.push_str(&frames[frame]);
            }
            // Writing to a `String` cannot fail.
            let _ = writeln!(text, " {}", node.self_cost.ticks);
        }
        if self.omitted.ticks != 0 {
            let _ = writeln!(text, "[omitted] {}", self.omitted.ticks);
        }
        text
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ProfileCpu {
    /// Resolves PC, function and call tree keys, including inferred roots.
    pub contexts: super::evidence::ContextDictionary,
    /// Totals include measured executions omitted from a full table.
    pub total: ProfileCost,
    /// First-seen admission, sorted by descending ticks, then executions and PC.
    pub pcs: Vec<ProfilePc>,
    /// First-seen admission, sorted by descending self ticks, then executions and entry.
    pub functions: Vec<ProfileFunction>,
    /// Call paths with their self costs. Empty where the profiler keeps none.
    pub calls: ProfileCallTree,
    /// CPU resets cut off in-flight instructions and frames, preserving totals.
    pub resets: u64,
    pub loss: ProfileLoss,
}

/// Bounded totals from retained execution. All limits apply independently to
/// each CPU. Counters saturate. Stack attribution tracks observed calls,
/// exceptions and interrupts. Inlined code and unmarked tail calls cannot be
/// separated from the active function. Bank identity uses the MD window
/// register at instruction start or entry. It does not track mapper changes.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct MdProfilerView {
    /// Changes on enable, clear and replacement of the emulated timeline.
    pub epoch: u64,
    /// Latest retained cut seen by this capture, if any.
    pub through: Option<Time>,
    /// Intervals skipped or invalidated between retained runs. Each gap
    /// discards incomplete instructions and stack context.
    pub gaps: u64,
    pub m68k: ProfileCpu,
    pub z80: ProfileCpu,
}

/// The CPU a Pocket profile row set belongs to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NgpProfileCpu {
    /// The 6.144 MHz TLCS-900/H main CPU.
    Tlcs900h,
    /// The 3.072 MHz sound Z80.
    Z80,
}

/// Bounded totals from the Pocket's retained TLCS-900/H and sound Z80 execution. The table
/// limits and the loss accounting match [`MdProfilerView`], and apply to each CPU on its
/// own. Addresses carry no bank. Pick a CPU's rows with [`Self::cpu`].
///
/// An instruction's cost is the time from its first decoded byte (the Z80: the edge its
/// instruction event is stamped with) to the first decoded byte of the next instruction of
/// the same CPU, in Pocket scheduler ticks. Wait states, interrupt entry and halted time
/// therefore charge the instruction before them. A TLCS-900/H block repeat is one
/// instruction, and a Z80 block repeat is one instruction per element, as the Z80 refetches
/// each iteration. The two CPUs overlap in time, so their totals are not additive.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct NgpProfilerView {
    /// Changes on enable and clear.
    pub epoch: u64,
    /// Latest retained cut seen by this capture, if any.
    pub through: Option<Time>,
    /// Intervals skipped between retained runs. Each gap discards the incomplete
    /// instruction and the stack context of both CPUs.
    pub gaps: u64,
    pub tlcs900h: ProfileCpu,
    pub z80: ProfileCpu,
}

impl NgpProfilerView {
    /// The rows of one CPU.
    #[must_use]
    pub const fn cpu(&self, cpu: NgpProfileCpu) -> &ProfileCpu {
        match cpu {
            NgpProfileCpu::Tlcs900h => &self.tlcs900h,
            NgpProfileCpu::Z80 => &self.z80,
        }
    }
}

/// Bounded totals from the Atari 2600's retained 6507 execution. The table limits and the
/// loss accounting match [`MdProfilerView`]. [`ProfileAddress::bank`] is the cartridge ROM
/// bank the instruction was fetched from, so one `PC` in two banks is two rows, and it is
/// `None` for an instruction fetched from RAM or from a cartridge with no ROM image offset.
///
/// An instruction's cost is the time from its start to the start of the next instruction,
/// in master ticks (135 per 6507 cycle), so a `WSYNC` hold charges the instruction that
/// strobed it. A call is a `JSR` and a return is an `RTS` or `RTI`. A routine entered by
/// `JMP`, or by a stack trick, stays in the function that was running.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct A2600ProfilerView {
    /// Changes on enable and clear.
    pub epoch: u64,
    /// Latest retained cut seen by this capture, if any.
    pub through: Option<Time>,
    /// Intervals skipped between retained runs. Each gap discards the incomplete
    /// instruction and the stack context.
    pub gaps: u64,
    pub m6507: ProfileCpu,
}

/// Bounded per-CPU profiling totals keyed by [`SourceId`], for systems
/// beyond the dedicated Mega Drive, Neo Geo Pocket and Atari 2600 views.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ProfilerView {
    /// Changes on enable, clear and replacement of the emulated timeline.
    pub epoch: u64,
    /// Latest retained cut seen by this capture, if any.
    pub through: Option<Time>,
    /// Intervals skipped or invalidated between retained runs.
    pub gaps: u64,
    /// Unit label for ticks (for example `"ticks"` or `"master ticks"`).
    /// Empty defaults to `"ticks"`.
    pub tick_label: &'static str,
    /// Retained per-CPU profile tables keyed by the probe's [`SourceId`].
    pub cpus: Vec<(SourceId, ProfileCpu)>,
}

impl ProfilerView {
    /// The profile rows of one CPU source, if present.
    #[must_use]
    pub fn cpu(&self, source: SourceId) -> Option<&ProfileCpu> {
        self.cpus
            .iter()
            .find_map(|(id, cpu)| (*id == source).then_some(cpu))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{string::ToString, vec};

    fn node(parent: Option<usize>, pc: u32, symbol: Option<&str>, ticks: u64) -> ProfileCallNode {
        ProfileCallNode {
            parent,
            entry: ProfileAddress {
                context: None,
                pc,
                bank: None,
            },
            symbol: symbol.map(ToString::to_string),
            entries: u64::from(parent.is_some()),
            self_cost: ProfileCost {
                executions: 1,
                ticks,
            },
        }
    }

    fn tree() -> ProfileCallTree {
        ProfileCallTree {
            nodes: vec![
                node(None, 0x200, Some("main"), 10),
                node(Some(0), 0x300, Some("draw sprites;fast"), 5),
                node(Some(0), 0x400, None, 40),
                node(Some(1), 0x400, None, 0),
                node(Some(3), 0x500, None, 7),
            ],
            omitted: ProfileCost {
                executions: 2,
                ticks: 3,
            },
        }
    }

    #[test]
    fn call_tree_sums_descendants_and_orders_heavy_children_first() {
        let tree = tree();
        let ticks: Vec<u64> = tree.inclusive().iter().map(|cost| cost.ticks).collect();
        assert_eq!(ticks, [62, 12, 40, 7, 7]);
        assert_eq!(tree.depths(), [0, 1, 1, 2, 3]);
        assert_eq!(tree.depth_first(), [0, 2, 1, 3, 4]);
    }

    #[test]
    fn folded_export_adds_up_to_the_total_and_escapes_separators() {
        let text = tree().folded(4);
        assert_eq!(
            text,
            "main 10\n\
             main;draw_sprites_fast 5\n\
             main;$0400 40\n\
             main;draw_sprites_fast;$0400;$0500 7\n\
             [omitted] 3\n"
        );
        let sum: u64 = text
            .lines()
            .filter_map(|line| line.rsplit(' ').next()?.parse::<u64>().ok())
            .sum();
        assert_eq!(sum, 65);
    }

    #[test]
    fn flame_bars_nest_callees_at_the_left_of_their_caller() {
        let bars: Vec<(usize, usize, u64, u64)> = tree()
            .flame()
            .iter()
            .map(|bar| (bar.node, bar.depth, bar.start, bar.ticks))
            .collect();
        assert_eq!(
            bars,
            [
                (0, 0, 0, 62),
                (2, 1, 0, 40),
                (1, 1, 40, 12),
                (3, 2, 40, 7),
                (4, 3, 40, 7),
            ]
        );
    }

    #[test]
    fn banked_frame_names_carry_the_bank() {
        let mut tree = tree();
        tree.nodes[2].entry.bank = Some(0x1f);
        assert_eq!(tree.frame(2, 4), "bank01F:$0400");
        assert_eq!(tree.frame(99, 4), "");
    }
}
