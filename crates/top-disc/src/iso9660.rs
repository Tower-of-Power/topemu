// SPDX-License-Identifier: MPL-2.0
//! Primary volume and root-file discovery in an ISO 9660 data track (ECMA-119).

pub const BLOCK: u32 = 2048;
pub type Block = [u8; BLOCK as usize];
const DESCRIPTORS: u32 = 16;

/// Bounded access to 2,048-byte ISO blocks relative to track INDEX 01.
pub struct DataTrack<'a, E> {
    blocks: u32,
    read: &'a mut dyn FnMut(u32) -> Result<Block, E>,
}

/// Invalid ISO structure or a failure from the sector provider.
pub enum Error<E> {
    Malformed,
    Read(E),
}

impl<'a, E> DataTrack<'a, E> {
    #[must_use]
    pub fn new(blocks: u32, read: &'a mut dyn FnMut(u32) -> Result<Block, E>) -> Self {
        Self { blocks, read }
    }

    /// # Errors
    /// Reports an out-of-track LBA or a sector provider failure.
    pub fn block(&mut self, lba: u32) -> Result<Block, Error<E>> {
        if lba >= self.blocks {
            return Err(Error::Malformed);
        }
        (self.read)(lba).map_err(Error::Read)
    }
}

#[derive(Clone, Copy)]
pub struct Extent {
    pub start: u32,
    pub bytes: u32,
}

impl Extent {
    #[must_use]
    pub fn blocks(self) -> u32 {
        self.bytes.div_ceil(BLOCK)
    }
}

struct Entry<'a> {
    name: &'a [u8],
    extent: Extent,
    flags: u8,
}

fn both_u32<E>(bytes: &[u8]) -> Result<u32, Error<E>> {
    let le = u32::from_le_bytes(bytes[..4].try_into().unwrap());
    let be = u32::from_be_bytes(bytes[4..8].try_into().unwrap());
    if le != be {
        return Err(Error::Malformed);
    }
    Ok(le)
}

fn entry<E>(input: &[u8], volume: u32) -> Result<Entry<'_>, Error<E>> {
    let length = usize::from(input[0]);
    let bytes = input
        .get(..length)
        .filter(|bytes| bytes.len() >= 34)
        .ok_or(Error::Malformed)?;
    let len = usize::from(bytes[32]);
    let name = bytes
        .get(33..33 + len)
        .filter(|name| !name.is_empty())
        .ok_or(Error::Malformed)?;
    // Account for any extended attribute blocks before the file's contents.
    let start = both_u32(&bytes[2..10])?
        .checked_add(u32::from(bytes[1]))
        .ok_or(Error::Malformed)?;
    let extent = Extent {
        start,
        bytes: both_u32(&bytes[10..18])?,
    };
    if start >= volume || extent.blocks() > volume - start || bytes[26..28] != [0, 0] {
        return Err(Error::Malformed);
    }
    Ok(Entry {
        name,
        extent,
        flags: bytes[25],
    })
}

/// Remove a numeric ISO file-version suffix from a file identifier.
#[must_use]
pub fn basename(name: &[u8]) -> &[u8] {
    if let Some(separator) = name.iter().position(|&b| b == b';') {
        let version = &name[separator + 1..];
        if !version.is_empty() && version.iter().all(u8::is_ascii_digit) {
            return &name[..separator];
        }
    }
    name
}

/// Primary volume descriptor and the checked extent of its root directory.
pub struct Volume {
    pub descriptor: Block,
    blocks: u32,
    root: Extent,
}

impl Volume {
    /// Visit regular, single-extent files in the ISO root in directory order.
    ///
    /// # Errors
    /// Reports a malformed directory record or a sector provider failure.
    pub fn visit_root_files<E>(
        &self,
        track: &mut DataTrack<'_, E>,
        mut visit: impl FnMut(&[u8], Extent),
    ) -> Result<(), Error<E>> {
        for i in 0..self.root.blocks() {
            let block = track.block(self.root.start + i)?;
            let mut records = &block[..(self.root.bytes - i * BLOCK).min(BLOCK) as usize];
            while records.first().is_some_and(|&length| length != 0) {
                let file = entry(records, self.blocks)?;
                if file.flags & 0x82 == 0 {
                    visit(basename(file.name), file.extent);
                }
                records = &records[usize::from(records[0])..];
            }
        }
        Ok(())
    }
}

/// Read the primary ISO 9660 volume and validate the root directory extent.
///
/// # Errors
/// Reports a malformed ISO volume or a sector provider failure.
pub fn primary_volume<E>(track: &mut DataTrack<'_, E>) -> Result<Option<Volume>, Error<E>> {
    if track.blocks <= DESCRIPTORS {
        return Ok(None);
    }
    let first = track.block(DESCRIPTORS)?;
    if &first[1..6] != b"CD001" {
        return Ok(None);
    }
    let (descriptor, descriptor_end) = descriptor_set(track, first)?;
    let blocks = both_u32(&descriptor[80..88])?;
    if blocks > track.blocks || blocks <= descriptor_end || descriptor[128..132] != [0, 8, 8, 0] {
        return Err(Error::Malformed);
    }
    let root = entry(&descriptor[156..190], blocks)?;
    if root.name != [0] || root.flags & 2 == 0 || root.extent.bytes == 0 {
        return Err(Error::Malformed);
    }
    Ok(Some(Volume {
        descriptor,
        blocks,
        root: root.extent,
    }))
}

fn descriptor_set<E>(
    track: &mut DataTrack<'_, E>,
    mut descriptor: [u8; BLOCK as usize],
) -> Result<(Block, u32), Error<E>> {
    let mut pvd = None;
    for lba in DESCRIPTORS..track.blocks {
        if lba != DESCRIPTORS {
            descriptor = track.block(lba)?;
        }
        if descriptor[1..7] != *b"CD001\x01" {
            break;
        }
        match descriptor[0] {
            1 if pvd.is_none() => pvd = Some(descriptor),
            255 => return pvd.map(|pvd| (pvd, lba)).ok_or(Error::Malformed),
            _ => {}
        }
    }
    Err(Error::Malformed)
}
