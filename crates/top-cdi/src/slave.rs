// SPDX-License-Identifier: MPL-2.0
//! # SLAVE, the player's control microcontroller interface
//!
//! ## Overview
//!
//! The SLAVE is an MC68HC05C8 with a factory-programmed internal ROM (7744
//! bytes of program, 176 bytes of RAM). It handles the pointing devices,
//! keys, the front display, drive control and system control, and talks to
//! the main processor through four byte-wide channels. Its program
//! interface has no public document: everything here comes from one
//! write-up \[1], made from service manuals and by studying the players'
//! drivers, with most of its tables still to be added. Confidence:
//! **single source, low**.
//!
//! This module names the channels and the few messages the write-up lists.
//! It does not run the microcontroller's program and does not answer
//! anything.
//!
//! ## Register map
//!
//! Offsets from the SLAVE base (`0x310000` on Mono-I and Mono-II boards,
//! `0x200000` on the older boards). Byte access on the low half of the data
//! bus, so the registers are at odd addresses. Write-up \[1].
//!
//! | Offset | Channel | Carries |
//! |---|---|---|
//! | 1 | A | pointing device: reports, position |
//! | 3 | B | not described |
//! | 5 | C | processor reset, key events |
//! | 7 | D | not described |
//!
//! Messages; the first byte decides the length. Write-up \[1].
//!
//! | Direction | Channel | First byte | Bytes | Meaning |
//! |---|---|---|---|---|
//! | to SLAVE | A | `0x83` | 1 | enable pointer reports |
//! | to SLAVE | A | `0x84` | 1 | disable pointer reports |
//! | to SLAVE | A | `0xC0–0xFF` | 3 | set pointer position, 10 bits per axis |
//! | to SLAVE | C | `0x80` | 1 | enable key events |
//! | to SLAVE | C | `0x8A` | 1 | reset the main processor |
//! | from SLAVE | A | `0x00–0x3F` | 4 | pointer state, 10 bits per axis |
//! | from SLAVE | C | `0xA0` | 3 | key event |
//! | from SLAVE | C | `0xA2` | 2 | control key event |
//!
//! ## Behaviour and quirks
//!
//! 1. **Interrupt.** The SLAVE holds its interrupt output active while a
//!    response byte waits on any channel. The level is not stated
//!    ([U-4605]) and neither is the acknowledge ([U-4660]). Write-up \[1].
//! 2. **Pointer state.** In the first byte bit 5 is button 2, bit 4 is
//!    button 1 and bit 3 says a pointer is active. How the two 10-bit
//!    coordinates are spread over the remaining bits was not read in
//!    detail ([U-4660]); this module does not unpack them.
//! 3. **Key event.** In the second byte bit 6 is Control, bit 5 the meta
//!    shift, bit 4 Caps Lock and bit 3 Shift; the low three bits and the
//!    third byte hold the key code. The exact packing is [U-4660].
//! 4. **Channels are not ports.** The channel letters have no relation to
//!    the microcontroller's own ports. Write-up \[1].
//! 5. **Processor stall.** The SLAVE can delay its bus acknowledge to hold
//!    the processor; the timing is not known ([U-4660]). Not modelled.
//!
//! ## Known unknowns
//!
//! - [U-4605]: interrupt wiring on the board.
//! - [U-4660]: channels B and D, the remaining messages, bit packing,
//!   acknowledge, stall timing, internal ROM versions.
//!
//! ## References
//!
//! - \[1] cdifan, *cdichips*, `mc6805slave.md`.
//!   <https://github.com/cdifan/cdichips/blob/HEAD/mc6805slave.md>
//!
//! [U-4605]: ../../../docs/unknowns/U-4605-cdi-interrupt-wiring.md
//! [U-4660]: ../../../docs/unknowns/U-4660-cdi-slave-messages.md

/// Bytes of the internal program ROM and RAM of the microcontroller.
pub const ROM_BYTES: usize = 7744;
pub const RAM_BYTES: usize = 176;

/// One of the four channels.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Channel {
    A,
    B,
    C,
    D,
}

impl Channel {
    /// The channel at an offset from the SLAVE base. `None` for an even
    /// offset or one above 7; what such an access does is not described.
    #[must_use]
    pub const fn at(offset: u8) -> Option<Self> {
        match offset {
            1 => Some(Self::A),
            3 => Some(Self::B),
            5 => Some(Self::C),
            7 => Some(Self::D),
            _ => None,
        }
    }
}

/// A message from the main processor that the write-up lists.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Command {
    EnablePointer,
    DisablePointer,
    /// Three bytes; the first carries part of the position.
    SetPointerPosition,
    EnableKeyEvents,
    ResetProcessor,
}

impl Command {
    /// Recognises a command from its channel and first byte. `None` for
    /// every message the write-up does not list.
    #[must_use]
    pub const fn of(channel: Channel, first: u8) -> Option<Self> {
        match (channel, first) {
            (Channel::A, 0x83) => Some(Self::EnablePointer),
            (Channel::A, 0x84) => Some(Self::DisablePointer),
            (Channel::A, 0xc0..=0xff) => Some(Self::SetPointerPosition),
            (Channel::C, 0x80) => Some(Self::EnableKeyEvents),
            (Channel::C, 0x8a) => Some(Self::ResetProcessor),
            _ => None,
        }
    }

    /// Bytes of the whole message.
    #[must_use]
    pub const fn bytes(self) -> usize {
        match self {
            Self::SetPointerPosition => 3,
            _ => 1,
        }
    }
}

/// A message to the main processor that the write-up lists.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Response {
    PointerState,
    KeyEvent,
    ControlKeyEvent,
}

impl Response {
    /// Recognises a response from its channel and first byte.
    #[must_use]
    pub const fn of(channel: Channel, first: u8) -> Option<Self> {
        match (channel, first) {
            (Channel::A, 0x00..=0x3f) => Some(Self::PointerState),
            (Channel::C, 0xa0) => Some(Self::KeyEvent),
            (Channel::C, 0xa2) => Some(Self::ControlKeyEvent),
            _ => None,
        }
    }

    /// Bytes of the whole message.
    #[must_use]
    pub const fn bytes(self) -> usize {
        match self {
            Self::PointerState => 4,
            Self::KeyEvent => 3,
            Self::ControlKeyEvent => 2,
        }
    }
}

/// Bits of the first byte of a pointer state message (quirk 2).
pub const POINTER_BUTTON_2: u8 = 0x20;
pub const POINTER_BUTTON_1: u8 = 0x10;
pub const POINTER_ACTIVE: u8 = 0x08;

/// Modifier bits of the second byte of a key event (quirk 3).
pub const KEY_CONTROL: u8 = 0x40;
pub const KEY_META: u8 = 0x20;
pub const KEY_CAPS_LOCK: u8 = 0x10;
pub const KEY_SHIFT: u8 = 0x08;
