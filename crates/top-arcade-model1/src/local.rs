// SPDX-License-Identifier: MPL-2.0
//! Local-clock 68000 and Z80 grants. The two independent buses use the
//! external cycle timings of crates/top-arcade-cps1/src/bus.rs:8-104.
//! Keep the grant in the board snapshot until the owning CPU retires it.

use top_bus::{
    Access, Bus, Cycle, CycleKind, CycleReq, CycleStatus, Finish, Limit, Master, SampleAt, Size,
    Stop, Timing, Transaction,
};

pub(crate) fn schedule(req: &CycleReq) -> (Timing, u32) {
    let z80 = req.master == 1;
    let base = match (z80, req.kind) {
        (false, _) | (true, CycleKind::Fetch | CycleKind::IoRead | CycleKind::IoWrite) => 4,
        (true, CycleKind::Iack) => 6,
        _ => 3,
    };
    let clocks = base + u32::from(req.extra_clocks);
    let grant = req.request.edge;
    let end = grant.saturating_add(u64::from(clocks));
    let early = z80 && matches!(req.kind, CycleKind::Fetch | CycleKind::Iack);
    let effect = if early { end - 2 } else { end };
    let sample = if z80 {
        SampleAt::At(end - 1)
    } else {
        SampleAt::None
    };
    (
        Timing {
            grant,
            sample,
            effect: Some(effect),
            end: Some(end),
        },
        clocks,
    )
}

struct Port<'a> {
    record: &'a mut Transaction,
    limit: u64,
}

impl Bus for Port<'_> {
    fn cycle(&mut self, req: &CycleReq) -> Access {
        if req.kind == CycleKind::Pin {
            let at = req.request.edge;
            return Access::Done(Cycle {
                grant: at,
                effect: at,
                end: at,
                sample: SampleAt::None,
                data: req.data,
                status: CycleStatus::Ok,
            });
        }
        let (timing, clocks) = schedule(req);
        *self.record = Transaction::posted(*req);
        assert!(self.record.grant(0, timing, clocks));
        Access::Granted(timing)
    }

    fn finish(&mut self, _: u8, _: u32) -> Finish {
        self.record.retire().map_or(Finish::Pending, Finish::Done)
    }

    fn abandon(&mut self, _: u8, at: u64) -> u64 {
        self.record.abandon().unwrap_or(at).max(at)
    }
    fn dismiss(&mut self, _: u8, _: u64) {}
    fn granted(&self, master: u8, seq: u32) -> bool {
        self.record.granted(master, seq)
    }
    fn until(&self) -> u64 {
        self.limit
    }
    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal.max(1))
    }
}

pub(super) fn run<C: Master>(cpu: &mut C, inputs: &C::Inputs, record: &mut Transaction, edge: u64) {
    if cpu.now() > edge {
        return;
    }
    let until = edge + 1;
    let mut bus = Port {
        record,
        limit: until,
    };
    if cpu.run(
        &mut bus,
        inputs,
        Limit {
            until,
            steps: u32::MAX,
        },
    ) == Stop::Dormant
    {
        cpu.skip_to(until);
    }
}

pub(crate) fn valid(record: &Transaction, master: u8, clock: u64) -> bool {
    if !record.is_valid() {
        return false;
    }
    if record.phase() == top_bus::RecordPhase::Idle {
        return true;
    }
    let req = record.req();
    let (timing, cost) = schedule(req);
    record.phase() == top_bus::RecordPhase::Granted
        && !record.is_abandoned()
        && req.master == master
        && req.request.domain == top_time::DomainId::Arcade
        && req.request.edge < clock
        && record.target() == 0
        && timing == record.timing()
        && cost == record.charged()
        && record.pending_effect().is_some_and(|edge| edge >= clock)
}
