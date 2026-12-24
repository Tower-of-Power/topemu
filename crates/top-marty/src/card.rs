// SPDX-License-Identifier: MPL-2.0
//! IC card slot \[1, section 9.3] (quirk 81): the 1 MiB window with its bank,
//! the attribute memory switch and the status port.
//!
//! [`CardSlot`] is the board's side. The card is a separate part that the
//! owner of the board holds and passes to each access, so an empty slot is
//! `None`. [`CardSlot::changed`] tells the slot that a card went in or out.

use alloc::boxed::Box;

use top_state::{Pod, StateError};

/// Bytes that the window shows.
const WINDOW: usize = 0x10_0000;
/// Bits of the bank register: 64 windows.
const BANK_BITS: u8 = 0x3f;
/// Largest card, all the banks.
const MAX_CARD: usize = WINDOW * (BANK_BITS as usize + 1);
/// The size of a card is a multiple of this.
const CARD_UNIT: usize = 0x400;

const STATUS: u16 = 0x048a;
const BANK: u16 = 0x0490;
const SPACE: u16 = 0x0491;

const CHANGED: u8 = 0x80;
/// The two card detect lines, high without a card.
const ABSENT: u8 = 0x06;
const PROTECTED: u8 = 0x01;
const ATTRIBUTE: u8 = 0x01;

/// A memory card: its bytes and its protection switch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryCard {
    bytes: Box<[u8]>,
    protected: bool,
}

impl MemoryCard {
    /// A card with this content. None when the size is zero, more than 64 MiB
    /// or not a multiple of 1 KiB.
    #[must_use]
    pub fn new(bytes: Box<[u8]>, protected: bool) -> Option<Self> {
        let size = bytes.len();
        (size != 0 && size <= MAX_CARD && size % CARD_UNIT == 0)
            .then_some(Self { bytes, protected })
    }

    /// Content, for the player's saves.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The protection switch is on.
    #[must_use]
    pub const fn is_protected(&self) -> bool {
        self.protected
    }
}

/// Registers of the slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct CardSlot {
    /// Port `0490h`: the part of the card in the window, in windows.
    #[id(1)]
    bank: u8,
    /// Port `0491h` bit 0: the window shows the attribute memory.
    #[id(2)]
    attribute: bool,
    /// A card went in or out since the last read of the status.
    #[id(3)]
    changed: bool,
}

impl CardSlot {
    /// At power-on, also with a card in the slot.
    pub const POWER_ON: Self = Self {
        bank: 0,
        attribute: false,
        changed: false,
    };

    /// A reset of the whole board: the window goes back to the start of the
    /// common memory. The change flag stays. A processor reset does not come
    /// here.
    pub fn reset(&mut self) {
        *self = Self {
            changed: self.changed,
            ..Self::POWER_ON
        };
    }

    /// A card went in or out.
    pub fn changed(&mut self) {
        self.changed = true;
    }

    /// Read port `048Ah`, `0490h` or `0491h`. Reading the status clears the
    /// change flag.
    pub fn read_port(&mut self, port: u16, card: Option<&MemoryCard>) -> u8 {
        let value = self.peek_port(port, card);
        if port == STATUS {
            self.changed = false;
        }
        value
    }

    /// The same without the effect.
    #[must_use]
    pub fn peek_port(&self, port: u16, card: Option<&MemoryCard>) -> u8 {
        match port {
            STATUS => {
                let lines = match card {
                    None => ABSENT | PROTECTED,
                    Some(card) if card.protected => PROTECTED,
                    Some(_) => 0,
                };
                lines | if self.changed { CHANGED } else { 0 }
            }
            BANK => self.bank,
            SPACE => u8::from(self.attribute),
            _ => 0xff,
        }
    }

    /// Write one of the ports. The status ignores it.
    pub fn write_port(&mut self, port: u16, value: u8) {
        match port {
            BANK => self.bank = value & BANK_BITS,
            SPACE => self.attribute = value & ATTRIBUTE != 0,
            _ => {}
        }
    }

    /// Read a byte, or a word at an even offset, of the window. All ones
    /// without a card, past its end and in the attribute memory.
    #[must_use]
    pub fn read(&self, offset: u32, word: bool, card: Option<&MemoryCard>) -> u16 {
        let byte = |offset| {
            card.zip(self.place(offset))
                .and_then(|(card, place)| card.bytes.get(place).copied())
                .unwrap_or(0xff)
        };
        let high = if word { byte(offset | 1) } else { 0 };
        u16::from_le_bytes([byte(offset), high])
    }

    /// Write a byte, or a word at an even offset, of the window.
    pub fn write(&self, offset: u32, value: u16, word: bool, card: Option<&mut MemoryCard>) {
        let Some(card) = card.filter(|card| !card.protected) else {
            return;
        };
        let [low, high] = value.to_le_bytes();
        let mut put = |offset, value| {
            if let Some(byte) = self
                .place(offset)
                .and_then(|place| card.bytes.get_mut(place))
            {
                *byte = value;
            }
        };
        put(offset, low);
        if word {
            put(offset | 1, high);
        }
    }

    /// Place in the card of an offset in the window. None in the attribute
    /// memory.
    fn place(self, offset: u32) -> Option<usize> {
        (!self.attribute).then(|| usize::from(self.bank) * WINDOW + offset as usize % WINDOW)
    }

    /// Check a loaded copy.
    ///
    /// # Errors
    /// When the bank has bits that the register does not hold.
    pub fn validate(&self) -> Result<(), StateError> {
        if self.bank & !BANK_BITS != 0 {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
