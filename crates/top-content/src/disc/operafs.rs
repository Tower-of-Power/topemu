// SPDX-License-Identifier: MPL-2.0
//! Opera filesystem — Portfolio read-only disc volume, structure version 1.
//!
//! # Used in
//!
//! 3DO Interactive Multiplayer discs on Panasonic FZ-1/FZ-10, `GoldStar` and
//! Sanyo TRY, including Anvil revisions. The host disc-family probe (#674)
//! and sector debugger (#895) consume the same parsed geometry.
//!
//! # Overview
//!
//! A volume label describes logical block geometry and locates redundant
//! copies of the root directory. A directory is a chain of blocks with
//! variable-length file and subdirectory records. Each avatar identifies
//! a separate copy of the same file or directory. The emulator never loads
//! files outside the guest. The host parser only inspects the mounted disc for
//! identification and read provenance. Portfolio running in the guest
//! performs all filesystem access for boot and games. \[1]\[2]\[3]\[4]\[5]
//!
//! # Register / port map
//!
//! No I/O registers. The tables describe media bytes. Offsets and masks are
//! hexadecimal. Words are big-endian. Offsets in the label are relative to
//! byte zero of the 2048-byte user payload at volume sector 0 (normally
//! LBA 0, track 1 INDEX 01). Offset 0x10 in a raw Mode 1 frame is payload
//! byte zero. Version 1 is the read-only CD structure. \[1]\[2]\[6]
//!
//! ```text
//! Volume label (0x84 bytes)
//! Offset Size  Field
//! 00       1   Record type, 01
//! 01       5   Synchronization, five 5A bytes
//! 06       1   Structure version, 01
//! 07       1   Volume flags (bit 0 is an advisory data-disc hint)
//! 08      20   Volume comment
//! 28      20   Volume name
//! 48       4   Volume identity
//! 4c       4   Bytes per volume block
//! 50       4   Number of volume blocks
//! 54       4   Root directory identity
//! 58       4   Number of logical blocks in root directory
//! 5c       4   Bytes per root-directory block
//! 60       4   Last root avatar index (0..7 inclusive)
//! 64      20   Eight root avatar slots, four bytes each; only 0..last are active
//!
//! Directory block header (0x14 bytes, including in the root)
//! Offset Size  Field
//! 00       4   Next directory-relative block, signed; -1 at the end
//! 04       4   Previous directory-relative block, signed; -1 at the start
//! 08       4   Directory block flags
//! 0c       4   First unused byte offset in this block
//! 10       4   First entry byte offset in this block
//!
//! Directory entry (0x44 bytes plus four bytes per active avatar)
//! Offset Size  Field
//! 00       4   Entry flags (see masks below)
//! 04       4   Entry identity
//! 08       4   File type word (can be a four-character tag)
//! 0c       4   Bytes per logical block for this entry
//! 10       4   Logical file byte length
//! 14       4   Allocated logical block count
//! 18       4   Data blocks per interleave burst
//! 1c       4   Skipped blocks between bursts
//! 20      20   Bounded 32-byte filename
//! 40       4   Last avatar index (highest active slot)
//! 44     4*N   N = last index + 1 avatar locations, in volume blocks
//!
//! Entry flags  Meaning
//! 00000001     Directory
//! 00000002     Read-only
//! 00000004     Reserved for the filesystem's own use
//! 00000008     Directory scan capability
//! 00000020     Directory entry lookup capability
//! 40000000     Final record in this directory block
//! 80000000     Final record in this directory
//! ```
//!
//! The last-avatar field is a count minus one, and is independent of the
//! two end-of-record-stream flag bits. A populated one-avatar entry is 0x48
//! bytes. Other flags and directory-header flags must be retained for
//! diagnostics. Some low bits represent capabilities or in-memory folio
//! state in the published API. \[1]\[2]\[3]
//!
//! # Behaviour and quirks
//!
//! 1. **Label placement and geometry** (`official (vendor source)`).
//!    The mount path starts with block 0 relative to the volume base, then
//!    tries backups starting at block 225 and spaced 32786 device blocks
//!    apart. The guest CD device expresses the ordinary base as 150
//!    absolute frames. It corresponds to normalized program LBA 0. The SDK
//!    layout guide explicitly describes replicated labels, directories and
//!    files. A replica's location does not change the volume origin. The
//!    guest mount accepts another structure version for linked-memory
//!    volumes. The CD-family probe requires version 1. It checks all five
//!    sync bytes and record type, in addition to geometry and a readable
//!    root. The advisory flags do not determine boot status. \[1]\[2]\[4]
//!    **Project policy.** Start at sector 0 of the candidate data track
//!    relative to INDEX 01, using normalized payload bytes. Bound every
//!    label candidate and referenced range by the available data area and
//!    the declared volume. Report primary versus backup provenance. A
//!    candidate needs a coherent root to supply positive evidence.
//!    Conflicting plausible labels are ambiguous evidence. See [U-1069]
//!    for alternate layouts and recovery observations. \[2]\[5]
//!
//! 2. **Block units and names** (`official (vendor source)`). The
//!    mastered optical block is normally 2048 bytes. The folio derives
//!    volume-block-to-device-block and entry-block-to-volume-block ratios
//!    from the corresponding block sizes. An avatar's start is addressed in
//!    volume blocks. Directory links address logical blocks within that
//!    directory, beginning at its block zero, and header offsets never
//!    describe disc offsets. The runtime scheduler masks an avatar word
//!    with 0x00ffffff to locate the copy, and uses the high byte as a flaw
//!    preference value. The root is constructed as one-block bursts, with
//!    zero gap. \[1]\[2]\[3]
//!    **Project policy.** Require positive, integral ratios for the
//!    supported data geometry. Use checked arithmetic and bounded byte
//!    strings for the fixed-width name and comment fields. Cut a name at
//!    its first NUL or at the field width, retain original bytes for lookup
//!    and escape bytes that would render as path separators or controls.
//!    Treat identities and type tags as metadata. Interpret the type field
//!    as a BE32 or display its four bytes in stored order, as supported by
//!    the Portfolio layout code and type constants. The survey describes
//!    a little-endian `FourCC` conversion for its own reader. \[1]\[2]\[3]\[7]
//!
//! 3. **Directory walk** (`official (vendor source)`). Use the first
//!    entry offset for each block and step by the fixed part plus the
//!    entry's active avatar slots. After the last record in a block, use
//!    the next link to find its successor. The last-in-directory marker
//!    ends enumeration. Follow the links within a selected directory
//!    avatar, with each link measured from logical block zero of that
//!    avatar. The preceding link is useful for cross-checking the chain.
//!    The runtime defines up to 256 copies for regular entries, whereas
//!    the label reserves at most eight for the root. The mastering code
//!    uses an all-ones last index in a record before adding avatars. Treat
//!    that value as a distinct encoding before any count arithmetic.
//!    Finished records with that value need independent evidence
//!    before they establish a volume. The current supported profile
//!    requires a copy for a nonempty file or directory. \[1]\[2]\[3]
//!    **Project policy.** Check `0x14 <= first_entry <= first_unused <=
//!    block_size`, and require word-aligned, in-bounds link and record
//!    interpretation (record offsets are word-aligned, while link values
//!    are block indices). A record, including its whole avatar array,
//!    must fit before first unused. Require a consistent end marker and
//!    a terminating bounded chain, reject cycles and contradictory previous
//!    links, and never parse slack as a record. Recurse only into records
//!    marked as directories. Bound traversal and stop recursion on reused
//!    ancestor extents. A readable alternate avatar may recover a damaged
//!    directory within the same volume. Empty-directory encodings and
//!    copy conflicts remain [U-1069]. \[1]\[2]\[5]
//!
//! 4. **Beyond magic for the family probe (#674).** **Project policy.**
//!    a positive version-1 candidate needs a complete label, a volume
//!    span that fits the readable contiguous data extent, nonzero root
//!    geometry, an in-range root copy count and in-range advertised
//!    root extents. Require at least one coherent root chain and validate
//!    that chain's entry names, record boundaries, child block sizes,
//!    extent arithmetic and `byte_length <= block_count * block_size`.
//!    Root and child-directory allocations must contain their block
//!    headers. Handle short reads, truncation, negative nonterminal
//!    links, overflow, unterminated chains and disallowed link targets
//!    as failed evidence. A directory copy cannot start at block 0.
//!    A file copy can (quirk 7). Check first/last positions of materialized
//!    file blocks without reading whole files. Normalize raw and cooked
//!    inputs before applying these checks. A successful parse establishes
//!    media-family evidence, which the shared resolver can surface
//!    alongside competing evidence as a typed ambiguity. Missing media
//!    and all-audio media carry no 3DO family assertion. Guest boot is
//!    still decided by the selected stock BIOS. \[1]\[2]\[5]\[6]
//!
//! 5. **Map sector reads to paths (#895).** **Project policy.** Build an
//!    index of all validated file and directory avatars using the selected
//!    volume base and recorded track map. For a contiguous avatar at
//!    volume block A, logical file block i starts at volume byte
//!    `A * volume_block_size + i * entry_block_size`. The amount belonging
//!    to the file is capped by its logical byte length. For qualified
//!    interleaving with burst B > 0 and gap G, use
//!    `(i / B) * (B + G) + (i % B)` as the physical entry-block displacement.
//!    Gaps carry no ownership for that avatar. A sector intersects a path
//!    if its user-byte range intersects an occupied logical-file range.
//!    Return every verified match with avatar index, logical offset, and
//!    byte range. Count shared or overlapping extents as multiple matches,
//!    and deduplicate only identical hits. Classify labels and directory
//!    blocks as metadata, distinguish allocation padding, and return no
//!    file match for free/unallocated sectors, pregaps, audio or unknown
//!    regions. Paths are guest paths rooted in this volume, even when a
//!    name also exists on the host. \[1]\[2]\[3]\[5]
//!
//!    `official (vendor source)`. The scheduler contains the above
//!    interleave calculation, but the archived file-driver source disables
//!    the compilation branch. Report uncertain interleaved ownership until
//!    the layout/build is known, and continue indexing the documented
//!    contiguous subset. Optional Catapult cache copies require their own
//!    mapping before they can be attributed to a file. [U-1068].
//!    \[2]\[3]\[4]
//!
//! 6. **Research provenance.** Static exposure to the archived Portfolio
//!    mount, directory reader, file driver, layout utility and format
//!    headers, the vendor SDK manuals, and a modern filesystem survey
//!    used for comparison. The survey's limit of eight copies matches the
//!    root label. The table uses the vendor's broader bound for ordinary
//!    files. This spec author will NOT implement these
//!    components. Implement from this spec and project tests. No program
//!    was run against a BIOS, disc image or hardware. \[1]\[2]\[3]\[4]\[7]
//!
//! 7. **The label is also a file** (`high`, retail discs). Each root in
//!    \[8] ends with a file named `Disc label`, type tag `*lbl`, 0x84 bytes
//!    in one block, whose two copies start at volume blocks 0 and 225: the
//!    primary label and its first backup. Block 0 is therefore a valid
//!    start for a file copy. An earlier version of this parser rejected
//!    block 0 for every entry. That rule was project policy, not taken from
//!    \[1]\[2]\[3], and it discarded the whole directory. The sector index
//!    returns both the label and the file for such a block.
//!
//! # Known unknowns
//!
//! - [U-1068] — shipped use of interleaving, avatar high bits and cache extents.
//! - [U-1069] — noncanonical empty directories, label placement and copy recovery.
//!
//! # References
//!
//! 1. The 3DO Company, Portfolio OS vendor source at
//!    [bee7b0c8e4287083c73cb5497b658880c9e7af8e](https://github.com/trapexit/portfolio_os/tree/bee7b0c8e4287083c73cb5497b658880c9e7af8e).
//!    `src/filesystem/includes/discdata.h:15-97`,
//!    `src/filesystem/includes/filesystem.h:183-187,393-413`.
//! 2. Portfolio OS at the revision in \[1],
//!    `src/filesystem/MountFileSystem.c:435-515,674-746,771-794`,
//!    `src/filesystem/DirectoryAccess.c:171-246`.
//! 3. Portfolio OS at the revision in \[1],
//!    `src/filesystem/FileDriver.c:188-192,724-805,1202-1253,1284-1307`,
//!    `src/filesystem/layout.c:225-246,279-294,366-386,399-451,486-532,709-756`.
//! 4. The 3DO Company, Portfolio SDK,
//!    [3DO File System Interface](https://3dodev.com/documentation/development/opera/pf25/ppgfldr/pgsfldr/spg/3do_file_system_interface)
//!    and [CD-ROM Mastering Guide, Background and Overview](https://3dodev.com/documentation/development/opera/pf25/ppgfldr/smmfldr/cdmfldr/background_and_overview).
//! 5. `TopEmu`, [I-3DO-DISC #674](https://github.com/Tower-of-Power/topemu/issues/674)
//!    and [T-3DO-DBG2c #895](https://github.com/Tower-of-Power/topemu/issues/895).
//!    The current shared resolver is in `crates/top-content/src/disc/family.rs`.
//! 6. Ecma International, [ECMA-130, 2nd edition](https://ecma-international.org/publications-and-standards/standards/ecma-130/),
//!    §14 (Mode 1 payload), §§20–22 (track positions).
//! 7. trapexit, [3dt filesystem survey](https://github.com/trapexit/3dt/blob/165693605f3c49af7ad44c05237b875bc7e11c57/docs/filesystem.md),
//!    `docs/filesystem.md:45-94` (documentation read only).
//! 8. Root directories read from retail discs, by CHD SHA-1:
//!    06054a2a31eb20e488c4c9fbf933d29650aa8244 ("Pretty Soldier `SailorMoon`
//!    S (Japan)", entry at offset 0x390 of the root block) and
//!    8ef8e70e98f283c4a0dee069339c94a642f5e2c7 ("Road & Track Presents - The
//!    Need for Speed (USA, Europe)", offset 0x2c0).
//!
//! [U-1068]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1068-operafs-interleaving-and-cache.md
//! [U-1069]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1069-operafs-label-and-directory-recovery.md

use std::fmt::Write as _;

/// Optical Mode 1 user-data sector payload size in bytes.
pub const DEVICE_BLOCK_BYTES: u32 = 2048;
/// Optical Mode 1 user-data sector payload length as `usize`.
pub const DEVICE_BLOCK_LEN: usize = 2048;
/// Supported Opera version 1 volume block size in bytes.
pub const VOLUME_BLOCK_BYTES: u32 = 2048;
/// Encoded volume label size in bytes (`0x84`).
pub const VOLUME_LABEL_BYTES: usize = 0x84;
/// Volume label record type for version 1 CD volumes.
pub const LABEL_RECORD_TYPE: u8 = 0x01;
/// Five-byte volume label synchronization sequence (`0x5A` x 5).
pub const LABEL_SYNC: [u8; 5] = [0x5A; 5];
/// Supported read-only CD filesystem structure version.
pub const LABEL_VERSION: u8 = 0x01;
/// First backup volume label LBA relative to track 1 INDEX 01.
pub const FIRST_BACKUP_LABEL_LBA: u32 = 225;
/// Spacing in device blocks between consecutive backup volume labels.
pub const BACKUP_LABEL_STRIDE: u32 = 32_786;
/// Maximum number of backup label positions inspected per track.
pub const MAX_BACKUP_LABELS: u32 = 16;
/// Maximum active root avatar index in a volume label (`0..=7`).
pub const MAX_ROOT_AVATAR_INDEX: u32 = 7;
/// Maximum number of root avatar slots in a volume label.
pub const MAX_ROOT_AVATARS: usize = 8;
/// Maximum active avatar index in a regular directory entry (`0..=255`).
pub const MAX_ENTRY_AVATAR_INDEX: u32 = 255;
/// Mastering sentinel written before avatars are populated.
pub const UNPOPULATED_AVATAR_INDEX: u32 = u32::MAX;
/// Mask for the volume-block number in an avatar word (low 24 bits).
pub const AVATAR_BLOCK_MASK: u32 = 0x00FF_FFFF;
/// Directory block header size in bytes (`0x14`).
pub const DIR_HEADER_BYTES: usize = 0x14;
/// Fixed prefix size of a directory entry in bytes (`0x44`), before avatar words.
pub const DIR_ENTRY_FIXED_BYTES: usize = 0x44;
/// Size of one avatar word in bytes.
pub const AVATAR_WORD_BYTES: usize = 4;
/// Fixed width in bytes of volume comment, volume name, and entry filename fields.
pub const NAME_FIELD_BYTES: usize = 32;

/// Entry flag: directory record.
pub const FLAG_DIRECTORY: u32 = 0x0000_0001;
/// Entry flag: read-only record.
pub const FLAG_READ_ONLY: u32 = 0x0000_0002;
/// Entry flag: reserved for filesystem use.
pub const FLAG_FS_RESERVED: u32 = 0x0000_0004;
/// Entry flag: directory scan capability.
pub const FLAG_DIR_SCAN: u32 = 0x0000_0008;
/// Entry flag: directory entry lookup capability.
pub const FLAG_DIR_LOOKUP: u32 = 0x0000_0020;
/// Entry flag: final record in this directory block.
pub const FLAG_LAST_IN_BLOCK: u32 = 0x4000_0000;
/// Entry flag: final record in this directory.
pub const FLAG_LAST_IN_DIR: u32 = 0x8000_0000;

/// Maximum directory logical block size accepted (64 KiB = 32 volume blocks).
pub const MAX_DIR_BLOCK_BYTES: u32 = 32 * VOLUME_BLOCK_BYTES;
/// Maximum directory blocks walked in a single directory chain.
pub const MAX_DIR_CHAIN_BLOCKS: usize = 256;
/// Maximum entries parsed in a single directory chain.
pub const MAX_DIR_ENTRIES: usize = 4096;
/// Maximum subdirectory recursion depth for read-only indexing.
pub const MAX_TREE_DEPTH: usize = 32;
/// Maximum directories visited during read-only indexing.
pub const MAX_INDEXED_DIRS: usize = 512;
/// Maximum entries recorded during read-only indexing.
pub const MAX_INDEXED_ENTRIES: usize = 16_384;

/// Where a validated Opera volume label was found relative to track 1 INDEX 01.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OperaLabelProvenance {
    /// Primary volume label at volume block 0.
    Primary,
    /// Backup volume label at `lba` (`225 + k * 32786`).
    Backup { lba: u32 },
}

impl OperaLabelProvenance {
    /// Volume-relative LBA where this label resides.
    #[must_use]
    pub const fn lba(self) -> u32 {
        match self {
            Self::Primary => 0,
            Self::Backup { lba } => lba,
        }
    }
}

/// One active avatar word decoded from a volume label or directory entry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OperaAvatar {
    /// Low 24-bit volume-block start address (`raw & 0x00FF_FFFF`).
    pub block: u32,
    /// High-byte runtime flaw preference (`raw >> 24`).
    pub flaw_preference: u8,
}

impl OperaAvatar {
    #[must_use]
    const fn from_raw(raw: u32) -> Self {
        Self {
            block: raw & AVATAR_BLOCK_MASK,
            flaw_preference: raw.to_be_bytes()[0],
        }
    }
}

/// Parsed and geometry-checked version-1 Opera volume label, prior to root-chain validation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OperaVolumeLabel {
    pub provenance: OperaLabelProvenance,
    pub flags: u8,
    pub comment: Vec<u8>,
    pub name: Vec<u8>,
    pub volume_id: u32,
    pub block_size: u32,
    pub block_count: u32,
    pub root_id: u32,
    pub root_block_count: u32,
    pub root_block_size: u32,
    pub root_avatars: Vec<OperaAvatar>,
}

/// Validated summary of a version-1 Opera volume with a coherent root directory chain.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OperaVolumeSummary {
    pub provenance: OperaLabelProvenance,
    pub flags: u8,
    pub comment: Vec<u8>,
    pub name: Vec<u8>,
    pub volume_id: u32,
    pub block_size: u32,
    pub block_count: u32,
    pub root_id: u32,
    pub root_block_count: u32,
    pub root_block_size: u32,
    pub root_avatars: Vec<OperaAvatar>,
    /// Index into `root_avatars` of the validated root directory copy.
    pub selected_root_avatar: usize,
    /// Number of validated entries in the selected root directory chain.
    pub root_entry_count: usize,
}

impl OperaVolumeSummary {
    /// Display-safe volume name with path separators and control bytes escaped.
    #[must_use]
    pub fn display_name(&self) -> String {
        escape_name(&self.name)
    }

    /// Display-safe volume comment with path separators and control bytes escaped.
    #[must_use]
    pub fn display_comment(&self) -> String {
        escape_name(&self.comment)
    }
}

/// Diagnostic evidence recorded while probing for a version-1 Opera volume.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OperaDiagnostic {
    /// Label candidate had an invalid record type (expected `0x01`).
    InvalidRecordType { lba: u32, found: u8 },
    /// Label candidate had a corrupted synchronization sequence (expected five `0x5A` bytes).
    InvalidSync { lba: u32 },
    /// Label candidate used an unsupported structure version (expected `0x01`).
    UnsupportedVersion { lba: u32, found: u8 },
    /// Label declared an unsupported volume block size (expected `2048`).
    InvalidVolumeBlockSize { lba: u32, block_size: u32 },
    /// Label declared zero blocks or more blocks than the readable data track.
    VolumeOutOfBounds {
        lba: u32,
        volume_blocks: u32,
        track_blocks: u32,
    },
    /// Label declared invalid root directory block count or block size.
    InvalidRootGeometry {
        lba: u32,
        root_block_count: u32,
        root_block_size: u32,
    },
    /// Label declared an out-of-range last root avatar index (must be `0..=7`).
    InvalidRootAvatarCount { lba: u32, last_index: u32 },
    /// An active root avatar was zero, overlapped the label, or exceeded volume bounds.
    RootAvatarOutOfBounds {
        lba: u32,
        avatar_index: u8,
        block: u32,
    },
    /// Directory block header offsets were misaligned or out of bounds.
    MalformedDirectoryBlock { block: u32 },
    /// Directory chain had a negative nonterminal, out-of-bounds, or contradictory link.
    InvalidDirectoryLink { block: u32, target: i32 },
    /// Directory chain looped back to a visited block or exceeded traversal bounds.
    DirectoryCycle { block: u32 },
    /// Directory block reached `first_unused` without a valid end-of-block/directory flag.
    UnterminatedDirectoryBlock { block: u32 },
    /// Directory entry did not fit before `first_unused`.
    EntryOutOfBounds { block: u32, offset: u32 },
    /// Directory entry had an empty name field.
    EmptyEntryName { block: u32, offset: u32 },
    /// Directory entry declared an invalid or unpopulated avatar count.
    InvalidEntryAvatarCount {
        block: u32,
        offset: u32,
        last_index: u32,
    },
    /// Directory entry had invalid block size, interleave, or byte length exceeding allocation.
    InvalidEntryGeometry { block: u32, offset: u32 },
    /// Directory entry avatar exceeded volume bounds, or a subdirectory's was zero.
    EntryAvatarOutOfBounds {
        block: u32,
        offset: u32,
        avatar_index: u16,
        avatar_block: u32,
    },
    /// Multiple plausible Opera labels disagreed on volume or root geometry.
    ///
    /// When no valid primary label exists and two backup labels disagree,
    /// `primary_lba` holds the first accepted label's LBA and `backup_lba`
    /// holds the second.
    ConflictingLabels { primary_lba: u32, backup_lba: u32 },
}

/// Outcome of probing a data track for a version-1 Opera volume.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct OperaProbe {
    pub volume: Option<OperaVolumeSummary>,
    pub diagnostics: Vec<OperaDiagnostic>,
}

impl OperaProbe {
    /// Returns `true` when an unambiguous, coherent version-1 Opera volume was validated.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        self.volume.is_some()
    }
}

/// One validated directory entry parsed from a directory block chain.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OperaDirectoryEntry {
    pub flags: u32,
    pub id: u32,
    pub file_type: [u8; 4],
    pub block_size: u32,
    pub byte_length: u32,
    pub block_count: u32,
    pub burst: u32,
    pub gap: u32,
    /// Raw bounded filename bytes trimmed at the first NUL byte.
    pub name: Vec<u8>,
    pub avatars: Vec<OperaAvatar>,
}

impl OperaDirectoryEntry {
    /// Returns `true` when this record represents a subdirectory.
    #[must_use]
    pub const fn is_directory(&self) -> bool {
        self.flags & FLAG_DIRECTORY != 0
    }

    /// Big-endian 32-bit file type tag.
    #[must_use]
    pub const fn file_type_u32(&self) -> u32 {
        u32::from_be_bytes(self.file_type)
    }

    /// Display-safe filename with path separators and control bytes escaped.
    #[must_use]
    pub fn display_name(&self) -> String {
        escape_name(&self.name)
    }
}

/// Role of a sector matched inside an indexed Opera volume.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OperaSectorRole {
    /// Primary or backup volume label sector.
    VolumeLabel,
    /// Directory block metadata sector.
    Directory,
    /// Occupied logical file bytes.
    FileData,
    /// Allocated file block padding beyond `byte_length`.
    FilePadding,
}

/// One sector-to-path provenance hit returned by [`OperaIndex::query_sector`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OperaSectorMatch {
    /// Guest path rooted at `"/"` within this volume.
    pub path: String,
    pub role: OperaSectorRole,
    pub avatar_index: usize,
    /// Logical byte offset within the file or directory (0 for volume labels).
    pub logical_offset: u64,
    /// Number of bytes within this 2048-byte sector belonging to this match.
    pub byte_len: u32,
    /// `true` when derived from an interleaved layout whose shipped use is tracked in U-1068.
    pub interleaved_uncertain: bool,
}

#[derive(Clone, Debug)]
struct IndexedExtent {
    path: String,
    is_dir: bool,
    block_size: u32,
    byte_length: u32,
    block_count: u32,
    burst: u32,
    gap: u32,
    avatars: Vec<OperaAvatar>,
}

/// Bounded read-only directory and sector-to-path index for a validated Opera volume.
#[derive(Clone, Debug)]
pub struct OperaIndex {
    volume_block_size: u32,
    volume_block_count: u32,
    label_lba: u32,
    extents: Vec<IndexedExtent>,
    truncated: bool,
}

impl OperaIndex {
    /// Build a bounded read-only sector-to-path index from a validated [`OperaVolumeSummary`].
    ///
    /// Stops recursion on reused ancestor extents and enforces strict depth,
    /// directory count, and entry count caps so malformed trees cannot blow up
    /// memory or time.
    ///
    /// # Errors
    /// Propagates host sector read errors from `read`.
    pub fn build<E>(
        summary: &OperaVolumeSummary,
        mut read: impl FnMut(u32) -> Result<[u8; DEVICE_BLOCK_LEN], E>,
    ) -> Result<Self, E> {
        let mut index = Self {
            volume_block_size: summary.block_size,
            volume_block_count: summary.block_count,
            label_lba: summary.provenance.lba(),
            extents: Vec::new(),
            truncated: false,
        };
        let root_byte_len = summary
            .root_block_count
            .saturating_mul(summary.root_block_size);
        index.extents.push(IndexedExtent {
            path: "/".to_owned(),
            is_dir: true,
            block_size: summary.root_block_size,
            byte_length: root_byte_len,
            block_count: summary.root_block_count,
            burst: 1,
            gap: 0,
            avatars: summary.root_avatars.clone(),
        });

        let mut visited_dirs = 0usize;
        let mut ancestors = Vec::new();
        if let Some(root_avatar) = summary.root_avatars.get(summary.selected_root_avatar) {
            let dir_spec = DirectorySpec {
                volume_block_size: summary.block_size,
                volume_block_count: summary.block_count,
                dir_block_size: summary.root_block_size,
                dir_block_count: summary.root_block_count,
            };
            if let DirOutcome::Valid(entries) =
                validate_directory_chain(root_avatar.block, dir_spec, &mut read)?
            {
                ancestors.push((
                    root_avatar.block,
                    summary.root_block_count,
                    summary.root_block_size,
                ));
                index.walk_entries("", entries, 0, &mut visited_dirs, &mut ancestors, &mut read)?;
            }
        }
        Ok(index)
    }

    /// Returns `true` if indexing stopped early because a traversal cap was reached.
    #[must_use]
    pub const fn is_truncated(&self) -> bool {
        self.truncated
    }

    /// Number of indexed file and directory extents (including the root directory).
    #[must_use]
    pub fn extent_count(&self) -> usize {
        self.extents.len()
    }

    /// Query every verified provenance match intersecting volume sector `lba`.
    ///
    /// Returns an empty vector for free/unallocated or out-of-volume sectors.
    /// Shared or overlapping extents produce multiple matches; identical hits
    /// are deduplicated.
    #[must_use]
    pub fn query_sector(&self, lba: u32) -> Vec<OperaSectorMatch> {
        let mut matches = Vec::new();
        if lba >= self.volume_block_count {
            return matches;
        }
        if lba == self.label_lba {
            push_unique(
                &mut matches,
                OperaSectorMatch {
                    path: "/".to_owned(),
                    role: OperaSectorRole::VolumeLabel,
                    avatar_index: 0,
                    logical_offset: 0,
                    byte_len: self.volume_block_size,
                    interleaved_uncertain: false,
                },
            );
        }
        for extent in &self.extents {
            self.match_extent(lba, extent, &mut matches);
        }
        matches
    }

    fn walk_entries<E>(
        &mut self,
        parent_path: &str,
        entries: Vec<OperaDirectoryEntry>,
        depth: usize,
        visited_dirs: &mut usize,
        ancestors: &mut Vec<(u32, u32, u32)>,
        read: &mut impl FnMut(u32) -> Result<[u8; DEVICE_BLOCK_LEN], E>,
    ) -> Result<(), E> {
        if *visited_dirs >= MAX_INDEXED_DIRS {
            self.truncated = true;
            return Ok(());
        }
        *visited_dirs += 1;

        for entry in entries {
            if self.extents.len() >= MAX_INDEXED_ENTRIES {
                self.truncated = true;
                return Ok(());
            }
            let escaped = entry.display_name();
            let path = if parent_path.is_empty() {
                format!("/{escaped}")
            } else {
                format!("{parent_path}/{escaped}")
            };
            let is_dir = entry.is_directory();
            self.extents.push(IndexedExtent {
                path: path.clone(),
                is_dir,
                block_size: entry.block_size,
                byte_length: entry.byte_length,
                block_count: entry.block_count,
                burst: entry.burst,
                gap: entry.gap,
                avatars: entry.avatars.clone(),
            });
            if !is_dir {
                continue;
            }
            if depth >= MAX_TREE_DEPTH {
                self.truncated = true;
                continue;
            }
            let child_spec = DirectorySpec {
                volume_block_size: self.volume_block_size,
                volume_block_count: self.volume_block_count,
                dir_block_size: entry.block_size,
                dir_block_count: entry.block_count,
            };
            for avatar in &entry.avatars {
                let key = (avatar.block, entry.block_count, entry.block_size);
                if ancestors.contains(&key) {
                    continue;
                }
                if let DirOutcome::Valid(child_entries) =
                    validate_directory_chain(avatar.block, child_spec, read)?
                {
                    ancestors.push(key);
                    self.walk_entries(
                        &path,
                        child_entries,
                        depth + 1,
                        visited_dirs,
                        ancestors,
                        read,
                    )?;
                    ancestors.pop();
                    break;
                }
            }
        }
        Ok(())
    }

    fn match_extent(&self, lba: u32, extent: &IndexedExtent, out: &mut Vec<OperaSectorMatch>) {
        if extent.block_count == 0 || self.volume_block_size == 0 {
            return;
        }
        let vol_per_entry = u64::from(extent.block_size / self.volume_block_size);
        if vol_per_entry == 0 {
            return;
        }
        for (avatar_index, avatar) in extent.avatars.iter().enumerate() {
            let Some((logical_offset, interleaved_uncertain)) = logical_offset_for_avatar(
                lba,
                avatar.block,
                extent,
                self.volume_block_size,
                vol_per_entry,
            ) else {
                continue;
            };
            if extent.is_dir {
                push_unique(
                    out,
                    OperaSectorMatch {
                        path: extent.path.clone(),
                        role: OperaSectorRole::Directory,
                        avatar_index,
                        logical_offset,
                        byte_len: self.volume_block_size,
                        interleaved_uncertain,
                    },
                );
                continue;
            }
            self.push_file_matches(
                out,
                &extent.path,
                avatar_index,
                logical_offset,
                u64::from(extent.byte_length),
                interleaved_uncertain,
            );
        }
    }

    fn push_file_matches(
        &self,
        out: &mut Vec<OperaSectorMatch>,
        path: &str,
        avatar_index: usize,
        logical_offset: u64,
        byte_length: u64,
        interleaved_uncertain: bool,
    ) {
        let sector_bytes = u64::from(self.volume_block_size);
        if logical_offset < byte_length {
            let occupied = (byte_length - logical_offset).min(sector_bytes);
            if let Ok(occupied_u32) = u32::try_from(occupied) {
                push_unique(
                    out,
                    OperaSectorMatch {
                        path: path.to_owned(),
                        role: OperaSectorRole::FileData,
                        avatar_index,
                        logical_offset,
                        byte_len: occupied_u32,
                        interleaved_uncertain,
                    },
                );
            }
            if occupied < sector_bytes {
                let padding = sector_bytes - occupied;
                if let Ok(padding_u32) = u32::try_from(padding) {
                    push_unique(
                        out,
                        OperaSectorMatch {
                            path: path.to_owned(),
                            role: OperaSectorRole::FilePadding,
                            avatar_index,
                            logical_offset: logical_offset + occupied,
                            byte_len: padding_u32,
                            interleaved_uncertain,
                        },
                    );
                }
            }
        } else {
            push_unique(
                out,
                OperaSectorMatch {
                    path: path.to_owned(),
                    role: OperaSectorRole::FilePadding,
                    avatar_index,
                    logical_offset,
                    byte_len: self.volume_block_size,
                    interleaved_uncertain,
                },
            );
        }
    }
}

fn logical_offset_for_avatar(
    lba: u32,
    avatar_block: u32,
    extent: &IndexedExtent,
    volume_block_size: u32,
    vol_per_entry: u64,
) -> Option<(u64, bool)> {
    if lba < avatar_block {
        return None;
    }
    let rel_vol = u64::from(lba - avatar_block);
    let phys_entry_block = rel_vol / vol_per_entry;
    let sub_vol = rel_vol % vol_per_entry;
    let (logical_block, interleaved_uncertain) = if extent.gap == 0 {
        if phys_entry_block >= u64::from(extent.block_count) {
            return None;
        }
        (phys_entry_block, false)
    } else {
        if extent.burst == 0 {
            return None;
        }
        let burst = u64::from(extent.burst);
        let stride = burst.checked_add(u64::from(extent.gap))?;
        let group = phys_entry_block / stride;
        let in_group = phys_entry_block % stride;
        if in_group >= burst {
            // Gap blocks carry no ownership for this avatar.
            return None;
        }
        let logical = group.checked_mul(burst)?.checked_add(in_group)?;
        if logical >= u64::from(extent.block_count) {
            return None;
        }
        (logical, true)
    };
    let logical_offset = logical_block
        .checked_mul(u64::from(extent.block_size))?
        .checked_add(sub_vol.checked_mul(u64::from(volume_block_size))?)?;
    Some((logical_offset, interleaved_uncertain))
}

fn push_unique(out: &mut Vec<OperaSectorMatch>, item: OperaSectorMatch) {
    if !out.contains(&item) {
        out.push(item);
    }
}

/// Format bounded Opera name or comment bytes for display or guest paths,
/// escaping path separators (`/` and `\`), `%`, ASCII controls, and non-ASCII bytes.
#[must_use]
pub fn escape_name(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &byte in bytes {
        if (0x20..=0x7E).contains(&byte) && !matches!(byte, b'/' | b'\\' | b'%') {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// Parse and validate a version-1 Opera volume label from `sector` at volume-relative `lba`.
///
/// # Errors
/// Returns a structured [`OperaDiagnostic`] when the header magic, version,
/// block geometry, volume bounds, or active root avatars are invalid.
///
/// # Panics
/// Never panics: all slice accesses are guarded by the `VOLUME_LABEL_BYTES`
/// (`0x84`) length check, and `root_block_size / block_size` is guarded by
/// `block_size == DEVICE_BLOCK_LEN` (`2048`).
pub fn parse_volume_label(
    sector: &[u8],
    lba: u32,
    track_blocks: u32,
) -> Result<OperaVolumeLabel, OperaDiagnostic> {
    if sector.len() < VOLUME_LABEL_BYTES {
        return Err(OperaDiagnostic::InvalidSync { lba });
    }
    let record_type = sector[0x00];
    let sync = &sector[0x01..0x06];
    let version = sector[0x06];
    if sync != LABEL_SYNC {
        return Err(OperaDiagnostic::InvalidSync { lba });
    }
    if record_type != LABEL_RECORD_TYPE {
        return Err(OperaDiagnostic::InvalidRecordType {
            lba,
            found: record_type,
        });
    }
    if version != LABEL_VERSION {
        return Err(OperaDiagnostic::UnsupportedVersion {
            lba,
            found: version,
        });
    }

    let block_size = be_u32(sector, 0x4C);
    let block_count = be_u32(sector, 0x50);
    let root_block_count = be_u32(sector, 0x58);
    let root_block_size = be_u32(sector, 0x5C);
    let last_root_avatar = be_u32(sector, 0x60);

    if block_size != VOLUME_BLOCK_BYTES {
        return Err(OperaDiagnostic::InvalidVolumeBlockSize { lba, block_size });
    }
    if block_count == 0 || block_count > track_blocks || lba >= block_count {
        return Err(OperaDiagnostic::VolumeOutOfBounds {
            lba,
            volume_blocks: block_count,
            track_blocks,
        });
    }
    if root_block_count == 0
        || root_block_size == 0
        || !root_block_size.is_multiple_of(block_size)
        || root_block_size > MAX_DIR_BLOCK_BYTES
    {
        return Err(OperaDiagnostic::InvalidRootGeometry {
            lba,
            root_block_count,
            root_block_size,
        });
    }
    let vol_blocks_per_root = u64::from(root_block_size / block_size);
    let Some(root_vol_blocks) = u64::from(root_block_count).checked_mul(vol_blocks_per_root) else {
        return Err(OperaDiagnostic::InvalidRootGeometry {
            lba,
            root_block_count,
            root_block_size,
        });
    };
    if root_vol_blocks == 0 || root_vol_blocks > u64::from(block_count) {
        return Err(OperaDiagnostic::InvalidRootGeometry {
            lba,
            root_block_count,
            root_block_size,
        });
    }
    let root_avatars =
        parse_root_avatars(sector, lba, block_count, root_vol_blocks, last_root_avatar)?;

    let provenance = if lba == 0 {
        OperaLabelProvenance::Primary
    } else {
        OperaLabelProvenance::Backup { lba }
    };
    Ok(OperaVolumeLabel {
        provenance,
        flags: sector[0x07],
        comment: trim_nul(&sector[0x08..0x28]),
        name: trim_nul(&sector[0x28..0x48]),
        volume_id: be_u32(sector, 0x48),
        block_size,
        block_count,
        root_id: be_u32(sector, 0x54),
        root_block_count,
        root_block_size,
        root_avatars,
    })
}

fn parse_root_avatars(
    sector: &[u8],
    lba: u32,
    block_count: u32,
    root_vol_blocks: u64,
    last_root_avatar: u32,
) -> Result<Vec<OperaAvatar>, OperaDiagnostic> {
    if last_root_avatar > MAX_ROOT_AVATAR_INDEX {
        return Err(OperaDiagnostic::InvalidRootAvatarCount {
            lba,
            last_index: last_root_avatar,
        });
    }
    let avatar_count = usize::try_from(last_root_avatar).unwrap_or(MAX_ROOT_AVATARS - 1) + 1;
    let mut root_avatars = Vec::with_capacity(avatar_count);
    let lba_u64 = u64::from(lba);
    let vol_blocks_u64 = u64::from(block_count);
    for index in 0..avatar_count {
        let raw = be_u32(sector, 0x64 + index * AVATAR_WORD_BYTES);
        let avatar = OperaAvatar::from_raw(raw);
        let start = u64::from(avatar.block);
        let Some(end) = start.checked_add(root_vol_blocks) else {
            return Err(OperaDiagnostic::RootAvatarOutOfBounds {
                lba,
                avatar_index: u8::try_from(index).unwrap_or(u8::MAX),
                block: avatar.block,
            });
        };
        let overlaps_label = lba_u64 >= start && lba_u64 < end;
        if avatar.block == 0 || end > vol_blocks_u64 || overlaps_label {
            return Err(OperaDiagnostic::RootAvatarOutOfBounds {
                lba,
                avatar_index: u8::try_from(index).unwrap_or(u8::MAX),
                block: avatar.block,
            });
        }
        root_avatars.push(avatar);
    }
    Ok(root_avatars)
}

/// Probe a normalized Mode 1 data track (2048-byte user payloads relative to
/// track 1 INDEX 01) for a valid version-1 Opera volume.
///
/// Inspects volume block 0 and defined backup positions (`225 + k * 32786`),
/// validates volume geometry and at least one coherent root directory chain,
/// and rejects conflicting plausible labels.
///
/// # Errors
/// Propagates host sector read errors from `read`.
pub fn probe_track<E>(
    track_blocks: u32,
    mut read: impl FnMut(u32) -> Result<[u8; DEVICE_BLOCK_LEN], E>,
) -> Result<OperaProbe, E> {
    if track_blocks == 0 {
        return Ok(OperaProbe::default());
    }
    let sector0 = read(0)?;
    probe_with_sector0(track_blocks, &sector0, read)
}

struct ProbeState {
    accepted: Option<OperaVolumeSummary>,
    conflict: bool,
    diagnostics: Vec<OperaDiagnostic>,
}

/// Probe a normalized Mode 1 data track reusing an already-read sector 0.
///
/// # Errors
/// Propagates host sector read errors from `read`.
pub(super) fn probe_with_sector0<E>(
    track_blocks: u32,
    sector0: &[u8; DEVICE_BLOCK_LEN],
    mut read: impl FnMut(u32) -> Result<[u8; DEVICE_BLOCK_LEN], E>,
) -> Result<OperaProbe, E> {
    if track_blocks == 0 {
        return Ok(OperaProbe::default());
    }
    let mut state = ProbeState {
        accepted: None,
        conflict: false,
        diagnostics: Vec::new(),
    };

    inspect_candidate(0, sector0, track_blocks, &mut read, &mut state)?;

    for k in 0..MAX_BACKUP_LABELS {
        let Some(offset) = k.checked_mul(BACKUP_LABEL_STRIDE) else {
            break;
        };
        let Some(lba) = FIRST_BACKUP_LABEL_LBA.checked_add(offset) else {
            break;
        };
        if lba >= track_blocks {
            break;
        }
        let sector = read(lba)?;
        inspect_candidate(lba, &sector, track_blocks, &mut read, &mut state)?;
    }

    Ok(OperaProbe {
        volume: if state.conflict { None } else { state.accepted },
        diagnostics: state.diagnostics,
    })
}

fn inspect_candidate<E>(
    lba: u32,
    sector: &[u8; DEVICE_BLOCK_LEN],
    track_blocks: u32,
    read: &mut impl FnMut(u32) -> Result<[u8; DEVICE_BLOCK_LEN], E>,
    state: &mut ProbeState,
) -> Result<(), E> {
    if !looks_like_label(sector) {
        return Ok(());
    }

    let label = match parse_volume_label(sector, lba, track_blocks) {
        Ok(label) => label,
        Err(diag) => {
            state.diagnostics.push(diag);
            return Ok(());
        }
    };

    let dir_spec = DirectorySpec {
        volume_block_size: label.block_size,
        volume_block_count: label.block_count,
        dir_block_size: label.root_block_size,
        dir_block_count: label.root_block_count,
    };

    let mut avatar_diags = Vec::new();
    let mut validated: Option<(usize, usize)> = None;
    for (index, avatar) in label.root_avatars.iter().enumerate() {
        match validate_directory_chain(avatar.block, dir_spec, read)? {
            DirOutcome::Valid(entries) => {
                validated = Some((index, entries.len()));
                break;
            }
            DirOutcome::Invalid(diag) => avatar_diags.push(diag),
        }
    }

    let Some((selected_root_avatar, root_entry_count)) = validated else {
        state.diagnostics.extend(avatar_diags);
        return Ok(());
    };

    let summary = OperaVolumeSummary {
        provenance: label.provenance,
        flags: label.flags,
        comment: label.comment,
        name: label.name,
        volume_id: label.volume_id,
        block_size: label.block_size,
        block_count: label.block_count,
        root_id: label.root_id,
        root_block_count: label.root_block_count,
        root_block_size: label.root_block_size,
        root_avatars: label.root_avatars,
        selected_root_avatar,
        root_entry_count,
    };

    if let Some(first) = state.accepted.as_ref() {
        if !same_volume_geometry(first, &summary) {
            state.conflict = true;
            state.diagnostics.push(OperaDiagnostic::ConflictingLabels {
                primary_lba: first.provenance.lba(),
                backup_lba: lba,
            });
        }
    } else {
        state.accepted = Some(summary);
    }
    Ok(())
}

fn looks_like_label(sector: &[u8; DEVICE_BLOCK_LEN]) -> bool {
    if sector[0x01..0x06] == LABEL_SYNC {
        return true;
    }
    if sector[0x00] == LABEL_RECORD_TYPE && sector[0x06] == LABEL_VERSION {
        let sync_matches = sector[0x01..0x06]
            .iter()
            .map(|&byte| usize::from(byte == 0x5A))
            .sum::<usize>();
        if sync_matches >= 3 {
            return true;
        }
        let block_size = be_u32(sector, 0x4C);
        let block_count = be_u32(sector, 0x50);
        let root_block_count = be_u32(sector, 0x58);
        let root_block_size = be_u32(sector, 0x5C);
        if block_size == VOLUME_BLOCK_BYTES
            && root_block_size == VOLUME_BLOCK_BYTES
            && block_count > 0
            && root_block_count > 0
        {
            return true;
        }
    }
    false
}

fn same_volume_geometry(a: &OperaVolumeSummary, b: &OperaVolumeSummary) -> bool {
    a.volume_id == b.volume_id
        && a.block_size == b.block_size
        && a.block_count == b.block_count
        && a.root_id == b.root_id
        && a.root_block_count == b.root_block_count
        && a.root_block_size == b.root_block_size
        && a.root_avatars == b.root_avatars
}

#[derive(Clone, Copy)]
struct DirectorySpec {
    volume_block_size: u32,
    volume_block_count: u32,
    dir_block_size: u32,
    dir_block_count: u32,
}

enum DirOutcome {
    Valid(Vec<OperaDirectoryEntry>),
    Invalid(OperaDiagnostic),
}

#[allow(clippy::too_many_lines)] // Single-pass bounded directory chain validation.
fn validate_directory_chain<E>(
    avatar_start: u32,
    spec: DirectorySpec,
    read: &mut impl FnMut(u32) -> Result<[u8; DEVICE_BLOCK_LEN], E>,
) -> Result<DirOutcome, E> {
    let vol_blocks_per_dir = spec.dir_block_size / spec.volume_block_size;
    let Ok(dir_block_len) = usize::try_from(spec.dir_block_size) else {
        return Ok(DirOutcome::Invalid(
            OperaDiagnostic::MalformedDirectoryBlock { block: 0 },
        ));
    };
    let mut block_buf = vec![0u8; dir_block_len];
    let mut visited = Vec::new();
    let mut entries = Vec::new();

    let mut current_block = 0u32;
    let mut expected_prev = -1i32;

    loop {
        if visited.len() >= MAX_DIR_CHAIN_BLOCKS || visited.contains(&current_block) {
            return Ok(DirOutcome::Invalid(OperaDiagnostic::DirectoryCycle {
                block: current_block,
            }));
        }
        visited.push(current_block);

        if let Some(diag) = read_directory_block(
            avatar_start,
            current_block,
            vol_blocks_per_dir,
            spec.volume_block_count,
            &mut block_buf,
            read,
        )? {
            return Ok(DirOutcome::Invalid(diag));
        }

        let next_block = be_i32(&block_buf, 0x00);
        let prev_block = be_i32(&block_buf, 0x04);
        let _dir_flags = be_u32(&block_buf, 0x08);
        let first_unused = be_u32(&block_buf, 0x0C);
        let first_entry = be_u32(&block_buf, 0x10);

        if prev_block != expected_prev {
            return Ok(DirOutcome::Invalid(OperaDiagnostic::InvalidDirectoryLink {
                block: current_block,
                target: prev_block,
            }));
        }
        let next_valid = next_block == -1
            || u32::try_from(next_block).is_ok_and(|target| target < spec.dir_block_count);
        if !next_valid {
            return Ok(DirOutcome::Invalid(OperaDiagnostic::InvalidDirectoryLink {
                block: current_block,
                target: next_block,
            }));
        }

        let header_bytes_u32 = u32::try_from(DIR_HEADER_BYTES).unwrap_or(0x14);
        if first_entry < header_bytes_u32
            || first_entry > first_unused
            || first_unused > spec.dir_block_size
            || !first_entry.is_multiple_of(4)
            || !first_unused.is_multiple_of(4)
        {
            return Ok(DirOutcome::Invalid(
                OperaDiagnostic::MalformedDirectoryBlock {
                    block: current_block,
                },
            ));
        }

        if first_entry == first_unused {
            if current_block == 0 && next_block == -1 {
                return Ok(DirOutcome::Valid(entries));
            }
            return Ok(DirOutcome::Invalid(
                OperaDiagnostic::MalformedDirectoryBlock {
                    block: current_block,
                },
            ));
        }

        let Ok(mut offset) = usize::try_from(first_entry) else {
            return Ok(DirOutcome::Invalid(
                OperaDiagnostic::MalformedDirectoryBlock {
                    block: current_block,
                },
            ));
        };
        let Ok(end) = usize::try_from(first_unused) else {
            return Ok(DirOutcome::Invalid(
                OperaDiagnostic::MalformedDirectoryBlock {
                    block: current_block,
                },
            ));
        };

        let mut dir_done = false;
        let mut block_done = false;

        while offset < end {
            let offset_u32 = u32::try_from(offset).unwrap_or(u32::MAX);
            if entries.len() >= MAX_DIR_ENTRIES {
                return Ok(DirOutcome::Invalid(OperaDiagnostic::EntryOutOfBounds {
                    block: current_block,
                    offset: offset_u32,
                }));
            }
            let Some(fixed_end) = offset.checked_add(DIR_ENTRY_FIXED_BYTES) else {
                return Ok(DirOutcome::Invalid(OperaDiagnostic::EntryOutOfBounds {
                    block: current_block,
                    offset: offset_u32,
                }));
            };
            if fixed_end > end {
                return Ok(DirOutcome::Invalid(OperaDiagnostic::EntryOutOfBounds {
                    block: current_block,
                    offset: offset_u32,
                }));
            }

            let (entry, entry_size) = match parse_directory_entry(
                &block_buf,
                offset,
                end,
                current_block,
                spec.volume_block_size,
                spec.volume_block_count,
            ) {
                Ok(parsed) => parsed,
                Err(diag) => return Ok(DirOutcome::Invalid(diag)),
            };

            let flags = entry.flags;
            entries.push(entry);
            offset += entry_size;

            let last_in_dir = flags & FLAG_LAST_IN_DIR != 0;
            let last_in_block = flags & FLAG_LAST_IN_BLOCK != 0;
            if last_in_dir {
                if next_block != -1 {
                    return Ok(DirOutcome::Invalid(OperaDiagnostic::InvalidDirectoryLink {
                        block: current_block,
                        target: next_block,
                    }));
                }
                dir_done = true;
                block_done = true;
                break;
            }
            if last_in_block {
                if next_block == -1 {
                    return Ok(DirOutcome::Invalid(OperaDiagnostic::InvalidDirectoryLink {
                        block: current_block,
                        target: next_block,
                    }));
                }
                block_done = true;
                break;
            }
        }

        if !block_done {
            return Ok(DirOutcome::Invalid(
                OperaDiagnostic::UnterminatedDirectoryBlock {
                    block: current_block,
                },
            ));
        }
        if dir_done {
            return Ok(DirOutcome::Valid(entries));
        }

        let Ok(next_u32) = u32::try_from(next_block) else {
            return Ok(DirOutcome::Invalid(OperaDiagnostic::InvalidDirectoryLink {
                block: current_block,
                target: next_block,
            }));
        };
        let Ok(prev_i32) = i32::try_from(current_block) else {
            return Ok(DirOutcome::Invalid(OperaDiagnostic::InvalidDirectoryLink {
                block: current_block,
                target: next_block,
            }));
        };
        expected_prev = prev_i32;
        current_block = next_u32;
    }
}

fn read_directory_block<E>(
    avatar_start: u32,
    current_block: u32,
    vol_blocks_per_dir: u32,
    volume_block_count: u32,
    block_buf: &mut [u8],
    read: &mut impl FnMut(u32) -> Result<[u8; DEVICE_BLOCK_LEN], E>,
) -> Result<Option<OperaDiagnostic>, E> {
    let Some(base_lba) = current_block
        .checked_mul(vol_blocks_per_dir)
        .and_then(|rel| avatar_start.checked_add(rel))
    else {
        return Ok(Some(OperaDiagnostic::MalformedDirectoryBlock {
            block: current_block,
        }));
    };
    let Some(end_lba) = base_lba.checked_add(vol_blocks_per_dir) else {
        return Ok(Some(OperaDiagnostic::MalformedDirectoryBlock {
            block: current_block,
        }));
    };
    if end_lba > volume_block_count {
        return Ok(Some(OperaDiagnostic::MalformedDirectoryBlock {
            block: current_block,
        }));
    }
    for sub in 0..vol_blocks_per_dir {
        let sector = read(base_lba + sub)?;
        let Some(dst_start) = usize::try_from(sub)
            .ok()
            .and_then(|s| s.checked_mul(DEVICE_BLOCK_LEN))
        else {
            return Ok(Some(OperaDiagnostic::MalformedDirectoryBlock {
                block: current_block,
            }));
        };
        block_buf[dst_start..dst_start + DEVICE_BLOCK_LEN].copy_from_slice(&sector);
    }
    Ok(None)
}

fn parse_directory_entry(
    block_buf: &[u8],
    offset: usize,
    first_unused: usize,
    current_block: u32,
    volume_block_size: u32,
    volume_block_count: u32,
) -> Result<(OperaDirectoryEntry, usize), OperaDiagnostic> {
    let offset_u32 = u32::try_from(offset).unwrap_or(u32::MAX);
    let flags = be_u32(block_buf, offset);
    let id = be_u32(block_buf, offset + 0x04);
    let file_type = [
        block_buf[offset + 0x08],
        block_buf[offset + 0x09],
        block_buf[offset + 0x0A],
        block_buf[offset + 0x0B],
    ];
    let block_size = be_u32(block_buf, offset + 0x0C);
    let byte_length = be_u32(block_buf, offset + 0x10);
    let block_count = be_u32(block_buf, offset + 0x14);
    let burst = be_u32(block_buf, offset + 0x18);
    let gap = be_u32(block_buf, offset + 0x1C);
    let name = trim_nul(&block_buf[offset + 0x20..offset + 0x20 + NAME_FIELD_BYTES]);
    let last_avatar_index = be_u32(block_buf, offset + 0x40);
    let is_dir = flags & FLAG_DIRECTORY != 0;

    let (avatar_count, entry_size) = resolve_entry_span(
        offset,
        first_unused,
        current_block,
        offset_u32,
        last_avatar_index,
        is_dir || byte_length > 0 || block_count > 0,
    )?;

    if name.is_empty() {
        return Err(OperaDiagnostic::EmptyEntryName {
            block: current_block,
            offset: offset_u32,
        });
    }

    let phys_vol_blocks = validate_entry_geometry(
        current_block,
        offset_u32,
        is_dir,
        block_size,
        byte_length,
        block_count,
        burst,
        gap,
        volume_block_size,
    )?;

    let avatars = parse_entry_avatars(
        block_buf,
        offset,
        avatar_count,
        current_block,
        offset_u32,
        phys_vol_blocks,
        is_dir,
        volume_block_count,
    )?;

    Ok((
        OperaDirectoryEntry {
            flags,
            id,
            file_type,
            block_size,
            byte_length,
            block_count,
            burst,
            gap,
            name,
            avatars,
        },
        entry_size,
    ))
}

fn resolve_entry_span(
    offset: usize,
    first_unused: usize,
    current_block: u32,
    offset_u32: u32,
    last_avatar_index: u32,
    requires_avatar: bool,
) -> Result<(usize, usize), OperaDiagnostic> {
    let avatar_count = if last_avatar_index == UNPOPULATED_AVATAR_INDEX {
        if requires_avatar {
            return Err(OperaDiagnostic::InvalidEntryAvatarCount {
                block: current_block,
                offset: offset_u32,
                last_index: last_avatar_index,
            });
        }
        0usize
    } else if last_avatar_index > MAX_ENTRY_AVATAR_INDEX {
        return Err(OperaDiagnostic::InvalidEntryAvatarCount {
            block: current_block,
            offset: offset_u32,
            last_index: last_avatar_index,
        });
    } else {
        usize::try_from(last_avatar_index).unwrap_or(0) + 1
    };

    let Some(entry_size) = avatar_count
        .checked_mul(AVATAR_WORD_BYTES)
        .and_then(|bytes| DIR_ENTRY_FIXED_BYTES.checked_add(bytes))
    else {
        return Err(OperaDiagnostic::EntryOutOfBounds {
            block: current_block,
            offset: offset_u32,
        });
    };
    let Some(entry_end) = offset.checked_add(entry_size) else {
        return Err(OperaDiagnostic::EntryOutOfBounds {
            block: current_block,
            offset: offset_u32,
        });
    };
    if entry_end > first_unused {
        return Err(OperaDiagnostic::EntryOutOfBounds {
            block: current_block,
            offset: offset_u32,
        });
    }
    Ok((avatar_count, entry_size))
}

#[allow(clippy::too_many_arguments)]
fn validate_entry_geometry(
    current_block: u32,
    offset_u32: u32,
    is_dir: bool,
    block_size: u32,
    byte_length: u32,
    block_count: u32,
    burst: u32,
    gap: u32,
    volume_block_size: u32,
) -> Result<u64, OperaDiagnostic> {
    if block_size == 0 || !block_size.is_multiple_of(volume_block_size) {
        return Err(OperaDiagnostic::InvalidEntryGeometry {
            block: current_block,
            offset: offset_u32,
        });
    }
    if is_dir && (block_count == 0 || block_size > MAX_DIR_BLOCK_BYTES) {
        return Err(OperaDiagnostic::InvalidEntryGeometry {
            block: current_block,
            offset: offset_u32,
        });
    }
    let Some(allocated_bytes) = u64::from(block_count).checked_mul(u64::from(block_size)) else {
        return Err(OperaDiagnostic::InvalidEntryGeometry {
            block: current_block,
            offset: offset_u32,
        });
    };
    if u64::from(byte_length) > allocated_bytes {
        return Err(OperaDiagnostic::InvalidEntryGeometry {
            block: current_block,
            offset: offset_u32,
        });
    }
    physical_volume_blocks(block_count, block_size, volume_block_size, burst, gap).ok_or(
        OperaDiagnostic::InvalidEntryGeometry {
            block: current_block,
            offset: offset_u32,
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn parse_entry_avatars(
    block_buf: &[u8],
    offset: usize,
    avatar_count: usize,
    current_block: u32,
    offset_u32: u32,
    phys_vol_blocks: u64,
    is_dir: bool,
    volume_block_count: u32,
) -> Result<Vec<OperaAvatar>, OperaDiagnostic> {
    let mut avatars = Vec::with_capacity(avatar_count);
    let vol_blocks_u64 = u64::from(volume_block_count);
    for index in 0..avatar_count {
        let raw = be_u32(
            block_buf,
            offset + DIR_ENTRY_FIXED_BYTES + index * AVATAR_WORD_BYTES,
        );
        let avatar = OperaAvatar::from_raw(raw);
        let start = u64::from(avatar.block);
        let avatar_index = u16::try_from(index).unwrap_or(u16::MAX);
        if phys_vol_blocks > 0 || is_dir {
            let Some(end) = start.checked_add(phys_vol_blocks) else {
                return Err(OperaDiagnostic::EntryAvatarOutOfBounds {
                    block: current_block,
                    offset: offset_u32,
                    avatar_index,
                    avatar_block: avatar.block,
                });
            };
            // A file may own block 0: the root's `*lbl` entry maps the label.
            if (is_dir && avatar.block == 0) || end > vol_blocks_u64 {
                return Err(OperaDiagnostic::EntryAvatarOutOfBounds {
                    block: current_block,
                    offset: offset_u32,
                    avatar_index,
                    avatar_block: avatar.block,
                });
            }
        } else if start >= vol_blocks_u64 {
            return Err(OperaDiagnostic::EntryAvatarOutOfBounds {
                block: current_block,
                offset: offset_u32,
                avatar_index,
                avatar_block: avatar.block,
            });
        }
        avatars.push(avatar);
    }
    Ok(avatars)
}

fn physical_volume_blocks(
    block_count: u32,
    entry_block_size: u32,
    volume_block_size: u32,
    burst: u32,
    gap: u32,
) -> Option<u64> {
    let vol_per_entry = u64::from(entry_block_size / volume_block_size);
    let phys_entry_blocks = if gap == 0 {
        u64::from(block_count)
    } else {
        if burst == 0 {
            return None;
        }
        if block_count == 0 {
            0
        } else {
            let last_i = u64::from(block_count - 1);
            let burst_u64 = u64::from(burst);
            let stride = burst_u64.checked_add(u64::from(gap))?;
            let disp = (last_i / burst_u64)
                .checked_mul(stride)?
                .checked_add(last_i % burst_u64)?;
            disp.checked_add(1)?
        }
    };
    phys_entry_blocks.checked_mul(vol_per_entry)
}

fn trim_nul(field: &[u8]) -> Vec<u8> {
    let len = field.iter().position(|&b| b == 0).unwrap_or(field.len());
    field[..len].to_vec()
}

fn be_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_be_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

fn be_i32(bytes: &[u8], offset: usize) -> i32 {
    i32::from_be_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_be_u32(buf: &mut [u8], offset: usize, value: u32) {
        buf[offset..offset + 4].copy_from_slice(&value.to_be_bytes());
    }

    fn write_be_i32(buf: &mut [u8], offset: usize, value: i32) {
        buf[offset..offset + 4].copy_from_slice(&value.to_be_bytes());
    }

    fn write_label(
        sector: &mut [u8; 2048],
        volume_blocks: u32,
        root_block_count: u32,
        root_avatars: &[u32],
    ) {
        sector.fill(0);
        sector[0x00] = LABEL_RECORD_TYPE;
        sector[0x01..0x06].copy_from_slice(&LABEL_SYNC);
        sector[0x06] = LABEL_VERSION;
        sector[0x07] = 0x01;
        sector[0x08..0x17].copy_from_slice(b"synthetic opera");
        sector[0x28..0x31].copy_from_slice(b"CD-ROM\0\0\0");
        write_be_u32(sector, 0x48, 0x1234_5678);
        write_be_u32(sector, 0x4C, VOLUME_BLOCK_BYTES);
        write_be_u32(sector, 0x50, volume_blocks);
        write_be_u32(sector, 0x54, 1);
        write_be_u32(sector, 0x58, root_block_count);
        write_be_u32(sector, 0x5C, VOLUME_BLOCK_BYTES);
        write_be_u32(
            sector,
            0x60,
            u32::try_from(root_avatars.len().saturating_sub(1)).unwrap(),
        );
        for (i, &avatar) in root_avatars.iter().enumerate() {
            write_be_u32(sector, 0x64 + i * 4, avatar);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn write_entry(
        block: &mut [u8; 2048],
        offset: usize,
        flags: u32,
        id: u32,
        file_type: [u8; 4],
        byte_length: u32,
        block_count: u32,
        burst: u32,
        gap: u32,
        name: &[u8],
        avatars: &[u32],
    ) -> usize {
        write_be_u32(block, offset, flags);
        write_be_u32(block, offset + 0x04, id);
        block[offset + 0x08..offset + 0x0C].copy_from_slice(&file_type);
        write_be_u32(block, offset + 0x0C, VOLUME_BLOCK_BYTES);
        write_be_u32(block, offset + 0x10, byte_length);
        write_be_u32(block, offset + 0x14, block_count);
        write_be_u32(block, offset + 0x18, burst);
        write_be_u32(block, offset + 0x1C, gap);
        let name_len = name.len().min(NAME_FIELD_BYTES);
        block[offset + 0x20..offset + 0x20 + name_len].copy_from_slice(&name[..name_len]);
        write_be_u32(
            block,
            offset + 0x40,
            u32::try_from(avatars.len().saturating_sub(1)).unwrap(),
        );
        for (i, &avatar) in avatars.iter().enumerate() {
            write_be_u32(block, offset + 0x44 + i * 4, avatar);
        }
        DIR_ENTRY_FIXED_BYTES + avatars.len() * AVATAR_WORD_BYTES
    }

    fn write_dir_header(block: &mut [u8; 2048], next: i32, prev: i32, first_unused: u32) {
        write_be_i32(block, 0x00, next);
        write_be_i32(block, 0x04, prev);
        write_be_u32(block, 0x08, 0);
        write_be_u32(block, 0x0C, first_unused);
        write_be_u32(block, 0x10, u32::try_from(DIR_HEADER_BYTES).unwrap());
    }

    fn valid_synthetic_volume() -> Vec<[u8; 2048]> {
        let mut sectors = vec![[0u8; 2048]; 16];
        write_label(&mut sectors[0], 16, 1, &[1]);
        let mut offset = DIR_HEADER_BYTES;
        offset += write_entry(
            &mut sectors[1],
            offset,
            FLAG_READ_ONLY,
            2,
            *b"BOOT",
            1024,
            2,
            1,
            0,
            b"LaunchMe",
            &[2],
        );
        offset += write_entry(
            &mut sectors[1],
            offset,
            FLAG_DIRECTORY | FLAG_LAST_IN_BLOCK | FLAG_LAST_IN_DIR,
            3,
            *b"*dir",
            2048,
            1,
            1,
            0,
            b"sub",
            &[4],
        );
        write_dir_header(&mut sectors[1], -1, -1, u32::try_from(offset).unwrap());

        let mut sub_offset = DIR_HEADER_BYTES;
        sub_offset += write_entry(
            &mut sectors[4],
            sub_offset,
            FLAG_LAST_IN_BLOCK | FLAG_LAST_IN_DIR,
            4,
            *b"DATA",
            4096,
            2,
            1,
            1,
            b"interleaved.dat",
            &[5],
        );
        write_dir_header(&mut sectors[4], -1, -1, u32::try_from(sub_offset).unwrap());
        sectors
    }

    #[test]
    fn validates_volume_and_maps_sectors_including_padding_and_interleave() {
        let sectors = valid_synthetic_volume();
        let probe = probe_track(u32::try_from(sectors.len()).unwrap(), |lba| {
            Ok::<_, ()>(sectors[usize::try_from(lba).unwrap()])
        })
        .unwrap();
        assert!(probe.is_valid());
        assert!(probe.diagnostics.is_empty());
        let summary = probe.volume.unwrap();
        assert_eq!(summary.provenance, OperaLabelProvenance::Primary);
        assert_eq!(summary.display_name(), "CD-ROM");
        assert_eq!(summary.root_entry_count, 2);

        let index = OperaIndex::build(&summary, |lba| {
            Ok::<_, ()>(sectors[usize::try_from(lba).unwrap()])
        })
        .unwrap();
        assert!(!index.is_truncated());

        // Block 0: volume label.
        let label_hits = index.query_sector(0);
        assert_eq!(label_hits.len(), 1);
        assert_eq!(label_hits[0].role, OperaSectorRole::VolumeLabel);

        // Block 1: root directory.
        let root_hits = index.query_sector(1);
        assert_eq!(root_hits.len(), 1);
        assert_eq!(root_hits[0].path, "/");
        assert_eq!(root_hits[0].role, OperaSectorRole::Directory);

        // Block 2: LaunchMe occupied (1024 bytes) + padding tail (1024 bytes).
        let file_hits = index.query_sector(2);
        assert_eq!(file_hits.len(), 2);
        assert_eq!(file_hits[0].path, "/LaunchMe");
        assert_eq!(file_hits[0].role, OperaSectorRole::FileData);
        assert_eq!(file_hits[0].byte_len, 1024);
        assert_eq!(file_hits[1].role, OperaSectorRole::FilePadding);
        assert_eq!(file_hits[1].byte_len, 1024);

        // Block 3: LaunchMe second allocated block is pure padding.
        let pad_hits = index.query_sector(3);
        assert_eq!(pad_hits.len(), 1);
        assert_eq!(pad_hits[0].role, OperaSectorRole::FilePadding);
        assert_eq!(pad_hits[0].logical_offset, 2048);

        // Blocks 5 and 7: interleaved file data (burst 1, gap 1); block 6 is gap (unowned).
        let il0 = index.query_sector(5);
        assert_eq!(il0.len(), 1);
        assert_eq!(il0[0].path, "/sub/interleaved.dat");
        assert!(il0[0].interleaved_uncertain);
        assert!(index.query_sector(6).is_empty());
        let il1 = index.query_sector(7);
        assert_eq!(il1.len(), 1);
        assert_eq!(il1[0].logical_offset, 2048);

        // Block 15: unallocated.
        assert!(index.query_sector(15).is_empty());
    }

    /// Retail root shape: a `*lbl` file whose copies are the label blocks.
    fn volume_with_label_file(flags: u32, file_type: [u8; 4]) -> OperaProbe {
        let mut sectors = vec![[0u8; 2048]; 240];
        write_label(&mut sectors[0], 240, 1, &[1, 2]);
        sectors[225] = sectors[0];
        for root in [1, 2] {
            let end = DIR_HEADER_BYTES
                + write_entry(
                    &mut sectors[root],
                    DIR_HEADER_BYTES,
                    flags | FLAG_LAST_IN_BLOCK | FLAG_LAST_IN_DIR,
                    2,
                    file_type,
                    132,
                    1,
                    1,
                    0,
                    b"Disc label",
                    &[0, 225],
                );
            write_dir_header(&mut sectors[root], -1, -1, u32::try_from(end).unwrap());
        }
        let read = |lba: u32| Ok::<_, ()>(sectors[usize::try_from(lba).unwrap()]);
        let probe = probe_track(240, read).unwrap();
        if let Some(summary) = &probe.volume {
            let index = OperaIndex::build(summary, read).unwrap();
            let roles: Vec<_> = index.query_sector(0).iter().map(|hit| hit.role).collect();
            assert_eq!(
                roles,
                [
                    OperaSectorRole::VolumeLabel,
                    OperaSectorRole::FileData,
                    OperaSectorRole::FilePadding
                ]
            );
        }
        probe
    }

    #[test]
    fn a_file_may_map_the_label_block_but_a_directory_may_not() {
        let probe = volume_with_label_file(FLAG_READ_ONLY, *b"*lbl");
        assert!(probe.is_valid(), "{:?}", probe.diagnostics);
        assert!(probe.diagnostics.is_empty());

        let probe = volume_with_label_file(FLAG_DIRECTORY, *b"*dir");
        assert!(!probe.is_valid());
        // Two label copies times two root copies report the same entry.
        assert_eq!(probe.diagnostics.len(), 4);
        assert!(probe.diagnostics.iter().all(|diagnostic| matches!(
            diagnostic,
            OperaDiagnostic::EntryAvatarOutOfBounds {
                avatar_block: 0,
                ..
            }
        )));
    }

    #[test]
    fn escapes_path_separators_and_control_bytes() {
        assert_eq!(escape_name(b"a/b\\c%d\x07\xff"), "a%2Fb%5Cc%25d%07%FF");
    }

    #[test]
    fn rejects_unpopulated_avatar_sentinel_on_nonempty_entry_without_overflow() {
        let mut sectors = valid_synthetic_volume();
        write_be_u32(&mut sectors[1], DIR_HEADER_BYTES + 0x40, u32::MAX);
        let probe = probe_track(u32::try_from(sectors.len()).unwrap(), |lba| {
            Ok::<_, ()>(sectors[usize::try_from(lba).unwrap()])
        })
        .unwrap();
        assert!(!probe.is_valid());
        assert!(matches!(
            probe.diagnostics.as_slice(),
            [OperaDiagnostic::InvalidEntryAvatarCount {
                last_index: u32::MAX,
                ..
            }]
        ));
    }

    #[test]
    fn detects_conflicting_primary_and_backup_labels() {
        let mut sectors = vec![[0u8; 2048]; 240];
        write_label(&mut sectors[0], 240, 1, &[1]);
        write_dir_header(
            &mut sectors[1],
            -1,
            -1,
            u32::try_from(DIR_HEADER_BYTES).unwrap(),
        );
        write_label(&mut sectors[225], 240, 1, &[2]);
        write_be_u32(&mut sectors[225], 0x48, 0x9999_9999);
        write_dir_header(
            &mut sectors[2],
            -1,
            -1,
            u32::try_from(DIR_HEADER_BYTES).unwrap(),
        );

        let probe = probe_track(u32::try_from(sectors.len()).unwrap(), |lba| {
            Ok::<_, ()>(sectors[usize::try_from(lba).unwrap()])
        })
        .unwrap();
        assert!(!probe.is_valid());
        assert_eq!(
            probe.diagnostics,
            [OperaDiagnostic::ConflictingLabels {
                primary_lba: 0,
                backup_lba: 225,
            }]
        );
    }

    #[test]
    fn backup_label_recovers_when_primary_is_damaged() {
        let mut sectors = vec![[0u8; 2048]; 240];
        write_label(&mut sectors[0], 240, 1, &[1]);
        sectors[0][0x06] = 0x02; // corrupt primary version
        write_label(&mut sectors[225], 240, 1, &[1]);
        write_dir_header(
            &mut sectors[1],
            -1,
            -1,
            u32::try_from(DIR_HEADER_BYTES).unwrap(),
        );

        let probe = probe_track(u32::try_from(sectors.len()).unwrap(), |lba| {
            Ok::<_, ()>(sectors[usize::try_from(lba).unwrap()])
        })
        .unwrap();
        assert!(probe.is_valid());
        assert_eq!(
            probe.volume.unwrap().provenance,
            OperaLabelProvenance::Backup { lba: 225 }
        );
        assert_eq!(
            probe.diagnostics,
            [OperaDiagnostic::UnsupportedVersion { lba: 0, found: 2 }]
        );
    }

    #[test]
    fn high_byte_flaw_preference_is_masked_out_of_avatar_block_address() {
        let mut sectors = valid_synthetic_volume();
        write_label(&mut sectors[0], 16, 1, &[0x7F00_0001]);
        let probe = probe_track(u32::try_from(sectors.len()).unwrap(), |lba| {
            Ok::<_, ()>(sectors[usize::try_from(lba).unwrap()])
        })
        .unwrap();
        assert!(probe.is_valid());
        let summary = probe.volume.unwrap();
        assert_eq!(
            summary.root_avatars,
            [OperaAvatar {
                block: 1,
                flaw_preference: 0x7F,
            }]
        );
    }
}
