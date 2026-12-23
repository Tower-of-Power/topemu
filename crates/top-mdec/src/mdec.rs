// SPDX-License-Identifier: MPL-2.0
//! The registers of the decoder: command intake, table loads, status and
//! control (crate header, register map and note 1).
//!
//! The data path is not here yet. Compressed data of a decode command is
//! counted and dropped, the output queue is always empty and a read of
//! the data register returns zero.

use crate::command::Command;
use crate::{BEHAVIOUR_REV, STATUS_RESET};
use top_state::{StateError, pod_struct};

/// No command is open.
const IDLE: u8 = 0;
/// A decode command is taking compressed data.
const DECODE: u8 = 1;
/// A table command is taking the luma table only.
const QUANT_LUMA: u8 = 2;
/// A table command is taking both quantisation tables.
const QUANT_BOTH: u8 = 3;
/// A scale table command is taking its values.
const SCALE: u8 = 4;

/// Every stored register of the decoder.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Snapshot {
    pub(crate) revision: u16,
    /// Command bits 28..25, shown in status bits 26..23.
    pub(crate) options: u8,
    /// Status bits 18..16.
    pub(crate) block: u8,
    /// Status bits 15..0.
    pub(crate) remaining: u16,
    /// The open command, one of the constants of this module.
    pub(crate) active: u8,
    /// Parameter words a table command has taken.
    pub(crate) received: u8,
    pub(crate) in_enable: bool,
    pub(crate) out_enable: bool,
    pub(crate) luma: [u8; 64],
    pub(crate) chroma: [u8; 64],
    pub(crate) scale: [i16; 64],
}

impl Snapshot {
    /// The state after power-on. The status is the documented reset
    /// value. The table contents at power-on are not documented; zero is
    /// a choice.
    pub(crate) const RESET: Self = Self {
        revision: BEHAVIOUR_REV,
        options: ((STATUS_RESET >> 23) & 0xf) as u8,
        block: ((STATUS_RESET >> 16) & 7) as u8,
        remaining: STATUS_RESET as u16,
        active: IDLE,
        received: 0,
        in_enable: false,
        out_enable: false,
        luma: [0; 64],
        chroma: [0; 64],
        scale: [0; 64],
    };

    /// The behaviour revision this state was taken with.
    #[must_use]
    pub const fn revision(&self) -> u16 {
        self.revision
    }
}

impl Default for Snapshot {
    fn default() -> Self {
        Self::RESET
    }
}

pod_struct!(Snapshot {
    1 => revision: u16, 2 => options: u8, 3 => block: u8, 4 => remaining: u16,
    5 => active: u8, 6 => received: u8, 7 => in_enable: bool, 8 => out_enable: bool,
    9 => luma: [u8; 64], 10 => chroma: [u8; 64], 11 => scale: [i16; 64],
});

/// The macroblock decoder.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Mdec {
    s: Snapshot,
}

impl Default for Mdec {
    fn default() -> Self {
        Self::new()
    }
}

impl Mdec {
    /// A decoder in its power-on state.
    #[must_use]
    pub const fn new() -> Self {
        Self { s: Snapshot::RESET }
    }

    /// The canonical state for a board snapshot.
    #[must_use]
    pub const fn snapshot(&self) -> Snapshot {
        self.s
    }

    /// Replaces the state with a decoded snapshot. On error the live
    /// decoder is untouched.
    ///
    /// # Errors
    /// Returns `InvalidScalar` if the behaviour revision is not this
    /// build's, or if a field holds a value the hardware field cannot.
    pub fn restore(&mut self, snapshot: Snapshot) -> Result<(), StateError> {
        if snapshot.revision != BEHAVIOUR_REV
            || snapshot.options > 0xf
            || snapshot.block > 5
            || snapshot.active > SCALE
        {
            return Err(StateError::InvalidScalar);
        }
        self.s = snapshot;
        Ok(())
    }

    /// The luma quantisation table, in scan order as loaded.
    #[must_use]
    pub const fn luma_table(&self) -> &[u8; 64] {
        &self.s.luma
    }

    /// The chroma quantisation table, in scan order as loaded.
    #[must_use]
    pub const fn chroma_table(&self) -> &[u8; 64] {
        &self.s.chroma
    }

    /// The scale table as loaded.
    #[must_use]
    pub const fn scale_table(&self) -> &[i16; 64] {
        &self.s.scale
    }

    /// A read of the status register.
    ///
    /// The output queue is not written yet, so bit 31 is always set and
    /// bit 27 is always clear. Bit 28 follows the enable bit alone.
    #[must_use]
    pub fn read_status(&self) -> u32 {
        let s = &self.s;
        (1 << 31)
            | (u32::from(s.active != IDLE) << 29)
            | (u32::from(s.in_enable) << 28)
            | (u32::from(s.options) << 23)
            | (u32::from(s.block) << 16)
            | u32::from(s.remaining)
    }

    /// A write to the control register.
    pub fn write_control(&mut self, word: u32) {
        if word & (1 << 31) != 0 {
            self.s.active = IDLE;
            self.s.received = 0;
            self.s.options = Snapshot::RESET.options;
            self.s.block = Snapshot::RESET.block;
            self.s.remaining = Snapshot::RESET.remaining;
        }
        self.s.in_enable = word & (1 << 30) != 0;
        self.s.out_enable = word & (1 << 29) != 0;
    }

    /// A read of the data register. Always zero until the output queue
    /// exists.
    #[must_use]
    pub const fn read_data(&self) -> u32 {
        0
    }

    /// A write to the command and parameter register.
    pub fn write_data(&mut self, word: u32) {
        match self.s.active {
            IDLE => self.start(word),
            DECODE => self.count(),
            QUANT_LUMA | QUANT_BOTH => self.load_quant(word),
            _ => self.load_scale(word),
        }
    }

    fn start(&mut self, word: u32) {
        self.s.options = Command::options(word);
        match Command::decode(word) {
            Command::Decode { words, .. } => {
                // Monochrome pictures always show block 4; a colour
                // macroblock starts with Cr, which is also 4.
                self.s.block = 4;
                self.s.remaining = words.wrapping_sub(1);
                // A count of zero is treated as no parameters (U-4563).
                self.s.active = if words == 0 { IDLE } else { DECODE };
            }
            Command::SetQuant { colour } => {
                if colour {
                    self.begin_table(QUANT_BOTH, 32);
                } else {
                    self.begin_table(QUANT_LUMA, 16);
                }
            }
            Command::SetScale => self.begin_table(SCALE, 32),
            Command::None { low } => self.s.remaining = low,
        }
    }

    /// Opens a table command of `words` parameter words. That the status
    /// counts them like a decode command is a choice (U-4563).
    fn begin_table(&mut self, active: u8, words: u16) {
        self.s.active = active;
        self.s.received = 0;
        self.s.remaining = words - 1;
    }

    /// Accounts for one parameter word and closes the command after the
    /// last one.
    fn count(&mut self) {
        self.s.remaining = self.s.remaining.wrapping_sub(1);
        if self.s.remaining == 0xffff {
            self.s.active = IDLE;
        }
    }

    /// Stores four table bytes, lowest byte of the word first.
    fn load_quant(&mut self, word: u32) {
        let base = usize::from(self.s.received) * 4;
        for (offset, byte) in word.to_le_bytes().into_iter().enumerate() {
            let index = base + offset;
            if let Some(slot) = self.s.luma.get_mut(index) {
                *slot = byte;
            } else if let Some(slot) = self.s.chroma.get_mut(index - 64) {
                *slot = byte;
            }
        }
        self.s.received = self.s.received.wrapping_add(1);
        self.count();
    }

    /// Stores two scale values, low half of the word first.
    fn load_scale(&mut self, word: u32) {
        let base = usize::from(self.s.received) * 2;
        let halves = [word as u16 as i16, (word >> 16) as u16 as i16];
        for (offset, half) in halves.into_iter().enumerate() {
            if let Some(slot) = self.s.scale.get_mut(base + offset) {
                *slot = half;
            }
        }
        self.s.received = self.s.received.wrapping_add(1);
        self.count();
    }
}
