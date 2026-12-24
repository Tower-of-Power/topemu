// SPDX-License-Identifier: MPL-2.0
//! Peripheral reports as the SMPC returns them in its output registers.
//!
//! For each control port the SMPC returns one status byte (multitap type in
//! the high nibble, number of connectors in the low nibble), then for each
//! connected peripheral one identifier byte (peripheral type in the high
//! nibble, number of data bytes in the low nibble) followed by the data
//! bytes. Switch bits are 0 when pressed. Official: SMPC manual, peripheral
//! data chapter (reference 3 of the crate header), and for the mouse Sega
//! technical bulletin 44, *Shuttle Mouse Data Format*, version 1.00.
//!
//! ```text
//! Control pad, identifier 02h:
//! byte 1  bit 7 Right  6 Left  5 Down  4 Up  3 Start  2 A  1 C  0 B
//! byte 2  bit 7 R      6 X     5 Y     4 Z   3 L      2..0 read as 1
//!
//! 3D control pad in analogue mode, identifier 16h:
//! bytes 1..2 as the control pad, then X, Y, right trigger, left trigger
//! (0 = left / up / released, 80h = centre for the stick)
//!
//! Mouse, identifier E3h (the SMPC reports it with the Mega Drive type):
//! byte 1  bit 7 Y overflow  6 X overflow  5 Y sign  4 X sign
//!         bit 3 Start  2 Middle  1 Right  0 Left (1 = pressed)
//! byte 2  X movement   byte 3  Y movement
//! ```
//!
//! With its sign bit a movement byte is a 9-bit two's complement value: -1 is
//! sign 1 with `FFh` and -256 is sign 1 with `00h` (bulletin 44, table 1.2). When
//! an overflow bit is set the byte is undefined.

use top_smpc::port::{Peripheral, TH, TL, TR};

/// Peripheral type, the high nibble of the identifier byte.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum PeripheralType {
    Digital = 0x0,
    Analogue = 0x1,
    Pointing = 0x2,
    Keyboard = 0x3,
    /// A Mega Drive pad or mouse on the port.
    MegaDrive = 0xE,
    Unconnected = 0xF,
}

/// The identifier byte of a peripheral of type `kind` with `bytes` data
/// bytes (0..=15).
#[must_use]
pub const fn identifier(kind: PeripheralType, bytes: u8) -> u8 {
    ((kind as u8) << 4) | (bytes & 0xF)
}

/// Identifier of the control pad.
pub const CONTROL_PAD: u8 = identifier(PeripheralType::Digital, 2);
/// Identifier of the racing wheel: the pad bytes and one axis.
pub const RACING_WHEEL: u8 = identifier(PeripheralType::Analogue, 3);
/// Identifier of the mission stick: the pad bytes and three axes.
pub const MISSION_STICK: u8 = identifier(PeripheralType::Analogue, 5);
/// Identifier of the 3D control pad in analogue mode: the pad bytes, two
/// stick axes and two triggers.
pub const PAD_3D: u8 = identifier(PeripheralType::Analogue, 6);
/// Identifier of the mouse.
pub const MOUSE: u8 = identifier(PeripheralType::MegaDrive, 3);
/// Identifier byte of a connector with nothing attached.
pub const UNCONNECTED: u8 = 0xFF;

/// Port status byte: one peripheral connected directly.
pub const PORT_DIRECT: u8 = 0xF1;
/// Port status byte: nothing connected.
pub const PORT_EMPTY: u8 = 0xF0;
/// Port status byte of the six-connector multitap.
pub const PORT_MULTITAP_6: u8 = 0x16;
/// Port status byte of the four-connector Mega Drive multitap.
pub const PORT_MEGA_DRIVE_TAP: u8 = 0x04;

/// Switches of the control pad as bits of its two data bytes (byte 1 in the
/// high half), 1 = pressed in this representation.
pub mod switch {
    pub const RIGHT: u16 = 1 << 15;
    pub const LEFT: u16 = 1 << 14;
    pub const DOWN: u16 = 1 << 13;
    pub const UP: u16 = 1 << 12;
    pub const START: u16 = 1 << 11;
    pub const A: u16 = 1 << 10;
    pub const C: u16 = 1 << 9;
    pub const B: u16 = 1 << 8;
    pub const R: u16 = 1 << 7;
    pub const X: u16 = 1 << 6;
    pub const Y: u16 = 1 << 5;
    pub const Z: u16 = 1 << 4;
    pub const L: u16 = 1 << 3;
    /// Every switch that exists.
    pub const ALL: u16 = 0xFFF8;
}

/// The two data bytes of the control pad for the pressed switches: pressed
/// reads 0, and the three unused bits read 1.
#[must_use]
pub const fn pad_bytes(pressed: u16) -> [u8; 2] {
    (!(pressed & switch::ALL)).to_be_bytes()
}

/// Identifier and data of a control pad.
#[must_use]
pub const fn control_pad_report(pressed: u16) -> [u8; 3] {
    let data = pad_bytes(pressed);
    [CONTROL_PAD, data[0], data[1]]
}

/// The control pad as a device on a control port. The four levels of TH and
/// TR (pins 6 and 5) select which switches the data pins show:
///
/// ```text
/// TH TR   bit 3  bit 2  bit 1  bit 0
/// 1  1    L      1      0      0
/// 0  1    Right  Left   Down   Up
/// 1  0    Start  A      C      B
/// 0  0    R      X      Y      Z
/// ```
///
/// TL (pin 4) stays 1. Reading: the order in which the SMPC puts these reads
/// in its results (crate `top-smpc`, reference 3 there).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ControlPad {
    pressed: u16,
}

impl ControlPad {
    /// Set the pressed switches, see [`switch`]. The cross is one part that
    /// tilts, so two opposite directions cannot close together; both are
    /// left open here. The SMPC would not recognise a pad that shows them.
    pub const fn set_pressed(&mut self, pressed: u16) {
        const HORIZONTAL: u16 = switch::LEFT | switch::RIGHT;
        const VERTICAL: u16 = switch::UP | switch::DOWN;
        let mut pressed = pressed & switch::ALL;
        if pressed & HORIZONTAL == HORIZONTAL {
            pressed &= !HORIZONTAL;
        }
        if pressed & VERTICAL == VERTICAL {
            pressed &= !VERTICAL;
        }
        self.pressed = pressed;
    }

    /// The switches that are closed.
    #[must_use]
    pub const fn pressed(&self) -> u16 {
        self.pressed
    }
}

impl Peripheral for ControlPad {
    fn pins(&mut self, driven: u8, _: u8) -> u8 {
        let [first, second] = pad_bytes(self.pressed);
        TL | match (driven & TH != 0, driven & TR != 0) {
            (true, true) => second & 0x8 | 0x4,
            (false, true) => first >> 4,
            (true, false) => first & 0xF,
            (false, false) => second >> 4,
        }
    }
}

/// State of a 3D control pad in analogue mode. In digital mode the pad
/// reports as a control pad.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Pad3d {
    /// Pressed switches, see [`switch`].
    pub pressed: u16,
    /// Stick position, 0 = left, `80h` = centre, `FFh` = right.
    pub x: u8,
    /// Stick position, 0 = up, `80h` = centre, `FFh` = down.
    pub y: u8,
    /// Trigger travel, 0 = released.
    pub right_trigger: u8,
    pub left_trigger: u8,
}

impl Pad3d {
    /// Identifier and data in analogue mode.
    #[must_use]
    pub const fn report(self) -> [u8; 7] {
        let data = pad_bytes(self.pressed);
        [
            PAD_3D,
            data[0],
            data[1],
            self.x,
            self.y,
            self.right_trigger,
            self.left_trigger,
        ]
    }
}

/// Buttons of the mouse as bits of its first data byte, 1 = pressed.
pub mod mouse_button {
    pub const LEFT: u8 = 1 << 0;
    pub const RIGHT: u8 = 1 << 1;
    pub const MIDDLE: u8 = 1 << 2;
    pub const START: u8 = 1 << 3;
    /// Every button that exists.
    pub const ALL: u8 = 0x0F;
}

/// Identifier and data of a mouse that moved by (`dx`, `dy`) since the last
/// report, positive to the right and downwards, with `buttons` pressed. The
/// directions are those of the figure in bulletin 44, which is preliminary;
/// research ticket R-09 confirms the vertical one. Movement outside -256 to
/// 255 sets the overflow bit; the byte is undefined then and this function
/// reports the limit.
#[must_use]
pub fn mouse_report(buttons: u8, dx: i32, dy: i32) -> [u8; 4] {
    let axis = |delta: i32| -> (u8, bool, bool) {
        let overflow = !(-256..=255).contains(&delta);
        let clamped = delta.clamp(-256, 255);
        // The data byte is the low 8 bits of the 9-bit two's complement
        // value; the sign travels in the flag byte.
        (clamped.to_be_bytes()[3], clamped < 0, overflow)
    };
    let (x, x_negative, x_overflow) = axis(dx);
    let (y, y_negative, y_overflow) = axis(dy);
    let flags = (buttons & mouse_button::ALL)
        | (u8::from(x_negative) << 4)
        | (u8::from(y_negative) << 5)
        | (u8::from(x_overflow) << 6)
        | (u8::from(y_overflow) << 7);
    [MOUSE, flags, x, y]
}
