// SPDX-License-Identifier: MPL-2.0
//! Assembled regions. See docs/research/cps2/README.md:40-59,465-505.
//! Only the first third of the DL-1425 member is addressable, but all of
//! it participates in validation and identity. The cabinet never infers
//! the execution profile from the presence or absence of another region.
//! A protected program keeps its deciphered words next to the sockets. See
//! the cipher module.

use crate::cipher::{self, KEY_LEN, Security};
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
    /// Encrypted sockets and the configuration that opens them.
    Protected,
    /// Already-plain program with a second decode of the OBJ outputs.
    Phoenix,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RegionError {
    Program,
    /// Not a 20-byte configuration, or an erased one on a protected board.
    Key,
    Graphics,
    Audio,
    Samples,
    DeviceLength,
    DeviceSignature,
}

pub struct Regions {
    pub program: Box<[u8]>,
    /// Battery-backed configuration. Only the protected profile reads it.
    pub key: Box<[u8]>,
    pub graphics: Box<[u8]>,
    pub audio: Box<[u8]>,
    pub samples: Box<[u8]>,
    pub device: Box<[u8]>,
}

pub(super) struct Media {
    pub program: Box<[u8]>,
    /// Program space from address zero. Empty when nothing is encrypted.
    pub plain: Box<[u8]>,
    pub graphics: Box<[u8]>,
    pub audio: Box<[u8]>,
    pub samples: Box<[u8]>,
    pub dsp: Box<Program>,
}

/// Decipher the sockets. The same ones with another configuration are another
/// program, so the identity covers both.
pub(super) fn open(
    program: &[u8],
    key: &[u8],
    identity: &mut u64,
) -> Result<Box<[u8]>, RegionError> {
    let image: &[u8; KEY_LEN] = key.try_into().map_err(|_| RegionError::Key)?;
    let security = Security::decode(image).ok_or(RegionError::Key)?;
    *identity = top_state::xxh64(*identity, image);
    Ok(cipher::decipher(program, security))
}

impl Regions {
    pub(super) fn prepare(self, profile: Profile) -> Result<(Media, [u64; 5]), RegionError> {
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
        let mut hashes = [
            &self.program,
            &self.graphics,
            &self.audio,
            &self.samples,
            &self.device,
        ]
        .map(|bytes| top_state::xxh64(0, bytes));
        let plain = if profile == Profile::Protected {
            open(&self.program, &self.key, &mut hashes[0])?
        } else {
            Box::default()
        };
        let mut dsp = Box::new([0; 4096]);
        for (slot, word) in dsp.iter_mut().zip(self.device.chunks_exact(2)) {
            *slot = u16::from_le_bytes([word[0], word[1]]);
        }
        let media = Media {
            program: self.program,
            plain,
            graphics: self.graphics,
            audio: self.audio,
            samples: self.samples,
            dsp,
        };
        Ok((media, hashes))
    }
}
