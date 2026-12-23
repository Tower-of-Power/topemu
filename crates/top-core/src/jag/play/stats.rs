// SPDX-License-Identifier: MPL-2.0
//! Host-side measurements of timed work entered from Play.

use top_tom::blitter::BurstRefusal;

/// Counters for commands that could not complete inline in Play.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BlitterFallbackStats {
    pub collision_stop: BlitterFallbackCount,
    pub zero_outer_count: BlitterFallbackCount,
    pub iteration_limit: BlitterFallbackCount,
    pub bus_target: BlitterFallbackCount,
}

/// Cost attributed to a command's first refusal, even if a later attempt
/// reports a different reason. Counters saturate at `u64::MAX`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BlitterFallbackCount {
    /// Commands whose inline execution was refused during this collection.
    pub commands: u64,
    /// System clocks charged to retired exact slots. Each local tick costs
    /// one. Bus transfers contribute grant through release, including split
    /// beats. Inline prefixes, arbitration wait and collision pauses are excluded.
    pub system_ticks: u64,
}

/// Host diagnostics for timed work entered from the Play schedule.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlayFallbackStats {
    pub blitter: BlitterFallbackStats,
    pub object_processor: OpFallbackStats,
    pub cpu: CpuFallbackStats,
    pub edges: EdgeStats,
    pub stops: BatchStopStats,
}

/// GPU and DSP batches of the Play interpreter by the reason each one
/// returned to the board. Every row but `limit` is a sync point, and the
/// instruction group that follows retires alone at a device edge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BatchStopStats {
    /// The batch reached its clock limit or could not start.
    pub limit: u64,
    /// An instruction or literal word lies outside own SRAM and quiet
    /// memory, or the instruction's memory operand could not be formed.
    pub code: u64,
    /// A load or store to the core's own control registers.
    pub control: u64,
    /// A load or store to a device on the core's local bus.
    pub local_device: u64,
    /// A load or store that needs the shared bus or a board device.
    pub external: u64,
    /// An interrupt was recognisable or a delayed bank switch was pending.
    pub interrupt: u64,
}

impl BatchStopStats {
    pub(in crate::jag) fn count(&mut self, stop: top_jrisc::PlayStop) {
        use top_jrisc::PlayStop;
        let row = match stop {
            PlayStop::Limit => &mut self.limit,
            PlayStop::Code => &mut self.code,
            PlayStop::Control => &mut self.control,
            PlayStop::LocalDevice => &mut self.local_device,
            PlayStop::External => &mut self.external,
            PlayStop::Interrupt => &mut self.interrupt,
        };
        *row = row.saturating_add(1);
    }
}

/// Device edges of the Play schedule, each under the first cause that
/// applies in this order. Every edge runs one whole board step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EdgeStats {
    /// The video event was due: an HDB, half-line or PIT edge, or a clock
    /// of a span the Object Processor has to be stepped through.
    pub video: u64,
    /// A sound, port, cartridge, CD or reset deadline was due.
    pub peripheral: u64,
    /// An exact bus effect, a refresh, a bus release or a blitter deadline.
    pub bus: u64,
    /// A processor ended its budget before the next device deadline.
    pub actor: u64,
}

/// HDB passes left partly or wholly to the timed engine. Each pass counts once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OpFallbackStats {
    /// An existing OP token or shared bus reservation prevented handoff.
    pub bus_unavailable: u64,
    /// The next HDB could not be calculated from the current raster setup.
    pub no_hdb_budget: u64,
    /// The current phrase targeted a device requiring timed service.
    pub bus_target: u64,
    /// The available budget ran out before STOP or suspension.
    pub hdb_budget: u64,
}

/// Eligible system edges serviced through the timed CPU paths in Play.
/// These count calls, including a drain or poll that retires no instruction.
/// The two `*_edge` rows are not timed work. They count the instruction
/// groups that left a batch, each of which costs a whole device edge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CpuFallbackStats {
    /// 68000 work with an exact bus request, grant or receipt in flight.
    pub m68k_bus: u64,
    /// 68000 work seeking the development sideload's ready PC.
    pub m68k_sideload: u64,
    /// GPU edges that needed the exact pipeline or guest single-step.
    pub gpu_pipeline: u64,
    /// DSP edges that needed the exact pipeline or guest single-step.
    pub dsp_pipeline: u64,
    /// GPU instruction groups retired alone at a system edge by the Play
    /// interpreter: a sync point, or a clock of a span stepped per clock.
    pub gpu_edge: u64,
    /// DSP instruction groups retired alone at a system edge by the Play
    /// interpreter: a sync point, or a clock of a span stepped per clock.
    pub dsp_edge: u64,
}

#[derive(Default)]
pub(in crate::jag) struct PlayCounters {
    pub object_processor: OpFallbackStats,
    pub cpu: CpuFallbackStats,
    pub edges: EdgeStats,
    pub stops: BatchStopStats,
}

impl BlitterFallbackStats {
    fn row(&mut self, reason: BurstRefusal) -> Option<&mut BlitterFallbackCount> {
        match reason {
            BurstRefusal::CollisionStop => Some(&mut self.collision_stop),
            BurstRefusal::ZeroOuterCount => Some(&mut self.zero_outer_count),
            BurstRefusal::IterationLimit => Some(&mut self.iteration_limit),
            BurstRefusal::BusTarget { .. } => Some(&mut self.bus_target),
            BurstRefusal::NotRunning => None,
        }
    }
}

#[derive(Default)]
pub(in crate::jag) struct BlitterStats {
    pub totals: BlitterFallbackStats,
    pub cause: Option<BurstRefusal>,
}

impl BlitterStats {
    pub fn refused(&mut self, reason: BurstRefusal) {
        if self.cause.is_none()
            && let Some(row) = self.totals.row(reason)
        {
            row.commands = row.commands.saturating_add(1);
            self.cause = Some(reason);
        }
    }

    pub fn charge(&mut self, ticks: u64) {
        if let Some(reason) = self.cause
            && let Some(row) = self.totals.row(reason)
        {
            row.system_ticks = row.system_ticks.saturating_add(ticks);
        }
    }
}
