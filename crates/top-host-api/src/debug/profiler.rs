// SPDX-License-Identifier: MPL-2.0
//! Stand-alone Mega Drive instruction profiling data.

use alloc::{string::String, vec::Vec};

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

/// A logical address on the CPU whose profile owns this row.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ProfileAddress {
    pub pc: u32,
    /// MD bank register sampled at this address, present for Z80 $8000–$FFFF.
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

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ProfileCpu {
    /// Totals include measured executions omitted from a full table.
    pub total: ProfileCost,
    /// First-seen admission, sorted by descending ticks, then executions and PC.
    pub pcs: Vec<ProfilePc>,
    /// First-seen admission, sorted by descending self ticks, then executions and entry.
    pub functions: Vec<ProfileFunction>,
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
