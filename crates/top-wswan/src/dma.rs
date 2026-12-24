// SPDX-License-Identifier: MPL-2.0
//! General DMA and sound DMA of the colour chips (crate header \[9],
//! `single-source (WSdev)`). Both use the processor's access slot, so the
//! processor stops while they run.

use top_state::Pod;

/// Port `0x48`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GeneralControl(pub u8);

impl GeneralControl {
    /// Bit 7: start. It clears when the transfer ends.
    #[must_use]
    pub const fn enable(self) -> bool {
        self.0 & 0x80 != 0
    }
    /// Bit 6: addresses count down instead of up.
    #[must_use]
    pub const fn decrement(self) -> bool {
        self.0 & 0x40 != 0
    }
}

/// General DMA: word copy from cartridge ROM or internal RAM into internal
/// RAM. The source must be on a 16-bit bus without wait states; save RAM or
/// slow ROM aborts the transfer at once, even in the middle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
pub struct General {
    /// Ports `0x40-0x42`: 20-bit source, bit 0 unused.
    #[id(1)]
    pub source: u32,
    /// Port `0x44`: destination in internal RAM, bit 0 unused.
    #[id(2)]
    pub destination: u16,
    /// Port `0x46`: length in bytes, bit 0 unused.
    #[id(3)]
    pub length: u16,
    /// Port `0x48`.
    #[id(4)]
    pub control: u8,
}

/// Processor clocks before the first word of a transfer of the general unit.
pub const SETUP_CLOCKS: u32 = 5;
/// Processor clocks of a word of it.
pub const WORD_CLOCKS: u32 = 2;

impl General {
    /// Words still to copy.
    #[must_use]
    pub const fn words(&self) -> u16 {
        self.length >> 1
    }

    /// Processor clocks a transfer of `words` words takes: `5 + 2 * words`,
    /// and nothing for an empty or refused transfer.
    #[must_use]
    pub const fn cost(words: u16) -> u32 {
        if words == 0 {
            0
        } else {
            SETUP_CLOCKS + WORD_CLOCKS * words as u32
        }
    }
}

/// Port `0x52`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SoundControl(pub u8);

/// Where sound DMA writes its byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoundTarget {
    /// Port `0x89`, the channel 2 voice sample.
    Channel2,
    /// Port `0x69`, the Hyper Voice input.
    HyperVoice,
}

/// Divisors of 24 000 Hz for control bits 1..0: 4 000, 6 000, 12 000 and
/// 24 000 Hz.
pub const SOUND_DIVISORS: [u8; 4] = [6, 4, 2, 1];
/// Sound DMA runs once per window of this many processor clocks.
pub const SOUND_WINDOW: u32 = 128;
/// Clock of the window, counted from one, at which a sound DMA transfer
/// starts.
pub const SOUND_PHASE: u32 = 117;

impl SoundControl {
    /// Bit 7. Setting it with a length of zero fails.
    #[must_use]
    pub const fn enable(self) -> bool {
        self.0 & 0x80 != 0
    }
    /// Bit 6.
    #[must_use]
    pub const fn decrement(self) -> bool {
        self.0 & 0x40 != 0
    }
    /// Bit 4.
    #[must_use]
    pub const fn target(self) -> SoundTarget {
        if self.0 & 0x10 == 0 {
            SoundTarget::Channel2
        } else {
            SoundTarget::HyperVoice
        }
    }
    /// Bit 3: at the end the source and length are restored from their
    /// shadow copies and the transfer goes on.
    #[must_use]
    pub const fn repeat(self) -> bool {
        self.0 & 0x08 != 0
    }
    /// Bit 2: the counters stand still and zero is written each time.
    #[must_use]
    pub const fn hold(self) -> bool {
        self.0 & 0x04 != 0
    }
    /// Bits 1..0: sample windows between transfers.
    #[must_use]
    pub const fn divisor(self) -> u8 {
        SOUND_DIVISORS[(self.0 & 3) as usize]
    }
}

/// Sound DMA: byte copy to channel 2 or Hyper Voice. Any source works; a slow
/// one makes the transfer longer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Sound {
    /// Running 20-bit source.
    #[id(1)]
    pub source: u32,
    /// Running 20-bit length in bytes.
    #[id(2)]
    pub length: u32,
    /// Source as written through ports `0x4A-0x4C`.
    #[id(3)]
    pub source_shadow: u32,
    /// Length as written through ports `0x4E-0x50`.
    #[id(4)]
    pub length_shadow: u32,
    /// Port `0x52`.
    #[id(5)]
    pub control: u8,
    /// Sample windows to wait before the next transfer.
    #[id(6)]
    pub timer: u8,
}

impl Default for Sound {
    fn default() -> Self {
        Self::POWER_ON
    }
}

impl Sound {
    /// Stopped, every port at zero.
    pub const POWER_ON: Self = Self {
        source: 0,
        length: 0,
        source_shadow: 0,
        length_shadow: 0,
        control: SoundControl(0),
        timer: 0,
    };
}

/// `single-source (Mesen2)` for the turn of the unit and the port values:
/// `ref: Mesen2@b9fa69dd:Core/WS/WsDmaController.cpp:51-97`,
/// `ref: Mesen2@b9fa69dd:Core/WS/WsDmaController.cpp:145-195`.
impl Sound {
    /// Whether the unit can be in this state.
    #[must_use]
    pub const fn valid(&self) -> bool {
        const LIMIT: u32 = 0x10_0000;
        self.source < LIMIT
            && self.length < LIMIT
            && self.source_shadow < LIMIT
            && self.length_shadow < LIMIT
    }

    /// The turn of the unit in a sample window: the address to read when a
    /// transfer is due. [`Self::transfer`] must follow.
    pub const fn turn(&mut self) -> Option<u32> {
        let control = SoundControl(self.control);
        if !control.enable() {
            return None;
        }
        if self.timer != 0 {
            self.timer -= 1;
            return None;
        }
        self.timer = control.divisor() - 1;
        Some(self.source)
    }

    /// Takes the byte read for the transfer and gives the one to write. The
    /// unit moves on, and at the end starts over or switches itself off.
    pub const fn transfer(&mut self, value: u8) -> u8 {
        let control = SoundControl(self.control);
        if control.hold() {
            return 0;
        }
        let step = if control.decrement() { 0xF_FFFF } else { 1 };
        self.source = (self.source + step) & 0xF_FFFF;
        self.length = self.length.wrapping_sub(1) & 0xF_FFFF;
        if self.length == 0 {
            if control.repeat() {
                self.source = self.source_shadow;
                self.length = self.length_shadow;
            } else {
                self.control &= 0x7F;
            }
        }
        value
    }

    /// Reads ports `0x4A-0x53`: the running values.
    #[must_use]
    pub const fn read(&self, index: u8) -> u8 {
        match index {
            0x4A..=0x4C => (self.source >> ((index - 0x4A) * 8)) as u8,
            0x4E..=0x50 => (self.length >> ((index - 0x4E) * 8)) as u8,
            0x52 => self.control,
            _ => 0,
        }
    }

    /// Writes ports `0x4A-0x53`. The unit does not start with a length of
    /// zero.
    pub fn write(&mut self, index: u8, value: u8) {
        match index {
            0x4A..=0x4C => self.write_source(index - 0x4A, value),
            0x4E..=0x50 => self.write_length(index - 0x4E, value),
            0x52 => {
                let start = if self.length == 0 { 0x7F } else { 0xFF };
                self.control = written(index, value) & start;
            }
            _ => {}
        }
    }

    /// Processor clocks one transfer takes: `6 + n`, `n` being the access
    /// time of the source (normally 1).
    #[must_use]
    pub const fn cost(access_clocks: u32) -> u32 {
        6 + access_clocks
    }

    /// Writes one byte (0..2) of the source ports. Only that byte of the
    /// shadow copy changes; the running value takes the same byte
    /// (`inferred`: the page describes the shadow only).
    pub fn write_source(&mut self, byte: u8, value: u8) {
        self.source_shadow = replace_byte(self.source_shadow, byte, value) & 0xF_FFFF;
        self.source = replace_byte(self.source, byte, value) & 0xF_FFFF;
    }

    /// Writes one byte (0..2) of the length ports, as [`Self::write_source`].
    pub fn write_length(&mut self, byte: u8, value: u8) {
        self.length_shadow = replace_byte(self.length_shadow, byte, value) & 0xF_FFFF;
        self.length = replace_byte(self.length, byte, value) & 0xF_FFFF;
    }
}

const fn replace_byte(word: u32, byte: u8, value: u8) -> u32 {
    let shift = (byte as u32 & 3) * 8;
    (word & !(0xFF << shift)) | ((value as u32) << shift)
}

/// What the chip keeps of a write to a DMA port, `0x40-0x53`: addresses and
/// the sound length have 20 bits, the general unit moves words, and bits
/// without a function read zero. `single-source (Mesen2)`:
/// `ref: Mesen2@b9fa69dd:Core/WS/WsDmaController.cpp:118-195`.
#[must_use]
pub const fn written(index: u8, value: u8) -> u8 {
    value
        & match index {
            // Source, destination and length of the general unit: bit 0.
            0x40 | 0x44 | 0x46 => 0xFE,
            // Top bytes of the 20-bit values.
            0x42 | 0x4C | 0x50 => 0x0F,
            0x48 => 0xC0,
            0x52 => 0xDF,
            0x41 | 0x45 | 0x47 | 0x4A | 0x4B | 0x4E | 0x4F => 0xFF,
            _ => 0,
        }
}
