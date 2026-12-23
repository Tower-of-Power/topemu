// SPDX-License-Identifier: MPL-2.0
//! Keys and the touch panel (crate header, quirks 3 and 4).

use top_state::Pod;

use crate::profile::{SCREEN_HEIGHT, SCREEN_WIDTH};

/// A key the program can read. The port and bit of each key are U-4446.
///
/// Power, the reset button, the volume wheel and the contrast wheel are
/// not here: no document says they reach the microcomputer.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
#[repr(u8)]
pub enum Key {
    Up = 0,
    Down = 1,
    Left = 2,
    Right = 3,
    A = 4,
    B = 5,
    C = 6,
    D = 7,
    Menu = 8,
    Sound = 9,
    Pause = 10,
}

impl Key {
    /// The bit of this key in [`Inputs::keys`].
    #[must_use]
    pub const fn mask(self) -> u16 {
        1 << (self as u8)
    }
}

/// Zones across the touch panel \[8].
pub const TOUCH_COLUMNS: u16 = 12;
/// Zones down the touch panel \[8].
pub const TOUCH_ROWS: u16 = 10;
/// The bit of [`Pointer::buttons`] that means the stylus touches the panel.
pub const STYLUS_DOWN: u8 = 1;

/// A pointer over the emulated picture.
///
/// The fields are the project's light-gun pointer (`x`, `y`, `offscreen`,
/// `buttons`), so that one host mapping can feed light guns, tablets and
/// this panel (plan, KERNEL-GAP 1). `x` and `y` are picture pixels.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash, Pod)]
pub struct Pointer {
    #[id(1)]
    pub x: u16,
    #[id(2)]
    pub y: u16,
    #[id(3)]
    pub offscreen: bool,
    #[id(4)]
    pub buttons: u8,
}

/// One zone of the touch grid.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Zone {
    pub column: u16,
    pub row: u16,
}

/// The zone under the stylus, or `None` when it does not touch the panel.
///
/// The panel is divided evenly over the picture. That division, the scan
/// method and the reading with two zones pressed are U-4445.
#[must_use]
pub const fn zone(pointer: Pointer) -> Option<Zone> {
    if pointer.offscreen
        || pointer.buttons & STYLUS_DOWN == 0
        || pointer.x >= SCREEN_WIDTH
        || pointer.y >= SCREEN_HEIGHT
    {
        return None;
    }
    Some(Zone {
        column: pointer.x * TOUCH_COLUMNS / SCREEN_WIDTH,
        row: pointer.y * TOUCH_ROWS / SCREEN_HEIGHT,
    })
}

/// The inputs the host holds for the console.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash, Pod)]
pub struct Inputs {
    /// One bit per [`Key`], set while the key is held.
    #[id(1)]
    pub keys: u16,
    #[id(2)]
    pub pointer: Pointer,
}

impl Inputs {
    /// Whether a key is held.
    #[must_use]
    pub const fn held(self, key: Key) -> bool {
        self.keys & key.mask() != 0
    }
}
