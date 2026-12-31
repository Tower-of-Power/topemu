// SPDX-License-Identifier: MPL-2.0
//! Sega `NetDIMM` 4.01 `CompactFlash` option, ATA PIO
//!
//! # Used in
//! NAOMI and NAOMI 2 with the CF drive replacement \[1]\[2].
//!
//! # Overview
//! The option uses the FLEX command and control windows with an independent
//! ATA target. Local bus strobes clock 16-bit words. A supplied identity
//! sector carries the real model fields for firmware to inspect. Completed
//! writes enter a sparse overlay on immutable sectors.
//!
//! # Register / port map
//! ```text
//! Command +00 data (word), +04 error/features, +08 sector count
//!         +0c/+10/+14 LBA low/mid/high, +18 device with LBA bits 27:24
//!         +1c status/command (20 read, 30 write, ec identify)
//! Control +18 alternate status/device control (nIEN:1 SRST:2)
//! Status  DRDY:6 DRQ:3 ERR:0    Error IDNF:4 ABRT:2
//! ```
//!
//! # Behaviour and quirks
//! 1. Require the reviewed 4.01 image and option FPGA at board assembly.
//!    The vendor check belongs to firmware (single-source \[2]).
//! 2. LBA28 count zero means 256 sectors. Reject a crossing before
//!    starting PIO. Status acknowledges IRQ, alternate status leaves it
//!    pending. Reset discards a partial sector \[3]\[4].
//! 3. The diagnostic profile exposes DRQ at the command or sector boundary.
//!    No drive motion, packet interpretation or GD attachment is involved.
//!
//! # Known unknowns
//! - U-5851 bus timing.
//! - U-5854 CF option configuration, command subset and IRQ timing.
//!
//! # References
//! - \[1] `docs/research/naomi/README.md:347-361,377-390`,
//!   `docs/research/naomi/plan.md:108,426-430`.
//! - \[2] MAME contributors, `163c0f30944484b8689670514e2d4e06ffbf1f40`,
//!   `src/mame/sega/naomigd.cpp:380-449,1092,1109-1122` (single-source).
//! - \[3] T13 ATA/ATAPI-6, task file registers, PIO data protocols,
//!   IDENTIFY DEVICE, READ SECTORS and WRITE SECTORS (standard comparison).
//! - \[4] Linux v6.12, `include/linux/ata.h:28-56,164-202,215-238,564`.

use super::Error;
use alloc::{boxed::Box, collections::BTreeMap, sync::Arc};
use sha2::{Digest, Sha256};

pub type Sector = [u8; 512];

/// Read-only attachment. The card's IDENTIFY data is part of its identity.
pub struct Image {
    bytes: Arc<[u8]>,
    identify: Sector,
    sectors: u32,
    digest: [u8; 32],
}

impl Image {
    /// # Errors
    /// Requires whole sectors and a matching LBA28 capacity in words 60-61.
    pub fn new(bytes: Arc<[u8]>, identify: &Sector) -> Result<Self, Error> {
        let sectors = u32::from_le_bytes([120, 121, 122, 123].map(|i| identify[i]));
        if !(1..=0x1000_0000).contains(&sectors)
            || identify[99] & 0x02 == 0
            || (sectors as usize).checked_mul(512) != Some(bytes.len())
        {
            return Err(Error::Density);
        }
        let digest = Sha256::new()
            .chain_update(identify)
            .chain_update(&bytes)
            .finalize()
            .into();
        Ok(Self {
            bytes,
            identify: *identify,
            sectors,
            digest,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Pio {
    #[default]
    Idle,
    Identify,
    Read,
    Write(Box<Sector>),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Ata {
    digest: [u8; 32],
    overlay: BTreeMap<u32, Arc<Sector>>,
    device: u8,
    lba: u32,
    count: u8,
    offset: usize,
    pio: Pio,
    control: u8,
    error: u8,
    pending: bool,
}

impl Ata {
    pub fn new(image: &Image) -> Self {
        Self {
            digest: image.digest,
            ..Self::default()
        }
    }

    fn remaining(&self) -> u32 {
        if self.count == 0 {
            256
        } else {
            u32::from(self.count)
        }
    }

    fn in_range(&self, image: &Image) -> bool {
        self.device & 0x50 == 0x40
            && self
                .lba
                .checked_add(self.remaining())
                .is_some_and(|end| end <= image.sectors)
    }

    pub fn valid(&self, image: &Image) -> bool {
        self.digest == image.digest
            && self.overlay.keys().all(|&lba| lba < image.sectors)
            && self.lba <= 0x0fff_ffff
            && self.device.trailing_zeros() >= 4
            && self.control & !0x06 == 0
            && matches!(self.error, 0 | 0x04 | 0x10)
            && self.offset < 512
            && self.offset % 2 == 0
            && match self.pio {
                Pio::Idle => {
                    self.offset == 0
                        && (self.control & 0x04 == 0 || !self.pending && self.error == 0)
                }
                _ if self.error != 0 || self.control & 0x04 != 0 => false,
                Pio::Identify => self.device & 0x10 == 0,
                Pio::Read | Pio::Write(_) => self.in_range(image),
            }
    }

    pub fn interrupt(&self) -> bool {
        self.pending && self.control & 0x02 == 0
    }

    fn status(&self) -> u8 {
        if self.control & 0x04 != 0 {
            return 0x80;
        }
        0x40 | (u8::from(self.pio != Pio::Idle) << 3) | u8::from(self.error != 0)
    }

    fn command(&mut self, opcode: u8, image: &Image) {
        self.error = 0;
        self.pio = match opcode {
            0xec if self.device & 0x10 == 0 => Pio::Identify,
            0x20 | 0x30 if !self.in_range(image) => {
                self.error = 0x10;
                Pio::Idle
            }
            0x20 => Pio::Read,
            0x30 => Pio::Write(Box::new([0; 512])),
            _ => {
                self.error = 0x04;
                Pio::Idle
            }
        };
        self.pending = !matches!(self.pio, Pio::Write(_));
    }

    fn data(&mut self, image: &Image, write: Option<u32>) -> Result<u32, Error> {
        let at = self.offset;
        let result = match (&mut self.pio, write) {
            (Pio::Identify, None) => [image.identify[at], image.identify[at + 1]],
            (Pio::Read, None) => {
                let start = self.lba as usize * 512;
                let sector = self
                    .overlay
                    .get(&self.lba)
                    .map_or(&image.bytes[start..start + 512], |s| &s[..]);
                [sector[at], sector[at + 1]]
            }
            (Pio::Write(buffer), Some(word)) => {
                buffer[at..at + 2].copy_from_slice(&word.to_le_bytes()[..2]);
                [0; 2]
            }
            _ => return Err(Error::InvalidPort),
        };
        self.offset += 2;
        if self.offset == 512 {
            self.offset = 0;
            let previous = core::mem::take(&mut self.pio);
            if previous != Pio::Identify {
                if let Pio::Write(buffer) = previous {
                    self.overlay.insert(self.lba, Arc::from(buffer));
                    self.pending = true;
                }
                self.lba = (self.lba + 1) & 0x0fff_ffff;
                self.count = self.count.wrapping_sub(1);
                if self.count != 0 {
                    self.command(if write.is_some() { 0x30 } else { 0x20 }, image);
                    self.pending = true;
                }
            }
        }
        Ok(u16::from_le_bytes(result).into())
    }

    pub fn access(
        &mut self,
        image: &Image,
        bank: usize,
        offset: u32,
        width: usize,
        write: Option<u32>,
    ) -> Result<u32, Error> {
        if (bank, offset, width) == (0, 0, 2) {
            return self.data(image, write);
        }
        if width != 1 {
            return Err(Error::InvalidPort);
        }
        if (bank, offset) == (1, 0x18) {
            if let Some(value) = write {
                self.control = value.to_le_bytes()[0] & 0x06;
                if self.control & 0x04 != 0 {
                    self.pio = Pio::Idle;
                    self.offset = 0;
                    self.error = 0;
                    self.pending = false;
                    self.lba = 1;
                    self.count = 1;
                    self.device = 0;
                }
            }
            return Ok(self.status().into());
        }
        if bank != 0 || offset == 0 || offset % 4 != 0 || offset > 0x1c {
            return Err(Error::InvalidPort);
        }
        if let Some(value) = write {
            if self.pio != Pio::Idle || self.control & 0x04 != 0 {
                return Err(Error::Busy);
            }
            let byte = value.to_le_bytes()[0];
            match offset {
                4 => {}
                8 => self.count = byte,
                0x0c | 0x10 | 0x14 => {
                    let shift = (offset - 0x0c) * 2;
                    self.lba = (self.lba & !(0xff << shift)) | (u32::from(byte) << shift);
                }
                0x18 => {
                    self.device = byte & 0xf0;
                    self.lba = (self.lba & 0xff_ffff) | (u32::from(byte & 0x0f) << 24);
                }
                _ => self.command(byte, image),
            }
            return Ok(0);
        }
        let value = match offset {
            4 => self.error,
            8 => self.count,
            0x0c | 0x10 | 0x14 => self.lba.to_le_bytes()[((offset - 0x0c) / 4) as usize],
            0x18 => self.device | self.lba.to_le_bytes()[3],
            _ => {
                self.pending = false;
                self.status()
            }
        };
        Ok(value.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn bad_capacity_cursor_and_overlay_are_rejected() {
        let mut identify = [0; 512];
        identify[99] = 0x02;
        identify[120] = 1;
        assert_eq!(
            Image::new(vec![0; 511].into(), &identify).err(),
            Some(Error::Density)
        );
        let image = Image::new(vec![0; 512].into(), &identify).unwrap();
        let mut ata = Ata::new(&image);
        ata.device = 0xe0;
        ata.count = 1;
        ata.command(0x30, &image);
        assert!(ata.valid(&image));
        for offset in [1, 511, 512, usize::MAX] {
            ata.offset = offset;
            assert!(!ata.valid(&image));
        }
        ata.offset = 0;
        ata.overlay.insert(1, Arc::new([0; 512]));
        assert!(!ata.valid(&image));
    }
}
