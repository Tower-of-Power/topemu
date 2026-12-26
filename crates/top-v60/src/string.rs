// SPDX-License-Identifier: MPL-2.0
//! String and bit-field continuations (crate note 6).

use crate::{CY, Phase, S, State, Z, alu::mask};

impl State {
    fn element(&self, slot: usize, index: u32) -> u32 {
        self.flight.args[slot]
            .address
            .wrapping_add(index.wrapping_mul(u32::from(self.width())))
    }

    fn position(&self) -> u32 {
        let [a, b] = self.flight.args;
        let sub = self.flight.format & 31;
        let index = self.flight.counter;
        if sub == 9 || sub == 11 {
            let common = a.length.min(b.length);
            let end = if index < common {
                common
            } else {
                b.length.wrapping_add(common)
            };
            end.wrapping_sub(index).wrapping_sub(1)
        } else {
            index
        }
    }

    pub(super) fn string_next(&mut self) {
        let [a, b] = self.flight.args;
        let sub = self.flight.format & 31;
        let index = self.flight.counter;
        let common = a.length.min(b.length);
        if index < common || (sub >= 24 && index < a.length) {
            self.request(
                Phase::StringRead,
                self.element(0, self.position()),
                self.width(),
                0,
            );
        } else if matches!(sub, 10 | 11) && index < b.length {
            self.request(
                Phase::StringWrite,
                self.element(1, self.position()),
                self.width(),
                u64::from(self.regs.r[26]),
            );
        } else {
            if sub < 8 {
                self.compare_end(a.length, b.length, false);
            } else if sub >= 24 {
                self.regs.psw |= Z;
                self.search_end();
            } else {
                self.move_end();
            }
        }
    }

    fn move_end(&mut self) {
        let [a, b] = self.flight.args;
        let count = self.flight.counter;
        let read = count.min(a.length);
        let down = self.flight.format & 1 != 0;
        self.regs.r[28] = self.element(
            0,
            if down {
                a.length.wrapping_sub(read).wrapping_sub(1)
            } else {
                read
            },
        );
        self.regs.r[27] = self.element(
            1,
            if down {
                b.length.wrapping_sub(count).wrapping_sub(1)
            } else {
                count
            },
        );
        self.finish();
    }

    fn search_end(&mut self) {
        self.regs.r[28] = self.element(0, self.flight.counter);
        self.regs.r[27] = self.flight.counter;
        self.finish();
    }

    fn compare_end(&mut self, first: u32, second: u32, stopped: bool) {
        let [a, b] = self.flight.args;
        self.regs.psw &= !(Z | S);
        if first > second {
            self.regs.psw |= S;
        } else if first == second && !stopped {
            self.regs.psw |= Z;
        }
        if self.flight.format & 31 == 2 {
            self.regs.psw = (self.regs.psw & !CY) | if stopped { 0 } else { CY };
        }
        self.regs.r[28] = a.length.wrapping_add(self.flight.counter);
        self.regs.r[27] = b.length.wrapping_add(self.flight.counter);
        self.finish();
    }

    pub(super) fn string_resume(&mut self, phase: Phase, data: u32) {
        let sub = self.flight.format & 31;
        let stop = self.regs.r[26] & mask(self.width());
        match phase {
            Phase::Field => return self.field_data(data),
            Phase::StringRead if sub >= 24 => {
                if (data == self.flight.args[1].value as u32) == (sub == 24) {
                    self.regs.psw &= !Z;
                    return self.search_end();
                }
            }
            Phase::StringRead => {
                self.flight.saved = data;
                let address = self.element(1, self.position());
                if sub < 8 {
                    self.request(Phase::StringCompare, address, self.width(), 0);
                } else {
                    self.request(Phase::StringWrite, address, self.width(), u64::from(data));
                }
                return;
            }
            Phase::StringCompare => {
                let first = self.flight.saved;
                let stopped = sub == 2 && first == data && data == stop;
                if first != data || stopped {
                    return self.compare_end(first, data, stopped);
                }
            }
            Phase::StringWrite if sub == 12 && self.flight.saved == stop => return self.move_end(),
            _ => {}
        }
        self.flight.counter = self.flight.counter.wrapping_add(1);
        self.string_next();
    }

    pub(super) fn field(&mut self) {
        let slot = usize::from(self.flight.format & 31 >= 24);
        let field = self.flight.args[slot];
        if !(1..=32 - u32::from(field.bit)).contains(&field.length) {
            return self.stop();
        }
        self.request(Phase::Field, field.address, 4, 0);
    }

    fn field_data(&mut self, word: u32) {
        let sub = self.flight.format & 31;
        let field = self.flight.args[usize::from(sub >= 24)];
        let shift = 32 - field.length;
        let low = u32::MAX >> shift;
        if sub >= 24 {
            let value = self.flight.args[0].value as u32;
            let bits = if sub == 25 { value >> shift } else { value };
            let merged = (word & !(low << field.bit)) | ((bits & low) << field.bit);
            self.request(Phase::Write, field.address, 4, u64::from(merged));
        } else {
            let bits = (word >> field.bit) & low;
            let result = match sub {
                8 => ((bits << shift) as i32 >> shift) as u32,
                10 => bits << shift,
                _ => bits,
            };
            self.write_result(u64::from(result));
        }
    }
}
