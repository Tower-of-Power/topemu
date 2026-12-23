// SPDX-License-Identifier: MPL-2.0
//! PBUS device framing and host controls. The input/output bit lengths are
//! 16/2 (pad, retail arcade stick), 32/2 (mouse), 40/8 (gun), 72/24
//! (flightstick), and 24/8 (arcade pod).
//!
//! 1. Mouse deltas accumulate in signed host units. `Load` clips each axis to
//!    its signed 10-bit range and consumes the entire accumulator.
//! 2. A flightstick has three 10-bit channels. Z is the throttle.
//! 3. Arcade cabinet controls extend the pad packet. Retail fighting sticks
//!    use the regular pad bits, including the two shoulder inputs.
//!
//! U-1073 tracks axis polarity, calibration and output semantics. References:
//! `tdo/pbus.rs:148–223,411–539` (PBUS spec §§4–8).

use top_state::Pod;

use super::gun::GunTiming;

pub(super) const PACKET_BYTES: usize = 9;
pub(super) const MAX_OUT_BITS: usize = 24;
const PAD_ID: u16 = 0x8000;
const ARCADE_ID: u16 = 0xC000;
const PAD_BUTTONS: u16 = 0x1FFC;
const HOST_PAD: u16 = 0x0DFF;
const HOST_STICK: u16 = HOST_PAD | (1 << 13);
const AXIS_MAX: u16 = 1023;
const MOUSE_MASK: u8 = 0x0F;
const GUN_MASK: u8 = 0x1F;
const CABINET_MASK: u8 = 0x1F;

/// Host input for one 3DO Control Port slot. Button bits are active-high.
///
/// Pad-style controls use `RetroPad` positions B, Y, Select, Start, Up, Down,
/// Left, Right, A, X, L, R. The first three 3DO face buttons are Y/B/A.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TdoController {
    /// Standard 3DO pad.
    Pad { buttons: u16 },
    /// Four buttons in order Left, Middle, Right, Shift from bit zero up.
    /// Each submission adds its relative deltas to the current `Load` interval.
    Mouse { buttons: u8, dx: i32, dy: i32 },
    /// Trigger, Service, Coin, Start, Option/Holster from bit zero up.
    /// Aim is [X, Y] in SDK pixels and field lines from the picture origin
    /// (320 columns NTSC, 388 PAL). Aim outside the calibrated field is off
    /// screen. Use `None` with Trigger for a reload.
    LightGun { buttons: u8, aim: Option<[u16; 2]> },
    /// Flightstick axes in unsigned units (0..=1023, center 512).
    /// The D-pad drives the hat and `RetroPad` R2 (bit 13) drives Fire.
    Flightstick {
        buttons: u16,
        x: u16,
        y: u16,
        throttle: u16,
    },
    /// Retail fighting stick or six-button pad. Map duplicated shoulder
    /// controls to the same L/R host bits as the standard pad.
    ArcadeStick { buttons: u16 },
    /// Three-byte arcade pod. Cabinet bits from bit zero up are
    /// Coin 1, Coin 2, Start 2, Start 1, Service.
    ArcadePod { buttons: u16, cabinet: u8 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[repr(u8)]
pub(super) enum Device {
    Empty = 0,
    Pad = 1,
    Mouse = 2,
    Gun = 3,
    Flightstick = 4,
    ArcadeStick = 5,
    ArcadePod = 6,
}

impl Device {
    pub(super) const fn input_bytes(self) -> usize {
        match self {
            Self::Empty => 0,
            Self::Pad | Self::ArcadeStick => 2,
            Self::ArcadePod => 3,
            Self::Mouse => 4,
            Self::Gun => 5,
            Self::Flightstick => PACKET_BYTES,
        }
    }

    pub(super) const fn output_bits(self) -> usize {
        match self {
            Self::Empty => 0,
            Self::Pad | Self::ArcadeStick | Self::Mouse => 2,
            Self::Gun | Self::ArcadePod => 8,
            Self::Flightstick => MAX_OUT_BITS,
        }
    }

    pub(super) fn valid_packet(self, bytes: [u8; PACKET_BYTES], timing: GunTiming) -> bool {
        let pad = u16::from_be_bytes([bytes[0], bytes[1]]) & !PAD_BUTTONS;
        let header_valid = match self {
            Self::Empty => true,
            Self::Pad | Self::ArcadeStick => pad == PAD_ID,
            Self::ArcadePod => pad == ARCADE_ID && bytes[2] & !0x37 == 0,
            Self::Mouse => bytes[0] == 0x49,
            Self::Gun => {
                let optical = u32::from_be_bytes([bytes[1] & 1, bytes[2], bytes[3], bytes[4]]);
                let valid = optical == 0 || (optical & 31 == 31 && timing.valid(optical >> 5));
                bytes[0] == 0x4D && bytes[1] & 6 == 0 && valid
            }
            Self::Flightstick => {
                bytes[..3] == [0x01, 0x7B, 0x08]
                    && bytes[6] & 3 == 2
                    && bytes[8].trailing_zeros() >= 4
            }
        };
        header_valid && bytes[self.input_bytes()..].iter().all(|&byte| byte == 0xFF)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub(super) struct HostSlot {
    #[id(1)]
    pub(super) device: Device,
    #[id(2)]
    buttons: u16,
    #[id(3)]
    motion: [i32; 2],
    #[id(4)]
    axes: [u16; 3],
    #[id(5)]
    pub(super) gun_target: Option<u32>,
    #[id(6)]
    cabinet: u8,
}

impl HostSlot {
    pub(super) const EMPTY: Self = Self {
        device: Device::Empty,
        buttons: 0,
        motion: [0; 2],
        axes: [0; 3],
        gun_target: None,
        cabinet: 0,
    };
    pub(super) const PAD: Self = Self {
        device: Device::Pad,
        buttons: 0,
        motion: [0; 2],
        axes: [0; 3],
        gun_target: None,
        cabinet: 0,
    };

    pub(super) fn set(&mut self, host: Option<TdoController>, gun: GunTiming) {
        use TdoController as Host;
        let mut next = Self::EMPTY;
        match host {
            None => (),
            Some(Host::Pad { buttons }) => {
                next.device = Device::Pad;
                next.buttons = buttons & HOST_PAD;
            }
            Some(Host::Mouse { buttons, dx, dy }) => {
                next.device = Device::Mouse;
                next.buttons = u16::from(buttons & MOUSE_MASK);
                let [horizontal, vertical] = self.motion;
                next.motion = [horizontal.saturating_add(dx), vertical.saturating_add(dy)];
            }
            Some(Host::LightGun { buttons, aim }) => {
                next.device = Device::Gun;
                next.buttons = u16::from(buttons & GUN_MASK);
                next.gun_target = aim.and_then(|point| gun.target(point));
            }
            Some(Host::Flightstick {
                buttons,
                x,
                y,
                throttle,
            }) => {
                next.device = Device::Flightstick;
                next.buttons = buttons & HOST_STICK;
                next.axes = [x.min(AXIS_MAX), y.min(AXIS_MAX), throttle.min(AXIS_MAX)];
            }
            Some(Host::ArcadeStick { buttons }) => {
                next.device = Device::ArcadeStick;
                next.buttons = buttons & HOST_PAD;
            }
            Some(Host::ArcadePod { buttons, cabinet }) => {
                next.device = Device::ArcadePod;
                next.buttons = buttons & HOST_PAD;
                next.cabinet = cabinet & CABINET_MASK;
            }
        }
        *self = next;
    }

    pub(super) fn valid(self) -> bool {
        let mask = match self.device {
            Device::Empty => 0,
            Device::Pad | Device::ArcadeStick | Device::ArcadePod => HOST_PAD,
            Device::Mouse => u16::from(MOUSE_MASK),
            Device::Gun => u16::from(GUN_MASK),
            Device::Flightstick => HOST_STICK,
        };
        let axes_valid = if self.device == Device::Flightstick {
            self.axes.into_iter().all(|value| value <= AXIS_MAX)
        } else {
            self.axes == [0; 3]
        };
        self.buttons & !mask == 0
            && (self.device == Device::Mouse || self.motion == [0; 2])
            && axes_valid
            && (self.device == Device::Gun || self.gun_target.is_none())
            && self.cabinet & !CABINET_MASK == 0
            && (self.device == Device::ArcadePod || self.cabinet == 0)
    }

    pub(super) fn load(&mut self, hit: Option<u32>) -> [u8; PACKET_BYTES] {
        let mut bytes = [0xFF; PACKET_BYTES];
        match self.device {
            Device::Empty => (),
            Device::Pad | Device::ArcadeStick => {
                bytes[..2].copy_from_slice(&(PAD_ID | pad_buttons(self.buttons)).to_be_bytes());
            }
            Device::Mouse => {
                let [dx, dy] = self.motion.map(|v| {
                    let clipped = v.clamp(-512, 511);
                    u32::from_ne_bytes(clipped.to_ne_bytes()) & 0x3FF
                });
                let switches = u32::from(self.buttons.to_le_bytes()[0].reverse_bits()) << 16;
                bytes[..4]
                    .copy_from_slice(&(0x4900_0000 | switches | (dy << 10) | dx).to_be_bytes());
                self.motion = [0; 2];
            }
            Device::Gun => {
                let switches = u32::from(self.buttons.to_le_bytes()[0].reverse_bits()) << 24;
                let optical = hit.map_or(0, |counter| (counter << 5) | 31);
                bytes[0] = 0x4D;
                bytes[1..5].copy_from_slice(&(switches | optical).to_be_bytes());
            }
            Device::Flightstick => {
                let [x, y, throttle] = self.axes.map(u32::from);
                let axes = (x << 22) | (y << 12) | (throttle << 2) | 2;
                bytes[..3].copy_from_slice(&[0x01, 0x7B, 0x08]);
                bytes[3..7].copy_from_slice(&axes.to_be_bytes());
                bytes[7..].copy_from_slice(&flight_buttons(self.buttons).to_be_bytes());
            }
            Device::ArcadePod => {
                bytes[..2].copy_from_slice(&(ARCADE_ID | pad_buttons(self.buttons)).to_be_bytes());
                bytes[2] =
                    map_buttons(u16::from(self.cabinet), [0x20, 0x10, 4, 2, 1]).to_le_bytes()[0];
            }
        }
        bytes
    }
}

pub(super) fn pad_buttons(pressed: u16) -> u16 {
    map_buttons(
        pressed,
        [
            0x80, 0x100, 0x10, 0x20, 0x800, 0x1000, 0x200, 0x400, 0x40, 0, 4, 8,
        ],
    )
}

fn flight_buttons(pressed: u16) -> u16 {
    map_buttons(
        pressed,
        [
            0x2000, 0x4000, 0x40, 0x80, 0x800, 0x400, 0x100, 0x200, 0x1000, 0, 0x20, 0x10, 0,
            0x8000,
        ],
    )
}

fn map_buttons<const N: usize>(pressed: u16, map: [u16; N]) -> u16 {
    map.into_iter().enumerate().fold(0, |packet, (bit, wire)| {
        if pressed & (1 << bit) != 0 {
            packet | wire
        } else {
            packet
        }
    })
}
