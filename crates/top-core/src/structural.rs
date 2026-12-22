// SPDX-License-Identifier: MPL-2.0
//! Diagnostic Play specialization. Never part of canonical state or ordinary Play.
use crate::{Exec, Execution, ProbeEvent, Silent, TableKind, exec::Pass};
use alloc::collections::{BTreeMap, BTreeSet};
use core::num::NonZeroU32;
mod boundary;
pub(crate) use boundary::ORIGINS;
pub(crate) use boundary::sh_access;
pub use boundary::{BoundaryCounts, BoundaryEvent};
mod cell;
pub use cell::{CellCensus, CellCounts, CellCycle};
mod lead;
pub use lead::LeadCensus;

/// Late stop causes, in addition to the prefix's minimum-deadline ties.
pub const STOP_MD_CART_POST: u64 = 1 << 16;
pub const STOP_MD_OTHER_POST: u64 = 1 << 17;
pub const STOP_MD_TIMING_CHANGE: u64 = 1 << 18;
pub const STOP_MD_MAP_CHANGE: u64 = 1 << 19;
pub const STOP_MD_RESET: u64 = 1 << 20;
pub const CERTIFICATE_STOP_CAUSES: [(u64, &str); 5] = [
    (STOP_MD_CART_POST, "MD cart post"),
    (STOP_MD_OTHER_POST, "MD other post"),
    (STOP_MD_TIMING_CHANGE, "MD timing change"),
    (STOP_MD_MAP_CHANGE, "MD map change"),
    (STOP_MD_RESET, "MD reset"),
];

/// Why the running SH returned to the scheduler. The current arbitrated
/// board has no periodic countdown. Bound carries the actual exclusive offer.
#[derive(Clone, Copy, Debug)]
pub enum PeerStop {
    /// A periodic check ended the cooperative SH turn.
    Countdown,
    Grid,
    Milestone,
    CatchUp,
    OutwardSelect,
    Dormant,
    Blocked,
    Bound(u64),
}

#[derive(Clone, Copy, Debug)]
pub enum Record {
    Boundary(BoundaryEvent, &'static str, &'static str, u64),
    CellCycle(CellCycle),
    PeerBoardDeadlines {
        grid: u64,
        device: u64,
    },
    PeerScan {
        device: u64,
    },
    PeerWindow {
        slot: usize,
        at: u64,
        now: u64,
        stop: PeerStop,
    },
    LeadHorizon(u64, u64, &'static str),
    LeadOwner([bool; 2]),
    LeadPost {
        slot: usize,
        seq: u32,
        target: &'static str,
    },
    FmWrite {
        master: u8,
        at: u64,
        owner: bool,
    },
    MdVideoAccess(u64),
    RasterRephase,
    VideoGainHold {
        master: u8,
        seq: u32,
    },
    LeadStart {
        slot: usize,
        at: u64,
        calendar: (u64, &'static str),
        decline: Option<&'static str>,
        receipt: Option<(u32, &'static str, bool)>,
    },
    LeadEnd {
        slot: usize,
        at: u64,
        now: u64,
        retired: u64,
        stop: Option<&'static str>,
        direct: Option<(u64, u64)>,
        resumed: Option<(u64, u64)>,
        blocked: bool,
    },
    Grant(u16),
    OuterStart(u64, bool),
    OuterEnd(bool),
    CpuTurn {
        slot: usize,
        pc: u32,
        retired: u64,
        eligible: bool,
    },
    InstanceQuery(&'static str, u8, [u64; 4]),
    Query(&'static str, [u64; 4]),
    Count(&'static str, u64),
    MdCensus {
        kind: &'static str,
        slot: u8,
        owner: u8,
        class: &'static str,
        phase: &'static str,
    },
    Window(&'static str, u64, u64),
}

#[derive(Default, Debug)]
pub struct Query {
    pub calls: u64,
    pub changes: u64,
    previous: Option<[u64; 4]>,
}

impl Query {
    /// Last raw answer for bounded diagnostic replay samples.
    #[must_use]
    pub const fn last_value(&self) -> Option<[u64; 4]> {
        self.previous
    }
}

#[derive(Default, Debug)]
pub struct Window {
    pub calls: u64,
    pub empty: u64,
    previous_work: u64,
    pub offered: BTreeMap<u64, u64>,
    pub returned: BTreeMap<u64, u64>,
}

/// Census kind, record slot, cycle owner, route class and phase.
pub type MdCensusKey = (&'static str, u8, u8, &'static str, &'static str);

/// One replay owns this sink. Query adjacency survives field boundaries.
#[derive(Default, Debug)]
pub struct Totals {
    pub cell: CellCensus,
    pub boundary: BoundaryCounts,
    peer_deadlines: Option<(u64, u64)>,
    peer_local_deadline: Option<u64>,
    previous_sh: Option<usize>,
    pub lead: LeadCensus,
    pub md_census: BTreeMap<MdCensusKey, u64>,
    gain_holds: BTreeSet<(u8, u32)>,
    outer: Option<(u64, bool)>,
    previous_boundary: Option<u64>,
    pub grant_targets: BTreeMap<u16, u64>,
    pub boundary_gaps: BTreeMap<u64, u64>,
    pub entry_pcs: [BTreeMap<u32, u64>; 2],
    pub silent_sequences: [BTreeMap<u64, u64>; 2],
    open_silent: [u64; 2],
    last_retired: [u64; 2],
    pub queries: BTreeMap<(&'static str, u8), Query>,
    pub counts: BTreeMap<&'static str, u64>,
    pub windows: BTreeMap<&'static str, Window>,
}

impl Totals {
    fn outer_end(&mut self, boundary: bool) {
        if let Some((at, marked)) = self.outer.take() {
            if marked || boundary {
                if let Some(previous) = self.previous_boundary.replace(at) {
                    *self.boundary_gaps.entry(at - previous).or_default() += 1;
                }
                *self.counts.entry("outer.marked_boundaries").or_default() += 1;
            }
        }
    }

    fn cpu_turn(&mut self, slot: usize, pc: u32, retired: u64, eligible: bool) {
        let origin = ORIGINS[slot + 3];
        *self
            .boundary
            .entry((BoundaryEvent::Entry, origin, "cpu"))
            .or_default() += 1;
        *self
            .boundary
            .entry((BoundaryEvent::Retirement, origin, "cpu"))
            .or_default() += retired;
        self.last_retired[slot] = retired;
        *self.entry_pcs[slot].entry(pc).or_default() += retired;
        if eligible {
            self.open_silent[slot] += retired;
        } else if self.open_silent[slot] != 0 {
            let length = core::mem::take(&mut self.open_silent[slot]);
            *self.silent_sequences[slot].entry(length).or_default() += 1;
            *self
                .counts
                .entry(if slot == 0 {
                    "master.silent_retired"
                } else {
                    "slave.silent_retired"
                })
                .or_default() += length;
        }
    }

    /// The arbitrated profile reports the offered bound, without a cause tag.
    /// Matching it to the most recently sampled board and pair deadlines is
    /// best-effort: an equal edge can come from an older dispatch.
    fn peer_window(&mut self, slot: usize, at: u64, now: u64, stop: PeerStop) {
        let switched = self
            .previous_sh
            .replace(slot)
            .is_some_and(|last| last != slot);
        *self.counts.entry("peer.switches").or_default() += u64::from(switched);
        let origin = ORIGINS[slot + 3];
        let peer = ORIGINS[(slot ^ 1) + 3];
        if switched {
            *self
                .boundary
                .entry((BoundaryEvent::Switch, peer, origin))
                .or_default() += 1;
        }
        let event = match stop {
            PeerStop::Countdown => Some((BoundaryEvent::PeriodicCheck, peer)),
            PeerStop::OutwardSelect => Some((BoundaryEvent::OrdinaryExit, "board")),
            _ => None,
        };
        if let Some((kind, target)) = event {
            *self.boundary.entry((kind, origin, target)).or_default() += 1;
        }
        let (grid, device) = self.peer_deadlines.unwrap_or((u64::MAX, u64::MAX));
        let (cause, short_cause) = match stop {
            PeerStop::Grid => ("peer.end.grid", Some("peer.short.grid")),
            PeerStop::Milestone => ("peer.end.milestone", Some("peer.short.milestone")),
            PeerStop::CatchUp => ("peer.end.catch_up", None),
            PeerStop::Countdown => ("peer.end.countdown", None),
            PeerStop::OutwardSelect => ("peer.end.outward", Some("peer.short.outward")),
            PeerStop::Dormant => ("peer.end.dormant", None),
            PeerStop::Blocked => ("peer.end.blocked", None),
            PeerStop::Bound(edge) if edge == grid => ("peer.end.grid", Some("peer.short.grid")),
            PeerStop::Bound(edge) if edge == device || self.peer_local_deadline == Some(edge) => {
                ("peer.end.milestone", Some("peer.short.milestone"))
            }
            PeerStop::Bound(_) => ("peer.end.other_bound", None),
        };
        *self.counts.entry(cause).or_default() += 1;
        if let Some(key) = short_cause
            && now.saturating_sub(at) < 10 * u64::from(top_time::SH2_TICKS)
        {
            *self.counts.entry(key).or_default() += 1;
        }
    }

    fn window(&mut self, name: &'static str, offered: u64, returned: u64) {
        let w = self.windows.entry(name).or_default();
        w.calls += 1;
        let work = self
            .counts
            .get(match name {
                "md" => "md.useful_master_entries",
                "master.turn" => "master.retired",
                "slave.turn" => "slave.retired",
                _ => "pair.selections",
            })
            .copied()
            .unwrap_or(0);
        w.empty += u64::from(match name {
            "master.turn" => self.last_retired[0] == 0,
            "slave.turn" => self.last_retired[1] == 0,
            _ => work == w.previous_work,
        });
        w.previous_work = work;
        *w.offered.entry(offered).or_default() += 1;
        *w.returned.entry(returned).or_default() += 1;
    }

    pub fn record(&mut self, record: Record) {
        match record {
            Record::Boundary(event, origin, target, units) => {
                *self.boundary.entry((event, origin, target)).or_default() += units;
            }
            Record::PeerBoardDeadlines { grid, device } => {
                self.peer_deadlines = Some((grid, device));
                self.peer_local_deadline = None;
            }
            Record::PeerScan { device } => {
                self.peer_local_deadline = Some(device);
                *self.counts.entry("peer.checks").or_default() += 1;
            }
            Record::PeerWindow {
                slot,
                at,
                now,
                stop,
            } => self.peer_window(slot, at, now, stop),
            Record::CellCycle(cycle) => self.cell.record(cycle),
            Record::VideoGainHold { master, seq } => {
                if self.gain_holds.insert((master, seq)) {
                    *self
                        .counts
                        .entry(if master < 3 {
                            "video.gain_holds.md"
                        } else {
                            "video.gain_holds.sh"
                        })
                        .or_default() += 1;
                }
            }
            Record::LeadHorizon(..)
            | Record::LeadOwner(..)
            | Record::LeadPost { .. }
            | Record::FmWrite { .. }
            | Record::MdVideoAccess(..)
            | Record::RasterRephase
            | Record::LeadStart { .. }
            | Record::LeadEnd { .. } => self.lead.record(record),
            Record::Grant(target) => {
                *self.grant_targets.entry(target).or_default() += 1;
            }
            Record::OuterStart(at, boundary) => self.outer = Some((at, boundary)),
            Record::OuterEnd(boundary) => {
                self.outer_end(boundary);
            }
            Record::CpuTurn {
                slot,
                pc,
                retired,
                eligible,
            } => {
                self.cpu_turn(slot, pc, retired, eligible);
            }
            Record::Query(name, answer) => {
                self.record(Record::InstanceQuery(name, u8::MAX, answer));
            }
            Record::InstanceQuery(name, instance, answer) => {
                let q = self.queries.entry((name, instance)).or_default();
                q.calls += 1;
                q.changes += u64::from(q.previous.is_some_and(|p| p != answer));
                q.previous = Some(answer);
            }
            Record::MdCensus {
                kind,
                slot,
                owner,
                class,
                phase,
            } => {
                *self
                    .md_census
                    .entry((kind, slot, owner, class, phase))
                    .or_default() += 1;
            }
            Record::Count(name, n) => {
                *self.counts.entry(name).or_default() += n;
                if n != 0
                    && matches!(
                        name,
                        "md.posts"
                            | "x.outward_posts"
                            | "sh.register_effects"
                            | "md.timing_changes"
                    )
                {
                    if let Some((_, marked)) = &mut self.outer {
                        *marked = true;
                    }
                }
            }
            Record::Window(name, offered, returned) => self.window(name, offered, returned),
        }
    }
}

/// Records the answers of nested bound queries.
pub(crate) struct QueryHook<'a, 'b, X: Exec> {
    exec: &'a Execution<'b, X>,
    instance: u8,
}
impl<X: Exec> Copy for QueryHook<'_, '_, X> {}
impl<X: Exec> Clone for QueryHook<'_, '_, X> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<X: Exec> top_bus::diagnostic::Queries for QueryHook<'_, '_, X> {
    fn answer(self, name: &'static str, answer: [u64; 4]) {
        if X::STRUCTURAL {
            self.exec
                .policy()
                .structural(Record::InstanceQuery(name, self.instance, answer));
        }
    }
}

impl<X: Exec> Execution<'_, X> {
    pub(crate) fn query_hook(&self, instance: u8) -> QueryHook<'_, '_, X> {
        QueryHook {
            exec: self,
            instance,
        }
    }
    pub(crate) fn structural(&self, record: Record) {
        if X::STRUCTURAL && self.pass() == Pass::Run {
            self.policy().structural(record);
        }
    }
}

/// Interior mutability lets pure query sites record their already-computed
/// answer without changing query signatures or making a second query.
#[derive(Default, Debug)]
pub struct CountedPlay(pub core::cell::RefCell<Totals>);

impl Exec for CountedPlay {
    fn calendar_policy_id(&self) -> Option<core::any::TypeId> {
        Some(core::any::TypeId::of::<Self>())
    }
    type Obs = Silent;
    const STEPPED: bool = false;
    const STRUCTURAL: bool = true;
    fn structural(&self, record: Record) {
        self.0.borrow_mut().record(record);
    }
    fn observer(&mut self) -> Option<&mut Silent> {
        None
    }
    fn table_kind(&self) -> TableKind {
        TableKind::Fast
    }
    fn steps(&self) -> NonZeroU32 {
        NonZeroU32::MAX
    }
    fn stopping(&self) -> bool {
        false
    }
    fn resumed(&self, _: &ProbeEvent) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checks_switches_and_shortened_windows_have_separate_denominators() {
        let mut c = Totals::default();
        c.record(Record::PeerBoardDeadlines {
            grid: 350,
            device: 420,
        });
        c.record(Record::PeerScan { device: 350 });
        c.record(Record::PeerScan { device: 350 });
        // The first runner seeds adjacency. The grid wins the deadline tie.
        for (slot, at, now, stop) in [
            (0, 344, 350, PeerStop::Bound(350)),
            (0, 350, 420, PeerStop::Bound(420)),
            (1, 420, 421, PeerStop::OutwardSelect),
            (1, 421, 430, PeerStop::Bound(430)),
            (0, 430, 500, PeerStop::Countdown),
        ] {
            c.record(Record::PeerWindow {
                slot,
                at,
                now,
                stop,
            });
        }
        assert_eq!(c.counts["peer.checks"], 2);
        assert_eq!(c.counts["peer.switches"], 2);
        assert_eq!(c.counts["peer.short.grid"], 1);
        assert_eq!(c.counts["peer.short.outward"], 1);
        assert!(!c.counts.contains_key("peer.short.milestone"));
        for cause in [
            "peer.end.grid",
            "peer.end.milestone",
            "peer.end.outward",
            "peer.end.countdown",
            "peer.end.other_bound",
        ] {
            assert_eq!(c.counts[cause], 1, "{cause}");
        }
    }

    #[test]
    fn whole_answers_including_infinity_and_ties_preserve_adjacency() {
        let mut c = Totals::default();
        for a in [
            [u64::MAX, 0, 0, 0],
            [u64::MAX, 0, 0, 0],
            [7, 1, 0, 0],
            [7, 2, 0, 0],
        ] {
            c.record(Record::Query("q", a));
        }
        assert_eq!(
            (
                c.queries[&("q", u8::MAX)].calls,
                c.queries[&("q", u8::MAX)].changes
            ),
            (4, 2)
        );
        c.record(Record::Window("m", 7, 0));
        assert_eq!(c.windows["m"].returned[&0], 1);
    }
}
