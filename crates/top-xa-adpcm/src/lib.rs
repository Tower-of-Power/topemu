// SPDX-License-Identifier: MPL-2.0
//! # CD-ROM XA ADPCM audio (levels A, B and C)
//!
//! ## Used in
//!
//! Every system that plays CD-ROM XA audio sectors: CD-i players and the
//! `PlayStation` among them. The crate has no knowledge of any of them: it
//! takes one 128-byte sound group and returns samples. Used by `top-cdic`,
//! `top-machine-cdi` and `top-psx-cdc`.
//!
//! ## Overview
//!
//! An audio sector is a Mode 2 Form 2 sector whose 2324 user bytes hold 18
//! sound groups of 128 bytes and 20 zero bytes. A sound group holds sound
//! parameters and sound data for 4 or 8 sound units of 28 samples each. The
//! decoder scales each sample by its unit's range and adds a prediction from
//! the two previous output samples. Official \[1] IV.3 and IV.5.
//!
//! | Level | Sample rate | Bits per sample | Sound units per group |
//! |---|---|---|---|
//! | A | 37 800 Hz | 8 | 4 |
//! | B | 37 800 Hz | 4 | 8 |
//! | C | 18 900 Hz | 4 | 8 |
//!
//! ## Format map
//!
//! Coding information byte of the subheader (\[1] IV.3.2.4):
//!
//! | Bits | Field | Values |
//! |---|---|---|
//! | 7 | reserved | 0 |
//! | 6 | emphasis | 0 off, 1 on |
//! | 5–4 | bits per sample | `00` 4 bits, `01` 8 bits |
//! | 3–2 | sample rate | `00` 37.8 kHz, `01` 18.9 kHz |
//! | 1–0 | channels | `00` mono, `01` stereo |
//!
//! Sound group, bytes 0–15, sound parameters (\[1] IV.3.4–IV.3.6). A
//! parameter byte is `16 * filter + range`.
//!
//! | Sample width | Byte `i` belongs to sound unit |
//! |---|---|
//! | 8 bits | `i mod 4`: each of the 4 parameters appears four times |
//! | 4 bits | bytes 0–3 and 4–7: units 0–3; bytes 8–11 and 12–15: units 4–7 |
//!
//! Sound group, bytes 16–127, sound data for sample `k` = 0..27:
//!
//! | Sample width | Location of unit `j`, sample `k` |
//! |---|---|
//! | 8 bits | byte `16 + j + 4k` |
//! | 4 bits | byte `16 + j/2 + 4k`: low nibble for even `j`, high nibble for odd `j` |
//!
//! ## Behaviour and quirks
//!
//! 1. **Scaling.** An 8-bit sample is multiplied by `2^(8 - range)`, a 4-bit
//!    sample by `2^(12 - range)`. Valid ranges are 0–8 for 8-bit samples and
//!    0–12 for 4-bit samples. Official \[1] IV.5.3, Fig. IV.16.
//! 2. **Prediction.** Filters 0–3 have (K0, K1) = (0, 0), (0.9375, 0),
//!    (1.796875, −0.8125), (1.53125, −0.859375). Official \[1] Fig. IV.15.
//!    The text does not write the sum: `out = scaled + K0 * out[-1] + K1 *
//!    out[-2]` is read from the block diagram (Fig. IV.18). Inferred.
//! 3. **Limiting.** The output is 16-bit two's complement and is clipped on
//!    overflow. Official \[1] IV.5.3.
//! 4. **Arithmetic precision.** The coefficients are exact in 1/64 units
//!    (60, 115, −52, 98, −55). The specification does not say how the sum of
//!    the two products is rounded or which value is fed back. This crate
//!    adds one half before it drops the fraction and feeds back the clipped
//!    output, as \[2] and \[3] do ([U-4644]). \[3] does not say how it rounds
//!    a negative sum; this crate rounds halves upwards, as \[2] does.
//! 5. **Channels.** In stereo the even sound units are left and the odd ones
//!    right. In mono the units follow one another. Official \[1] IV.3.5,
//!    IV.3.6.
//! 6. **Parameter copies.** Each parameter is stored two or four times. This
//!    crate reads the second copy, bytes 4–7 and 12–15, as both \[2] and \[3]
//!    do. The specification does not say which one to use ([U-4644]).
//! 7. **Parameters outside the specification.** Filter bits 7–6 are ignored.
//!    Ranges 9–12 with 8-bit samples shift the low bits out. \[2] and \[3]
//!    agree on both. They differ on ranges 13–15: \[2] treats them as 12 and
//!    \[3] as 9. The caller chooses with [`ReservedRange`].
//! 8. **Emphasis.** The flag is exposed; the de-emphasis filter belongs to
//!    the audio output stage and is not modelled here.
//! 9. **Output rate.** [`resample`] converts to 44 100 Hz with exact ratios.
//!
//! The decoder is checked for every filter and range against vectors that
//! `tools/xa_adpcm_vectors.py` computes from the published equations, with the
//! rounding of quirk 4.
//!
//! ## Known unknowns
//!
//! - [U-4644]: rounding, feedback value, differing copies, reserved ranges
//!   and the rate conversion filter, as measured on hardware.
//!
//! ## References
//!
//! - \[1] *CD-i Full Functional Specification* (Green Book), chapter IV.
//!   <https://icdia.co.uk/docs/GRNBK/BY_NUMBER/chap4>
//! - \[2] MAME, `src/mame/philips/cdicdic.cpp:271-282` at commit
//!   `6d6de13e5f388ada44a7a1aa39e3ea1d6876563a`. Behaviour read; no code
//!   taken.
//! - \[3] psx-spx, *CDROM Format*, XA-ADPCM sections.
//!   <https://psx-spx.consoledev.net/cdromformat/>
//!
//! [U-4644]: ../../../docs/unknowns/U-4644-cdi-adpcm-arithmetic.md

#![no_std]
#![forbid(unsafe_code)]

pub mod resample;

#[cfg(test)]
mod resample_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod vectors;

use top_state::pod_struct;

/// Sound groups in one audio sector.
pub const SOUND_GROUPS: usize = 18;
/// Bytes of one sound group, of its parameters and of its data.
pub const GROUP_BYTES: usize = 128;
pub const PARAMETER_BYTES: usize = 16;
pub const DATA_BYTES: usize = 112;
/// Samples of one sound unit in one sound group.
pub const SAMPLES_PER_UNIT: usize = 28;
/// Audio bytes and zero padding in the 2324-byte user area.
pub const AUDIO_BYTES: usize = SOUND_GROUPS * GROUP_BYTES;
pub const PADDING_BYTES: usize = 20;

/// Sample rates in hertz.
pub const RATE_HIGH_HZ: u32 = 37_800;
pub const RATE_LOW_HZ: u32 = 18_900;

/// Predictor coefficients (K0, K1) in units of 1/64, by filter number.
pub const FILTERS: [(i32, i32); 4] = [(0, 0), (60, 0), (115, -52), (98, -55)];
/// Denominator of [`FILTERS`].
pub const FILTER_SCALE: i32 = 64;

/// Bits per coded sample.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Width {
    Four,
    Eight,
}

impl Width {
    /// Sound units per sound group.
    #[must_use]
    pub const fn units(self) -> usize {
        match self {
            Self::Four => 8,
            Self::Eight => 4,
        }
    }

    /// Highest valid range (quirk 1); also the exponent base of the scale.
    #[must_use]
    pub const fn max_range(self) -> u8 {
        match self {
            Self::Four => 12,
            Self::Eight => 8,
        }
    }
}

/// The audio fields of a coding information byte.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Coding {
    pub width: Width,
    /// True for 18.9 kHz, false for 37.8 kHz.
    pub low_rate: bool,
    pub stereo: bool,
    pub emphasis: bool,
}

impl Coding {
    /// Decodes a coding information byte. `None` for a reserved value in any
    /// field.
    #[must_use]
    pub const fn from_byte(byte: u8) -> Option<Self> {
        if byte & 0x80 != 0 {
            return None;
        }
        let width = match (byte >> 4) & 3 {
            0 => Width::Four,
            1 => Width::Eight,
            _ => return None,
        };
        let low_rate = match (byte >> 2) & 3 {
            0 => false,
            1 => true,
            _ => return None,
        };
        let stereo = match byte & 3 {
            0 => false,
            1 => true,
            _ => return None,
        };
        Some(Self {
            width,
            low_rate,
            stereo,
            emphasis: byte & 0x40 != 0,
        })
    }

    /// Sample rate in hertz.
    #[must_use]
    pub const fn rate_hz(self) -> u32 {
        if self.low_rate {
            RATE_LOW_HZ
        } else {
            RATE_HIGH_HZ
        }
    }
}

/// The range that values 13–15 act as (quirk 7).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReservedRange {
    Nine,
    Twelve,
}

/// One sound parameter: filter and range of a sound unit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Parameter {
    /// 0–3.
    pub filter: u8,
    /// 0–12.
    pub range: u8,
}

impl Parameter {
    /// Splits a parameter byte. Every byte has a meaning (quirk 7).
    #[must_use]
    pub const fn from_byte(byte: u8, reserved: ReservedRange) -> Self {
        let range = match (byte & 0xf, reserved) {
            (13.., ReservedRange::Nine) => 9,
            (13.., ReservedRange::Twelve) => 12,
            (range, _) => range,
        };
        Self {
            filter: (byte >> 4) & 3,
            range,
        }
    }
}

/// Index of the parameter byte of `unit` that is read (quirk 6).
#[must_use]
pub const fn parameter_index(width: Width, unit: usize) -> usize {
    match width {
        Width::Eight => 4 + unit % 4,
        Width::Four => {
            let unit = unit % 8;
            if unit < 4 { unit + 4 } else { unit + 8 }
        }
    }
}

/// The coded sample `k` (0..28) of `unit`, sign-extended.
#[must_use]
pub fn coded_sample(group: &[u8; GROUP_BYTES], width: Width, unit: usize, k: usize) -> i32 {
    let k = k % SAMPLES_PER_UNIT;
    match width {
        Width::Eight => {
            let byte = group[PARAMETER_BYTES + unit % 4 + 4 * k];
            i32::from(i8::from_ne_bytes([byte]))
        }
        Width::Four => {
            let unit = unit % 8;
            let byte = group[PARAMETER_BYTES + unit / 2 + 4 * k];
            let nibble = if unit % 2 == 0 { byte & 0xf } else { byte >> 4 };
            let value = i32::from(nibble);
            if value >= 8 { value - 16 } else { value }
        }
    }
}

/// The two previous output samples of one channel, newest first.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Predictor {
    previous: [i16; 2],
}

pod_struct!(Predictor {
    1 => previous: [i16; 2],
});

impl Default for Predictor {
    fn default() -> Self {
        Self::RESET
    }
}

impl Predictor {
    /// Silence before the first sample.
    pub const RESET: Self = Self { previous: [0; 2] };

    /// Decodes one coded sample (quirks 1–4).
    pub fn step(&mut self, coded: i32, parameter: Parameter, width: Width) -> i16 {
        let scaled = (coded << width.max_range()) >> parameter.range.min(12);
        let (k0, k1) = FILTERS[usize::from(parameter.filter & 3)];
        let [newest, older] = self.previous;
        let products = k0 * i32::from(newest) + k1 * i32::from(older);
        let predicted = (products + FILTER_SCALE / 2).div_euclid(FILTER_SCALE);
        let limited = (scaled + predicted).clamp(i32::from(i16::MIN), i32::from(i16::MAX));
        let output = i16::try_from(limited).unwrap_or_default();
        self.previous = [output, newest];
        output
    }
}

/// Decodes the 28 samples of one sound unit of a sound group.
///
/// The caller orders the units: in stereo even units are left and odd units
/// right, each channel with its own predictor; in mono all units use one
/// predictor in unit order (quirk 5).
pub fn decode_unit(
    group: &[u8; GROUP_BYTES],
    width: Width,
    unit: usize,
    reserved: ReservedRange,
    predictor: &mut Predictor,
) -> [i16; SAMPLES_PER_UNIT] {
    let parameter = Parameter::from_byte(group[parameter_index(width, unit)], reserved);
    let mut output = [0; SAMPLES_PER_UNIT];
    for (k, sample) in output.iter_mut().enumerate() {
        *sample = predictor.step(coded_sample(group, width, unit, k), parameter, width);
    }
    output
}
