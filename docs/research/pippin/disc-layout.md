<!-- SPDX-License-Identifier: MPL-2.0 -->
# Apple Pippin: disc layout specification (R-DISC, #2859)

- **Date:** 2026-12-25
- **Issue:** #2859 (plan ticket `R-DISC`, input for `S-8` in `crates/top-disc`)
- **Scope:** Read-only layout for mounting and identifying Pippin CD-ROMs:
  Apple Partition Map (APM), driver partitions, HFS boot blocks and Master
  Directory Block (MDB), and the location and structure of the Pippin
  authentication file.
- **Provenance:** Written in our own words from Apple documentation references,
  operating-system header definitions, reproduced Pippin Technical Notes, and
  published ROM reverse-engineering write-ups. No disc image was fetched or
  opened for this document.

Confidence levels follow [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md):
`official` (Apple specification / technical note), `consensus` (independent
implementations/references agree), `single-source` (one analysis or source),
and `unknown` (tracked in `docs/unknowns/`).

## 1. Overall disc layout

A Pippin CD-ROM is a Mode 1 data track (optionally followed by CD-DA audio
tracks) carrying an Apple Partition Map and at least one bootable HFS volume
holding a stripped-down Macintosh System Folder (System 7.5.2) \[R4]\[R6]
(`official` for HFS/bootable CD requirement; `secondary` for System 7.5.2
note). All multi-byte integers in APM, HFS boot blocks, the HFS MDB, and the
Pippin authentication file are **big-endian** \[R1]\[R2]\[R3] (`consensus`).

```text
Offset from start of data track (in logical blocks of sbBlkSize bytes)
┌──────────────────────────────────────────────────────────────────────┐
│ Block 0           │ Driver Descriptor Record (DDR), magic "ER"       │
├───────────────────┼──────────────────────────────────────────────────┤
│ Block 1 .. M      │ Apple Partition Map (APM), magic "PM" per entry  │
│                   │ (one entry per block; M = entry[0].pmMapBlkCnt)  │
├───────────────────┼──────────────────────────────────────────────────┤
│ Driver partition  │ Optional Apple_Driver / Apple_Driver43 / etc.    │
│ (one or more)     │ referenced by DDR descriptors                    │
├───────────────────┼──────────────────────────────────────────────────┤
│ HFS partition     │ Bootable volume (pmParType = "Apple_HFS")        │
│   vol +0x0000     │   Boot blocks (1024 bytes, magic "LK")           │
│   vol +0x0400     │   Physical MDB block (512 bytes, magic "BD")     │
│                   │     +0x000..+0x0A1  Logical HFS MDB (162 bytes)  │
│                   │     +0x1F8..+0x1FB  Auth file block offset (u32) │
│                   │     +0x1FC..+0x1FF  Auth file byte length (u32)  │
│   vol +0x0600     │   Volume bitmap, extents overflow, catalog, data │
│   vol +end-1024   │   Alternate MDB (512 bytes)                      │
│   vol +end-512    │   Reserved / unused last block                   │
└──────────────────────────────────────────────────────────────────────┘
```

Note on **physical vs. logical block size**: CD-ROM sectors are 2048 bytes,
while classic APM documentation uses 512-byte blocks (`Block0.sbBlkSize`).
Whether retail Pippin discs write `sbBlkSize = 2048` (typical of Mac CD-ROM
mastering tools) or `sbBlkSize = 512` is not confirmed without inspecting
retail disc headers and is tracked as
[U-5099](../../unknowns/U-5099-pippin-disc-block-size-and-drivers.md). The
`S-8` reader in `top-disc` **must** read `sbBlkSize` from block 0 (accepting
512 or 2048, rejecting zero/non-multiple-of-512) rather than hard-coding one
size \[R1]\[R2] (`consensus` for generic APM readers).

## 2. Driver Descriptor Record (Block 0)

Defined in *Inside Macintosh: Devices*, Chapter 3 ("SCSI Manager", `Block0`)
\[R1] and mirrored in NetBSD `sys/sys/bootblock.h` (`struct apple_drvr_map`)
\[R2] (`consensus`; Linux `block/partitions/mac.h` \[R3] agrees on the first
8 bytes).

| Offset | Size | Name | Value / Meaning |
|---:|---:|---|---|
| `0x00` | 2 | `sbSig` | Signature: `0x4552` (ASCII `"ER"`) |
| `0x02` | 2 | `sbBlkSize` | Logical block size of the device in bytes (typically `512` or `2048`) |
| `0x04` | 4 | `sbBlkCount` | Total number of logical blocks on the device |
| `0x08` | 2 | `sbDevType` | Reserved (device type, used internally by ROM) |
| `0x0A` | 2 | `sbDevID` | Reserved (device ID, used internally by ROM) |
| `0x0C` | 4 | `sbData` | Reserved (used internally by ROM) |
| `0x10` | 2 | `sbDrvrCount` | Number of driver descriptor entries (`0..=61`) |
| `0x12` | `8 × N` | `dd[0..N]` | Array of up to 61 driver descriptor records |
| `0x1FA` | 6 | `pad` | Padding to 512 bytes |

Each 8-byte driver descriptor entry (`dd[i]`):

| Rel. offset | Size | Name | Meaning |
|---:|---:|---|---|
| `0x00` | 4 | `ddBlock` | First block of driver (in `sbBlkSize` units; see `U-5099`) |
| `0x04` | 2 | `ddSize` | Size of driver in 512-byte blocks |
| `0x06` | 2 | `ddType` | Operating system type (`1` = Macintosh) |

For **identification (`S-8`)**, `sbSig == 0x4552` and a sane `sbBlkSize` are
required; driver descriptors do not need to be executed or validated beyond
bounds checks (and `sbDrvrCount <= 61`).

## 3. Apple Partition Map (Block 1 onward)

Each partition map entry occupies one logical block (`sbBlkSize` bytes, with
the defined fields in the first 136 bytes) starting at physical block 1. All
fields below match *Inside Macintosh: Devices* \[R1], NetBSD `bootblock.h`
\[R2], and Linux `block/partitions/mac.h` \[R3] (`consensus`).

| Offset | Size | Name | Meaning |
|---:|---:|---|---|
| `0x00` | 2 | `pmSig` | Signature: `0x504D` (ASCII `"PM"`) |
| `0x02` | 2 | `pmSigPad` | Reserved |
| `0x04` | 4 | `pmMapBlkCnt` | Total number of entries (blocks) in the partition map |
| `0x08` | 4 | `pmPyPartStart` | First physical block of this partition (in `sbBlkSize` units) |
| `0x0C` | 4 | `pmPartBlkCnt` | Total block count of this partition |
| `0x10` | 32 | `pmPartName` | Partition name (NUL-padded ASCII string) |
| `0x30` | 32 | `pmParType` | Partition type string (NUL-padded ASCII; case-insensitive compare recommended) |
| `0x50` | 4 | `pmLgDataStart` | First logical block of data area (relative to `pmPyPartStart`) |
| `0x54` | 4 | `pmDataCnt` | Number of logical blocks in data area |
| `0x58` | 4 | `pmPartStatus` | Status bit flags (Apple Tech Note 1189; see below) |
| `0x5C` | 4 | `pmLgBootStart` | First logical block of boot code (relative to `pmPyPartStart`) |
| `0x60` | 4 | `pmBootSize` | Size of boot code in bytes |
| `0x64` | 4 | `pmBootAddr` | Memory load address for boot code |
| `0x68` | 4 | `pmBootAddr2` | Reserved |
| `0x6C` | 4 | `pmBootEntry` | Entry point address for boot code |
| `0x70` | 4 | `pmBootEntry2` | Reserved |
| `0x74` | 4 | `pmBootCksum` | Checksum of boot code |
| `0x78` | 16 | `pmProcessor` | Processor identifier string (e.g. `"68020"`, `"powerpc"`) |
| `0x88` | 376 | `pmPad` | Reserved / padding to 512 bytes |

Note on `pmMapBlkCnt`: every entry in the map repeats `pmMapBlkCnt`. Read
entry 1 first, verify `pmSig == 0x504D` and `pmMapBlkCnt >= 1`, then iterate
entries `1..=pmMapBlkCnt` (guarding against a maliciously large count by
bounding against the track length and a small sanity cap, e.g. 64 or 128
entries).

### 3.1 `pmPartStatus` flags (Apple Tech Note 1189, cited in NetBSD \[R2])

| Bit mask | Name | Meaning |
|---:|---|---|
| `0x0000_0001` | `VALID` | Entry is valid |
| `0x0000_0002` | `ALLOCATED` | Entry is allocated |
| `0x0000_0004` | `IN_USE` | Entry is in use |
| `0x0000_0008` | `BOOT_INFO` | Contains boot information |
| `0x0000_0010` | `READABLE` | Partition is readable |
| `0x0000_0020` | `WRITABLE` | Partition is writable |
| `0x0000_0040` | `BOOT_CODE_PIC` | Boot code is position-independent |
| `0x0000_0100` | `CC_DRVR` | Chain-compatible driver |
| `0x0000_0200` | `RL_DRVR` | Real driver |
| `0x0000_0400` | `CH_DRVR` | Chain driver |
| `0x4000_0000` | `AUTO_MOUNT` | Mount automatically at startup |
| `0x8000_0000` | `STARTUP` | Startup partition |

### 3.2 Driver partitions and partition types

Standard Macintosh CD-ROMs use these `pmParType` strings (`consensus` across
Apple documentation and partitioning tools):

- `Apple_partition_map` — the partition map itself.
- `Apple_Driver`, `Apple_Driver43`, `Apple_Driver_ATA`, `Apple_Driver_ATAPI` —
  device driver partitions (SCSI Manager 4.3 or ATA/ATAPI drivers). On retail
  Pippin discs, the exact driver partition type(s) and whether custom drivers
  are present are not verified here: tracked in
  [U-5099](../../unknowns/U-5099-pippin-disc-block-size-and-drivers.md).
  Note that a reverse-engineering attempt to load custom disk drivers via APM
  before authentication failed on a retail Pippin \[R5] (`single-source`).
- `Apple_HFS` — Macintosh HFS volume(s). The boot volume starts at byte offset
  `pmPyPartStart * sbBlkSize` (with data area starting at
  `(pmPyPartStart + pmLgDataStart) * sbBlkSize`, though `pmLgDataStart` is
  normally `0` for `Apple_HFS`).
- `Apple_Free` / `Apple_Scratch` / `Apple_Patches` — unused space or ROM
  patches.

**Pippin multi-partition note:** One community experiment grafted a second
`Apple_HFS` partition onto a signed disc: the Pippin still booted the first
(signed) partition, because the ROM authentication check validates only the
boot volume and not the APM or other partitions \[R5] (`single-source`). On
the test console, the second partition did not auto-mount automatically under
Pippin OS even though desktop Mac OS mounted both \[R5] (`single-source`).

## 4. HFS boot blocks and Master Directory Block (MDB)

All offsets in this section are **byte offsets relative to the start of the
`Apple_HFS` volume** (always in **512-byte HFS logical blocks**, independent
of CD-ROM sector size).

### 4.1 Boot blocks (volume bytes `0x000..0x3FF`, logical blocks 0–1)

Defined in *Inside Macintosh: Files* / `BootBlkHdr` \[R1] (`official`).

| Offset | Size | Name | Meaning |
|---:|---:|---|---|
| `0x00` | 2 | `bbID` | Boot block signature: `0x4C4B` (ASCII `"LK"`) |
| `0x02` | 4 | `bbEntry` | Entry point to 68k boot code (relative to start of boot blocks) |
| `0x06` | 2 | `bbVersion` | Boot block version number and flags |
| `0x08` | 2 | `bbPageFlags` | Internal video/sound buffer flags |
| `0x0A` | 16 | `bbSysName` | System filename (Pascal `Str15`, usually `"System"`) |
| `0x1A` | 16 | `bbShellName` | Shell filename (Pascal `Str15`, usually `"Finder"`) |
| `0x2A` | 16 | `bbDbg1Name` | First debugger filename (Pascal `Str15`) |
| `0x3A` | 16 | `bbDbg2Name` | Second debugger filename (Pascal `Str15`) |
| `0x4A` | 16 | `bbScreenName` | Startup screen filename (Pascal `Str15`) |
| `0x5A` | 16 | `bbHelloName` | Startup application filename (Pascal `Str15`) |
| `0x6A` | 16 | `bbScrapName` | Scrap filename (Pascal `Str15`) |
| `0x7A` | 2 | `bbCntFCBs` | Initial File Control Block count |
| `0x7C` | 2 | `bbCntEvts` | Initial event queue element count |

The reproduced Pippin Technical Note \[R4] (`official` copy) documents how
Pippin titles are configured to launch: instead of relying solely on boot-block
`bbHelloName` (explicitly discouraged for shipping discs), titles place a
custom `PippinFinder` renamed to `Finder` (type `FNDR`, creator `MACS`) in
the blessed `System Folder` and launch the title via an alias or app in
`Startup Items`, or via `Pippin Launch`. For identification (`S-8`), `bbID`
distinguishes bootable volumes from non-bootable HFS volumes.

### 4.2 Logical Master Directory Block (volume bytes `0x400..0x4A1`, logical block 2)

Defined in *Inside Macintosh: Files* (`HFSMasterDirectoryBlock`) \[R1]
(`official`). Total logical structure size is **162 bytes** (`0xA2`, offsets
`0x00..=0xA1`).

| MDB offset | Size | Name | Meaning |
|---:|---:|---|---|
| `0x00` | 2 | `drSigWord` | Volume signature: `0x4244` (ASCII `"BD"`) for standard HFS |
| `0x02` | 4 | `drCrDate` | Creation date/time (seconds since 1904-01-01 00:00:00) |
| `0x06` | 4 | `drLsMod` | Last modification date/time (seconds since 1904-01-01 00:00:00) |
| `0x0A` | 2 | `drAtrb` | Volume attributes |
| `0x0C` | 2 | `drNmFls` | Number of files in root directory |
| `0x0E` | 2 | `drVBMSt` | First block of volume bitmap (typically `3`) |
| `0x10` | 2 | `drAllocPtr` | Next allocation block search start |
| `0x12` | 2 | `drNmAlBlks` | Total number of allocation blocks (`u16`) |
| `0x14` | 4 | `drAlBlkSiz` | Allocation block size in bytes (multiple of 512) |
| `0x18` | 4 | `drClpSiz` | Default clump size in bytes |
| `0x1C` | 2 | `drAlBlSt` | First allocation block (in 512-byte blocks from volume start) |
| `0x1E` | 4 | `drNxtCNID` | Next unused Catalog Node ID |
| `0x22` | 2 | `drFreeBks` | Unused allocation blocks |
| `0x24` | 28 | `drVN` | Volume name: Pascal string (1-byte length `0..=27` + up to 27 MacRoman bytes) |
| `0x40` | 4 | `drVolBkUp` | Last backup date/time |
| `0x44` | 2 | `drVSeqNum` | Backup sequence number |
| `0x46` | 4 | `drWrCnt` | Volume write count |
| `0x4A` | 4 | `drXTClpSiz` | Extents overflow file clump size |
| `0x4E` | 4 | `drCTClpSiz` | Catalog file clump size |
| `0x52` | 2 | `drNmRtDirs` | Number of directories in root directory |
| `0x54` | 4 | `drFilCnt` | Total number of files on volume |
| `0x58` | 4 | `drDirCnt` | Total number of directories on volume |
| `0x5C` | 32 | `drFndrInfo` | Finder information (8 × `u32`, including blessed folder CNID) |
| `0x7C` | 2 | `drVCSize` | Volume cache size (or `drEmbedSigWord` in HFS+ wrappers) |
| `0x7E` | 2 | `drVBMCSize` | Volume bitmap cache size (or start of `drEmbedExtent`) |
| `0x80` | 2 | `drCtlCSize` | Common volume cache size |
| `0x82` | 4 | `drXTFlSize` | Extents overflow file size in bytes |
| `0x86` | 12 | `drXTExtRec` | First extent record of extents overflow file |
| `0x92` | 4 | `drCTFlSize` | Catalog file size in bytes |
| `0x96` | 12 | `drCTExtRec` | First extent record of catalog file |

*(Discrepancy note: \[R5] describes the logical MDB as 161 bytes, leaving
351 bytes in the 512-byte sector. The standard HFS specification has
`drCTExtRec` occupying 12 bytes at `0x96..=0xA1`, making 162 bytes. The
difference does not affect the Pippin signature pointers at `0x1F8..=0x1FF`.)*

### 4.3 Pippin extension fields in the physical MDB block

The physical MDB sector is 512 bytes (volume bytes `0x400..0x5FF`). The Pippin
ROM locates the authentication file via two big-endian `u32` fields at the very
end of this 512-byte block — it does **not** look up the file by name or
folder in the HFS catalog \[R5] (`single-source`, reproduced on real ROM
analysis and verified by booting custom-signed media \[R6]\[R7]):

| MDB offset | Volume offset | Size | Meaning |
|---:|---:|---:|---|
| `0x1F8` | `0x5F8` (`1528`) | 4 | Starting offset of authentication file, in **512-byte blocks** from the start of the HFS volume |
| `0x1FC` | `0x5FC` (`1532`) | 4 | Size of authentication file, in **bytes** |

`GetVolAuthFileInfo` shifts the block offset left by 9 (`* 512`) to get
the byte offset passed to `_Read` \[R5]. The filename (conventionally
`PippinAuthenticationFile`, type `'PpnV'`, creator `'PpnA'`) and directory
location are ignored by the ROM.

## 5. Authentication file layout and verification summary

Summarized from \[R5] and \[R6] (`single-source` ROM disassembly + proof of
concept; Apple's overview note \[R4] matches in outline). **No Apple private key
is included in this repository.**

| File offset | Size | Content |
|---:|---:|---|
| `0x00` | 4 | Byte offset to the signature-length byte (also the length of the signed message prefix), equal to `80 + 16 × N + 15` |
| `0x04` | 4 | Zero (`u32`, likely version/reserved) |
| `0x08` | 64 | Copyright text (60 bytes, zero-padded on the right) |
| `0x48` | 4 | Chunk size in bytes: `0x0002_0000` (128 KiB) |
| `0x4C` | 4 | Number of chunks `N` in the HFS volume |
| `0x50` | `16 × N` | Sequential MD5 digests (16 bytes each) of each 128 KiB chunk of the volume |
| `0x50 + 16N` | 16 | 15 zero bytes followed by 1-byte signature length `S` (`45` = `0x2D`) |
| `0x60 + 16N` | 48 | 3 bytes padding (so the signature ends on a 16-byte boundary) + 45-byte RSA signature |
| tail | pad | Zero-padded to the next 512-byte block boundary |

Verification performed by ROM `'rvpr'` resource ID 0 (present in ROM 1.0, 1.2,
and 1.3; executed at boot on 1.0 and 1.2, not on 1.3; see
[U-5082](../../unknowns/U-5082-pippin-disc-authentication.md)):

1. Read the physical MDB block (volume offset `0x400`), extract auth file
   block offset (`0x1F8`) and byte size (`0x1FC`).
2. Read the authentication file, compute the MD5 digest over bytes
   `0..header[0]` (everything up to and including the signature-length byte
   — note: double-check exact upper bound in `U-5082`!).
3. Verify the 45-byte RSA signature (360-bit modulus, public exponent
   `e = 65537` = `0x10001`, PKCS#1 v1.5 type-1 padding with ASN.1 MD5 DigestInfo
   prefix) against that MD5 digest \[R6].
4. Run 6 chunk checks: chunk `0` first, then 5 pseudo-randomly selected chunks
   in `1..N` (`RangedRand(1, N - 1)`).
5. Before hashing a chunk, "cleanse" it:
   - `CleanseInputChunk` zeroes any bytes of the chunk overlapping the
     authentication file's own byte range \[R5].
   - `CleanseVCB` (per the author's reply in \[R5]) targets a **178-byte**
     window starting at volume offset `1016` (8 bytes before the MDB, through
     volume offset `1193`, covering MDB `0x00..=0xA9`), zeroes it, and restores
     only:
     - MDB `+0x02` (4 B): `drCrDate`
     - MDB `+0x0C` (2 B): `drNmFls`
     - MDB `+0x0E` (2 B): `drVBMSt`
     - MDB `+0x12` (2 B): `drNmAlBlks`
     - MDB `+0x1E` (4 B): `drNxtCNID`
     - MDB `+0x22` (2 B): `drFreeBks`
     - MDB `+0x24` (28 B): `drVN`
   *(Note: the two Pippin auth-file pointer words at MDB `0x1F8..=0x1FF` lie
   outside `1016..1194`, so `CleanseVCB` leaves them intact unless also cleared
   elsewhere. See [U-5082](../../unknowns/U-5082-pippin-disc-authentication.md).)*
6. Compare each computed MD5 digest byte-for-byte with entry `chunk` in the
   table. Any failure rejects the boot volume.

## 6. Requirements for `S-8` (`crates/top-disc`)

To match `top-disc`'s `no_std`, pure, read-only design (see
`crates/top-disc/src/iso9660.rs`), a new Apple/HFS identification module should:

1. Accept a 2048-byte `DataTrack` reader (or generic byte-range wrapper over
   2048-byte sectors) so it works on any `CdMedia` without I/O.
2. Parse Block 0 (`Block0`): verify `sbSig == 0x4552`, validate `sbBlkSize`
   (`512` or `2048`), record `sbBlkCount` and `sbDrvrCount` (capped at `61`).
3. Parse APM entries `1..=pmMapBlkCnt`: verify `pmSig == 0x504D`, bound
   `pmMapBlkCnt`, check ranges against `sbBlkCount`, collect partition entries
   (`pmPartName`, `pmParType`, `pmPyPartStart`, `pmPartBlkCnt`,
   `pmLgDataStart`, `pmDataCnt`, `pmPartStatus`).
4. For the first `Apple_HFS` partition (preferring `STARTUP` / `BOOT_INFO` if
   multiple exist):
   - Read boot blocks (`vol + 0x000`): record `bbID == 0x4C4B` (bootable flag)
     and optional `bbSysName` / `bbHelloName`.
   - Read physical MDB (`vol + 0x400`): verify `drSigWord == 0x4244`, extract
     volume name (`drVN`, length-clamped to `<= 27`), `drCrDate`, `drLsMod`,
     `drNmAlBlks`, `drAlBlkSiz`, `drAlBlSt`, `drFilCnt`, `drDirCnt`, and the
     two Pippin trailer words (`auth_block_offset` at `0x1F8`, `auth_byte_len`
     at `0x1FC`).
5. **Do not** attempt to bypass or verify RSA signatures during library
   identification; only report whether a plausible authentication-file trailer
   is present (`auth_block_offset != 0 && auth_byte_len >= 144` and within the
   volume bounds). Keep `S-8` strictly read-only and free of cryptographic keys.
6. Test with **synthetic** in-memory disc images covering: 512-byte and
   2048-byte `sbBlkSize`, malformed signatures (`ER`/`PM`/`BD`), truncated
   `pmMapBlkCnt`, multi-partition discs, bootable vs. non-bootable HFS volumes,
   and presence/absence of the Pippin trailer words.

## References

- \[R1] Apple Computer, *Inside Macintosh: Devices* (ch. 3, "SCSI Manager":
  `Block0`, `Partition`) and *Inside Macintosh: Files* (`BootBlkHdr`,
  `HFSMasterDirectoryBlock`).
- \[R2] NetBSD, `sys/sys/bootblock.h` (Apple driver descriptor map, partition
  map, and Tech Note 1189 `APPLE_PS_*` status bits),
  <https://github.com/NetBSD/src/blob/trunk/sys/sys/bootblock.h>.
- \[R3] Linux, `block/partitions/mac.h` (`struct mac_driver_desc`,
  `struct mac_partition`),
  <https://github.com/torvalds/linux/blob/master/block/partitions/mac.h>.
- \[R4] Apple Computer, Pippin Technical Notes (startup/mastering and
  authentication overview), reproduced on Higher Intellect Vintage Wiki,
  <https://wiki.preterhuman.net/Apple_Pippin> (read 2026-12-25).
- \[R5] K. Kaisershot, "Exploring the Pippin ROM(s), part 6: Back in the
  `'rvpr'`" (including author comments on `CleanseVCB` and multi-partition test),
  <https://blitter.net/blog/2019/02/17/exploring-the-pippin-roms-part-6-back-in-the-rvpr/>
  (read 2026-12-25).
- \[R6] K. Kaisershot, "Exploring the Pippin ROM(s), part 7: A lot to digest",
  <https://blitter.net/blog/2019/05/04/exploring-the-pippin-roms-part-7-a-lot-to-digest/>
  (read 2026-12-25).
- \[R7] K. Kaisershot, "Exploring the Pippin ROM(s), part 8: Cracking open the
  Pippin (without the boys)",
  <https://blitter.net/blog/2019/05/21/exploring-the-pippin-roms-part-8-cracking-open-the-pippin-without-the-boys/>
  (read 2026-12-25).
