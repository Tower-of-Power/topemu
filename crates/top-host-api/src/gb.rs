// SPDX-License-Identifier: MPL-2.0
//! Checked payloads of the Game Boy peripheral events (issue #4417).
//!
//! A value of these types is always one that the peripheral can take, so the
//! wire decoder and a live sender refuse the same payloads. What the payloads
//! mean is specified in `top-core`, in `gb/barcode.rs` and `gb/cart/sonar.rs`.

use alloc::boxed::Box;

/// The digits of one card swiped through a Barcode Boy, as printed.
///
/// The reader sends 13 digits for every card. The check digit may be wrong:
/// what the reader does with such a card is not known, so it is data here.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BarcodeDigits([u8; Self::LEN]);

impl BarcodeDigits {
    pub const LEN: usize = 13;

    /// `None` unless `digits` is exactly 13 ASCII digits.
    #[must_use]
    pub fn new(digits: &[u8]) -> Option<Self> {
        let digits: [u8; Self::LEN] = digits.try_into().ok()?;
        digits
            .iter()
            .all(u8::is_ascii_digit)
            .then_some(Self(digits))
    }

    /// The digits in ASCII.
    #[must_use]
    pub const fn ascii(&self) -> &[u8; Self::LEN] {
        &self.0
    }
}

/// What a Pocket Sonar hears after each ping, one byte for each read of the
/// sample port. No samples clear the profile.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SonarSamples(Box<[u8]>);

impl SonarSamples {
    /// The guest reads about 200 samples for one strip of its picture at every
    /// range setting (`gb/cart/sonar.rs`, quirk 4). 256 is the size of the
    /// profile in the emulated cartridge, which holds a whole strip. It is not
    /// a measured limit of the device.
    pub const MAX: usize = 256;

    /// `None` for more than [`Self::MAX`] samples.
    #[must_use]
    pub fn new(samples: &[u8]) -> Option<Self> {
        (samples.len() <= Self::MAX).then(|| Self(samples.into()))
    }

    #[must_use]
    pub const fn as_slice(&self) -> &[u8] {
        &self.0
    }
}
