// SPDX-License-Identifier: MPL-2.0
//! The Neo Geo family "Bus / IRQ" panel's data (T-NEO-DBG2): per-master wait
//! attribution, 68000 interrupt latencies, the 68000 to Z80 mailbox with its NMI and
//! reply, watchdog kicks, and the gap and drop counters that say how far to trust
//! the rest.
//!
//! # Overview
//!
//! Opt-in. The panel records nothing until [`Probe::set_neo_bus`] turns it on, and
//! turning it on moves a session from the play path to the observed path (the same
//! cost as a breakpoint). Records are host-only session metadata: never serialized, never
//! part of a savestate, a digest or the identity witness. Observation is read-only:
//! the same run with the panel on or off ends in the same state.
//!
//! One view type serves every board of the family. Times are ticks of the board's own
//! grid (the [`Time`] carries the domain). A board names itself through
//! [`NeoBusProfile`], which is how the Neo Geo CD (a DMA hold and a sound-bus
//! request) and the cartridge boards (neither, and a different interrupt wiring)
//! share the panel.
//!
//! # Records
//!
//! - **Waits** ([`NeoWait`]): a master's cycle that did not start when it asked.
//!   `wait_ticks == grant_edge - request_edge`. The 68000's waits are cycles parked by the
//!   program DMA's bus hold. The Z80's wait is the interval the 68000 held its bus.
//!   The cause is part of the record, so totals split by it.
//! - **Interrupts** ([`NeoIrq`]): one record per interval the 68000's interrupt level
//!   pins stayed at one non-zero level. Latency runs from the pins moving to the
//!   interrupt-acknowledge cycle. A record ends [`NeoIrqOutcome::Accepted`] when the
//!   68000 acknowledged that level, [`NeoIrqOutcome::Withdrawn`] when the level fell
//!   without an acknowledge (a software acknowledge or a mask write cleared the
//!   request first) and [`NeoIrqOutcome::Preempted`] when a higher level replaced it. The
//!   CPU's mask is not sampled (see the board's module header), so a long latency can be
//!   masked time. `sources` names the requests pending behind the level.
//! - **Mailbox** ([`NeoMailbox`]): a command written, read or dropped, a reply
//!   written or read, and the Z80's NMI gate. A command is *dropped* when the 68000
//!   writes a second one before the Z80 read the first. A reply is dropped likewise.
//!   Delays are write to read, in board ticks. A command's delay can be zero: at one tick the
//!   68000's write is ordered before the Z80's read, which sees it. A reply's cannot, because
//!   the 68000's read at the tick of the Z80's write does not see it.
//! - **Watchdog** ([`NeoWatchdog`]): kicks with the interval since the previous one,
//!   arming and the expiry that reset the board.
//!
//! # Gaps and drops
//!
//! - `gaps`: how many times continuity was lost since the last clear: an unobserved
//!   stretch (play between two observed runs), a load, a rewind or a reset of the
//!   panel. A pending interrupt, an unread command or a kick interval that spans a gap
//!   cannot be reconstructed, so the record that would have used it reports `None`.
//! - `dropped_*`: records evicted by the ring bound ([`MAX_NEO_BUS_RECORDS`]).
//!   Totals keep counting after an eviction.
//! - `commands_dropped` and `replies_dropped` in [`NeoBusTotals`]: mailbox overwrites.
//!
//! # Cartridge board
//!
//! `System<NeoGeo>` plugs in through the same view: it reports its own
//! [`NeoBusProfile`], and its run loop emits the `NeoBusEvent` facts of `top-bus`. See the
//! board module header for what the cartridge side needs.

use alloc::vec::Vec;

use crate::{SourceId, Time};

/// Hard bound on each retained record ring.
pub const MAX_NEO_BUS_RECORDS: usize = 256;

/// Why a master waited.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NeoWaitCause {
    /// The 68000 had a cycle parked while the program DMA held the main bus.
    DmaHold,
    /// The Z80 was held while the 68000 owned the sound bus.
    SoundBusHold,
}

/// One attributed wait, oldest first in [`NeoBusView::waits`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NeoWait {
    pub seq: u64,
    /// The waiting master: the 68000 or the Z80 source of the session.
    pub source: SourceId,
    pub cause: NeoWaitCause,
    /// `grant_edge - request_edge`.
    pub wait_ticks: u64,
    pub request_edge: u64,
    pub grant_edge: u64,
    /// The edge the wait was attributed at (its grant).
    pub at: Time,
}

/// How an interrupt interval ended.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NeoIrqOutcome {
    /// The 68000 acknowledged the level.
    Accepted,
    /// The level fell before the 68000 acknowledged it.
    Withdrawn,
    /// A higher level replaced it before the 68000 acknowledged it.
    Preempted,
}

/// One interval of the 68000's interrupt pins at a non-zero level.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NeoIrq {
    pub seq: u64,
    pub level: u8,
    /// The `top_bus::neo_irq` bits pending when the pins moved to `level`.
    pub sources: u8,
    pub asserted_at: Time,
    pub ended_at: Time,
    /// `ended_at - asserted_at`.
    pub latency_ticks: u64,
    pub outcome: NeoIrqOutcome,
    /// The vector the board supplied, for an accepted interrupt.
    pub vector: Option<u8>,
}

/// An interrupt level still presented to the 68000 at the cut.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NeoPendingIrq {
    pub level: u8,
    pub sources: u8,
    pub asserted_at: Time,
}

/// What crossed the mailbox.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NeoMailboxKind {
    /// The 68000 wrote a command. `nmi` is whether a Z80 NMI was raised and
    /// `dropped` whether it replaced a command the Z80 had not read.
    CommandPosted { value: u8, nmi: bool, dropped: bool },
    /// The Z80 read the command. `delay_ticks` is write to read, when the write was
    /// observed.
    CommandRead { value: u8, delay_ticks: Option<u64> },
    /// The Z80 wrote a reply. `dropped` is whether it replaced an unread one.
    ReplyPosted { value: u8, dropped: bool },
    /// The 68000 read the reply. `delay_ticks` is write to read, when observed.
    ReplyRead { value: u8, delay_ticks: Option<u64> },
    /// The Z80 enabled or disabled the command NMI.
    NmiGate { enabled: bool },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NeoMailbox {
    pub seq: u64,
    pub at: Time,
    pub kind: NeoMailboxKind,
}

/// What the watchdog did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NeoWatchdogKind {
    /// The 68000 kicked it. `gap_ticks` is the time since the previous kick or arming.
    Kick {
        gap_ticks: Option<u64>,
    },
    Armed,
    Disarmed,
    /// It expired and reset the board.
    Reset,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NeoWatchdog {
    pub seq: u64,
    pub at: Time,
    pub kind: NeoWatchdogKind,
}

/// Waits of one master, split by cause.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NeoMasterWaits {
    pub dma_hold_ticks: u64,
    pub sound_bus_hold_ticks: u64,
    pub waits: u64,
}

impl NeoMasterWaits {
    #[must_use]
    pub const fn total_ticks(&self) -> u64 {
        self.dma_hold_ticks
            .saturating_add(self.sound_bus_hold_ticks)
    }

    pub fn add(&mut self, cause: NeoWaitCause, ticks: u64) {
        self.waits = self.waits.saturating_add(1);
        let slot = match cause {
            NeoWaitCause::DmaHold => &mut self.dma_hold_ticks,
            NeoWaitCause::SoundBusHold => &mut self.sound_bus_hold_ticks,
        };
        *slot = slot.saturating_add(ticks);
    }
}

/// Cumulative totals since the last clear. They survive ring eviction.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NeoBusTotals {
    pub m68k: NeoMasterWaits,
    pub z80: NeoMasterWaits,
    pub irqs_asserted: u64,
    pub irqs_accepted: u64,
    pub irqs_withdrawn: u64,
    pub irqs_preempted: u64,
    /// Interrupt-acknowledge cycles with no matching pending interval, or with no
    /// request pending at that level at all (a bus error on the board).
    pub irq_accepts_unmatched: u64,
    pub commands_posted: u64,
    pub commands_read: u64,
    pub commands_dropped: u64,
    /// Z80 reads of the command latch that found nothing new.
    pub command_polls: u64,
    pub nmis_raised: u64,
    pub replies_posted: u64,
    pub replies_read: u64,
    pub replies_dropped: u64,
    /// 68000 reads of the reply latch that found nothing new.
    pub reply_polls: u64,
    pub watchdog_kicks: u64,
    pub watchdog_resets: u64,
    pub host_resets: u64,
    /// The longest interval between two observed kicks.
    pub longest_kick_gap_ticks: u64,
}

/// A board's side of the panel: what it has, and its watchdog.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NeoBusProfile {
    /// The board's name in the panel.
    pub board: &'static str,
    /// Ticks of the board's grid in the watchdog period, or 0 when it has none.
    pub watchdog_period_ticks: u64,
    /// The board has a program DMA that holds the 68000's bus.
    pub dma_hold: bool,
    /// The 68000 can take the Z80's bus.
    pub sound_bus_request: bool,
}

/// The live state at the cut.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct NeoBusSnapshot {
    /// The level the 68000's pins present, when non-zero.
    pub pending_irq: Option<NeoPendingIrq>,
    /// The Z80's bus is held by the 68000.
    pub sound_bus_held: bool,
    pub sound_bus_held_since: Option<Time>,
    /// The command the Z80 has not read, and when it was written.
    pub unread_command: Option<(u8, Time)>,
    /// The reply the 68000 has not read, and when it was written.
    pub unread_reply: Option<(u8, Time)>,
    pub nmi_enabled: Option<bool>,
    pub watchdog_armed: Option<bool>,
    pub last_kick: Option<Time>,
}

/// Owned snapshot of the opt-in Neo family bus and interrupt telemetry.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct NeoBusView {
    pub enabled: bool,
    pub profile: Option<NeoBusProfile>,
    pub totals: NeoBusTotals,
    pub snapshot: NeoBusSnapshot,
    pub waits: Vec<NeoWait>,
    pub irqs: Vec<NeoIrq>,
    pub mailbox: Vec<NeoMailbox>,
    pub watchdog: Vec<NeoWatchdog>,
    /// Continuity losses since the last clear (see the module header).
    pub gaps: u64,
    pub dropped_waits: u64,
    pub dropped_irqs: u64,
    pub dropped_mailbox: u64,
    pub dropped_watchdog: u64,
    /// Monotonic discontinuity epoch (clear, load, reset, rewind, integrity).
    pub epoch: u64,
}

/// The names of the requests in a `top_bus::neo_irq` mask, lowest bit first.
#[must_use]
pub fn neo_irq_names(sources: u8) -> Vec<&'static str> {
    use top_bus::neo_irq::{COMMUNICATION, DECODER, POWER_ON, TIMER, VBLANK};
    [
        (VBLANK, "VBlank"),
        (TIMER, "Raster timer"),
        (POWER_ON, "Power-on"),
        (COMMUNICATION, "CD communication"),
        (DECODER, "CD decoder"),
    ]
    .into_iter()
    .filter_map(|(bit, name)| (sources & bit != 0).then_some(name))
    .collect()
}
