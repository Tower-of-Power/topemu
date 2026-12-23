// SPDX-License-Identifier: MPL-2.0
use top_state::pod_struct;

use crate::{
    Accessory, AccessoryV1, AccessoryV2, Attachment, Config, Event, NEVER, TH, TR,
    activator::Activator,
    gun::Guns,
    keyboard::{Ps2Keyboard, SaturnKeyboard},
    nibble::{self, Handshake, Mouse, Pins, TapSlot},
    pad::Pad,
    xband::XbandKeyboard,
};

/// Direction nibble, active-low fire on TL, and nibble select on TR.
#[must_use]
pub const fn sms_paddle_pins(position: u8, fire: bool, high: bool) -> u8 {
    let nibble = if high { position >> 4 } else { position & 0x0f };
    nibble | ((!fire as u8) << 4) | ((high as u8) << 5)
}

/// Active-low U/D/L/R/TL/TR levels of a two-button Sega pad, in bits 0–5.
/// The button masks are Up, Down, Left, Right, B (button 1) and C (button 2).
#[must_use]
pub const fn sms_pad_pins(pressed: u16) -> u8 {
    !pressed.to_le_bytes()[0] & 0x3f
}

// Keep the older payloads available for MDIO File migration: v1 is before
// the XBAND keyboard, v2 before the Activator.
macro_rules! peripheral_state {
    ($name:ident, $kind:ty $(, $id:literal => $field:ident : $ty:ty)*) => {
        #[derive(Clone, Copy)]
        pub(crate) struct $name {
            pub(crate) kind: $kind,
            pub(crate) pad: Pad,
            mouse: Mouse,
            handshake: Handshake,
            start: u64,
            keypad: [u8; 10],
            keypad_phase: u8,
            pub(crate) slots: [TapSlot; 4],
            pub(crate) saturn: SaturnKeyboard,
            pub(crate) ps2: Ps2Keyboard,
            guns: Guns,
            $(pub(crate) $field: $ty,)*
        }

        pod_struct!($name {
            1 => kind: $kind, 2 => pad: Pad, 3 => mouse: Mouse, 4 => handshake: Handshake,
            5 => start: u64, 6 => keypad: [u8; 10], 7 => keypad_phase: u8 => 0..21,
            8 => slots: [TapSlot; 4], 9 => saturn: SaturnKeyboard, 10 => ps2: Ps2Keyboard,
            11 => guns: Guns, $($id => $field: $ty,)*
        });
    };
}

peripheral_state!(Peripheral, Accessory, 12 => xband: XbandKeyboard, 13 => activator: Activator);
peripheral_state!(PeripheralV2, AccessoryV2, 12 => xband: XbandKeyboard);
peripheral_state!(PeripheralV1, AccessoryV1);

macro_rules! convert_peripheral {
    ($from:ident => $to:ident, $p:ident, $kind:expr $(, $field:ident: $value:expr)*) => {
        impl From<$from> for $to {
            fn from($p: $from) -> Self {
                Self {
                    kind: $kind,
                    pad: $p.pad,
                    mouse: $p.mouse,
                    handshake: $p.handshake,
                    start: $p.start,
                    keypad: $p.keypad,
                    keypad_phase: $p.keypad_phase,
                    slots: $p.slots,
                    saturn: $p.saturn,
                    ps2: $p.ps2,
                    guns: $p.guns,
                    $($field: $value,)*
                }
            }
        }
    };
}

// The narrowing direction only seeds the value a File read then overwrites.
convert_peripheral!(Peripheral => PeripheralV2, p, AccessoryV2::Empty, xband: p.xband);
convert_peripheral!(PeripheralV2 => PeripheralV1, p, AccessoryV1::Empty);
convert_peripheral!(PeripheralV1 => PeripheralV2, p, p.kind.into(), xband: XbandKeyboard::power());
convert_peripheral!(
    PeripheralV2 => Peripheral, p, p.kind.into(),
    xband: p.xband, activator: Activator::power()
);

impl Peripheral {
    pub(crate) fn attach(attachment: Attachment, at: u64, config: &Config) -> Self {
        let mut handshake = Handshake::power();
        if matches!(
            attachment.kind,
            Accessory::TeamPlayer | Accessory::SegaMouse | Accessory::MegaMouse
        ) && config.nibble_ready != 0
        {
            handshake.tl = false;
            handshake.end(true, at, config.nibble_ready);
        }
        Self {
            kind: attachment.kind,
            pad: Pad::power(attachment.kind == Accessory::Pad6, attachment.held),
            mouse: Mouse::power(attachment.kind == Accessory::MegaMouse),
            handshake,
            start: NEVER,
            keypad: [0; 10],
            keypad_phase: 0,
            slots: core::array::from_fn(|i| {
                TapSlot::power(attachment.sockets[i], attachment.socket_held[i])
            }),
            saturn: SaturnKeyboard::power(),
            ps2: Ps2Keyboard::power(),
            guns: Guns::power(),
            xband: XbandKeyboard::power(),
            activator: Activator::power(),
        }
    }

    /// Dispatch wire changes. Accessory inputs use the resolved TH/TR levels
    /// supplied by the port, with the console drive available for commands.
    pub(crate) fn drive(
        &mut self,
        old: u8,
        new: u8,
        console: Pins,
        floating_th: bool,
        at: u64,
        cfg: &Config,
    ) {
        let th = new & TH != 0;
        match self.kind {
            Accessory::Pad3 | Accessory::Pad6 => self.pad.th(th, floating_th, at, cfg.pad),
            Accessory::SegaMouse
            | Accessory::MegaMouse
            | Accessory::TeamPlayer
            | Accessory::SaturnKeyboard => {
                self.nibble_command(old, new, at, cfg);
            }
            Accessory::TenKey => {
                if th {
                    self.keypad_phase = 0;
                } else if old & TH == 0 && (old ^ new) & TR != 0 {
                    self.keypad_phase = self.keypad_phase.saturating_add(1).min(20);
                }
            }
            Accessory::Menacer => self.guns.menacer_command(console, at, cfg.gun),
            Accessory::Justifier => self.guns.justifier_command(console),
            Accessory::Ps2Low | Accessory::Ps2High => {
                if console.level(1 << self.ps2_shift()) {
                    self.ps2.resume(at, cfg.ps2_half);
                }
            }
            Accessory::XbandKeyboard => self.xband.drive(old, new, console, at),
            Accessory::Activator => self.activator.drive((old ^ new) & TH != 0, console),
            Accessory::Empty | Accessory::SmsPad => (),
        }
    }

    fn nibble_command(&mut self, old: u8, new: u8, at: u64, cfg: &Config) {
        let th = new & TH != 0;
        let tr = nibble::tr(new);
        let mouse = matches!(self.kind, Accessory::SegaMouse | Accessory::MegaMouse);
        let tap = self.kind == Accessory::TeamPlayer;
        if th {
            if self.handshake.selected {
                if mouse {
                    self.mouse.end();
                } else if tap {
                    nibble::tap_finish(&mut self.slots);
                } else {
                    self.saturn.finish(self.handshake.phase);
                }
            }
            if old != new || self.handshake.selected {
                self.start = NEVER;
                let delay = match (mouse, tap, tr) {
                    (true, _, true) => cfg.nibble_ready,
                    (_, true, _) => cfg.tap_end,
                    _ => 0,
                };
                self.handshake.end(tr, at, delay);
            }
        } else if old & TH != 0 && tr && self.handshake.tl {
            self.handshake.select(at, 0);
            if tap {
                self.start = crate::deadline(at, cfg.tap_start);
            } else if !mouse {
                self.saturn.select();
            }
        } else if self.handshake.selected {
            let (delay, end) = if mouse {
                (
                    cfg.mouse_ack
                        .get(usize::from(self.handshake.phase))
                        .copied()
                        .unwrap_or(0),
                    8,
                )
            } else if tap {
                (cfg.tap_ack, nibble::tap_end(&self.slots))
            } else {
                (cfg.keyboard_ack, 12)
            };
            self.handshake.request(tr, at, delay, end);
        }
    }

    pub(crate) fn next(&self) -> u64 {
        self.pad
            .next()
            .min(self.handshake.next)
            .min(self.start)
            .min(self.ps2.next)
            .min(self.guns.next())
            .min(self.xband.next())
    }

    pub(crate) fn tick(&mut self, at: u64, console: Pins, cfg: &Config) {
        self.pad.tick(at);
        if self.start == at {
            self.start = NEVER;
        }
        if self.handshake.tick(at) {
            match self.kind {
                Accessory::SegaMouse | Accessory::MegaMouse => {
                    if self.handshake.phase == 3 {
                        self.mouse.sample();
                    }
                }
                Accessory::TeamPlayer => nibble::tap_ack(&mut self.slots, self.handshake.phase),
                Accessory::Empty
                | Accessory::Pad3
                | Accessory::Pad6
                | Accessory::SmsPad
                | Accessory::SaturnKeyboard
                | Accessory::Ps2Low
                | Accessory::Ps2High
                | Accessory::TenKey
                | Accessory::Menacer
                | Accessory::Justifier
                | Accessory::XbandKeyboard
                | Accessory::Activator => (),
            }
        }
        let inhibit = !console.level(1 << self.ps2_shift());
        self.ps2.tick(at, cfg.ps2_half, inhibit);
        self.guns.tick(at);
        self.xband.tick(at);
    }

    const fn ps2_shift(&self) -> u8 {
        if matches!(self.kind, Accessory::Ps2High) {
            2
        } else {
            0
        }
    }

    pub(crate) fn pins(&self, console: Pins) -> Pins {
        let phase = self.handshake.phase;
        let nibble = match self.kind {
            Accessory::SegaMouse | Accessory::MegaMouse => match (self.handshake.selected, phase) {
                (false, _) => 0,
                (true, 0) => 11,
                (true, 1 | 2) => 15,
                (true, _) => self.mouse.nibble(usize::from(phase - 3)),
            },
            Accessory::TeamPlayer => {
                if self.handshake.selected && self.start == NEVER {
                    nibble::tap_nibble(&self.slots, phase)
                } else {
                    3
                }
            }
            Accessory::SaturnKeyboard => self.saturn.nibble(phase),
            Accessory::Pad3 | Accessory::Pad6 => return Pins::new(0x3f, self.pad.parallel()),
            Accessory::SmsPad => return Pins::new(0x3f, sms_pad_pins(self.pad.pressed)),
            Accessory::Ps2Low | Accessory::Ps2High => return self.ps2.pins(self.ps2_shift()),
            Accessory::TenKey => {
                return Pins::new(
                    15,
                    if console.level(TH) {
                        15
                    } else {
                        nibble::keypad(self.keypad, self.keypad_phase, console.level(TR))
                    },
                );
            }
            Accessory::Menacer => return self.guns.menacer_pins(),
            Accessory::Justifier => return self.guns.justifier_pins(console),
            Accessory::XbandKeyboard => return self.xband.pins(console),
            Accessory::Activator => return self.activator.pins(console),
            Accessory::Empty => return Pins::OPEN,
        };
        Pins::nibble(self.handshake, nibble)
    }

    pub(crate) fn event(&mut self, event: Event, at: u64, cfg: &Config) -> bool {
        match event {
            Event::Pad(pressed) => {
                if !self.kind.is_pad() {
                    return false;
                }
                self.pad.pressed = pressed;
            }
            Event::TapPad { socket, pressed } => {
                let Some(slot) = self.slots.get_mut(usize::from(socket)) else {
                    return false;
                };
                if self.kind != Accessory::TeamPlayer || !slot.kind.is_pad() {
                    return false;
                }
                slot.pad.pressed = pressed;
            }
            Event::Mouse {
                socket,
                dx,
                dy,
                buttons,
            } => {
                let mouse = match self.kind {
                    Accessory::SegaMouse | Accessory::MegaMouse if socket == 0 => &mut self.mouse,
                    Accessory::TeamPlayer => {
                        let Some(slot) = self.slots.get_mut(usize::from(socket)) else {
                            return false;
                        };
                        if !slot.kind.is_mouse() {
                            return false;
                        }
                        &mut slot.mouse
                    }
                    _ => return false,
                };
                mouse.motion(dx, dy, buttons);
            }
            Event::SaturnKey { code, down } => {
                return self.kind == Accessory::SaturnKeyboard && self.saturn.key(code, down);
            }
            Event::XbandKey(scan) => {
                return self.kind == Accessory::XbandKeyboard && self.xband.key(scan);
            }
            Event::SaturnLeds(leds) => {
                if self.kind != Accessory::SaturnKeyboard {
                    return false;
                }
                self.saturn.leds = leds & 7;
            }
            Event::Ps2Byte(code) => {
                return matches!(self.kind, Accessory::Ps2Low | Accessory::Ps2High)
                    && self.ps2.byte(code, at, cfg.ps2_half);
            }
            Event::TenKey(bytes) => {
                if self.kind != Accessory::TenKey {
                    return false;
                }
                self.keypad = bytes;
            }
            Event::Activator(sensors) => {
                if self.kind != Accessory::Activator {
                    return false;
                }
                self.activator.sensors = sensors;
            }
            Event::Gun { secondary, input } => {
                if !(self.kind == Accessory::Justifier
                    || self.kind == Accessory::Menacer && !secondary)
                {
                    return false;
                }
                self.guns.input(secondary, input);
            }
            Event::Attach(_)
            | Event::ExternalLines { .. }
            | Event::Receive { .. }
            | Event::EaAttach { .. }
            | Event::EaPad { .. }
            | Event::DiskDetect(_)
            | Event::ConverterPause(_) => return false,
        }
        true
    }

    pub(crate) fn gun_target(&self, y: u16, timing: crate::GunTiming) -> Option<u16> {
        match self.kind {
            Accessory::Menacer => self.guns.target(true, y, timing),
            Accessory::Justifier => self.guns.target(false, y, timing),
            Accessory::Empty
            | Accessory::Pad3
            | Accessory::Pad6
            | Accessory::SmsPad
            | Accessory::SegaMouse
            | Accessory::MegaMouse
            | Accessory::TeamPlayer
            | Accessory::SaturnKeyboard
            | Accessory::Ps2Low
            | Accessory::Ps2High
            | Accessory::TenKey
            | Accessory::XbandKeyboard
            | Accessory::Activator => None,
        }
    }
    pub(crate) fn beam(&mut self, x: u16, y: u16, at: u64, cfg: &Config) {
        if self.gun_target(y, cfg.gun) == Some(x) {
            self.guns
                .detect(self.kind == Accessory::Menacer, at, cfg.gun);
        }
    }
}
