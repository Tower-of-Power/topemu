// SPDX-License-Identifier: MPL-2.0
//! What is plugged into the socket, and the host inputs each device takes.

use super::PceButtons;

/// One controller. [`Self::Pad`] and the Avenue pads carry the two turbo
/// switches of note 10.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum PceDevice {
    #[default]
    Empty = 0,
    Pad = 1,
    AvenuePad3 = 2,
    AvenuePad6 = 3,
    Mouse = 4,
}

impl PceDevice {
    pub(super) const fn from_code(code: u8) -> Option<Self> {
        Some(match code {
            0 => Self::Empty,
            1 => Self::Pad,
            2 => Self::AvenuePad3,
            3 => Self::AvenuePad6,
            4 => Self::Mouse,
            _ => return None,
        })
    }

    pub(super) const fn is_pad(self) -> bool {
        matches!(self, Self::Pad | Self::AvenuePad3 | Self::AvenuePad6)
    }

    /// The buttons the device physically has.
    #[must_use]
    pub const fn buttons(self) -> u16 {
        match self {
            Self::Empty => 0,
            Self::Pad => 0x00ff,
            Self::AvenuePad3 => 0x00ff | PceButtons::III,
            Self::AvenuePad6 => PceButtons::ALL,
            Self::Mouse => 3,
        }
    }

    pub(crate) const fn accepts(self, input: PceDeviceInput) -> bool {
        match input {
            PceDeviceInput::Buttons(buttons) => self.is_pad() && buttons.0 & !self.buttons() == 0,
            PceDeviceInput::Turbo { .. } => self.is_pad(),
            PceDeviceInput::Pad3Switch(_) => matches!(self, Self::AvenuePad3),
            PceDeviceInput::Pad6Mode(_) => matches!(self, Self::AvenuePad6),
            PceDeviceInput::Mouse { buttons, .. } => matches!(self, Self::Mouse) && buttons <= 3,
        }
    }
}

/// The socket's installed topology. It is part of machine identity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PceController {
    /// The CORE1 two-button pad without turbo switches.
    #[default]
    Digital,
    /// One device in the console socket.
    Socket(PceDevice),
    /// A `TurboTap` with its five sockets in fixed order.
    TurboTap([PceDevice; 5]),
}

impl PceController {
    pub(crate) const fn is_digital(self) -> bool {
        matches!(self, Self::Digital)
    }

    /// Identity and state code: CORE1 pad, single device, tap.
    pub(crate) const fn code(self) -> u8 {
        match self {
            Self::Digital => 1,
            Self::Socket(_) => 2,
            Self::TurboTap(_) => 3,
        }
    }

    /// The device in each addressable slot. A single socket is slot 0.
    #[must_use]
    pub const fn slots(self) -> [PceDevice; 5] {
        let none = PceDevice::Empty;
        match self {
            Self::Digital => [PceDevice::Pad, none, none, none, none],
            Self::Socket(device) => [device, none, none, none, none],
            Self::TurboTap(devices) => devices,
        }
    }
}

/// Position of one turbo switch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum PceTurbo {
    #[default]
    Off = 0,
    Fast = 1,
    Slow = 2,
}

impl PceTurbo {
    pub(super) const fn from_code(code: u8) -> Option<Self> {
        Some(match code {
            0 => Self::Off,
            1 => Self::Fast,
            2 => Self::Slow,
            _ => return None,
        })
    }
}

/// Which button the Avenue Pad 3 wires III in parallel with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum PcePad3Switch {
    #[default]
    Select = 0,
    Run = 1,
}

/// The Avenue Pad 6 mode switch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum PcePad6Mode {
    #[default]
    TwoButton = 0,
    SixButton = 1,
}

/// A host change to one slot's physical controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PceDeviceInput {
    /// Held pad buttons.
    Buttons(PceButtons),
    /// The I and II turbo switches.
    Turbo {
        one: PceTurbo,
        two: PceTurbo,
    },
    Pad3Switch(PcePad3Switch),
    Pad6Mode(PcePad6Mode),
    /// Relative movement, right and down positive, plus the held buttons
    /// (bit 0 left, bit 1 right).
    Mouse {
        dx: i16,
        dy: i16,
        buttons: u8,
    },
}
