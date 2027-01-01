// SPDX-License-Identifier: MPL-2.0
use crate::state::Timer;
use crate::{CsmTrigger, Opn2, Variant};

impl Opn2 {
    /// Assert the port write strobe. The chip samples the shared input
    /// bus on the next slot. Port selects are decoded on their low two bits:
    /// even offsets are address strobes, odd offsets data strobes, and the
    /// bank bit comes from bit 1 of the port (offset 2/3 = Part II). The
    /// slot API accepts a given strobe kind on the first sampled-high slot
    /// only and needs a sampled-low slot to rearm that kind; there is no
    /// queue for multiple input transitions within a slot (die-derived
    /// model, `hw-measured` schedule; see the crate header, note 2).
    pub fn write(&mut self, port: u8, data: u8) {
        let host = &mut self.state.host;
        host.input = (u16::from(port & 2) << 7) | u16::from(data);
        if port & 1 == 0 {
            host.address_strobe = true;
        } else {
            host.data_strobe = true;
        }
    }

    /// Status/diagnostic read (crate header, notes 1 and 8). Live only at
    /// port 0 on the discrete YM2612 profile, at all ports on YM3438
    /// (`Config::all_status_ports`). A read does not acknowledge an
    /// overflow and never returns the selected register. Unsupported
    /// addresses return the retained status byte until its retention
    /// expires (300,000 slots YM2612, 40,000,000 slots YM3438 restricted
    /// decode), then zero. With `$21.6` set, the diagnostic byte replaces
    /// busy and both timer flags: bit 7 of `$21` selects the word's low
    /// byte, bit 14 is the EG diagnostic source (`$21.0`), bit 15 the
    /// phase serializer low bit, bits 13:9/8:0 the operator result (or,
    /// with `$2C.4`, zero/the latched channel output). The operator result
    /// selected is for the upcoming processing slot minus six, modulo 24.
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
            self.stamp_status_read(0);
        }
        let s = &self.state;
        if s.host.retention == 0 {
            0
        } else {
            s.host.status
        }
    }

    /// Count the retention from a live status read `slots` slots ago. For a
    /// board that read the same byte then, see [`Opn2::still_status`].
    pub fn stamp_status_read(&mut self, slots: u64) {
        let full: u32 = match self.config.variant {
            Variant::Ym2612 => 300_000,
            Variant::Ym3438 => 40_000_000,
        };
        let gone = u32::try_from(slots).unwrap_or(u32::MAX);
        self.state.host.retention = full.saturating_sub(gone);
    }

    /// Phase 2: sample the strobes and advance the busy chain. Any newly
    /// sampled data strobe sets the busy latch; the five-bit counter keeps
    /// counting while busy, and a strobe accepted on its wrap continues
    /// busy for a further 32 slots (crate header, note 2).
    #[inline]
    pub(crate) fn sample_host(&mut self) {
        let host = &mut self.state.host;
        host.busy = host.busy_latch;
        host.busy_count = (host.busy_count + u8::from(host.busy_latch)) & 31;
        host.busy_latch =
            (host.busy_latch && host.busy_count != 0) || (host.data_strobe && !host.data_high);
    }

    /// Phase 7: first give the old pending write its rotating commit
    /// opportunity, then accept new strobes. An address strobe cancels the
    /// pending write and arms only a nonzero-upper-nibble selection; a data
    /// strobe with an armed selection captures the payload (a data strobe
    /// with no armed address starts busy but captures nothing). Global
    /// writes (selected bank 0 and Part I data, i.e. neither input bit 8
    /// set) go to `write_mode` immediately at strobe acceptance. In the
    /// FC1004 gate model the FM payload instead sits in a separate data
    /// latch clocked on data strobes. See the crate header, note 2.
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

    /// Deposit the pending write when the slot matches its row: channel
    /// rows (`$A0`–`$B7`) at slot ≡ J+3B (mod 6), operator rows
    /// (`$30`–`$90`) at slot ≡ J+3B (mod 12) for O1/O2 or 6+J+3B (mod 12)
    /// for O3/O4, each paired operator being a separate write select.
    /// Field masks are the register map in the crate header. Holes
    /// (channel index 3) and addresses outside `$30`–`$B7` retire at the
    /// first opportunity. Successive data writes may replace the pending
    /// value before the match. Pitch rows: `$A0` commits the shared normal
    /// high latch, `$A4` only updates it, `$A8`/`$AC` likewise for the
    /// special latch (discrete-part sharing is U-0152).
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

    /// Part I global writes (`$21`–`$2C`, crate header register map).
    /// `$24`/`$25` edit independent parts of Timer A's preload. `$28`
    /// stores the key request masked of the unused bit 3. `$2A` stores
    /// `(D ^ $80) << 1` over DAC bits 8:1, preserving the bit 0 from
    /// `$2C.3`; `$2C` stores bits 7:3 only (2:1:0 unused) and refreshes DAC
    /// bit 0 from its bit 3. Test-register bit effects are in the crate
    /// header, note 8. Unlisted globals have no decoded effect.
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
    /// Phase 2 key sampling for operator `slot`: the sampled key is the
    /// manual `$28` request OR the CSM marker (CH3 slots only, i.e.
    /// `slot % 6 == 2`). Manual keys are copied from a matching `$28`
    /// selection at slots 0–5, but the current slot samples its requested
    /// key before that copy, so a same-slot selection takes effect next
    /// visit. Rewriting an already-high key makes no new edge; an off/on
    /// pair never presenting off at the sample point cannot retrigger.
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

    /// Timer slot rules (crate header, note 9). At slot 1 the free-running
    /// four-bit B prescaler advances (wrap qualifies that slot's B
    /// increment) and running timers increment, A every frame, B every
    /// 16th frame. At slot 2 each timer samples its load/run bit: 0→1
    /// requests reload, 1→0 stops regular increments (the die model holds
    /// the stopped count; the FC1004 gate model zeros it — normal restart
    /// reloads either way). A reload request from the preceding slot
    /// selects the preload before any increment; the other reload source
    /// is the preceding slot's carry, so a normal carry at slot 1 loads
    /// the current preload at slot 3. With `$21.2` set, increments can
    /// occur even if stopped. CSM: at slot 2 the discrete profile takes
    /// Timer A's carry only, the die/FC1004 profile also the load edge;
    /// the pulse is held to the next slot 2, sampled per CH3 operator at
    /// its own slot, and does not depend on flag-enable/clear bits.
    /// Leaving CSM mode clears the pulse at the next slot 2 sample.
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
