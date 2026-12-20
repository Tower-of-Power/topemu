// SPDX-License-Identifier: MPL-2.0
use top_host_api::{AvInfo, GunInput};
#[allow(clippy::wildcard_imports)]
use top_libretro_abi::*;

pub(super) const CAPABILITIES: u64 = (1 << RETRO_DEVICE_JOYPAD)
    | (1 << RETRO_DEVICE_ANALOG)
    | (1 << RETRO_DEVICE_MOUSE)
    | (1 << RETRO_DEVICE_LIGHTGUN)
    | (1 << RETRO_DEVICE_POINTER)
    | (1 << RETRO_DEVICE_KEYBOARD);

#[derive(Clone, Copy, Default)]
pub(super) struct PortInput {
    pub pad: u16,
    pub analog: [[i16; 2]; 2],
    pub mouse: Mouse,
    pub guns: [GunInput; 2],
    pub pointer: Option<Pointer>,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Mouse {
    pub dx: i16,
    pub dy: i16,
    pub buttons: u8,
}

impl Mouse {
    pub fn add_motion(&mut self, dx: i32, dy: i32, buttons: u8) {
        let clamp = |n: i32| {
            i16::try_from(n.clamp(i32::from(i16::MIN), i32::from(i16::MAX))).unwrap_or_default()
        };
        self.dx = clamp(i32::from(self.dx).saturating_add(dx));
        // Host events are Y-up, libretro relative motion is Y-down.
        self.dy = clamp(i32::from(self.dy).saturating_sub(dy));
        self.buttons = buttons;
    }

    fn read(self, id: u32) -> i16 {
        match id {
            RETRO_DEVICE_ID_MOUSE_X => self.dx,
            RETRO_DEVICE_ID_MOUSE_Y => self.dy,
            RETRO_DEVICE_ID_MOUSE_LEFT => button(self.buttons, 0),
            RETRO_DEVICE_ID_MOUSE_RIGHT => button(self.buttons, 1),
            RETRO_DEVICE_ID_MOUSE_MIDDLE => button(self.buttons, 2),
            RETRO_DEVICE_ID_MOUSE_BUTTON_4 => button(self.buttons, 3),
            _ => 0,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Pointer {
    pub x: i16,
    pub y: i16,
    pub pressed: bool,
}

impl Pointer {
    fn read(self, id: u32) -> i16 {
        match id {
            RETRO_DEVICE_ID_POINTER_X => self.x,
            RETRO_DEVICE_ID_POINTER_Y => self.y,
            RETRO_DEVICE_ID_POINTER_PRESSED => i16::from(self.pressed),
            RETRO_DEVICE_ID_POINTER_COUNT => 1,
            _ => 0,
        }
    }
}

fn button(buttons: u8, bit: u32) -> i16 {
    i16::from(buttons & (1 << bit) != 0)
}

fn screen_coordinate(pixel: u16, extent: u32) -> i16 {
    if extent <= 1 {
        return 0;
    }
    let last = u32::from(pixel).min(extent - 1);
    let scaled =
        u32::try_from(u64::from(last) * 65_534 / u64::from(extent - 1)).unwrap_or_default();
    i16::try_from(i64::from(scaled) - 32_767).unwrap_or_default()
}

fn gun_state(gun: GunInput, id: u32, av: AvInfo, menacer: bool) -> i16 {
    match id {
        RETRO_DEVICE_ID_LIGHTGUN_SCREEN_X | RETRO_DEVICE_ID_LIGHTGUN_SCREEN_Y if gun.offscreen => {
            i16::MIN
        }
        RETRO_DEVICE_ID_LIGHTGUN_SCREEN_X => screen_coordinate(gun.x, av.width),
        RETRO_DEVICE_ID_LIGHTGUN_SCREEN_Y => screen_coordinate(gun.y, av.height),
        RETRO_DEVICE_ID_LIGHTGUN_IS_OFFSCREEN => i16::from(gun.offscreen),
        RETRO_DEVICE_ID_LIGHTGUN_TRIGGER => button(gun.buttons, u32::from(menacer)),
        RETRO_DEVICE_ID_LIGHTGUN_START => button(gun.buttons, if menacer { 3 } else { 1 }),
        RETRO_DEVICE_ID_LIGHTGUN_AUX_A if menacer => button(gun.buttons, 2),
        RETRO_DEVICE_ID_LIGHTGUN_AUX_B if menacer => button(gun.buttons, 0),
        RETRO_DEVICE_ID_LIGHTGUN_RELOAD => {
            i16::from(gun.offscreen && button(gun.buttons, u32::from(menacer)) != 0)
        }
        _ => 0,
    }
}

impl PortInput {
    pub fn clear_motion(&mut self) {
        self.mouse.dx = 0;
        self.mouse.dy = 0;
    }

    pub fn read(self, device: u32, index: u32, id: u32, av: AvInfo, menacer: bool) -> i16 {
        match device {
            RETRO_DEVICE_ANALOG if index == RETRO_DEVICE_INDEX_ANALOG_BUTTON => {
                if self.pad.checked_shr(id).unwrap_or_default() & 1 != 0 {
                    i16::MAX
                } else {
                    0
                }
            }
            RETRO_DEVICE_ANALOG => self
                .analog
                .get(index as usize)
                .and_then(|stick| stick.get(id as usize))
                .copied()
                .unwrap_or_default(),
            RETRO_DEVICE_MOUSE if index == 0 => self.mouse.read(id),
            RETRO_DEVICE_LIGHTGUN => self
                .guns
                .get(index as usize)
                .map_or(0, |gun| gun_state(*gun, id, av, menacer)),
            RETRO_DEVICE_POINTER if index == 0 => {
                self.pointer.map_or(0, |pointer| pointer.read(id))
            }
            _ => 0,
        }
    }
}
