// SPDX-License-Identifier: MPL-2.0
//! `ColecoVision` controller connector and the units that plug into it.
//!
//! # Used in
//!
//! The two nine-pin controller connectors of the console.
//!
//! # Overview
//!
//! Each connector is read through one input buffer. Every input is active
//! low and pulled up. The console drives two select pins from a shared
//! latch: pin 8 low enables the joystick half of a controller, pin 5 low
//! enables its keypad half. Pins 7 and 9 carry the two phases of a rotary
//! encoder; pin 9 also feeds the one-shot that interrupts the CPU. \[1]\[2]
//!
//! # Register / port map
//!
//! ```text
//! Bit | Pin | Joystick mode             | Keypad mode
//! D0  | 1   | Up                        | key code bit 0
//! D1  | 4   | Right                     | key code bit 1
//! D2  | 2   | Down                      | key code bit 2
//! D3  | 3   | Left                      | key code bit 3
//! D4  | 9   | encoder phase, at the one-shot input node (both modes)
//! D5  | 7   | encoder phase that gives the direction (both modes)
//! D6  | 6   | left fire                 | right fire
//! D7  | 9   | one-shot output of this connector (both modes)
//! ```
//!
//! ```text
//! Key  | 0  1  2  3  4  5  6  7  8  9  *  #  | purple blue | none
//! Code | A  D  7  C  2  3  E  5  1  B  9  6  | 8      4    | F
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Direction bits.** The order above comes from a trace of the logic
//!    board and agrees with the keypad table of \[3]. The direction table
//!    of \[3] lists the four in the opposite order (U-4010).
//! 2. **Keypad codes.** A key pulls a fixed set of the four lines low. Two
//!    keys held together read as the AND of their codes, so some pairs read
//!    as a third key. \[2] (`hw-measured` on the author's controller), \[3].
//! 3. **Super Action Controller.** Yellow is the left fire line and red the
//!    right fire line. Purple and blue sit on the keypad lines with the two
//!    codes no key uses. The speed roller is an encoder on pins 7 and 9.
//!    \[2]\[3] (`consensus`).
//! 4. **Driving module.** Plugs into connector 1. The wheel is an encoder on
//!    pins 7 and 9 and the pedal is a switch on the fire line while the
//!    joystick half is selected. The hand controller in connector 2 is the
//!    gear shift. \[2]\[4]
//! 5. **Roller Controller.** One unit on a Y cable into both connectors,
//!    with two hand controllers plugged into it and a ROLLER / JOYSTICK
//!    switch. Each connector carries one axis on its encoder pins. Which
//!    axis goes to which connector and what the JOYSTICK position does are
//!    not documented in what was read (U-4011). This module puts the
//!    horizontal axis on connector 1 and passes the hand controllers through
//!    unchanged in both switch positions.
//! 6. **Encoder and interrupt.** The one-shot turns an edge on pin 9 into a
//!    pulse on the CPU's maskable interrupt line. Which edge fires it, how
//!    long the pulse lasts, which rotation is positive and what D4 and D7
//!    read while turning are U-4009. This module reports every pin 9 edge
//!    and leaves the one-shot to the board, which is told the pulse width.
//! 7. An empty connector leaves every input pulled high.
//!
//! # Known unknowns
//!
//! - U-4009 — encoder interrupt pulse, direction sign and read-back bits.
//! - U-4010 — direction bit order against a hardware read.
//! - U-4011 — Roller Controller axis per connector and JOYSTICK position.
//!
//! # References
//!
//! 1. Coleco Industries, *`ColecoVision` Technical Manual*, "Hand Control
//!    Interface".
//! 2. Jay Tilton, `ColecoVision` controller notes,
//!    <https://arcarc.xmission.com/Web%20Archives/Deathskull%20(May-2006)/games/tech/cvcont.html>.
//! 3. Hardware appendix of the "`ColecoVision` Coding Guide", extracted from
//!    the ADAM Technical Reference Manual (p. 187 of the guide).
//! 4. Coleco, Expansion Module #2 and Roller Controller owner's manuals.

use top_state::{pod_enum, pod_struct};

use crate::io::{ControllerMode, ControllerPort};

/// Stick direction and its bit in the port byte.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Direction {
    Up = 0,
    Right = 1,
    Down = 2,
    Left = 3,
}

/// One of the twelve keypad keys, in the order of [`KEY_CODES`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Key {
    Digit0 = 0,
    Digit1 = 1,
    Digit2 = 2,
    Digit3 = 3,
    Digit4 = 4,
    Digit5 = 5,
    Digit6 = 6,
    Digit7 = 7,
    Digit8 = 8,
    Digit9 = 9,
    Star = 10,
    Hash = 11,
}

/// Line levels on D3–D0 for each key, indexed by [`Key`].
pub const KEY_CODES: [u8; 12] = [0xa, 0xd, 0x7, 0xc, 0x2, 0x3, 0xe, 0x5, 0x1, 0xb, 0x9, 0x6];
/// Line levels for the purple trigger of the Super Action Controller.
pub const PURPLE_CODE: u8 = 0x8;
/// Line levels for the blue trigger of the Super Action Controller.
pub const BLUE_CODE: u8 = 0x4;
/// Line levels with no key held.
pub const IDLE_CODE: u8 = 0xf;

/// Port byte bit of the encoder phase at the one-shot input.
pub const BIT_ENCODER_INT: u8 = 0x10;
/// Port byte bit of the encoder phase that gives the direction.
pub const BIT_ENCODER_DIRECTION: u8 = 0x20;
/// Port byte bit of the fire line.
pub const BIT_FIRE: u8 = 0x40;
/// Port byte bit of the one-shot output.
pub const BIT_ONE_SHOT: u8 = 0x80;

/// Levels a unit puts on the pins of one connector for the selected half.
/// `true` is the pulled-up, released level.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PortLines {
    /// D3–D0: directions or key code, low active.
    pub nibble: u8,
    /// Pin 6: the fire line of the selected half.
    pub fire: bool,
    /// Pin 7: encoder phase that gives the direction.
    pub pin7: bool,
    /// Pin 9: encoder phase that feeds the one-shot.
    pub pin9: bool,
}

impl PortLines {
    /// Every input released, as with nothing plugged in.
    pub const RELEASED: Self = Self {
        nibble: IDLE_CODE,
        fire: true,
        pin7: true,
        pin9: true,
    };

    /// Compose the byte the CPU reads. `one_shot` is the level of this
    /// connector's one-shot output, which the board keeps (note 6).
    #[must_use]
    pub const fn byte(self, one_shot: bool) -> u8 {
        let mut value = self.nibble & IDLE_CODE;
        if self.pin9 {
            value |= BIT_ENCODER_INT;
        }
        if self.pin7 {
            value |= BIT_ENCODER_DIRECTION;
        }
        if self.fire {
            value |= BIT_FIRE;
        }
        if one_shot {
            value |= BIT_ONE_SHOT;
        }
        value
    }
}

/// Stick, two side buttons and keypad of a hand controller.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HandController {
    directions: u8,
    keys: u16,
    left_fire: bool,
    right_fire: bool,
}

pod_struct!(HandController {
    1 => directions: u8 => 0..16,
    2 => keys: u16 => 0..4096,
    3 => left_fire: bool,
    4 => right_fire: bool,
});

impl Default for HandController {
    fn default() -> Self {
        Self::RELEASED
    }
}

impl HandController {
    /// Every contact open.
    pub const RELEASED: Self = Self {
        directions: 0,
        keys: 0,
        left_fire: false,
        right_fire: false,
    };

    /// Close or open one direction contact. Several may be closed together.
    pub const fn set_direction(&mut self, direction: Direction, pressed: bool) {
        let mask = 1 << direction as u8;
        self.directions = if pressed {
            self.directions | mask
        } else {
            self.directions & !mask
        };
    }

    /// Press or release one keypad key.
    pub const fn set_key(&mut self, key: Key, pressed: bool) {
        let mask = 1 << key as u16;
        self.keys = if pressed {
            self.keys | mask
        } else {
            self.keys & !mask
        };
    }

    /// Press or release the left side button.
    pub const fn set_left_fire(&mut self, pressed: bool) {
        self.left_fire = pressed;
    }

    /// Press or release the right side button.
    pub const fn set_right_fire(&mut self, pressed: bool) {
        self.right_fire = pressed;
    }

    /// Code on the keypad lines: the AND of every held key (note 2).
    #[must_use]
    pub const fn key_code(self) -> u8 {
        let mut code = IDLE_CODE;
        let mut index = 0;
        while index < KEY_CODES.len() {
            if self.keys & (1 << index) != 0 {
                code &= KEY_CODES[index];
            }
            index += 1;
        }
        code
    }

    /// Pin levels for the selected half. The encoder pins stay released.
    #[must_use]
    pub const fn lines(self, mode: ControllerMode) -> PortLines {
        match mode {
            ControllerMode::Joystick => PortLines {
                nibble: !self.directions & IDLE_CODE,
                fire: !self.left_fire,
                ..PortLines::RELEASED
            },
            ControllerMode::Keypad => PortLines {
                nibble: self.key_code(),
                fire: !self.right_fire,
                ..PortLines::RELEASED
            },
        }
    }
}

/// Change of pin 9 caused by an encoder step.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Pin9Edge {
    None,
    Rising,
    Falling,
}

/// Two-phase rotary encoder: speed roller, steering wheel or one ball axis.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Encoder {
    phase: u8,
}

pod_struct!(Encoder {
    1 => phase: u8 => 0..4,
});

impl Default for Encoder {
    fn default() -> Self {
        Self::REST
    }
}

impl Encoder {
    /// The phase with both pins at the released level. The phase a real
    /// encoder rests in is wherever it was left.
    pub const REST: Self = Self { phase: 0 };

    /// Level of pin 7 for the current quadrature phase.
    #[must_use]
    pub const fn pin7(self) -> bool {
        matches!(self.phase, 0 | 3)
    }

    /// Level of pin 9 for the current quadrature phase.
    #[must_use]
    pub const fn pin9(self) -> bool {
        matches!(self.phase, 0 | 1)
    }

    /// Advance one quadrature step. `forward` is this module's own sign: the
    /// rotation it stands for on hardware is U-4009.
    pub const fn step(&mut self, forward: bool) -> Pin9Edge {
        let before = self.pin9();
        self.phase = if forward {
            (self.phase + 1) & 3
        } else {
            (self.phase + 3) & 3
        };
        match (before, self.pin9()) {
            (false, true) => Pin9Edge::Rising,
            (true, false) => Pin9Edge::Falling,
            _ => Pin9Edge::None,
        }
    }

    const fn apply(self, lines: PortLines) -> PortLines {
        PortLines {
            pin7: self.pin7(),
            pin9: self.pin9(),
            ..lines
        }
    }
}

/// Super Action Controller: a hand controller with two more triggers and a
/// speed roller (note 3). Yellow and red are the hand controller's left and
/// right fire.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SuperAction {
    pub hand: HandController,
    pub roller: Encoder,
    purple: bool,
    blue: bool,
}

pod_struct!(SuperAction {
    1 => hand: HandController,
    2 => roller: Encoder,
    3 => purple: bool,
    4 => blue: bool,
});

impl Default for SuperAction {
    fn default() -> Self {
        Self::RELEASED
    }
}

impl SuperAction {
    /// Every contact open and the roller at rest.
    pub const RELEASED: Self = Self {
        hand: HandController::RELEASED,
        roller: Encoder::REST,
        purple: false,
        blue: false,
    };

    /// Press or release the purple trigger.
    pub const fn set_purple(&mut self, pressed: bool) {
        self.purple = pressed;
    }

    /// Press or release the blue trigger.
    pub const fn set_blue(&mut self, pressed: bool) {
        self.blue = pressed;
    }

    /// Pin levels for the selected half.
    #[must_use]
    pub const fn lines(self, mode: ControllerMode) -> PortLines {
        let mut lines = self.hand.lines(mode);
        if matches!(mode, ControllerMode::Keypad) {
            if self.purple {
                lines.nibble &= PURPLE_CODE;
            }
            if self.blue {
                lines.nibble &= BLUE_CODE;
            }
        }
        self.roller.apply(lines)
    }
}

/// Expansion Module #2: steering wheel and accelerator pedal (note 4).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DrivingModule {
    pub wheel: Encoder,
    pedal: bool,
}

pod_struct!(DrivingModule {
    1 => wheel: Encoder,
    2 => pedal: bool,
});

impl Default for DrivingModule {
    fn default() -> Self {
        Self::RELEASED
    }
}

impl DrivingModule {
    /// Pedal up and the wheel at rest.
    pub const RELEASED: Self = Self {
        wheel: Encoder::REST,
        pedal: false,
    };

    /// Press or release the pedal.
    pub const fn set_pedal(&mut self, pressed: bool) {
        self.pedal = pressed;
    }

    /// Pin levels for the selected half. The pedal answers only while the
    /// joystick half is selected.
    #[must_use]
    pub const fn lines(self, mode: ControllerMode) -> PortLines {
        let fire = match mode {
            ControllerMode::Joystick => !self.pedal,
            ControllerMode::Keypad => true,
        };
        self.wheel.apply(PortLines {
            fire,
            ..PortLines::RELEASED
        })
    }
}

/// Unit plugged into one connector on its own.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PortDevice {
    #[default]
    Empty,
    Hand(HandController),
    SuperAction(SuperAction),
    Driving(DrivingModule),
}

impl PortDevice {
    /// Pin levels for the selected half (note 7 for an empty connector).
    #[must_use]
    pub const fn lines(self, mode: ControllerMode) -> PortLines {
        match self {
            Self::Empty => PortLines::RELEASED,
            Self::Hand(unit) => unit.lines(mode),
            Self::SuperAction(unit) => unit.lines(mode),
            Self::Driving(unit) => unit.lines(mode),
        }
    }
}

/// Position of the Roller Controller's mode switch.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum RollerSwitch {
    #[default]
    Roller = 0,
    Joystick = 1,
}

pod_enum!(RollerSwitch: u8 { Roller = 0, Joystick = 1 });

/// Roller Controller: a ball with two encoders, occupying both connectors
/// and carrying two hand controllers (note 5).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Roller {
    pub switch: RollerSwitch,
    pub horizontal: Encoder,
    pub vertical: Encoder,
    pub hands: [HandController; 2],
}

pod_struct!(Roller {
    1 => switch: RollerSwitch,
    2 => horizontal: Encoder,
    3 => vertical: Encoder,
    4 => hands: [HandController; 2],
});

impl Default for Roller {
    fn default() -> Self {
        Self::RELEASED
    }
}

impl Roller {
    /// Switch at ROLLER, the ball at rest and both hand controllers released.
    pub const RELEASED: Self = Self {
        switch: RollerSwitch::Roller,
        horizontal: Encoder::REST,
        vertical: Encoder::REST,
        hands: [HandController::RELEASED; 2],
    };

    /// Pin levels on one connector for the selected half. The axis per
    /// connector and the JOYSTICK position follow note 5 (U-4011).
    #[must_use]
    pub const fn lines(self, port: ControllerPort, mode: ControllerMode) -> PortLines {
        let lines = self.hands[port.index()].lines(mode);
        match port {
            ControllerPort::One => self.horizontal.apply(lines),
            ControllerPort::Two => self.vertical.apply(lines),
        }
    }
}

/// Everything plugged into the two controller connectors.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ControllerBay {
    /// One unit per connector.
    Separate([PortDevice; 2]),
    /// One unit across both connectors.
    Roller(Roller),
}

impl Default for ControllerBay {
    /// A hand controller in each connector, as the console was sold.
    fn default() -> Self {
        Self::Separate([PortDevice::Hand(HandController::RELEASED); 2])
    }
}

impl ControllerBay {
    /// Pin levels on one connector for the selected half.
    #[must_use]
    pub const fn lines(self, port: ControllerPort, mode: ControllerMode) -> PortLines {
        match self {
            Self::Separate(devices) => devices[port.index()].lines(mode),
            Self::Roller(unit) => unit.lines(port, mode),
        }
    }
}

const _: () = {
    // Two keys read as the AND of their codes: 1 and 2 give the code of 7.
    let mut hand = HandController::RELEASED;
    hand.set_key(Key::Digit1, true);
    hand.set_key(Key::Digit2, true);
    assert!(hand.key_code() == KEY_CODES[Key::Digit7 as usize]);
    assert!(PortLines::RELEASED.byte(true) == 0xff);
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joystick_half_reads_directions_and_left_fire() {
        let mut hand = HandController::default();
        assert_eq!(hand.lines(ControllerMode::Joystick).byte(true), 0xff);
        hand.set_direction(Direction::Up, true);
        hand.set_direction(Direction::Left, true);
        hand.set_left_fire(true);
        hand.set_right_fire(false);
        // Up is D0, Left is D3, fire is D6, all low when closed.
        assert_eq!(hand.lines(ControllerMode::Joystick).byte(true), 0xb6);
        // The keypad half does not see the stick or the left button.
        assert_eq!(hand.lines(ControllerMode::Keypad).byte(true), 0xff);
        hand.set_direction(Direction::Up, false);
        assert_eq!(hand.lines(ControllerMode::Joystick).nibble, 0x7);
    }

    #[test]
    fn keypad_half_reads_the_code_table_and_right_fire() {
        let keys = [
            Key::Digit0,
            Key::Digit1,
            Key::Digit2,
            Key::Digit3,
            Key::Digit4,
            Key::Digit5,
            Key::Digit6,
            Key::Digit7,
            Key::Digit8,
            Key::Digit9,
            Key::Star,
            Key::Hash,
        ];
        for (index, key) in keys.into_iter().enumerate() {
            let mut hand = HandController::default();
            hand.set_key(key, true);
            assert_eq!(hand.lines(ControllerMode::Keypad).nibble, KEY_CODES[index]);
            hand.set_key(key, false);
            assert_eq!(hand.key_code(), IDLE_CODE);
        }
        let mut hand = HandController::default();
        hand.set_right_fire(true);
        assert_eq!(hand.lines(ControllerMode::Keypad).byte(true), 0xbf);
        assert_eq!(hand.lines(ControllerMode::Joystick).byte(true), 0xff);
    }

    #[test]
    fn every_code_is_distinct_and_never_idle() {
        let mut codes = [PURPLE_CODE, BLUE_CODE, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        codes[2..].copy_from_slice(&KEY_CODES);
        for (index, code) in codes.iter().enumerate() {
            assert!(*code < IDLE_CODE);
            assert!(!codes[..index].contains(code));
        }
    }

    #[test]
    fn super_action_triggers_sit_on_the_keypad_lines() {
        let mut unit = SuperAction::default();
        unit.set_purple(true);
        assert_eq!(unit.lines(ControllerMode::Keypad).nibble, PURPLE_CODE);
        assert_eq!(unit.lines(ControllerMode::Joystick).nibble, IDLE_CODE);
        unit.set_purple(false);
        unit.set_blue(true);
        assert_eq!(unit.lines(ControllerMode::Keypad).nibble, BLUE_CODE);
    }

    #[test]
    fn encoder_walks_a_gray_code_and_reports_pin_nine_edges() {
        let mut encoder = Encoder::default();
        let mut seen = [(false, false); 4];
        let mut edges = [Pin9Edge::None; 4];
        for (levels, edge) in seen.iter_mut().zip(edges.iter_mut()) {
            *levels = (encoder.pin7(), encoder.pin9());
            *edge = encoder.step(true);
        }
        // One line changes per step and the cycle closes after four.
        for step in 0..4 {
            let (a, b) = (seen[step], seen[(step + 1) % 4]);
            assert_eq!(u8::from(a.0 != b.0) + u8::from(a.1 != b.1), 1);
        }
        assert_eq!((encoder.pin7(), encoder.pin9()), seen[0]);
        assert_eq!(
            edges
                .iter()
                .filter(|edge| **edge == Pin9Edge::Falling)
                .count(),
            1
        );
        assert_eq!(
            edges
                .iter()
                .filter(|edge| **edge == Pin9Edge::Rising)
                .count(),
            1
        );
        // A step back undoes a step forward.
        let before = encoder;
        let _ = encoder.step(true);
        let _ = encoder.step(false);
        assert_eq!(encoder, before);
    }

    #[test]
    fn driving_module_pedal_answers_in_joystick_mode_only() {
        let mut unit = DrivingModule::default();
        unit.set_pedal(true);
        assert!(!unit.lines(ControllerMode::Joystick).fire);
        assert!(unit.lines(ControllerMode::Keypad).fire);
        assert_eq!(unit.lines(ControllerMode::Joystick).nibble, IDLE_CODE);
    }

    #[test]
    fn roller_puts_one_axis_on_each_connector_and_passes_the_hands_through() {
        let mut unit = Roller::default();
        let _ = unit.horizontal.step(true);
        unit.hands[1].set_key(Key::Digit5, true);
        let bay = ControllerBay::Roller(unit);
        let one = bay.lines(ControllerPort::One, ControllerMode::Keypad);
        let two = bay.lines(ControllerPort::Two, ControllerMode::Keypad);
        assert_eq!((one.pin7, one.pin9), (false, true));
        assert_eq!((two.pin7, two.pin9), (true, true));
        assert_eq!(one.nibble, IDLE_CODE);
        assert_eq!(two.nibble, KEY_CODES[Key::Digit5 as usize]);
    }

    #[test]
    fn empty_connector_reads_all_ones() {
        let bay = ControllerBay::Separate([PortDevice::Empty; 2]);
        for port in ControllerPort::ALL {
            assert_eq!(bay.lines(port, ControllerMode::Joystick).byte(true), 0xff);
            assert_eq!(bay.lines(port, ControllerMode::Keypad).byte(false), 0x7f);
        }
    }
}
