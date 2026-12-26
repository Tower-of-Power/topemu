// SPDX-License-Identifier: MPL-2.0
//! Bounded, read-only identification of classic HFS on a partitioned CD.
//!
//! # Layout and rules
//!
//! 1. The driver descriptor at byte 0 gives the size and number of Apple
//!    blocks. Each partition entry occupies one block from block 1. The
//!    size can be 512 or 2048 bytes (U-5099). Limit the map to 128 entries.
//! 2. Prefer the first HFS partition marked startup or with boot information,
//!    otherwise the first HFS partition. Relative HFS blocks are always 512
//!    bytes. The boot signature is at byte 0, the master directory at 1024.
//! 3. Report the two extra words at the end of the directory block as an
//!    extent only when they fit the volume. This reads no file contents.
//!
//! # References
//!
//! - docs/research/pippin/disc-layout.md:56–160, §§2–3, Apple block 0 and
//!   partition records (consensus, R1–R3).
//! - docs/research/pippin/disc-layout.md:174–269, §4, boot blocks and MDB
//!   (official, R1), trailer (single source, R5).

use alloc::vec::Vec;

use crate::iso9660::{BLOCK, Block, Error};

/// The selected HFS volume. Dates count seconds from 1904. Names retain
/// their original bytes so the host can choose the script for display.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Volume {
    pub name: Vec<u8>,
    pub created: u32,
    pub modified: u32,
    pub bootable: bool,
    pub allocation_blocks: u16,
    pub allocation_size: u32,
    pub allocation_start: u16,
    pub files: u32,
    pub directories: u32,
    /// Relative 512-byte block and byte count from the MDB trailer.
    pub trailer: Option<(u32, u32)>,
}

fn word(bytes: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([bytes[at], bytes[at + 1]])
}

fn long(bytes: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// Read the first 512 bytes of an aligned block, even when four of them
/// share a physical sector. The caller has checked the track bounds.
fn record<E>(
    read: &mut impl FnMut(u32) -> Result<Block, E>,
    byte: u64,
) -> Result<[u8; 512], Error<E>> {
    let lba = u32::try_from(byte / u64::from(BLOCK)).map_err(|_| Error::Malformed)?;
    let offset = usize::try_from(byte % u64::from(BLOCK)).map_err(|_| Error::Malformed)?;
    let sector = read(lba).map_err(Error::Read)?;
    sector[offset..]
        .first_chunk()
        .copied()
        .ok_or(Error::Malformed)
}

/// Probe a data track from INDEX 01. The caller already has sector zero.
/// No partition of type `Apple_HFS` gives `Ok(None)`.
///
/// # Errors
/// Returns a malformed layout or a failure of the sector provider separately.
pub fn volume<E>(
    sectors: u32,
    first: &Block,
    mut read: impl FnMut(u32) -> Result<Block, E>,
) -> Result<Option<Volume>, Error<E>> {
    if !first.starts_with(b"ER") {
        return Ok(None);
    }
    let size = u64::from(word(first, 2));
    let blocks = long(first, 4);
    let drivers = word(first, 16);
    let total = u64::from(blocks) * size;
    if !matches!(size, 512 | 2048)
        || blocks < 2
        || total > u64::from(sectors) * u64::from(BLOCK)
        || drivers > 61
    {
        return Err(Error::Malformed);
    }
    for driver in first[18..].chunks_exact(8).take(usize::from(drivers)) {
        let start = u64::from(long(driver, 0)) * size;
        if start + u64::from(word(driver, 4)) * 512 > total {
            return Err(Error::Malformed);
        }
    }
    let mut read = |lba| if lba == 0 { Ok(*first) } else { read(lba) };
    let mut entry = record(&mut read, size)?;
    let entries = long(&entry, 4);
    if !(1..=128).contains(&entries) || entries >= blocks {
        return Err(Error::Malformed);
    }
    let mut selected = None;
    for index in 1..=entries {
        if index != 1 {
            entry = record(&mut read, u64::from(index) * size)?;
        }
        let start = long(&entry, 8);
        let count = long(&entry, 12);
        if !entry.starts_with(b"PM")
            || long(&entry, 4) != entries
            || start >= blocks
            || count > blocks - start
        {
            return Err(Error::Malformed);
        }
        let kind = entry[48..80].split(|&b| b == 0).next().unwrap_or_default();
        if !kind.eq_ignore_ascii_case(b"Apple_HFS") {
            continue;
        }
        let offset = long(&entry, 80);
        let data = long(&entry, 84);
        if start <= entries || offset >= count || data > count - offset {
            return Err(Error::Malformed);
        }
        let length = if data == 0 { count - offset } else { data };
        let preferred = long(&entry, 88) & 0x8000_0008 != 0;
        if selected.is_none() || (preferred && matches!(selected, Some((false, _, _)))) {
            selected = Some((
                preferred,
                u64::from(start + offset) * size,
                u64::from(length) * size,
            ));
        }
    }
    let Some((_, start, bytes)) = selected else {
        return Ok(None);
    };
    if bytes < 1536 {
        return Err(Error::Malformed);
    }
    let boot = record(&mut read, start)?;
    let mdb = record(&mut read, start + 1024)?;
    if !mdb.starts_with(b"BD") {
        return Err(Error::Malformed);
    }
    let block = long(&mdb, 504);
    let len = long(&mdb, 508);
    let fits = block != 0 && len >= 144 && u64::from(block) * 512 + u64::from(len) <= bytes;
    let name = &mdb[37..37 + usize::from(mdb[36].min(27))];
    Ok(Some(Volume {
        name: name.to_vec(),
        created: long(&mdb, 2),
        modified: long(&mdb, 6),
        bootable: boot.starts_with(b"LK"),
        allocation_blocks: word(&mdb, 18),
        allocation_size: long(&mdb, 20),
        allocation_start: word(&mdb, 28),
        files: long(&mdb, 84),
        directories: long(&mdb, 88),
        trailer: fits.then_some((block, len)),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn put(bytes: &mut [u8], at: usize, value: u32) {
        bytes[at..at + 4].copy_from_slice(&value.to_be_bytes());
    }

    fn image(size: u16) -> Vec<Block> {
        let mut sectors = vec![[0; 2048]; 16];
        let bytes = sectors.as_flattened_mut();
        bytes[..2].copy_from_slice(b"ER");
        bytes[2..4].copy_from_slice(&size.to_be_bytes());
        put(bytes, 4, 16);
        let size = usize::from(size);
        for (index, start) in [(1, 3), (2, 9)] {
            let part = &mut bytes[index * size..];
            part[..2].copy_from_slice(b"PM");
            put(part, 4, 2);
            put(part, 8, start);
            put(part, 12, 6);
            part[48..57].copy_from_slice(b"Apple_HFS");
            if index == 2 {
                put(part, 88, 8);
            }
            let start = start as usize * size;
            bytes[start..start + 2].copy_from_slice(b"LK");
            let mdb = &mut bytes[start + 1024..];
            mdb[..2].copy_from_slice(b"BD");
            put(mdb, 2, 123);
            put(mdb, 6, 456);
            mdb[36..40].copy_from_slice(if index == 1 { b"\x03One" } else { b"\x03Two" });
            put(mdb, 504, 4);
            put(mdb, 508, 512);
        }
        sectors
    }

    fn read(sectors: &[Block]) -> Result<Option<Volume>, Error<()>> {
        volume(u32::try_from(sectors.len()).unwrap(), &sectors[0], |lba| {
            Ok(sectors[lba as usize])
        })
    }

    #[test]
    fn pippin_hfs_selects_boot_partition_and_honours_both_block_sizes() {
        for size in [512, 2048] {
            let mut sectors = image(size);
            let Some(found) = read(&sectors).ok().flatten() else {
                panic!()
            };
            assert_eq!(found.name, b"Two");
            assert_eq!((found.created, found.modified), (123, 456));
            assert!(found.bootable);
            assert_eq!(found.trailer, Some((4, 512)));
            let bytes = sectors.as_flattened_mut();
            let start = 9 * usize::from(size);
            bytes[start] = 0;
            put(bytes, start + 1024 + 508, u32::MAX);
            let found = read(&sectors).ok().flatten().unwrap();
            assert!(!found.bootable);
            assert_eq!(found.trailer, None);
            put(sectors.as_flattened_mut(), 2 * usize::from(size) + 88, 0);
            assert_eq!(read(&sectors).ok().flatten().unwrap().name, b"One");
        }
    }

    #[test]
    fn pippin_hfs_bounds_the_map_and_distinguishes_provider_errors() {
        let original = image(2048);
        for at in [0, 2, 4, 16, 2048, 2052, 2056, 2060, 4096, 9 * 2048 + 1024] {
            let mut broken = original.clone();
            broken.as_flattened_mut()[at] = 0xff;
            assert!(read(&broken).ok().flatten().is_none(), "{at}");
        }
        assert!(matches!(read(&original[..15]), Err(Error::Malformed)));
        assert!(matches!(
            volume(16, &original[0], |_| Err(17)),
            Err(Error::Read(17))
        ));
    }
}
