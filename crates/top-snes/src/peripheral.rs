// SPDX-License-Identifier: MPL-2.0
//! SNES Mouse, Super Scope and Konami Justifier (board §§7–9).
//!
//! See [the board specification](super::sys) for the serial bit layouts,
//! latch calibration, known unknowns U-1591 through U-1594 and references.

use top_state::{pod_enum, pod_struct};

/// Controller port attachment. Multitap and light guns require port 2.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SnesPeripheral {
    #[default]
    Pad,
    Multitap,
    Mouse,
    SuperScope,
    Justifier,
    DualJustifier,
}

pod_enum!(SnesPeripheral: u8 {
    Pad = 0, Multitap = 1, Mouse = 2, SuperScope = 3, Justifier = 4, DualJustifier = 5
});

/// Raw relative counts and button levels for a Mouse (bit 0 left, bit 1 right).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnesMouseInput {
    pub dx: i32,
    pub dy: i32,
    pub buttons: u8,
}

/// The input of a host that has reported nothing.
impl Default for SnesMouseInput {
    fn default() -> Self {
        Self::IDLE
    }
}

impl SnesMouseInput {
    /// No movement and no button held.
    pub const IDLE: Self = Self {
        dx: 0,
        dy: 0,
        buttons: 0,
    };
}

pod_struct!(SnesMouseInput {
    1 => dx: i32, 2 => dy: i32, 3 => buttons: u8,
});

/// Light-gun aim in 256-column beam coordinates, or `None` if offscreen.
/// Buttons start at bit 0 in report order (Fire/Cursor/Turbo/Pause for Scope,
/// Trigger/Start for each Justifier).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnesGunInput {
    pub aim: Option<[u16; 2]>,
    pub buttons: u8,
}

/// The input of a host that has reported nothing.
impl Default for SnesGunInput {
    fn default() -> Self {
        Self::IDLE
    }
}

impl SnesGunInput {
    /// Aimed away from the screen with no button held.
    pub const IDLE: Self = Self {
        aim: None,
        buttons: 0,
    };
}

pod_struct!(SnesGunInput {
    1 => aim: Option<[u16; 2]>, 2 => buttons: u8,
});

#[derive(Clone, Copy)]
pub struct Peripheral {
    pub kind: SnesPeripheral,
    pub guns: [SnesGunInput; 2],
    pub mouse: SnesMouseInput,
    shift: u32,
    sensitivity: u8,
    directions: [bool; 2],
    scope_previous: u8,
    turbo: bool,
    pink_active: bool,
}

pod_struct!(Peripheral {
    1 => kind: SnesPeripheral, 2 => guns: [SnesGunInput; 2], 3 => mouse: SnesMouseInput,
    4 => shift: u32, 5 => sensitivity: u8 => 0..3, 6 => directions: [bool; 2],
    7 => scope_previous: u8, 8 => turbo: bool, 9 => pink_active: bool,
});

impl Peripheral {
    /// Port at power-on with a standard pad, which uses none of the state
    /// below. [`Self::set_kind`] starts any other attachment.
    pub const COLD: Self = Self {
        kind: SnesPeripheral::Pad,
        guns: [SnesGunInput::IDLE; 2],
        mouse: SnesMouseInput::IDLE,
        shift: 0,
        // Slow. The start-up state of the Mouse controller is part of U-1591.
        sensitivity: 0,
        directions: [false; 2],
        // No Super Scope button was down and Turbo is off.
        scope_previous: 0,
        turbo: false,
        // The first latch toggles this, so it selects the pink gun
        // (U-1593).
        pink_active: false,
    };

    pub fn set_kind(&mut self, kind: SnesPeripheral) {
        if self.kind != kind {
            *self = Self {
                kind,
                shift: u32::MAX,
                ..Self::COLD
            };
        }
    }

    pub fn mouse_input(&mut self, input: SnesMouseInput) {
        self.mouse.dx = self.mouse.dx.saturating_add(input.dx);
        self.mouse.dy = self.mouse.dy.saturating_add(input.dy);
        self.mouse.buttons = input.buttons;
    }

    pub fn latch(&mut self, display_end: u16) {
        self.shift = match self.kind {
            SnesPeripheral::Pad | SnesPeripheral::Multitap => return,
            SnesPeripheral::Mouse => self.mouse_report(),
            SnesPeripheral::SuperScope => self.scope_report(display_end),
            SnesPeripheral::Justifier | SnesPeripheral::DualJustifier => self.justifier_report(),
        };
    }

    pub fn bit(&self, strobe: bool) -> u8 {
        if strobe {
            match self.kind {
                SnesPeripheral::SuperScope => u8::from(self.scope_fire()),
                _ => 0,
            }
        } else {
            self.shift.to_be_bytes()[0] >> 7
        }
    }

    pub fn clock(&mut self, strobe: bool) -> u8 {
        let bit = self.bit(strobe);
        if !strobe {
            self.shift = (self.shift << 1) | 1;
        } else if self.kind == SnesPeripheral::Mouse {
            self.sensitivity = (self.sensitivity + 1) % 3;
        }
        bit
    }

    pub fn latch_target(&self, display_end: u16) -> Option<[u16; 2]> {
        match self.kind {
            SnesPeripheral::SuperScope if self.guns[0].buttons & 3 != 0 => {
                let [x, y] = onscreen(self.guns[0], display_end)?;
                Some([x + 10, y.saturating_sub(3)])
            }
            SnesPeripheral::DualJustifier | SnesPeripheral::Justifier
                if !self.pink_active || self.kind == SnesPeripheral::DualJustifier =>
            {
                let [x, y] = onscreen(self.guns[usize::from(self.pink_active)], display_end)?;
                Some([x + 24, y])
            }
            _ => None,
        }
    }

    fn mouse_report(&mut self) -> u32 {
        let [x, y] = [self.mouse.dx, self.mouse.dy];
        let [x, y] = [x, y].map(|delta| mouse_magnitude(delta, self.sensitivity));
        for (negative, delta) in self
            .directions
            .iter_mut()
            .zip([self.mouse.dx, self.mouse.dy])
        {
            if delta != 0 {
                *negative = delta < 0;
            }
        }
        self.mouse.dx = 0;
        self.mouse.dy = 0;
        let [left, up] = self.directions.map(|negative| u8::from(negative) << 7);
        let buttons = (self.mouse.buttons & 3) << 6;
        u32::from_be_bytes([0, buttons | self.sensitivity << 4 | 1, y | up, x | left])
    }

    fn scope_fire(&self) -> bool {
        let buttons = self.guns[0].buttons;
        buttons & 1 != 0 && (self.turbo || self.scope_previous & 1 == 0)
    }

    fn scope_report(&mut self, display_end: u16) -> u32 {
        let gun = self.guns[0];
        let pressed = gun.buttons & !self.scope_previous;
        self.turbo ^= pressed & 4 != 0;
        let flags = (u8::from(self.scope_fire()) << 7)
            | ((gun.buttons & 2) << 5)
            | (u8::from(self.turbo) << 5)
            | ((pressed & 8) << 1)
            | (u8::from(onscreen(gun, display_end).is_none()) << 1);
        self.scope_previous = gun.buttons;
        u32::from_be_bytes([flags, 0xff, 0xff, 0xff])
    }

    fn justifier_report(&mut self) -> u32 {
        self.pink_active = !self.pink_active;
        let blue = self.guns[0].buttons;
        let pink = if self.kind == SnesPeripheral::DualJustifier {
            self.guns[1].buttons
        } else {
            0
        };
        let flags = ((blue & 1) << 7)
            | ((pink & 1) << 6)
            | ((blue & 2) << 4)
            | ((pink & 2) << 3)
            | (u8::from(self.pink_active) << 3);
        u32::from_be_bytes([0, 0x0e, 0x55, flags])
    }
}

fn onscreen(gun: SnesGunInput, display_end: u16) -> Option<[u16; 2]> {
    gun.aim.filter(|&[x, y]| x < 256 && y < display_end)
}

fn mouse_magnitude(delta: i32, sensitivity: u8) -> u8 {
    const MEDIUM: [u8; 8] = [0, 1, 2, 3, 8, 10, 12, 21];
    const FAST: [u8; 8] = [0, 1, 4, 9, 12, 20, 24, 28];
    let magnitude = delta.unsigned_abs();
    let index = usize::try_from(magnitude.min(7)).unwrap_or(7);
    match sensitivity {
        1 => MEDIUM[index],
        2 => FAST[index],
        _ => u8::try_from(magnitude.min(127)).unwrap_or(127),
    }
}
