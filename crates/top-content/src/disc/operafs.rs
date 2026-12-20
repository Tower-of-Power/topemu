// SPDX-License-Identifier: MPL-2.0
//! Opera filesystem — Portfolio read-only disc volume, structure version 1.
//!
//! # Used in
//!
//! 3DO Interactive Multiplayer discs on Panasonic FZ-1/FZ-10, GoldStar and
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
//! 1. **Label placement and geometry** (Portfolio source, `official`).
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
//! 2. **Block units and names** (Portfolio source, `official`). The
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
//!    a little-endian FourCC conversion for its own reader. \[1]\[2]\[3]\[7]
//!
//! 3. **Directory walk** (Portfolio source, `official`). Use the first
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
//!    as failed evidence. Check first/last positions of materialized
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
//!    `official` (Portfolio source). The scheduler contains the above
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
//! 5. TopEmu, [I-3DO-DISC #674](https://github.com/Tower-of-Power/topemu/issues/674)
//!    and [T-3DO-DBG2c #895](https://github.com/Tower-of-Power/topemu/issues/895).
//!    The current shared resolver is in `crates/top-content/src/disc/family.rs`.
//! 6. Ecma International, [ECMA-130, 2nd edition](https://ecma-international.org/publications-and-standards/standards/ecma-130/),
//!    §14 (Mode 1 payload), §§20–22 (track positions).
//! 7. trapexit, [3dt filesystem survey](https://github.com/trapexit/3dt/blob/165693605f3c49af7ad44c05237b875bc7e11c57/docs/filesystem.md),
//!    `docs/filesystem.md:45-94` (documentation read only).
//!
//! [U-1068]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1068-operafs-interleaving-and-cache.md
//! [U-1069]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1069-operafs-label-and-directory-recovery.md
