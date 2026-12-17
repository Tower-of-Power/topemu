// SPDX-License-Identifier: MPL-2.0
//! The `.neo` cartridge container: header, region order and its limits (S-NG-CART, part 3).
//!
//! This is a specification module. It holds no code yet. I-NG-NEO1 (import) and
//! F-NG-NEO (export) implement it. `.neo` is a container made by third-party
//! tools and read by several emulators. It is not our prepared-image format
//! (`prepared.rs`). Region meaning is in [`super::layout`].
//!
//! # Used in
//!
//! Importing a user's `.neo` file, exporting a cartridge to `.neo` for use in
//! other emulators, and the Geolith oracle runs (Geolith runs only `.neo`, so a
//! `.neo` we export is the only way it sees our cartridge; the Geolith row in
//! `docs/process/CLEAN-ROOM.md` says it confirms reproduction, never decryption).
//!
//! # Overview
//!
//! A `.neo` file is a 4096-byte header followed by the six regions as raw
//! bytes, in a fixed order, with no padding between them. The header is
//! publicly documented by the tools that write it. This spec records what the
//! pinned Geolith loader reads, which is the practical definition \[1].
//!
//! # Header layout
//!
//! All integers are little-endian. Offsets are from the start of the file.
//!
//! ```text
//! offset  size  field
//!  0       4    magic: 'N' 'E' 'O' $01
//!  4       4    P size in bytes
//!  8       4    S size
//! 12       4    M1 size
//! 16       4    V1 size (ADPCM-A data, or the single shared V)
//! 20       4    V2 size (ADPCM-B data), 0 when V is shared
//! 24       4    C size
//! 28       4    year
//! 32       4    genre
//! 36       4    screenshot index
//! 40       4    NGH number (the game id; hex on display, e.g. 0x242)
//! 44      33    name, NUL padded
//! 77      17    manufacturer, NUL padded
//! 94 ..4095     reserved / padding
//! ```
//!
//! # Data layout
//!
//! Region bytes start at file offset 4096 and follow in this order, each with
//! the size the header gives:
//!
//! ```text
//! P | S | M1 | V1 | V2 (only when V2 size is not zero) | C
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **P is stored in member byte order.** The 16-bit words of P keep the byte
//!    order of the dump members (little-endian words). A reader swaps the two
//!    bytes of every word to get the big-endian bytes the 68000 sees. The
//!    normalized P region of [`super::layout`] is the swapped form. On export
//!    the swap is undone. Confidence `consensus` (Geolith swaps at load; `FBNeo` reads the same
//!    member order and swaps on access; the software list loads P members with a
//!    word swap) \[1]\[2].
//! 2. **M1 is stored once**, at its member length. The reader does not need a
//!    doubled image (layout quirk 10).
//! 3. **C is stored in cartridge byte order**, the pair-interleaved order of
//!    layout quirk 5. The Neo Geo CD sprite order is different and is never
//!    stored in `.neo` \[1].
//! 4. **Shared V.** V2 size zero means V1 serves both ADPCM buses. The reader
//!    uses the same bytes and the same length for ADPCM-A and ADPCM-B
//!    (`pcm_buses` quirk 2). A non-zero V2 is the separate ADPCM-B region \[1].
//!    A `.neo` cannot say "separate V-B of length zero" and cannot say "V-B is
//!    a different 24-bit window onto V-A".
//! 5. **Sizes must match the file.** A strict reader requires `4096 + sum of
//!    the region sizes` to equal the file length. Geolith does not check the
//!    length at all \[1]. Contract: strict, with a typed error naming the
//!    expected and actual lengths. Whether to tolerate trailing bytes written
//!    by some tools is U-2425.
//! 6. **What `.neo` cannot represent.** Each point is a reason to refuse an
//!    export or to demand a recipe on import (plan D6).
//!    - *No recipe, set name, parent or BIOS.* The file names a game only by NGH
//!      and the free-text name. NGH is not unique: one NGH covers two different
//!      titles in the pinned Geolith loader, which separates them by P size \[1].
//!    - *No device or protection record.* A cartridge with a running device
//!      (bank scramble, RAM, serial protection, fix-bank type) is identified
//!      by Geolith with NGH plus probes at fixed byte offsets in the file
//!      \[1]. We never do that. Import requires a layer 2 recipe, found by NGH
//!      and the SHA-1 of the normalized regions. An unidentified file with an
//!      NGH that needs a device is refused with `RecipeRequired`.
//!    - *Decrypted data only.* The file holds the bytes after the static
//!      decryption the tool applied. The file does not say which transform ran.
//!      A different tool can produce a different S for the same title (Geolith
//!      repairs one such case in code \[1]). The recipe pins the normalized
//!      hashes, so a wrong S fails identification rather than running.
//!    - *No cartridge RAM size and no initial RAM contents.*
//!    - *No fix-bank type, no Z80 bank profile, no ADPCM routing beyond shared
//!      or separate.*
//!    - *No region declared size beyond the stored size.* The unfilled tail of
//!      a P region (layout quirk 3) is not representable, so a `.neo` P is
//!      exactly as long as its data.
//!    - *No encrypted M1 and no microcontroller member.*
//!    - *Size fields are 32 bits*, so a region is under 4 GiB. Real regions are
//!      far below that (C is at most 64 MiB in the catalogue).
//! 7. **Metadata.** Name, manufacturer, year, genre and screenshot are display
//!    data. They never feed identity. The text encoding of name and manufacturer
//!    is not defined in the loader (U-2425). The reader treats the bytes as
//!    ASCII and replaces any byte above `$7F` with `?` for display.
//! 8. **Export rule.** Export is allowed only for a recipe whose behaviour a
//!    plain `.neo` reproduces: no running device, V-B absent or non-empty, P
//!    larger than zero, and every region fully determined by the stored bytes.
//!    Otherwise the exporter refuses with a typed error naming the missing
//!    capability (plan D6). The header gets the NGH from the recipe, the
//!    metadata from layer 1 and zero for year, genre or screenshot when the
//!    catalogue has no value.
//! 9. **Round trip.** Import then export must reproduce the same region bytes
//!    and the same NGH. The file hash can differ when metadata or reserved bytes
//!    differ, because those bytes are not identity.
//!
//! # Known unknowns
//!
//! - U-2425: trailing bytes, name encoding, the use of reserved header bytes,
//!   and writer differences between tools.
//!
//! # References
//!
//! 1. Geolith loader (`ref: Geolith@b165a0d:src/geo_neo.c:49-140` for the header,
//!    sizes and region order, `:142-340` for the NGH handling and byte probes,
//!    `:266-285` for the S repair; `ref: Geolith@b165a0d:src/geo_m68k.c:1471-1479`
//!    for the P swap). Confidence `single-source (Geolith)` for the container,
//!    as the clean-room row states that Geolith reads `.neo` we export.
//! 2. MAME software list word-swap members, CC0-1.0 (`ref:
//!    MAME@7713cf7:hash/neogeo.xml:34-70`) and `FBNeo` P handling (`ref:
//!    FBNeo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:3743-3755`).
//!
//! Provenance. The field order, sizes and the 4096-byte data start were read from
//! the loader above. The header fields at offset 94 and beyond were not read
//! (the loader ignores them). The public documentation of the format by its
//! authors was not re-read for this spec.
