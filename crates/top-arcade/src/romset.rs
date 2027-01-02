// SPDX-License-Identifier: MPL-2.0
//! Hash-addressed set assembly (ADR-0075 §3). All offsets are bytes.
//! A member starts a chain. Continue advances its cursor, Reload rewinds it,
//! Skip advances it without a write, and all keep the original lane and
//! grouping. Fill ends the chain.
//! The high-water mark of the cursor is the exact file length.

pub mod atarisy2;
pub mod atomiswave;
pub mod capcom_zn;
pub mod cps1;
pub mod cps2;
pub mod cps3;
pub mod irem_m52;
pub mod midway;
pub mod naomi;
pub mod psikyo_sh2;
pub mod system32;

use alloc::{collections::BTreeMap, vec, vec::Vec};
use sha1::Sha1;
use sha2::{Digest, Sha256};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum RegionId {
    MainCpu,
    AudioCpu,
    Graphics,
    Samples,
    Key,
    NvramDefault,
    Disk,
    Other(u16),
}

impl RegionId {
    fn code(self) -> u32 {
        match self {
            Self::MainCpu => 0,
            Self::AudioCpu => 1,
            Self::Graphics => 2,
            Self::Samples => 3,
            Self::Key => 4,
            Self::NvramDefault => 5,
            Self::Disk => 6,
            Self::Other(n) => 0x10000 + u32::from(n),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RomRegion {
    pub id: RegionId,
    pub length: usize,
    pub erased: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LoadOp {
    Raw,
    /// Even byte relative to the base offset.
    Byte16Low,
    /// Odd byte relative to the base offset.
    Byte16High,
    Word16Swap,
    Byte32(u8),
    /// Byte-swapped halfwords, one in each 32-bit word, at byte 0 or 2.
    Word32Swap(u8),
    Group {
        width: u8,
        skip: u8,
    },
    Fill(u8),
    Continue,
    Reload,
    /// Bytes of the member that no socket sees. They belong to the verified
    /// file. The offset of the entry has no meaning.
    Skip,
}

impl LoadOp {
    const fn continues(self) -> bool {
        matches!(self, Self::Continue | Self::Reload | Self::Skip)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RomFlags(u8);
impl RomFlags {
    pub const NONE: Self = Self(0);
    pub const OPTIONAL: Self = Self(1);
    pub const BAD_DUMP: Self = Self(2);
    pub const NO_DUMP: Self = Self(4);
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RomEntry {
    pub name: &'static str,
    pub region: RegionId,
    pub offset: usize,
    pub length: usize,
    pub sha1: [u8; 20],
    pub crc32: u32,
    pub op: LoadOp,
    pub flags: RomFlags,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChdKind {
    HardDisk,
    CdRom,
    GdRom,
    LaserDisc,
}

#[derive(Clone, Copy, Debug)]
pub struct ChdEntry {
    pub region: RegionId,
    /// Basename without the .chd extension.
    pub name: &'static str,
    pub sha1: [u8; 20],
    pub kind: ChdKind,
    pub flags: RomFlags,
    pub writable: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct RomSetDef {
    pub set_name: &'static str,
    pub parent: Option<&'static str>,
    /// Also search this container for a complete recipe with different
    /// boot media. It contributes no loads, disks or other dependencies.
    pub archive_parent: Option<&'static str>,
    pub bios_sets: &'static [&'static str],
    pub device_sets: &'static [&'static str],
    pub sample_set: Option<&'static str>,
    pub regions: &'static [RomRegion],
    pub entries: &'static [RomEntry],
    pub disks: &'static [ChdEntry],
}

impl RomSetDef {
    #[must_use]
    pub const fn empty(set_name: &'static str) -> Self {
        Self {
            set_name,
            parent: None,
            archive_parent: None,
            bios_sets: &[],
            device_sets: &[],
            sample_set: None,
            regions: &[],
            entries: &[],
            disks: &[],
        }
    }
}

const fn sha1(text: &[u8; 40]) -> [u8; 20] {
    let mut digest = [0; 20];
    let mut n = 0;
    while n < 40 {
        let digit = match text[n] {
            b'0'..=b'9' => text[n] - b'0',
            b'a'..=b'f' => text[n] - b'a' + 10,
            _ => panic!("invalid SHA-1"),
        };
        digest[n / 2] = (digest[n / 2] << 4) | digit;
        n += 1;
    }
    digest
}

// Reflected IEEE CRC-32, as used in ZIP member headers.
fn crc32(bytes: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0; 256];
        let mut index = 0u32;
        while index < 256 {
            let mut value = index;
            let mut bit = 0;
            while bit < 8 {
                value = (value >> 1) ^ if value & 1 != 0 { 0xedb8_8320 } else { 0 };
                bit += 1;
            }
            table[index as usize] = value;
            index += 1;
        }
        table
    };
    let mut crc = u32::MAX;
    for &byte in bytes {
        crc = (crc >> 8) ^ TABLE[usize::from(crc.to_le_bytes()[0] ^ byte)];
    }
    !crc
}

#[test]
fn arcade_zip_crc32_known_answers() {
    assert_eq!(crc32(b""), 0);
    assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Signature {
    pub sha1: [u8; 20],
    pub crc32: u32,
    pub length: usize,
}
impl Signature {
    #[must_use]
    pub fn of(bytes: &[u8]) -> Self {
        Self {
            sha1: Sha1::digest(bytes).into(),
            crc32: crc32(bytes),
            length: bytes.len(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RomError {
    UnknownSet(&'static str),
    Cycle(&'static str),
    Missing(&'static str),
    WrongLength(&'static str),
    WrongHash(&'static str),
    InvalidLoad(&'static str),
    UnknownRegion(RegionId),
    Bounds(RegionId),
}

/// A matching name is diagnostic only. Sources may return a same-name
/// candidate when no signature matches, for a precise mismatch report.
pub trait MemberSource {
    fn find(&self, name: &str, signature: Signature) -> Option<&[u8]>;
}

impl MemberSource for [(&str, &[u8])] {
    fn find(&self, name: &str, signature: Signature) -> Option<&[u8]> {
        let mut fallback = None;
        for &(candidate, bytes) in self {
            if bytes.len() == signature.length && Signature::of(bytes) == signature {
                return Some(bytes);
            }
            if candidate == name {
                fallback = Some(bytes);
            }
        }
        fallback
    }
}

pub struct LoadedRegions {
    regions: BTreeMap<RegionId, Vec<u8>>,
    disks: Vec<RegionId>,
    contents: BTreeMap<RegionId, Vec<u8>>,
    recipe: Recipe,
    /// The digest without the contents of the disks.
    regions_digest: [u8; 32],
    pub digest: [u8; 32],
}

// A region may contain opaque security media. Keep payloads out of diagnostics.
impl core::fmt::Debug for LoadedRegions {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("LoadedRegions")
            .field("regions", &self.regions.keys())
            .field("disks", &self.disks)
            .field("contents", &self.contents.keys())
            .field("loads", &self.recipe.loads.len())
            .field("digest", &self.digest)
            .finish_non_exhaustive()
    }
}

impl LoadedRegions {
    /// Check the exact socket requirements and placement used by the loader.
    /// Set labels and the public digest alone cannot establish which program
    /// was audited. The region bytes and the recipe are immutable to callers.
    #[must_use]
    pub fn assembled_from(&self, layout: &Layout) -> bool {
        let digest = region_digest(&self.regions, &layout.disks);
        self.recipe == layout.recipe && self.digest == contents_digest(digest, &self.contents)
    }

    /// Supply what the board reads from a declared disk, for a board that
    /// takes it as a whole. The digest covers these bytes too.
    ///
    /// # Errors
    /// [`RomError::UnknownRegion`] for a disk that the recipe does not declare
    /// or that has its contents already.
    pub fn with_disk_contents(mut self, disk: RegionId, bytes: Vec<u8>) -> Result<Self, RomError> {
        if !self.disks.contains(&disk) || self.contents.contains_key(&disk) {
            return Err(RomError::UnknownRegion(disk));
        }
        self.contents.insert(disk, bytes);
        self.digest = contents_digest(self.regions_digest, &self.contents);
        Ok(self)
    }

    /// The bytes from [`Self::with_disk_contents`].
    #[must_use]
    pub fn disk_contents(&self, disk: RegionId) -> Option<&[u8]> {
        self.contents.get(&disk).map(Vec::as_slice)
    }

    /// Require exactly the supplied socket population, including empty regions.
    #[must_use]
    pub fn matches_regions(&self, expected: &[RomRegion]) -> bool {
        self.regions.len() == expected.len()
            && self.regions.iter().all(|(&id, bytes)| {
                expected
                    .iter()
                    .any(|r| id == r.id && bytes.len() == r.length)
            })
    }

    #[must_use]
    pub fn byte_len(&self) -> u64 {
        self.regions.values().map(|bytes| bytes.len() as u64).sum()
    }
    #[must_use]
    pub fn get(&self, region: RegionId) -> Option<&[u8]> {
        self.regions.get(&region).map(Vec::as_slice)
    }
    /// The regions and disks that the resolved recipe declares, also those
    /// whose image is optional and absent.
    pub fn declared(&self) -> impl Iterator<Item = RegionId> {
        self.regions.keys().chain(&self.disks).copied()
    }
}

/// A complete load including any continuations. A clone replaces its
/// parent's whole chain at the same region, base and byte lane.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Load {
    pub entry: &'static RomEntry,
    tail: &'static [RomEntry],
    pub signature: Option<Signature>,
}

impl Load {
    fn slot(self) -> (RegionId, usize, u8) {
        let e = self.entry;
        let lane = match e.op {
            LoadOp::Byte16High => 1,
            LoadOp::Byte32(n) | LoadOp::Word32Swap(n) => n,
            _ => 0,
        };
        (e.region, e.offset, lane)
    }

    fn read(self, source: &(impl MemberSource + ?Sized)) -> Result<Option<&[u8]>, RomError> {
        let e = self.entry;
        let Some(sig) = self.signature else {
            return Ok(None);
        };
        let Some(bytes) = source.find(e.name, sig) else {
            return if e.flags.contains(RomFlags::OPTIONAL) {
                Ok(None)
            } else {
                Err(RomError::Missing(e.name))
            };
        };
        if bytes.len() != sig.length {
            return Err(RomError::WrongLength(e.name));
        }
        if Signature::of(bytes) != sig {
            return Err(RomError::WrongHash(e.name));
        }
        Ok(Some(bytes))
    }
}

/// Resolved parent, BIOS and device declarations in dependency order.
#[derive(Debug)]
pub struct Layout {
    pub sets: Vec<&'static RomSetDef>,
    pub disks: Vec<&'static ChdEntry>,
    recipe: Recipe,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Recipe {
    loads: Vec<Load>,
    regions: BTreeMap<RegionId, RomRegion>,
}

impl Layout {
    #[must_use]
    pub fn loads(&self) -> &[Load] {
        &self.recipe.loads
    }
    pub(crate) fn new(sets: Vec<&'static RomSetDef>) -> Result<Self, RomError> {
        let mut regions = BTreeMap::new();
        let mut disks = Vec::<&ChdEntry>::new();
        let mut loads = Vec::<Load>::new();
        for set in &sets {
            for &region in set.regions {
                regions.insert(region.id, region);
            }
            for disk in set.disks {
                disks.retain(|d| d.region != disk.region);
                disks.push(disk);
            }
            let mut entries = set.entries;
            let mut local = Vec::new();
            while let Some((entry, rest)) = entries.split_first() {
                if entry.op.continues() {
                    return Err(RomError::InvalidLoad(entry.name));
                }
                let count = rest.iter().take_while(|e| e.op.continues()).count();
                let tail;
                (tail, entries) = rest.split_at(count);
                let mut cursor = entry.length;
                let mut length = cursor;
                for e in tail {
                    if matches!(entry.op, LoadOp::Fill(_)) {
                        return Err(RomError::InvalidLoad(entry.name));
                    }
                    if e.op == LoadOp::Reload {
                        cursor = 0;
                    }
                    cursor = cursor
                        .checked_add(e.length)
                        .ok_or(RomError::InvalidLoad(entry.name))?;
                    length = length.max(cursor);
                }
                let signature = (!matches!(entry.op, LoadOp::Fill(_))
                    && !entry.flags.contains(RomFlags::NO_DUMP))
                .then_some(Signature {
                    sha1: entry.sha1,
                    crc32: entry.crc32,
                    length,
                });
                let load = Load {
                    entry,
                    tail,
                    signature,
                };
                loads.retain(|l| l.slot() != load.slot());
                local.push(load);
            }
            loads.extend(local);
        }
        Ok(Self {
            sets,
            disks,
            recipe: Recipe { loads, regions },
        })
    }
}

fn scatter(bytes: &[u8], dest: &mut [u8], entry: &RomEntry, op: LoadOp) -> Result<(), RomError> {
    let invalid = RomError::InvalidLoad(entry.name);
    let bounds = RomError::Bounds(entry.region);
    let (width, skip, lane) = match op {
        LoadOp::Raw => (1, 0, 0),
        LoadOp::Byte16Low => (1, 1, 0),
        LoadOp::Byte16High => (1, 1, 1),
        LoadOp::Byte32(n @ 0..=3) => (1, 3, usize::from(n)),
        LoadOp::Word16Swap => (2, 0, 0),
        LoadOp::Word32Swap(n @ (0 | 2)) => (2, 2, usize::from(n)),
        LoadOp::Group { width, skip } if width > 0 => (usize::from(width), usize::from(skip), 0),
        _ => return Err(invalid),
    };
    if bytes.len() % width != 0 {
        return Err(invalid);
    }
    let start = entry.offset.checked_add(lane).ok_or(bounds)?;
    let dest = dest.get_mut(start..).ok_or(bounds)?;
    if skip == 0 && op != LoadOp::Word16Swap {
        dest.get_mut(..bytes.len())
            .ok_or(bounds)?
            .copy_from_slice(bytes);
        return Ok(());
    }
    let mut groups = dest.chunks_mut(width + skip);
    for chunk in bytes.chunks_exact(width) {
        let group = groups
            .next()
            .and_then(|g| g.get_mut(..width))
            .ok_or(bounds)?;
        group.copy_from_slice(chunk);
        if matches!(op, LoadOp::Word16Swap | LoadOp::Word32Swap(_)) {
            group.reverse();
        }
    }
    Ok(())
}

/// Assemble only verified members. No archive order or filenames enter the
/// digest. Disk identities come from the resolved declaration and must be
/// checked by the host before launch.
///
/// # Errors
/// Returns the failed member, region or operation without publishing partial data.
pub fn assemble_regions(
    layout: &Layout,
    source: &(impl MemberSource + ?Sized),
) -> Result<LoadedRegions, RomError> {
    let mut regions: BTreeMap<_, _> = layout
        .recipe
        .regions
        .iter()
        .map(|(&id, r)| (id, vec![r.erased; r.length]))
        .collect();
    for &load in layout.loads() {
        let head = load.entry;
        let data = load.read(source)?;
        let mut cursor = 0;
        for e in core::iter::once(head).chain(load.tail) {
            let dest = regions
                .get_mut(&e.region)
                .ok_or(RomError::UnknownRegion(e.region))?;
            if let LoadOp::Fill(value) = head.op {
                dest.get_mut(e.offset..)
                    .and_then(|s| s.get_mut(..e.length))
                    .ok_or(RomError::Bounds(e.region))?
                    .fill(value);
            } else if let Some(bytes) = data {
                if e.op == LoadOp::Reload {
                    cursor = 0;
                }
                let end = cursor + e.length;
                if e.op != LoadOp::Skip {
                    scatter(&bytes[cursor..end], dest, e, head.op)?;
                }
                cursor = end;
            }
        }
    }
    let digest = region_digest(&regions, &layout.disks);
    Ok(LoadedRegions {
        regions_digest: digest,
        digest,
        disks: layout.disks.iter().map(|d| d.region).collect(),
        contents: BTreeMap::new(),
        recipe: layout.recipe.clone(),
        regions,
    })
}

fn region_digest(regions: &BTreeMap<RegionId, Vec<u8>>, disks: &[&ChdEntry]) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"Arcade regions v1");
    hash.update((regions.len() as u64).to_be_bytes());
    for (id, bytes) in regions {
        hash.update(id.code().to_be_bytes());
        hash.update((bytes.len() as u64).to_be_bytes());
        hash.update(bytes);
    }
    for disk in disks {
        hash.update(disk.region.code().to_be_bytes());
        hash.update(disk.sha1);
    }
    hash.finalize().into()
}

/// Without contents, the digest of the regions stays as it is.
fn contents_digest(regions: [u8; 32], contents: &BTreeMap<RegionId, Vec<u8>>) -> [u8; 32] {
    contents.iter().fold(regions, |digest, (id, bytes)| {
        let mut hash = Sha256::new();
        hash.update(b"Arcade disk contents v1");
        hash.update(digest);
        hash.update(id.code().to_be_bytes());
        hash.update((bytes.len() as u64).to_be_bytes());
        hash.update(bytes);
        hash.finalize().into()
    })
}
