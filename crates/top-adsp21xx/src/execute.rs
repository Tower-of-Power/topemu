// SPDX-License-Identifier: MPL-2.0
use super::{Adsp21xx, Adsp21xxBus, MASK, State, registers::signed};

impl State {
    fn branch(&mut self, address: u16, call: bool) {
        if call {
            self.push_pc(self.pc);
        }
        self.pc = address & MASK;
    }
    fn mode(&mut self, fields: u16) {
        // Each pair carries an update enable above the desired value.
        for (bit, offset) in [4, 6, 8, 10, 12, 14, 2].into_iter().enumerate() {
            if fields & (2 << offset) != 0 {
                self.mstat = (self.mstat & !(1 << bit)) | (((fields >> offset) & 1) << bit);
            }
        }
    }
    fn flag_instruction(&mut self, fields: u16) {
        if fields & 0x8000 != 0 {
            self.idle = true;
        } else if self.condition(fields) {
            for pin in 0..4 {
                let action = (fields >> (4 + pin * 2)) & 3;
                if action & 2 != 0 {
                    self.flags &= !(1 << pin);
                }
                if action & 1 != 0 {
                    self.flags ^= 1 << pin;
                }
            }
        }
    }
}

impl Adsp21xx {
    pub(super) fn execute(&mut self, bus: &mut impl Adsp21xxBus, op: u32) -> bool {
        let [lo, mid, code, _] = op.to_le_bytes();
        let fields = u16::from_le_bytes([lo, mid]);
        let literal = (fields >> 4) | (u16::from(code & 15) << 12);
        let address = literal & MASK;
        let group = (code >> 2) & 3;
        let reg = lo & 15;
        let state = &mut self.s;
        match code {
            0 => {}
            1 | 8 => return false,
            2 => state.flag_instruction(fields),
            3 => {
                if state.flag_in == (lo & 2 != 0) {
                    state.branch((fields >> 4) | ((fields & 0x0c) << 10), lo & 1 != 0);
                }
            }
            4 => state.stacks(fields),
            5 => state.saturate(),
            6 | 7 => state.divide(fields, code == 6),
            9 => {
                state.indexed(lo & 16 != 0, fields);
            }
            10 => {
                if state.condition(fields) {
                    state.ret(lo & 16 != 0);
                }
            }
            11 => {
                if state.condition(fields) {
                    state.branch(state.index[4 + usize::from((lo >> 6) & 3)], lo & 16 != 0);
                }
            }
            12 => state.mode(fields),
            13 => {
                let value = state.read_reg(mid & 3, reg);
                state.write_reg((mid >> 2) & 3, lo >> 4, value);
            }
            14 => {
                if state.condition(fields) {
                    state.shift(fields, false, false);
                }
            }
            15 => state.shift(fields, true, false),
            0x10 | 0x28..=0x2f => {
                let before = state.read_reg(0, reg);
                if code == 0x10 {
                    state.shift(fields, false, false);
                } else {
                    state.compute(op, code & 4 != 0);
                }
                state.write_reg(0, lo >> 4, before);
            }
            0x11..=0x13 | 0x50..=0x7f => self.parallel(bus, op, code, fields, lo >> 4),
            0x14..=0x17 => state.start_loop(op & 0x3_ffff),
            0x18..=0x1f => {
                if state.condition(fields) {
                    state.branch(address, code & 4 != 0);
                }
            }
            0x20..=0x27 => {
                if state.condition(fields) {
                    state.compute(op, code & 4 != 0);
                }
            }
            0x30..=0x3f => state.write_reg(
                group,
                reg,
                u16::from_ne_bytes(signed(address, 14).to_ne_bytes()),
            ),
            0x40..=0x4f => state.write_reg(0, reg, literal),
            0x80..=0x8f => {
                let value = self.read_dm(bus, address);
                self.s.write_reg(group, reg, value);
            }
            0x90..=0x9f => {
                let value = state.read_reg(group, reg);
                self.write_dm(bus, address, value);
            }
            0xa0..=0xbf => {
                let a = state.indexed(code >= 0xb0, fields);
                self.write_dm(bus, a, literal);
            }
            0xc0..=0xff => {
                let dm = state.indexed(false, fields);
                let pm = state.indexed(true, fields >> 4);
                state.compute(op, false);
                let x = self.read_dm(bus, dm);
                let y = self.pm_data(bus, pm);
                self.s.write_reg(0, group, x);
                self.s.write_reg(0, 4 + ((code >> 4) & 3), y);
            }
        }
        true
    }

    fn pm_data(&mut self, bus: &mut impl Adsp21xxBus, address: u16) -> u16 {
        let [_, hi, lo, px] = self.read_pm(bus, address).to_be_bytes();
        self.s.px = px;
        u16::from_be_bytes([hi, lo])
    }
    fn parallel(&mut self, bus: &mut impl Adsp21xxBus, op: u32, code: u8, fields: u16, reg: u8) {
        let shift = code < 0x14;
        let kind = if shift { code - 0x10 } else { (code >> 4) - 4 };
        let store = if shift {
            fields & 0x8000 != 0
        } else {
            code & 8 != 0
        };
        let a = self.s.indexed(kind != 2, fields);
        let source = self.s.read_reg(0, reg);
        if shift {
            self.s.shift(fields, false, true);
        } else {
            self.s.compute(op, code & 4 != 0);
        }
        if store {
            if kind == 1 {
                self.write_pm(bus, a, (u32::from(source) << 8) | u32::from(self.s.px));
            } else {
                self.write_dm(bus, a, source);
            }
        } else {
            let value = if kind == 1 {
                self.pm_data(bus, a)
            } else {
                self.read_dm(bus, a)
            };
            self.s.write_reg(0, reg, value);
        }
    }
}
