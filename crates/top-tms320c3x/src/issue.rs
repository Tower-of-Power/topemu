// SPDX-License-Identifier: MPL-2.0
//! Operand latches. An address or store value is produced exactly once,
//! before either parallel destination changes.
use crate::bus::{Access, Request};
use crate::decode::{
    Form,
    Op::{self, *},
};
use crate::float::Float as Extended;
use crate::regs::{C, DP, IF, MASK, N, Registers, SP, ST, UF, V, Z};
use top_state::Pod;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(crate) struct Slot {
    #[id(1)]
    pub pc: u32,
    #[id(2)]
    pub word: u32,
    #[id(3)]
    pub irq: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(crate) struct Issue {
    #[id(1)]
    pub slot: Slot,
    #[id(2)]
    pub args: [u64; 2],
    #[id(3)]
    requests: [Option<Request>; 2],
    #[id(4)]
    updates: [Option<u32>; 2],
    #[id(5)]
    ar: [u8; 2],
    #[id(6)]
    destinations: [Option<u8>; 2],
    #[id(7)]
    pub taken: bool,
}

fn access(op: Op) -> Access {
    match op {
        Iack => Access::Iack,
        Ldfi | Stfi => Access::InterlockFloat,
        Ldii | Stii => Access::Interlock,
        _ if op.float_input() => Access::Floating,
        _ => Access::Integer,
    }
}

fn immediate(op: Op, word: u32) -> u64 {
    let n = word as u16;
    match op {
        And | Andn | Or | Xor | Not | Tstb | Rpts | Subc => u64::from(n),
        Ldm => u64::from(n & 4095) << 20,
        _ if op.float_input() => Extended::from_short(n).bits(),
        _ => u64::from(i32::from(n as i16) as u32),
    }
}

fn stored(regs: &Registers, n: usize, kind: Access) -> u32 {
    if kind.floating() {
        regs.float(n).to_ti32()
    } else {
        regs.low[n]
    }
}

impl Issue {
    pub(crate) fn valid(&self) -> bool {
        self.ar.iter().all(|&n| n < 8)
            && self.destinations.iter().flatten().all(|&n| {
                let limit = match (self.slot.word >> 25) & 31 {
                    0 => 8,
                    1 => 28,
                    _ => 0,
                };
                n < limit
            })
            && self.requests.iter().flatten().all(|r| r.address <= MASK)
    }
    fn indirect(&mut self, regs: &Registers, i: usize, field: u8, d: u8) -> u32 {
        let (address, change) = regs.indirect(field, d).expect("decoded address");
        self.updates[i] = change;
        self.ar[i] = field & 7;
        address
    }
    fn source(&mut self, regs: &Registers, i: usize, field: u8, indirect: bool, kind: Access) {
        if indirect && field < 0xe0 {
            let address = self.indirect(regs, i, field, 1);
            self.requests[i] = Some(Request::read(address, kind));
        } else {
            self.args[i] = regs.operand(usize::from(field & 31), kind.floating());
        }
    }
    fn store(&mut self, regs: &Registers, i: usize, field: u8, n: usize, kind: Access) {
        if field >= 0xe0 {
            self.destinations[i] = Some(field & 31);
            self.args[i] = regs.operand(n, kind.floating());
        } else {
            let address = self.indirect(regs, i, field, 1);
            self.requests[i] = Some(Request::store(address, kind, stored(regs, n, kind)));
        }
    }
    fn general(&mut self, regs: &Registers, op: Op) {
        let word = self.slot.word;
        let dst = ((word >> 16) & 31) as usize;
        let kind = access(op);
        let mode = (word >> 21) & 3;
        let sp = regs.low[SP];
        let request = match op {
            Push | Pushf => Request::store(sp.wrapping_add(1), kind, stored(regs, dst, kind)),
            Pop | Popf => Request::read(sp, kind),
            Sigi => Request::read(0, Access::Signal),
            Idle | Speed | Rol | Rolc | Ror | Rorc => return,
            _ if mode == 0 => {
                self.args[0] = regs.operand((word & 31) as usize, kind.floating());
                return;
            }
            _ if mode == 3 => {
                self.args[0] = immediate(op, word);
                return;
            }
            _ => {
                let address = if mode == 1 {
                    (regs.low[DP] << 16) | (word & 65535)
                } else {
                    self.indirect(regs, 0, (word >> 8) as u8, word as u8)
                };
                if matches!(op, Stf | Stfi | Sti | Stii) {
                    Request::store(address, kind, stored(regs, dst, kind))
                } else {
                    Request::read(address, kind)
                }
            }
        };
        self.requests[0] = Some(request);
    }
    fn flow(&mut self, regs: &Registers, op: Op) {
        let Slot { pc, word, irq } = self.slot;
        let sp = regs.low[SP];
        let delayed = word & (1 << 21) != 0 && matches!(op, Branch | Decrement);
        let next = pc.wrapping_add(1) & MASK;
        self.taken = irq != 0
            || matches!(op, Br | Brd | Call | Rptb | Swi)
            || regs.condition((word >> 16) & 31);
        if op == Decrement {
            let count = regs.low[8 + ((word >> 22) & 7) as usize].wrapping_sub(1);
            self.taken &= count & 0x0080_0000 == 0;
        }
        if !self.taken {
            return;
        }
        let push = |data| Request::store(sp.wrapping_add(1), Access::Integer, data);
        if matches!(op, Branch | Decrement | CallCond) {
            let address = if word & (1 << 25) != 0 {
                pc.wrapping_add(if delayed { 3 } else { 1 })
                    .wrapping_add_signed(i32::from(word as i16))
            } else {
                regs.low[(word & 31) as usize]
            };
            self.args[0] = u64::from(address & MASK);
        } else {
            self.args[0] = u64::from(word & MASK);
        }
        match op {
            Call | CallCond => self.requests[1] = Some(push(next)),
            Reti | Rets => self.requests[0] = Some(Request::read(sp, Access::Integer)),
            Trap => {
                let vector = if irq == 0 { word & 63 } else { u32::from(irq) };
                let base = (regs.low[IF] >> 8) & 0x00ff_ff00;
                self.requests[0] = Some(Request::read(base | vector, Access::Vector));
                self.requests[1] = Some(push(if irq == 0 { next } else { pc }));
            }
            _ => {}
        }
    }

    pub(crate) fn new(slot: Slot, regs: &Registers, op: Op, form: Form) -> Self {
        let mut issue = Self {
            slot,
            args: [0; 2],
            requests: [None; 2],
            updates: [None; 2],
            ar: [0; 2],
            destinations: [None; 2],
            taken: true,
        };
        let word = slot.word;
        let high = (word >> 8) as u8;
        let low = word as u8;
        let kind = access(op);
        match form {
            Form::Flow => issue.flow(regs, op),
            Form::General | Form::Conditional => {
                issue.taken = form == Form::General || regs.condition((word >> 23) & 31);
                issue.general(regs, op);
            }
            Form::Triple | Form::Multiply(_) => {
                issue.source(
                    regs,
                    0,
                    high,
                    form != Form::Triple || word & (1 << 21) != 0,
                    kind,
                );
                issue.source(
                    regs,
                    1,
                    low,
                    form != Form::Triple || word & (1 << 22) != 0,
                    kind,
                );
            }
            Form::Pair(second) => {
                let upper = ((word >> 22) & 7) as usize;
                let lower = ((word >> 16) & 7) as usize;
                if matches!(op, Sti | Stf) {
                    issue.store(regs, 0, high, lower, kind);
                    issue.store(regs, 1, low, upper, kind);
                } else if matches!(second, Ldf | Ldi) {
                    issue.source(regs, 0, high, true, kind);
                    issue.source(regs, 1, low, true, kind);
                } else {
                    issue.source(regs, 1, low, true, kind);
                    issue.store(regs, 0, high, lower, access(second));
                }
            }
        }
        issue
    }

    /// The memory stage retries the first unaccepted request in field order.
    pub(crate) fn pending(&self, write: bool) -> Option<(usize, Request)> {
        self.requests
            .into_iter()
            .enumerate()
            .find_map(|(i, request)| {
                let req = request?;
                (req.write.is_some() == write).then_some((i, req))
            })
    }

    pub(crate) fn accept(&mut self, i: usize, data: u32) {
        if let Some(request) = self.requests[i].take() {
            if request.write.is_none() {
                self.args[i] = if request.access.floating() {
                    Extended::from_ti32(data).bits()
                } else {
                    u64::from(data)
                };
            }
        }
    }

    #[allow(clippy::many_single_char_names)]
    pub(crate) fn commit(self, regs: &mut Registers, op: Op, form: Form) {
        let old = *regs;
        let word = self.slot.word;
        let dst = ((word >> 16) & 31) as usize;
        let [a, b] = self.args;
        for i in [1, 0] {
            if let Some(value) = self.updates[i] {
                regs.low[8 + usize::from(self.ar[i])] = value;
            }
        }
        match form {
            Form::Triple => {
                regs.alu(op, dst, a, b, true);
            }
            Form::Multiply(second) => {
                let x = old.operand(((word >> 19) & 7) as usize, op.float_input());
                let y = old.operand(((word >> 16) & 7) as usize, op.float_input());
                let (m, n, p, q) = match (word >> 24) & 3 {
                    0 => (a, b, x, y),
                    1 => (a, x, b, y),
                    2 => (x, y, a, b),
                    _ => (a, x, y, b),
                };
                let f = regs.alu(op, ((word >> 23) & 1) as usize, m, n, true);
                let g = regs.alu(second, 2 + ((word >> 22) & 1) as usize, p, q, true);
                regs.low[ST] = (regs.low[ST] & !(N | Z | C | V | UF))
                    | ((f | g) & (V | UF))
                    | (old.low[ST] & C);
            }
            Form::Pair(second) => {
                let upper = ((word >> 22) & 7) as usize;
                let middle = ((word >> 19) & 7) as usize;
                if matches!(second, Ldi | Ldf) {
                    regs.alu(op, middle, 0, a, false);
                    regs.alu(op, upper, 0, b, false);
                } else if !matches!(op, Sti | Stf) {
                    let x = old.operand(middle, op.float_input());
                    let (left, right) = if matches!(op, Ash | Lsh | Subf | Subi) {
                        (b, x)
                    } else {
                        (x, b)
                    };
                    regs.alu(op, upper, left, right, true);
                }
                for (i, dest) in self.destinations.into_iter().enumerate() {
                    if let Some(n) = dest {
                        if second == Stf {
                            regs.set_float(usize::from(n), Extended::raw(self.args[i]));
                        } else {
                            regs.write(usize::from(n), self.args[i] as u32);
                        }
                    }
                }
            }
            Form::General | Form::Conditional if self.taken => {
                match op {
                    Pop | Popf => regs.low[SP] = old.low[SP].wrapping_sub(1),
                    Push | Pushf => {
                        regs.low[SP] = old.low[SP].wrapping_add(1);
                        return;
                    }
                    Idle | Speed | Sigi | Stf | Stfi | Sti | Stii | Rpts | Nop | Iack => return,
                    _ => {}
                }
                let left = old.operand(dst, op.float_output());
                regs.alu(op, dst, left, a, form == Form::General);
            }
            _ => {}
        }
    }
}

// The Pod option codec needs empty latches, separate from power-on.
#[allow(clippy::derivable_impls)]
impl Default for Slot {
    fn default() -> Self {
        Self {
            pc: 0,
            word: 0,
            irq: 0,
        }
    }
}
#[allow(clippy::derivable_impls)]
impl Default for Issue {
    fn default() -> Self {
        Self {
            slot: Slot::default(),
            args: [0; 2],
            requests: [None; 2],
            updates: [None; 2],
            ar: [0; 2],
            destinations: [None; 2],
            taken: false,
        }
    }
}
