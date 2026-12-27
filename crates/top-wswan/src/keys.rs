// SPDX-License-Identifier: MPL-2.0
//! Key matrix at port `0xB5` (crate header \[16], `single-source (WSdev)`).
//! The volume and power buttons are not readable.

use top_state::Pod;

/// The eleven readable buttons. The discriminant is the bit in [`Held`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Button {
    Start = 0,
    A = 1,
    B = 2,
    X1 = 4,
    X2 = 5,
    X3 = 6,
    X4 = 7,
    Y1 = 8,
    Y2 = 9,
    Y3 = 10,
    Y4 = 11,
}

/// Buttons held down, one bit per [`Button`]. The bit order is the 12-bit
/// mask convention of the page (Y4..Y1, X4..X1, then B, A, Start).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Held {
    #[id(1)]
    bits: u16,
}

impl Default for Held {
    fn default() -> Self {
        Self::POWER_ON
    }
}

impl Held {
    /// No key held.
    pub const POWER_ON: Self = Self { bits: 0 };

    /// Every button.
    const ALL: u16 = 0x0FF7;

    /// Raw 12-bit button mask.
    #[must_use]
    pub const fn bits(self) -> u16 {
        self.bits
    }

    /// Whether no other bit is set.
    #[must_use]
    pub const fn valid(self) -> bool {
        self.bits & !Self::ALL == 0
    }

    /// The button is down.
    #[must_use]
    pub const fn is_down(self, button: Button) -> bool {
        self.bits & (1 << (button as u8)) != 0
    }

    /// Sets or clears a button.
    pub fn set(&mut self, button: Button, down: bool) {
        if down {
            self.bits |= 1 << (button as u8);
        } else {
            self.bits &= !(1 << (button as u8));
        }
    }
}

/// The three groups, selected by bits 4, 5 and 6 of the port, and the button
/// on each of the read bits 0..3.
///
/// The Y and X groups are plain on the page. For the third group the page's
/// drawing puts Start on bit 1, A on bit 2 and B on bit 3, while its mask
/// convention lists them one bit lower; the drawing is followed here, as
/// the reference emulator does (U-4373).
pub const MATRIX: [[Option<Button>; 4]; 3] = [
    [
        Some(Button::Y1),
        Some(Button::Y2),
        Some(Button::Y3),
        Some(Button::Y4),
    ],
    [
        Some(Button::X1),
        Some(Button::X2),
        Some(Button::X3),
        Some(Button::X4),
    ],
    [None, Some(Button::Start), Some(Button::A), Some(Button::B)],
];

/// A held button reads as one. The page does not state the polarity;
/// `single-source (Mesen2)` (U-4373).
pub const PRESSED_READS_ONE: bool = true;

/// Read of port `0xB5`: bits 6..4 return the group select as written, bits
/// 3..0 the buttons of every selected group, combined.
#[must_use]
pub fn read(select: u8, held: Held) -> u8 {
    let mut bits = 0u8;
    for (group, row) in MATRIX.iter().enumerate() {
        if select & (0x10 << group) == 0 {
            continue;
        }
        for (bit, button) in row.iter().enumerate() {
            if button.is_some_and(|button| held.is_down(button)) {
                bits |= 1 << bit;
            }
        }
    }
    if !PRESSED_READS_ONE {
        bits = !bits & 0x0F;
    }
    (select & 0x70) | bits
}

/// Whether the key interrupt is due: a button of the selected groups is down
/// in `now` and was up in `before`, both reads of port `0xB5`. Buttons count
/// by their read bit. `single-source (Mesen2)` (U-4373).
#[must_use]
pub const fn pressed(before: u8, now: u8) -> bool {
    now & !before & 0x0F != 0
}

/// Output row 1 of port `0xB5` is pin-strapped high on the Benesse Pocket
/// Challenge V2 PCB, causing the ASWAN boot ROM to bypass its splash screen
/// and jump to `4000:0010` after the cartridge self-test (crate header
/// \[8]\[16], `ref: ares@99a40a48:ares/ws/cpu/keypad.cpp:41-44`, U-4388).
/// `consensus`.
pub const PCV2_PIN_STRAP_BIT: u8 = 0x02;

/// The nine readable buttons of the Benesse Pocket Challenge V2 keypad
/// (crate header \[16], `single-source (WSdev)` and
/// `ref: ares@99a40a48:ares/ws/cpu/keypad.cpp:41-62`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Pcv2Button {
    Left = 0,
    Down = 2,
    Up = 3,
    View = 4,
    Escape = 6,
    Right = 7,
    Clear = 8,
    Circle = 10,
    Pass = 11,
}

/// Held buttons on a Benesse Pocket Challenge V2 keypad.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
pub struct Pcv2Held {
    #[id(1)]
    bits: u16,
}

impl Pcv2Held {
    /// No button held.
    pub const POWER_ON: Self = Self { bits: 0 };

    /// Mask of the nine physical buttons (row-1 pin-strap bits are excluded).
    const ALL: u16 = 0x0DDD;

    /// Raw bitmask matching the Pocket Challenge V2 scanning convention \[16].
    #[must_use]
    pub const fn bits(self) -> u16 {
        self.bits
    }

    /// Whether only documented Pocket Challenge V2 button bits are set.
    #[must_use]
    pub const fn valid(self) -> bool {
        self.bits & !Self::ALL == 0
    }

    /// Whether `button` is held down.
    #[must_use]
    pub const fn is_down(self, button: Pcv2Button) -> bool {
        self.bits & (1 << (button as u8)) != 0
    }

    /// Sets or clears `button`.
    pub fn set(&mut self, button: Pcv2Button, down: bool) {
        if down {
            self.bits |= 1 << (button as u8);
        } else {
            self.bits &= !(1 << (button as u8));
        }
    }
}

/// Pocket Challenge V2 key matrix for input rows selected by bits 4, 5 and 6
/// of port `0xB5` (crate header \[16], `consensus` with
/// `ref: ares@99a40a48:ares/ws/cpu/keypad.cpp:45-61`). Output bit 1 is tied
/// high by [`PCV2_PIN_STRAP_BIT`] rather than wired to a button.
pub const PCV2_MATRIX: [[Option<Pcv2Button>; 4]; 3] = [
    [
        Some(Pcv2Button::Clear),
        None,
        Some(Pcv2Button::Circle),
        Some(Pcv2Button::Pass),
    ],
    [
        Some(Pcv2Button::View),
        None,
        Some(Pcv2Button::Escape),
        Some(Pcv2Button::Right),
    ],
    [
        Some(Pcv2Button::Left),
        None,
        Some(Pcv2Button::Down),
        Some(Pcv2Button::Up),
    ],
];

/// Read of port `0xB5` on a Pocket Challenge V2 PCB: combines the selected
/// button groups and forces bit 1 high via [`PCV2_PIN_STRAP_BIT`] even when no
/// group is selected \[8]\[16] (U-4388).
#[must_use]
pub fn read_pcv2(select: u8, held: Pcv2Held) -> u8 {
    let mut bits = PCV2_PIN_STRAP_BIT;
    for (group, row) in PCV2_MATRIX.iter().enumerate() {
        if select & (0x10 << group) == 0 {
            continue;
        }
        for (bit, button) in row.iter().enumerate() {
            if button.is_some_and(|button| held.is_down(button)) {
                bits |= 1 << bit;
            }
        }
    }
    (select & 0x70) | bits
}
