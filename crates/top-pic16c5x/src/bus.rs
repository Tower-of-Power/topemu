// SPDX-License-Identifier: MPL-2.0
//! Host-board I/O port interface for [`crate::Pic16c5x`].

/// Bidirectional I/O port identifier on `PIC16C5x` devices.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Port {
    /// 4-bit I/O port (`RA3:RA0`; bits `7:4` unimplemented).
    A = 0,
    /// 8-bit I/O port (`RB7:RB0`).
    B = 1,
    /// 8-bit I/O port (`RC7:RC0`; present on `PIC16C55` and `PIC16C57`).
    C = 2,
}

impl Port {
    /// Array index (`0..3`) for this port's latch and `TRIS` register.
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::A => 0,
            Self::B => 1,
            Self::C => 2,
        }
    }

    /// Mask of physically implemented pins on this port.
    #[must_use]
    pub const fn pin_mask(self) -> u8 {
        match self {
            Self::A => 0x0F,
            Self::B | Self::C => 0xFF,
        }
    }
}

/// External pin callbacks connecting a `PIC16C5x` core to a host board.
pub trait Pic16c5xBus {
    /// Sample external pin levels applied to `port`.
    ///
    /// The core applies `TRIS` masking internally: pins configured as inputs
    /// (`tris` bit = `1`) read the value returned here, while output pins
    /// (`tris` bit = `0`) read back the internal port output latch.
    fn read_port(&mut self, port: Port) -> u8;

    /// Notify the host board of an updated port output latch or `TRIS` mask.
    ///
    /// `value` is the port output latch (masked to [`Port::pin_mask`]) and
    /// `tris` is the direction mask (`1` = input / high-Z, `0` = driven output).
    fn write_port(&mut self, port: Port, value: u8, tris: u8);
}

/// Minimal bus with floating pulled-high inputs and ignored outputs.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NullBus;

impl Pic16c5xBus for NullBus {
    fn read_port(&mut self, port: Port) -> u8 {
        port.pin_mask()
    }

    fn write_port(&mut self, _port: Port, _value: u8, _tris: u8) {}
}
