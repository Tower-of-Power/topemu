// SPDX-License-Identifier: MPL-2.0
//! What a board adds to the parts that every PlayStation design shares.
//!
//! [`crate::board::CommonBoard`] holds the memories, the processor's
//! peripherals, the graphics and sound chips and the order in which time
//! passes in them. The CD drive, the front panel and whatever sits in the
//! external windows belong to one design, and stand behind [`Endpoint`].
//!
//! # Behaviour and quirks
//!
//! 1. The board owns its endpoint and knows its type, so a call costs what a
//!    call to a field of the board costs.
//! 2. RAM, the scratchpad and the program ROM belong to the board. No access
//!    to them reaches the endpoint.
//! 3. [`Endpoint::wait`] is asked once for each stretch of instructions and
//!    once for each round of devices, and never for an instruction. A device
//!    that raises an interrupt, a DMA request or the acknowledge line by the
//!    passing of time alone must count in it. The processor runs past what is
//!    left out.
//! 4. An interrupt or DMA request is a level. The board reads the levels after
//!    each round and after each access.
//! 5. The controller port talks to the endpoint in whole bytes. A device that
//!    follows the clock line makes the edges itself, from the start of the
//!    byte and the length of a bit (`top_psx::sio0_pins` has them).

use top_psx::{Device, MemoryProfile, Region};
use top_r3000::Width;

/// The part of a 32-bit register that a narrow load sees.
#[must_use]
#[inline]
pub const fn lane(word: u32, offset: u32) -> u32 {
    word >> ((offset & 3) * 8)
}

/// Bytes of an access.
#[must_use]
#[inline]
pub const fn bytes(width: Width) -> u32 {
    match width {
        Width::Byte => 1,
        Width::Half => 2,
        Width::Word => 4,
    }
}

/// A part of the address space that the endpoint answers for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Window {
    Cdrom,
    /// The registers of the second serial port, whose far end differs.
    Serial1,
    Expansion1,
    Expansion2,
    Expansion3,
}

impl Window {
    /// The window of a region, with the offset in it. `None` for a region
    /// that the board answers for.
    #[must_use]
    #[inline]
    pub const fn of(region: Region) -> Option<(Self, u32)> {
        match region {
            Region::Cdrom(offset) => Some((Self::Cdrom, offset)),
            Region::SerialPort(offset) => Some((Self::Serial1, offset)),
            Region::Expansion1(offset) => Some((Self::Expansion1, offset)),
            Region::Expansion2(offset) => Some((Self::Expansion2, offset)),
            Region::Expansion3(offset) => Some((Self::Expansion3, offset)),
            _ => None,
        }
    }
}

/// An access to a [`Window`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Place {
    pub window: Window,
    pub offset: u32,
    pub width: Width,
    /// The delay register of the window makes the address step with each part
    /// of an access that is wider than the device.
    pub steps: bool,
}

/// Interrupt request levels of the endpoint.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Lines {
    /// Interrupt 2.
    pub disc: bool,
    /// Interrupt 8.
    pub serial: bool,
    /// Interrupt 10, the line of the expansion connector and of the light gun.
    pub expansion: bool,
}

/// The devices of one design. `now` is always the present tick of the time
/// grid.
pub trait Endpoint {
    /// The RAM and the program ROM that the design fits.
    const MEMORIES: MemoryProfile;

    /// Clocks until one of these devices next does something that the rest of
    /// the board can see (quirk 3). `None` if only an access can cause that.
    fn wait(&self) -> Option<u32>;

    /// Clocks until the host has to prepare something, such as a frame of a
    /// disc. This ends a stretch of instructions. Nothing in the machine
    /// changes at that time.
    fn media_wait(&self) -> Option<u32> {
        None
    }

    /// Lets time pass. Returns the level of the controller port's acknowledge
    /// line if it changes.
    fn step(&mut self, clocks: u32, now: u64) -> Option<bool>;

    /// The sample that the sound chip takes from the disc.
    fn disc_sample(&mut self) -> [i16; 2] {
        [0; 2]
    }

    /// The reset line of the board.
    fn reset(&mut self, now: u64);

    /// The interrupt requests.
    fn lines(&self) -> Lines;

    /// The request of a DMA channel that serves these devices:
    /// [`Device::Cdrom`] or [`Device::Expansion`].
    fn dma_request(&self, device: Device) -> bool;

    /// The next word for such a channel.
    fn dma_take(&mut self, device: Device) -> u32;

    /// A read by the processor. The byte at the address is the low one of the
    /// answer.
    fn read(&mut self, at: Place) -> u32;

    /// A write by the processor. `value` is its whole register, with the byte
    /// for the address at the bottom.
    fn write(&mut self, at: Place, value: u32, now: u64);

    /// The byte that a debugger sees, without any effect on the device. `None`
    /// where a read has one, and where nothing is.
    fn peek(&self, _window: Window, _offset: u32) -> Option<u8> {
        None
    }

    /// The select lines of the controller port, after each write to it. Returns
    /// the new level of the acknowledge line if it changes.
    fn select(&mut self, port: Option<u8>) -> Option<bool>;

    /// The controller port begins to send a byte of eight bits.
    fn byte_begins(&mut self, _sent: u8, _bit_clocks: u32) {}

    /// The controller port has sent the byte. Returns the one it has received.
    fn byte_ends(&mut self, sent: u8) -> u8;
}
