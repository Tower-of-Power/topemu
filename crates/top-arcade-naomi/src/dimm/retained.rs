// SPDX-License-Identifier: MPL-2.0
//! # A DIMM media board that starts with its game in memory
//!
//! # Used in
//! GD-ROM sets of NAOMI, in place of the whole board of [`super::Dimm`].
//!
//! # Overview
//! The media board reads the game from the GD-ROM once, decrypts it with the
//! key in the security PIC and keeps it in its DIMM memory. A battery holds
//! that memory while the cabinet is off \[1]. This module is the cabinet that
//! is switched on with its game already there. [`image`] gives the contents
//! that the loader leaves, from the disc and from the image of the PIC.
//! [`Memory`] is those contents on the G1 bus of the host.
//!
//! The second SH-4, its program, the drive and the PIC do not run here. The
//! model of those parts is [`super::Dimm`], and it stays the reference.
//!
//! This is a boot alternative as `docs/process/HACKS.md` ("What is not a hack")
//! defines it: native code in place of the firmware of a board. The session
//! reports it as machine-altering, and the integrity claims refuse it. It is
//! the only start of a GD-ROM set today, because no driver connects
//! [`super::Dimm`] to a disc. When that board can run its own program to the
//! start of a game, that becomes the default for a set with the firmware, and
//! this one becomes an option (#5274).
//!
//! # Register / port map
//! ```text
//! PIC image, 4000h bytes, one 14-bit word in two bytes, low byte first
//!  6ee        00: the disc layout below. Any other value: refused
//!  780..78c   key bytes 0..6 (even offsets)    7a0        key byte 7
//!  7c0..7cc   file name 0..6 (even offsets)    7e0..7ec   file name 7..13
//! GD-ROM, LBA of the high density area (track 3 starts at 45000)
//!  45016      ISO 9660 volume descriptor, +8c: LBA of the path table
//!  path table +2: LBA of the root directory
//! Host 005f7000 +00..14 the cartridge ports, +3c..4c the mailbox
//! ```
//!
//! # Behaviour and quirks
//! 1. The PIC names the file to load. A file of 100h bytes is not the game:
//!    offset C0h in it has the name of the file that is (`single-source`,
//!    \[2], `observed` on both discs of the recipes).
//! 2. The file is DES-ECB. The cipher takes each block of eight bytes, and the
//!    key, with the first byte as the least significant one (`single-source`,
//!    \[3]; `observed`: the plain text starts with the ROM header `NAOMI`).
//! 3. Extents are LBAs of the whole disc and can lie past the size that the
//!    volume descriptor declares (`observed`). A general ISO 9660 reader
//!    refuses them.
//! 4. The loader decrypts whole sectors of 2,048 bytes, so the rest of the last
//!    sector of the file is in memory too. The address of the host wraps at the
//!    size in whole sectors, rounded up to a power of two. Only bytes past the
//!    last sector read 0 (`single-source`, \[4]). A board has 256 or 512 MiB, so
//!    a larger wrap is possible (U-5855).
//! 5. The mailbox reads `FFFF`: no request is pending and both interrupt lines
//!    are high. What the host writes there has no effect, because nothing runs
//!    on the other side (`choice`, \[4]\[5], U-5855).
//!
//! # Known unknowns
//! - U-5853 which memory ranges survive a power-off, and for how long.
//! - U-5855 what the board program does when it finds a valid game.
//!
//! # References
//! Revisions: MAME `163c0f30944484b8689670514e2d4e06ffbf1f40`, Flycast
//! `fca27f0acddac84e997ecf4bfb2e6e12a8df8ecc`.
//! - \[1] `docs/research/naomi/README.md` §5.
//! - \[2] MAME `src/mame/sega/naomigd.cpp:859–975`.
//! - \[3] The same file, `:232–360,976–1000`.
//! - \[4] The same file, `:507–530,572–640,1006–1066`.
//! - \[5] Flycast `core/hw/naomi/naomi_cart.cpp:878–899,944–963`.

use super::des::Decryptor;
use crate::cart::MAX_CART_BYTES;
use alloc::{boxed::Box, vec::Vec};

/// User data in one sector of the disc.
pub const SECTOR: usize = 2048;
/// Size of the image of the security PIC.
pub const PIC_BYTES: usize = 0x4000;

const VOLUME: u32 = 45_016;
const LAYOUT_FLAG: usize = 0x6EE;
const KEY: [usize; 8] = [0x780, 0x782, 0x784, 0x786, 0x788, 0x78A, 0x78C, 0x7A0];
const NAME: [usize; 14] = [
    0x7C0, 0x7C2, 0x7C4, 0x7C6, 0x7C8, 0x7CA, 0x7CC, 0x7E0, 0x7E2, 0x7E4, 0x7E6, 0x7E8, 0x7EA,
    0x7EC,
];
/// Bytes of a file that only names another file, and where the name is.
const LINK_BYTES: u32 = 0x100;
const LINK_NAME: core::ops::Range<usize> = 0xC0..0x100;
/// More than the root directory of any of these discs needs.
const MAX_DIRECTORY_SECTORS: u32 = 16;
/// Fixed fields of a directory record, before the file name.
const RECORD: usize = 33;
const IS_DIRECTORY: u8 = 1 << 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error<E> {
    /// The source of the sectors failed.
    Read(E),
    /// The image of the PIC has another size or asks for another disc layout.
    Pic,
    /// The disc has no volume with a root directory where the loader reads it.
    Volume,
    /// The disc does not have the file that the PIC names.
    File,
    /// The game is empty or larger than the largest DIMM memory.
    Size,
}

fn word(bytes: &[u8], at: usize) -> u32 {
    bytes
        .get(at..at + 4)
        .and_then(|field| field.try_into().ok())
        .map_or(0, u32::from_le_bytes)
}

/// The characters before the padding.
fn name(field: &[u8]) -> &[u8] {
    field.split(|&byte| byte == 0).next().unwrap_or_default()
}

/// First sector and size of a file in the root directory. A record does not
/// cross the end of a sector.
fn find(directory: &[u8], wanted: &[u8]) -> Option<(u32, u32)> {
    directory.chunks(SECTOR).find_map(|sector| {
        let mut rest = sector;
        loop {
            let length = usize::from(*rest.first()?);
            let (record, next) = rest.split_at_checked(length).filter(|_| length > RECORD)?;
            let identifier = record.get(RECORD..)?.get(..usize::from(record[32]))?;
            let file = identifier.split(|&byte| byte == b';').next()?;
            if file == wanted && record[25] & IS_DIRECTORY == 0 {
                return Some((word(record, 2), word(record, 10)));
            }
            rest = next;
        }
    })
}

/// The decrypted game, in whole sectors, as the loader leaves it in memory.
/// `read` gives the user data of the sector at an LBA of the disc.
///
/// # Errors
/// Refuses the image of a PIC or a disc that the quirks above do not describe
/// and a game that does not fit in memory. Returns the error of `read`.
pub fn image<E>(
    pic: &[u8],
    mut read: impl FnMut(u32) -> Result<[u8; SECTOR], E>,
) -> Result<Vec<u8>, Error<E>> {
    let pic: &[u8; PIC_BYTES] = pic.try_into().map_err(|_| Error::Pic)?;
    if pic[LAYOUT_FLAG] != 0 {
        return Err(Error::Pic);
    }
    let mut sector = |lba| read(lba).map_err(Error::Read);

    let volume = sector(VOLUME)?;
    if volume[1..6] != *b"CD001" {
        return Err(Error::Volume);
    }
    let root = word(&sector(word(&volume, 0x8C))?, 2);
    let mut directory = sector(root)?.to_vec();
    // The first record describes the directory itself.
    let sectors = word(&directory, 10).div_ceil(2048);
    if !(1..=MAX_DIRECTORY_SECTORS).contains(&sectors) {
        return Err(Error::Volume);
    }
    for at in 1..sectors {
        directory.extend_from_slice(&sector(root.saturating_add(at))?);
    }

    let (mut first, mut size) =
        find(&directory, name(&NAME.map(|at| pic[at]))).ok_or(Error::File)?;
    if size == LINK_BYTES {
        let link = sector(first)?;
        (first, size) = find(&directory, name(&link[LINK_NAME])).ok_or(Error::File)?;
    }
    let bytes = usize::try_from(size)
        .ok()
        .filter(|bytes| (1..=MAX_CART_BYTES).contains(bytes))
        .ok_or(Error::Size)?;

    let cipher = Decryptor::new(u64::from_le_bytes(KEY.map(|at| pic[at])));
    let mut game = Vec::with_capacity(bytes.next_multiple_of(SECTOR));
    for at in 0..size.div_ceil(2048) {
        for block in sector(first.saturating_add(at))?.chunks_exact(8) {
            let block = block.try_into().map_or(0, u64::from_le_bytes);
            game.extend_from_slice(&cipher.block(block).to_le_bytes());
        }
    }
    Ok(game)
}

/// The memory of the board as the host sees it.
pub struct Memory {
    bytes: Box<[u8]>,
    mask: u32,
}

impl Memory {
    /// `None` for no bytes or more than the largest memory.
    #[must_use]
    pub fn new(bytes: Box<[u8]>) -> Option<Self> {
        let size = u32::try_from(bytes.len())
            .ok()
            .filter(|_| (1..=MAX_CART_BYTES).contains(&bytes.len()))?;
        Some(Self {
            bytes,
            mask: size.next_power_of_two() - 1,
        })
    }

    #[must_use]
    pub fn byte(&self, address: u32) -> u8 {
        usize::try_from(address & self.mask)
            .ok()
            .and_then(|at| self.bytes.get(at).copied())
            .unwrap_or(0)
    }

    pub(crate) fn word(&self, address: u32) -> u16 {
        u16::from_le_bytes([self.byte(address), self.byte(address.wrapping_add(1))])
    }
}

#[cfg(test)]
mod tests;
