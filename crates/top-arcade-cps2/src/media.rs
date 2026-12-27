// SPDX-License-Identifier: MPL-2.0
//! Assembled regions. See docs/research/cps2/README.md:40-59,465-505.
//! Only the first third of the DL-1425 member is addressable, but all of
//! it participates in validation and identity. The cabinet never infers
//! the execution profile from the presence or absence of another region.

use alloc::boxed::Box;
use sha1::{Digest, Sha1};
use top_dsp16::Program;

pub const DEVICE_LEN: usize = 0x6000;
pub const DEVICE_SHA1: [u8; 20] = [
    0x55, 0x5f, 0x50, 0xfe, 0x5c, 0xdf, 0x12, 0x76, 0x19, 0xda, 0x7d, 0x85, 0x4c, 0x03, 0xf4, 0xa2,
    0x44, 0xa0, 0xc5, 0x01,
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Profile {
    /// Project-authored cabinet and DSP programs. Never a media fallback.
    Synthetic = 1,
    /// Explicitly unprotected board with the verified original sound device.
    Unprotected,
    Protected,
    /// Already-plain program with a second decode of the OBJ outputs.
    Phoenix,
}

impl Profile {
    /// Whether the board implements this program bus. Media validation is
    /// separate. Every non-synthetic cabinet requires the original DSP.
    #[must_use]
    pub const fn supported(self) -> bool {
        matches!(self, Self::Synthetic | Self::Unprotected | Self::Phoenix)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RegionError {
    UnsupportedProfile(Profile),
    Program,
    Graphics,
    Audio,
    Samples,
    DeviceLength,
    DeviceSignature,
}

pub struct Regions {
    pub program: Box<[u8]>,
    pub graphics: Box<[u8]>,
    pub audio: Box<[u8]>,
    pub samples: Box<[u8]>,
    pub device: Box<[u8]>,
}

pub(super) struct Media {
    pub program: Box<[u8]>,
    pub graphics: Box<[u8]>,
    pub audio: Box<[u8]>,
    pub samples: Box<[u8]>,
    pub dsp: Box<Program>,
}

impl Regions {
    pub(super) fn prepare(self, profile: Profile) -> Result<(Media, [u64; 5]), RegionError> {
        if !profile.supported() {
            return Err(RegionError::UnsupportedProfile(profile));
        }
        if !(0x100..=0x40_0000).contains(&self.program.len()) || self.program.len() & 1 != 0 {
            return Err(RegionError::Program);
        }
        if self.graphics.is_empty() || self.graphics.len() % 0x20_0000 != 0 {
            return Err(RegionError::Graphics);
        }
        if self.audio.len() != 0x5_0000 {
            return Err(RegionError::Audio);
        }
        if self.samples.is_empty() {
            return Err(RegionError::Samples);
        }
        if self.device.len() != DEVICE_LEN {
            return Err(RegionError::DeviceLength);
        }
        if profile != Profile::Synthetic && Sha1::digest(&self.device)[..] != DEVICE_SHA1 {
            return Err(RegionError::DeviceSignature);
        }
        let hashes = [
            &self.program,
            &self.graphics,
            &self.audio,
            &self.samples,
            &self.device,
        ]
        .map(|bytes| top_state::xxh64(0, bytes));
        let mut dsp = Box::new([0; 4096]);
        for (slot, word) in dsp.iter_mut().zip(self.device.chunks_exact(2)) {
            *slot = u16::from_le_bytes([word[0], word[1]]);
        }
        let media = Media {
            program: self.program,
            graphics: self.graphics,
            audio: self.audio,
            samples: self.samples,
            dsp,
        };
        Ok((media, hashes))
    }
}
