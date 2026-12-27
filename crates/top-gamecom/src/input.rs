// SPDX-License-Identifier: MPL-2.0
//! Tiger Game.com and Pocket Pro key and touch matrix (SM8521).
//!
//! # Overview
//!
//! The program drives column selects on P1 and P2 and reads ten shared
//! active-low returns. A contact pulls a return low while selected.
//! The board samples the current contacts on each port read (inferred
//! from the pin readback in \[1]). The matrix has no clock or latch.
//!
//! # Register / port map
//!
//! ```text
//! Data   Control  Pins      Function
//! 0014h  0020h    P00..07   returns 0..7
//! 0015h  0021h    P10..11   returns 8..9
//!                 P12..17   touch columns 0..5
//! 0016h  0022h    P20..26   touch columns 6..12
//!                 P27       main keys
//!
//! Low select        Return number, starting at 0
//! none              Power D
//! P27               Up Down Left Right Menu Pause Sound A B C
//! P12..17, P20..26  row from the top of the selected column
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. Direction is set per pair. An input cannot select a column and an
//!    output reads its latch (`official` \[1]). An undriven pin reads high
//!    here (`inferred`). P10 and P11 never participate in selection.
//! 2. The wiring follows \[2]\[3] (`single-source (MAME)`). The reference
//!    labels idle P00 Reset in \[3] and Power in \[2]. We use Power and
//!    keep the reset switch separate. Only P00 and P01 have idle keys.
//!    Unused returns float high here, even where \[2] retains old bits.
//! 3. A stylus contact covers one cell. Each row is 16 pixels high.
//!    Columns are 16 pixels wide except the last, x = 192..199
//!    (`single-source (MAME)` \[4]). The kit's row stride of 13 agrees
//!    \[5]. Adjacent cells share no pixels. See crate quirk 4 for the
//!    conflicting column count.
//! 4. With several selects low, any selected contact can pull a return
//!    low (`inferred`). The reference handles only single and idle
//!    selections \[2]. We do not infer an interrupt from a contact.
//!
//! # Known unknowns
//!
//! - U-4428: port interrupt trigger.
//! - U-4445: physical boundaries and simultaneous touches.
//! - U-4446: idle key wiring and simultaneous selects.
//!
//! # References
//!
//! 1. Sharp, *SM8521*, pp. 29–30 (crate reference 3), and
//!    `crates/top-sm8521/src/lib.rs:37-41,180-182`.
//! 2. MAME at `43299ee947b34307404b8c726a19cefd1357d1ad`,
//!    `src/mame/tiger/gamecom_m.cpp:106-215` (column and key scans).
//! 3. Same revision, `src/mame/tiger/gamecom.cpp:57-75` (key names).
//! 4. Same revision, `src/mame/layout/gamecom.lay:10-28` (cell bounds).
//! 5. `GameComHDK` at `35daac567849b7569224e23ca427d843d3ba8b83`,
//!    `TpotSSL.GameComSuite/GCHDK/ASM/project/EQUATES.INC:19-35`.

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

/// Pixel pitch of the touch grid \[4].
pub const ZONE_LEN: u16 = 16;
/// Zones across the touch panel. The last one is half covered by the
/// picture \[4].
pub const TOUCH_COLUMNS: u16 = SCREEN_WIDTH.div_ceil(ZONE_LEN);
/// Zones down the touch panel \[4].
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
/// (`single-source (MAME)` \[4]). The reading with two zones pressed is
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

    /// Whether a key is held.
    #[must_use]
    pub const fn held(self, key: Key) -> bool {
        self.keys & key.mask() != 0
    }

    /// External levels for P0 and P1. Only the ten returns can be
    /// pulled low. The SM8521 supplies its own readback for outputs.
    pub(crate) fn sense_pins(self, p1: u8, p2: u8) -> [u8; 2] {
        let select = u16::from_le_bytes([p1, p2]);
        (sense(select, self) | !SENSE_LINES).to_le_bytes()
    }
}

/// The ten sense lines: P0 in bits 7..0 and P1 bits 1..0 in bits 9..8.
pub const SENSE_LINES: u16 = 0x03ff;
/// The select line of the first touch column, in the word P2:P1.
const FIRST_COLUMN_LINE: u16 = 2;
/// The select line of the first key group, in the word P2:P1.
const KEY_LINE: u16 = FIRST_COLUMN_LINE + TOUCH_COLUMNS;
const _: () = assert!(KEY_LINE == 15 && TOUCH_ROWS == 10);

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
/// \[2]).
///
/// `select` is the output of P2 (high byte) and P1 (low byte); bits 1..0
/// are sense lines and do not select. A low bit 2..14 selects touch
/// column 0..12, where line `n` is row `n`. With several lines low the
/// groups are joined here, as wires would (`inferred`, U-4446).
#[must_use]
pub fn sense(select: u16, inputs: Inputs) -> u16 {
    // P10 and P11 are returns even when the program drives them low.
    let active = !select & (u16::MAX << FIRST_COLUMN_LINE);
    let held = |keys: &[Key]| {
        keys.iter().enumerate().fold(0, |lines, (line, &key)| {
            lines | (u16::from(inputs.held(key)) << line)
        })
    };
    if active == 0 {
        return SENSE_LINES & !held(&IDLE_GROUP);
    }
    let mut pressed = 0;
    if active & (1 << KEY_LINE) != 0 {
        pressed = held(&KEY_GROUP);
    }
    if let Some(zone) = zone(inputs.pointer) {
        if active & (1 << (FIRST_COLUMN_LINE + zone.column)) != 0 {
            pressed |= 1 << zone.row;
        }
    }
    SENSE_LINES & !pressed
}
