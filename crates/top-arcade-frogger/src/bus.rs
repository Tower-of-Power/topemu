// SPDX-License-Identifier: MPL-2.0
//! Uncontended local Z80 clocks. Keep an outstanding receipt until its
//! data edge so that a cut cannot sample a port or perform a write early.

use crate::Board;
use top_bus::{
    Access, Bus, Cycle, CycleKind, CycleReq, CycleStatus, Finish, Limit, Master, RecordPhase,
    SampleAt, Stop, Timing, Transaction,
};
use top_time::DomainId;
use top_z80::Z80Inputs;

fn timing(req: &CycleReq) -> (Timing, u32) {
    let (length, tail) = match req.kind {
        CycleKind::Fetch => (4, 2),
        CycleKind::Iack => (6, 2),
        CycleKind::IoRead | CycleKind::IoWrite => (4, 0),
        _ => (3, 0),
    };
    let cost = length + u32::from(req.extra_clocks);
    let grant = req.request.edge;
    let end = grant.saturating_add(u64::from(cost));
    (
        Timing {
            grant,
            sample: SampleAt::At(end - 1),
            effect: Some(end - tail),
            end: Some(end),
        },
        cost,
    )
}

pub(super) fn valid(record: &Transaction, id: u8, clock: u64) -> bool {
    if record.phase() == RecordPhase::Idle {
        return *record == Transaction::default();
    }
    let req = record.req();
    let (schedule, cost) = timing(req);
    let mut expected = Transaction::posted(*req);
    req.master == id
        && req.request.domain == DomainId::Arcade
        && req.request.edge < clock
        && record.pending_effect().is_some_and(|at| at >= clock)
        && expected.grant(0, schedule, cost)
        && *record == expected
}

struct Local<'a> {
    pending: &'a mut Transaction,
    until: u64,
}

impl Bus for Local<'_> {
    fn cycle(&mut self, req: &CycleReq) -> Access {
        if req.kind == CycleKind::Pin {
            let edge = req.request.edge;
            return Access::Done(Cycle {
                grant: edge,
                effect: edge,
                end: edge,
                sample: SampleAt::None,
                data: req.data,
                status: CycleStatus::Ok,
            });
        }
        let (schedule, cost) = timing(req);
        *self.pending = Transaction::posted(*req);
        assert!(self.pending.grant(0, schedule, cost));
        Access::Granted(schedule)
    }

    fn finish(&mut self, master: u8, seq: u32) -> Finish {
        if !self.pending.granted(master, seq) {
            return Finish::Pending;
        }
        self.pending.retire().map_or(Finish::Pending, Finish::Done)
    }
    fn abandon(&mut self, _: u8, at: u64) -> u64 {
        self.pending.abandon().unwrap_or(at).max(at)
    }
    fn dismiss(&mut self, _: u8, _: u64) {}
    fn granted(&self, master: u8, seq: u32) -> bool {
        self.pending.granted(master, seq)
    }
    fn until(&self) -> u64 {
        self.until
    }
    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal.max(1))
    }
}

impl Board {
    fn access(&mut self, req: CycleReq) -> u32 {
        let addr = req.addr as usize & 0xffff;
        let data = req.data.to_le_bytes()[0];
        let value = if req.master == 1 {
            self.sound_access(req.kind, addr, data)
        } else {
            match req.kind {
                CycleKind::Write => {
                    self.main_write(addr, data);
                    data
                }
                CycleKind::IoRead | CycleKind::IoWrite | CycleKind::Iack => 0xff,
                _ => self.main_read(addr),
            }
        };
        if req.kind.is_write() {
            req.data
        } else {
            u32::from(value)
        }
    }

    pub(super) fn clock_cpu(&mut self, id: usize) {
        let edge = self.regs.clocks[id];
        if self.regs.bus[id].pending_effect() == Some(edge) {
            let value = self.access(*self.regs.bus[id].req());
            let receipt = &mut self.regs.bus[id];
            receipt.mark_sample_taken();
            assert!(receipt.apply_effect(value, CycleStatus::Ok));
        }
        self.regs.clocks[id] += 1;
        let cpu = &mut self.cpus[id];
        if cpu.now() > edge {
            return;
        }
        let mut pins = Z80Inputs::default();
        if id == 0 {
            pins.nmi.edge_id = self.regs.edges;
            pins.nmi.level = u8::from(self.regs.nmi);
        } else {
            pins.int.level = u8::from(self.regs.irq);
        }
        let until = edge + 1;
        let mut local = Local {
            pending: &mut self.regs.bus[id],
            until,
        };
        if cpu.run(
            &mut local,
            &pins,
            Limit {
                until,
                steps: u32::MAX,
            },
        ) == Stop::Dormant
        {
            cpu.skip_to(until);
        }
    }
}
