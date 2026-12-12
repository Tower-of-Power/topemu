// SPDX-License-Identifier: MPL-2.0
use crate::state::Timer;
use crate::{CsmTrigger, Opn2, Variant};

impl Opn2 {
    /// Assert the port write strobe. The chip samples the shared input
    /// bus on the next slot. Port selects are decoded on their low two bits.
    pub fn write(&mut self, port: u8, data: u8) {
        let host = &mut self.state.host;
        host.input = (u16::from(port & 2) << 7) | u16::from(data);
        if port & 1 == 0 {
            host.address_strobe = true;
        } else {
            host.data_strobe = true;
        }
    }

    #[must_use]
    pub fn read(&mut self, port: u8) -> u8 {
        let s = &mut self.state;
        let port = port & 3;
        if port == 0 || self.config.all_status_ports {
            s.host.status = if s.test21 & 0x40 == 0 {
                (u8::from(s.host.busy) << 7)
                    | (u8::from(s.timer_b.flag) << 1)
                    | u8::from(s.timer_a.flag)
            } else {
                let data = if s.test2c & 0x10 == 0 {
                    let op = &s.operators[(usize::from(s.slot) + 18) % 24];
                    u16::from_le_bytes(op.result.to_le_bytes()) & 0x3fff
                } else {
                    u16::from_le_bytes(s.diagnostic_channel.to_le_bytes()) & 0x1ff
                };
                let eg = if s.test21 & 1 == 0 {
                    s.eg.increment_indicator
                } else {
                    s.eg_serial & 1 != 0
                };
                let word = data | (u16::from(eg) << 14) | (((s.phase_serial & 1) as u16) << 15);
                word.to_be_bytes()[usize::from(s.test21 >> 7)]
            };
            s.host.retention = match self.config.variant {
                Variant::Ym2612 => 300_000,
                Variant::Ym3438 => 40_000_000,
            };
        }
        if s.host.retention == 0 {
            0
        } else {
            s.host.status
        }
    }

    #[inline]
    pub(crate) fn sample_host(&mut self) {
        let host = &mut self.state.host;
        host.busy = host.busy_latch;
        host.busy_count = (host.busy_count + u8::from(host.busy_latch)) & 31;
        host.busy_latch =
            (host.busy_latch && host.busy_count != 0) || (host.data_strobe && !host.data_high);
    }

    pub(crate) fn commit_write<const FAST: bool>(&mut self, slot: usize) {
        if self.state.host.pending && (!FAST || !self.write_retired) {
            let retired = self.rotate_write(slot);
            if FAST {
                self.write_retired = retired;
                #[cfg(any(test, feature = "path-coverage"))]
                {
                    self.hits[10 + usize::from(retired)] += 1;
                }
            }
        }

        let host = &mut self.state.host;
        let address = host.address_strobe && !host.address_high;
        let data = host.data_strobe && !host.data_high;
        host.address_high = core::mem::take(&mut host.address_strobe);
        host.data_high = core::mem::take(&mut host.data_strobe);
        let input = host.input;
        if address {
            host.selected = input;
            host.armed = input & 0xf0 != 0;
            host.pending = false;
        }
        if data {
            let value = input.to_le_bytes()[0];
            if host.armed {
                self.write_retired = false;
                host.payload = value;
                host.pending = true;
            }
            if (input | host.selected) & 0x100 == 0 {
                self.write_mode(self.state.host.selected.to_le_bytes()[0], value);
            }
        }
    }

    fn rotate_write(&mut self, slot: usize) -> bool {
        let s = &mut self.state;
        let [address, bank] = s.host.selected.to_le_bytes();
        let row = address & 0xf0;
        let index = usize::from(address & 3);
        // Mode writes already took effect at strobe acceptance. Holes have
        // no rotating destination and can retire at the first opportunity.
        if index == 3 || !(0x30..0xb8).contains(&address) {
            return true;
        }

        let channel = index + 3 * usize::from(bank & 1);
        let value = s.host.payload;
        if (0x30..=0x90).contains(&row) {
            let operator = usize::from((address >> 2) & 3);
            if slot % 12 != channel + 6 * (operator & 1) {
                return false;
            }
            let op = &mut s.operators[channel + 6 * operator];
            match row {
                0x30 => op.dt_mul = value & 0x7f,
                0x40 => op.tl = value & 0x7f,
                0x50 => op.ks_ar = value & 0xdf,
                0x60 => op.am_dr = value & 0x9f,
                0x70 => op.sr = value & 0x1f,
                0x80 => op.sl_rr = value,
                0x90 => op.ssg = value & 0xf,
                _ => (),
            }
        } else {
            if slot % 6 != channel {
                return false;
            }
            let ch = &mut s.channels[channel];
            match address & 0xfc {
                0xa0 => ch.pitch = u16::from_le_bytes([value, s.pitch_high]),
                0xa4 => s.pitch_high = value & 0x3f,
                0xa8 => ch.special_pitch = u16::from_le_bytes([value, s.special_high]),
                0xac => s.special_high = value & 0x3f,
                0xb0 => {
                    ch.algorithm = value & 7;
                    ch.feedback = (value >> 3) & 7;
                }
                0xb4 => {
                    ch.pan = (value >> 7) | ((value >> 5) & 2);
                    ch.ams = (value >> 4) & 3;
                    ch.pms = value & 7;
                }
                _ => (),
            }
        }
        true
    }

    fn write_mode(&mut self, address: u8, value: u8) {
        let s = &mut self.state;
        match address {
            0x21 => s.test21 = value,
            0x22 => s.lfo_reg = value & 0xf,
            0x24 => s.timer_a.preload = (s.timer_a.preload & 3) | (u16::from(value) << 2),
            0x25 => s.timer_a.preload = (s.timer_a.preload & 0x3fc) | u16::from(value & 3),
            0x26 => s.timer_b.preload = u16::from(value),
            0x27 => s.timer_control = value,
            0x28 => s.key_write = value & 0xf7,
            0x2a => s.dac = (s.dac & 1) | (u16::from(value ^ 0x80) << 1),
            0x2b => s.dac_enabled = value & 0x80 != 0,
            0x2c => {
                s.test2c = value & 0xf8;
                s.dac = (s.dac & 0x1fe) | u16::from((value >> 3) & 1);
            }
            _ => (),
        }
    }

    #[allow(clippy::inline_always)] // Fold slot coordinates into the pipeline.
    #[inline(always)]
    pub(crate) fn sample_key(&mut self, slot: usize) {
        let s = &mut self.state;
        let op = &mut s.operators[slot];
        op.csm = slot % 6 == 2 && s.csm_pulse;
        op.sampled_key = op.manual || op.csm;
        let key = s.key_write;
        let index = usize::from(key & 3);
        let channel = index + 3 * usize::from((key >> 2) & 1);
        if index != 3 && slot == channel {
            for (i, bit) in [4, 6, 5, 7].into_iter().enumerate() {
                s.operators[slot + 6 * i].manual = key & (1 << bit) != 0;
            }
        }
    }

    pub(crate) fn advance_timers(&mut self, slot: usize) {
        let s = &mut self.state;
        let control = s.timer_control;
        let fast = s.test21 & 4 != 0;
        let b_tick = slot == 1 && s.b_divider == 15;
        if slot == 1 {
            s.b_divider = (s.b_divider + 1) & 15;
        }
        let a_edge = slot == 2 && control & 1 != 0 && !s.timer_a.running;
        if slot == 2 {
            let trigger = match self.config.csm_trigger {
                CsmTrigger::Overflow => s.timer_a.carry,
                CsmTrigger::LoadAndOverflow => s.timer_a.carry || a_edge,
            };
            s.csm_pulse = control >> 6 == 2 && trigger;
        }
        s.timer_a.clock(
            slot,
            fast || (slot == 1 && s.timer_a.running),
            control,
            0x400,
        );
        s.timer_b.clock(
            slot,
            fast || (b_tick && s.timer_b.running),
            control >> 1,
            0x100,
        );
        s.timer_control &= !0x30;
    }
}

impl Timer {
    fn clock(&mut self, slot: usize, increment: bool, control: u8, modulus: u16) {
        let load = control & 1 != 0;
        let base = if self.reload {
            self.preload
        } else {
            self.count
        };
        self.flag = control & 0x10 == 0 && (self.flag || (control & 4 != 0 && self.carry));
        self.reload = self.carry || (slot == 2 && load && !self.running);
        if slot == 2 {
            self.running = load;
        }
        let count = base + u16::from(increment);
        self.count = count & (modulus - 1);
        self.carry = count >= modulus;
    }
}
