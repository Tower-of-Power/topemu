// SPDX-License-Identifier: MPL-2.0
//! B/3 packing opportunities over the serial trace. No speculative execution.
use super::Record;
use alloc::{collections::BTreeMap, vec::Vec};

#[derive(Clone, Copy, Debug, Default)]
struct Start {
    until: u64,
    eligible: bool,
    receipt: bool,
    grant: bool,
}
#[derive(Clone, Copy, Debug)]
struct Turn {
    slot: usize,
    at: u64,
    now: u64,
    retired: u64,
    start: Start,
    direct: Option<(u64, u64)>,
    resumed: Option<(u64, u64)>,
    blocked: bool,
    stop: Option<&'static str>,
}

#[derive(Clone, Debug, Default)]
pub struct Prediction {
    pub slices: u64,
    pub retired_low: u64,
    pub retired_high: u64,
    pub ticks: u64,
    pub receipt_turns: u64,
    pub grant_receipts: u64,
    pub direct_posts: u64,
    pub resumed_calls: u64,
    pub straddles: u64,
    pub stops: BTreeMap<&'static str, u64>,
}

#[derive(Default, Debug)]
pub struct LeadCensus {
    trace_grid: Option<u64>,
    trace: Vec<Turn>,
    packed: [Prediction; 3],
    start: [Start; 2],
    horizon: Option<(u64, &'static str)>,
    video_owned: [bool; 2],
    posted: [Option<(u32, bool)>; 7],
    last_fm: Option<u64>,
    pub starts: u64,
    pub total_retired: u64,
    pub eligible_retired: u64,
    pub declines: BTreeMap<&'static str, u64>,
    pub bounds: BTreeMap<&'static str, u64>,
    pub target_posts: BTreeMap<&'static str, u64>,
    pub outward_posts: u64,
    pub owned_video_posts: u64,
    pub video_not_owner: u64,
    pub fm_writes: [u64; 7],
    pub raster_rephases: u64,
    pub md_video_accesses: u64,
    pub md_video_after_fm: u64,
    pub md_video_same_cell_after_fm: u64,
}

fn video(target: &str) -> bool {
    matches!(target, "post.page" | "post.cram" | "post.vdp")
}
fn private(target: &str, owner: bool) -> bool {
    matches!(target, "post.sdram" | "post.io" | "post.boot" | "post.open") || owner && video(target)
}

impl LeadCensus {
    pub(super) fn record(&mut self, record: Record) {
        match record {
            Record::LeadHorizon(_, until, cause) => self.horizon = Some((until, cause)),
            Record::LeadOwner(owner) => self.video_owned = owner,
            Record::LeadPost { slot, seq, target } => self.post(slot, seq, target),
            Record::FmWrite { master, at, .. } => {
                self.fm_writes[usize::from(master)] += 1;
                self.last_fm = Some(at);
            }
            Record::MdVideoAccess(at) => self.md_video(at),
            Record::RasterRephase => self.raster_rephases += 1,
            Record::LeadStart {
                slot,
                at,
                calendar,
                decline,
                receipt,
            } => {
                self.start_turn(slot, at, calendar, decline, receipt);
            }
            Record::LeadEnd {
                slot,
                at,
                now,
                retired,
                stop,
                direct,
                resumed,
                blocked,
            } => {
                let grid = at / crate::x32::CENSUS_QUANTUM;
                if self.trace_grid.is_some_and(|g| g != grid) {
                    self.flush();
                }
                self.trace_grid = Some(grid);
                self.total_retired += retired;
                self.eligible_retired += if self.start[slot].eligible {
                    retired
                } else {
                    0
                };
                self.trace.push(Turn {
                    slot,
                    at,
                    now,
                    retired,
                    start: self.start[slot],
                    direct,
                    resumed,
                    blocked,
                    stop: stop.map(|target| {
                        if video(target) && !self.video_owned[slot] {
                            "post.video-not-owner"
                        } else {
                            target
                        }
                    }),
                });
            }
            _ => unreachable!("only census records are forwarded here"),
        }
    }

    fn post(&mut self, slot: usize, seq: u32, target: &'static str) {
        let master = slot + crate::MasterSlot::MasterSh2 as usize;
        if self.posted[master].is_some_and(|(previous, _)| previous == seq) {
            return;
        }
        let local = private(target, self.video_owned[slot]);
        self.posted[master] = Some((seq, local));
        let target = if video(target) {
            if self.video_owned[slot] {
                self.owned_video_posts += 1;
                target
            } else {
                self.video_not_owner += 1;
                "post.video-not-owner"
            }
        } else {
            target
        };
        self.outward_posts += u64::from(!local);
        *self.target_posts.entry(target).or_default() += 1;
    }

    fn md_video(&mut self, at: u64) {
        self.md_video_accesses += 1;
        if let Some(write) = self.last_fm.filter(|&write| write <= at) {
            self.md_video_after_fm += u64::from(at - write < crate::x32::CENSUS_QUANTUM);
            self.md_video_same_cell_after_fm +=
                u64::from(at / crate::x32::CENSUS_QUANTUM == write / crate::x32::CENSUS_QUANTUM);
        }
    }

    fn start_turn(
        &mut self,
        slot: usize,
        at: u64,
        calendar: (u64, &'static str),
        decline: Option<&'static str>,
        receipt: Option<(u32, &'static str, bool)>,
    ) {
        self.starts += 1;
        let (horizon, cause) = self.horizon.unwrap_or((at, "execution"));
        let (until, cause) = if calendar.0 < horizon {
            calendar
        } else {
            (horizon, cause)
        };
        let outward = receipt.is_some_and(|(seq, target, _)| {
            !self.posted[slot + crate::MasterSlot::MasterSh2 as usize]
                .filter(|&(posted, _)| posted == seq)
                .map_or_else(
                    || private(target, self.video_owned[slot]),
                    |(_, local)| local,
                )
        });
        let decline = decline
            .or_else(|| outward.then_some("outward-receipt"))
            .or_else(|| (until <= at).then_some("no-room"));
        if let Some(cause) = decline {
            *self.declines.entry(cause).or_default() += 1;
        } else {
            *self.bounds.entry(cause).or_default() += 1;
        }
        self.start[slot] = Start {
            until,
            eligible: decline.is_none(),
            receipt: receipt.is_some(),
            grant: receipt.is_some_and(|(_, _, grant)| grant),
        };
    }

    fn flush(&mut self) {
        for (mode, prediction) in self.packed.iter_mut().enumerate() {
            pack(&self.trace, mode, prediction);
        }
        self.trace.clear();
    }

    #[must_use]
    pub fn predictions(&self) -> [Prediction; 3] {
        let mut predictions = self.packed.clone();
        for (mode, prediction) in predictions.iter_mut().enumerate() {
            pack(&self.trace, mode, prediction);
        }
        predictions
    }
}

fn credit(turn: &Turn, until: u64, totals: &mut Prediction) {
    totals.retired_high += turn.retired;
    if turn.now <= until {
        totals.retired_low += turn.retired;
    } else {
        totals.straddles += 1;
    }
}

fn pack(turns: &[Turn], mode: usize, totals: &mut Prediction) {
    let queues: [Vec<&Turn>; 2] =
        core::array::from_fn(|slot| turns.iter().filter(|t| t.slot == slot).collect());
    let mut cursor = [0; 2];
    loop {
        let head = core::array::from_fn::<_, 2, _>(|slot| queues[slot].get(cursor[slot]).copied());
        let Some(mut slot) = (0..2)
            .filter(|&s| head[s].is_some())
            .min_by_key(|&s| (head[s].unwrap().at, s))
        else {
            break;
        };
        if mode == 2
            && head[slot].unwrap().start.grant
            && let Some((grant, _)) = head[slot].unwrap().resumed
            && head[slot ^ 1]
                .is_some_and(|peer| peer.start.eligible && !peer.start.grant && peer.at <= grant)
        {
            // Collect the tied peer before resolving the parked select.
            slot ^= 1;
        }
        let first = head[slot].unwrap();
        let mut until = first.start.until;
        if !first.start.eligible || until <= first.at {
            cursor[slot] += 1;
            continue;
        }
        let peer_position = head[slot ^ 1].map_or(u64::MAX, |t| t.at);
        let resume = (mode == 2)
            .then_some(first.resumed)
            .flatten()
            .filter(|&(grant, end)| grant < peer_position && end < until);
        // Grant-only receipt calls contain no following private execution.
        // Effect receipts can start a packed continuation and are also counted
        // in receipt_turns, a subset rather than an extra CPU call.
        if first.start.grant && resume.is_none() {
            totals.receipt_turns += 1;
            totals.grant_receipts += 1;
            credit(first, until, totals);
            cursor[slot] += 1;
            continue;
        }
        totals.slices += 1;
        totals.resumed_calls += u64::from(resume.is_some());
        let mut collapsed = resume.map(|(_, end)| end);
        let mut stop = "bound";
        let mut last = first.at;
        while let Some(&turn) = queues[slot].get(cursor[slot]) {
            until = until.min(turn.start.until);
            if !turn.start.eligible || turn.at >= until {
                break;
            }
            let collapsed_receipt = collapsed.is_some_and(|end| turn.at <= end);
            if turn.start.grant && !collapsed_receipt {
                break;
            }
            cursor[slot] += 1;
            credit(turn, until, totals);
            totals.receipt_turns += u64::from(turn.start.receipt && !collapsed_receipt);
            last = turn.now.min(until);
            let direct = mode != 0
                && turn
                    .direct
                    .is_some_and(|(select, end)| select < peer_position && end < until);
            if direct {
                collapsed = turn.direct.map(|(_, end)| end);
                totals.direct_posts += 1;
            }
            let receipt = turn.stop.is_none() && collapsed_receipt;
            if turn.blocked && !direct && !receipt {
                stop = turn.stop.unwrap_or("carried-wait");
                break;
            }
            if turn.now >= until {
                break;
            }
        }
        totals.ticks += last.saturating_sub(first.at);
        *totals.stops.entry(stop).or_default() += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn turn(slot: usize, at: u64) -> Turn {
        Turn {
            slot,
            at,
            now: at + 7,
            retired: 1,
            start: Start {
                until: 350,
                eligible: true,
                receipt: false,
                grant: false,
            },
            direct: None,
            resumed: None,
            blocked: false,
            stop: None,
        }
    }
    #[test]
    fn no_peer_bound_inside_the_grid_cell() {
        let turns: Vec<_> = (0..12)
            .flat_map(|clock| [turn(0, clock * 7), turn(1, clock * 7)])
            .collect();
        let mut p = Prediction::default();
        pack(&turns, 0, &mut p);
        assert_eq!((p.slices, p.retired_low, p.retired_high), (2, 24, 24));
    }
    #[test]
    fn grant_receipts_are_separate_and_effect_continuations_are_packed() {
        let mut grant = turn(0, 0);
        grant.retired = 0;
        grant.now = 14;
        grant.start.receipt = true;
        grant.start.grant = true;
        let mut effect = turn(0, 14);
        effect.start.receipt = true;
        let turns = [grant, effect, turn(0, 21), turn(1, 42)];
        let mut p = Prediction::default();
        pack(&turns, 0, &mut p);
        assert_eq!(
            (p.slices, p.grant_receipts, p.receipt_turns, p.retired_high),
            (2, 1, 2, 3)
        );
    }
    #[test]
    fn resumed_direct_waits_until_peer_has_passed_and_end_is_strict() {
        let mut grant = turn(0, 0);
        grant.retired = 0;
        grant.now = 14;
        grant.start.receipt = true;
        grant.start.grant = true;
        grant.resumed = Some((0, 14));
        let mut effect = turn(0, 14);
        effect.start.receipt = true;
        let turns = [grant, effect, turn(0, 21), turn(1, 42)];
        let mut p = Prediction::default();
        pack(&turns, 2, &mut p);
        assert_eq!((p.resumed_calls, p.grant_receipts), (1, 0));
        let mut tied = turns;
        tied[3].at = 0;
        let mut p = Prediction::default();
        pack(&tied, 2, &mut p);
        assert_eq!(p.resumed_calls, 1);
        let mut cut = turns;
        cut[0].start.until = 14;
        let mut p = Prediction::default();
        pack(&cut, 2, &mut p);
        assert_eq!(p.resumed_calls, 0);
    }
    #[test]
    fn direct_post_folds_both_receipts_only_before_peer_and_cut() {
        let mut post = turn(0, 0);
        post.now = 0;
        post.retired = 0;
        post.direct = Some((0, 14));
        post.blocked = true;
        post.stop = Some("post.sdram");
        let mut grant = turn(0, 0);
        grant.retired = 0;
        grant.now = 14;
        grant.start.receipt = true;
        grant.start.grant = true;
        let mut effect = turn(0, 14);
        effect.start.receipt = true;
        let turns = [post, grant, effect, turn(0, 21), turn(1, 42)];
        let mut p = Prediction::default();
        pack(&turns, 1, &mut p);
        assert_eq!((p.direct_posts, p.grant_receipts), (1, 0));
        let mut cut = turns;
        cut[0].start.until = 14;
        let mut p = Prediction::default();
        pack(&cut, 1, &mut p);
        assert_eq!(p.direct_posts, 0);
    }
    #[test]
    fn bundled_turn_uses_upper_count_and_exclusive_start() {
        let mut t = turn(0, 0);
        t.now = 28;
        t.retired = 4;
        t.start.until = 21;
        let mut excluded = turn(1, 21);
        excluded.start.until = 21;
        let mut p = Prediction::default();
        pack(&[t, excluded], 0, &mut p);
        assert_eq!(
            (p.slices, p.retired_low, p.retired_high, p.straddles),
            (1, 0, 4, 1)
        );
    }
    #[test]
    fn ownership_classifies_posts_and_admits_their_receipts() {
        let mut c = LeadCensus::default();
        c.record(Record::LeadOwner([true; 2]));
        c.record(Record::LeadPost {
            slot: 0,
            seq: 1,
            target: "post.page",
        });
        c.record(Record::LeadPost {
            slot: 0,
            seq: 1,
            target: "post.page",
        });
        assert_eq!((c.owned_video_posts, c.outward_posts), (1, 0));
        c.record(Record::LeadOwner([false; 2]));
        c.horizon = Some((350, "grid"));
        c.start_turn(0, 7, (350, "grid"), None, Some((1, "post.page", false)));
        assert!(c.start[0].eligible); // classification belongs to the select
        c.record(Record::LeadPost {
            slot: 1,
            seq: 1,
            target: "post.vdp",
        });
        assert_eq!((c.video_not_owner, c.outward_posts), (1, 1));
        c.start_turn(1, 7, (350, "grid"), None, Some((1, "post.vdp", false)));
        assert!(!c.start[1].eligible);
    }
    #[test]
    fn ownership_views_classify_each_sh_independently_of_raw_fm() {
        let mut c = LeadCensus::default();
        c.record(Record::LeadOwner([false, true]));
        c.record(Record::FmWrite {
            master: 0,
            at: 349,
            owner: true,
        });
        for slot in 0..2 {
            c.record(Record::LeadPost {
                slot,
                seq: 1,
                target: "post.page",
            });
        }
        assert_eq!(
            (c.owned_video_posts, c.video_not_owner, c.outward_posts),
            (1, 1, 1)
        );
    }
    #[test]
    fn fm_exposure_counts_rewrites_and_separates_same_cell_from_full_quantum() {
        let mut c = LeadCensus::default();
        c.record(Record::FmWrite {
            master: 0,
            at: 349,
            owner: true,
        });
        c.record(Record::FmWrite {
            master: 3,
            at: 349,
            owner: true,
        });
        for at in [349, 350, 698, 699] {
            c.record(Record::MdVideoAccess(at));
        }
        assert_eq!(c.fm_writes[0], 1);
        assert_eq!(c.fm_writes[3], 1);
        assert_eq!(
            (
                c.md_video_accesses,
                c.md_video_after_fm,
                c.md_video_same_cell_after_fm
            ),
            (4, 3, 1)
        );
    }
}
