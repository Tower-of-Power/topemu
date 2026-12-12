// SPDX-License-Identifier: MPL-2.0
use top_state::{Pod, pod_struct};

use crate::{
    Accessory, Attachment, Config, Event, NEVER, TH, TL, TR, deadline,
    nibble::Pins,
    peripheral::Peripheral,
    uart::{SIN, SOUT, Uart},
};

#[derive(Clone, Copy)]
pub(crate) struct History {
    pub(crate) current: u8,
    prev: u8,
    pub(crate) changed: u64,
}

pod_struct!(History { 1 => current: u8, 2 => prev: u8, 3 => changed: u64 });

impl History {
    pub(crate) const fn new(value: u8, at: u64) -> Self {
        Self {
            current: value,
            prev: value,
            changed: at,
        }
    }

    pub(crate) fn set(&mut self, value: u8, at: u64) {
        if self.current != value {
            if self.changed != at {
                self.prev = self.current;
            }
            self.current = value;
            self.changed = at;
        }
    }

    pub(crate) const fn sample(self, at: u64) -> u8 {
        if at > self.changed {
            self.current
        } else {
            self.prev
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Port<P = Peripheral> {
    pub(crate) data: u8,
    pub(crate) control: u8,
    pub(crate) uart: Uart,
    pub(crate) peripheral: P,
    external: Pins,
    received: u8,
    rise: [u64; 7],
    commands: u8,
    th_release: u64,
    command_at: u64,
    last_console: Pins,
}

pod_struct!([P: Pod + Copy] Port<P> {
    1 => data: u8, 2 => control: u8, 3 => uart: Uart, 4 => peripheral: P,
    5 => external: Pins, 6 => received: u8, 7 => rise: [u64; 7], 8 => commands: u8,
    9 => th_release: u64, 10 => command_at: u64, 11 => last_console: Pins,
});

impl<P> Port<P> {
    pub(crate) fn convert<Q: From<P>>(self) -> Port<Q> {
        Port {
            data: self.data,
            control: self.control,
            uart: self.uart,
            peripheral: self.peripheral.into(),
            external: self.external,
            received: self.received,
            rise: self.rise,
            commands: self.commands,
            th_release: self.th_release,
            command_at: self.command_at,
            last_console: self.last_console,
        }
    }
}

impl Port {
    pub(crate) fn power(at: u64, cfg: &Config) -> Self {
        Self {
            data: 0x7f,
            control: 0,
            uart: Uart::power(),
            peripheral: Peripheral::attach(Attachment::single(Accessory::Empty, 0), at, cfg),
            external: Pins::OPEN,
            received: 0x7f,
            rise: [NEVER; 7],
            commands: TH | TR,
            th_release: NEVER,
            command_at: NEVER,
            last_console: Pins::OPEN,
        }
    }

    pub(crate) fn pbc_control(&mut self, value: u8) {
        self.control = ((!value & 3) << 5) & (TR | TH);
        self.data = (self.data & !(TR | TH)) | ((value & 0x30) << 1);
    }

    pub(crate) fn pbc_pins(&self) -> u8 {
        let console = self.console();
        let th = console.level(TH);
        let pads = match self.peripheral.kind {
            Accessory::Pad3 => self.peripheral.pad.parallel_with_th(th),
            Accessory::SmsPad => crate::sms_pad_pins(self.peripheral.pad.pressed),
            _ => 0x3f,
        };
        // ADR-0015 Q-7 / U-0454: export outputs read back the driven TH/TR.
        pbc_export_readback(console, pads | (u8::from(th) << 6))
    }

    pub(crate) fn console(&self) -> Pins {
        let mut mask = self.control & 0x7f;
        let mut high = self.data;
        if self.uart.config & SIN != 0 {
            mask &= !TR;
        }
        if self.uart.config & SOUT != 0 {
            mask |= TL;
            high = (high & !TL) | (u8::from(self.uart.tl()) << 4);
        }
        Pins::new(mask, high)
    }

    // Commands on physical pins are observed once after all writes at this
    // tick. A low and a high written at the same tick cannot clock a pad.
    pub(crate) fn command(&mut self, at: u64, cfg: &Config, apply_due: bool) {
        let console = self.console();
        let cable = combine(self.external, console);
        let old = self.commands;
        let mut new = (cable.high | !cable.mask) & (TH | TR);
        let console_changed = console != self.last_console;
        if !apply_due {
            if console_changed || new != old {
                self.command_at = at;
            }
            return;
        }
        if self.command_at != at && self.th_release != at && !console_changed {
            return;
        }
        self.command_at = NEVER;
        self.last_console = console;
        let released = cable.mask & TH == 0 && old & TH == 0;
        if released && cfg.pad.released_th != 0 && self.th_release != at {
            if self.th_release == NEVER {
                self.th_release = deadline(at, cfg.pad.released_th);
            }
            new &= !TH;
        } else {
            self.th_release = NEVER;
        }
        self.commands = new;
        self.peripheral
            .drive(old, new, console, cable.mask & TH == 0, at, cfg);
    }

    pub(crate) fn th_floating(&self) -> bool {
        (self.control | self.external.mask) & TH == 0
    }

    pub(crate) const fn command_th(&self) -> bool {
        self.commands & TH != 0
    }

    pub(crate) fn resolve(&mut self, override_pins: Option<Pins>, pullup: [u32; 7], at: u64) {
        let console = self.console();
        let accessory = override_pins.unwrap_or_else(|| self.peripheral.pins(console));
        let device_mask = self.external.mask | accessory.mask;
        let lows = (self.external.mask & !self.external.high) | (accessory.mask & !accessory.high);
        let device = Pins::new(device_mask, !lows);
        let pins = combine(device, console);
        for (index, (rise, delay)) in self.rise.iter_mut().zip(pullup).enumerate() {
            let bit = 1 << index;
            if !pins.level(bit) {
                self.received &= !bit;
                *rise = NEVER;
            } else if pins.mask & bit != 0 || delay == 0 {
                self.received |= bit;
                *rise = NEVER;
            } else if self.received & bit == 0 && *rise == NEVER {
                *rise = deadline(at, delay);
            }
        }
    }

    pub(crate) const fn data_read(&self) -> u8 {
        self.data & 0x80 | self.received
    }

    pub(crate) const fn interrupt(&self) -> bool {
        self.control & 0x80 != 0 && self.received & TH == 0 || self.uart.interrupt()
    }

    pub(crate) fn next(&self) -> u64 {
        self.peripheral
            .next()
            .min(self.uart.next)
            .min(self.th_release)
            .min(self.command_at)
            .min(self.rise.iter().copied().min().unwrap_or(NEVER))
    }

    pub(crate) fn tick(&mut self, at: u64, cfg: &Config) {
        for (index, rise) in self.rise.iter_mut().enumerate() {
            if *rise == at {
                self.received |= 1 << index;
                *rise = NEVER;
            }
        }
        if self.uart.next == at {
            self.uart.tick(at, cfg.identity.pal);
        }
        self.peripheral.tick(at, self.console(), cfg);
    }

    pub(crate) fn event(&mut self, event: Event, at: u64, cfg: &Config) -> bool {
        match event {
            Event::Attach(attachment) => {
                self.peripheral = Peripheral::attach(attachment, at, cfg);
                self.commands = TH | TR;
                self.th_release = NEVER;
                self.command_at = at;
            }
            Event::ExternalLines { mask, high } => self.external = Pins::new(mask & 0x7f, high),
            Event::Receive { data, error } => self.uart.receive(data, error),
            _ => return self.peripheral.event(event, at, cfg),
        }
        true
    }
}

fn combine(device: Pins, console: Pins) -> Pins {
    Pins::new(
        device.mask | console.mask,
        device.high & !console.mask | console.high,
    )
}

fn pbc_export_readback(console: Pins, sampled: u8) -> u8 {
    (sampled & !console.mask) | console.high
}
