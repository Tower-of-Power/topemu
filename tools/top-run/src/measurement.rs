// SPDX-License-Identifier: MPL-2.0
use std::{
    collections::BTreeMap,
    io::{self, Write},
    num::NonZeroU32,
};

use serde::Serialize;
use serde_json::json;
use top_core::{
    Exec, ProbeEvent, S32x, Silent, System, TableKind, Time,
    measurement::{Bound, FrameBoundary, Mark, Measurement},
};

#[derive(Default)]
struct Capture {
    events: Vec<Measurement>,
    changes: Option<Bound>,
    frame: Option<FrameBoundary>,
}

impl Exec for Capture {
    fn calendar_policy_id(&self) -> Option<core::any::TypeId> {
        Some(core::any::TypeId::of::<Self>())
    }
    type Obs = Silent;
    const MEASURE: bool = true;
    const STEPPED: bool = false;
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
    fn measurement_frame(&mut self, frame: FrameBoundary) {
        self.frame = Some(frame);
    }
    fn measurement(&mut self, mut event: Measurement) {
        match &mut event.mark {
            Mark::MChanges(bound) => {
                self.changes = Some(*bound);
                return;
            }
            Mark::M(bound) => {
                if let Some(changes) = self.changes {
                    bound.include(changes.edge.max(event.edge), changes.causes);
                }
            }
            _ => {}
        }
        self.events.push(event);
    }
}

const KINDS: [&str; 4] = ["68000", "local_z80", "banked_z80", "vdp_dma"];

#[derive(Clone, Copy, Serialize)]
struct Origin {
    edge: u64,
    kind: &'static str,
    master: u8,
    ordinal: u64,
    frame: usize,
}

#[derive(Default, Serialize)]
struct Histogram {
    starts: u64,
    intervals: BTreeMap<u64, u64>,
    /// `[[length, work], frequency]` for each completed start-to-start
    /// interval: everything both islands did from the start's edge up to
    /// the next start, meetings included.
    #[serde(serialize_with = "bins")]
    interval_work: BTreeMap<(u64, Work), u64>,
    windows: BTreeMap<u64, u64>,
    limits: BTreeMap<String, u64>,
    /// Segments ended by a due floor, by island and tied cause mask.
    bound_causes: BTreeMap<String, u64>,
    #[serde(serialize_with = "bins")]
    paired_work: BTreeMap<Work, u64>,
}

fn bins<K: Serialize, S: serde::Serializer>(
    bins: &BTreeMap<K, u64>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(bins.iter())
}

#[derive(Clone, Copy, Debug, Default, Serialize, Eq, PartialEq, Ord, PartialOrd)]
struct Work {
    steps: [u64; 7],
    entries: [u64; 2],
    sh_retired: [u64; 2],
    vdp_dots: u64,
    fm_samples: u64,
    external_cycles: [u64; 7],
}

#[derive(Serialize)]
struct Window {
    origin: Option<Origin>,
    segment: u64,
    start: u64,
    end: u64,
    m: Option<u64>,
    x: Option<u64>,
    outward_min: Option<u64>,
    m_causes: u16,
    x_causes: u16,
    limits: Vec<String>,
    certified: bool,
    work: Work,
}

#[derive(Default, Serialize)]
struct Group {
    edge: u64,
    zero_window: bool,
    local_z80_start: bool,
    zero_m_causes: u16,
    zero_x_causes: u16,
    work: Work,
    logical_joins: u64,
    joins_without_local_z80: u64,
    waits: Vec<u8>,
    dormant: Vec<u8>,
    wakes: Vec<u8>,
    replies: Vec<u8>,
}

#[derive(Serialize)]
struct Start {
    origin: Origin,
    resource: String,
    release: Option<u64>,
    m: Option<u64>,
    x: Option<u64>,
    outward_min: Option<u64>,
    m_causes: u16,
    x_causes: u16,
    closes: Option<Origin>,
    interval: Option<u64>,
}

#[derive(Serialize)]
struct Frame {
    #[serde(flatten)]
    totals: Totals,
    starts: Vec<Start>,
    windows: Vec<Window>,
    groups: Vec<Group>,
}

/// The frame record without its raw segments. `--measure-summary` writes
/// only this part.
#[derive(Serialize)]
struct Totals {
    index: usize,
    start: u64,
    end: u64,
    complete: bool,
    state_hash: String,
    md_starts: u64,
    segments: u64,
    zero_window_groups: u64,
    logical_joins: u64,
    joins_without_local_z80: u64,
    window_work: Work,
    group_work: Work,
}

#[derive(Clone, Copy)]
struct Grant {
    master: u8,
    banked: bool,
    resource: top_core::Resource,
    release: Option<u64>,
    bounds: [Bound; 2],
}

impl Work {
    fn add(&mut self, other: Self) {
        for i in 0..7 {
            self.steps[i] += other.steps[i];
            self.external_cycles[i] += other.external_cycles[i];
        }
        for i in 0..2 {
            self.sh_retired[i] += other.sh_retired[i];
            self.entries[i] += other.entries[i];
        }
        self.vdp_dots += other.vdp_dots;
        self.fm_samples += other.fm_samples;
    }
}

impl Group {
    fn changed(&self) -> bool {
        !self.waits.is_empty() || !self.dormant.is_empty() || !self.wakes.is_empty()
    }
}

// Merge simultaneous observations before pricing the meeting. In particular,
// a local Z80 start tied with a peer deadline cannot remove that join.
struct Instant {
    bounds: [Bound; 2],
    /// Tied causes of each island's floor that falls due at this edge.
    due: [u16; 2],
    /// A batched entry reached a bus start before its published floor.
    discovered: Option<Bound>,
    limits: Vec<String>,
    grants: Vec<Grant>,
    group: Group,
    work: Work,
    meeting: bool,
    /// Something other than a sound-bus Z80 start needs this meeting.
    other_reason: bool,
}

const DISCOVERED: &str = "m_discovered";

/// What a sound-bus Z80 cycle contributes to M's floor: its own frontier and
/// its own effect. Any other tied cause keeps the meeting.
const LOCAL_Z80: u16 = 1 << top_core::MasterSlot::Z80 as u8 | Bound::EFFECT;

impl Instant {
    fn new(edge: u64, bounds: [Bound; 2]) -> Self {
        let mut instant = Self {
            bounds,
            due: [0; 2],
            discovered: None,
            limits: Vec::new(),
            grants: Vec::new(),
            group: Group {
                edge,
                ..Group::default()
            },
            work: Work::default(),
            meeting: false,
            other_reason: false,
        };
        for (island, bound) in bounds.into_iter().enumerate() {
            if bound.edge == edge {
                instant.due(island, bound.causes);
            }
        }
        instant
    }

    /// The island's floor is this edge, whether it was published earlier,
    /// queried here, or found by the start itself. The phase group at this
    /// edge runs with both islands stopped.
    fn due(&mut self, island: usize, causes: u16) {
        self.due_as(["m_bound", "x_bound"][island], island, causes);
    }

    fn due_as(&mut self, label: &str, island: usize, causes: u16) {
        if !self.limits.iter().any(|s| s == label) {
            self.limits.push(label.to_owned());
        }
        self.due[island] |= causes;
        self.group.zero_window = true;
        self.meeting = true;
        self.other_reason |= island == 1 || causes & !LOCAL_Z80 != 0;
    }

    fn record(&mut self, before: Bound, mark: Mark) {
        match mark {
            Mark::MChanges(_) => unreachable!("combined at capture"),
            Mark::M(bound) | Mark::X(bound) => {
                let x = matches!(mark, Mark::X(_));
                self.bounds[usize::from(x)] = bound;
                if bound.edge <= self.group.edge {
                    self.due(usize::from(x), bound.causes);
                }
            }
            Mark::Start {
                master,
                banked,
                resource,
                end,
            } => {
                // The floor in force was later than this start. The entry
                // that published it had already run the master to this
                // edge, so nothing promised the segment that ends here.
                if before.edge > self.group.edge {
                    let causes = 1 << master;
                    self.discovered
                        .get_or_insert(Bound {
                            edge: self.group.edge,
                            causes: 0,
                        })
                        .causes |= causes;
                    self.due_as(DISCOVERED, 0, causes);
                }
                self.grants.push(Grant {
                    master,
                    banked,
                    resource,
                    release: end,
                    bounds: self.bounds,
                });
                let local = master == 1 && !banked && resource == top_core::Resource::Sound;
                self.group.local_z80_start |= local;
                self.other_reason |= !local;
                self.limits.push(format!("start_{resource:?}_{master}"));
                self.work.external_cycles[usize::from(master)] += 1;
                self.meeting = true;
            }
            Mark::Retired { master, count } => {
                self.work.sh_retired[usize::from(master - 3)] += count;
            }
            Mark::Entry { x } => self.work.entries[usize::from(x)] += 1,
            Mark::Step(i) => self.work.steps[usize::from(i)] += 1,
            Mark::External(i) => self.work.external_cycles[usize::from(i)] += 1,
            Mark::Dots { .. } => self.work.vdp_dots += 1,
            Mark::Fm { .. } => self.work.fm_samples += 1,
            Mark::Wait(i) => self.group.waits.push(i),
            Mark::Dormant(i) => self.group.dormant.push(i),
            Mark::Wake(i) => self.group.wakes.push(i),
            Mark::Reply(i) => self.group.replies.push(i),
            Mark::Device | Mark::Host => {
                self.limits.push(format!("{mark:?}"));
                self.other_reason = true;
                self.meeting = true;
            }
        }
    }

    fn finish(&mut self, previous: [Bound; 2]) {
        if !self.group.replies.is_empty() {
            self.limits.push("reply".into());
            self.meeting = true;
            self.other_reason = true;
        }
        if self.group.changed() {
            self.limits.push("master_state".into());
        }
        if self.limits.is_empty() && self.bounds != previous {
            self.limits.push("bound_update".into());
        }
        [self.group.zero_m_causes, self.group.zero_x_causes] = self.due;
        self.group.logical_joins = u64::from(self.meeting) + self.group.replies.len() as u64;
        if !self.group.local_z80_start || self.other_reason {
            self.group.joins_without_local_z80 = self.group.logical_joins;
        }
        // Work at a meeting belongs to the meeting, however the serial
        // scheduler happened to batch its entries around this edge.
        if self.meeting {
            self.group.work = std::mem::take(&mut self.work);
        }
    }
}

struct Report {
    bounds: [Bound; 2],
    origin: Option<Origin>,
    /// Everything both islands did since the open start.
    interval: Work,
    segment: u64,
    ordinals: [u64; 3],
    histograms: Vec<BTreeMap<&'static str, Histogram>>,
}

fn finite(edge: u64) -> Option<u64> {
    (edge != u64::MAX).then_some(edge)
}

impl Report {
    fn new() -> Self {
        Self {
            bounds: [Bound::UNBOUNDED; 2],
            origin: None,
            interval: Work::default(),
            segment: 0,
            ordinals: [0; 3],
            histograms: Vec::new(),
        }
    }

    fn window(
        &mut self,
        frame: usize,
        start: u64,
        end: u64,
        limits: Vec<String>,
        due: [u16; 2],
        work: Work,
    ) -> Window {
        let [m, x] = self.bounds;
        self.interval.add(work);
        let window = Window {
            origin: self.origin,
            segment: self.segment,
            start,
            end,
            certified: end <= m.edge.min(x.edge) && !limits.iter().any(|s| s == DISCOVERED),
            m: finite(m.edge),
            x: finite(x.edge),
            outward_min: finite(m.edge.min(x.edge)),
            m_causes: m.causes,
            x_causes: x.causes,
            limits,
            work,
        };
        if let Some(origin) = self.origin {
            let hist = self.histograms[frame].get_mut(origin.kind).unwrap();
            *hist.windows.entry(end - start).or_default() += 1;
            *hist.paired_work.entry(work).or_default() += 1;
            for cause in &window.limits {
                *hist.limits.entry(cause.clone()).or_default() += 1;
            }
            for (island, causes) in ["m", "x"].into_iter().zip(due) {
                if causes != 0 {
                    *hist
                        .bound_causes
                        .entry(format!("{island}:{causes:#06x}"))
                        .or_default() += 1;
                }
            }
        }
        self.segment += 1;
        window
    }

    fn start(&mut self, edge: u64, frame: usize, grant: Grant) -> Start {
        let Grant {
            master,
            banked,
            resource,
            release,
            bounds: [m, x],
        } = grant;
        let previous = self.origin;
        // Work before the first start has no interval to belong to.
        let work = std::mem::take(&mut self.interval);
        if let Some(last) = previous {
            let hist = self.histograms[last.frame].get_mut(last.kind).unwrap();
            *hist.intervals.entry(edge - last.edge).or_default() += 1;
            *hist
                .interval_work
                .entry((edge - last.edge, work))
                .or_default() += 1;
        }
        let kind = KINDS[match master {
            0 => 0,
            1 if banked => 2,
            1 => 1,
            2 => 3,
            _ => unreachable!(),
        }];
        let ordinal = &mut self.ordinals[usize::from(master)];
        let origin = Origin {
            edge,
            kind,
            master,
            ordinal: *ordinal,
            frame,
        };
        *ordinal += 1;
        self.origin = Some(origin);
        self.segment = 0;
        self.histograms[frame].get_mut(kind).unwrap().starts += 1;
        Start {
            origin,
            m: finite(m.edge),
            x: finite(x.edge),
            outward_min: finite(m.edge.min(x.edge)),
            m_causes: m.causes,
            x_causes: x.causes,
            closes: previous,
            interval: previous.map(|last| edge - last.edge),
            resource: format!("{resource:?}"),
            release,
        }
    }

    /// The marks of one frame by guest edge, in the order they were
    /// published, with an entry for every floor that falls due inside it.
    fn edges(&self, events: Vec<Measurement>, start: u64, end: u64) -> BTreeMap<u64, Vec<Mark>> {
        let mut edges = BTreeMap::<u64, Vec<Mark>>::new();
        for event in events {
            let (count, period) = match event.mark {
                Mark::Dots { count, period } | Mark::Fm { count, period } => {
                    (count, u64::from(period))
                }
                _ => (1, 0),
            };
            for i in 0..count {
                let edge = event.edge + i * period;
                assert!((start..end).contains(&edge));
                edges.entry(edge).or_default().push(event.mark);
            }
            if let Mark::M(bound) | Mark::X(bound) = event.mark
                && (start..end).contains(&bound.edge)
            {
                edges.entry(bound.edge).or_default();
            }
        }
        for bound in self.bounds {
            if (start..end).contains(&bound.edge) {
                edges.entry(bound.edge).or_default();
            }
        }
        edges
    }

    fn frame(
        &mut self,
        events: Vec<Measurement>,
        start: u64,
        end: u64,
        hash: u64,
        complete: bool,
    ) -> Frame {
        let frame = self.histograms.len();
        self.histograms
            .push(KINDS.map(|kind| (kind, Histogram::default())).into());
        let edges = self.edges(events, start, end);
        let mut windows = Vec::new();
        let mut groups = Vec::new();
        let mut starts = Vec::new();
        let mut cursor = start;
        let mut work = Work::default();
        for (edge, marks) in edges {
            let mut instant = Instant::new(edge, self.bounds);
            for mark in marks {
                instant.record(self.bounds[0], mark);
            }
            instant.finish(self.bounds);
            // The segment that ends here was bounded by the start it reached.
            if let Some(bound) = instant.discovered {
                self.bounds[0] = bound;
            }
            if !instant.limits.is_empty() {
                if cursor < edge {
                    windows.push(self.window(
                        frame,
                        cursor,
                        edge,
                        instant.limits,
                        instant.due,
                        std::mem::take(&mut work),
                    ));
                }
                cursor = edge;
            }
            starts.extend(
                instant
                    .grants
                    .into_iter()
                    .map(|grant| self.start(edge, frame, grant)),
            );
            self.bounds = instant.bounds;
            // Half-open intervals: work at a start's edge is its own.
            self.interval.add(instant.group.work);
            if instant.meeting || instant.group.changed() {
                groups.push(instant.group);
            }
            work.add(instant.work);
        }
        if cursor < end {
            let mut limits = vec!["run_target".into()];
            let mut due = [0; 2];
            for (i, (bound, label)) in self.bounds.iter().zip(["m_bound", "x_bound"]).enumerate() {
                if bound.edge == end {
                    limits.push(label.into());
                    due[i] = bound.causes;
                }
            }
            windows.push(self.window(frame, cursor, end, limits, due, work));
        }
        let sum = |works: &mut dyn Iterator<Item = Work>| {
            let mut total = Work::default();
            for work in works {
                total.add(work);
            }
            total
        };
        Frame {
            totals: Totals {
                index: frame,
                start,
                end,
                complete,
                state_hash: format!("{hash:016x}"),
                md_starts: starts.len() as u64,
                segments: windows.len() as u64,
                zero_window_groups: groups.iter().map(|g| u64::from(g.zero_window)).sum(),
                logical_joins: groups.iter().map(|g| g.logical_joins).sum(),
                joins_without_local_z80: groups.iter().map(|g| g.joins_without_local_z80).sum(),
                window_work: sum(&mut windows.iter().map(|w| w.work)),
                group_work: sum(&mut groups.iter().map(|g| g.work)),
            },
            starts,
            windows,
            groups,
        }
    }
}

/// `summary` leaves out the raw starts, segments and groups of each frame.
/// The frame totals and the histograms are the same in both forms.
impl Report {
    /// Run to the next field cut, or to `ticks`, and fold what the core
    /// published into one frame.
    fn run_frame(
        &mut self,
        system: &mut System<S32x>,
        policy: &mut Capture,
        ticks: u64,
        recovery: &mut top_core::Slot<top_core::S32xMachine>,
        scratch: &mut top_core::Scratch<top_core::S32xMachine>,
        cache: &mut top_core::HashCache,
    ) -> Result<(Frame, FrameBoundary), String> {
        let from = system.cut().edge;
        let outcome = system.run_measurement_field(
            policy,
            self.histograms.len() as u64,
            Time::md(ticks),
            recovery,
            scratch,
            cache,
        );
        let Some(boundary) = policy.frame.take() else {
            return Err(format!("32X measurement at {from}: {outcome:?}"));
        };
        let frame = self.frame(
            std::mem::take(&mut policy.events),
            boundary.start,
            boundary.end,
            boundary.state_hash,
            boundary.complete,
        );
        Ok((frame, boundary))
    }
}

pub(super) fn dump(
    system: &mut System<S32x>,
    ticks: u64,
    workload: &serde_json::Value,
    summary: bool,
) -> Result<(), String> {
    let (mut scratch, mut cache) = system.hash_tools();
    let mut recovery = system.slot();
    let mut out = io::BufWriter::new(io::stdout().lock());
    let mut report = Report::new();
    let mut policy = Capture::default();
    let mut start = system.cut().edge;
    let mut last_hash = None;
    let records = if summary { "summary" } else { "full" };
    write!(
        out,
        "{{\"schema\":1,\"records\":\"{records}\",\"workload\":{workload},\"frames\":["
    )
    .map_err(|e| e.to_string())?;
    while start < ticks {
        let first = report.histograms.is_empty();
        let (frame, boundary) = report.run_frame(
            system,
            &mut policy,
            ticks,
            &mut recovery,
            &mut scratch,
            &mut cache,
        )?;
        if !first {
            write!(out, ",").map_err(|e| e.to_string())?;
        }
        if summary {
            serde_json::to_writer(&mut out, &frame.totals)
        } else {
            serde_json::to_writer(&mut out, &frame)
        }
        .map_err(|e| e.to_string())?;
        start = boundary.end;
        last_hash = Some(boundary.state_hash);
    }
    write!(out, "],\"histograms\":").map_err(|e| e.to_string())?;
    serde_json::to_writer(&mut out, &report.histograms).map_err(|e| e.to_string())?;
    let hash = match last_hash {
        Some(hash) => hash,
        None => system
            .state_hash(&mut scratch, &mut cache)
            .map_err(|e| format!("{e:?}"))?,
    };
    writeln!(
        out,
        ",\"open_start\":{},\"open_work\":{},\"state_hash\":\"{hash:016x}\"}}",
        json!(report.origin),
        json!(report.interval)
    )
    .and_then(|()| out.flush())
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::num::NonZeroU64;
    use top_core::{Board, Inspect, Play, Resource, RunOutcome};

    fn start(edge: u64, master: u8, banked: bool) -> Measurement {
        Measurement {
            edge,
            mark: Mark::Start {
                master,
                banked,
                resource: if master == 1 && !banked {
                    Resource::Sound
                } else {
                    Resource::Main
                },
                end: Some(edge + 1),
            },
        }
    }

    #[test]
    fn intervals_cross_frames_and_join_once_at_ties() {
        let mut r = Report::new();
        let a = r.frame(vec![start(8, 0, false)], 0, 10, 1, true);
        let b = r.frame(
            vec![start(13, 1, false), start(16, 1, true), start(16, 2, false)],
            10,
            20,
            2,
            true,
        );
        assert_eq!(a.starts.len(), 1);
        assert_eq!(b.windows[0].origin.unwrap().frame, 0);
        assert_eq!(b.starts[0].interval, Some(5));
        assert_eq!(r.histograms[0]["68000"].intervals[&5], 1);
        assert_eq!(r.histograms[1]["local_z80"].intervals[&3], 1);
        assert_eq!(r.histograms[1]["banked_z80"].intervals[&0], 1);
        assert!(r.histograms[1]["vdp_dma"].intervals.is_empty());
        assert_eq!(
            (b.totals.logical_joins, b.totals.joins_without_local_z80),
            (2, 1)
        );
    }

    #[test]
    fn same_edge_bounds_share_a_group_and_work_is_conserved() {
        let due = Bound {
            edge: 4,
            causes: Bound::COMM,
        };
        let mut r = Report::new();
        let f = r.frame(
            vec![
                start(4, 0, false),
                Measurement {
                    edge: 4,
                    mark: Mark::M(due),
                },
                Measurement {
                    edge: 4,
                    mark: Mark::X(due),
                },
                Measurement {
                    edge: 4,
                    mark: Mark::Reply(0),
                },
                Measurement {
                    edge: 4,
                    mark: Mark::Step(3),
                },
                Measurement {
                    edge: 1,
                    mark: Mark::Dots {
                        count: 3,
                        period: 3,
                    },
                },
            ],
            0,
            9,
            0,
            true,
        );
        assert_eq!(f.totals.zero_window_groups, 1);
        assert_eq!(f.totals.logical_joins, 2);
        assert_eq!(f.groups[0].work.steps[3], 1);
        assert_eq!(f.groups[0].work.vdp_dots, 1);
        assert_eq!(f.windows.iter().map(|w| w.work.vdp_dots).sum::<u64>(), 2);
        assert!(f.windows[0].limits.iter().any(|s| s == "m_bound"));
        assert!(f.windows[0].limits.iter().any(|s| s == "x_bound"));
    }

    #[test]
    fn hashes_match_play_and_exact_at_field_cuts() {
        let make = || {
            let mut rom = vec![0; 512];
            rom[..8].copy_from_slice(&[0, 255, 255, 252, 0, 0, 1, 0]);
            rom[256..258].copy_from_slice(&[0x60, 0xfe]);
            System::<S32x>::power_on_serial(
                Board::EARLY_NTSC,
                rom.into_boxed_slice(),
                Box::new([]),
                NonZeroU64::MIN,
            )
            .unwrap()
        };
        let [mut play, mut counted, mut exact] = core::array::from_fn(|_| make());
        let hash = |machine: &mut System<S32x>| {
            let (mut scratch, mut cache) = machine.hash_tools();
            machine.state_hash(&mut scratch, &mut cache).unwrap()
        };
        let mut capture = Capture::default();
        for _ in 0..2 {
            let cut = Time::md(play.field_end().unwrap());
            assert_eq!(
                play.run_until(&mut Play, cut, &mut play.slot()),
                RunOutcome::Reached(cut)
            );
            assert_eq!(
                counted.run_until(&mut capture, cut, &mut counted.slot()),
                RunOutcome::Reached(cut)
            );
            assert_eq!(
                exact.run_until(
                    &mut Inspect::trace(Silent, TableKind::Exact),
                    cut,
                    &mut exact.slot()
                ),
                RunOutcome::Reached(cut)
            );
            let expected = hash(&mut play);
            assert_eq!(hash(&mut counted), expected);
            assert_eq!(hash(&mut exact), expected);
            assert!(
                capture
                    .events
                    .iter()
                    .any(|r| matches!(r.mark, Mark::Start { .. }))
            );
            capture.events.clear();
        }
    }

    fn mark(edge: u64, mark: Mark) -> Measurement {
        Measurement { edge, mark }
    }

    fn floor(edge: u64, bound: u64, causes: u16) -> Measurement {
        mark(
            edge,
            Mark::M(Bound {
                edge: bound,
                causes,
            }),
        )
    }

    #[test]
    fn a_start_before_the_published_floor_ends_an_unpromised_segment() {
        let mut r = Report::new();
        // The entry at 4 published 90 after it had already started at 30.
        let f = r.frame(
            vec![
                floor(0, 4, 1),
                mark(4, Mark::Step(0)),
                floor(4, 90, 1),
                mark(30, Mark::Step(0)),
                floor(30, 90, 1),
                start(30, 0, false),
            ],
            0,
            60,
            0,
            true,
        );
        let ends: Vec<_> = f.windows.iter().map(|w| (w.end, w.certified)).collect();
        assert_eq!(ends, [(4, true), (30, false), (60, true)]);
        let found = &f.windows[1];
        assert_eq!((found.m, found.m_causes), (Some(30), 1));
        assert_eq!(found.limits, ["m_discovered", "start_Main_0"]);
        assert_eq!(f.windows[2].m, Some(90));
        // Both meetings are due floors, and each keeps the work at its edge.
        assert_eq!(f.totals.zero_window_groups, 2);
        assert_eq!(f.groups[1].work.steps[0], 1);
        assert_eq!(f.totals.window_work, Work::default());
        assert_eq!(f.totals.group_work.steps[0], 2);
    }

    #[test]
    fn interval_work_follows_its_start_across_a_frame_cut() {
        let mut r = Report::new();
        let step = |edge, master| mark(edge, Mark::Step(master));
        r.frame(
            vec![step(2, 3), start(8, 0, false), step(8, 0), step(9, 3)],
            0,
            10,
            1,
            true,
        );
        // Nothing is credited while the interval is open.
        assert!(r.histograms[0]["68000"].interval_work.is_empty());
        r.frame(
            vec![step(12, 4), start(13, 0, false), step(13, 0), step(15, 3)],
            10,
            20,
            2,
            true,
        );
        let mut both = Work::default();
        both.steps[0] = 1;
        both.steps[3] = 1;
        both.steps[4] = 1;
        both.external_cycles[0] = 1;
        // One bin, in the frame of its start: the start's own edge, the rest
        // of frame 0 and the part of frame 1 before the next start.
        let bins: Vec<_> = r.histograms[0]["68000"].interval_work.iter().collect();
        assert_eq!(bins, [(&(5, both), &1)]);
        assert!(r.histograms[1]["68000"].interval_work.is_empty());
        // The open interval holds the second start's edge and what followed.
        let mut open = Work::default();
        open.steps[0] = 1;
        open.steps[3] = 1;
        open.external_cycles[0] = 1;
        assert_eq!(r.interval, open);
    }

    #[test]
    fn only_a_lone_sound_bus_z80_start_can_be_removed() {
        let z80 = 1 << top_core::MasterSlot::Z80 as u8;
        let local = |edge| start(edge, 1, false);
        let on_main = |edge| {
            mark(
                edge,
                Mark::Start {
                    master: 1,
                    banked: false,
                    resource: Resource::Main,
                    end: Some(edge + 1),
                },
            )
        };
        let joins = |events| {
            let f = Report::new().frame(events, 0, 100, 0, true);
            (f.totals.logical_joins, f.totals.joins_without_local_z80)
        };
        // Its own frontier and its own pending effect are part of the start.
        assert_eq!(
            joins(vec![floor(0, 10, z80 | Bound::EFFECT), local(10)]),
            (1, 0)
        );
        // Queried at the start's edge, or reached before the floor: the same.
        assert_eq!(joins(vec![floor(10, 10, z80), local(10)]), (1, 0));
        assert_eq!(joins(vec![floor(0, 200, z80), local(10)]), (1, 0));
        // A tied line deadline, another master or the main bus keeps it.
        assert_eq!(
            joins(vec![floor(0, 10, z80 | Bound::LINE), local(10)]),
            (1, 1)
        );
        assert_eq!(joins(vec![floor(0, 10, z80 | 1), local(10)]), (1, 1));
        assert_eq!(joins(vec![floor(0, 10, z80), on_main(10)]), (1, 1));
        assert_eq!(
            joins(vec![
                floor(0, 10, z80),
                local(10),
                mark(
                    10,
                    Mark::X(Bound {
                        edge: 10,
                        causes: Bound::COMM
                    })
                )
            ]),
            (1, 1)
        );
    }

    fn rom(code: &[u8]) -> Box<[u8]> {
        // Reset SSP $FFFFFC and PC $100, then the program.
        let mut rom = vec![0; 512];
        rom[..8].copy_from_slice(&[0, 255, 255, 252, 0, 0, 1, 0]);
        rom[256..256 + code.len()].copy_from_slice(code);
        rom.into_boxed_slice()
    }

    fn held(code: &[u8], instance: u64) -> System<S32x> {
        System::<S32x>::power_on_serial(
            Board::EARLY_NTSC,
            rom(code),
            Box::new([]),
            NonZeroU64::new(instance).unwrap(),
        )
        .unwrap()
    }

    fn measure(system: &mut System<S32x>, ticks: u64) -> (Vec<Frame>, Report) {
        let (mut scratch, mut cache) = system.hash_tools();
        let mut recovery = system.slot();
        let (mut report, mut policy, mut frames) = (Report::new(), Capture::default(), Vec::new());
        while system.cut().edge < ticks {
            let (frame, _) = report
                .run_frame(
                    system,
                    &mut policy,
                    ticks,
                    &mut recovery,
                    &mut scratch,
                    &mut cache,
                )
                .unwrap();
            frames.push(frame);
        }
        (frames, report)
    }

    fn total(frames: &[Frame]) -> Work {
        let mut work = Work::default();
        for frame in frames {
            work.add(frame.totals.window_work);
            work.add(frame.totals.group_work);
        }
        work
    }

    fn state(system: &mut System<S32x>) -> String {
        let (mut scratch, mut cache) = system.hash_tools();
        format!(
            "{:016x}",
            system.state_hash(&mut scratch, &mut cache).unwrap()
        )
    }

    /// Records that every report must satisfy, whatever ran.
    fn check_structure(frames: &[Frame], report: &Report, ticks: u64) {
        let mut at = 0;
        let mut previous: Option<&Start> = None;
        let mut open = Work::default();
        let mut closed = Work::default();
        for (index, frame) in frames.iter().enumerate() {
            assert_eq!((frame.totals.index, frame.totals.start), (index, at));
            for window in &frame.windows {
                assert_eq!(window.start, at, "segments tile the frame");
                assert!(window.end > window.start);
                assert_eq!(
                    window.certified,
                    window.end <= window.outward_min.unwrap_or(u64::MAX)
                        && !window.limits.iter().any(|s| s == DISCOVERED)
                );
                assert_ne!(window.limits, ["bound_update"], "a floor moved late");
                at = window.end;
            }
            assert_eq!(at, frame.totals.end);
            let mut groups = frame.groups.iter().peekable();
            for start in &frame.starts {
                assert_eq!(start.origin.frame, index);
                assert_eq!(
                    start.closes.map(|o| o.edge),
                    previous.map(|p| p.origin.edge)
                );
                assert_eq!(
                    start.interval,
                    previous.map(|p| start.origin.edge - p.origin.edge)
                );
                // Every start is a meeting at its own edge.
                while groups.next_if(|g| g.edge < start.origin.edge).is_some() {}
                assert_eq!(groups.peek().map(|g| g.edge), Some(start.origin.edge));
                previous = Some(start);
            }
            let hist = &report.histograms[index];
            assert_eq!(
                hist.values().map(|h| h.starts).sum::<u64>(),
                frame.starts.len() as u64
            );
            for h in hist.values() {
                assert_eq!(
                    h.intervals.values().sum::<u64>(),
                    h.interval_work.values().sum::<u64>()
                );
                for ((length, work), count) in &h.interval_work {
                    assert!(h.intervals.contains_key(length));
                    for _ in 0..*count {
                        closed.add(*work);
                    }
                }
            }
            // Before the first start no interval is open.
            let first = frames[0].starts.first().map_or(u64::MAX, |s| s.origin.edge);
            for window in frame.windows.iter().filter(|w| w.origin.is_none()) {
                open.add(window.work);
            }
            for group in frame.groups.iter().filter(|g| g.edge < first) {
                open.add(group.work);
            }
        }
        assert_eq!(at, ticks);
        let starts: u64 = frames.iter().map(|f| f.starts.len() as u64).sum();
        let intervals: u64 = report
            .histograms
            .iter()
            .flat_map(BTreeMap::values)
            .map(|h| h.intervals.values().sum::<u64>())
            .sum();
        assert_eq!(intervals, starts.saturating_sub(1), "one open interval");
        assert_eq!(
            report.origin.map(|o| o.edge),
            previous.map(|p| p.origin.edge)
        );
        // Each unit of work is in exactly one place.
        closed.add(open);
        closed.add(report.interval);
        assert_eq!(closed, total(frames));
        let md: u64 = total(frames).external_cycles[..3].iter().sum();
        assert_eq!(md, starts);
    }

    /// `BRA.S *` with both SH-2s held. The 68000 takes 10 clocks of 21 ticks
    /// per branch and reads two words: two idle clocks, then two four-clock
    /// prefetches. So starts are 84 and 126 ticks apart in turn. The reset
    /// exception reads four vector words and prefetches twice before that.
    /// An H32 dot is 10 MCLK and an OPN2 slot 42 MCLK, at 3 ticks per MCLK.
    #[test]
    fn a_branch_loop_matches_its_bus_timing_across_a_field_cut() {
        const LOOP: &[u8] = &[0x60, 0xfe];
        let field = held(LOOP, 1).field_end().unwrap();
        let ticks = field + 21 * 10 * 20;
        let mut counted = held(LOOP, 2);
        let (frames, report) = measure(&mut counted, ticks);
        check_structure(&frames, &report, ticks);
        assert_eq!(frames.len(), 2);
        assert_eq!(
            (frames[0].totals.end, frames[0].totals.complete),
            (field, true)
        );
        assert!(!frames[1].totals.complete);

        // The same cuts without counting, and the counters of an observed run.
        let mut play = held(LOOP, 3);
        let mut inspected = held(LOOP, 4);
        let mut inspect = Inspect::trace(Silent, TableKind::Fast);
        for frame in &frames {
            let cut = Time::md(frame.totals.end);
            assert_eq!(
                play.run_until(&mut Play, cut, &mut play.slot()),
                RunOutcome::Reached(cut)
            );
            assert_eq!(state(&mut play), frame.totals.state_hash);
            assert_eq!(
                inspected.run_until(&mut inspect, cut, &mut inspected.slot()),
                RunOutcome::Reached(cut)
            );
        }
        assert_eq!(state(&mut counted), frames[1].totals.state_hash);
        let work = total(&frames);
        let cpu = inspect.counters.masters[0];
        assert_eq!(work.steps, [cpu.steps, 0, 0, 0, 0, 0, 0]);
        assert_eq!(work.external_cycles, [cpu.grants, 0, 0, 0, 0, 0, 0]);
        assert_eq!((work.sh_retired, work.entries[1]), ([0; 2], 0));

        let starts: Vec<&Start> = frames.iter().flat_map(|f| &f.starts).collect();
        assert_eq!(starts.len() as u64, cpu.grants);
        check_branch_reads(&frames, &starts, ticks);
        // The interval over the cut belongs to the frame of its start, once.
        let over = frames[1].starts[0].closes.unwrap();
        assert_eq!(over.frame, 0);
        assert_eq!(frames[1].windows[0].origin.map(|o| o.edge), Some(over.edge));
        assert_ne!(frames[1].windows[0].segment, 0);
        let hist = |frame: usize| &report.histograms[frame]["68000"];
        assert_eq!(
            hist(0).intervals.values().sum::<u64>(),
            frames[0].starts.len() as u64
        );
        assert_eq!(
            hist(1).intervals.values().sum::<u64>(),
            frames[1].starts.len() as u64 - 1
        );
        // Twenty more branches after the cut, give or take the one in flight.
        assert!((39..=41).contains(&frames[1].starts.len()));
        for frame in 0..2 {
            for (length, work) in hist(frame).interval_work.keys() {
                assert!([84, 126, 168].contains(length));
                // One read per interval. A branch spends more phases in
                // the long one, where its idle clocks are.
                assert_eq!(work.external_cycles[0], 1);
                assert!(work.steps[0] > 0 && work.steps[3..] == [0; 4]);
                assert!(work.vdp_dots >= length / 30 && work.vdp_dots <= length / 30 + 1);
            }
        }
        for frame in &frames {
            let (from, to) = (frame.totals.start, frame.totals.end);
            let mut work = frame.totals.window_work;
            work.add(frame.totals.group_work);
            assert_eq!(work.vdp_dots, to.div_ceil(30) - from.div_ceil(30));
            assert_eq!(work.fm_samples, to / 126 - from / 126);
            // With the pair in reset, only cartridge arbitration and the 32X
            // VDP / receiver raster calendar publish a finite X floor.
            let allowed = Bound::CART | Bound::DEVICE;
            assert!(frame.windows.iter().all(|w| {
                if w.x.is_none() {
                    w.x_causes == 0
                } else {
                    w.x_causes != 0 && w.x_causes & !allowed == 0
                }
            }));
            // With the pair in reset, only the MD, its cartridge and the 32X
            // raster calendar can cause a meeting.
            assert_eq!(frame.totals.zero_window_groups, frame.groups.len() as u64);
            assert_eq!(frame.totals.logical_joins, frame.groups.len() as u64);
            assert_eq!(
                frame.totals.joins_without_local_z80,
                frame.totals.logical_joins
            );
        }
    }

    fn check_branch_reads(frames: &[Frame], starts: &[&Start], ticks: u64) {
        let windows: BTreeMap<_, _> = frames
            .iter()
            .flat_map(|f| &f.windows)
            .map(|w| (w.start, w))
            .collect();
        let mut stretched = 0;
        for (ordinal, start) in starts.iter().enumerate() {
            assert_eq!(start.origin.ordinal, ordinal as u64);
            assert_eq!((start.origin.kind, start.origin.master), ("68000", 0));
            assert_eq!(start.resource, "Cartridge");
            assert_eq!(
                (start.x, start.x_causes),
                (Some(start.origin.edge + 1), Bound::CART)
            );
            assert_eq!(start.release, None);
            // A read takes four clocks. The external window's periodic
            // delay adds two to the read it hits (MD bus spec, refresh).
            // This crossing opens at grant. Its end becomes known on the
            // ready tick, after both islands can present their selects.
            // A 32X VDP / receiver raster edge (`Bound::DEVICE`) can fall
            // inside `(ready, end)` and shorten the first window; the next
            // window after that edge publishes the cartridge end.
            let mut at = start.origin.edge + 1;
            let end = loop {
                let window = windows[&at];
                let x = window.x.expect("ready cartridge publishes its end");
                if window.x_causes & Bound::CART != 0 {
                    break x;
                }
                assert_eq!(window.x_causes, Bound::DEVICE, "start {ordinal} at {at}");
                assert_eq!(window.end, x, "start {ordinal} device edge at {x}");
                at = x;
            };
            let read = end - start.origin.edge;
            assert!(read == 84 || read == 126, "start {ordinal}: {read}");
            stretched += u64::from(read == 126);
            // Six reads of the reset exception back to back, then the loop:
            // the branch's two idle clocks follow its second prefetch.
            let idle = if ordinal >= 5 && ordinal % 2 == 1 {
                42
            } else {
                0
            };
            if let Some(next) = starts.get(ordinal + 1) {
                assert_eq!(next.interval, Some(read + idle), "start {ordinal}");
            }
        }
        assert_eq!(starts[0].interval, None);
        // One delayed read per 128 clocks at most.
        assert!(stretched > 0 && stretched <= ticks / (128 * 21) + 1);
    }

    /// The 68000 releases the Z80 reset and loops. Z80 RAM holds zeroes, so
    /// the Z80 runs NOPs: one opcode fetch on the sound bus every four
    /// clocks of 45 ticks, with no other bus cycle.
    #[test]
    fn nops_on_the_z80_are_local_starts_that_leave_the_join_count() {
        // MOVE.W #$0100,$A11200 ; BRA.S *
        const RELEASE: &[u8] = &[0x33, 0xfc, 0x01, 0x00, 0x00, 0xa1, 0x12, 0x00, 0x60, 0xfe];
        const TICKS: u64 = 60_000;
        let mut counted = held(RELEASE, 1);
        let (frames, report) = measure(&mut counted, TICKS);
        check_structure(&frames, &report, TICKS);
        let frame = &frames[0];
        let mut play = held(RELEASE, 2);
        let mut inspected = held(RELEASE, 3);
        let mut inspect = Inspect::trace(Silent, TableKind::Fast);
        let cut = Time::md(TICKS);
        assert_eq!(
            play.run_until(&mut Play, cut, &mut play.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            inspected.run_until(&mut inspect, cut, &mut inspected.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(state(&mut play), frame.totals.state_hash);
        let work = total(&frames);
        let [m68k, z80, _] = [0, 1, 2].map(|i| inspect.counters.masters[i]);
        assert_eq!(work.steps[..2], [m68k.steps, z80.steps]);
        assert_eq!(work.external_cycles[..2], [m68k.grants, z80.grants]);

        let fetches: Vec<&Start> = frame
            .starts
            .iter()
            .filter(|s| s.origin.master == 1)
            .collect();
        assert!(fetches.len() > 300);
        for (ordinal, pair) in fetches.windows(2).enumerate() {
            assert_eq!(pair[1].origin.edge - pair[0].origin.edge, 4 * 45);
            assert_eq!(pair[1].origin.ordinal, ordinal as u64 + 1);
        }
        for fetch in &fetches {
            assert_eq!(
                (fetch.origin.kind, fetch.resource.as_str()),
                ("local_z80", "Sound")
            );
        }
        // The 68000's cycles never share an edge with a fetch here. The
        // first fetch is tied with the reset line's release, which keeps
        // its meeting. Every other fetch is alone.
        let group = |edge| frame.groups.iter().find(|g| g.edge == edge).unwrap();
        let first = group(fetches[0].origin.edge);
        assert_ne!(first.zero_m_causes & Bound::LINE, 0);
        assert_eq!(first.joins_without_local_z80, 1);
        for fetch in &fetches[1..] {
            let group = group(fetch.origin.edge);
            assert!(group.local_z80_start && group.zero_window);
            assert_eq!(group.zero_m_causes & !LOCAL_Z80, 0);
            assert_eq!((group.logical_joins, group.joins_without_local_z80), (1, 0));
        }
        assert_eq!(
            frame.totals.logical_joins - frame.totals.joins_without_local_z80,
            fetches.len() as u64 - 1
        );
        let hist = &report.histograms[0];
        assert_eq!(hist["local_z80"].starts, fetches.len() as u64);
        assert_eq!(hist["banked_z80"].starts + hist["vdp_dma"].starts, 0);
    }

    /// The Z80 program `LD A,($7F11)` / `JP $8000` reads the fixed window,
    /// which goes through main, then fetches from the bank window. Bank 0
    /// shows the cartridge's reset vector: `$00` is NOP and `$FF` is RST 38h,
    /// whose two pushes also land in the bank window. From `$0038` on it
    /// runs NOPs out of its own RAM.
    #[test]
    fn z80_bank_and_fixed_window_cycles_keep_their_joins() {
        const Z80: [u8; 6] = [0x3a, 0x11, 0x7f, 0xc3, 0x00, 0x80];
        const TICKS: u64 = 30_000;
        // MOVE.W #$0100,$A11100 ; MOVE.W #$0100,$A11200
        // 1: BTST #0,$A11100 ; BNE.S 1b
        let mut code = vec![
            0x33, 0xfc, 0x01, 0x00, 0x00, 0xa1, 0x11, 0x00, 0x33, 0xfc, 0x01, 0x00, 0x00, 0xa1,
            0x12, 0x00, 0x08, 0x39, 0x00, 0x00, 0x00, 0xa1, 0x11, 0x00, 0x66, 0xf6,
        ];
        for (offset, byte) in (0u8..).zip(Z80) {
            // MOVE.B #byte,$A00000+offset
            code.extend([0x13, 0xfc, 0x00, byte, 0x00, 0xa0, 0x00, offset]);
        }
        // Reset the Z80, release its bus, release its reset ; BRA.S *
        code.extend([
            0x33, 0xfc, 0x00, 0x00, 0x00, 0xa1, 0x12, 0x00, 0x33, 0xfc, 0x00, 0x00, 0x00, 0xa1,
            0x11, 0x00, 0x33, 0xfc, 0x01, 0x00, 0x00, 0xa1, 0x12, 0x00, 0x60, 0xfe,
        ]);
        let mut counted = held(&code, 1);
        let (frames, report) = measure(&mut counted, TICKS);
        check_structure(&frames, &report, TICKS);
        let frame = &frames[0];
        let mut play = held(&code, 2);
        let mut inspected = held(&code, 3);
        let mut inspect = Inspect::trace(Silent, TableKind::Fast);
        let cut = Time::md(TICKS);
        assert_eq!(
            play.run_until(&mut Play, cut, &mut play.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            inspected.run_until(&mut inspect, cut, &mut inspected.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(state(&mut play), frame.totals.state_hash);
        let work = total(&frames);
        let [m68k, z80, _] = [0, 1, 2].map(|i| inspect.counters.masters[i]);
        assert_eq!(work.steps[..2], [m68k.steps, z80.steps]);
        assert_eq!(work.external_cycles[..2], [m68k.grants, z80.grants]);

        // The six program bytes cross to the sound bus from the 68000.
        let loads = frame
            .starts
            .iter()
            .filter(|s| s.origin.master == 0 && s.resource == "Sound")
            .count();
        assert_eq!(loads, Z80.len());
        let cycles: Vec<&Start> = frame
            .starts
            .iter()
            .filter(|s| s.origin.master == 1)
            .collect();
        let seen: Vec<_> = cycles
            .iter()
            .map(|s| (s.origin.kind, s.resource.as_str()))
            .collect();
        let (local, fixed, banked) = (
            ("local_z80", "Sound"),
            ("local_z80", "Main"),
            ("banked_z80", "Cartridge"),
        );
        assert_eq!(
            seen[..11],
            [
                local, local, local, fixed, local, local, local, banked, banked, banked, banked
            ]
        );
        assert!(seen.len() > 100 && seen[11..].iter().all(|&cycle| cycle == local));
        // Neither window is the sound bus alone: the meeting stays.
        for cycle in &cycles[..11] {
            let group = frame
                .groups
                .iter()
                .find(|g| g.edge == cycle.origin.edge)
                .unwrap();
            let alone = (cycle.origin.kind, cycle.resource.as_str()) == local;
            assert_eq!(group.local_z80_start, alone);
            if !alone {
                assert_eq!(group.joins_without_local_z80, group.logical_joins);
            }
        }
        let hist = &report.histograms[0];
        assert_eq!(hist["banked_z80"].starts, 4);
        assert_eq!(hist["local_z80"].starts, cycles.len() as u64 - 4);
    }

    struct Stepped(Capture);

    impl Exec for Stepped {
        fn calendar_policy_id(&self) -> Option<core::any::TypeId> {
            Some(core::any::TypeId::of::<Self>())
        }
        type Obs = Silent;
        const MEASURE: bool = true;
        const STEPPED: bool = true;
        fn observer(&mut self) -> Option<&mut Silent> {
            None
        }
        fn table_kind(&self) -> TableKind {
            TableKind::Exact
        }
        fn steps(&self) -> NonZeroU32 {
            NonZeroU32::MIN
        }
        fn stopping(&self) -> bool {
            false
        }
        fn resumed(&self, _: &ProbeEvent) -> bool {
            false
        }
        fn measurement(&mut self, event: Measurement) {
            self.0.measurement(event);
        }
    }

    fn boot(instance: u64) -> System<S32x> {
        let dir = std::path::PathBuf::from(std::env::var_os("TOP_X32_FIXTURE_DIR").unwrap());
        let load = |name: &str| std::fs::read(dir.join(name)).unwrap().into_boxed_slice();
        let fixture = top_core::BootFixture {
            overlay: load("md-overlay.bin"),
            writer: load("md-writer.bin"),
            boot: [load("master-boot.bin"), load("slave-boot.bin")],
            payload: [load("master-payload.bin"), load("slave-payload.bin")],
            vectors: [load("master-vectors.bin"), load("slave-vectors.bin")],
        };
        System::<S32x>::synthetic_boot(
            Board::EARLY_NTSC,
            load("md-cart.bin"),
            fixture,
            NonZeroU64::new(instance).unwrap(),
        )
        .unwrap()
    }

    /// The work in a raw mark stream, without the runner's bookkeeping.
    fn published(events: &[Measurement]) -> Work {
        let mut work = Work::default();
        for event in events {
            match event.mark {
                Mark::Step(i) => work.steps[usize::from(i)] += 1,
                Mark::External(i) => work.external_cycles[usize::from(i)] += 1,
                Mark::Start { master, .. } => work.external_cycles[usize::from(master)] += 1,
                Mark::Retired { master, count } => {
                    work.sh_retired[usize::from(master - 3)] += count;
                }
                Mark::Dots { count, .. } => work.vdp_dots += count,
                Mark::Fm { count, .. } => work.fm_samples += count,
                Mark::Entry { x } => work.entries[usize::from(x)] += 1,
                _ => {}
            }
        }
        work
    }

    /// The dual-SH boot workload: counts against the observed run's
    /// counters, and folded phases against one-step Exact.
    #[test]
    #[ignore = "requires testroms/x32/build.sh fixtures"]
    fn boot_comm_measurements_match_counters_and_one_step_exact() {
        const TICKS: u64 = 18_000;
        let mut counted = boot(1);
        let (frames, report) = measure(&mut counted, TICKS);
        check_structure(&frames, &report, TICKS);
        let cut = Time::md(TICKS);
        let mut inspected = boot(2);
        let mut inspect = Inspect::trace(Silent, TableKind::Fast);
        assert_eq!(
            inspected.run_until(&mut inspect, cut, &mut inspected.slot()),
            RunOutcome::Reached(cut)
        );
        let mut exact = boot(3);
        let mut stepped = Stepped(Capture::default());
        assert_eq!(
            exact.run_until(&mut stepped, cut, &mut exact.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(state(&mut exact), frames[0].totals.state_hash);
        assert_eq!(state(&mut inspected), frames[0].totals.state_hash);

        let work = total(&frames);
        let cpu = inspect.counters.masters[0];
        assert_eq!(
            (work.steps[0], work.external_cycles[0]),
            (cpu.steps, cpu.grants)
        );
        let reference = published(&stepped.0.events);
        // Fast groups SH work inside owner windows and skips empty MD windows,
        // so it uses fewer scheduler entries than one-step Exact. Every chip's
        // work total over the cut must still match Exact.
        assert_eq!(
            (
                work.steps,
                work.sh_retired,
                work.vdp_dots,
                work.fm_samples,
                work.external_cycles,
            ),
            (
                reference.steps,
                reference.sh_retired,
                reference.vdp_dots,
                reference.fm_samples,
                reference.external_cycles,
            )
        );
        assert!(work.entries[0] > 0 && work.entries[0] <= reference.entries[0]);
        assert!(work.entries[1] > 0 && work.entries[1] <= reference.entries[1]);
        // Each CPU fetches without a cache: one pair-bus cycle an instruction.
        for chip in 0..2 {
            assert!(work.sh_retired[chip] > 100);
            assert!(work.external_cycles[3 + chip].abs_diff(work.sh_retired[chip]) <= 5);
        }
        assert_eq!((work.vdp_dots, work.fm_samples), (TICKS / 30, TICKS / 126));

        // With both CPUs running, every floor is published before it is
        // reached. MD work still sits at meetings; Fast runs SH-2 steps
        // inside certified owner windows while M is empty.
        let frame = &frames[0];
        assert!(frame.windows.iter().all(|w| w.certified));
        assert_eq!(frame.totals.window_work.steps[..3], [0; 3]);
        assert!(frame.totals.window_work.steps[3] > 0 && frame.totals.window_work.steps[4] > 0);
        // Non-meeting group records come only from SH-2 Wait/Wake/Dormant
        // transitions inside certified owner windows.
        let state_only: Vec<&Group> = frame.groups.iter().filter(|g| !g.zero_window).collect();
        assert!(state_only.iter().all(|g| {
            g.logical_joins == 0
                && g.changed()
                && g.waits
                    .iter()
                    .chain(&g.dormant)
                    .chain(&g.wakes)
                    .all(|&m| m == 3 || m == 4)
        }));
        assert_eq!(
            frame.totals.zero_window_groups + state_only.len() as u64,
            frame.groups.len() as u64
        );
        // X replies to seven MD COMM cycles and the DREQ control write that sets RV.
        let comm: Vec<&Start> = frame
            .starts
            .iter()
            .filter(|s| s.resource == "Comm")
            .collect();
        let replies: u64 = frame.groups.iter().map(|g| g.replies.len() as u64).sum();
        let control: Vec<&Start> = frame
            .starts
            .iter()
            .filter(|s| s.resource == "AdapterControl")
            .collect();
        assert_eq!((comm.len(), control.len(), replies), (7, 1, 8));
        assert_eq!(
            frame.totals.logical_joins,
            frame.totals.zero_window_groups + replies
        );
        for (start, cause) in comm
            .into_iter()
            .map(|s| (s, Bound::COMM))
            .chain(control.into_iter().map(|s| (s, Bound::FIFO)))
        {
            // Four 68000 clocks to the effect, which is X's floor meanwhile.
            let effect = start.origin.edge + 4 * 21;
            let reply = frame.groups.iter().find(|g| g.edge == effect).unwrap();
            assert_eq!(reply.replies, [0]);
            assert_ne!(reply.zero_x_causes & cause, 0);
            let before = frame.windows.iter().find(|w| w.end == effect).unwrap();
            assert!(before.x.unwrap() <= effect);
        }
        let hist = &report.histograms[0]["68000"];
        assert_eq!(hist.starts, frame.starts.len() as u64);
        // Each of those effects ended a segment as X's due floor.
        let comm = format!("{:#06x}", Bound::COMM);
        let ended: u64 = hist
            .bound_causes
            .iter()
            .filter(|(key, _)| {
                let mask = u16::from_str_radix(&key[4..], 16).unwrap();
                key.starts_with("x:") && mask & Bound::COMM != 0
            })
            .map(|(_, count)| count)
            .sum();
        assert!(
            ended >= 7
                && hist
                    .bound_causes
                    .keys()
                    .all(|key| key.len() == 2 + comm.len())
        );
        assert!(
            hist.interval_work
                .keys()
                .any(|(_, w)| w.steps[3] > 0 && w.steps[4] > 0)
        );
    }
}
