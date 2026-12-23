// SPDX-License-Identifier: MPL-2.0
//! Cartridge ROM1 and Jerry GPIO0/1 adapter. See [the cartridge and Microwire
//! specification](../../../top-cart/src/microwire.rs) for headers and pins.
//!
//! Retail media map relative to ROM1. The default profile repeats exact 1,
//! 2 and 4 MiB images by size and otherwise leaves the tail undriven. The
//! physical decode of trimmed images is open (U-2808). Profile exceptions
//! are keyed by normalized SHA-1 and require cited evidence (U-2874).
//! The documented Atari 128-byte PCB profile is the fallback. The board
//! documentation also lists 2 KiB parts, without binding them to dump hashes.
//! [Atari Jaguar Developer Reference, EEPROM types](https://asterick.github.io/jag-docs/architecture/cartridges.html#eeprom-types-game-saves).
//! The board samples DO in the joystick word and schedules busy completion
//! on the shared device deadline. The cartridge adapter never decides boot
//! acceptance. A reported red startup screen has a retail firmware diagnostic
//! (U-2807 covers the revision-specific signatures for automatic detection).

use sha1::{Digest, Sha1};
use top_cart::microwire::{Continuation, Eeprom, Part, Timing};
use top_state::MemId;
use top_time::JagTimebase;

use super::{
    Jag, SaveImage, SaveKind,
    bus::Beat,
    device::Device,
    firmware::{Console, Image},
    machine::JagBootError,
};
use crate::System;

pub(super) const CHUNK: ([u8; 4], [u8; 4]) = (*b"JCRT", [6, 0, 0, 0]);
pub(super) const VERSION: u16 = 1;
pub(super) const EEPROM: MemId = MemId {
    path: CHUNK.1,
    key: 16,
};

const MIB: usize = 0x10_0000;
const MAX_LEN: usize = 0x5f_ff00;
const MARKER: [u8; 4] = [4; 4];

/// Explicit retail load semantics. Both formats map the normalized bytes at
/// ROM1 (normally `$800000`) and boot through the selected console firmware.
/// Raw explicitly selects a retail ROM even if a filename's extension would
/// select another class in automatic development-media classification.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CartridgeFormat {
    #[default]
    Raw,
    J64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CartridgeProfile {
    pub rom_bytes: usize,
    pub eeprom: Option<Part>,
}

const DEFAULT_EEPROM: Part = Part::C46;

const PROFILES: [([u8; 20], CartridgeProfile); 0] = [];

fn profile(sha1: [u8; 20], rom_bytes: usize) -> CartridgeProfile {
    PROFILES
        .iter()
        .find_map(|(hash, profile)| (*hash == sha1).then_some(*profile))
        .unwrap_or(CartridgeProfile {
            rom_bytes,
            eeprom: Some(DEFAULT_EEPROM),
        })
}

/// Resolved retail cartridge. The container declaration is excluded from
/// media identity because both formats expose the same guest bytes.
#[derive(Clone)]
pub struct Cartridge {
    pub(super) image: Image,
    sha1: [u8; 20],
    profile: CartridgeProfile,
}

impl Cartridge {
    /// Bytes exposed on ROM1 after removing a recognized copier header.
    #[must_use]
    pub fn normalized_bytes(bytes: &[u8]) -> &[u8] {
        if bytes.len() % MIB != 0 && bytes.get(0x600..0x604) == Some(&MARKER) {
            let payload = &bytes[512..];
            if payload.len() % MIB == 0
                || (payload.len() < MIB && bytes.get(0x400..0x404) != Some(&MARKER))
            {
                return payload;
            }
        }
        bytes
    }

    /// Resolve a declared retail image, removing a recognized copier header.
    ///
    /// # Errors
    /// The normalized image is empty or larger than the unbanked window.
    pub fn parse(bytes: &[u8], format: CartridgeFormat) -> Result<Self, JagBootError> {
        let bytes = match format {
            CartridgeFormat::Raw | CartridgeFormat::J64 => Self::normalized_bytes(bytes),
        };
        if bytes.is_empty() || bytes.len() > MAX_LEN {
            return Err(JagBootError::CartridgeLength(bytes.len()));
        }
        let sha1: [u8; 20] = Sha1::digest(bytes).into();
        Ok(Self {
            image: Image::new(bytes),
            sha1,
            profile: profile(sha1, bytes.len()),
        })
    }

    /// Fit an upload `offset` bytes into the window, with `$FF` below it. The
    /// profile table is keyed by the uploaded bytes, because the filler is not
    /// part of any dump. The caller has checked the range.
    pub(super) fn fitted(offset: usize, upload: &[u8]) -> Self {
        let mut bytes = alloc::vec![0xff; offset];
        bytes.extend_from_slice(upload);
        let sha1 = Sha1::digest(&bytes).into();
        Self {
            profile: profile(Sha1::digest(upload).into(), bytes.len()),
            image: Image::new(&bytes),
            sha1,
        }
    }

    /// The ROM1 payload after copier header normalization.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.image.bytes
    }

    #[must_use]
    pub const fn sha1(&self) -> [u8; 20] {
        self.sha1
    }

    #[must_use]
    pub const fn profile(&self) -> CartridgeProfile {
        self.profile
    }

    #[must_use]
    pub fn entry(&self) -> Option<u32> {
        let bytes = self.image.bytes.get(0x404..0x408)?;
        Some(u32::from_be_bytes(bytes.try_into().ok()?))
    }
}

impl System<Jag> {
    /// Explain an observed red screen following the logo in a retail
    /// cartridge boot. The caller supplies the observation because that
    /// symptom alone cannot identify a firmware branch or damaged byte.
    #[must_use]
    pub fn jag_red_boot_screen_diagnostic(&self) -> Option<&'static str> {
        let machine = &self.machine.sys;
        (machine.board.cart.cartridge.is_some()
            && matches!(machine.params.console, Console::SeriesK | Console::ModelM))
        .then_some("The Jaguar boot ROM may have rejected the cartridge startup block. A recognized ROM or J64 file can still fail the console's cartridge check.")
    }
}

pub(super) struct Cart {
    cartridge: Option<Cartridge>,
    pub eeprom: Option<Eeprom>,
}

impl Cart {
    pub fn new(cartridge: Option<Cartridge>, grid: JagTimebase, has_memory_track: bool) -> Self {
        let eeprom = cartridge
            .as_ref()
            .filter(|_| !has_memory_track)
            .and_then(|cart| cart.profile.eeprom)
            .map(|part| {
                Eeprom::new(
                    part,
                    Timing::from_ticks_per_second(grid.ticks_per_second()),
                    EEPROM,
                )
            });
        Self { cartridge, eeprom }
    }

    pub fn continuation(&self) -> Continuation {
        self.eeprom
            .as_ref()
            .map_or_else(Continuation::default, Eeprom::continuation)
    }

    pub fn data_out(&self) -> bool {
        self.eeprom.as_ref().is_none_or(Eeprom::data_out)
    }

    pub fn read(&self, beat: Beat, base: u32) -> u64 {
        let Some(cart) = &self.cartridge else {
            return super::board::read_image(None, beat, base);
        };
        let size = cart.profile.rom_bytes;
        if !matches!(size, MIB | 0x20_0000 | 0x40_0000) {
            return super::board::read_image(Some(&cart.image), beat, base);
        }
        let offset = beat.addr.wrapping_sub(base) as usize;
        (0..usize::from(beat.len)).fold(0, |value, i| {
            let index = (offset + i) & (size - 1);
            (value << 8) | u64::from(cart.image.bytes.get(index).copied().unwrap_or(0xff))
        })
    }
}

impl Device for Cart {
    fn reset(&mut self) {
        if let Some(eeprom) = &mut self.eeprom {
            eeprom.select();
        }
    }

    fn save_image(&self, kind: SaveKind) -> Option<SaveImage<'_>> {
        let eeprom = self
            .eeprom
            .as_ref()
            .filter(|_| kind == SaveKind::Cartridge)?;
        Some(SaveImage {
            generation: eeprom.continuation().generation,
            bytes: eeprom.memory.bytes(),
        })
    }

    fn seed_save(&mut self, kind: SaveKind, bytes: &[u8]) -> bool {
        self.eeprom.as_mut().is_some_and(|eeprom| {
            kind == SaveKind::Cartridge
                && bytes.len() == eeprom.memory.len()
                && eeprom.memory.write(0, bytes)
        })
    }

    fn mmio(&mut self, beat: Beat, write: bool, at: u64) -> Option<u64> {
        let eeprom = self.eeprom.as_mut()?;
        let (data, mask) = beat.word();
        if mask & 1 != 0 {
            match beat.addr & 0x00ff_fffe {
                0xf1_4800 => eeprom.clock(write && data & 1 != 0, at),
                0xf1_5000 => eeprom.select(),
                _ => {}
            }
        }
        None
    }

    fn deadline(&self) -> Option<u64> {
        self.eeprom.as_ref().and_then(Eeprom::deadline)
    }

    fn host_cut(&mut self, at: u64) {
        if let Some(eeprom) = &mut self.eeprom {
            eeprom.advance(at);
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;

    #[test]
    fn normalized_container_identity_and_admission() {
        let mut wrapped = vec![0; MIB + 512];
        wrapped[0x600..0x604].copy_from_slice(&MARKER);
        wrapped[0x604..0x608].copy_from_slice(&0x80_2000_u32.to_be_bytes());
        let raw = Cartridge::parse(&wrapped[512..], CartridgeFormat::Raw).unwrap();
        let j64 = Cartridge::parse(&wrapped, CartridgeFormat::J64).unwrap();
        assert_eq!(raw.sha1(), j64.sha1());
        assert_eq!(raw.image.medium.hash, j64.image.medium.hash);
        assert_eq!(j64.entry(), Some(0x80_2000));
        assert_eq!(
            j64.profile(),
            CartridgeProfile {
                rom_bytes: MIB,
                eeprom: Some(Part::C46)
            }
        );

        wrapped.resize(0x900, 0);
        wrapped[0x400..0x404].copy_from_slice(&MARKER);
        assert_eq!(Cartridge::normalized_bytes(&wrapped).len(), 0x900); // ambiguous, retain both markers
        wrapped[0x400] = 0;
        assert_eq!(Cartridge::normalized_bytes(&wrapped).len(), 0x700);

        assert!(Cartridge::parse(&[], CartridgeFormat::J64).is_err());
        let oversize = vec![0xff; MAX_LEN + 1];
        assert!(Cartridge::parse(&oversize[..MAX_LEN], CartridgeFormat::J64).is_ok());
        assert!(Cartridge::parse(&oversize, CartridgeFormat::Raw).is_err());
    }
}
