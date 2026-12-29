// SPDX-License-Identifier: MPL-2.0
//! Function codes and the device status block.
//!
//! ## Function codes
//!
//! A device can advertise up to three functions in a 32-bit mask. These
//! are the first ten assignments, in specification bit order. Official
//! \[2] §3.6.2 fig. 3-15 for bits 0–6. The figure reserves bits 7–9,
//! assigned by the device ID sections of FT7, FT8 and FT9 in \[2].
//!
//! | Bit | Function | Typical device |
//! |---|---|---|
//! | 0 | Controller | Standard controller, arcade stick, special controllers |
//! | 1 | Storage | Memory unit |
//! | 2 | LCD | Memory unit screen |
//! | 3 | Timer | Memory unit clock and sounder |
//! | 4 | Audio input | Microphone |
//! | 5 | AR gun | Artificial retina gun |
//! | 6 | Keyboard | Keyboard |
//! | 7 | Gun | Light gun |
//! | 8 | Vibration | Vibration pack |
//! | 9 | Pointing | Mouse, trackball |
//!
//! ## Device status block
//!
//! The payload of the device status reply is 28 words (112 bytes).
//! Official \[2] §§3.6, 6.1.5, 7.2 and \[5] §§5.1, 6.2. For the two currents
//! the table follows \[3]. The examples in \[2] §7.2 and \[6] §4.4 show
//! the high byte first. Wire order remains open (U-5274).
//!
//! | Bytes | Field |
//! |---|---|
//! | 0..4 | Function set (most significant byte first, quirk 2 of the crate header) |
//! | 4..16 | Three function definition words, for the functions in descending bit order (same byte order) |
//! | 16 | Area code bit mask |
//! | 17 | Connector direction |
//! | 18..48 | Product name, 30 bytes, space padded |
//! | 48..108 | Licence string, 60 bytes, space padded |
//! | 108..110 | Standby current, units of 0.1 mA, little-endian |
//! | 110..112 | Maximum current, units of 0.1 mA, little-endian |
//!
//! References are those of the crate header.

/// A set of Maple functions, bit-numbered as in the specification.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FunctionSet(pub u32);

impl FunctionSet {
    /// Controller function.
    pub const CONTROLLER: Self = Self(1 << 0);
    /// Storage function.
    pub const STORAGE: Self = Self(1 << 1);
    /// LCD function.
    pub const LCD: Self = Self(1 << 2);
    /// Timer function.
    pub const TIMER: Self = Self(1 << 3);
    /// Audio input function.
    pub const AUDIO_INPUT: Self = Self(1 << 4);
    /// AR gun function.
    pub const AR_GUN: Self = Self(1 << 5);
    /// Keyboard function.
    pub const KEYBOARD: Self = Self(1 << 6);
    /// Gun function.
    pub const GUN: Self = Self(1 << 7);
    /// Vibration function.
    pub const VIBRATION: Self = Self(1 << 8);
    /// Pointing function (`FT9`: mouse, trackball).
    pub const POINTING: Self = Self(1 << 9);
    /// Alias for [`Self::POINTING`] (`FT9`, `0x0000_0200`).
    pub const MOUSE: Self = Self::POINTING;

    /// The union of two sets.
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Whether every function of `other` is in this set.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// The word as it appears in a frame loaded as little-endian.
    #[must_use]
    pub const fn to_wire(self) -> u32 {
        self.0.swap_bytes()
    }

    /// Decodes the word of a frame loaded as little-endian.
    #[must_use]
    pub const fn from_wire(word: u32) -> Self {
        Self(word.swap_bytes())
    }
}

/// Number of words of the device status payload.
pub const DEVICE_INFO_WORDS: usize = 28;

/// The device status block a device returns to a device request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeviceInfo {
    /// Functions the device implements.
    pub functions: FunctionSet,
    /// Function definition words, specification bit order, for the
    /// implemented functions in descending bit order.
    pub function_data: [u32; 3],
    /// Area code bit mask (`0xFF` for a device sold in every region).
    pub area_code: u8,
    /// Connector direction code.
    pub connector_direction: u8,
    /// Product name, space padded.
    pub product_name: [u8; 30],
    /// Licence string, space padded.
    pub licence: [u8; 60],
    /// Standby current in units of 0.1 mA.
    pub standby_current: u16,
    /// Maximum current in units of 0.1 mA.
    pub maximum_current: u16,
}

impl DeviceInfo {
    /// Encodes the block as the 28 payload words of a device status reply.
    #[must_use]
    pub fn to_words(&self) -> [u32; DEVICE_INFO_WORDS] {
        let mut bytes = [0u8; DEVICE_INFO_WORDS * 4];
        bytes[0..4].copy_from_slice(&self.functions.0.to_be_bytes());
        for (index, word) in self.function_data.iter().enumerate() {
            let at = 4 + index * 4;
            bytes[at..at + 4].copy_from_slice(&word.to_be_bytes());
        }
        bytes[16] = self.area_code;
        bytes[17] = self.connector_direction;
        bytes[18..48].copy_from_slice(&self.product_name);
        bytes[48..108].copy_from_slice(&self.licence);
        bytes[108..110].copy_from_slice(&self.standby_current.to_le_bytes());
        bytes[110..112].copy_from_slice(&self.maximum_current.to_le_bytes());
        let mut words = [0u32; DEVICE_INFO_WORDS];
        for (word, chunk) in words.iter_mut().zip(bytes.chunks_exact(4)) {
            *word = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        words
    }
}

/// Pads `text` with spaces into a fixed-width identification field. Text
/// longer than the field is cut.
#[must_use]
pub fn padded<const N: usize>(text: &[u8]) -> [u8; N] {
    let mut field = [b' '; N];
    let length = text.len().min(N);
    field[..length].copy_from_slice(&text[..length]);
    field
}
