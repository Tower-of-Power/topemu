// SPDX-License-Identifier: MPL-2.0
//! Scripted proof master. Replays requests and commits their observed bus
//! result through the same public contract that CPU adapters use.
use top_bus::{
    Access, Bus, Cycle, CycleKind, CycleReq, Finish, InputKind, Limit, Master, ProbeEvent,
    Received, SampleAt, Size, Stop, Timing,
};
use top_state::{MemBlock, StateError, Stateful, pod_enum, pod_struct};
use top_time::Time;

use crate::test_bus::M68000_CYCLE_CLOCKS;
use crate::{Registers, RigInputs, RowKind, Trace, TransactionRow, Tstate, Vector, VectorMaster};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
#[repr(u8)]
enum Phase {
    #[default]
    Begin = 0,
    Start = 1,
    Open = 2,
    Sample = 3,
    Finish = 4,
    End = 6,
    Reset = 7,
}

pod_enum!(Phase: u8 { Begin = 0, Start = 1, Open = 2, Sample = 3, Finish = 4, End = 6, Reset = 7 });

#[derive(Clone, Copy, Default)]
pub struct ToyState {
    phase: Phase,
    now: u64,
    cursor: u32,
    finish: u64,
    end: u64,
    result: u32,
    has_result: bool,
    wait_open: bool,
    observed: Received,
    reset_seen: u64,
    restarted_at: u64,
    seq_offset: u32,
}

pod_struct!(ToyState {
    1 => phase: Phase, 2 => now: u64, 3 => cursor: u32, 4 => finish: u64, 5 => end: u64,
    6 => result: u32, 7 => has_result: bool, 8 => observed: Received,
    9 => wait_open: bool, 10 => reset_seen: u64, 11 => seq_offset: u32, 12 => restarted_at: u64,
});

/// One scripted step: what a core would do at this point of the vector.
#[derive(Clone, Copy)]
enum Op {
    /// Internal time, taken through `Bus::charge`.
    Idle {
        start: u64,
        clocks: u16,
    },
    /// A 68000 address error: a probe and internal time, no cycle.
    Fault {
        attempted: CycleReq,
        clocks: u16,
    },
    Cycle(CycleReq),
}

impl Op {
    const fn start(&self) -> u64 {
        match self {
            Self::Idle { start, .. } => *start,
            Self::Fault { attempted: req, .. } | Self::Cycle(req) => req.request.edge,
        }
    }
}

#[derive(Clone)]
pub struct ToyScript {
    ops: Vec<Op>,
    initial: Registers,
    expected: Registers,
    clocks: u64,
}

/// `BROKEN` perturbs the first bus address for the negative harness gate.
/// This toy never decodes or executes a CPU instruction.
pub struct Scripted<const BROKEN: bool = false> {
    script: ToyScript,
    state: ToyState,
}

impl<const BROKEN: bool> Scripted<BROKEN> {
    fn step_start<B: Bus>(&mut self, bus: &mut B) -> bool {
        let req = match self.script.ops[self.state.cursor as usize] {
            Op::Idle { clocks, .. } => return self.internal(bus, clocks),
            Op::Fault { attempted, clocks } => {
                if B::OBSERVED {
                    bus.probe(&ProbeEvent::AddressError { attempted, clocks });
                }
                return self.internal(bus, clocks);
            }
            Op::Cycle(req) => CycleReq {
                seq: req.seq.wrapping_add(self.state.seq_offset),
                request: Time::md(req.request.edge.max(self.state.restarted_at)),
                ..req
            },
        };
        match bus.cycle(&req) {
            Access::Posted => false,
            Access::Granted(timing) => {
                let first_receipt = self.state.phase == Phase::Start;
                self.accept_timing(timing);
                first_receipt || self.state.phase != Phase::Open
            }
            Access::Done(cycle) => {
                self.finish(bus, cycle);
                true
            }
        }
    }

    fn internal<B: Bus>(&mut self, bus: &mut B, clocks: u16) -> bool {
        self.state.now += u64::from(bus.charge(clocks));
        self.commit(bus);
        true
    }

    fn accept_timing(&mut self, timing: Timing) {
        self.state.finish = timing.effect.unwrap_or(timing.grant);
        self.state.wait_open = timing.effect.is_none();
        self.state.end = timing.end.unwrap_or(timing.grant);
        (self.state.phase, self.state.now) = match timing.sample {
            SampleAt::Open => (Phase::Open, timing.grant),
            SampleAt::At(at) if !timing.result_first() => (Phase::Sample, at),
            SampleAt::None if timing.end.is_none() => (Phase::Open, timing.grant),
            SampleAt::At(_) | SampleAt::None => (Phase::Finish, self.state.finish),
        };
    }

    fn next_op(&mut self) {
        if let Some(next) = self.script.ops.get(self.state.cursor as usize) {
            self.state.now = next.start().max(self.state.now);
            self.state.phase = Phase::Start;
        } else {
            self.state.now = self.script.clocks.max(self.state.now);
            self.state.phase = Phase::End;
        }
    }

    fn finish(&mut self, bus: &mut impl Bus, cycle: Cycle) {
        self.state.result = cycle.data;
        self.state.end = cycle.end;
        self.state.has_result = true;
        self.state.wait_open = false;
        if let SampleAt::At(at) = cycle.sample {
            self.state.phase = Phase::Sample;
            self.state.now = at;
        } else {
            self.commit(bus);
        }
    }

    fn commit<B: Bus>(&mut self, bus: &mut B) {
        self.state.now = self.state.now.max(self.state.end);
        self.state.cursor += 1;
        self.state.has_result = false;
        self.state.wait_open = false;
        self.state.finish = 0;
        self.state.end = 0;
        self.next_op();
        if self.state.phase == Phase::End {
            self.insn_end(bus);
        }
    }

    fn insn_end<B: Bus>(&self, bus: &mut B) {
        if B::OBSERVED {
            bus.probe(&ProbeEvent::InsnEnd {
                master: 0,
                at: self.now(),
            });
        }
    }
}

impl<const BROKEN: bool> Master for Scripted<BROKEN> {
    type Inputs = RigInputs;

    fn now(&self) -> u64 {
        self.state.now
    }

    fn run<B: Bus>(&mut self, bus: &mut B, inputs: &Self::Inputs, limit: Limit) -> Stop {
        for _ in 0..limit.steps {
            let bound = limit.until.min(bus.until());
            let seq = self.state.cursor.wrapping_add(self.state.seq_offset);
            let mut open_refusal = false;
            if inputs.reset.edge_id != self.state.reset_seen {
                let receipt = self.state.phase == Phase::Start && bus.granted(0, seq);
                if receipt || self.state.phase == Phase::Open {
                    if self.step_start(bus) || receipt {
                        continue;
                    }
                    open_refusal = true;
                }
                let at = self.now().max(inputs.reset.since);
                if at < bound {
                    let free = bus.abandon(0, at);
                    self.state = ToyState {
                        phase: Phase::Reset,
                        now: free,
                        reset_seen: inputs.reset.edge_id,
                        seq_offset: seq.wrapping_add(1),
                        ..ToyState::default()
                    };
                    if B::OBSERVED {
                        bus.probe(&ProbeEvent::Accept {
                            master: 0,
                            kind: InputKind::Reset,
                            at: free,
                        });
                    }
                    continue;
                }
            }
            if self.now() >= bound {
                return Stop::Bound;
            }
            if open_refusal {
                return Stop::Blocked;
            }
            match self.state.phase {
                Phase::Begin => {
                    let pc = match self.script.initial {
                        Registers::M68000(ref s) => s.au.wrapping_sub(4) & 0xFF_FFFF,
                        Registers::Z80(ref s) => u32::from(s.pc),
                    };
                    if B::OBSERVED {
                        bus.probe(&ProbeEvent::Insn {
                            master: 0,
                            pc,
                            at: 0,
                        });
                    }
                    self.next_op();
                    if self.state.phase == Phase::End {
                        self.insn_end(bus);
                    }
                }
                Phase::Start | Phase::Open => {
                    if !self.step_start(bus) {
                        return Stop::Blocked;
                    }
                }
                Phase::Sample => {
                    self.state.observed = inputs.lines[1];
                    if self.state.has_result {
                        self.commit(bus);
                    } else {
                        self.state.phase = Phase::Finish;
                        self.state.now = self.state.finish;
                    }
                }
                Phase::Finish => match bus.finish(0, seq) {
                    Finish::Pending => {
                        if self.state.wait_open {
                            self.state.phase = Phase::Open;
                        }
                        return Stop::Blocked;
                    }
                    Finish::Done(cycle) => self.finish(bus, cycle),
                },
                Phase::End => return Stop::Dormant,
                Phase::Reset if inputs.reset.level != 0 => return Stop::Dormant,
                Phase::Reset => {
                    self.state.restarted_at = self.now();
                    self.next_op();
                    if self.state.phase == Phase::End {
                        self.insn_end(bus);
                    }
                }
            }
        }
        Stop::Bound
    }

    fn skip_to(&mut self, edge: u64) {
        self.state.now = self.state.now.max(edge);
    }
}

impl<const BROKEN: bool> Stateful for Scripted<BROKEN> {
    type Scalars = ToyState;
    type Config = ToyScript;
    const CHUNK: [u8; 4] = *b"VTOY";
    const VERSION: u16 = 2;

    fn config(&self) -> &Self::Config {
        &self.script
    }
    fn save_scalars(&self, out: &mut Self::Scalars) {
        *out = self.state;
    }
    fn load_scalars(&mut self, src: &Self::Scalars) {
        self.state = *src;
    }
    fn validate(state: &Self::Scalars, config: &Self::Config) -> Result<(), StateError> {
        let cursor = state.cursor as usize;
        if cursor > config.ops.len()
            || (cursor == config.ops.len()
                && !matches!(state.phase, Phase::End | Phase::Begin | Phase::Reset))
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
    fn blocks<F: FnMut(&MemBlock)>(&self, _: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _: F) {}
}

impl<const BROKEN: bool> VectorMaster for Scripted<BROKEN> {
    fn from_vector(v: &Vector) -> Result<(Self, Self::Scalars), &'static str> {
        let mut ops = match &v.trace {
            Trace::M68000(rows) => rows
                .iter()
                .enumerate()
                .map(|(index, row)| m68000_op(index, row))
                .collect::<Result<Vec<_>, _>>()?,
            Trace::Z80 { rows, .. } => z80_script(v, rows)?,
        };
        if BROKEN {
            let first = ops.iter_mut().find_map(|op| match op {
                Op::Cycle(req) => Some(req),
                _ => None,
            });
            if let Some(cycle) = first {
                cycle.addr ^= 2;
            }
        }
        let state = ToyState::default();
        let script = ToyScript {
            ops,
            initial: v.initial.clone(),
            expected: v.expected.clone(),
            clocks: v.clocks,
        };
        Ok((Self { script, state }, state))
    }

    fn vector_inputs(&self, inputs: &RigInputs) -> Self::Inputs {
        *inputs
    }

    fn registers(&self) -> Registers {
        if self.state.phase == Phase::End {
            self.script.expected.clone()
        } else {
            self.script.initial.clone()
        }
    }
}

/// Turns one oracle row into what a core does for it. The row shows the
/// pins: an aligned address with strobes, and data on its bus lane. The
/// request is the contract's form: a byte address, a size, a value.
fn m68000_op(index: usize, row: &TransactionRow) -> Result<Op, &'static str> {
    let clocks = u16::try_from(row.clocks).map_err(|_| "cycle too long")?;
    let (kind, fault) = match row.kind {
        RowKind::Idle => {
            return Ok(Op::Idle {
                start: row.start,
                clocks,
            });
        }
        RowKind::Read => (CycleKind::Read, false),
        RowKind::Write => (CycleKind::Write, false),
        RowKind::ReadAddressError => (CycleKind::Read, true),
        RowKind::WriteAddressError => (CycleKind::Write, true),
        RowKind::Tas => return Err("the scripted master has no model for a TAS row"),
    };
    let (addr, size, data) = match (row.signals.upper, row.signals.lower, fault) {
        // The oracle drops bit 0 of the odd address that faulted.
        (true, true, true) => (row.addr | 1, Size::Word, row.data),
        (true, true, false) => (row.addr, Size::Word, row.data),
        (true, false, false) => (row.addr, Size::Byte, row.data >> 8),
        (false, true, false) => (row.addr | 1, Size::Byte, row.data & 0xFF),
        _ => return Err("68000 row with impossible strobes"),
    };
    let req = CycleReq {
        seq: u32::try_from(index).map_err(|_| "too many transactions")?,
        kind,
        addr,
        size,
        data,
        request: Time::md(row.start),
        fc: row.signals.function_code,
        ..CycleReq::default()
    };
    if fault {
        return Ok(Op::Fault {
            attempted: req,
            clocks,
        });
    }
    Ok(Op::Cycle(CycleReq {
        extra_clocks: clocks
            .checked_sub(M68000_CYCLE_CLOCKS)
            .ok_or("68000 cycle shorter than four clocks")?,
        ..req
    }))
}

fn z80_script(v: &Vector, rows: &[Tstate]) -> Result<Vec<Op>, &'static str> {
    let Registers::Z80(initial) = &v.initial else {
        return Err("Z80 trace without Z80 registers");
    };
    let mut words = v.file.split_ascii_whitespace();
    let prefix = words.next().unwrap_or_default();
    // The displacement and the final DDCB/FDCB byte are operand fetches.
    let mut m1 = usize::from(matches!(prefix, "cb" | "ed" | "dd" | "fd")) + 1;
    let mut r = initial.r;
    let mut ops = Vec::new();
    for (at, row) in rows.iter().enumerate() {
        let (kind, start, refresh) = match row.pins {
            5 if m1 != 0 => {
                m1 -= 1;
                let refresh = u16::from_be_bytes([initial.i, r]);
                r = (r & 0x80) | (r.wrapping_add(1) & 0x7f);
                (CycleKind::Fetch, at.checked_sub(1), Some(refresh))
            }
            5 => (CycleKind::Read, at.checked_sub(1), None),
            6 => (CycleKind::Write, at.checked_sub(1), None),
            9 => (CycleKind::IoRead, at.checked_sub(2), None),
            10 => (CycleKind::IoWrite, at.checked_sub(2), None),
            0 => continue,
            _ => return Err("invalid Z80 transaction strobe"),
        };
        ops.push(Op::Cycle(CycleReq {
            seq: u32::try_from(ops.len()).map_err(|_| "too many Z80 transactions")?,
            kind,
            addr: u32::from(row.addr.ok_or("strobe without address")?),
            size: Size::Byte,
            data: u32::from(row.data.unwrap_or_default()),
            request: Time::md(start.ok_or("early Z80 strobe")? as u64),
            refresh,
            ..CycleReq::default()
        }));
    }
    if m1 != 0 {
        return Err("missing initial M1");
    }
    Ok(ops)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Corpus, SplitPlan, TestBus, Z80Registers};

    #[test]
    fn an_internal_step_uses_one_unit_and_can_cross_the_edge_bound() {
        let registers = Registers::Z80(Z80Registers::default());
        let script = ToyScript {
            ops: vec![Op::Idle {
                start: 0,
                clocks: 5,
            }],
            initial: registers.clone(),
            expected: registers.clone(),
            clocks: 5,
        };
        let mut core = Scripted::<false> {
            script,
            state: ToyState::default(),
        };
        let mut bus = TestBus::new(
            &Vector {
                name: "internal step crossing the bound".into(),
                file: "synthetic".into(),
                corpus: Corpus::Z80,
                initial: registers.clone(),
                expected: registers,
                ram: std::collections::BTreeMap::new(),
                final_ram: std::collections::BTreeMap::new(),
                trace: Trace::Z80 {
                    rows: Vec::new(),
                    ports: Vec::new(),
                },
                clocks: 5,
                inputs: Vec::new(),
                cycles: Vec::new(),
            },
            SplitPlan::Straight,
        );
        let limit = Limit { until: 3, steps: 1 };
        let inputs = RigInputs::default();

        assert_eq!(core.run(&mut bus, &inputs, limit), Stop::Bound);
        assert_eq!(core.now(), 0);
        assert_eq!(core.run(&mut bus, &inputs, limit), Stop::Bound);
        assert_eq!(core.now(), 5);
        assert_eq!(bus.stopped, Some(5));
    }
}
