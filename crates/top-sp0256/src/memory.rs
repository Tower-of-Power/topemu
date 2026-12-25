// SPDX-License-Identifier: MPL-2.0
//! The serial speech memory interface (lib.rs overview).

use top_state::Pod;

/// The chips on the serial speech bus. They follow the program counter
/// themselves, so the processor only sends the control operations.
pub trait SpeechMemory {
    /// Loads the program counter with a byte address.
    fn load(&mut self, address: u16);
    /// The next bit of the stream, or `None` when a FIFO has run dry. The
    /// processor asks again at the next sample.
    fn bit(&mut self) -> Option<bool>;
    /// Copies the address of the next whole byte to the return register.
    fn save_return(&mut self);
    /// Loads the program counter from the return register.
    fn load_return(&mut self);
}

/// The counters of a serial speech ROM.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
pub struct RomPosition {
    /// Byte address.
    #[id(1)]
    pub address: u16,
    /// Bit inside the byte, 0..=7, least significant first.
    #[id(2)]
    pub bit: u8,
    /// The return register.
    #[id(3)]
    pub saved: u16,
}

impl RomPosition {
    /// The counters at power-on.
    pub const COLD: Self = Self {
        address: 0,
        bit: 0,
        saved: 0,
    };

    /// Loads the program counter.
    pub fn load(&mut self, address: u16) {
        self.address = address;
        self.bit = 0;
    }

    /// Takes the next bit out of `byte`, the ROM byte at
    /// [`RomPosition::address`], and advances.
    pub fn take(&mut self, byte: u8) -> bool {
        let value = byte >> (self.bit & 7) & 1 != 0;
        if self.bit >= 7 {
            self.bit = 0;
            self.address = self.address.wrapping_add(1);
        } else {
            self.bit += 1;
        }
        value
    }

    /// Copies the address of the next whole byte to the return register.
    pub fn save_return(&mut self) {
        self.saved = self.address.wrapping_add(u16::from(self.bit != 0));
    }

    /// Loads the program counter from the return register.
    pub fn load_return(&mut self) {
        self.load(self.saved);
    }
}
