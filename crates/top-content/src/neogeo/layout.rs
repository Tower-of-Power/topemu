// SPDX-License-Identifier: MPL-2.0
//! Neo Geo cartridge regions, load operations and normalized byte order (S-NG-CART, part 1).
//!
//! This is a specification module. It holds no code yet. I-NG-PREP1 and the
//! catalogue tool implement it. The runtime mapping of these regions (P bank
//! window, Z80 banking, ADPCM buses) is in `top-cart::neogeo` (the module
//! headers `neogeo`, `z80_banking` and `pcm_buses`). The `.neo` container is in
//! [`super::neo_format`] and the two catalogue layers are in
//! [`super::catalogue`].
//!
//! # Used in
//!
//! Neo Geo AES home cartridges and MVS arcade cartridges (M-NG). A cartridge is
//! two boards. The CHA board holds C, S and M1 and the NEO-ZMC logic. The PROG
//! board holds P and V and, on later titles, the bank and protection chips
//! \[1]. Both boards sit in the same cartridge and the bytes are the same on AES
//! and MVS for nearly every title \[2].
//!
//! # Overview
//!
//! A cartridge presents six regions to the console. The importer turns a set of
//! dump files into six *normalized* regions with the load operations below. The
//! core and the prepared-image container (`prepared.rs`, #1000) only see
//! normalized bytes. Everything on this page is a fact about media layout. The
//! behaviour of the chips that read the regions is in the `top-cart::neogeo`
//! headers.
//!
//! ```text
//! Tag  Name  Holds                       Read by                     Normalized form
//! 1    P     68000 program               68000 ($000000, $200000)    big-endian bytes, 16-bit words
//! 2    S     fix-layer tiles (8x8, 4bpp) LSPC2 (fix fetch)           32-byte tiles, see quirk 8
//! 3    M1    Z80 program                 Z80 (via NEO-ZMC)           the member bytes, once, see quirk 10
//! 4    VA    ADPCM-A samples             YM2610 ADPCM-A (24-bit bus) the member bytes
//! 5    VB    ADPCM-B samples (optional)  YM2610 ADPCM-B (24-bit bus) the member bytes
//! 6    C     sprite tiles (16x16, 4bpp)  LSPC2 (sprite fetch)        128-byte tiles, planes interleaved
//! ```
//!
//! The tags are the region tags of the prepared-image format. A cartridge can
//! also carry two things no region represents. Thirty-two catalogue entries
//! have an encrypted Z80 member (`audiocrypt`, 512 KiB) that the protection
//! step turns into M1 (S-NG-PROT). Four entries have a microcontroller member
//! for the multi-play board (`mcu`, 4 or 8 KiB). The core runs no image of that
//! controller, so those four entries are unsupported until a recipe says
//! otherwise \[2].
//!
//! ## Size ranges seen in the pinned catalogue
//!
//! The pinned MAME software list (307 entries) declares these region sizes
//! \[2]. They are facts about media, not limits of the hardware. Sizes are the
//! declared region size, which can exceed the loaded bytes (quirk 3).
//!
//! ```text
//! Region  Smallest   Largest     Most common sizes (count)
//! P       $080000    $900000     $100000 (119), $200000 (55), $500000 (52), $900000 (21)
//! S       $020000    $080000     $040000 (229), $020000 (63), $080000 (15)
//! M1      $010000    $080000     $020000 (212), $010000 (26), $040000 (25), $080000 (12), $030000 (1)
//! VA      $080000    $1000000    $1000000 (91), $200000 (53), $400000 (31), $600000 (21)
//! VB      $080000    $200000     present in 21 entries; $080000 (13)
//! C       $100000    $4000000    $4000000 (68), $400000 (43), $1000000 (29), $2000000 (28)
//! ```
//!
//! # Load operations
//!
//! A *recipe* (catalogue layer 2) builds each region from members with an
//! ordered list of operations. The operation names below are `TopEmu`'s. The
//! sources use their own macro and flag names for the same ideas. The catalogue
//! stores only our names (CLEAN-ROOM, "Third-party data in the repository").
//! Offsets are byte offsets from the start of the region. Operations apply in
//! list order and a later write replaces an earlier one.
//!
//! ```text
//! Operation          Effect
//! Copy(offset)       member bytes go to offset, offset+1, ...
//! Continue(offset)   the NEXT chunk of the SAME member goes to offset, with the
//!                    same interleave as the operation before it
//! Reload(offset)     the SAME member, again from its first byte, goes to offset
//! Fill(offset,n,v)   n bytes of value v at offset, no member
//! Skip(n)            the next n bytes of the member are read and not stored
//! Lane2(offset)      stride 2: member byte k goes to offset + 2k (offset 0 or 1 picks the lane)
//! Lane4(offset)      stride 4: member byte k goes to offset + 4k (offset 0..3 picks the lane)
//! WordSwap           swap the two bytes of every 16-bit word before storing
//! WordLane4(offset)  stride 4 in words: member word k goes to offset + 4k, bytes swapped (offset 0 or 2)
//! ```
//!
//! Evidence of each operation in the pinned software list \[2]:
//!
//! 1. **Copy** is the default for S, M1, V and most members. **`WordSwap`** is
//!    used for 479 P members and for 18 V-A members (a few sample ROMs are also
//!    dumped in word-swapped order, so V is not always a plain Copy). **Lane2**
//!    with lane 0 and lane 1 is used for 1,592 C members (the C pairs) and 20 P
//!    members. **Lane4** is used for 76 C members of four-chip boards, with the
//!    lanes in the order 0, 2, 1, 3 in the first entry that uses it. **`WordLane4`**
//!    is used for ten P members of the late large boards (offsets 0 and 2).
//!    **Continue** (83 uses: 49 in P after `WordSwap`, 28 in C after Lane2, 4 in M1
//!    and 2 in S) places the next chunk of a member that is larger than the
//!    first range, at a higher offset, for example a 2 MiB C member that supplies
//!    bytes at `$000000` and again at `$400000`. **Fill** (49 uses: 46 in S, 2 in P,
//!    1 in M1) writes a constant, always zero in the entries inspected, over a
//!    region range with no member. **Skip** (3 uses, all in S) discards chip data
//!    the cartridge does not use. **Reload** is used by the arcade driver
//!    tables, which load the Z80 member at offset 0 and again at offset `$10000`
//!    (quirk 10) \[3]. The software list does not use it, because its loader
//!    duplicates the Z80 member itself \[4]. The counts were measured on the
//!    pinned list. Confidence `consensus` that this operation set covers the
//!    catalogue (software list and driver tables express the same effects).
//! 2. **Order inside a pair.** A C pair is two chips, one for even bytes and
//!    one for odd bytes of the normalized region. The odd-numbered chip (C1,
//!    C3, ...) supplies the even bytes (lane offset 0), the even-numbered chip
//!    the odd bytes (offset 1). Several pairs fill successive ranges (C1/C2 at
//!    the start, C3/C4 at the next range and so on). The offsets the recipe
//!    gives are the authority, not the member names \[2].
//! 3. **Declared size beats loaded size.** A region is declared with a size and
//!    members fill part of it. Unfilled bytes are `$00` in the normalized
//!    region, which is what the pinned MAME loader produces \[2]\[3]. A 512 KiB
//!    P member in a 1 MiB P region leaves the upper half zero. `FBNeo` mirrors
//!    such a P ROM instead (the 68000 window sees the 512 KiB twice) \[5].
//!    Contract: MAME (the reference for the cartridge board), `single-source
//!    (MAME)`. Reading past the data on a real board is unknown (U-2418).
//! 4. **Normalized P is big-endian.** The 68000 sees big-endian 16-bit words.
//!    The dump files of the P members hold each 16-bit word with its bytes in
//!    little-endian order (a "word swap" ROM). Normalization applies `WordSwap`,
//!    so the first P byte the 68000 fetches is byte 1 of the first member word
//!    \[2]\[6]. A `.neo` file stores P in the member (swapped) order and the
//!    reader swaps it at load \[7]. Confidence `consensus` (software list,
//!    Geolith, `FBNeo`'s 16-bit swap on load).
//!
//!    The reset vector pair and the `NEO-GEO` header at `$000100` are bytes of
//!    the normalized P region. The first `$80` bytes of the 68000 address space
//!    can read the BIOS vectors instead of P (S-NG-SYS, system latch).
//! 5. **C tile format (plane order).** A sprite tile is 16 by 16 pixels at 4
//!    bits per pixel and takes 128 bytes. The tile at code `n` starts at byte
//!    `128 n` of normalized C. Rows are 4 bytes. For row `y` (0..15):
//!    the right eight pixels (8..15) are at tile offset `4y`; the left eight
//!    pixels (0..7) are at tile offset `$40 + 4y`. Inside the four bytes
//!    `b0..b3` of a half-row, pixel `i` of that half (0 is leftmost) takes
//!    bit `i` of each byte and builds its colour index as
//!
//!    ```text
//!    colour bit 0 <- b0     colour bit 1 <- b2     colour bit 2 <- b1     colour bit 3 <- b3
//!    ```
//!
//!    This is the cartridge order. Geolith's Neo Geo CD sprite RAM uses a
//!    different byte order (`b1 b0 b3 b2`), which is not the cartridge format and
//!    does not enter normalized C \[8]. The tile code has 20 bits: 16 bits from
//!    the sprite map entry and 4 bits from the attribute word \[9]. Confidence
//!    `consensus (MAME, Geolith)` for plane order, halves and the bit of each
//!    pixel (bit `i` of a half-row byte is pixel `i`, counted from the left).
//!    `FBNeo`'s sprite decode was not read.
//! 6. **C size and wrap.** A tile fetch beyond the loaded data wraps. MAME's
//!    live sprite path masks the pixel-expanded tile address (256 bytes per
//!    tile, so twice the source size). The mask is the all-ones value below
//!    the highest set bit of `2 * length - 1`, which in source bytes wraps at
//!    the next power of two of the C length. Tiles between the loaded length
//!    and that power of two read a zero-filled buffer, not a modulo wrap
//!    (a 6 MiB C wraps at 8 MiB, and its last 2 MiB read as transparent)
//!    \[10]. Geolith takes the tile address modulo the loaded size \[11]. The
//!    two agree for power-of-two sizes. The catalogue has C sizes of `$600000`
//!    (6 MiB) and similar, so they differ for those entries. Contract: MAME
//!    (mask against the next power of two) until U-2422 is settled. The largest
//!    C in the catalogue is 64 MiB (`$4000000`), which the 20-bit tile code
//!    (128 MiB) covers.
//! 7. **C pairs and chips of different sizes.** One physical pair can be larger
//!    than the next pair. The recipe states each pair's offset. The importer
//!    never infers an offset from member order.
//! 8. **S tile format.** An S tile is 8 by 8 pixels at 4 bits and takes 32
//!    bytes, `32 n` for tile code `n`. Each byte holds two pixels, the low nibble
//!    is the left one. The four byte columns of a row are stored in the order
//!    `$10, $18, $00, $08` (pixels 0-1, 2-3, 4-5, 6-7), and row `r` (0..7) adds
//!    `r` to the column base. A 12-bit tile code reaches 128 KiB. Larger S
//!    regions (256 KiB, 512 KiB) need the fix-bank logic of S-NG-AV and S-NG-PROT
//!    (line, tile and CMC bank types). Confidence `consensus` (MAME, Geolith).
//! 9. **S and C from one member.** On the CMC boards the S data of a title can
//!    be stored inside the last block of C (a transform in S-NG-PROT). The
//!    importer must hash the *normalized* S, whether it came from an S member or
//!    from C. Third-party `.neo` tools have produced a wrong S for one such
//!    title, so an imported `.neo` S is never trusted without its recipe
//!    (see [`super::neo_format`] quirk 6) \[7].
//! 10. **M1 is stored once. The doubled image is a mapping detail.** The Z80
//!     reads M1 through four banked windows (NEO-ZMC). MAME builds a second copy
//!     of the member at offset `$10000` so the banked windows are plain offsets
//!     into a flat buffer \[3]\[4]. `TopEmu` stores M1 once, at the member length,
//!     and maps the windows against offset 0 (`z80_banking`). The prepared image
//!     therefore holds M1 once. A recipe may state the Z80 member as a plain
//!     Copy. Reload is not needed for M1.
//! 11. **V-A and V-B are separate regions.** The recipe decides V-A and V-B.
//!     An absent V-B means "the ADPCM-B bus reads the V-A bytes" (`pcm_buses`
//!     quirk 2). A present V-B of any size, including zero, is a separate bus.
//!     This settles the question the prepared-image container leaves open
//!     (container quirk 1).
//! 12. **Member names do not identify members.** AES and MVS dumps of the same
//!     ROM often carry different file names. The importer matches by SHA-1
//!     (then CRC32 and size when only a CRC is known) and not by name \[2].
//!
//! # Region sizes that need a decision
//!
//! P, S, M1 and V regions in the list are not always powers of two (P
//! `$300000`, `$500000`, `$900000`; V `$600000`, `$300000`; M1 `$30000`). Their
//! runtime behaviour is in the headers of `top-cart::neogeo`. Each region
//! keeps its recipe length in the prepared image. The core never pads a
//! region to a power of two.
//!
//! # Known unknowns
//!
//! - U-2418: reads past the loaded P data, bank register lane and width.
//! - U-2420: reads past the end of V-A or V-B.
//! - U-2422: sprite fetch beyond the loaded C data, and sizes that are not powers of two.
//! - U-2423: fix-layer reads beyond the loaded S data and the S region padding.
//! - U-2424: M1 sizes that are not powers of two or exceed 256 KiB.
//!
//! # References
//!
//! 1. MAME `neogeo.cpp` board notes, "Neo-Geo game PCB infos"
//!    (`ref: MAME@7713cf7:src/mame/snk/neogeo.cpp:185-212`). Single-source
//!    for the chip functions (the notes quote the community wiki, which was
//!    not re-read for this spec).
//! 2. MAME `neogeo` software list, CC0-1.0 (`ref:
//!    MAME@7713cf7:hash/neogeo.xml`). Region sizes and operation counts above
//!    were measured on this revision with a throwaway script. Entry
//!    `nam1975` at `:34-70`, continue at `:2165-2168`, skip at `:11366-11368`,
//!    four-way lanes at `:511-514`, 32-bit word swap at `:9362-9363`, clones at
//!    `:123`, `:307`.
//! 3. MAME arcade driver tables: audio macros (`ref:
//!    MAME@7713cf7:src/mame/snk/neogeo.cpp:2296-2350`) and the first title
//!    (`:3065-3085`).
//! 4. MAME cartridge slot loader (`ref:
//!    MAME@7713cf7:src/devices/bus/neogeo/slot.cpp:227-312`).
//! 5. `FBNeo` P mapping for small P ROMs (`ref:
//!    FBNeo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:1212-1224`).
//! 6. Geolith P load (`ref:
//!    Geolith@b165a0d:src/geo_m68k.c:1471-1479`).
//! 7. Geolith `.neo` loader (`ref: Geolith@b165a0d:src/geo_neo.c:49-140,266-285`).
//! 8. Geolith C fetch with the CD and cartridge byte orders (`ref:
//!    Geolith@b165a0d:src/geo_lspc.c:750-776`).
//! 9. MAME sprite tile code (`ref:
//!    MAME@7713cf7:src/mame/snk/neogeo_spr.cpp:375`) and Geolith
//!    (`ref: Geolith@b165a0d:src/geo_lspc.c:870-880`).
//! 10. MAME sprite fetch and decode (`ref:
//!     MAME@7713cf7:src/mame/snk/neogeo_spr.cpp:392-395,662-710`; the decode at
//!     `:613-646` belongs to a reference-only class that its own comment marks
//!     as unused) and region mask (`:542-561`,
//!     `src/devices/bus/neogeo/slot.cpp:43-58`).
//! 11. Geolith sprite tile base (`ref:
//!     Geolith@b165a0d:src/geo_lspc.c:355-357,925`).
//!
//! Fix-tile decode: MAME `neogeo_spr.cpp:180-260`, Geolith `geo_lspc.c:576-596`.
//!
//! Provenance. Reference sources were read at the pinned revisions in a
//! scratch directory, which was deleted. No code or text of those sources is
//! copied. The clean-room table in `docs/process/CLEAN-ROOM.md` names MAME as
//! the cartridge reference and Geolith as the shared-chip reference.
