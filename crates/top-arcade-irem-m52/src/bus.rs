// SPDX-License-Identifier: MPL-2.0
//! The main Z80 on its bus.
//!
//! Nothing else drives this bus and it has no wait states, so the Z80 runs to
//! the next event of the board. An opcode fetch happens at once when its data
//! edge comes before that event. A data cycle samples the interrupt first and
//! transfers on its last edge, so it always keeps its receipt until then. The
//! receipt is part of the saved state, so that a cut never samples a port or
//! writes too early.

use crate::{Board, Event, Hardware};
use top_bus::{
    Access, Bus, Cycle, CycleKind, CycleReq, CycleStatus, Finish, Limit, Master, RecordPhase,
    SampleAt, Stop, Timing, Transaction,
};
use top_time::DomainId;
use top_z80::Z80Inputs;

/// The data edge, the last edge and the clocks of a cycle.
fn schedule(req: &CycleReq) -> (u64, u64, u32) {
    let (length, tail) = match req.kind {
        CycleKind::Fetch => (4, 2),
        CycleKind::Iack => (6, 2),
        CycleKind::IoRead | CycleKind::IoWrite => (4, 0),
        _ => (3, 0),
    };
    let cost = length + u32::from(req.extra_clocks);
    let end = req.request.edge.saturating_add(u64::from(cost));
    (end - tail, end, cost)
}

fn receipt(req: &CycleReq) -> (Transaction, Timing) {
    let (effect, end, cost) = schedule(req);
    let timing = Timing {
        grant: req.request.edge,
        sample: SampleAt::At(end - 1),
        effect: Some(effect),
        end: Some(end),
    };
    let mut record = Transaction::posted(*req);
    assert!(record.grant(0, timing, cost));
    (record, timing)
}

/// Whether the board can hold this record at a clock of the Z80.
pub(crate) fn valid(record: &Transaction, clock: u64) -> bool {
    if record.phase() == RecordPhase::Idle {
        return *record == Transaction::default();
    }
    let req = record.req();
    req.master == 0
        && req.kind != CycleKind::Pin
        && req.request.domain == DomainId::Arcade
        && req.request.edge < clock
        && record.pending_effect().is_some_and(|at| at >= clock)
        && *record == receipt(req).0
}

struct Local<'a> {
    hw: &'a mut Hardware,
    /// Zero stops the Z80 before its next step.
    until: u64,
    /// Data edge and value of a sound command.
    command: Option<(u64, u8)>,
}

impl Local<'_> {
    fn access(&mut self, req: &CycleReq, edge: u64) -> u32 {
        let addr = req.addr as usize & 0xffff;
        let [data, ..] = req.data.to_le_bytes();
        match req.kind {
            CycleKind::Write => {
                if self.hw.write(addr, data) {
                    self.command = Some((edge, data));
                    self.until = 0;
                }
                req.data
            }
            CycleKind::IoWrite => {
                self.hw.output(addr & 0xff, data);
                req.data
            }
            CycleKind::IoRead => self.hw.input(addr & 0xff).into(),
            CycleKind::Iack => {
                if !self.hw.video.holds_interrupt() {
                    // The INT level of this run is no longer true.
                    self.hw.regs.irq = false;
                    self.until = 0;
                }
                0xff
            }
            _ => self.hw.read(addr).into(),
        }
    }
}

impl Bus for Local<'_> {
    fn cycle(&mut self, req: &CycleReq) -> Access {
        let edge = req.request.edge;
        if req.kind == CycleKind::Pin {
            return Access::Done(Cycle {
                grant: edge,
                effect: edge,
                end: edge,
                sample: SampleAt::None,
                data: req.data,
                status: CycleStatus::Ok,
            });
        }
        let (effect, end, _) = schedule(req);
        let (record, timing) = receipt(req);
        // A complete cycle must have its data before its sample.
        if timing.result_first() && effect < self.until {
            return Access::Done(Cycle {
                grant: edge,
                effect,
                end,
                sample: timing.sample,
                data: self.access(req, effect),
                status: CycleStatus::Ok,
            });
        }
        self.hw.regs.bus = record;
        Access::Granted(timing)
    }

    fn finish(&mut self, master: u8, seq: u32) -> Finish {
        let record = self.hw.regs.bus;
        let due = record.pending_effect().filter(|&at| at < self.until);
        let (true, Some(edge)) = (record.granted(master, seq), due) else {
            return Finish::Pending;
        };
        let value = self.access(record.req(), edge);
        let record = &mut self.hw.regs.bus;
        record.mark_sample_taken();
        assert!(record.apply_effect(value, CycleStatus::Ok));
        record.retire().map_or(Finish::Pending, Finish::Done)
    }

    fn abandon(&mut self, _: u8, at: u64) -> u64 {
        self.hw.regs.bus.abandon().unwrap_or(at).max(at)
    }

    fn dismiss(&mut self, _: u8, _: u64) {}

    fn granted(&self, master: u8, seq: u32) -> bool {
        self.hw.regs.bus.granted(master, seq)
    }

    fn until(&self) -> u64 {
        self.until
    }

    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal.max(1))
    }
}

impl Board {
    /// Run the Z80 through every edge before a tick.
    pub(crate) fn run_cpu(&mut self, tick: u64, emit: &mut impl FnMut(u64, Event<'_>)) {
        let until = self.hw.video.clock(tick);
        loop {
            let mut pins = Z80Inputs::default();
            pins.int.level = u8::from(self.hw.regs.irq);
            let mut local = Local {
                hw: &mut self.hw,
                until,
                command: None,
            };
            let limit = Limit {
                until,
                steps: u32::MAX,
            };
            let stop = self.cpu.run(&mut local, &pins, limit);
            let again = local.until == 0;
            if let Some((edge, data)) = local.command {
                self.sync_sound(self.hw.video.tick(edge), emit);
                self.sound.command(data);
            }
            if !again {
                if stop == Stop::Dormant {
                    self.cpu.skip_to(until);
                }
                return;
            }
        }
    }
}
