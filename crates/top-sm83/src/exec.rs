// SPDX-License-Identifier: MPL-2.0
//! Address and register actions for the microprograms in `table`.

use crate::{
    Completion, Effect, Idu, Inputs, Kind, Proposal, Role, Snapshot,
    alu::{C, H, N, Z, relative},
    cpu::Stage,
    table::{
        Address, BASE, CB, FetchAction, Idle, Immediate, Pop, Push, ReadAction, Source, Step,
        WordAction,
    },
};

pub(crate) enum Flow {
    Continue,
    End,
    Base,
    Cb,
    Dispatch,
    Dormant(Stage),
}

impl Snapshot {
    #[inline]
    fn address(&self, address: Address) -> (u16, Idu) {
        let r = self.registers;
        match address {
            Address::Pair => {
                let field = (self.ir >> 4) & 3;
                match field {
                    0 | 1 => (r.pair(field), Idu::None),
                    2 => (r.pair(2), Idu::Inc),
                    _ => (r.pair(2), Idu::Dec),
                }
            }
            Address::Hl => (r.pair(2), Idu::None),
            Address::Wz => (self.wz, Idu::None),
            Address::WzNext => (self.wz.wrapping_add(1), Idu::None),
            Address::HighC => (0xff00 | u16::from(r.c), Idu::None),
        }
    }

    #[inline]
    fn source(&self, source: Source) -> u8 {
        let r = self.registers;
        let [lo, hi] = r.sp.to_le_bytes();
        match source {
            Source::A => r.a,
            Source::Reg => r.reg(self.ir & 7),
            Source::Byte => self.byte,
            Source::SpLow => lo,
            Source::SpHigh => hi,
        }
    }

    #[inline]
    fn push_value(&self, push: Push) -> [u8; 2] {
        let r = self.registers;
        match push {
            Push::Pair => r.stack_pair((self.ir >> 4) & 3),
            Push::Call | Push::Restart => r.pc,
        }
        .to_be_bytes()
    }

    #[inline]
    fn idle_bus(&self, idle: Idle) -> (u16, Idu) {
        let r = self.registers;
        match idle {
            Idle::IncDecPair => (
                r.pair((self.ir >> 4) & 3),
                if self.ir & 8 == 0 { Idu::Inc } else { Idu::Dec },
            ),
            Idle::LoadSpHl => (r.pair(2), Idu::Pass),
            // §10 and §14, U-2003. Pass tags the driven result without
            // claiming that a relative addition is a unit increment.
            Idle::Relative => (
                if self.ir == 0x18 {
                    r.pc
                } else {
                    relative(r.pc, self.byte)
                },
                Idu::Pass,
            ),
            _ => (0, Idu::None),
        }
    }

    #[allow(clippy::inline_always, reason = "measured hot-path SM83 cycle loop")]
    #[inline(always)]
    pub(crate) fn propose(&self, step: Step, seq: u32) -> Proposal {
        let r = self.registers;
        let (kind, addr, idu, data, role) = match step {
            Step::Fetch => (
                Kind::Fetch,
                r.pc,
                if self.halt_skip { Idu::None } else { Idu::Inc },
                0,
                Role::Opcode,
            ),
            Step::CbFetch => (Kind::Fetch, r.pc, Idu::Inc, 0, Role::Opcode),
            Step::Immediate(_) => (Kind::Read, r.pc, Idu::Inc, 0, Role::Operand),
            Step::Halt | Step::Stop => (Kind::Read, r.pc, Idu::None, 0, Role::Dummy),
            Step::Read(address, _) => {
                let (addr, idu) = self.address(address);
                (Kind::Read, addr, idu, 0, Role::Data)
            }
            Step::Write(address, source) => {
                let (addr, idu) = self.address(address);
                (Kind::Write, addr, idu, self.source(source), Role::Data)
            }
            Step::Idle(idle) => {
                let (addr, idu) = self.idle_bus(idle);
                (Kind::Internal, addr, idu, 0, Role::Data)
            }
            Step::PreparePush => (Kind::Internal, r.sp, Idu::Dec, 0, Role::Stack),
            Step::PushHigh(push) => (
                Kind::Write,
                r.sp,
                Idu::Dec,
                self.push_value(push)[0],
                Role::Stack,
            ),
            Step::PushLow(push) => (
                Kind::Write,
                r.sp,
                Idu::Dec,
                self.push_value(push)[1],
                Role::Stack,
            ),
            Step::PopLow | Step::PopHigh(_) => (Kind::Read, r.sp, Idu::Inc, 0, Role::Stack),
            Step::DispatchFetch => (Kind::Fetch, r.pc, Idu::Inc, 0, Role::Dispatch),
            Step::DispatchPc => (Kind::Internal, r.pc, Idu::Dec, 0, Role::Dispatch),
            Step::DispatchSp => (Kind::Internal, r.sp, Idu::Dec, 0, Role::Dispatch),
            Step::DispatchHigh => (
                Kind::Write,
                r.sp,
                Idu::Dec,
                r.pc.to_be_bytes()[0],
                Role::Dispatch,
            ),
            Step::DispatchLow => (
                Kind::Write,
                r.sp,
                Idu::Dec,
                r.pc.to_be_bytes()[1],
                Role::Dispatch,
            ),
        };
        Proposal {
            seq,
            kind,
            addr,
            idu,
            data,
            role,
            driven: kind == Kind::Internal && idu != Idu::None,
            extra_oam: matches!(step, Step::DispatchPc).then_some(r.sp),
            suppress_oam: matches!(step, Step::DispatchSp),
        }
    }

    #[allow(clippy::inline_always, reason = "measured hot-path SM83 cycle loop")]
    #[inline(always)]
    pub(crate) fn commit(
        &mut self,
        step: Step,
        effect: Effect,
        inputs: Inputs,
    ) -> (Flow, Completion) {
        let data = effect.data;
        match step {
            Step::Halt => return (self.halt(data), Completion::None),
            Step::Stop => return self.stop(inputs),
            Step::DispatchLow => return self.dispatch_low(effect, inputs),
            _ => {}
        }
        let flow = match step {
            Step::Fetch => self.fetch(data),
            Step::CbFetch => self.cb_fetch(data),
            Step::Immediate(imm) => self.immediate(imm, data),
            Step::Read(address, action) => {
                self.read_data(action, data);
                if matches!(address, Address::Pair) {
                    self.post_index();
                }
                Flow::Continue
            }
            Step::Write(address, _) => {
                if matches!(address, Address::Pair) {
                    self.post_index();
                }
                Flow::Continue
            }
            Step::Idle(idle) => self.idle(idle),
            Step::PreparePush | Step::PushHigh(_) | Step::DispatchSp => {
                self.registers.sp = self.registers.sp.wrapping_sub(1);
                Flow::Continue
            }
            Step::PushLow(push) => {
                match push {
                    Push::Pair => {}
                    Push::Call => self.registers.pc = self.wz,
                    Push::Restart => self.registers.pc = u16::from(self.ir & 0x38),
                }
                Flow::Continue
            }
            Step::PopLow => {
                self.wz = u16::from(data);
                self.registers.sp = self.registers.sp.wrapping_add(1);
                Flow::Continue
            }
            Step::PopHigh(pop) => {
                self.set_high(data);
                self.registers.sp = self.registers.sp.wrapping_add(1);
                if matches!(pop, Pop::Pair) {
                    self.registers.set_stack_pair((self.ir >> 4) & 3, self.wz);
                }
                Flow::Continue
            }
            Step::DispatchFetch => {
                self.ime = false;
                self.ei_armed = false;
                self.halt_skip = false;
                self.registers.pc = self.registers.pc.wrapping_add(1);
                Flow::Dispatch
            }
            Step::DispatchPc => {
                self.registers.pc = self.registers.pc.wrapping_sub(1);
                Flow::Continue
            }
            Step::DispatchHigh => {
                self.registers.sp = self.registers.sp.wrapping_sub(1);
                self.dispatch_ie = inputs.ie & 0x1f;
                Flow::Continue
            }
            Step::Halt | Step::Stop | Step::DispatchLow => {
                unreachable!("handled with board outputs")
            }
        };
        (flow, Completion::None)
    }

    #[allow(clippy::inline_always, reason = "measured hot-path SM83 cycle loop")]
    #[inline(always)]
    pub(crate) fn fetch(&mut self, data: u8) -> Flow {
        self.ir = data;
        let r = &mut self.registers;
        self.opcode_addr = r.pc;
        if !self.halt_skip {
            r.pc = r.pc.wrapping_add(1);
        }
        self.halt_skip = false;
        if self.ei_armed {
            self.ime = true;
            self.ei_armed = false;
        }

        let form = BASE[usize::from(data)];
        let dst = (data >> 3) & 7;
        match form.fetch {
            FetchAction::None => {}
            FetchAction::Move => r.set_reg(dst, r.reg(data & 7)),
            FetchAction::Alu => r.alu(dst, r.reg(data & 7)),
            FetchAction::IncDec => {
                let value = r.inc_dec(r.reg(dst), data & 1 != 0);
                r.set_reg(dst, value);
            }
            FetchAction::Rotate => r.a = r.rotate(dst & 3, r.a, false),
            FetchAction::Daa => r.daa(),
            FetchAction::Cpl => {
                r.a = !r.a;
                r.f |= N | H;
            }
            FetchAction::Scf => r.f = (r.f & Z) | C,
            FetchAction::Ccf => r.f = (r.f & (Z | C)) ^ C,
            FetchAction::JumpHl => r.pc = r.pair(2),
            FetchAction::Di => {
                self.ime = false;
                self.ei_armed = false;
            }
            FetchAction::Ei => self.ei_armed = !self.ime,
            FetchAction::Lock => return Flow::Dormant(Stage::Locked),
        }
        if form.tail.is_empty() {
            Flow::End
        } else {
            Flow::Base
        }
    }

    #[inline]
    fn cb_fetch(&mut self, data: u8) -> Flow {
        self.ir = data;
        let r = &mut self.registers;
        r.pc = r.pc.wrapping_add(1);
        if CB[usize::from(data)].is_empty() {
            let dst = data & 7;
            let value = r.cb(data, r.reg(dst));
            r.set_reg(dst, value);
            Flow::End
        } else {
            Flow::Cb
        }
    }

    #[allow(clippy::inline_always, reason = "measured hot-path SM83 cycle loop")]
    #[inline(always)]
    fn immediate(&mut self, imm: Immediate, data: u8) -> Flow {
        self.registers.pc = self.registers.pc.wrapping_add(1);
        match imm {
            Immediate::Low => self.wz = u16::from(data),
            Immediate::High(action) => {
                self.set_high(data);
                match action {
                    WordAction::LoadPair => self.registers.set_pair((self.ir >> 4) & 3, self.wz),
                    WordAction::Conditional
                        if !matches!(self.ir, 0xc3 | 0xcd)
                            && !self.registers.condition(self.ir) =>
                    {
                        return Flow::End;
                    }
                    WordAction::Address | WordAction::Conditional => {}
                }
            }
            Immediate::Reg => self.registers.set_reg((self.ir >> 3) & 7, data),
            Immediate::Byte => self.byte = data,
            Immediate::Alu => self.registers.alu((self.ir >> 3) & 7, data),
            Immediate::Relative => {
                self.byte = data;
                if self.ir != 0x18 && !self.registers.condition(self.ir) {
                    return Flow::End;
                }
            }
            Immediate::HighPage => self.wz = 0xff00 | u16::from(data),
        }
        Flow::Continue
    }

    #[inline]
    fn read_data(&mut self, action: ReadAction, data: u8) {
        let r = &mut self.registers;
        match action {
            ReadAction::A => r.a = data,
            ReadAction::Reg => r.set_reg((self.ir >> 3) & 7, data),
            ReadAction::Alu => r.alu((self.ir >> 3) & 7, data),
            ReadAction::IncDec => self.byte = r.inc_dec(data, self.ir & 1 != 0),
            ReadAction::Cb => self.byte = r.cb(self.ir, data),
        }
    }

    #[inline]
    fn post_index(&mut self) {
        let r = &mut self.registers;
        let hl = r.pair(2);
        match (self.ir >> 4) & 3 {
            2 => r.set_pair(2, hl.wrapping_add(1)),
            3 => r.set_pair(2, hl.wrapping_sub(1)),
            _ => {}
        }
    }

    #[allow(clippy::inline_always, reason = "measured hot-path SM83 cycle loop")]
    #[inline(always)]
    fn idle(&mut self, action: Idle) -> Flow {
        let r = &mut self.registers;
        let pair = (self.ir >> 4) & 3;
        match action {
            Idle::IncDecPair => {
                let value = r.pair(pair);
                r.set_pair(
                    pair,
                    if self.ir & 8 == 0 {
                        value.wrapping_add(1)
                    } else {
                        value.wrapping_sub(1)
                    },
                );
            }
            Idle::AddHl => r.add_hl(r.pair(pair)),
            Idle::Relative => r.pc = relative(r.pc, self.byte),
            Idle::Jump => r.pc = self.wz,
            Idle::Return(reti) => {
                r.pc = self.wz;
                if reti {
                    self.ime = true;
                    self.ei_armed = false;
                }
            }
            Idle::ReturnCheck if !r.condition(self.ir) => return Flow::End,
            Idle::None | Idle::ReturnCheck => {}
            Idle::AddSp => r.sp = r.sp_offset(self.byte),
            Idle::LoadHlSp => {
                let value = r.sp_offset(self.byte);
                r.set_pair(2, value);
            }
            Idle::LoadSpHl => r.sp = r.pair(2),
        }
        Flow::Continue
    }

    #[inline]
    fn set_high(&mut self, data: u8) {
        self.wz = u16::from_le_bytes([self.wz.to_le_bytes()[0], data]);
    }

    fn halt(&mut self, data: u8) -> Flow {
        self.ir = data;
        if self.irq == 0 {
            Flow::Dormant(Stage::HaltFirst)
        } else {
            if self.ime {
                self.registers.pc = self.opcode_addr;
            } else {
                self.halt_skip = true;
            }
            Flow::End
        }
    }

    fn stop(&mut self, inputs: Inputs) -> (Flow, Completion) {
        let pending = inputs.pending() != 0;
        if !pending {
            self.registers.pc = self.registers.pc.wrapping_add(1);
        }
        if inputs.joypad_wake {
            let flow = if pending {
                Flow::End
            } else {
                Flow::Dormant(Stage::HaltFirst)
            };
            (flow, Completion::None)
        } else if self.model.has_key1() && inputs.speed_armed {
            let pause_cpu_ticks = if pending { 0 } else { 131_080 };
            (Flow::End, Completion::SpeedSwitch { pause_cpu_ticks })
        } else {
            (Flow::Dormant(Stage::Stopped), Completion::StopEnter)
        }
    }

    fn dispatch_low(&mut self, effect: Effect, inputs: Inputs) -> (Flow, Completion) {
        let flags = if self.registers.sp == 0xff0f {
            effect.if_before_write
        } else {
            inputs.interrupt_flags
        };
        let pending = self.dispatch_ie & flags;
        let output = if pending == 0 {
            self.registers.pc = 0;
            Completion::None
        } else {
            let bit = u8::try_from(pending.trailing_zeros()).expect("nonzero five-bit IRQ mask");
            self.registers.pc = 0x40 + 8 * u16::from(bit);
            Completion::Acknowledge(bit)
        };
        (Flow::End, output)
    }
}
