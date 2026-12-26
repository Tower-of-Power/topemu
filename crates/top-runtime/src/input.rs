// SPDX-License-Identifier: MPL-2.0
//! Host controls are sampled together at the start of a field.
//!
//! Opposite directions held together both reach the machine: a keyboard can
//! hold them, and nothing here picks one.
use std::collections::{BTreeMap, BTreeSet};

pub(crate) mod a5200;
mod a7800;
pub mod a8;
mod atari;
mod calibration;
mod declared;
mod jaguar;
mod mixed;
mod profiles;
mod rumble;
mod typing;
pub use a8::{
    A8_EMPTY, A8_GUN_BEAM, A8_JOYSTICK, A8_LIGHT_GUN, A8_PADDLES, Observed as A8Observed,
};
pub use a7800::{
    A7800_AMIGA_MOUSE, A7800_ATARIVOX, A7800_DRIVING, A7800_JOYSTICK, A7800_KEYPAD,
    A7800_LIGHT_GUN, A7800_PADDLES, A7800_PROLINE, A7800_SNES2ATARI, A7800_ST_MOUSE,
    A7800_TRACKBALL, Observed as A7800Observed,
};
pub use atari::ConsoleAction;
pub use calibration::{STICK_DEAD_ZONE, StickCalibration, Sticks, Triggers};
pub use declared::{
    AxisBinding, AxisSource, DeclaredBindings, FULL_VIBRATION, HostSource, KeyLayout,
    KeyPickerState, KeyPickers, SECOND_PAD_KEYS, TypingStart, calibration_key, edit,
    has_light_probe, layout_key, legacy_key_option, option_key, picker_key, stays, typing_key,
    vibration_key,
};
pub(crate) use declared::{
    Declared, declared_devices, neutral_device_input, older_controls, older_pairs, sees_picture,
};
pub use jaguar::{JAG_KEYPAD_FIRST, JAG_KEYPAD_LEGENDS, jag_keypad_button, jag_keypad_key};
pub use profiles::{Profile, ProfileBindings};
pub use rumble::{HostRumble, scaled as scaled_rumble};
pub use typing::{ESCAPE_USAGE, TypingKeys, TypingTarget, has_non_quick_keys, is_system_key};

use serde::{Deserialize, Serialize};
pub use top_host_api::{DevicePath, GunInput, TrackballInput, keyboard::saturn_code};
use top_host_api::{EventError, HostEvent, HostEventKind, Time};

/// Joypad bit positions in the host contract. The MD session maps Y/B/A
/// to A/B/C, L/X/R to X/Y/Z, and Select to Mode.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[repr(u8)]
pub enum Button {
    B,
    Y,
    Select,
    Start,
    Up,
    Down,
    Left,
    Right,
    A,
    X,
    L,
    R,
    /// The left trigger past half travel, or the button in its place.
    L2,
    R2,
    /// A press on the left stick.
    L3,
    R3,
}

impl Button {
    /// Whether it is one of the twelve buttons that the binding pages offer.
    /// The triggers and stick presses follow with their rows (ADR-0065 §13,
    /// step 4).
    #[must_use]
    pub const fn is_basic(self) -> bool {
        (self as u8) <= Self::R as u8
    }
}

/// Every host button, in the order of its joypad id.
pub(crate) const HOST_BUTTONS: [Button; 16] = [
    Button::B,
    Button::Y,
    Button::Select,
    Button::Start,
    Button::Up,
    Button::Down,
    Button::Left,
    Button::Right,
    Button::A,
    Button::X,
    Button::L,
    Button::R,
    Button::L2,
    Button::R2,
    Button::L3,
    Button::R3,
];

/// The buttons that default bindings and the older layouts know.
pub(crate) const BUTTONS: [Button; 12] = [
    Button::B,
    Button::Y,
    Button::Select,
    Button::Start,
    Button::Up,
    Button::Down,
    Button::Left,
    Button::Right,
    Button::A,
    Button::X,
    Button::L,
    Button::R,
];

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
pub enum Control {
    /// Physical key usage on USB HID keyboard page 0x07.
    Key(u16),
    /// Logical controller slot and physical `RetroPad` position.
    Gamepad(u8, Button),
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
pub enum Port {
    One,
    Two,
}

/// One host control bound to one button on a multi-seat console (`seat` in `0..8`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SeatBinding {
    pub control: Control,
    pub seat: u8,
    pub button: Button,
}

impl SeatBinding {
    #[must_use]
    pub const fn new(control: Control, seat: u8, button: Button) -> Self {
        Self {
            control,
            seat,
            button,
        }
    }
}

/// The desktop's independent controller maps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    #[default]
    MegaDrive,
    MasterSystem,
    GameGear,
    NeoGeoCd,
    Atari2600,
    /// The Neo Geo Pocket and Pocket Color: one stick, A, B and Option.
    NeoGeoPocket,
    /// Neo Geo AES / MVS cartridges: stick, A, B, C, D, Start and Select.
    NeoGeo,
    /// Game Boy and Game Boy Color: D-pad, B, A, Select and Start.
    GameBoy,
    /// Game Boy Advance: D-pad, B, A, L, R, Select and Start.
    GameBoyAdvance,
    /// Atari Lynx: D-pad, B, A, Option 1, Option 2 and Pause.
    Lynx,
    /// Super Nintendo / Super Famicom: D-pad, B, Y, A, X, L, R, Start, Select.
    Snes,
    /// Hosted libretro cores with two 12-button `RetroPad` controllers.
    Libretro,
    /// NES / Famicom: D-pad, B, A, Select, Start (plus Famicom Mic on Port 2).
    Nes,
    /// PC Engine / `TurboGrafx`-16: D-pad, II, I, Select and Run, plus III to
    /// VI for the Avenue pads.
    PcEngine,
    /// Atari 7800: D-pad, the two `ProLine` buttons, and the console's
    /// Pause, Select and Reset.
    Atari7800,
    /// PC-FX pad: D-pad, I-VI, Select, Run and the two MODE switches; or the
    /// PC-FX mouse.
    PcFx,
    /// Atari Jaguar pad: D-pad, C, B, A, Option and Pause. The keypad is a
    /// device profile.
    Jaguar,
    /// Game.com: D-pad, A to D, Menu, Pause, Sound and Power.
    Gamecom,
    /// Odyssey² and Videopac: two joysticks with one button. The keyboard is a
    /// device profile.
    Odyssey2,
    /// A family that declares its ports and controls (ADR-0065). It has no
    /// binding table and no defaults of its own.
    Declared,
}

impl Layout {
    pub const ALL: &'static [Self] = &[
        Self::MegaDrive,
        Self::MasterSystem,
        Self::GameGear,
        Self::NeoGeoCd,
        Self::Atari2600,
        Self::NeoGeoPocket,
        Self::NeoGeo,
        Self::GameBoy,
        Self::GameBoyAdvance,
        Self::Lynx,
        Self::Snes,
        Self::Libretro,
        Self::Nes,
        Self::PcEngine,
        Self::Atari7800,
        Self::PcFx,
        Self::Jaguar,
        Self::Gamecom,
        Self::Odyssey2,
    ];

    #[must_use]
    pub const fn ports(self) -> usize {
        match self {
            Self::Declared => 0,
            // The `TurboTap`'s other players come from its device profile.
            Self::GameGear
            | Self::NeoGeoPocket
            | Self::GameBoy
            | Self::GameBoyAdvance
            | Self::Lynx
            | Self::Gamecom
            | Self::PcEngine => 1,
            _ => 2,
        }
    }

    /// Whether the mouse drives this device. A layout answers for its devices
    /// once a family uses it beside declared ones ([`mixed`]).
    const fn takes_mouse(self, device: u32) -> bool {
        matches!(self, Self::Atari2600) && atari::takes_mouse(device)
    }

    pub(crate) const fn config_keys(self) -> Option<(&'static str, &'static str)> {
        Some(match self {
            Self::MegaDrive => ("bindings", "game_bindings"),
            Self::MasterSystem => ("sms_bindings", "game_sms_bindings"),
            Self::GameGear => ("gg_bindings", "game_gg_bindings"),
            Self::NeoGeoCd => ("ngcd_bindings", "game_ngcd_bindings"),
            Self::Atari2600 => ("a26_bindings", "game_a26_bindings"),
            Self::Atari7800 => ("a78_bindings", "game_a78_bindings"),
            Self::NeoGeoPocket => ("ngp_bindings", "game_ngp_bindings"),
            Self::NeoGeo => ("neogeo_bindings", "game_neogeo_bindings"),
            Self::GameBoy => ("gb_bindings", "game_gb_bindings"),
            Self::GameBoyAdvance => ("gba_bindings", "game_gba_bindings"),
            Self::Lynx => ("lynx_bindings", "game_lynx_bindings"),
            Self::Snes => ("snes_bindings", "game_snes_bindings"),
            Self::Libretro => ("libretro_bindings", "game_libretro_bindings"),
            Self::Nes => ("nes_bindings", "game_nes_bindings"),
            Self::PcEngine => ("pce_bindings", "game_pce_bindings"),
            Self::PcFx => ("pcfx_bindings", "game_pcfx_bindings"),
            Self::Jaguar => ("jag_bindings", "game_jag_bindings"),
            Self::Gamecom => ("gamecom_bindings", "game_gamecom_bindings"),
            Self::Odyssey2 => ("odyssey2_bindings", "game_odyssey2_bindings"),
            Self::Declared => return None,
        })
    }

    #[must_use]
    pub fn defaults(self) -> Vec<Binding> {
        if self == Self::Declared {
            return Vec::new();
        }
        if self == Self::MegaDrive {
            return default_bindings();
        }
        if self == Self::Libretro {
            return default_libretro_bindings();
        }
        // Twelve buttons on two ports: I on A, II on B, III on Y, IV on X,
        // V on L, VI on R and Run on Start. The MODE switches start unbound.
        if matches!(self, Self::Snes | Self::PcFx) {
            return default_snes_bindings();
        }
        if self == Self::Nes {
            return default_nes_bindings();
        }
        if self == Self::NeoGeoCd {
            return default_ngcd_bindings();
        }
        if self == Self::NeoGeo {
            return default_neogeo_bindings();
        }
        if self == Self::Atari2600 {
            return default_a26_bindings();
        }
        if self == Self::Atari7800 {
            return default_a78_bindings();
        }
        if self == Self::Jaguar {
            return default_jag_bindings();
        }
        if self == Self::Odyssey2 {
            return default_odyssey2_bindings();
        }
        if self == Self::NeoGeoPocket {
            return default_ngp_bindings();
        }
        if self == Self::GameBoy {
            return default_gb_bindings();
        }
        if self == Self::GameBoyAdvance {
            return default_gba_bindings();
        }
        if self == Self::Lynx {
            return default_lynx_bindings();
        }
        if self == Self::PcEngine {
            return default_pce_bindings();
        }
        if self == Self::Gamecom {
            return default_gamecom_bindings();
        }
        let mut bindings = vec![Binding::new(
            Control::Gamepad(0, Button::Start),
            Port::One,
            Button::Start,
        )];
        bindings.push(Binding::new(Control::Key(0x28), Port::One, Button::Start));
        if self == Self::MasterSystem {
            bindings.push(Binding::new(
                Control::Gamepad(0, Button::Select),
                Port::One,
                Button::Select,
            ));
            bindings.push(Binding::new(Control::Key(0x15), Port::One, Button::Select));
        }
        let buttons = [
            Button::Up,
            Button::Down,
            Button::Left,
            Button::Right,
            Button::B,
            Button::A,
        ];
        for (slot, port, keys) in [
            (0, Port::One, [0x52, 0x51, 0x50, 0x4f, 0x04, 0x16]),
            (1, Port::Two, [0x0c, 0x0e, 0x0d, 0x0f, 0x11, 0x10]),
        ]
        .into_iter()
        .take(self.ports())
        {
            for (button, key) in buttons.into_iter().zip(keys) {
                bindings.push(Binding::new(Control::Gamepad(slot, button), port, button));
                bindings.push(Binding::new(Control::Key(key), port, button));
            }
        }
        bindings
    }
}

/// Keep the running cartridge's Game Gear bindings on A, and add the
/// second controller and keyboard defaults for B. A's overrides take priority.
#[must_use]
pub fn linked_gg_bindings(mut a: Vec<Binding>) -> Vec<Binding> {
    a.retain(|binding| binding.port == Port::One);
    let b = Layout::MasterSystem
        .defaults()
        .into_iter()
        .filter(|binding| binding.port == Port::Two)
        .chain([
            Binding::new(Control::Gamepad(1, Button::Start), Port::Two, Button::Start),
            Binding::new(Control::Key(0x18), Port::Two, Button::Start), // U
        ]);
    for binding in b {
        if !a.iter().any(|first| first.control == binding.control) {
            a.push(binding);
        }
    }
    a
}

pub(crate) fn default_sms_bindings() -> Vec<Binding> {
    Layout::MasterSystem.defaults()
}

pub(crate) fn default_gg_bindings() -> Vec<Binding> {
    Layout::GameGear.defaults()
}

pub(crate) fn default_neogeo_bindings() -> Vec<Binding> {
    default_ngcd_bindings()
}

pub(crate) fn default_snes_bindings() -> Vec<Binding> {
    let mut bindings = default_bindings();
    // Bind Select to R (USB HID 0x15) on Port 1 so all 12 SNES buttons have keyboard defaults.
    bindings.push(Binding::new(Control::Key(0x15), Port::One, Button::Select));
    bindings
}

pub(crate) fn default_libretro_bindings() -> Vec<Binding> {
    let mut bindings = default_snes_bindings();
    // Port 2 uses IJKL for directions and N/M/comma/period for faces.
    let keys = [
        0x10, 0x11, 0x1c, 0x18, 0x0c, 0x0e, 0x0d, 0x0f, 0x37, 0x36, 0x19, 0x05,
    ];
    bindings.extend(
        BUTTONS
            .into_iter()
            .zip(keys)
            .map(|(button, key)| Binding::new(Control::Key(key), Port::Two, button)),
    );
    bindings
}

pub(crate) fn default_nes_bindings() -> Vec<Binding> {
    let buttons = [
        Button::Up,
        Button::Down,
        Button::Left,
        Button::Right,
        Button::B,
        Button::A,
        Button::Select,
        Button::Start,
    ];
    let mut bindings = Vec::new();
    for (slot, port, keys) in [
        // Port 1: Arrow keys, A (B), S (A), R (Select), Enter (Start)
        (
            0,
            Port::One,
            [0x52, 0x51, 0x50, 0x4f, 0x04, 0x16, 0x15, 0x28],
        ),
        // Port 2: I/K/J/L, N (B), M (A), U (Select), O (Start)
        (
            1,
            Port::Two,
            [0x0c, 0x0e, 0x0d, 0x0f, 0x11, 0x10, 0x18, 0x12],
        ),
    ] {
        for (button, key) in buttons.into_iter().zip(keys) {
            bindings.push(Binding::new(Control::Gamepad(slot, button), port, button));
            bindings.push(Binding::new(Control::Key(key), port, button));
        }
    }
    // Famicom controller 2 microphone mapped to X (gamepad) / H (USB HID 0x0b).
    bindings.push(Binding::new(
        Control::Gamepad(1, Button::X),
        Port::Two,
        Button::X,
    ));
    bindings.push(Binding::new(Control::Key(0x0b), Port::Two, Button::X));
    bindings
}

/// Jaguar rows: the D-pad, then A, B and C on the pad's east, south and west
/// buttons as they sit on the original, Option on Back and Pause on Start.
/// Port 1 uses the arrows, A, S, D, R and Enter; port 2 I/K/J/L, N, M, comma,
/// Y and U. The pad bits are libretro ids: A is `A`, B is `B`, C is `Y`,
/// Option is `Select` and Pause is `Start`.
pub(crate) fn default_jag_bindings() -> Vec<Binding> {
    let buttons = [
        Button::Up,
        Button::Down,
        Button::Left,
        Button::Right,
        Button::A,
        Button::B,
        Button::Y,
        Button::Select,
        Button::Start,
    ];
    let mut bindings = Vec::new();
    for (slot, port, keys) in [
        (
            0,
            Port::One,
            [0x52, 0x51, 0x50, 0x4f, 0x04, 0x16, 0x07, 0x15, 0x28],
        ),
        (
            1,
            Port::Two,
            [0x0c, 0x0e, 0x0d, 0x0f, 0x11, 0x10, 0x36, 0x1c, 0x18],
        ),
    ] {
        for (button, key) in buttons.into_iter().zip(keys) {
            bindings.push(Binding::new(Control::Gamepad(slot, button), port, button));
            bindings.push(Binding::new(Control::Key(key), port, button));
        }
    }
    bindings
}

pub(crate) fn default_ngcd_bindings() -> Vec<Binding> {
    let buttons = [
        Button::Up,
        Button::Down,
        Button::Left,
        Button::Right,
        Button::A,
        Button::B,
        Button::Y,
        Button::X,
        Button::Start,
        Button::Select,
    ];
    // Put the primary Neo Geo button on the south face button of a modern pad.
    let mut pad = buttons;
    pad.swap(4, 5);
    let mut bindings = Vec::new();
    for (slot, port, keys) in [
        (
            0,
            Port::One,
            [0x52, 0x51, 0x50, 0x4f, 0x04, 0x16, 0x07, 0x09, 0x28, 0x15],
        ),
        (
            1,
            Port::Two,
            [0x0c, 0x0e, 0x0d, 0x0f, 0x11, 0x10, 0x36, 0x37, 0x18, 0x1c],
        ),
    ] {
        for ((button, key), control) in buttons.into_iter().zip(keys).zip(pad) {
            bindings.push(Binding::new(Control::Gamepad(slot, control), port, button));
            bindings.push(Binding::new(Control::Key(key), port, button));
        }
    }
    bindings
}

/// Odyssey² rows: the directions and the button of both joysticks.
pub(crate) fn default_odyssey2_bindings() -> Vec<Binding> {
    let buttons = [
        Button::Up,
        Button::Down,
        Button::Left,
        Button::Right,
        Button::B,
    ];
    let mut bindings = Vec::new();
    for (slot, port, keys) in [
        (0, Port::One, [0x52, 0x51, 0x50, 0x4f, 0x04]),
        (1, Port::Two, [0x0c, 0x0e, 0x0d, 0x0f, 0x11]),
    ] {
        for (button, key) in buttons.into_iter().zip(keys) {
            bindings.push(Binding::new(Control::Gamepad(slot, button), port, button));
            bindings.push(Binding::new(Control::Key(key), port, button));
        }
    }
    bindings
}

/// Neo Geo Pocket rows: the stick, `B` and `A` on the pad's south and east
/// buttons, and Option on Start. Power is a hotkey, not a pad row, because it
/// is the console's own switch and ends the session.
pub(crate) fn default_ngp_bindings() -> Vec<Binding> {
    let buttons = [
        Button::Up,
        Button::Down,
        Button::Left,
        Button::Right,
        Button::B,
        Button::A,
        Button::Start,
    ];
    let keys = [0x52, 0x51, 0x50, 0x4f, 0x04, 0x16, 0x28];
    let mut bindings = Vec::new();
    for (button, key) in buttons.into_iter().zip(keys) {
        bindings.push(Binding::new(Control::Gamepad(0, button), Port::One, button));
        bindings.push(Binding::new(Control::Key(key), Port::One, button));
    }
    bindings
}

/// Game Boy and Game Boy Color rows: D-pad, `B` and `A` on the pad's south and
/// east buttons, `Select` on Back, and `Start` on Start.
pub(crate) fn default_gb_bindings() -> Vec<Binding> {
    let buttons = [
        Button::Up,
        Button::Down,
        Button::Left,
        Button::Right,
        Button::B,
        Button::A,
        Button::Select,
        Button::Start,
    ];
    let keys = [0x52, 0x51, 0x50, 0x4f, 0x04, 0x16, 0x15, 0x28];
    let mut bindings = Vec::new();
    for (button, key) in buttons.into_iter().zip(keys) {
        bindings.push(Binding::new(Control::Gamepad(0, button), Port::One, button));
        bindings.push(Binding::new(Control::Key(key), Port::One, button));
    }
    bindings
}

/// Game Boy Advance rows: the Game Boy rows plus `L` and `R` on the pad's
/// shoulder buttons (`Q` and `W` on the keyboard).
pub(crate) fn default_gba_bindings() -> Vec<Binding> {
    let mut bindings = default_gb_bindings();
    for (button, key) in [(Button::L, 0x14), (Button::R, 0x1a)] {
        bindings.push(Binding::new(Control::Gamepad(0, button), Port::One, button));
        bindings.push(Binding::new(Control::Key(key), Port::One, button));
    }
    bindings
}

/// PC Engine rows: the D-pad, `II` and `I` on the pad's south and east
/// buttons, as on the original pad, then Select and Run. III to VI are on the
/// other face and shoulder buttons, and on D, Q, W and E.
pub(crate) fn default_pce_bindings() -> Vec<Binding> {
    let mut bindings = default_gb_bindings();
    let extra = [Button::Y, Button::L, Button::X, Button::R];
    for (button, key) in extra.into_iter().zip([0x07, 0x14, 0x1a, 0x08]) {
        bindings.push(Binding::new(Control::Gamepad(0, button), Port::One, button));
        bindings.push(Binding::new(Control::Key(key), Port::One, button));
    }
    bindings
}

/// Game.com rows: the twelve buttons of a pad. A and B sit on the pad's east
/// and south buttons, C and D on its north and west ones, Menu on Back, Pause
/// on Start, Sound on L and Power on R.
pub(crate) fn default_gamecom_bindings() -> Vec<Binding> {
    let mut bindings = default_snes_bindings();
    bindings.retain(|binding| binding.port == Port::One);
    bindings
}

/// Atari Lynx rows: D-pad, `B` and `A` on the pad's south and east buttons,
/// Option 1 and Option 2 on `L` and `R`, and `Pause` on `Start`.
pub(crate) fn default_lynx_bindings() -> Vec<Binding> {
    let buttons = [
        Button::Up,
        Button::Down,
        Button::Left,
        Button::Right,
        Button::B,
        Button::A,
        Button::L,
        Button::R,
        Button::Start,
    ];
    let keys = [0x52, 0x51, 0x50, 0x4f, 0x04, 0x16, 0x14, 0x08, 0x28];
    let mut bindings = Vec::new();
    for (button, key) in buttons.into_iter().zip(keys) {
        bindings.push(Binding::new(Control::Gamepad(0, button), Port::One, button));
        bindings.push(Binding::new(Control::Key(key), Port::One, button));
    }
    bindings
}

/// Atari 7800 rows: the stick, the `ProLine` pad's left and right buttons on
/// `B` and `A`, and on the first port the console's Pause on `Start`, Select
/// on `Select` and Reset on `X`. Reset has no key: its hotkey presses it.
/// A controller also carries the other SNES buttons, which only a SNES2Atari
/// adapter reads.
pub(crate) fn default_a78_bindings() -> Vec<Binding> {
    let buttons = [
        Button::Up,
        Button::Down,
        Button::Left,
        Button::Right,
        Button::B,
        Button::A,
    ];
    let mut bindings = Vec::new();
    for (slot, port, keys) in [
        (0, Port::One, [0x52, 0x51, 0x50, 0x4f, 0x04, 0x16]),
        (1, Port::Two, [0x0c, 0x0e, 0x0d, 0x0f, 0x11, 0x10]),
    ] {
        for (button, key) in buttons.into_iter().zip(keys) {
            bindings.push(Binding::new(Control::Gamepad(slot, button), port, button));
            bindings.push(Binding::new(Control::Key(key), port, button));
        }
    }
    for button in [Button::Start, Button::Select, Button::X] {
        bindings.push(Binding::new(Control::Gamepad(0, button), Port::One, button));
    }
    for button in [Button::Y, Button::L, Button::R] {
        bindings.push(Binding::new(Control::Gamepad(0, button), Port::One, button));
    }
    for button in [
        Button::Y,
        Button::Select,
        Button::Start,
        Button::X,
        Button::L,
        Button::R,
    ] {
        bindings.push(Binding::new(Control::Gamepad(1, button), Port::Two, button));
    }
    bindings.push(Binding::new(Control::Key(0x28), Port::One, Button::Start));
    bindings.push(Binding::new(Control::Key(0x15), Port::One, Button::Select));
    bindings
}

/// Atari 2600 pad rows: the stick, Fire on `B`, and the second and third
/// buttons of a Booster Grip, Joystick 2B+ or Mega Drive pad on `A` and `Y`.
/// `Start` is the console's Game Reset and `Select` its Select switch.
pub(crate) fn default_a26_bindings() -> Vec<Binding> {
    let buttons = [
        Button::Up,
        Button::Down,
        Button::Left,
        Button::Right,
        Button::B,
        Button::A,
        Button::Y,
    ];
    let mut bindings = Vec::new();
    for (slot, port, keys) in [
        (0, Port::One, [0x52, 0x51, 0x50, 0x4f, 0x04, 0x16, 0x07]),
        (1, Port::Two, [0x0c, 0x0e, 0x0d, 0x0f, 0x11, 0x10, 0x33]),
    ] {
        for (button, key) in buttons.into_iter().zip(keys) {
            bindings.push(Binding::new(Control::Gamepad(slot, button), port, button));
            bindings.push(Binding::new(Control::Key(key), port, button));
        }
    }
    for button in [Button::Start, Button::Select] {
        bindings.push(Binding::new(Control::Gamepad(0, button), Port::One, button));
    }
    bindings.push(Binding::new(Control::Key(0x28), Port::One, Button::Start));
    bindings.push(Binding::new(Control::Key(0x15), Port::One, Button::Select));
    bindings
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Binding {
    pub control: Control,
    pub port: Port,
    pub button: Button,
    #[serde(flatten)]
    pub extra: toml::Table,
}

impl Binding {
    #[must_use]
    pub fn new(control: Control, port: Port, button: Button) -> Self {
        Self {
            control,
            port,
            button,
            extra: toml::Table::new(),
        }
    }
}

/// Port 1 keys from frontend plan section 6: arrows, A S D for the pad's
/// A B C, Q W E for X Y Z, Enter for Start. The pad letters sit at
/// `RetroPad` positions Y B A and L X R (plan 3.1). USB HID keyboard usages.
pub const DEFAULT_KEYS: [(u16, Button); 11] = [
    (0x52, Button::Up),
    (0x51, Button::Down),
    (0x50, Button::Left),
    (0x4F, Button::Right),
    (0x04, Button::Y),
    (0x16, Button::B),
    (0x07, Button::A),
    (0x14, Button::L),
    (0x1A, Button::X),
    (0x08, Button::R),
    (0x28, Button::Start),
];

/// Each gamepad slot drives its port position for position, and port 1
/// also takes [`DEFAULT_KEYS`].
#[must_use]
pub fn default_bindings() -> Vec<Binding> {
    [(0, Port::One), (1, Port::Two)]
        .into_iter()
        .flat_map(|(slot, port)| {
            BUTTONS.map(|button| Binding::new(Control::Gamepad(slot, button), port, button))
        })
        .chain(DEFAULT_KEYS.map(|(key, button)| Binding::new(Control::Key(key), Port::One, button)))
        .collect()
}

impl Control {
    /// A keyboard key and a controller button fill separate slots of a row.
    #[must_use]
    pub const fn is_key(self) -> bool {
        matches!(self, Self::Key(_))
    }
}

/// What [`assign`] changed besides the target row.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Assigned {
    /// Rows that no longer answer to the control, because it moved here.
    pub displaced: Vec<(Port, Button)>,
    /// What the target row answered to before, of the same kind.
    pub replaced: Vec<Control>,
}

/// Bind `control` to `button` on `port`, as a binding page does. The row
/// keeps one control of each kind, so a key replaces the row's keys and a
/// controller button its controller buttons. A control drives one row: it
/// leaves any other row it drove, which [`Assigned::displaced`] names so
/// the page can say so. Bindings this build could not read are not in the
/// list and are not touched. A binding the row already has stays as it
/// is, in place and with any fields this build does not know, and so does
/// each further record of it on that row (F10b, reference 342 review).
pub fn assign(
    bindings: &mut Vec<Binding>,
    control: Control,
    port: Port,
    button: Button,
) -> Assigned {
    let mut assigned = Assigned::default();
    let mut kept = false;
    bindings.retain(|binding| {
        let row = binding.port == port && binding.button == button;
        if binding.control == control {
            // Every record the row already has for the control stays, with
            // its own fields: rebinding to it changes nothing.
            if row {
                kept = true;
                return true;
            }
            assigned.displaced.push((binding.port, binding.button));
            return false;
        }
        if row && binding.control.is_key() == control.is_key() {
            assigned.replaced.push(binding.control);
            return false;
        }
        true
    });
    if !kept {
        bindings.push(Binding::new(control, port, button));
    }
    assigned
}

/// Remove every control from one row, as a binding page's Delete does.
/// Returns what the row answered to.
pub fn clear_row(bindings: &mut Vec<Binding>, port: Port, button: Button) -> Vec<Control> {
    let mut cleared = Vec::new();
    bindings.retain(|binding| {
        let row = binding.port == port && binding.button == button;
        if row {
            cleared.push(binding.control);
        }
        !row
    });
    cleared
}

/// One game's replacement for one pad row: the controls that press
/// `button` on `port` while that game runs, in place of the global row's
/// (Q95). An empty list leaves the row unbound for the game.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RowOverride {
    pub port: Port,
    pub button: Button,
    pub controls: Vec<Control>,
    #[serde(flatten)]
    pub extra: toml::Table,
}

impl RowOverride {
    #[must_use]
    pub fn new(port: Port, button: Button, controls: Vec<Control>) -> Self {
        Self {
            port,
            button,
            controls,
            extra: toml::Table::new(),
        }
    }
}

/// The controls of one row, in a stable order for comparison.
fn row_controls(bindings: &[Binding], port: Port, button: Button) -> Vec<Control> {
    let mut controls: Vec<_> = bindings
        .iter()
        .filter(|b| b.port == port && b.button == button)
        .map(|b| b.control)
        .collect();
    controls.sort_unstable();
    controls.dedup();
    controls
}

/// The bindings a game runs with: the global rows, each replaced by the
/// game's override where it has one.
#[must_use]
pub fn effective(global: &[Binding], overrides: &[RowOverride]) -> Vec<Binding> {
    let overridden = |port, button| {
        overrides
            .iter()
            .any(|row| row.port == port && row.button == button)
    };
    global
        .iter()
        .filter(|b| !overridden(b.port, b.button))
        .cloned()
        .chain(overrides.iter().flat_map(|row| {
            row.controls
                .iter()
                .map(|&control| Binding::new(control, row.port, row.button))
        }))
        .collect()
}

/// The overrides that turn `global` into `wanted`, given the game's
/// `previous` ones. A file may store several records for one row, each
/// with fields this build does not know; the row's controls are all of
/// theirs (see [`effective`]).
///
/// - A row this edit left as it was keeps every record it has, exactly as
///   stored and where it was stored, even where the global row has since
///   come to match it: the game stays pinned to it until the row is
///   edited, set to Use global or the game is reset.
/// - A row the edit changed is overridden where it differs from the global
///   row. Each of its records keeps the controls it still has, with its
///   own fields and place; new controls join the row's first record. A
///   record left with no control goes, unless the whole row is now
///   unbound, which its first record then says.
/// - New rows follow the stored ones, in button order.
///
/// So an edit that changes nothing gives back exactly what is stored, and
/// one that changes a row touches no record of another row (reference 342 review).
#[must_use]
pub fn overrides_for(
    global: &[Binding],
    wanted: &[Binding],
    previous: &[RowOverride],
) -> Vec<RowOverride> {
    // Each record with its place: its index in `previous`, or after them.
    let mut rows: Vec<(usize, RowOverride)> = Vec::new();
    for port in [Port::One, Port::Two] {
        for button in BUTTONS {
            let controls = row_controls(wanted, port, button);
            let stored: Vec<(usize, &RowOverride)> = previous
                .iter()
                .enumerate()
                .filter(|(_, row)| row.port == port && row.button == button)
                .collect();
            if !stored.is_empty() {
                let mut had: Vec<Control> = stored
                    .iter()
                    .flat_map(|(_, row)| row.controls.iter().copied())
                    .collect();
                had.sort_unstable();
                had.dedup();
                if had == controls {
                    rows.extend(stored.iter().map(|&(at, row)| (at, row.clone())));
                    continue;
                }
            }
            if controls == row_controls(global, port, button) {
                continue;
            }
            let mut edited: Vec<(usize, RowOverride)> = stored
                .iter()
                .map(|&(at, row)| {
                    let mut row = row.clone();
                    row.controls.retain(|control| controls.contains(control));
                    (at, row)
                })
                .collect();
            if edited.is_empty() {
                edited.push((usize::MAX, RowOverride::new(port, button, Vec::new())));
            }
            let added: Vec<Control> = controls
                .iter()
                .copied()
                .filter(|control| !edited.iter().any(|(_, row)| row.controls.contains(control)))
                .collect();
            edited[0].1.controls.extend(added);
            if controls.is_empty() {
                edited.truncate(1);
            } else {
                edited.retain(|(_, row)| !row.controls.is_empty());
            }
            rows.extend(edited);
        }
    }
    // Stored records keep their stored order; new rows follow, in the
    // button order they were made in (a stable sort).
    rows.sort_by_key(|(at, _)| *at);
    rows.into_iter().map(|(_, row)| row).collect()
}

/// Return one port's rows to [`default_bindings`], keeping the other
/// port's. A default control that the other port uses leaves it. A
/// binding that already is a default stays as stored, with any fields
/// this build does not know.
pub fn reset_port(bindings: &mut Vec<Binding>, port: Port) {
    reset_layout_rows(bindings, Layout::MegaDrive, port, |_| true);
}

pub fn reset_layout_rows(
    bindings: &mut Vec<Binding>,
    layout: Layout,
    port: Port,
    in_section: impl Fn(Button) -> bool,
) {
    let defaults: Vec<_> = layout
        .defaults()
        .into_iter()
        .filter(|binding| binding.port == port && in_section(binding.button))
        .collect();
    let is_default = |binding: &Binding| {
        defaults.iter().any(|d| {
            (d.control, d.port, d.button) == (binding.control, binding.port, binding.button)
        })
    };
    bindings.retain(|binding| {
        if binding.port == port && in_section(binding.button) {
            is_default(binding)
        } else {
            !defaults.iter().any(|d| d.control == binding.control)
        }
    });
    for default in defaults {
        if !bindings.iter().any(|b| {
            (b.control, b.port, b.button) == (default.control, default.port, default.button)
        }) {
            bindings.push(default);
        }
    }
}

/// A USB HID keyboard usage override for one SC contact. `contact` is
/// the row nibble followed by the bit nibble, or 0x70 for RESET.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScKeyBinding {
    pub contact: u8,
    pub usage: u16,
}

impl ScKeyBinding {
    #[must_use]
    pub fn control(self) -> Option<Control> {
        (self.usage != 0 && !is_system_key(self.usage)).then_some(Control::Key(self.usage))
    }
}

const SC_RESET: u8 = 0x70;

// HID usages, in PPI bit order. Zero marks an unwired position.
const SC_KEYS: [[u16; 12]; 7] = [
    [
        0x1e, 0x14, 0x04, 0x1d, 0x2b, 0x36, 0x0e, 0x0c, 0x25, 0, 0, 0,
    ],
    [
        0x1f, 0x1a, 0x16, 0x1b, 0x2c, 0x37, 0x0f, 0x12, 0x26, 0, 0, 0,
    ],
    [
        0x20, 0x08, 0x07, 0x06, 0x4a, 0x38, 0x33, 0x13, 0x27, 0, 0, 0,
    ],
    [
        0x21, 0x15, 0x09, 0x19, 0x2a, 0x55, 0x34, 0x35, 0x2d, 0, 0, 0,
    ],
    [0x22, 0x17, 0x0a, 0x05, 0, 0x51, 0x30, 0x2f, 0x2e, 0, 0, 0],
    [0x23, 0x1c, 0x0b, 0x11, 0, 0x50, 0x28, 0, 0x31, 0, 0, 0x4d],
    [
        0x24, 0x18, 0x0d, 0x10, 0, 0x4f, 0x52, 0, 0x4b, 0x4e, 0x49, 0xe1,
    ],
];

// One host-keyboard rule (`typing::TypingKeys`, ADR-0067 §4.2 H6–H8) replaces
// the old SC-3000 reserved-usage list.

fn sc_level(pressed: &BTreeSet<Control>, profiles: &ProfileBindings) -> HostEventKind {
    let held = |contact, usage| {
        if let Some(control) = profiles
            .devices
            .get(&(0, Profile::ScKeyboard))
            .and_then(|rows| rows.get(&u16::from(contact)))
        {
            return control.is_some_and(|control| pressed.contains(&control));
        }
        usage != 0
            && (pressed.contains(&Control::Key(usage))
                || (usage == 0xe1 && pressed.contains(&Control::Key(0xe5))))
    };
    let rows = core::array::from_fn(|row| {
        (0u8..).zip(SC_KEYS[row]).fold(0, |mask, (bit, usage)| {
            let contact = u8::try_from(row).expect("seven rows") * 16 + bit;
            mask | (u16::from(usage != 0 && held(contact, usage)) << bit)
        })
    });
    HostEventKind::ScKeyboard {
        rows,
        reset: held(SC_RESET, 0x4c),
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ControlChange {
    pub control: Control,
    pub pressed: bool,
}

/// One captured keyboard transition in typing mode, carrying the character the
/// host produced on press for layout by character (ADR-0067 §4.4, H13).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TypedKey {
    pub control: Control,
    pub pressed: bool,
    pub character: Option<char>,
}

impl TypedKey {
    /// Drop the character, keeping the physical control transition.
    #[must_use]
    pub const fn edge(self) -> ControlChange {
        ControlChange {
            control: self.control,
            pressed: self.pressed,
        }
    }
}

/// One change of a game control, on the runtime's host clock.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InputChange {
    /// Counts the changes; says nothing about which control it was.
    pub sequence: u64,
    /// When the host read it from its event queue. The device or the system
    /// may have held it for longer.
    pub dequeued: std::time::Duration,
    /// When the provider first offered it to a field.
    pub published: std::time::Duration,
}

/// Which publication of the host's controls a poll sampled. Measurement
/// only: it never reaches a session.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct InputStamp {
    pub publication: u64,
    /// The newest change it holds, if any was ever published.
    pub change: Option<InputChange>,
}

/// Nonblocking core-thread view of the input device. A platform event pump
/// can queue changes for this view without moving its device to the core thread.
pub trait InputProvider: Send {
    /// The publication that the last poll sampled. `None` from a host that
    /// does not number them.
    fn stamp(&self) -> Option<InputStamp> {
        None
    }
    /// A complete pointer sample from the same host pump as the pad sample.
    fn gun(&mut self) -> Option<top_host_api::GunInput> {
        None
    }
    /// Publish the desktop's transformed pointer for the next field.
    /// `None` cancels pointer input (focus, menus or device changes); a
    /// buffered provider must discard pending presses and release held buttons.
    fn set_gun(&self, _input: Option<top_host_api::GunInput>) {}
    /// Whether what [`Self::set_gun`] publishes is a contact pointer. A gun
    /// keeps the aim of its shot while the shot lasts; a contact follows the
    /// pointer.
    fn set_contact_pointer(&self, _contact: bool) {}
    /// Captured physical keyboard transitions in host order, including short taps.
    /// Admit at most `capacity` transitions; retain the rest until later fields.
    fn keyboard(&mut self, _capacity: usize, _change: &mut dyn FnMut(ControlChange)) {}
    /// Captured keyboard transitions with the host character on press
    /// (ADR-0067 §4.4). Defaults to [`Self::keyboard`] with `character: None`.
    fn keyboard_typed(&mut self, capacity: usize, change: &mut dyn FnMut(TypedKey)) {
        self.keyboard(capacity, &mut |edge| {
            change(TypedKey {
                control: edge.control,
                pressed: edge.pressed,
                character: None,
            });
        });
    }
    /// Drop buffered typing while paused; synchronize currently held keys on resume.
    fn set_suspended(&self, _suspended: bool) {
        self.clear_gun_pulses();
    }
    fn mouse(&mut self) -> TrackballInput {
        TrackballInput::default()
    }
    fn set_mouse(&self, _input: Option<TrackballInput>) {}
    /// The sensor sample of a Game Boy Advance cartridge for the next field.
    fn gba_sensors(&mut self) -> Option<crate::gba_sensors::GbaSensorSample> {
        None
    }
    /// `None` leaves the cartridge with its last sample. Only a running
    /// session with sensors publishes one.
    fn set_gba_sensors(&self, _sample: Option<crate::gba_sensors::GbaSensorSample>) {}
    fn trackball(&mut self) -> TrackballInput {
        TrackballInput::default()
    }
    /// The analog sticks of the first four controller slots, sampled with the
    /// buttons. A host without sticks reports them centred.
    fn sticks(&mut self) -> Sticks {
        Sticks::default()
    }
    /// The analog triggers of the same slots, sampled with the buttons. Past
    /// half travel a trigger is [`Button::L2`] or [`Button::R2`] too.
    fn triggers(&mut self) -> Triggers {
        Triggers::default()
    }
    /// The sticks even while the UI has the controllers: what a calibration
    /// screen measures.
    fn raw_sticks(&mut self) -> Sticks {
        self.sticks()
    }
    /// The triggers in the same way, for a mapping row that waits.
    fn raw_triggers(&mut self) -> Triggers {
        self.triggers()
    }
    fn set_trackball(&self, _input: Option<TrackballInput>) {}
    /// Discard buffered gun edges when the emulated timeline changes.
    fn clear_gun_pulses(&self) {}
    fn poll(&mut self, field: u64, change: &mut dyn FnMut(ControlChange));

    /// The device that currently owns the host keyboard in typing mode, or
    /// `None` in play mode or while a dialog/menu suspends typing (ADR-0067 §4.2).
    fn typing_target(&self) -> Option<top_host_api::DevicePath> {
        None
    }

    /// Drop typing mode and any held keyboard keys when a session closes.
    fn release_typing(&self) {}
}

#[derive(Clone, Default)]
pub struct ScriptedInput {
    changes: BTreeMap<u64, Vec<ControlChange>>,
}

impl ScriptedInput {
    pub fn push(&mut self, field: u64, change: ControlChange) {
        self.changes.entry(field).or_default().push(change);
    }
}

impl InputProvider for ScriptedInput {
    fn poll(&mut self, field: u64, change: &mut dyn FnMut(ControlChange)) {
        if let Some(changes) = self.changes.remove(&field) {
            changes.into_iter().for_each(change);
        }
    }
}

/// The host's provider, and the changes that the present field's poll gave.
struct Host {
    provider: Box<dyn InputProvider>,
    changes: Vec<ControlChange>,
    shared: Option<Shared>,
}

/// The pointers of one field that two latches read ([`mixed`]). A provider
/// gives each sample once.
#[derive(Default)]
struct Shared {
    gun: Option<GunInput>,
    /// The provider gave its gun, which may be none.
    aimed: bool,
    mouse: Option<TrackballInput>,
    trackball: Option<TrackballInput>,
    /// The other latch has the mouse.
    hidden: bool,
}

impl Host {
    fn new(provider: impl InputProvider + 'static) -> Self {
        Self {
            provider: Box::new(provider),
            changes: Vec::new(),
            shared: None,
        }
    }

    /// Keep the pointers of this field. `aim` is a sample already taken.
    fn share(&mut self, aim: Option<GunInput>) {
        self.shared = Some(Shared {
            gun: aim,
            aimed: aim.is_some(),
            ..Shared::default()
        });
    }

    fn unshare(&mut self) {
        self.shared = None;
    }

    fn hide_mouse(&mut self, hidden: bool) {
        if let Some(shared) = &mut self.shared {
            shared.hidden = hidden;
        }
    }

    fn gun(&mut self) -> Option<GunInput> {
        match &mut self.shared {
            Some(shared) => {
                if !std::mem::replace(&mut shared.aimed, true) {
                    shared.gun = self.provider.gun();
                }
                shared.gun
            }
            None => self.provider.gun(),
        }
    }

    fn mouse(&mut self) -> TrackballInput {
        match &mut self.shared {
            Some(shared) if shared.hidden => TrackballInput::default(),
            Some(shared) => *shared.mouse.get_or_insert_with(|| self.provider.mouse()),
            None => self.provider.mouse(),
        }
    }

    fn trackball(&mut self) -> TrackballInput {
        match &mut self.shared {
            Some(shared) if shared.hidden => TrackballInput::default(),
            Some(shared) => *shared
                .trackball
                .get_or_insert_with(|| self.provider.trackball()),
            None => self.provider.trackball(),
        }
    }

    fn poll(&mut self, field: u64, change: &mut dyn FnMut(ControlChange)) {
        self.provider.poll(field, &mut |next| {
            self.changes.push(next);
            change(next);
        });
    }
}

impl std::ops::Deref for Host {
    type Target = dyn InputProvider;

    fn deref(&self) -> &Self::Target {
        &*self.provider
    }
}

impl std::ops::DerefMut for Host {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut *self.provider
    }
}

/// Remember short presses even when the desktop sees only the next field.
/// A selection can take several keys before the player moves a controller.
#[derive(Clone, Copy, Eq, PartialEq)]
enum StartKeys {
    Waiting,
    Pressed,
    Played,
}

pub struct Input {
    provider: Host,
    bindings: Vec<Binding>,
    pressed: BTreeSet<Control>,
    /// Physical host keys held in typing mode (drained from `provider.keyboard`).
    typing_pressed: BTreeSet<Control>,
    /// The path that owned `typing_pressed` on the previous field.
    typing_path: Option<top_host_api::DevicePath>,
    last_field: Option<u64>,
    layout: Layout,
    profiles: ProfileBindings,
    active_pads: Option<([Option<Profile>; 2], Vec<Binding>)>,
    board: InputBoard,
    pbc: bool,
    previous_devices: [Option<u32>; 2],
    linked_game_gears: bool,
    seat_bindings: Option<(u8, Vec<SeatBinding>)>,
    keyboard_capacity: usize,
    adapter_keys: BTreeMap<(usize, u16), u8>,
    atari: atari::State,
    a7800: a7800::State,
    jaguar: jaguar::State,
    a8: a8::State,
    declared: declared::State,
    start_keys: StartKeys,
    declares: Declares,
    /// On a bench seat without host player 1, host keyboard keys reach only
    /// quick keys that received a bench §4.3 column (ADR-0067 §8 B3).
    keyboard_quick_only: bool,
}

/// Which devices of a game's family have declared controls
/// ([`crate::family::FAMILIES`]).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Declares {
    /// The family has only its older layout.
    #[default]
    Nothing,
    /// All of them: while every port is empty, nothing is sent.
    Everything,
    /// Some: a port with one of the others keeps the older layout ([`mixed`]).
    Mixed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum InputBoard {
    Standard,
    Sg,
    Sc,
}

impl Input {
    #[must_use]
    pub const fn declares(mut self, declares: Declares) -> Self {
        self.declares = declares;
        self
    }

    /// The publication behind the last latch.
    pub(crate) fn stamp(&self) -> Option<InputStamp> {
        self.provider.stamp()
    }

    #[must_use]
    pub fn new(provider: impl InputProvider + 'static, bindings: Vec<Binding>) -> Self {
        Self::for_layout(provider, bindings, Layout::MegaDrive)
    }

    #[must_use]
    pub fn for_layout(
        provider: impl InputProvider + 'static,
        bindings: Vec<Binding>,
        layout: Layout,
    ) -> Self {
        let mut declared = declared::State::default();
        declared.follow(&bindings);
        Self {
            provider: Host::new(provider),
            bindings,
            pressed: BTreeSet::new(),
            typing_pressed: BTreeSet::new(),
            typing_path: None,
            last_field: None,
            layout,
            profiles: ProfileBindings::default(),
            active_pads: None,
            board: InputBoard::Standard,
            pbc: false,
            previous_devices: [None; 2],
            linked_game_gears: false,
            seat_bindings: None,
            keyboard_capacity: 16,
            adapter_keys: BTreeMap::new(),
            atari: atari::State::default(),
            a7800: a7800::State::default(),
            jaguar: jaguar::State::default(),
            a8: a8::State::default(),
            declared,
            start_keys: StartKeys::Waiting,
            declares: Declares::Nothing,
            keyboard_quick_only: false,
        }
    }

    /// Read the controls from another provider.
    pub(crate) fn set_provider(&mut self, provider: impl InputProvider + 'static) {
        self.provider = Host::new(provider);
    }

    /// Whether the session reads keyboard events from the host typing queue.
    pub(crate) fn reads_matrix(&self) -> bool {
        self.board == InputBoard::Sc
            || self.layout == Layout::Atari2600
            || self.has_a8_keyboard()
            || self.declared.has_keyboard()
    }

    /// Resolve a host typing target to a declared keyboard path on this seat.
    pub(crate) fn typing_path(
        &self,
        requested: top_host_api::DevicePath,
    ) -> Option<top_host_api::DevicePath> {
        self.declared.typing_path(requested)
    }

    /// Restrict host keyboard keys on this bench seat to quick keys only
    /// (ADR-0067 §8 B3).
    pub(crate) fn set_keyboard_quick_only(&mut self, only: bool) {
        self.keyboard_quick_only = only;
    }

    /// Apply bench-wide §4.3 quick-key default columns (ADR-0067 §8 B3).
    pub(crate) fn set_bench_key_columns(
        &mut self,
        overrides: BTreeMap<top_host_api::DevicePath, [bool; 2]>,
    ) {
        self.declared.set_bench_key_columns(overrides);
    }

    /// Synchronise latch state after `Bench::route` released a port directly on
    /// the seat (ADR-0067 §8 B5).
    pub(crate) fn route_released_port(&mut self, port: u8) {
        self.pressed
            .retain(|control| !matches!(control, Control::Gamepad(slot, _) if *slot == port));
        self.declared.route_released_port(port);
    }

    /// Synchronise latch state after `Bench::route` released console keys
    /// directly on the seat (ADR-0067 §8 B5).
    pub(crate) fn route_released_console(&mut self) {
        self.pressed.retain(|control| !control.is_key());
        self.typing_pressed.clear();
        self.typing_path = None;
        self.declared.route_released_console();
    }

    pub(crate) fn configure(&mut self, bindings: Vec<Binding>, profiles: ProfileBindings) {
        self.set_bindings(bindings);
        if self.declared.bind(&profiles.declared) {
            self.typing_pressed.clear();
        }
        self.profiles = profiles;
        self.active_pads = None;
    }

    pub fn set_profiles(&mut self, profiles: ProfileBindings) {
        if self.declared.bind(&profiles.declared) {
            self.typing_pressed.clear();
        }
        self.profiles = profiles;
        self.active_pads = None;
    }

    pub fn set_discrete_board(&mut self, discrete: bool) {
        if self.board != InputBoard::Sc {
            self.board = if discrete {
                InputBoard::Sg
            } else {
                InputBoard::Standard
            };
        }
    }

    /// Enable frame-boundary matrix sampling for an SC-3000 session.
    #[must_use]
    pub fn with_sc_keyboard(mut self, bindings: Vec<ScKeyBinding>) -> Self {
        self.board = InputBoard::Sc;
        for binding in bindings {
            self.profiles
                .devices
                .entry((0, Profile::ScKeyboard))
                .or_default()
                .insert(u16::from(binding.contact), binding.control());
        }

        self
    }

    /// Latch a second independent Game Gear pad on port 1.
    #[must_use]
    pub fn with_linked_game_gears(mut self) -> Self {
        self.linked_game_gears = true;
        self
    }

    /// Route host controls to `2..=8` multi-seat console ports (`0..seats`).
    #[must_use]
    pub fn with_seat_bindings(mut self, seats: u8, bindings: Vec<SeatBinding>) -> Self {
        self.seat_bindings = Some((seats.clamp(2, 8), bindings));
        self
    }

    pub(crate) fn set_seat_bindings(&mut self, seats: u8, bindings: Vec<SeatBinding>) {
        self.seat_bindings = Some((seats.clamp(2, 8), bindings));
    }

    /// Sample the converter's independent Pause transitions in poll order.
    #[must_use]
    pub fn with_power_base_converter(mut self) -> Self {
        self.pbc = true;
        self
    }

    /// Takes effect at the next field's sample. Held controls stay held.
    pub(crate) fn set_bindings(&mut self, bindings: Vec<Binding>) {
        self.declared.follow(&bindings);
        self.bindings = bindings;
        self.active_pads = None;
    }

    pub(crate) fn clear_gun_pulses(&self) {
        self.provider.clear_gun_pulses();
    }

    pub(crate) fn set_suspended(&self, suspended: bool) {
        self.provider.set_suspended(suspended);
    }

    pub(crate) fn set_keyboard_capacity(&mut self, capacity: usize) {
        self.keyboard_capacity = capacity;
    }

    /// Open in-play key pickers for [`crate::Status`] (ADR-0067 §5.3).
    #[must_use]
    pub(crate) fn key_pickers(&self) -> KeyPickers {
        self.declared.key_pickers()
    }

    pub(crate) fn played_after_start_key(&self) -> bool {
        self.start_keys == StartKeys::Played
    }

    pub(crate) fn loaded(&mut self) {
        self.clear_gun_pulses();
        self.adapter_keys.clear();
        self.forget_older();
        self.a8.loaded();
        self.declared.loaded();
        self.last_field = None;
    }

    /// Forget what the older layouts last sent, so that they send it again.
    fn forget_older(&mut self) {
        self.atari.loaded();
        self.a7800.loaded();
        self.jaguar.release();
    }

    pub(crate) fn observe_devices(&mut self, devices: [Option<u32>; 2]) {
        self.adapter_keys
            .retain(|&(port, _), _| self.previous_devices[port] == devices[port]);
        self.previous_devices = devices;
    }

    pub(crate) fn latch(
        &mut self,
        field: u64,
        cut: Time,
        devices: [Option<u32>; 2],
        mut push: impl FnMut(HostEvent) -> Result<(), EventError>,
    ) -> Result<(), EventError> {
        if self.last_field == Some(field) {
            return Ok(());
        }
        self.last_field = Some(field);
        let held = self.declared.has_keys().then(|| self.pressed.clone());
        self.provider.changes.clear();
        // A keyboard can share a machine with older pads or declared
        // controllers. Count only a move the machine accepted after the key.
        let mut start = self.start_keys;
        let result = self.latch_layout(field, cut, devices, |event| {
            let playing = start == StartKeys::Pressed
                && match &event.kind {
                    HostEventKind::Pad { buttons, .. } => *buttons != 0,
                    HostEventKind::Device { path, input } => {
                        *path != DevicePath::CONSOLE
                            && *input != top_host_api::DeviceInput::default()
                    }
                    _ => false,
                };
            push(event)?;
            if playing {
                start = StartKeys::Played;
            }
            Ok(())
        });
        self.start_keys = start;
        let Some(held) = held else {
            return result;
        };
        let changes = std::mem::take(&mut self.provider.changes);
        result.and(self.latch_keys(held, &changes, cut, push))
    }

    fn latch_layout(
        &mut self,
        field: u64,
        cut: Time,
        devices: [Option<u32>; 2],
        mut push: impl FnMut(HostEvent) -> Result<(), EventError>,
    ) -> Result<(), EventError> {
        self.observe_devices(devices);
        if self.declares == Declares::Mixed && !self.declared.is_empty() {
            return self.latch_mixed(field, cut, devices, push);
        }
        if !self.declared.is_empty() {
            let console = self.sample_a8_keyboard(cut, &mut push)?;
            return self.latch_declared(field, cut, push, |path, sample, changed| {
                console
                    .filter(|_| path == top_host_api::DevicePath::CONSOLE)
                    .map_or(changed, |console| console.sample(sample))
            });
        }
        if self.declares == Declares::Everything || self.layout == Layout::Declared {
            self.provider.poll(field, &mut |change| {
                apply_change(&mut self.pressed, change);
            });
            return Ok(());
        }
        self.latch_older(field, cut, devices, push)
    }

    /// The sample of a layout from before the declared controls.
    #[allow(clippy::too_many_lines)] // Keep the frame sample and its event ordering together.
    fn latch_older(
        &mut self,
        field: u64,
        cut: Time,
        devices: [Option<u32>; 2],
        mut push: impl FnMut(HostEvent) -> Result<(), EventError>,
    ) -> Result<(), EventError> {
        if let Some((seats, seat_bindings)) = &self.seat_bindings {
            let count = usize::from(*seats).min(8);
            let quick_only = self.keyboard_quick_only;
            let seat_masks = |pressed: &BTreeSet<Control>| {
                let mut masks = [0u16; 8];
                for binding in seat_bindings {
                    if quick_only && binding.control.is_key() {
                        continue;
                    }
                    let seat = usize::from(binding.seat);
                    if seat < count && pressed.contains(&binding.control) {
                        masks[seat] |= 1 << (binding.button as u8);
                    }
                }
                masks
            };
            let pad = |seat: usize, buttons| HostEvent {
                at: Some(cut),
                kind: HostEventKind::Pad {
                    port: u32::try_from(seat).expect("seat index fits u32"),
                    buttons,
                },
            };
            let mut levels = seat_masks(&self.pressed);
            let mut sent = [false; 8];
            let mut result = Ok(());
            self.provider.poll(field, &mut |change| {
                apply_change(&mut self.pressed, change);
                let next = seat_masks(&self.pressed);
                for seat in 0..count {
                    if next[seat] != levels[seat] {
                        result = result.and_then(|()| push(pad(seat, next[seat])));
                        sent[seat] = true;
                    }
                }
                levels = next;
            });
            result?;
            for (seat, buttons) in seat_masks(&self.pressed)
                .into_iter()
                .take(count)
                .enumerate()
            {
                if !sent[seat] {
                    push(pad(seat, buttons))?;
                }
            }
            return Ok(());
        }
        if self.layout == Layout::Atari2600 {
            return self.latch_atari(field, cut, devices, push);
        }
        if self.layout == Layout::Atari7800 {
            return self.latch_a7800(field, cut, devices, push);
        }
        if self.layout == Layout::Jaguar {
            return self.latch_jaguar(field, cut, devices, push);
        }
        // Hosted cores take live pad levels at the next run.
        let at = (self.layout != Layout::Libretro).then_some(cut);
        let pad = |port: usize, buttons| HostEvent {
            at,
            kind: HostEventKind::Pad {
                port: [0, 1][port],
                buttons,
            },
        };
        let profiles = devices.map(|device| {
            if self.pbc && device.is_none() {
                Some(Profile::SmsPad)
            } else {
                Profile::attached(self.layout, device, self.board != InputBoard::Standard)
            }
        });
        if self
            .active_pads
            .as_ref()
            .is_some_and(|(previous, _)| *previous != profiles)
        {
            self.active_pads = None;
        }
        let (_, bindings) = self.active_pads.get_or_insert_with(|| {
            (
                profiles,
                self.profiles.active_pads(&self.bindings, profiles),
            )
        });
        // The PC-FX MODE switches sit above the twelve pad buttons, so they
        // bind per device rather than through the shared rows.
        let extra = (self.layout == Layout::PcFx).then_some(&self.profiles);
        let declared = &self.declared;
        let quick_only = self.keyboard_quick_only;
        let masks = |pressed: &BTreeSet<Control>, capture| {
            let suppress_keys = capture || quick_only;
            let picking = declared.picking_controllers(pressed, suppress_keys);
            let filtered;
            let pressed = if picking.is_empty() {
                pressed
            } else {
                filtered = pressed
                    .iter()
                    .copied()
                    .filter(|c| !c.slot().is_some_and(|slot| picking.contains(slot)))
                    .collect();
                &filtered
            };
            let mut masks = pad_masks(bindings, pressed, suppress_keys);
            if let Some(extra) = extra {
                for (port, mask) in masks.iter_mut().enumerate() {
                    *mask = extra.buttons(port, profiles[port], *mask, pressed, suppress_keys);
                }
            }
            masks
        };
        if self.board == InputBoard::Sc {
            self.provider.poll(field, &mut |change| {
                apply_change(&mut self.pressed, change);
            });
            let typing = self.provider.typing_target() == Some(top_host_api::DevicePath::CONSOLE);
            if typing {
                let mut changes = Vec::new();
                self.provider
                    .keyboard(256, &mut |change| changes.push(change));
                for change in changes {
                    apply_change(&mut self.typing_pressed, change);
                }
            } else {
                self.provider.keyboard(256, &mut |_| {});
                self.typing_pressed.clear();
            }
            let kind = if typing {
                let mut all = self.pressed.clone();
                all.extend(&self.typing_pressed);
                sc_level(&all, &self.profiles)
            } else {
                HostEventKind::ScKeyboard {
                    rows: [0; 7],
                    reset: false,
                }
            };
            push(HostEvent {
                at: Some(cut),
                kind,
            })?;
            return masks(&self.pressed, typing)
                .into_iter()
                .enumerate()
                .try_for_each(|(port, buttons)| push(pad(port, buttons)));
        }
        let typing_target = self.provider.typing_target();
        if (self.layout == Layout::MegaDrive && !self.pbc) || self.layout == Layout::Snes {
            let mut keys = Vec::new();
            self.provider
                .keyboard(self.keyboard_capacity, &mut |change| keys.push(change));
            for change in keys {
                let Control::Key(usage) = change.control else {
                    continue;
                };
                let held_anywhere =
                    !change.pressed && self.adapter_keys.keys().any(|&(_, held)| held == usage);
                for (port, profile) in profiles.into_iter().enumerate() {
                    let Some(profile) = profile.filter(|profile| profile.is_md_keyboard()) else {
                        continue;
                    };
                    let path = top_host_api::DevicePath::port(u32::try_from(port).unwrap_or(0));
                    let targeted = typing_target.is_none_or(|target| target == path);
                    let key = (port, usage);
                    let code = if change.pressed {
                        if !targeted {
                            continue;
                        }
                        self.profiles
                            .keyboard_code(port, profile, usage)
                            .inspect(|&code| {
                                self.adapter_keys.insert(key, code);
                            })
                    } else if let Some(code) = self.adapter_keys.remove(&key) {
                        Some(code)
                    } else if !held_anywhere && typing_target == Some(path) {
                        self.profiles.keyboard_code(port, profile, usage)
                    } else {
                        None
                    };
                    if let Some(code) = code {
                        let port = [0, 1][port];
                        let send = |kind| {
                            push(HostEvent {
                                at: Some(cut),
                                kind,
                            })
                        };
                        if profile == Profile::XbandKeyboard {
                            top_host_api::keyboard::send_xband_key(
                                port,
                                code,
                                change.pressed,
                                send,
                            )?;
                        } else {
                            top_host_api::keyboard::send_key(
                                port,
                                profile == Profile::Ps2Keyboard,
                                code,
                                change.pressed,
                                send,
                            )?;
                        }
                    }
                }
            }
        }

        let ports = if self.linked_game_gears {
            2
        } else {
            self.layout.ports()
        };
        let ordered = self.pbc || self.layout != Layout::MegaDrive;
        let typing_on = typing_target.is_some();
        let mut levels = if ordered {
            masks(&self.pressed, typing_on)
        } else {
            [0; 2]
        };
        let mut sent = [false; 2];
        let mut result = Ok(());
        self.provider.poll(field, &mut |change| {
            apply_change(&mut self.pressed, change);
            if ordered {
                let next = masks(&self.pressed, typing_on);
                for port in 0..ports {
                    if next[port] != levels[port] {
                        result = result.and_then(|()| push(pad(port, next[port])));
                        sent[port] = true;
                    }
                }
                levels = next;
            }
        });
        result?;
        for (port, buttons) in masks(&self.pressed, typing_on)
            .into_iter()
            .take(ports)
            .enumerate()
        {
            if !sent[port] {
                push(pad(port, buttons))?;
            }
        }
        if let Some(sample) = self.provider.gba_sensors() {
            push(sample.event(cut))?;
        }
        if self.layout == Layout::MegaDrive && !self.pbc {
            for (port, device) in [0, 1].into_iter().zip(devices) {
                if matches!(
                    device,
                    Some(top_session::MD_TEAM_PLAYER | top_session::MD_EA_TAP)
                ) {
                    let ea = device == Some(top_session::MD_EA_TAP);
                    for socket in 0..4 {
                        let slot = top_host_api::multitap_pad(
                            u8::try_from(port).expect("two ports"),
                            socket,
                            ea,
                        );
                        let map = self.profiles.devices.get(&(
                            port as usize,
                            if ea {
                                Profile::EaTap
                            } else {
                                Profile::TeamPlayer
                            },
                        ));
                        let mut buttons = 0;
                        for button in BUTTONS {
                            let action = 16 * u16::from(socket) + button as u16;
                            let control = map
                                .and_then(|rows| rows.get(&action))
                                .copied()
                                .unwrap_or(Some(Control::Gamepad(slot, button)));
                            if control.is_some_and(|c| self.pressed.contains(&c)) {
                                buttons |= 1 << (button as u16);
                            }
                        }
                        push(HostEvent {
                            at: Some(cut),
                            kind: HostEventKind::TapPad {
                                ea,
                                port,
                                socket,
                                buttons,
                            },
                        })?;
                    }
                }
            }
            for (port, device) in [0, 1].into_iter().zip(devices) {
                if device == Some(top_session::MD_TEN_KEY) {
                    let mut rows = [0; 10];
                    for &(bit, _, usage, _) in top_host_api::keyboard::TEN_KEYS {
                        let map = self.profiles.devices.get(&(port as usize, Profile::TenKey));
                        let control = map
                            .and_then(|m| m.get(&bit))
                            .copied()
                            .unwrap_or(Some(Control::Key(usage)));
                        if control.is_some_and(|c| self.pressed.contains(&c)) {
                            rows[usize::from(bit / 8)] |= 1 << (bit % 8);
                        }
                    }
                    push(HostEvent {
                        at: Some(cut),
                        kind: HostEventKind::TenKey { port, rows },
                    })?;
                } else if device == Some(top_session::MD_ACTIVATOR) {
                    let map = self
                        .profiles
                        .devices
                        .get(&(port as usize, Profile::Activator));
                    let mut sensors = 0;
                    for &(bit, _, usage, _) in top_host_api::keyboard::ACTIVATOR {
                        let control = map
                            .and_then(|m| m.get(&bit))
                            .copied()
                            .unwrap_or(Some(Control::Key(usage)));
                        if control.is_some_and(|c| self.pressed.contains(&c)) {
                            sensors |= 1 << bit;
                        }
                    }
                    push(HostEvent {
                        at: Some(cut),
                        kind: HostEventKind::Activator { port, sensors },
                    })?;
                }
            }
            let mouse = self.provider.mouse();
            for (port, device) in [0, 1].into_iter().zip(devices) {
                if matches!(
                    device,
                    Some(top_session::MD_SEGA_MOUSE | top_session::MD_MEGA_MOUSE)
                ) {
                    push(HostEvent {
                        at: Some(cut),
                        kind: HostEventKind::Mouse {
                            port,
                            dx: i32::from(mouse.delta[0]),
                            dy: -i32::from(mouse.delta[1]),
                            buttons: self.profiles.pointer(
                                port as usize,
                                profiles[port as usize],
                                mouse.buttons,
                                &self.pressed,
                            ),
                        },
                    })?;
                }
            }
        }
        if self.layout == Layout::MegaDrive
            && !self.pbc
            && let Some(mut input) = self.provider.gun()
        {
            input.buttons = self
                .profiles
                .pointer(1, profiles[1], input.buttons, &self.pressed);
            push(HostEvent {
                at: Some(cut),
                kind: HostEventKind::Gun {
                    port: 1,
                    secondary: false,
                    input,
                },
            })?;
            // Until a second pointer exists the chained Justifier is offscreen.
            // The one-gun session refuses secondary samples; do not send one.
        }
        if self.layout == Layout::PcFx && profiles.contains(&Some(Profile::PcfxMouse)) {
            let mouse = self.provider.mouse();
            for (port, profile) in [0, 1].into_iter().zip(profiles) {
                if profile == Some(Profile::PcfxMouse) {
                    push(HostEvent {
                        at: Some(cut),
                        kind: HostEventKind::Mouse {
                            port,
                            dx: i32::from(mouse.delta[0]),
                            dy: -i32::from(mouse.delta[1]),
                            buttons: self.profiles.pointer(
                                port as usize,
                                profile,
                                mouse.buttons,
                                &self.pressed,
                            ),
                        },
                    })?;
                }
            }
        }
        if self.layout == Layout::MasterSystem {
            let input = self.provider.gun().unwrap_or_default();
            // Hovering reports through the trackball, a captured pointer
            // through the mouse. One pointer moves one Sports Pad: the first.
            let mut trackball = self.provider.trackball();
            let mouse = self.provider.mouse();
            for (sum, delta) in trackball.delta.iter_mut().zip(mouse.delta) {
                *sum = sum.saturating_add(delta);
            }
            trackball.buttons |= mouse.buttons;
            for (port, device) in [0, 1].into_iter().zip(devices) {
                let kind = match device {
                    Some(top_session::SMS_PHASER | top_session::SMS_PADDLE) => HostEventKind::Gun {
                        port,
                        secondary: false,
                        input: GunInput {
                            buttons: self.profiles.pointer(
                                port as usize,
                                profiles[port as usize],
                                input.buttons,
                                &self.pressed,
                            ),
                            ..input
                        },
                    },
                    Some(top_session::SMS_SPORTS_PAD) => {
                        let pointer = std::mem::take(&mut trackball);
                        HostEventKind::Trackball {
                            port,
                            input: TrackballInput {
                                buttons: self.profiles.pointer(
                                    port as usize,
                                    profiles[port as usize],
                                    pointer.buttons,
                                    &self.pressed,
                                ),
                                ..pointer
                            },
                        }
                    }
                    _ => continue,
                };
                push(HostEvent {
                    at: Some(cut),
                    kind,
                })?;
            }
        }
        if self.layout == Layout::NeoGeo {
            let mouse = self.provider.mouse();
            if devices[0] == Some(top_session::NEOGEO_MAHJONG) {
                let mut rows = [0u8; 3];
                let map = self.profiles.devices.get(&(0, Profile::NeoGeoMahjong));
                for &(action, _, usage) in profiles::NEOGEO_MAHJONG_KEYS {
                    let control = map
                        .and_then(|m| m.get(&action))
                        .copied()
                        .unwrap_or(Some(Control::Key(usage)));
                    if control.is_some_and(|c| self.pressed.contains(&c)) {
                        rows[usize::from(action / 8)] |= 1 << (action % 8);
                    }
                }
                push(HostEvent {
                    at: Some(cut),
                    kind: HostEventKind::NeoGeoMahjong { rows },
                })?;
            }
            if devices[0] == Some(top_session::NEOGEO_IRRMAZE_TRACKBALL) {
                push(HostEvent {
                    at: Some(cut),
                    kind: HostEventKind::Trackball {
                        port: 0,
                        input: TrackballInput {
                            buttons: self.profiles.pointer(
                                0,
                                profiles[0],
                                mouse.buttons,
                                &self.pressed,
                            ),
                            ..mouse
                        },
                    },
                })?;
            }
            if devices[0] == Some(top_session::NEOGEO_KIZUNA_4P) {
                let map = self.profiles.devices.get(&(0, Profile::NeoGeoKizuna4p));
                let first_socket = if map.is_some() { 0 } else { 2 };
                for socket in first_socket..4u8 {
                    let mut buttons = 0u16;
                    for button in BUTTONS {
                        let action = 16 * u16::from(socket) + button as u16;
                        let control = map
                            .and_then(|rows| rows.get(&action))
                            .copied()
                            .unwrap_or(Some(Control::Gamepad(socket, button)));
                        if control.is_some_and(|c| self.pressed.contains(&c)) {
                            buttons |= 1 << (button as u16);
                        }
                    }
                    push(HostEvent {
                        at: Some(cut),
                        kind: HostEventKind::TapPad {
                            ea: false,
                            port: 0,
                            socket,
                            buttons,
                        },
                    })?;
                }
            }
            for (port, device) in [0u32, 1].into_iter().zip(devices) {
                if device == Some(top_session::NEOGEO_POPBOUNCE_DIAL) {
                    push(HostEvent {
                        at: Some(cut),
                        kind: HostEventKind::Trackball {
                            port,
                            input: TrackballInput {
                                buttons: self.profiles.pointer(
                                    port as usize,
                                    profiles[port as usize],
                                    mouse.buttons,
                                    &self.pressed,
                                ),
                                ..mouse
                            },
                        },
                    })?;
                }
            }
        }
        if self.layout == Layout::PcEngine {
            self.latch_pce_peripherals(cut, devices[0], &mut push)?;
        }
        if self.layout == Layout::Snes {
            self.latch_snes_pointer(cut, devices, &mut push)?;
        }
        if self.layout == Layout::Nes {
            self.latch_nes_peripherals(cut, devices, &mut push)?;
        }
        if self.layout == Layout::Snes && devices[1] == Some(top_session::SNES_MULTITAP) {
            let map = self.profiles.devices.get(&(1, Profile::SnesMultitap));
            for socket in 0..4u8 {
                let slot = socket + 1;
                let mut buttons = 0u16;
                for button in BUTTONS {
                    let action = 16 * u16::from(socket) + button as u16;
                    let control = map
                        .and_then(|rows| rows.get(&action))
                        .copied()
                        .unwrap_or(Some(Control::Gamepad(slot, button)));
                    if control.is_some_and(|c| self.pressed.contains(&c)) {
                        buttons |= 1 << (button as u16);
                    }
                }
                push(HostEvent {
                    at: Some(cut),
                    kind: HostEventKind::TapPad {
                        ea: false,
                        port: 1,
                        socket,
                        buttons,
                    },
                })?;
            }
        }
        Ok(())
    }

    /// The `TurboTap`'s players 2–5 and the mouse. Player 1 is the ordinary
    /// port pad.
    fn latch_pce_peripherals(
        &mut self,
        cut: Time,
        device: Option<u32>,
        mut push: impl FnMut(HostEvent) -> Result<(), EventError>,
    ) -> Result<(), EventError> {
        use top_session::pce::{PCE_MOUSE, PCE_MULTITAP, PCE_MULTITAP_MOUSE};
        if matches!(device, Some(PCE_MULTITAP | PCE_MULTITAP_MOUSE)) {
            let map = self.profiles.devices.get(&(0, Profile::PceMultitap));
            for socket in 1..5u8 {
                let mut buttons = 0u16;
                for button in BUTTONS {
                    let action = 16 * u16::from(socket - 1) + button as u16;
                    let control = map
                        .and_then(|rows| rows.get(&action))
                        .copied()
                        .unwrap_or(Some(Control::Gamepad(socket, button)));
                    if control.is_some_and(|c| self.pressed.contains(&c)) {
                        buttons |= 1 << (button as u16);
                    }
                }
                push(HostEvent {
                    at: Some(cut),
                    kind: HostEventKind::TapPad {
                        ea: false,
                        port: 0,
                        socket,
                        buttons,
                    },
                })?;
            }
        }
        if matches!(device, Some(PCE_MOUSE | PCE_MULTITAP_MOUSE)) {
            let mouse = self.provider.mouse();
            push(HostEvent {
                at: Some(cut),
                kind: HostEventKind::Mouse {
                    port: 0,
                    dx: i32::from(mouse.delta[0]),
                    dy: -i32::from(mouse.delta[1]),
                    buttons: mouse.buttons & 3,
                },
            })?;
        }
        Ok(())
    }

    fn latch_snes_pointer(
        &mut self,
        cut: Time,
        devices: [Option<u32>; 2],
        mut push: impl FnMut(HostEvent) -> Result<(), EventError>,
    ) -> Result<(), EventError> {
        if devices.contains(&Some(top_session::SNES_MOUSE)) {
            let mouse = self.provider.mouse();
            for (port, device) in [0, 1].into_iter().zip(devices) {
                if device == Some(top_session::SNES_MOUSE) {
                    push(HostEvent {
                        at: Some(cut),
                        kind: HostEventKind::Mouse {
                            port,
                            dx: i32::from(mouse.delta[0]),
                            dy: -i32::from(mouse.delta[1]),
                            buttons: mouse.buttons & 3,
                        },
                    })?;
                }
            }
        }
        let device = devices[1];
        if matches!(
            device,
            Some(
                top_session::SNES_SUPER_SCOPE
                    | top_session::SNES_JUSTIFIER
                    | top_session::SNES_DUAL_JUSTIFIER
            )
        ) {
            let mut input = self.provider.gun().unwrap_or_default();
            if !input.offscreen {
                // The first rendered row is PPU scanline 1.
                input.y = input.y.saturating_add(1);
            }
            let dual = device == Some(top_session::SNES_DUAL_JUSTIFIER);
            let blue = if dual {
                GunInput {
                    buttons: input.buttons & 3,
                    ..input
                }
            } else {
                input
            };
            push(HostEvent {
                at: Some(cut),
                kind: HostEventKind::Gun {
                    port: 1,
                    secondary: false,
                    input: blue,
                },
            })?;
            if dual {
                push(HostEvent {
                    at: Some(cut),
                    kind: HostEventKind::Gun {
                        port: 1,
                        secondary: true,
                        input: GunInput {
                            buttons: (input.buttons >> 2) & 3,
                            ..input
                        },
                    },
                })?;
            }
        }
        Ok(())
    }

    fn latch_nes_peripherals(
        &mut self,
        cut: Time,
        devices: [Option<u32>; 2],
        mut push: impl FnMut(HostEvent) -> Result<(), EventError>,
    ) -> Result<(), EventError> {
        if devices.contains(&Some(top_session::NES_SNES_MOUSE)) {
            let mouse = self.provider.mouse();
            for (port, device) in [0u32, 1].into_iter().zip(devices) {
                if device == Some(top_session::NES_SNES_MOUSE) {
                    push(HostEvent {
                        at: Some(cut),
                        kind: HostEventKind::Mouse {
                            port,
                            dx: i32::from(mouse.delta[0]),
                            dy: -i32::from(mouse.delta[1]),
                            buttons: mouse.buttons & 3,
                        },
                    })?;
                }
            }
        }
        if devices
            .iter()
            .any(|d| matches!(d, Some(top_session::NES_ZAPPER | top_session::NES_VAUS)))
        {
            let input = self.provider.gun().unwrap_or_default();
            for (port, device) in [0u32, 1].into_iter().zip(devices) {
                if matches!(
                    device,
                    Some(top_session::NES_ZAPPER | top_session::NES_VAUS)
                ) {
                    push(HostEvent {
                        at: Some(cut),
                        kind: HostEventKind::Gun {
                            port,
                            secondary: false,
                            input,
                        },
                    })?;
                }
            }
        }
        if devices[0] == Some(top_session::NES_FOUR_SCORE) {
            self.latch_nes_multitap(cut, true, 0, Profile::NesFourScore, 0, &mut push)?;
        }
        if devices[1] == Some(top_session::NES_HORI_4P) {
            self.latch_nes_multitap(cut, false, 1, Profile::NesHori4p, 2, &mut push)?;
        }
        Ok(())
    }

    fn latch_nes_multitap(
        &self,
        cut: Time,
        ea: bool,
        port: u32,
        profile: Profile,
        first_slot: u8,
        mut push: impl FnMut(HostEvent) -> Result<(), EventError>,
    ) -> Result<(), EventError> {
        let port_idx = usize::try_from(port).unwrap_or(0);
        let map = self.profiles.devices.get(&(port_idx, profile));
        for socket in 0..4u8 {
            let slot = first_slot + socket;
            let mut buttons = 0u16;
            for button in BUTTONS {
                let action = 16 * u16::from(socket) + button as u16;
                let control = map
                    .and_then(|rows| rows.get(&action))
                    .copied()
                    .unwrap_or(Some(Control::Gamepad(slot, button)));
                if control.is_some_and(|c| self.pressed.contains(&c)) {
                    buttons |= 1 << (button as u16);
                }
            }
            push(HostEvent {
                at: Some(cut),
                kind: HostEventKind::TapPad {
                    ea,
                    port,
                    socket,
                    buttons,
                },
            })?;
        }
        Ok(())
    }
}

pub(crate) fn apply_change(pressed: &mut BTreeSet<Control>, change: ControlChange) {
    if change.pressed {
        pressed.insert(change.control);
    } else {
        pressed.remove(&change.control);
    }
}

fn pad_masks(bindings: &[Binding], pressed: &BTreeSet<Control>, capture: bool) -> [u16; 2] {
    let mut masks = [0; 2];
    for binding in bindings {
        if !(capture && binding.control.is_key()) && pressed.contains(&binding.control) {
            masks[binding.port as usize] |= 1 << binding.button as u8;
        }
    }
    masks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(clippy::too_many_lines)] // Keep the host, explicit edges and replay in lockstep.
    fn sc_desktop_samples_replay_as_ordered_physical_edges() {
        use top_host_api::{CoreSession, ExecutionPhase, StateContext, StateSource};
        use top_session::{ScContact, SmsBoard, SmsSettings};
        use top_test_pattern::sc::{self, RESET, STEPS};

        struct DesktopKeys {
            script: ScriptedInput,
            field: u64,
        }
        impl InputProvider for DesktopKeys {
            fn poll(&mut self, field: u64, change: &mut dyn FnMut(ControlChange)) {
                self.field = field;
                if let Some(changes) = self.script.changes.get_mut(&field) {
                    let mut keep = Vec::new();
                    for item in changes.drain(..) {
                        if item.control.is_key() {
                            keep.push(item);
                        } else {
                            change(item);
                        }
                    }
                    *changes = keep;
                }
            }

            fn typing_target(&self) -> Option<top_host_api::DevicePath> {
                (self.field < 4).then_some(top_host_api::DevicePath::CONSOLE)
            }

            fn keyboard(&mut self, _capacity: usize, change: &mut dyn FnMut(ControlChange)) {
                self.script.poll(self.field, change);
            }
        }

        let mut script = ScriptedInput::default();
        for (field, step) in STEPS.iter().enumerate() {
            for (control, pressed) in [
                (Control::Key(0x04), step.a),
                (Control::Key(0x62), step.s), // Keypad 0 is rebound to SC S below.
                (Control::Key(0xe5), step.shift),
                (Control::Key(0x4c), step.reset),
                (Control::Gamepad(1, Button::Left), step.p2_left),
                (Control::Key(0x3a), true), // Even a configured F1 stays reserved.
            ] {
                script.push(field as u64, ControlChange { control, pressed });
            }
        }
        // This press/release pair never crosses a field boundary.
        for pressed in [true, false] {
            script.push(
                1,
                ControlChange {
                    control: Control::Key(0x04),
                    pressed,
                },
            );
        }
        let layout = Layout::MasterSystem;
        let mut input =
            Input::for_layout(DesktopKeys { script, field: 0 }, layout.defaults(), layout)
                .with_sc_keyboard(Vec::new());
        let mut profiles = ProfileBindings::default();
        profiles.devices.insert(
            (0, Profile::ScKeyboard),
            BTreeMap::from([(0x12, Some(Control::Key(0x62))), (0x6a, None)]),
        );
        input.set_profiles(profiles);
        let make = || {
            SmsSettings::new(SmsBoard::Sc3000Ntsc)
                .load(sc::probe(), None, None, std::num::NonZeroU64::MIN)
                .unwrap()
        };
        let (mut desktop, mut explicit, mut replay) = (make(), make(), make());
        for (field, step) in STEPS.iter().enumerate() {
            let cut = desktop.cut();
            assert_eq!(cut.edge, field as u64 * SmsBoard::Sc3000Ntsc.field_ticks());
            input
                .latch(field as u64, cut, [Some(1); 2], |event| {
                    desktop.push_event(event)
                })
                .unwrap();
            for &(id, pressed) in step.edges {
                if id == RESET {
                    explicit.submit_sc_reset(cut, pressed).unwrap();
                } else {
                    explicit
                        .submit_sc_contact(cut, ScContact::from_id(id).unwrap(), pressed)
                        .unwrap();
                }
            }
            for (port, buttons) in [(0, 0), (1, u16::from(step.p2_left) << Button::Left as u8)] {
                explicit
                    .push_event(HostEvent {
                        at: Some(cut),
                        kind: HostEventKind::Pad { port, buttons },
                    })
                    .unwrap();
            }
            let queued = sc::snapshot(&mut desktop);
            assert!(
                queued == sc::snapshot(&mut explicit),
                "queued edge mismatch at field {field}"
            );
            replay
                .load_state(StateContext::Netplay, StateSource::Bytes(&queued))
                .unwrap();
            for (session, phase) in [
                (&mut desktop, ExecutionPhase::Retained),
                (&mut explicit, ExecutionPhase::Retained),
                (&mut replay, ExecutionPhase::Replay),
            ] {
                sc::frame(session, phase);
                assert_eq!(&session.work_ram()[..9], &step.bytes);
            }
            assert!(
                sc::snapshot(&mut desktop) == sc::snapshot(&mut replay),
                "replay state mismatch at field {field}"
            );
        }
    }

    const KEY_A: Control = Control::Key(0x04);
    const SPACE: Control = Control::Key(0x2c);

    fn row(bindings: &[Binding], port: Port, button: Button) -> Vec<Control> {
        bindings
            .iter()
            .filter(|b| b.port == port && b.button == button)
            .map(|b| b.control)
            .collect()
    }

    #[test]
    fn libretro_defaults_cover_two_complete_retropads() {
        let layout = Layout::Libretro;
        assert!(Layout::ALL.contains(&layout));
        assert_eq!(layout.ports(), 2);
        assert_eq!(
            layout.config_keys(),
            Some(("libretro_bindings", "game_libretro_bindings"))
        );
        let bindings = layout.defaults();
        assert_eq!(
            crate::config::Config::default().bindings(layout),
            bindings.as_slice()
        );
        assert_eq!(bindings.len(), 48);
        let mut keyboard = BTreeSet::new();
        for (slot, port) in [(0, Port::One), (1, Port::Two)] {
            for button in BUTTONS {
                let controls = row(&bindings, port, button);
                assert_eq!(controls.len(), 2);
                assert!(controls.contains(&Control::Gamepad(slot, button)));
                let key = controls
                    .into_iter()
                    .find(|control| control.is_key())
                    .unwrap();
                assert!(keyboard.insert(key));
            }
        }
    }

    #[test]
    fn libretro_latches_pad_input_without_timestamps() {
        let mut provider = ScriptedInput::default();
        for (slot, button) in [(0, Button::B), (1, Button::R)] {
            provider.push(
                0,
                ControlChange {
                    control: Control::Gamepad(slot, button),
                    pressed: true,
                },
            );
        }
        let layout = Layout::Libretro;
        let mut input = Input::for_layout(provider, layout.defaults(), layout);
        let mut pads = [0; 2];
        input
            .latch(0, Time::default(), [Some(1); 2], |event| {
                assert_eq!(event.at, None);
                if let HostEventKind::Pad { port, buttons } = event.kind {
                    pads[usize::try_from(port).unwrap()] = buttons;
                }
                Ok(())
            })
            .unwrap();
        assert_eq!(pads, [1 << Button::B as u8, 1 << Button::R as u8]);
    }

    /// The reference 342 review's case: a game stores Up before Start. Rebinding
    /// Start to the key it already has gives back the stored rows in their
    /// stored order, so nothing is written. A new row follows them.
    #[test]
    fn overrides_keep_their_stored_order() {
        let global = default_bindings();
        let pad = |button| Control::Gamepad(0, button);
        let stored = vec![
            RowOverride::new(
                Port::One,
                Button::Up,
                vec![pad(Button::Up), Control::Key(0x1a)],
            ),
            RowOverride::new(Port::One, Button::Start, vec![pad(Button::Start), SPACE]),
        ];
        let mut wanted = effective(&global, &stored);
        assign(&mut wanted, SPACE, Port::One, Button::Start);
        assert_eq!(overrides_for(&global, &wanted, &stored), stored);

        assign(&mut wanted, KEY_A, Port::One, Button::Select);
        let rows = overrides_for(&global, &wanted, &stored);
        let order: Vec<_> = rows.iter().map(|row| row.button).collect();
        assert_eq!(
            order,
            [Button::Up, Button::Start, Button::Y, Button::Select]
        );
    }

    /// A row stored as several records (reference 342 review). Editing another
    /// row keeps them all, in place. Editing that row keeps each record's
    /// own fields with the controls it still has, adds a new control to
    /// the first, and drops a record left with none.
    #[test]
    fn a_row_stored_as_several_records_keeps_each_one() {
        let global = default_bindings();
        let pad = Control::Gamepad(0, Button::Up);
        let field = |name: &str| toml::Table::from_iter([(name.to_owned(), true.into())]);
        let mut key = RowOverride::new(Port::One, Button::Up, vec![Control::Key(26)]);
        key.extra = field("note");
        let start = RowOverride::new(Port::One, Button::Start, vec![SPACE]);
        let mut stick = RowOverride::new(Port::One, Button::Up, vec![pad]);
        stick.extra = field("calibration");
        let stored = vec![key.clone(), start, stick.clone()];

        let mut wanted = effective(&global, &stored);
        assign(&mut wanted, Control::Key(0x11), Port::One, Button::Start);
        let rows = overrides_for(&global, &wanted, &stored);
        assert_eq!(rows.len(), 3);
        assert_eq!((&rows[0], &rows[2]), (&key, &stick));
        assert_eq!(rows[1].controls, [Control::Key(0x11)]);

        // Up's key becomes S: the key record keeps its note, the stick
        // record stays as stored.
        let mut wanted = effective(&global, &stored);
        assign(&mut wanted, Control::Key(0x16), Port::One, Button::Up);
        let rows = overrides_for(&global, &wanted, &stored);
        let up: Vec<_> = rows.iter().filter(|r| r.button == Button::Up).collect();
        assert_eq!(up.len(), 2, "{rows:?}");
        assert_eq!(up[0].extra, key.extra);
        assert_eq!(up[0].controls, [Control::Key(0x16)]);
        assert_eq!(up[1], &stick);
        // S leaves port 1's B row, which follows as a new override.
        assert_eq!(rows.last().unwrap().button, Button::B);
    }

    #[test]
    fn assign_replaces_the_rows_control_of_the_same_kind() {
        let mut bindings = default_bindings();
        let pad = Control::Gamepad(0, Button::Start);
        assert_eq!(
            row(&bindings, Port::One, Button::Start),
            [pad, Control::Key(0x28)]
        );
        let assigned = assign(&mut bindings, SPACE, Port::One, Button::Start);
        assert_eq!(assigned.displaced, []);
        assert_eq!(assigned.replaced, [Control::Key(0x28)]);
        // The controller button stays: a key fills only the keyboard slot.
        assert_eq!(row(&bindings, Port::One, Button::Start), [pad, SPACE]);
        assert_eq!(bindings.len(), default_bindings().len());
    }

    #[test]
    fn assign_moves_a_control_from_the_row_that_had_it() {
        let mut bindings = default_bindings();
        // A is pad button A's key (RetroPad Y) on port 1 by default.
        let assigned = assign(&mut bindings, KEY_A, Port::Two, Button::Start);
        assert_eq!(assigned.displaced, [(Port::One, Button::Y)]);
        assert_eq!(assigned.replaced, []);
        assert_eq!(
            row(&bindings, Port::One, Button::Y),
            [Control::Gamepad(0, Button::Y)]
        );
        assert_eq!(
            row(&bindings, Port::Two, Button::Start),
            [Control::Gamepad(1, Button::Start), KEY_A]
        );
        // Binding a row to the control it already has changes nothing.
        let before = bindings.clone();
        let again = assign(&mut bindings, KEY_A, Port::Two, Button::Start);
        assert_eq!(again, Assigned::default());
        assert_eq!(
            row(&bindings, Port::Two, Button::Start),
            row(&before, Port::Two, Button::Start)
        );
    }

    /// The reference 342 review's case: rebinding a key to the row it already
    /// drives changes nothing, so the binding keeps the fields this build
    /// does not know and its place in the list (F10b).
    #[test]
    fn a_no_op_rebind_keeps_unknown_fields() {
        let mut bindings = default_bindings();
        let start = bindings
            .iter()
            .position(|b| b.control == Control::Key(0x28))
            .unwrap();
        bindings[start]
            .extra
            .insert("future".into(), toml::Value::from("kept"));
        let before = bindings.clone();
        let assigned = assign(&mut bindings, Control::Key(0x28), Port::One, Button::Start);
        assert_eq!(assigned, Assigned::default());
        assert_eq!(bindings, before);
        // Resetting a port leaves its default bindings as stored too.
        reset_port(&mut bindings, Port::One);
        assert_eq!(bindings, before);
    }

    /// The reference 342 review's case: a game's override that the global row comes
    /// to match is still the game's, so an edit of another row keeps it
    /// and the next global edit does not reach it.
    #[test]
    fn an_override_matching_the_global_row_stays_pinned() {
        let mut global = default_bindings();
        let mut start = RowOverride::new(Port::One, Button::Start, vec![SPACE]);
        start
            .extra
            .insert("future".into(), toml::Value::from("kept"));
        let stored = vec![start.clone()];
        // The global Start row becomes Space only, like the game's.
        clear_row(&mut global, Port::One, Button::Start);
        assign(&mut global, SPACE, Port::One, Button::Start);
        let mut game = effective(&global, &stored);
        assign(&mut game, KEY_A, Port::One, Button::Up);
        // A leaves port 1's A row (Y), so three rows: Y, Start and Up.
        let rows = overrides_for(&global, &game, &stored);
        assert_eq!(rows.len(), 3, "{rows:?}");
        assert!(rows.contains(&start));
        // A later global edit does not reach the pinned row.
        assign(&mut global, Control::Key(0x28), Port::One, Button::Start);
        assert_eq!(
            row(&effective(&global, &rows), Port::One, Button::Start),
            [SPACE]
        );
        // Editing that row keeps its unknown fields with the new controls.
        let mut game = effective(&global, &rows);
        assign(&mut game, Control::Key(0x16), Port::One, Button::Start);
        let edited = overrides_for(&global, &game, &rows);
        let start = edited.iter().find(|r| r.button == Button::Start).unwrap();
        assert_eq!(start.extra["future"].as_str(), Some("kept"));
        assert_eq!(start.controls, [Control::Key(0x16)]);
    }

    #[test]
    fn reset_port_restores_one_port_and_frees_its_defaults() {
        let mut bindings = default_bindings();
        assign(&mut bindings, KEY_A, Port::Two, Button::Start);
        assign(&mut bindings, SPACE, Port::One, Button::Up);
        reset_port(&mut bindings, Port::One);
        // Port 1 is back to its defaults, and A left port 2 to return there.
        let mut expected = default_bindings();
        expected.retain(|b| b.port == Port::One);
        for binding in &expected {
            assert!(bindings.contains(binding), "{binding:?}");
        }
        assert_eq!(
            row(&bindings, Port::Two, Button::Start),
            [Control::Gamepad(1, Button::Start)]
        );
        assert!(!bindings.iter().any(|b| b.control == SPACE));
        reset_port(&mut bindings, Port::Two);
        let sorted = |list: Vec<Binding>| {
            let mut list: Vec<_> = list
                .into_iter()
                .map(|b| (b.control, b.port as u8, b.button))
                .collect();
            list.sort();
            list
        };
        assert_eq!(sorted(bindings), sorted(default_bindings()));
    }

    #[test]
    fn new_bindings_apply_from_the_next_sample() {
        let mut provider = ScriptedInput::default();
        provider.push(
            0,
            ControlChange {
                control: KEY_A,
                pressed: true,
            },
        );
        let mut input = Input::new(provider, default_bindings());
        let sample = |input: &mut Input, field| {
            let mut pads = Vec::new();
            input
                .latch(field, Time::md(field), [None; 2], |event| {
                    if let HostEventKind::Pad { port, buttons } = event.kind {
                        pads.push((port, buttons));
                    }
                    Ok(())
                })
                .unwrap();
            pads
        };
        assert_eq!(sample(&mut input, 0), [(0, 1 << Button::Y as u8), (1, 0)]);
        let mut bindings = default_bindings();
        assign(&mut bindings, KEY_A, Port::Two, Button::Start);
        input.set_bindings(bindings);
        // Still held, now driving the other port's Start.
        assert_eq!(
            sample(&mut input, 1),
            [(0, 0), (1, 1 << Button::Start as u8)]
        );
    }

    #[test]
    fn a_game_override_replaces_its_row_and_inherits_the_rest() {
        let global = default_bindings();
        let overrides = vec![RowOverride {
            port: Port::One,
            button: Button::Start,
            controls: vec![SPACE],
            extra: toml::Table::new(),
        }];
        let game = effective(&global, &overrides);
        assert_eq!(row(&game, Port::One, Button::Start), [SPACE]);
        // Other rows are the global ones, and a later global edit reaches them.
        assert_eq!(
            row(&game, Port::One, Button::Y),
            row(&global, Port::One, Button::Y)
        );
        let mut edited = global.clone();
        assign(&mut edited, Control::Key(0x1d), Port::One, Button::Y);
        let game = effective(&edited, &overrides);
        assert!(row(&game, Port::One, Button::Y).contains(&Control::Key(0x1d)));
        // No override, no change.
        assert_eq!(effective(&global, &[]), global);
    }

    #[test]
    fn a_game_edit_becomes_overrides_of_the_rows_it_changed() {
        let global = default_bindings();
        let mut game = effective(&global, &[]);
        // A for port 2 Start: two rows change, port 1 A loses its key.
        assign(&mut game, KEY_A, Port::Two, Button::Start);
        let rows = overrides_for(&global, &game, &[]);
        let changed: Vec<_> = rows.iter().map(|r| (r.port, r.button)).collect();
        assert_eq!(
            changed,
            [(Port::One, Button::Y), (Port::Two, Button::Start)]
        );
        let mut resolved = effective(&global, &rows);
        resolved.sort_by_key(|b| (b.port, b.button, b.control));
        game.sort_by_key(|b| (b.port, b.button, b.control));
        assert_eq!(resolved, game);
        // "Use global" on one row drops its override; the other stays.
        let one: Vec<_> = rows
            .iter()
            .filter(|r| (r.port, r.button) != (Port::One, Button::Y))
            .cloned()
            .collect();
        assert_eq!(
            row(&effective(&global, &one), Port::One, Button::Y),
            row(&global, Port::One, Button::Y)
        );
        // Editing back to the global row removes the override.
        let mut back = effective(&global, &rows);
        assign(
            &mut back,
            Control::Gamepad(1, Button::Start),
            Port::Two,
            Button::Start,
        );
        clear_row(&mut back, Port::Two, Button::Start);
        assign(
            &mut back,
            Control::Gamepad(1, Button::Start),
            Port::Two,
            Button::Start,
        );
        assign(&mut back, KEY_A, Port::One, Button::Y);
        assert_eq!(overrides_for(&global, &back, &rows), []);
        // A cleared row is an empty override.
        let mut cleared = effective(&global, &[]);
        assert_eq!(
            clear_row(&mut cleared, Port::One, Button::Start),
            [Control::Gamepad(0, Button::Start), Control::Key(0x28)]
        );
        let rows = overrides_for(&global, &cleared, &[]);
        assert_eq!(rows.len(), 1);
        assert!(rows[0].controls.is_empty());
        assert_eq!(
            row(&effective(&global, &rows), Port::One, Button::Start),
            []
        );
    }
}

#[cfg(test)]
mod host_button_tests {
    use super::*;

    /// The stored names and the bits of the first twelve are in players'
    /// settings and in movies.
    #[test]
    fn a_host_button_keeps_its_stored_name_and_its_bit() {
        let names = [
            "B", "Y", "Select", "Start", "Up", "Down", "Left", "Right", "A", "X", "L", "R", "L2",
            "R2", "L3", "R3",
        ];
        assert_eq!(names.len(), HOST_BUTTONS.len());
        for (bit, (button, name)) in HOST_BUTTONS.into_iter().zip(names).enumerate() {
            assert_eq!(button as usize, bit);
            assert_eq!(button.is_basic(), bit < 12);
            let stored = format!(r#"{{"Gamepad":[1,"{name}"]}}"#);
            let control = Control::Gamepad(1, button);
            assert_eq!(serde_json::to_string(&control).unwrap(), stored);
            assert_eq!(serde_json::from_str::<Control>(&stored).unwrap(), control);
        }
        assert_eq!(BUTTONS[..], HOST_BUTTONS[..12]);
    }

    /// No default binding uses a trigger or a stick press, so a layout makes
    /// the same pad mask whether or not they are held.
    #[test]
    fn the_older_layouts_do_not_see_the_triggers() {
        for layout in Layout::ALL {
            let bindings = layout.defaults();
            let basic: BTreeSet<_> = [0, 1]
                .into_iter()
                .flat_map(|slot| BUTTONS.map(|button| Control::Gamepad(slot, button)))
                .collect();
            let mut all = basic.clone();
            for slot in [0, 1] {
                all.extend(HOST_BUTTONS.map(|button| Control::Gamepad(slot, button)));
            }
            assert_eq!(
                pad_masks(&bindings, &basic, false),
                pad_masks(&bindings, &all, false),
                "{layout:?}"
            );
            // Nor do they see the latch for ports with declared devices, while
            // no device declares anything.
            let [alone, beside] =
                [Declares::Nothing, Declares::Mixed].map(|declares| latched(*layout, declares));
            assert!(!alone.is_empty(), "{layout:?}");
            assert_eq!(alone, beside, "{layout:?}");
        }
    }

    /// The events of a layout for a set of devices, while the player presses
    /// one button after the other.
    fn latched(layout: Layout, declares: Declares) -> Vec<HostEvent> {
        let mut events = Vec::new();
        for device in (0..16).map(Some).chain([None]) {
            let mut script = ScriptedInput::default();
            for (field, control) in (0..).zip(
                [0, 1]
                    .into_iter()
                    .flat_map(|slot| BUTTONS.map(|button| Control::Gamepad(slot, button))),
            ) {
                for (field, pressed) in [(field, true), (field + 2, false)] {
                    script.push(field, ControlChange { control, pressed });
                }
            }
            let mut input = Input::for_layout(script, layout.defaults(), layout).declares(declares);
            for field in 0..30 {
                input
                    .latch(field, Time::md(field), [device; 2], |event| {
                        events.push(event);
                        Ok(())
                    })
                    .unwrap();
            }
        }
        events
    }
}

#[cfg(test)]
mod gun_tests {
    use super::*;
    struct Pointer(top_host_api::GunInput);
    impl InputProvider for Pointer {
        fn poll(&mut self, _: u64, _: &mut dyn FnMut(ControlChange)) {}
        fn gun(&mut self) -> Option<top_host_api::GunInput> {
            Some(self.0)
        }
    }
    #[test]
    fn pointer_is_latched_once_with_pads_and_resampled_after_restore() {
        let aim = top_host_api::GunInput {
            x: 126,
            y: 10,
            offscreen: false,
            buttons: 2,
        };
        let mut input = Input::new(Pointer(aim), default_bindings());
        let mut events = Vec::new();
        for field in [7, 7] {
            input
                .latch(field, Time::md(900), [None; 2], |ev| {
                    events.push(ev);
                    Ok(())
                })
                .unwrap();
        }
        assert_eq!(events.len(), 3);
        assert_eq!(
            events[2],
            HostEvent {
                at: Some(Time::md(900)),
                kind: HostEventKind::Gun {
                    port: 1,
                    secondary: false,
                    input: aim
                }
            }
        );
        input.loaded();
        input
            .latch(7, Time::md(100), [None; 2], |ev| {
                events.push(ev);
                Ok(())
            })
            .unwrap();
        assert_eq!(events.len(), 6);
        assert_eq!(events[5].at, Some(Time::md(100)));
    }

    #[test]
    fn multi_seat_bindings_route_controllers_independently_across_eight_seats() {
        let mut script = ScriptedInput::default();
        // Press A on gamepad 0 (Seat A), B on key 0x11 (Seat B), and Start on gamepad 7 (Seat H).
        script.push(
            0,
            ControlChange {
                control: Control::Gamepad(0, Button::A),
                pressed: true,
            },
        );
        script.push(
            0,
            ControlChange {
                control: Control::Key(0x11),
                pressed: true,
            },
        );
        script.push(
            0,
            ControlChange {
                control: Control::Gamepad(7, Button::Start),
                pressed: true,
            },
        );
        let bindings = vec![
            SeatBinding::new(Control::Gamepad(0, Button::A), 0, Button::A),
            SeatBinding::new(Control::Key(0x11), 1, Button::B),
            SeatBinding::new(Control::Gamepad(7, Button::Start), 7, Button::Start),
        ];
        let mut input =
            Input::for_layout(script, Vec::new(), Layout::Lynx).with_seat_bindings(8, bindings);
        let mut events = Vec::new();
        input
            .latch(0, Time::lynx(0), [None; 2], |ev| {
                events.push(ev);
                Ok(())
            })
            .unwrap();
        let pad_for = |port: u32| {
            events.iter().rev().find_map(|ev| match ev.kind {
                HostEventKind::Pad { port: p, buttons } if p == port => Some(buttons),
                _ => None,
            })
        };
        assert_eq!(pad_for(0), Some(1 << (Button::A as u8)));
        assert_eq!(pad_for(1), Some(1 << (Button::B as u8)));
        assert_eq!(pad_for(2), Some(0));
        assert_eq!(pad_for(7), Some(1 << (Button::Start as u8)));
    }
}

#[cfg(test)]
#[path = "input/peripheral_tests.rs"]
mod peripheral_tests;
