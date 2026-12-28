// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::{CycleReq, CycleStatus, Transaction};
use top_state::Pod;

struct Board {
    order: Order,
    gap: u64,
}

impl Policy for Board {
    fn order(&self) -> Order {
        self.order
    }

    fn rank(&self, master: MasterId) -> u8 {
        // Master 2 first, then 0 and 1 tied.
        u8::from(master != 2)
    }

    fn handover(&self, from: MasterId, to: MasterId) -> u64 {
        assert_ne!(from, to);
        self.gap
    }
}

const FIXED: Board = Board {
    order: Order::Fixed,
    gap: 0,
};
const ROTATE: Board = Board {
    order: Order::RoundRobin,
    gap: 0,
};

fn request(master: MasterId) -> Request {
    Request {
        master,
        seq: 7,
        priority: 1,
        hold: Hold::Transfer,
    }
}

#[test]
fn same_tick_winner_is_independent_of_discovery_and_sequence() {
    let a = request(0);
    let b = Request {
        seq: 0,
        ..request(1)
    };
    let c = Request {
        seq: u32::MAX,
        ..request(2)
    };
    for contenders in [
        [a, b, c],
        [a, c, b],
        [b, a, c],
        [b, c, a],
        [c, a, b],
        [c, b, a],
    ] {
        let mut bus = Ownership::default();
        let decision = bus.arbitrate(10, &FIXED, &contenders).unwrap();
        assert_eq!(decision, Decision::Granted(c));
        assert_eq!(decision.wait_for(2, c.seq), None);
        assert_eq!(decision.wait_for(0, a.seq), Some(WaitCause::Arbitration));
        assert!(bus.release(2, c.seq, 11));
        assert_eq!(bus.arbitrate(11, &FIXED, &[b, a]), Ok(Decision::Granted(a)));
    }
}

#[test]
fn priority_preempts_only_at_release_and_dma_can_hold_several_slots() {
    let mut bus = Ownership::default();
    let cpu = request(2);
    let dma = Request {
        priority: 0,
        hold: Hold::Dma,
        ..request(0)
    };
    assert_eq!(bus.arbitrate(0, &FIXED, &[cpu]), Ok(Decision::Granted(cpu)));
    let both = [cpu, dma];
    assert_eq!(bus.arbitrate(1, &FIXED, &both), Ok(Decision::Held(cpu)));
    assert!(bus.release(2, 7, 2));
    assert_eq!(bus.arbitrate(2, &FIXED, &both), Ok(Decision::Granted(dma)));
    for slot in 3..6 {
        let decision = bus.arbitrate(slot, &FIXED, &[cpu]).unwrap();
        assert_eq!(decision, Decision::Held(dma));
        assert_eq!(decision.wait_for(2, 7), Some(WaitCause::DmaHold));
    }
    assert!(bus.release(0, 7, 6));
    assert_eq!(bus.arbitrate(6, &FIXED, &[cpu]), Ok(Decision::Granted(cpu)));
}

#[test]
fn rotation_survives_idle_slots_and_skips_absent_masters() {
    let mut bus = Ownership::default();
    let all = [request(1), request(2), request(0)];
    for tick in 0..30 {
        let owner = request([2, 0, 1][tick % 3]);
        let at = u64::try_from(tick).unwrap() * 3;
        assert_eq!(
            bus.arbitrate(at, &ROTATE, &all),
            Ok(Decision::Granted(owner))
        );
        assert_eq!(bus.arbitrate(at, &ROTATE, &all), Ok(Decision::Held(owner)));
        assert!(bus.release(owner.master, owner.seq, at + 1));
        assert_eq!(bus.arbitrate(at + 2, &ROTATE, &[]), Ok(Decision::Idle));
    }
    let pair = [request(1), request(0)];
    assert_eq!(
        bus.arbitrate(90, &ROTATE, &pair),
        Ok(Decision::Granted(request(0)))
    );
    assert!(bus.release(0, 7, 91));
    let urgent = Request {
        priority: 0,
        ..request(0)
    };
    assert_eq!(
        bus.arbitrate(91, &ROTATE, &[request(1), urgent]),
        Ok(Decision::Granted(urgent))
    );
}

#[test]
fn handover_counts_idle_time_and_never_reserves_a_future_winner() {
    let board = Board { gap: 3, ..FIXED };
    let mut bus = Ownership::default();
    let a = request(0);
    let b = request(1);
    let c = request(2);
    assert_eq!(bus.arbitrate(1, &board, &[a]), Ok(Decision::Granted(a)));
    assert!(bus.release(0, 7, 2));
    let cut = bus;
    let wait = bus.arbitrate(3, &board, &[b]).unwrap();
    assert_eq!(wait, Decision::Handover { remaining: 2 });
    assert_eq!(wait.wait_for(1, 7), Some(WaitCause::Handover));
    assert_eq!(bus, cut);
    assert_eq!(
        bus.arbitrate(4, &board, &[a, c]),
        Ok(Decision::Handover { remaining: 1 })
    );
    assert_eq!(bus.arbitrate(5, &board, &[c]), Ok(Decision::Granted(c)));
    assert!(bus.release(2, 7, 6));
    // A duplicate release may still arrive at this edge. Give the next
    // acquisition by the same master a fresh token.
    let next = Request { seq: 8, ..c };
    assert_eq!(
        bus.arbitrate(6, &board, &[next]),
        Ok(Decision::Granted(next))
    );
    assert!(!bus.release(2, 7, 6));
    assert_eq!(bus.arbitrate(6, &board, &[a]), Ok(Decision::Held(next)));
    assert!(bus.release(2, 8, 7));
}

#[test]
fn release_needs_the_live_token_and_reset_forgets_the_cursor() {
    let mut bus = Ownership::default();
    let all = [request(0), request(2)];
    assert!(!bus.release(2, 7, 0));
    assert_eq!(
        bus.arbitrate(3, &ROTATE, &all),
        Ok(Decision::Granted(all[1]))
    );
    let saved = bus;
    assert!(!bus.release(0, 7, 4));
    assert!(!bus.release(2, 6, 4));
    assert!(!bus.release(2, 7, 2));
    assert_eq!(
        bus.arbitrate(2, &ROTATE, &[]),
        Err(Invalid::BeforeTransition)
    );
    assert_eq!(bus, saved);
    assert!(bus.release(2, 7, 4));
    assert!(!bus.release(2, 7, 4));
    assert_eq!(
        bus.arbitrate(3, &ROTATE, &all),
        Err(Invalid::BeforeTransition)
    );
    bus = Ownership::Reset;
    assert_eq!(
        bus.arbitrate(4, &ROTATE, &all),
        Ok(Decision::Granted(all[1]))
    );
}

#[test]
fn two_channels_of_one_master_must_be_resolved_before_arbitration() {
    let mut bus = Ownership::default();
    let a = request(u8::MAX);
    let b = Request { seq: 8, ..a };
    assert_eq!(
        bus.arbitrate(0, &FIXED, &[a, b]),
        Err(Invalid::DuplicateMaster(a.master))
    );
    assert_eq!(bus, Ownership::Reset);
}

#[test]
fn fetch_wait_precedes_data_but_external_hold_preserves_the_write_edge() {
    let period = NonZeroU64::new(3).unwrap();
    let timing = Timing {
        grant: 10,
        effect: Some(16),
        sample: SampleAt::At(19),
        end: Some(22),
    };
    let waits = CycleWaits {
        fetch: 1,
        external: 0,
    };
    let (fetch, charge) = waits.apply(CycleKind::Fetch, period, timing, 4).unwrap();
    assert_eq!(
        (fetch.grant, fetch.effect, fetch.end, charge),
        (10, Some(19), Some(25), 5)
    );
    assert_eq!(fetch.sample, SampleAt::At(22));
    for kind in [CycleKind::Read, CycleKind::Iack] {
        assert_eq!(waits.apply(kind, period, timing, 4), Some((timing, 4)));
    }
    let write = Timing {
        effect: timing.end,
        ..timing
    };
    let sound = CycleWaits {
        external: 32,
        ..waits
    };
    let (held, charge) = sound.apply(CycleKind::IoWrite, period, write, 4).unwrap();
    assert_eq!((held.effect, held.end, charge), (Some(22), Some(118), 36));
    assert_eq!(held.sample, SampleAt::At(115));
    let [fetch, mut stall] = sound.stalls(CycleKind::IoWrite);
    assert_eq!(fetch.clocks, 0);
    assert_eq!(stall.take(0).clocks, 0);
    assert_eq!(
        stall.take(5),
        Stall {
            cause: WaitCause::External,
            clocks: 5
        }
    );
    let mut restored = stall;
    assert_eq!(stall.take(40).clocks, 27);
    assert_eq!(restored.take(12).clocks + restored.take(15).clocks, 27);
    assert_eq!(stall, restored);
    assert_eq!(restored.take(1).clocks, 0);
}

#[test]
fn open_or_overflowing_cycles_cannot_be_charged_as_closed_waits() {
    let waits = CycleWaits {
        fetch: 1,
        external: 2,
    };
    let open = Timing {
        grant: 0,
        sample: SampleAt::Open,
        effect: None,
        end: None,
    };
    let apply = |timing, period, clocks| waits.apply(CycleKind::Fetch, period, timing, clocks);
    assert_eq!(apply(open, NonZeroU64::MIN, 4), None);
    let timing = Timing {
        grant: 0,
        sample: SampleAt::None,
        effect: Some(2),
        end: Some(4),
    };
    let invalid = Timing {
        effect: Some(5),
        ..timing
    };
    assert_eq!(apply(invalid, NonZeroU64::MIN, 4), None);
    assert_eq!(apply(timing, NonZeroU64::MIN, 0), None);
    assert_eq!(apply(timing, NonZeroU64::MAX, 4), None);
    assert_eq!(apply(timing, NonZeroU64::MIN, u32::MAX), None);
    assert_eq!(
        apply(
            Timing {
                end: Some(u64::MAX),
                ..timing
            },
            NonZeroU64::MIN,
            4
        ),
        None
    );
}

struct Bytes(alloc::vec::Vec<u8>);

impl top_state::Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

fn reload(record: &Transaction) -> Transaction {
    let mut bytes = Bytes(alloc::vec::Vec::new());
    record.put(&mut bytes);
    let mut restored = Transaction::default();
    restored.get(&mut bytes.0.as_slice()).unwrap();
    assert!(restored.is_valid());
    restored
}

#[test]
fn stolen_slots_then_an_open_grant_resume_without_another_charge_or_effect() {
    let mut bus = Ownership::default();
    let cpu = request(0);
    let dma = Request {
        hold: Hold::Dma,
        ..request(2)
    };
    let mut record = Transaction::posted(CycleReq {
        master: cpu.master,
        seq: cpu.seq,
        ..CycleReq::default()
    });
    let posted = record;
    for slot in 0..3 {
        let decision = bus.arbitrate(slot, &FIXED, &[cpu, dma]).unwrap();
        assert_eq!(decision.wait_for(0, 7), Some(WaitCause::DmaHold));
        assert_eq!(record, posted);
        assert!(bus.release(2, 7, slot + 1));
    }
    assert_eq!(bus.arbitrate(3, &FIXED, &[cpu]), Ok(Decision::Granted(cpu)));
    let open = Timing {
        grant: 3,
        sample: SampleAt::Open,
        effect: None,
        end: None,
    };
    assert!(record.grant(1, open, 4));
    let restored = reload(&record);
    let held = Ownership::Held {
        owner: Request {
            master: restored.req().master,
            seq: restored.req().seq,
            ..cpu
        },
        since: restored.timing().grant,
    };
    assert_eq!(held, bus);
    let resume = |mut bus: Ownership, mut record: Transaction| {
        assert!(record.granted(0, 7));
        assert_eq!(bus.arbitrate(4, &FIXED, &[dma]), Ok(Decision::Held(cpu)));
        assert!(!record.grant(1, open, 4));
        assert_eq!(record.charged(), 4);
        assert!(record.resolve_open(8, 10, SampleAt::At(9)));
        assert!(record.apply_effect(42, CycleStatus::Ok));
        assert!(!record.apply_effect(43, CycleStatus::Ok));
        assert!(bus.release(0, 7, 10));
        (bus, record.retire().unwrap())
    };
    let uninterrupted = resume(bus, record);
    assert_eq!(resume(held, restored), uninterrupted);
    assert_eq!(uninterrupted.1.data, 42);
}

#[test]
fn resetting_one_master_keeps_the_abandoned_effect_and_occupancy() {
    let mut bus = Ownership::default();
    let cpu = request(0);
    let peer = request(1);
    assert_eq!(bus.arbitrate(0, &FIXED, &[cpu]), Ok(Decision::Granted(cpu)));
    let mut record = Transaction::posted(CycleReq {
        master: cpu.master,
        seq: cpu.seq,
        kind: CycleKind::IoWrite,
        ..CycleReq::default()
    });
    let timing = Timing {
        grant: 0,
        sample: SampleAt::None,
        effect: Some(4),
        end: Some(36),
    };
    assert!(record.grant(1, timing, 36));
    let release = record.abandon().unwrap();
    let mut restored = reload(&record);
    assert!(restored.apply_effect(0, CycleStatus::Ok));
    assert!(restored.retire().is_none());
    assert_eq!(bus.arbitrate(35, &FIXED, &[peer]), Ok(Decision::Held(cpu)));
    assert!(bus.release(cpu.master, cpu.seq, release));
    assert_eq!(
        bus.arbitrate(36, &FIXED, &[peer]),
        Ok(Decision::Granted(peer))
    );
}
