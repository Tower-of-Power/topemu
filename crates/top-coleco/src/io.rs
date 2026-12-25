// SPDX-License-Identifier: MPL-2.0
//! `ColecoVision` port decode and the controller mode latch.
//!
//! A 74LS138 on A6, A5 and /WR, enabled by A7 high and /IORQ low, gives four
//! write strobes and four read strobes of 32 ports each. Two read outputs
//! are not connected. Ports below `$80` are left to expansion units. See the
//! port map in `lib.rs`.
//!
//! 1. The two mode strobes ignore the byte written. Both controller ports
//!    share the one latch.
//! 2. The video chip takes A0 as its MODE input: even ports are data, odd
//!    ports are control (write) or status (read).
//! 3. A controller read looks at A1 only: clear is port 1, set is port 2.
//! 4. The latch starts in keypad mode. Four emulators agree (`consensus`,
//!    citations in U-4008); no hardware read confirms it. The firmware sets
//!    the mode before each read, so only software that reads first sees it.

use top_state::pod_enum;

/// One of the two controller connectors.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum ControllerPort {
    One = 0,
    Two = 1,
}

pod_enum!(ControllerPort: u8 { One = 0, Two = 1 });

impl ControllerPort {
    /// Both connectors, in order.
    pub const ALL: [Self; 2] = [Self::One, Self::Two];

    /// Index for per-port arrays.
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }
}

/// Which half of the controllers the shared latch selects.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum ControllerMode {
    /// Pin 8 low: stick directions and the left fire button.
    Joystick = 0,
    /// Pin 5 low: keypad code and the right fire button.
    #[default]
    Keypad = 1,
}

pod_enum!(ControllerMode: u8 { Joystick = 0, Keypad = 1 });

/// Device reached by a port write.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PortWrite {
    /// `$00–7F`: not decoded by the console.
    Expansion,
    /// `$80–9F`: set the controller latch to keypad mode.
    KeypadStrobe,
    /// `$A0–BF`, A0 clear: video chip data.
    VideoData,
    /// `$A0–BF`, A0 set: video chip control.
    VideoControl,
    /// `$C0–DF`: set the controller latch to joystick mode.
    JoystickStrobe,
    /// `$E0–FF`: SN76489AN data.
    Sound,
}

/// Device reached by a port read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PortRead {
    /// `$00–7F`: not decoded by the console.
    Expansion,
    /// `$80–9F` and `$C0–DF`: decoder output not connected (U-4008).
    Unconnected,
    /// `$A0–BF`, A0 clear: video chip data.
    VideoData,
    /// `$A0–BF`, A0 set: video chip status.
    VideoStatus,
    /// `$E0–FF`: one controller connector.
    Controller(ControllerPort),
}

/// Decode the low address byte of an I/O write.
#[must_use]
pub const fn decode_write(port: u8) -> PortWrite {
    if port & 0x80 == 0 {
        return PortWrite::Expansion;
    }
    match (port >> 5) & 3 {
        0 => PortWrite::KeypadStrobe,
        1 if port & 1 == 0 => PortWrite::VideoData,
        1 => PortWrite::VideoControl,
        2 => PortWrite::JoystickStrobe,
        _ => PortWrite::Sound,
    }
}

/// Decode the low address byte of an I/O read.
#[must_use]
pub const fn decode_read(port: u8) -> PortRead {
    if port & 0x80 == 0 {
        return PortRead::Expansion;
    }
    match (port >> 5) & 3 {
        1 if port & 1 == 0 => PortRead::VideoData,
        1 => PortRead::VideoStatus,
        3 if port & 2 == 0 => PortRead::Controller(ControllerPort::One),
        3 => PortRead::Controller(ControllerPort::Two),
        _ => PortRead::Unconnected,
    }
}

/// Nominal ports used by the firmware and by software.
pub mod nominal {
    /// Keypad mode strobe.
    pub const KEYPAD_STROBE: u8 = 0x80;
    /// Video chip data.
    pub const VIDEO_DATA: u8 = 0xbe;
    /// Video chip control and status.
    pub const VIDEO_CONTROL: u8 = 0xbf;
    /// Joystick mode strobe.
    pub const JOYSTICK_STROBE: u8 = 0xc0;
    /// Controller connector 1.
    pub const CONTROLLER_ONE: u8 = 0xfc;
    /// Controller connector 2, and the sound chip on a write.
    pub const CONTROLLER_TWO: u8 = 0xff;
    /// Sound chip.
    pub const SOUND: u8 = 0xff;
}

const _: () = {
    assert!(matches!(
        decode_write(nominal::KEYPAD_STROBE),
        PortWrite::KeypadStrobe
    ));
    assert!(matches!(
        decode_write(nominal::JOYSTICK_STROBE),
        PortWrite::JoystickStrobe
    ));
    assert!(matches!(
        decode_write(nominal::VIDEO_DATA),
        PortWrite::VideoData
    ));
    assert!(matches!(
        decode_write(nominal::VIDEO_CONTROL),
        PortWrite::VideoControl
    ));
    assert!(matches!(decode_write(nominal::SOUND), PortWrite::Sound));
    assert!(matches!(
        decode_read(nominal::VIDEO_CONTROL),
        PortRead::VideoStatus
    ));
    assert!(matches!(
        decode_read(nominal::CONTROLLER_ONE),
        PortRead::Controller(ControllerPort::One)
    ));
    assert!(matches!(
        decode_read(nominal::CONTROLLER_TWO),
        PortRead::Controller(ControllerPort::Two)
    ));
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_port_decodes_by_a7_a6_a5_only() {
        for port in 0..=u8::MAX {
            let write = decode_write(port);
            let read = decode_read(port);
            match port >> 5 {
                0..=3 => {
                    assert_eq!(write, PortWrite::Expansion);
                    assert_eq!(read, PortRead::Expansion);
                }
                4 => {
                    assert_eq!(write, PortWrite::KeypadStrobe);
                    assert_eq!(read, PortRead::Unconnected);
                }
                5 => {
                    let data = port & 1 == 0;
                    let expected = if data {
                        (PortWrite::VideoData, PortRead::VideoData)
                    } else {
                        (PortWrite::VideoControl, PortRead::VideoStatus)
                    };
                    assert_eq!((write, read), expected);
                }
                6 => {
                    assert_eq!(write, PortWrite::JoystickStrobe);
                    assert_eq!(read, PortRead::Unconnected);
                }
                _ => {
                    assert_eq!(write, PortWrite::Sound);
                    let connector = if port & 2 == 0 {
                        ControllerPort::One
                    } else {
                        ControllerPort::Two
                    };
                    assert_eq!(read, PortRead::Controller(connector));
                }
            }
        }
    }

    #[test]
    fn the_latch_starts_in_keypad_mode() {
        assert_eq!(ControllerMode::default(), ControllerMode::Keypad);
        assert_eq!(ControllerPort::ALL.map(ControllerPort::index), [0, 1]);
    }
}
