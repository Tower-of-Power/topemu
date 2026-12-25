// SPDX-License-Identifier: MPL-2.0
//! Keys and the touch panel (crate header, quirks 3 and 4).

use top_state::Pod;

use crate::profile::{SCREEN_HEIGHT, SCREEN_WIDTH};

/// A key the program can read. The matrix positions are in [`sense`].
///
/// The volume wheel and the contrast wheel are not here: no source says
/// they reach the microcomputer.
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
    /// The power key, which the firmware reads like any other.
    Power = 11,
}

impl Key {
    /// The bit of this key in [`Inputs::keys`].
    #[must_use]
    pub const fn mask(self) -> u16 {
        1 << (self as u8)
    }
}

/// Pixels along each side of a touch zone \[11].
pub const ZONE_LEN: u16 = 16;
/// Zones across the touch panel. The last one is half covered by the
/// picture, which may be why other sources count twelve \[8]\[11].
pub const TOUCH_COLUMNS: u16 = SCREEN_WIDTH.div_ceil(ZONE_LEN);
/// Zones down the touch panel \[8]\[11].
pub const TOUCH_ROWS: u16 = SCREEN_HEIGHT / ZONE_LEN;
/// The bit of [`Pointer::buttons`] that means the stylus touches the panel.
pub const STYLUS_DOWN: u8 = 1;

/// A pointer over the emulated picture.
///
/// The fields are the project's light-gun pointer (`x`, `y`, `offscreen`,
/// `buttons`), so that one host mapping can feed light guns, tablets and
/// this panel (plan, KERNEL-GAP 1). `x` and `y` are picture pixels.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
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

impl Pointer {
    /// No stylus on the panel.
    pub const NONE: Self = Self {
        x: 0,
        y: 0,
        offscreen: false,
        buttons: 0,
    };
}

/// One zone of the touch grid.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Zone {
    pub column: u16,
    pub row: u16,
}

/// The zone under the stylus, or `None` when it does not touch the panel.
///
/// Zones are squares from the top left corner of the picture
/// (`single-source (MAME)` \[11]). The reading with two zones pressed is
/// U-4445.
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
        column: pointer.x / ZONE_LEN,
        row: pointer.y / ZONE_LEN,
    })
}

/// The inputs the host holds for the console.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
pub struct Inputs {
    /// One bit per [`Key`], set while the key is held.
    #[id(1)]
    pub keys: u16,
    #[id(2)]
    pub pointer: Pointer,
}

impl Inputs {
    /// Nothing held and no stylus.
    pub const NONE: Self = Self {
        keys: 0,
        pointer: Pointer::NONE,
    };
}

impl Inputs {
    /// Whether a key is held.
    #[must_use]
    pub const fn held(self, key: Key) -> bool {
        self.keys & key.mask() != 0
    }
}

/// The ten sense lines: P0 in bits 7..0 and P1 bits 1..0 in bits 9..8.
pub const SENSE_LINES: u16 = 0x03ff;
/// The select line of the first touch column, in the word P2:P1.
const FIRST_COLUMN_LINE: u16 = 2;
/// The select line of the first key group, in the word P2:P1.
const KEY_LINE: u16 = 15;

/// The keys on the sense lines while select line 15 is low, from line 0.
const KEY_GROUP: [Key; 10] = [
    Key::Up,
    Key::Down,
    Key::Left,
    Key::Right,
    Key::Menu,
    Key::Pause,
    Key::Sound,
    Key::A,
    Key::B,
    Key::C,
];
/// The keys on the sense lines while no select line is low, from line 0.
const IDLE_GROUP: [Key; 2] = [Key::Power, Key::D];

/// What the ten sense lines read, active low (`single-source (MAME)`
/// \[11]).
///
/// `select` is the output of P2 (high byte) and P1 (low byte); bits 1..0
/// are sense lines and do not select. A low bit 2..14 selects touch
/// column 0..12, where line `n` is row `n`. With several lines low the
/// groups are joined here, as wires would (`inferred`, U-4446).
#[must_use]
pub fn sense(select: u16, inputs: Inputs) -> u16 {
    let selected = |line: u16| select & (1 << line) == 0;
    let held = |keys: &[Key]| {
        keys.iter().enumerate().fold(0, |lines, (line, &key)| {
            lines | (u16::from(inputs.held(key)) << line)
        })
    };
    let mut pressed = 0;
    if select | 3 == u16::MAX {
        pressed |= held(&IDLE_GROUP);
    }
    if selected(KEY_LINE) {
        pressed |= held(&KEY_GROUP);
    }
    if let Some(zone) = zone(inputs.pointer) {
        if selected(FIRST_COLUMN_LINE + zone.column) {
            pressed |= 1 << zone.row;
        }
    }
    SENSE_LINES & !pressed
}
