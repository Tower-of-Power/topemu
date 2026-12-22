// SPDX-License-Identifier: MPL-2.0
//! GBA-2, GBA-4 and GBA-5 data cycles and register commit points.

use top_bus::{Bus, CycleKind, CycleReq, Size};

use super::{Body, Continuation, GbaCpu, Phase, Refill, Writeback};
use crate::arm::Block;

const FIRST: u8 = 1;
const LOAD: u8 = 2;
const USER: u8 = 4;
const PSR: u8 = 8;
const POP: u8 = 16;
const EMPTY_THUMB_LOAD: u8 = 32;

impl Continuation {
    pub(super) const fn valid_data(self) -> bool {
        match self.body {
            Body::Block => self.list != 0,
            Body::Load | Body::Store | Body::SwapRead | Body::SwapWrite => true,
            _ => false,
        }
    }

    pub(super) const fn is_empty_thumb_load(self) -> bool {
        self.body as u8 == Body::Block as u8 && self.block & EMPTY_THUMB_LOAD != 0
    }
}

impl GbaCpu {
    pub(super) fn data(&mut self, cont: Continuation) {
        self.s.cont = cont;
        self.s.fetch_sequential = false;
        self.s.phase = Phase::Data;
    }

    pub(super) fn data_request(&self) -> CycleReq {
        let c = self.s.cont;
        let (kind, value, sequential) = match c.body {
            Body::Load => (CycleKind::Read, 0, false),
            Body::Store => (CycleKind::Write, c.result, false),
            Body::SwapRead => (CycleKind::RmwRead, 0, false),
            Body::SwapWrite => (CycleKind::RmwWrite, c.result, false),
            Body::Block => {
                let seq = c.block & FIRST == 0;
                if c.block & LOAD != 0 {
                    (CycleKind::Read, 0, seq)
                } else {
                    let reg = c.list.trailing_zeros() as u8;
                    let value = match reg {
                        // A base written back to R15 is stored as written.
                        15 => self
                            .s
                            .pc_writeback
                            .unwrap_or_else(|| self.s.regs.r[15].wrapping_add(self.width())),
                        _ if c.block & USER != 0 => self.user_read(reg),
                        _ => self.reg(reg),
                    };
                    (CycleKind::Write, value, seq)
                }
            }
            _ => unreachable!("data phases own a transfer"),
        };
        self.request(
            kind,
            c.size,
            c.address,
            value,
            sequential,
            self.privileged() && !c.unprivileged,
        )
    }

    pub(super) fn complete_data<B: Bus>(
        &mut self,
        bus: &mut B,
        req: CycleReq,
        value: u32,
        edge: u64,
    ) {
        match self.s.cont.body {
            Body::Load => {
                self.commit_writeback();
                self.s.cont.result = read_value(req, value, self.s.cont.signed);
                self.internal(1, Body::Result);
            }
            Body::Store => {
                self.commit_writeback();
                self.finish_data_body(bus, edge);
            }
            Body::SwapRead => {
                self.s.cont.second_result = read_value(req, value, false);
                self.s.cont.body = Body::SwapWrite;
            }
            Body::SwapWrite => {
                self.s.cont.result = self.s.cont.second_result;
                self.internal(1, Body::Result);
            }
            Body::Block => self.block_beat(bus, value, edge),
            _ => unreachable!("data phases own a transfer"),
        }
    }

    fn finish_data_body<B: Bus>(&mut self, bus: &mut B, edge: u64) {
        if let Some(target) = self.s.pc_writeback.take() {
            self.branch(target);
        }
        self.finish_body(bus, edge);
    }

    fn commit_writeback(&mut self) {
        if let Some(wb) = self.s.cont.writeback.take() {
            if wb.reg == 15 {
                // A single transfer branches one word past the written base;
                // a block transfer branches to the base itself.
                let single = !matches!(self.s.cont.body, Body::Block);
                self.s.pc_writeback = Some(wb.value.wrapping_add(4 * u32::from(single)));
            } else if self.s.cont.block & USER != 0 {
                self.user_write(wb.reg, wb.value);
            } else {
                self.reg_write(wb.reg, wb.value);
            }
        }
    }

    pub(super) fn start_block(&mut self, shape: Block, rn: u8, list: u16, stack: bool) {
        let span = if list == 0 { 64 } else { 4 * list.count_ones() };
        let empty_load = self.thumb() && shape.load && list == 0;
        let list = if list == 0 { 1 << 15 } else { list };
        let base = self.reg(rn);
        let final_base = if shape.up {
            base.wrapping_add(span)
        } else {
            base.wrapping_sub(span)
        };
        let address = match (shape.up, shape.pre) {
            (true, false) => base,
            (true, true) => base.wrapping_add(4),
            (false, false) => final_base.wrapping_add(4),
            (false, true) => final_base,
        };
        let pc_load = shape.load && list & 0x8000 != 0;
        let user = shape.psr && !pc_load;
        let push = stack && !shape.load;
        let pop = stack && shape.load;
        let skip_thumb_base =
            self.thumb() && shape.load && !pop && !empty_load && list & (1 << rn) != 0;
        let writeback = if push {
            self.reg_write(rn, final_base);
            None
        } else if shape.writeback && !skip_thumb_base {
            Some(Writeback {
                reg: rn,
                value: final_base,
            })
        } else {
            None
        };
        let block = FIRST
            | if shape.load { LOAD } else { 0 }
            | if user { USER } else { 0 }
            | if shape.psr && pc_load { PSR } else { 0 }
            | if pop { POP } else { 0 }
            | if empty_load { EMPTY_THUMB_LOAD } else { 0 };
        self.data(Continuation {
            body: Body::Block,
            address,
            writeback,
            list,
            block,
            size: Size::Long,
            ..Continuation::default()
        });
    }

    fn block_beat<B: Bus>(&mut self, bus: &mut B, value: u32, edge: u64) {
        let c = self.s.cont;
        let reg = c.list.trailing_zeros() as u8;
        let empty_load = c.is_empty_thumb_load();
        if c.block & FIRST != 0 && c.block & POP == 0 && !empty_load {
            self.commit_writeback();
        }
        if c.block & LOAD != 0 {
            if reg == 15 {
                self.s.cont.result = value;
                self.s.cont.rd = 15;
            } else if c.block & USER != 0 {
                self.user_write(reg, value);
            } else {
                self.reg_write(reg, value);
            }
        }
        self.s.cont.address = c.address.wrapping_add(4);
        self.s.cont.list &= self.s.cont.list.wrapping_sub(1);
        self.s.cont.block &= !FIRST;
        if self.s.cont.list != 0 {
            return;
        }
        if empty_load {
            self.refill(value, Refill::Branch);
        } else if c.block & LOAD != 0 {
            if c.block & POP != 0 && reg == 15 {
                self.commit_writeback();
            }
            self.internal(1, Body::Block);
        } else {
            self.finish_data_body(bus, edge);
        }
    }

    pub(super) fn complete_internal<B: Bus>(&mut self, bus: &mut B, edge: u64) {
        let c = self.s.cont;
        match c.body {
            Body::ArmShift => self.arm_dp(false, Some(c.result)),
            Body::Result | Body::MultiplyLong => {
                if let Some(flags) = c.flags {
                    self.s.regs.cpsr = (self.s.regs.cpsr & !0xf000_0000) | flags;
                }
                if c.body == Body::MultiplyLong {
                    let hi = c.rd_hi;
                    if c.rd != hi {
                        self.result(c.rd, c.result);
                    }
                    self.result(hi, c.second_result);
                } else {
                    self.result(c.rd, c.result);
                }
            }
            Body::Block => {
                self.commit_writeback();
                if c.block & USER != 0 && self.privileged() && self.s.regs.slot != 0 {
                    self.s.conflict_until = self.s.now.saturating_add(2);
                }
                if c.rd == 15 {
                    if c.block & PSR != 0 {
                        self.restore_cpsr();
                    }
                    self.s.pc_writeback = None;
                    self.branch(c.result);
                }
            }
            Body::SignedStore => {
                self.commit_writeback();
                if self.s.opcode & 0x20 == 0 {
                    self.internal(1, Body::SignedStoreTail);
                    return;
                }
            }
            Body::SignedStoreTail => {}
            _ => unreachable!("internal phases have a continuation"),
        }
        if self.s.phase == Phase::RefillFirst {
            self.s.pc_writeback = None;
        }
        self.finish_data_body(bus, edge);
    }
}

fn read_value(req: CycleReq, value: u32, signed: bool) -> u32 {
    match (req.size, signed) {
        (Size::Long, _) => value.rotate_right(8 * (req.addr & 3)),
        (Size::Word, false) => (value & 0xffff).rotate_right(8 * (req.addr & 1)),
        (Size::Word, true) => i32::from(value as i16) as u32,
        (Size::Byte, false) => value & 0xff,
        (Size::Byte, true) => i32::from(value as i8) as u32,
    }
}
