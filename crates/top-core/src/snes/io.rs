// SPDX-License-Identifier: MPL-2.0
//! 5A22 interrupt timing and controller shift registers (board §§5–6).

use super::{SnesPeripheral, peripheral::Peripheral, ppu::Raster};
use top_state::pod_struct;

#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Independent hardware latches.
pub(super) struct Io {
    pub(super) enable: u8,
    pub(super) wrio: u8,
    pub(super) h_target: u16,
    pub(super) v_target: u16,
    h_counter: u16,
    v_counter: u16,
    pub(super) nmi: bool,
    pub(super) nmi_pending: bool,
    pub(super) irq: bool,
    pub(super) irq_pin: bool,
    irq_match: bool,
    irq_at: Option<u64>,
    manual: bool,
    auto_strobe: bool,
    pub(super) busy: bool,
    joy_at: Option<u64>,
    joy_step: u8,
    sampled: [u8; 2],
    pub(super) pad: [Option<u16>; 2],
    shift: [u16; 2],
    pub(super) joy: [u16; 4],
    pub(super) multitap: bool,
    pub(super) tap_pad: [Option<u16>; 4],
    tap_shift: [u16; 4],
    pub(super) peripherals: [Peripheral; 2],
}

pod_struct!(Io {
    1 => enable: u8, 2 => wrio: u8, 3 => h_target: u16, 4 => v_target: u16,
    5 => h_counter: u16, 6 => v_counter: u16, 7 => nmi: bool, 8 => nmi_pending: bool,
    9 => irq: bool, 10 => irq_pin: bool, 11 => irq_match: bool, 12 => irq_at: Option<u64>,
    13 => manual: bool, 14 => auto_strobe: bool, 15 => busy: bool,
    16 => joy_at: Option<u64>, 17 => joy_step: u8, 18 => sampled: [u8; 2],
    19 => pad: [Option<u16>; 2], 20 => shift: [u16; 2], 21 => joy: [u16; 4],
    22 => multitap: bool, 23 => tap_pad: [Option<u16>; 4], 24 => tap_shift: [u16; 4],
    25 => peripherals: [Peripheral; 2],
});

impl Default for Io {
    fn default() -> Self {
        Self {
            enable: 0,
            wrio: 0xff,
            h_target: 511,
            v_target: 511,
            h_counter: 0,
            v_counter: 0,
            nmi: false,
            nmi_pending: false,
            irq: false,
            irq_pin: false,
            irq_match: false,
            irq_at: None,
            manual: false,
            auto_strobe: false,
            busy: false,
            joy_at: None,
            joy_step: 0,
            sampled: [0; 2],
            pad: [Some(0); 2],
            shift: [0; 2],
            joy: [0; 4],
            multitap: false,
            tap_pad: [Some(0); 4],
            tap_shift: [0; 4],
            peripherals: [Peripheral::default(); 2],
        }
    }
}

impl Io {
    pub(super) fn valid(self, master: u64) -> bool {
        let [p1, p2] = self.peripherals.map(|p| p.kind);
        matches!(p1, SnesPeripheral::Pad | SnesPeripheral::Mouse)
            && p2 != SnesPeripheral::Multitap
            && (!self.multitap || p2 == SnesPeripheral::Pad)
            && self.h_target <= 511
            && self.v_target <= 511
            && self.h_counter <= 340
            && self.v_counter <= 312
            && self.joy_step <= 34
            && self.sampled.iter().all(|bits| *bits <= 3)
            && [self.irq_at, self.joy_at]
                .into_iter()
                .flatten()
                .all(|at| at >= master && at >= 4)
    }

    pub(super) fn reset(&mut self) {
        *self = Self {
            wrio: self.wrio,
            h_target: self.h_target,
            v_target: self.v_target,
            joy: self.joy,
            pad: self.pad,
            shift: self.shift,
            multitap: self.multitap,
            tap_pad: self.tap_pad,
            tap_shift: self.tap_shift,
            peripherals: self.peripherals,
            ..Self::default()
        };
    }

    pub(super) const fn has_light_gun(&self) -> bool {
        matches!(
            self.peripherals[1].kind,
            SnesPeripheral::SuperScope | SnesPeripheral::Justifier | SnesPeripheral::DualJustifier
        )
    }

    pub(super) fn max_idle_skip(&self, raster: Raster, now: u64) -> u16 {
        if raster.h < 10 {
            return 0;
        }
        let mut limit = u16::MAX;
        if let Some(at) = self.irq_at {
            let first_edge = at.saturating_sub(4);
            if now >= first_edge {
                return 0;
            }
            limit = limit.min(u16::try_from(first_edge - now).unwrap_or(u16::MAX));
        }
        if let Some(at) = self.joy_at {
            if now >= at {
                return 0;
            }
            limit = limit.min(u16::try_from(at - now).unwrap_or(u16::MAX));
        }
        let enabled = self.enable & 0x30;
        match enabled {
            0x00 => {
                if self.irq_match {
                    return 0;
                }
            }
            0x20 => {
                if self.irq_match != (self.v_counter == self.v_target) {
                    return 0;
                }
            }
            _ => {
                if enabled == 0x30 && self.v_counter != self.v_target {
                    if self.irq_match {
                        return 0;
                    }
                } else if self.irq_match || self.h_counter == self.h_target {
                    return 0;
                } else if self.h_counter < self.h_target {
                    let ticks_needed = u32::from(self.h_target - self.h_counter);
                    let cur_ticks = u32::from(raster.h + 2) / 4;
                    let safe_new_h = (cur_ticks + ticks_needed - 1) * 4 + 1;
                    let max_h_skip = u16::try_from(safe_new_h.saturating_sub(u32::from(raster.h)))
                        .unwrap_or(u16::MAX);
                    limit = limit.min(max_h_skip);
                }
            }
        }
        limit
    }

    pub(super) fn advance_h_counter(&mut self, old_h: u16, new_h: u16) {
        debug_assert!(old_h >= 10 && new_h >= old_h);
        self.h_counter += ((new_h + 2) / 4) - ((old_h + 2) / 4);
    }

    pub(super) fn tick_light_gun(&self, raster: &mut Raster) -> bool {
        // Calibrated targets are before the long dots; H is in master clocks.
        if self.wrio & 0x80 != 0
            && raster.h % 4 == 0
            && self.peripherals[1].latch_target(raster.display_end)
                == Some([raster.h / 4, raster.v])
        {
            raster.latch();
            true
        } else {
            false
        }
    }

    pub(super) fn tick(&mut self, raster: Raster, now: u64) {
        if let Some(at) = self.irq_at {
            if at - 4 == now {
                self.irq = true;
            }
            if at == now {
                self.irq_at = None;
                self.irq_pin = true;
            }
        }
        if raster.h == 0 && raster.v == raster.display_end {
            self.joy_at = Some((now + 130).next_multiple_of(256) - 128);
            self.joy_step = 0;
        }
        if self.joy_at == Some(now) {
            self.poll_step(now, raster.display_end);
        }
        if raster.h % 4 != 2 {
            return;
        }
        match raster.h {
            2 => {
                self.h_counter += 1;
                if raster.v == 0 {
                    self.v_counter = 0;
                    self.nmi = false;
                } else if raster.v == raster.display_end {
                    self.nmi = true;
                }
            }
            6 => {
                self.h_counter = 0;
                self.v_counter = raster.v;
                if raster.v == raster.display_end && self.enable & 0x80 != 0 {
                    self.nmi_pending = true;
                }
            }
            10 => {}
            _ => self.h_counter += 1,
        }
        self.compare(raster.h, now);
    }

    pub(super) fn compare(&mut self, h: u16, now: u64) {
        let enabled = self.enable & 0x30;
        let level = enabled != 0
            && (enabled & 0x10 == 0 || self.h_counter == self.h_target)
            && (enabled & 0x20 == 0 || self.v_counter == self.v_target);
        if level && !self.irq_match {
            let delay = if enabled & 0x10 != 0 && h == 6 { 12 } else { 8 };
            self.irq_at = Some(now + delay);
        }
        self.irq_match = level;
    }

    pub(super) fn ack_irq(&mut self) {
        if self.irq_at.is_none() {
            self.irq = false;
            self.irq_pin = false;
        }
    }

    pub(super) fn write_enable(&mut self, value: u8, raster: Raster, now: u64) {
        if value & !self.enable & 0x80 != 0 && self.nmi {
            // The core receives the retained edge at its next legal sample.
            self.nmi_pending = true;
        }
        self.enable = value & 0xb1;
        if value & 0x30 == 0 {
            self.irq = false;
            self.irq_pin = false;
            self.irq_at = None;
        }
        if self.joy_at.is_some() {
            match self.joy_step {
                1 | 2 => self.set_strobe(self.manual, value & 1 != 0, raster.display_end),
                3..=34 if value & 1 == 0 => self.finish_poll(raster.display_end),
                _ => {}
            }
        }
        self.compare(raster.h, now);
    }

    fn set_strobe(&mut self, manual: bool, auto: bool, display_end: u16) {
        let strobe = manual || auto;
        if (self.manual || self.auto_strobe) != strobe {
            self.shift = self.pad.map(|pad| pad.unwrap_or(0));
            self.tap_shift = self.tap_pad.map(|pad| pad.unwrap_or(0));
            if !strobe {
                for peripheral in &mut self.peripherals {
                    peripheral.latch(display_end);
                }
            }
        }
        self.manual = manual;
        self.auto_strobe = auto;
    }

    pub(super) fn manual_strobe(&mut self, active: bool, display_end: u16) {
        self.set_strobe(active, self.auto_strobe, display_end);
    }

    pub(super) fn bit(&self, port: usize) -> u8 {
        if port == 1 && self.multitap {
            if self.manual || self.auto_strobe {
                // Super Multitap presence ID while OUT0 is high: D1=1, D0=0.
                return 0x02;
            }
            let base = if self.wrio & 0x80 != 0 { 0 } else { 2 };
            let d0 = self.tap_shift[base].to_be_bytes()[0] >> 7;
            let d1 = self.tap_shift[base + 1].to_be_bytes()[0] >> 7;
            return (d1 << 1) | d0;
        }
        if self.peripherals[port].kind != SnesPeripheral::Pad {
            return self.peripherals[port].bit(self.manual || self.auto_strobe);
        }
        if self.manual || self.auto_strobe {
            self.pad[port].map_or(0, |pad| pad.to_be_bytes()[0] >> 7)
        } else {
            self.shift[port].to_be_bytes()[0] >> 7
        }
    }

    pub(super) fn clock(&mut self, port: usize) -> u8 {
        if port == 1 && self.multitap {
            let base = if self.wrio & 0x80 != 0 { 0 } else { 2 };
            if self.manual || self.auto_strobe {
                // Provisional rule (ADR-0028 Cross-spec reconciliation, U-1590):
                // clock the selected pair while keeping OUT0 reload, return ID bits `10`.
                for idx in [base, base + 1] {
                    self.tap_shift[idx] = self.tap_pad[idx].unwrap_or(0);
                }
                return 0x02;
            }
            let bits = self.bit(1);
            for idx in [base, base + 1] {
                self.tap_shift[idx] =
                    (self.tap_shift[idx] << 1) | u16::from(self.tap_pad[idx].is_some());
            }
            return bits;
        }
        if self.peripherals[port].kind != SnesPeripheral::Pad {
            return self.peripherals[port].clock(self.manual || self.auto_strobe);
        }
        let bit = self.bit(port);
        if !(self.manual || self.auto_strobe) {
            self.shift[port] = (self.shift[port] << 1) | u16::from(self.pad[port].is_some());
        }
        bit
    }

    fn finish_poll(&mut self, display_end: u16) {
        self.joy_at = None;
        self.busy = false;
        self.set_strobe(self.manual, false, display_end);
    }

    fn poll_step(&mut self, now: u64, display_end: u16) {
        self.joy_at = Some(now + 128);
        match self.joy_step {
            0 => self.set_strobe(self.manual, self.enable & 1 != 0, display_end),
            1 if self.enable & 1 != 0 => {
                self.busy = true;
                self.joy = [0; 4];
            }
            1 => self.finish_poll(display_end),
            2 => self.set_strobe(self.manual, false, display_end),
            odd if odd & 1 != 0 => self.sampled = [self.clock(0), self.clock(1)],
            even => {
                self.joy[0] = (self.joy[0] << 1) | u16::from(self.sampled[0] & 1);
                self.joy[1] = (self.joy[1] << 1) | u16::from(self.sampled[1] & 1);
                self.joy[2] = (self.joy[2] << 1) | u16::from((self.sampled[0] >> 1) & 1);
                self.joy[3] = (self.joy[3] << 1) | u16::from((self.sampled[1] >> 1) & 1);
                if even == 34 {
                    self.finish_poll(display_end);
                }
            }
        }
        if self.joy_at.is_some() {
            self.joy_step += 1;
        }
    }
}
