// SPDX-License-Identifier: MPL-2.0
//! Retained Jaguar instruction costs and shared-bus occupancy.
//!
//! The profiler charges reference ticks from issue through retirement. JRISC
//! instructions can overlap. Bus load assigns waits and transfer counts to
//! the grant's field, while ownership is clipped to each field's time range.

use alloc::{
    collections::{BTreeMap, VecDeque},
    vec::Vec,
};
use core::cmp::Reverse;
use top_core::{
    ProbeEvent,
    jag::{
        BusOccupancy, MasterOccupancy,
        debug::{self, DebugEvent},
    },
};
use top_host_api::{
    JagBusEntry, JagBusLoad, JagLoadView, MAX_PROFILE_PCS, ProfileAddress, ProfileCost, ProfileCpu,
    ProfileLoss, ProfilePc, ProfilerView, Time,
};

use super::bus_debug::Timeline;
use super::stops::{risc_master, source};

const CPUS: [u8; 3] = [debug::CPU, debug::GPU, debug::DSP];

#[derive(Default)]
struct CpuProfile {
    starts: VecDeque<(u32, u64)>,
    pcs: BTreeMap<u32, ProfileCost>,
    total: ProfileCost,
    resets: u64,
    loss: ProfileLoss,
}

impl CpuProfile {
    fn start(&mut self, pc: u32, at: u64) {
        // This exceeds the number of simultaneous JRISC result and memory
        // slots. A guest can also cancel pending MOVEI by writing the PC port.
        const MAX_STARTS: usize = 16;
        if self.starts.len() == MAX_STARTS {
            self.starts.pop_front();
            self.loss.abandoned_starts = self.loss.abandoned_starts.saturating_add(1);
        }
        self.starts.push_back((pc, at));
    }

    fn retire(&mut self, pc: Option<u32>, end: u64) {
        let start = match pc {
            Some(pc) => self
                .starts
                .iter()
                .position(|&(pending, _)| pending == pc)
                .and_then(|index| self.starts.remove(index)),
            None => self.starts.pop_front(),
        };
        let Some((pc, start)) = start else {
            self.loss.unpaired_boundaries = self.loss.unpaired_boundaries.saturating_add(1);
            return;
        };
        let ticks = end.saturating_sub(start);
        add(&mut self.total, ticks);
        if self.pcs.len() < MAX_PROFILE_PCS {
            add(self.pcs.entry(pc).or_default(), ticks);
        } else if let Some(row) = self.pcs.get_mut(&pc) {
            add(row, ticks);
        } else {
            add(&mut self.loss.omitted_pcs, ticks);
        }
    }

    fn reset(&mut self) {
        self.resets = self.resets.saturating_add(1);
        self.loss.abandoned_starts = self
            .loss
            .abandoned_starts
            .saturating_add(self.starts.len() as u64);
        self.starts.clear();
    }

    fn view(&self) -> ProfileCpu {
        let mut pcs: Vec<_> = self
            .pcs
            .iter()
            .map(|(&pc, &cost)| ProfilePc {
                address: ProfileAddress {
                    context: None,
                    pc,
                    bank: None,
                },
                cost,
            })
            .collect();
        pcs.sort_unstable_by_key(|row| {
            (
                Reverse(row.cost.ticks),
                Reverse(row.cost.executions),
                row.address,
            )
        });
        ProfileCpu {
            total: self.total,
            pcs,
            resets: self.resets,
            loss: self.loss.clone(),
            ..ProfileCpu::default()
        }
    }
}

fn add(cost: &mut ProfileCost, ticks: u64) {
    cost.executions = cost.executions.saturating_add(1);
    cost.ticks = cost.ticks.saturating_add(ticks);
}

pub(super) struct Profile {
    epoch: u64,
    through: Time,
    period: u64,
    cpus: [CpuProfile; CPUS.len()],
    cpu_end: Option<(u64, u64)>,
}

impl Profile {
    pub fn new(epoch: u64, through: Time, period: u64) -> Self {
        Self {
            epoch,
            through,
            period,
            cpus: Default::default(),
            cpu_end: None,
        }
    }

    pub fn restart(&mut self, epoch: u64, cut: Time) {
        *self = Self::new(epoch, cut, self.period);
    }

    pub fn event(&mut self, at: u64, event: DebugEvent) {
        self.finish_cpu(at);
        match event {
            DebugEvent::Reset => {
                self.cpu_end = None;
                self.cpus.iter_mut().for_each(CpuProfile::reset);
            }
            DebugEvent::Cpu(ProbeEvent::Insn { pc, at, .. }) => {
                self.cpus[usize::from(debug::CPU)].start(pc & 0xff_ffff, at);
            }
            DebugEvent::CpuBoundary {
                at,
                commit,
                handler: None,
            } => self.cpu_end = Some((at.max(commit.saturating_add(1)), at)),
            DebugEvent::RiscStart { variant, pc, .. } => {
                self.cpus[usize::from(risc_master(variant))].start(pc, at);
            }
            DebugEvent::RiscRetire { variant, pc, .. } => self.cpus
                [usize::from(risc_master(variant))]
            .retire(Some(pc), at.saturating_add(self.period)),
            _ => {}
        }
    }

    fn finish_cpu(&mut self, edge: u64) {
        if let Some((_, end)) = self.cpu_end.filter(|&(cut, _)| cut <= edge) {
            self.cpus[usize::from(debug::CPU)].retire(None, end);
            self.cpu_end = None;
        }
    }

    pub fn through(&mut self, cut: Time) {
        self.finish_cpu(cut.edge);
        self.through = cut;
    }

    pub fn view(&self) -> ProfilerView {
        ProfilerView {
            epoch: self.epoch,
            through: Some(self.through),
            cpus: CPUS
                .into_iter()
                .zip(&self.cpus)
                .map(|(master, cpu)| (source(master), cpu.view()))
                .collect(),
            ..ProfilerView::default()
        }
    }
}

pub(super) struct Load {
    current: BusOccupancy,
    pub last: Option<JagLoadView>,
    pub timeline: Option<Timeline>,
    coverage: u64,
    cursor: u64,
    owner: Option<u8>,
    release: u64,
    field_start: Option<u64>,
    field_end: Option<u64>,
}

impl Load {
    pub fn new(cut: Time, (owner, coverage): (Option<u8>, u64)) -> Self {
        Self {
            current: BusOccupancy::default(),
            last: None,
            timeline: None,
            coverage,
            cursor: cut.edge,
            owner,
            release: u64::MAX,
            field_start: None,
            field_end: None,
        }
    }

    pub fn with_timeline(mut self) -> Self {
        self.timeline = Some(Timeline::default());
        self
    }

    fn advance(&mut self, at: u64) {
        if self.field_start.is_some_and(|start| start >= self.coverage)
            && let Some(timeline) = &mut self.timeline
        {
            let split = self.release.clamp(self.cursor, at);
            timeline.span(self.cursor, split, self.owner);
            timeline.span(split, at, None);
        }
        if let Some(owner) = self.owner {
            let row = &mut self.current.masters[usize::from(owner)];
            row.busy = row
                .busy
                .saturating_add(at.min(self.release).saturating_sub(self.cursor));
            if at >= self.release {
                self.owner = None;
            }
        }
        self.cursor = at;
    }

    pub fn through(&mut self, edge: u64) {
        if let Some(end) = self.field_end.filter(|&end| end <= edge) {
            self.advance(end);
            if let Some(start) = self
                .field_start
                .take()
                .filter(|&start| start >= self.coverage)
            {
                let rows = self.current.masters.map(bus_load);
                if let Some(timeline) = &mut self.timeline {
                    timeline.complete(start, end, rows);
                }
                self.last = Some(JagLoadView {
                    start: Time::jag(start),
                    end: Time::jag(end),
                    m68k: rows[usize::from(debug::CPU)],
                    gpu: rows[usize::from(debug::GPU)],
                    dsp: rows[usize::from(debug::DSP)],
                    object_processor: rows[usize::from(debug::OP)],
                    blitter: rows[usize::from(debug::BLITTER)],
                });
            }
            self.current = BusOccupancy::default();
            self.field_end = None;
        }
        self.advance(edge);
    }

    pub fn event(&mut self, at: u64, event: DebugEvent) {
        match event {
            DebugEvent::Reset => {
                self.through(at);
                self.owner = None;
                self.release = u64::MAX;
                if let Some(timeline) = &mut self.timeline {
                    *timeline = Timeline::default();
                }
                self.coverage = at;
                self.current = BusOccupancy::default();
                self.field_start = None;
                self.field_end = None;
            }
            DebugEvent::FieldStart => {
                self.through(at);
                self.current = BusOccupancy::default();
                self.field_start = Some(at);
            }
            DebugEvent::FieldEnd { end } => {
                self.through(at);
                self.field_end = Some(end);
            }
            DebugEvent::BusGrant { master, request } => {
                self.through(at);
                self.owner = Some(master);
                self.release = u64::MAX;
                let row = &mut self.current.masters[usize::from(master)];
                row.transfers = row.transfers.saturating_add(1);
                row.wait = row.wait.saturating_add(at.saturating_sub(request));
            }
            DebugEvent::BusRelease { end } => {
                self.through(at);
                self.release = end;
            }
            DebugEvent::BusWaiting { mask }
                if self.timeline.as_ref().is_some_and(|t| t.waiting != mask) =>
            {
                self.through(at);
                if let Some(timeline) = &mut self.timeline {
                    timeline.waiting = mask;
                }
            }
            DebugEvent::BusPage { bank, row, address } if self.timeline.is_some() => {
                self.through(at);
                if self.field_start.is_some_and(|start| start >= self.coverage)
                    && let Some(timeline) = &mut self.timeline
                {
                    timeline.push(JagBusEntry::Page {
                        at,
                        bank,
                        row,
                        address,
                    });
                }
            }
            _ => {}
        }
    }
}

fn bus_load(row: MasterOccupancy) -> JagBusLoad {
    JagBusLoad {
        transfers: row.transfers,
        busy: row.busy,
        wait: row.wait,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_splits_a_grant_and_its_release_tail_at_the_exclusive_field_edge() {
        let mut load = Load::new(Time::jag(0), (None, 0));
        load.event(10, DebugEvent::FieldStart);
        load.event(
            15,
            DebugEvent::BusGrant {
                master: debug::DSP,
                request: 12,
            },
        );
        load.event(19, DebugEvent::FieldEnd { end: 20 });
        load.through(19);
        assert!(load.last.is_none());

        load.through(20);
        let first = load.last.unwrap();
        assert_eq!(first.start, Time::jag(10));
        assert_eq!(first.end, Time::jag(20));
        assert_eq!(
            first.dsp,
            JagBusLoad {
                transfers: 1,
                busy: 5,
                wait: 3
            }
        );

        load.event(20, DebugEvent::FieldStart);
        load.event(22, DebugEvent::BusRelease { end: 25 });
        load.event(29, DebugEvent::FieldEnd { end: 30 });
        load.through(30);
        assert_eq!(
            load.last.unwrap().dsp,
            JagBusLoad {
                transfers: 0,
                busy: 5,
                wait: 0
            }
        );
    }

    #[test]
    fn timeline_splits_ownership_at_refresh_release_and_field_cuts() {
        let mut load = Load::new(Time::jag(0), (None, 0)).with_timeline();
        load.event(10, DebugEvent::FieldStart);
        load.event(
            11,
            DebugEvent::BusWaiting {
                mask: 1 << debug::GPU,
            },
        );
        load.event(
            12,
            DebugEvent::BusGrant {
                master: debug::REFRESH,
                request: 12,
            },
        );
        load.event(12, DebugEvent::BusRelease { end: 18 });
        load.event(14, DebugEvent::FieldEnd { end: 15 });
        load.event(15, DebugEvent::FieldStart);
        load.event(
            18,
            DebugEvent::BusPage {
                bank: 0,
                row: 3,
                address: 0x1800,
            },
        );
        load.event(
            18,
            DebugEvent::BusGrant {
                master: debug::GPU,
                request: 11,
            },
        );
        load.event(18, DebugEvent::BusWaiting { mask: 0 });
        load.event(20, DebugEvent::BusRelease { end: 20 });
        load.event(23, DebugEvent::FieldEnd { end: 24 });
        load.through(24);
        let frame = load.timeline.unwrap().last.unwrap();
        assert_eq!((frame.start, frame.end), (15, 24));
        assert_eq!(frame.masters[usize::from(debug::REFRESH)].1.busy, 3);
        assert_eq!(frame.masters[usize::from(debug::GPU)].1.wait, 7);
        assert_eq!(
            frame.entries,
            [
                JagBusEntry::Span {
                    start: 15,
                    end: 18,
                    owner: Some(debug::REFRESH),
                    waiting: 1 << debug::GPU
                },
                JagBusEntry::Page {
                    at: 18,
                    bank: 0,
                    row: 3,
                    address: 0x1800
                },
                JagBusEntry::Span {
                    start: 18,
                    end: 20,
                    owner: Some(debug::GPU),
                    waiting: 0
                },
                JagBusEntry::Span {
                    start: 20,
                    end: 24,
                    owner: None,
                    waiting: 0
                },
            ]
        );
    }
}
