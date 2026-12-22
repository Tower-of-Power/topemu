// SPDX-License-Identifier: MPL-2.0
//! Console boot ROM. Its window and behaviour are specified in
//! `top-core/src/a7800/board.rs`.

use alloc::boxed::Box;

use sha1::{Digest, Sha1};
use top_time::A7800TimingProfile;

use crate::launch::{BiosRole, PowerOnError};

/// A qualified boot ROM, visible at the top of the address space.
pub struct Bios(Box<[u8]>);

impl Bios {
    pub fn resolve(region: A7800TimingProfile, candidates: &[&[u8]]) -> Result<Self, PowerOnError> {
        let role = BiosRole::for_region(region);
        let mut matching = candidates.iter().copied().filter(|bytes| {
            bytes.len() == role.image_len() && Sha1::digest(bytes)[..] == role.sha1()
        });
        let Some(bytes) = matching.next() else {
            return Err(if candidates.is_empty() {
                PowerOnError::BiosMissing(role)
            } else {
                PowerOnError::BiosWrong(role)
            });
        };
        if matching.next().is_some() {
            return Err(PowerOnError::BiosAmbiguous(role));
        }
        Ok(Self(Box::from(bytes)))
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn read(&self, address: u16) -> u8 {
        let start = 0x1_0000 - self.0.len();
        usize::from(address)
            .checked_sub(start)
            .and_then(|offset| self.0.get(offset).copied())
            .unwrap_or(0xff)
    }

    /// Project-authored firmware for fixtures, without the catalogue check.
    pub fn synthetic(bytes: &[u8]) -> Self {
        Self(Box::from(bytes))
    }
}
