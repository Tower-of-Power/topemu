// SPDX-License-Identifier: MPL-2.0
//! Z80 cycles on its own clock. Nothing else uses this bus, so a request is
//! granted at once. Keep the record until its data edge: a cut must not read
//! a port or write a latch early. No wait states are known.

use super::{Event, Sound, Z80_TICKS};
use top_bus::{
    Access, Bus, Cycle, CycleKind, CycleReq, CycleStatus, Finish, Limit, Master, SampleAt, Stop,
    Timing, Transaction,
};
use top_z80::Z80Inputs;

/// The edges of one cycle and its length in clocks.
pub(super) fn schedule(req: &CycleReq) -> (Timing, u32) {
    // A fetch and an acknowledge take the byte in the middle of the cycle.
    let (length, tail) = match req.kind {
        CycleKind::Fetch => (4, 2),
        CycleKind::Iack => (6, 2),
        CycleKind::Read | CycleKind::Write => (3, 0),
        _ => (4, 0),
    };
    let clocks = length + u32::from(req.extra_clocks);
    let grant = req.request.edge;
    let end = grant.saturating_add(u64::from(clocks));
    let timing = Timing {
        grant,
        sample: SampleAt::At(end - 1),
        effect: Some(end - tail),
        end: Some(end),
    };
    (timing, clocks)
}

struct Local<'a> {
    cycle: &'a mut Transaction,
    until: u64,
}

impl Bus for Local<'_> {
    fn cycle(&mut self, req: &CycleReq) -> Access {
        if req.kind == CycleKind::Pin {
            let at = req.request.edge;
            return Access::Done(Cycle {
                grant: at,
                sample: SampleAt::None,
                effect: at,
                end: at,
                data: req.data,
                status: CycleStatus::Ok,
            });
        }
        if self.cycle.granted(req.master, req.seq) {
            return Access::Granted(self.cycle.timing());
        }
        let (timing, clocks) = schedule(req);
        *self.cycle = Transaction::posted(*req);
        assert!(self.cycle.grant(0, timing, clocks));
        Access::Granted(timing)
    }

    fn finish(&mut self, master: u8, seq: u32) -> Finish {
        if !self.cycle.granted(master, seq) {
            return Finish::Pending;
        }
        self.cycle.retire().map_or(Finish::Pending, Finish::Done)
    }

    fn granted(&self, master: u8, seq: u32) -> bool {
        self.cycle.granted(master, seq)
    }

    fn abandon(&mut self, _: u8, at: u64) -> u64 {
        self.cycle.abandon().unwrap_or(at).max(at)
    }

    fn dismiss(&mut self, _: u8, _: u64) {}

    fn until(&self) -> u64 {
        self.until
    }

    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal.max(1))
    }
}

impl Sound {
    fn access(&mut self, req: &CycleReq) -> u8 {
        let address = req.addr as usize & 0xffff;
        let data = req.data.to_le_bytes()[0];
        match req.kind {
            CycleKind::Iack => {
                self.regs.interrupt = false;
                0xff
            }
            CycleKind::IoRead => self.input(address),
            CycleKind::IoWrite => data,
            CycleKind::Write => {
                self.write(address, data);
                data
            }
            _ => self.read(address),
        }
    }

    fn effect(&mut self, edge: u64, emit: &mut impl FnMut(u64, Event)) {
        if self.regs.cycle.pending_effect() != Some(edge) {
            return;
        }
        let req = *self.regs.cycle.req();
        let data = self.access(&req);
        let cycle = &mut self.regs.cycle;
        cycle.mark_sample_taken();
        assert!(cycle.apply_effect(u32::from(data), CycleStatus::Ok));
        let [low, high, ..] = req.addr.to_le_bytes();
        emit(
            self.regs.tick,
            Event::Bus {
                kind: req.kind,
                address: u16::from_le_bytes([low, high]),
                data,
            },
        );
    }

    pub(super) fn clock_z80(&mut self, emit: &mut impl FnMut(u64, Event)) {
        let edge = self.regs.tick / Z80_TICKS;
        self.effect(edge, emit);
        if self.z80.now() > edge {
            return;
        }
        let mut pins = Z80Inputs::default();
        pins.int.level = u8::from(self.regs.interrupt);
        pins.nmi.level = u8::from(self.regs.pending);
        pins.nmi.edge_id = self.regs.nmi_edges;
        let until = edge + 1;
        let mut local = Local {
            cycle: &mut self.regs.cycle,
            until,
        };
        let limit = Limit {
            until,
            steps: u32::MAX,
        };
        if self.z80.run(&mut local, &pins, limit) == Stop::Dormant {
            self.z80.skip_to(until);
            // A halted Z80 looks again at the last clock of its next idle fetch.
            if self.z80.now() < until {
                self.z80.skip_to(until + 3);
            }
        }
    }
}
