// SPDX-License-Identifier: MPL-2.0
//! Neo Geo cartridge systems (AES, MVS): firmware inventory per board row (CORPUS0).
//!
//! This is a specification module (M-NG CORPUS0, issue #824). It holds no code
//! yet. The BIOS loader cut (BOOT1) implements it. Board behaviour, the
//! firmware roles and the Q5 source swap are S-NG-SYS
//! (`crates/top-core/src/neogeo/board.rs`, "Firmware roles and accepted images").
//! This header adds what the private corpus showed: which images exist, their
//! sizes and byte order, which board rows accept them and what is missing.
//!
//! # Used in
//!
//! The Neo Geo AES and MVS BIOS loader and the library's firmware check. Not the
//! Neo Geo CD, whose catalogue is [`super::ngcd`]. The two systems share the L0
//! image only.
//!
//! # Overview
//!
//! Four firmware roles exist on the cartridge boards. Identity is the SHA-1 of
//! the file bytes as the reference sets store them. File names are lookup hints.
//!
//! ```text
//! Role   Chip / file           Size      Loaded by
//! BIOS   68000 system ROM      128 KiB   every row; two MV-1C mask ROMs are 512 KiB (quirk 3)
//! SM1    Z80 system ROM        128 KiB   MVS rows only
//! SFIX   system fix-layer ROM  128 KiB   MVS rows only
//! L0     000-lo, Y-zoom table  128 KiB   every row (and the Neo Geo CD)
//! ```
//!
//! Board rows used below (S-NG-SYS "Used in" and "Chipset revisions"):
//!
//! - `MVS`: any MVS board, MV-1 through MV-6F. MAME offers every MVS BIOS on
//!   every MVS board model. The board in an image's description is the board
//!   it was dumped from. A BIOS whose slot count does not match the board's
//!   sense bits shows its piracy screen ([U-2408]).
//! - `MVS-game`: an MVS image that a single game ships with and needs
//!   (Irritating Maze).
//! - `AES`: the home console. It loads BIOS and L0 only and never SM1 or SFIX
//!   (S-NG-SYS quirk 12).
//! - `AES-dev`: the AES base board running the official development ROM.
//!
//! # Firmware inventory
//!
//! SHA-1 and size are over the file bytes. *Corpus* names the archives of the
//! maintainer's private corpus that hold the image (verified 2026-12-17; key
//! below). The CRC32 column lets a reader match sources that give only a CRC.
//!
//! ```text
//! File (MAME name)          SHA-1                                     Bytes    CRC32     Role  Rows            Description (source)                Corpus
//! sp-s2.sp1                 4f5ed7105b7128794654ce82b51723e16e389543  131072   9036d879  BIOS  MVS             Europe, 1 slot (also 2, 4)  [1]     A B
//! sp-s.sp1                  09576ff20b4d6b365e78e6a5698ea450262697cd  131072   c7f2fa45  BIOS  MVS             Europe, 4 slot, earlier     [1]     A B
//! sp-45.sp1                 cdf1f49e3ff2bac528c21ed28449cf35b7957dc1  524288   03cc9f6a  BIOS  MVS             Asia, NEO-MVH MV-1C         [1]     A B
//! sp-s3.sp1                 720a3e20d26818632aedf2c2fd16c54f213543e1  131072   91b64be3  BIOS  MVS             Asia, MV-1B                 [1]     A B
//! sp-u2.sp1                 5c6bba07d2ec8ac95776aa3511109f5e1e2e92eb  131072   e72943de  BIOS  MVS             US, 2 slot                  [1]     A B
//! sp-e.sp1                  5dbff7531cf04886cde3ef022fb5ca687573dcb8  131072   2723a5b5  BIOS  MVS             US, 6 slot (older)          [1]     A B
//! sp1-u2                    62d372269e1b3161c64ae21123655a0a22ffd1bb  131072   62f021f4  BIOS  MVS             US, 4 slot                  [1]     A B
//! sp1-u4.bin                866817f47aa84d903d0b819d61f6ef356893d16a  131072   1179a30f  BIOS  MVS             US, 4 slot (MV-4F)          [1]     A B
//! sp1-u3.bin                73d774746196f377111cd7aa051cc8bb5dd948b3  131072   2025b7a2  BIOS  MVS             US, 6 slot                  [1]     A B
//! vs-bios.rom               ecf01eda815909f1facec62abf3594eaa8d11075  131072   f0e8f27d  BIOS  MVS             Japan, versus, v3           [1]     A B
//! sp-j2.sp1                 b6f97acd282fd7e94d9426078a90f059b5e9dd91  131072   acede59c  BIOS  MVS             Japan, older                [1]     A B
//! sp1.jipan.1024            18a987ce2229df79a8cf6a84f968f0e42ce4e59d  131072   9fb0abe4  BIOS  MVS             Japan, older                [1]     A B
//! japan-j3.bin              e92910e20092577a4523a6b39d578a71d4de7085  131072   dff6d41f  BIOS  MVS             Japan, MV-1B, latest        [1]     A B
//! sp1-j3.bin                46b2b409b5b68869e367b40c846373623edb632a  131072   fbc6d469  BIOS  MVS             Japan, 6 slot               [1]     A B
//! sp-j3.sp1                 52c21ea817928904b80745a8c8d15cbad61e1dc1  524288   486cb450  BIOS  MVS             Japan, NEO-MVH MV-1C        [1]     A B
//! sp-1v1_3db8c.bin          fe1c6dd3dfcf97d960065b1bb46c1e11cb7bf271  131072   162f0ebe  BIOS  MVS             Japan, hotel custom board   [1]     A B
//! 236-bios.sp1              de369cb4a7df147b55168fa7aaf0b98c753b735e  131072   853e6b96  BIOS  MVS-game        Irritating Maze, Asia MV-1B [2][6]  D
//! 236-bios_japan_hack.sp1   f4aa64bfe0b93e5df07b4fe2e0f638d91c7f2e71  131072   02bf4426  BIOS  MVS-game        Irritating Maze, Japan, hack? [2]   D
//! neo-epo.bin               1b3b22092f30c4d1b2c15f04d1670eb1e9fbea07  131072   d27a71f1  BIOS  AES             Asia / export console  [3][6]       C E
//! neo-po.bin                4e4a440cae46f3889d20234aebd7f8d5f522e22c  131072   16d0c132  BIOS  AES             Japan console          [3][6]       C E
//! neodebug.rom              081c49aa8cc7dad5939833dc1b18338321ea0a07  131072   698ebb7d  BIOS  AES-dev         official development ROM [3][6]     C E (E: neodebug.bin)
//! uni-bios_4_0.rom          938a0bda7d9a357240718c2cec319878d36b8f72  131072   a7aab458  BIOS  MVS AES         Universe BIOS 4.0      [4]          A B C
//! uni-bios_3_3.rom          0ad92efb0c2338426635e0159d1f60b4473d0785  131072   24858466  BIOS  MVS AES         Universe BIOS 3.3      [4]          A B C
//! uni-bios_3_2.rom          c92f18c3f1edda543d264ecd0ea915240e7c8258  131072   a4e8b9b3  BIOS  MVS AES         Universe BIOS 3.2      [4]          A B C
//! uni-bios_3_1.rom          29329a3448c2505e1ff45ffa75e61e9693165153  131072   0c58093f  BIOS  MVS AES         Universe BIOS 3.1      [4]          A B C
//! uni-bios_3_0.rom          97a5eff3b119062f10e31ad6f04fe4b90d366e7f  131072   a97c89a9  BIOS  MVS AES         Universe BIOS 3.0      [4]          A B C
//! uni-bios_2_3.rom          5b02900a3ccf3df168bdcfc98458136fd2b92ac0  131072   27664eb5  BIOS  MVS AES         Universe BIOS 2.3      [4]          A B C
//! uni-bios_2_3o.rom         1b8a72c720cdb5ee3f1d735bbcf447b09204b8d9  131072   601720ae  BIOS  MVS AES         Universe BIOS 2.3, older [4]        A B C
//! uni-bios_2_2.rom          5241a4fb0c63b1a23fd1da8efa9c9a9bd3b4279c  131072   2d50996a  BIOS  MVS AES         Universe BIOS 2.2      [4]          A B C
//! uni-bios_2_1.rom          c23732c4491d966cf0373c65c83c7a4e88f0082c  131072   8dabf76b  BIOS  MVS AES         Universe BIOS 2.1      [4]          A B C
//! uni-bios_2_0.rom          37bcd4d30f3892078b46841d895a6eff16dc921e  131072   0c12c2ad  BIOS  MVS AES         Universe BIOS 2.0      [4]          A B C
//! uni-bios_1_3.rom          eca8851d30557b97c309a0d9f4a9d20e5b14af4e  131072   b24b44a0  BIOS  MVS AES         Universe BIOS 1.3      [4]          A B C
//! uni-bios_1_2.rom          682e13ec1c42beaa2d04473967840c88fd52c75a  131072   4fa698e9  BIOS  MVS             Universe BIOS 1.2      [4]          A B
//! uni-bios_1_2o.rom         af88ef837f44a3af2d7144bb46a37c8512b67770  131072   e19d3ce9  BIOS  MVS             Universe BIOS 1.2, older [4]        A B
//! uni-bios_1_1.rom          4153d533c02926a2577e49c32657214781ff29b7  131072   5dda0d84  BIOS  MVS             Universe BIOS 1.1      [4]          A B
//! uni-bios_1_0.rom          3b4c0cd26c176fc6b26c3a2f95143dd478f6abf9  131072   0ce453a0  BIOS  MVS             Universe BIOS 1.0      [4]          A B
//! neopen.sp1                11f95ee6c73b1bcc11d03d5b3127ba5948920c76  131072   cb915e76  BIOS  (none adopted)  NeoOpen BIOS 0.1 beta  [7]          E
//! sm1.sm1                   42f9d7ddd6c0931fd64226a60dc73602b2819dcf  131072   94416d67  SM1   MVS             from a NEO-MVH MV1FS board [5]      A B
//! sfix.sfix                 fd4a618cdcdbf849374f0a50dd8efe9dbab706c3  131072   c2ea0cfd  SFIX  MVS             from a NEO-MVH MV1FS board [5]      A B
//! 000-lo.lo                 5992277debadeb64d1c1c64b0a92d9293eaf7e4a  131072   5a86cff2  L0    MVS AES         Y-zoom table           [3][5]       A B C
//! ```
//!
//! Corpus key. Each archive is named by its set and its own SHA-1.
//!
//! ```text
//! A  libretro system pack `neogeo.zip`          deb62b0074b8cae4f162c257662136733cfc76ad   34 members (also the BIOS pool's copy)
//! B  MAME merged arcade set `neogeo.zip`        deb62b0074b8cae4f162c257662136733cfc76ad   byte-identical to A
//! C  MAME merged arcade set `aes.zip`           23c66caa80b93199914fae246a5ea6e84db1be29   15 members
//! D  MAME merged arcade set `irrmaze.zip`       09e81aa3ba3800725d5534e4fd601f0d0162e81e   game set, holds both 236 BIOS images
//! E  FBNeo arcade set `neogeo.zip`              cdbde4e73d49ed3a682b99f66c231eb3dfd90dc7   38 members: everything in A plus the three AES images and NeoOpen
//! ```
//!
//! Every image in MAME's tables at the pinned revision is in the corpus: 16 MVS,
//! 3 AES, 15 Universe BIOS, SM1, SFIX and L0 \[1]\[3]\[4]\[5], and the two
//! Irritating Maze images \[2]. No archive held an image outside those tables
//! except `NeoOpen` (E). The archives that carry system ROMs (A, B and E) each
//! hold exactly one SM1 and one SFIX, the same pair; C and D hold none.
//!
//! # Behaviour and quirks
//!
//! 1. **Byte order.** The BIOS images store each 16-bit word with its low
//!    byte first. Swapping each byte pair gives a reset stack pointer in work
//!    RAM and a reset PC inside the C00000 BIOS window. This was observed on
//!    35 of the 37 BIOS images above (the first eight bytes, 2026-12-17); the
//!    two Irritating Maze images were not checked, and MAME loads them with the
//!    same word swap \[2]. MAME loads the others
//!    the same way, with its word-swap load \[1]\[3]. SM1, SFIX and L0 are byte
//!    data and load as stored. The loader swaps BIOS words; identity stays the
//!    hash of the stored file.
//! 2. **AES rows never take SM1 or SFIX.** Restated from S-NG-SYS quirk 12. The
//!    AES set in MAME lists no SM1 or SFIX \[3]. A loader that finds the MVS
//!    pair next to an AES BIOS ignores it.
//! 3. **The 512 KiB MV-1C images carry one 128 KiB program.** In `sp-45.sp1` the
//!    four 128 KiB quarters are identical (each quarter's SHA-1 is
//!    `0bda0ee6062ebfe17cf318a5d332488553ed1f21`). In `sp-j3.sp1` the first
//!    quarter (`de3732ca516d82606e222c9a8f451f7dc2324461`) is the program and the
//!    other three are all `0xFF`. Mapping only the first 128 KiB, as MAME and
//!    Geolith do, therefore loses no code from either dump. Whether the
//!    hardware banks the upper part stays open, but no dumped data depends on
//!    it. Single-source (corpus, one dump of each). [U-2410]
//! 4. **Universe BIOS on the AES.** Versions 1.3 and later run on both board
//!    families; 1.2 and older are MVS only (MAME's grouping \[4], and its AES set
//!    lists 1.3 to 4.0 only \[3]). It is a third-party image with per-claim
//!    eligibility, as S-NG-SYS states.
//! 5. **Game-carried BIOS.** Irritating Maze is an MVS-only game whose set
//!    carries a trackball BIOS. MAME offers its Asia image (`236-bios.sp1`), a
//!    Japanese image that MAME suspects is a hack of it, and Universe BIOS 2.2 or
//!    later with joystick play as a cheat \[2]. `FBNeo` lists the Asia image with
//!    the same CRC \[6]. These images belong to that game's row and are never a
//!    general MVS choice.
//! 6. **Kizuna Encounter 4-way.** The 4-player version is the same cartridge as
//!    *Kizuna Encounter* on an MV-1B or MV-1C with the FTC1B JAMMA splitter.
//!    MAME offers only `sp-45.sp1` and `japan-j3.bin` for it, the two BIOS it
//!    knows to support the splitter \[8]. Both are in the corpus. The row is a
//!    board configuration, not a firmware image.
//! 7. **`NeoOpen`.** An open-source replacement BIOS, version 0.1 beta, listed
//!    only by `FBNeo` (CRC only, \[7]); the SHA-1 above is from the corpus. No board
//!    row adopts it. A later decision may add it as a diagnostic option.
//!
//! # Missing firmware
//!
//! - **The MV-1B system Z80 ROM.** MAME's board table says the MV-1B has no SM1
//!   ROM. No reference set and no corpus archive holds an MV-1B-specific SM1,
//!   SFIX or "no SM1" configuration. The MV-1B row runs with the single SM1
//!   until an MV-1B trace settles it. [U-2410]
//! - **SM1 / SFIX from other boards.** Each archive that carries system ROMs
//!   (A, B, E) holds exactly one SM1 and one SFIX, the MV1FS pair. Images from earlier boards (MV-1, MV-2B,
//!   MV-4, MV-6) are not catalogued anywhere we read. [U-2410]
//! - **An MVS development BIOS.** None in any source. The only development ROM is
//!   the AES `neodebug.rom`. [U-2412]
//! - **The curated BIOS pool lacks the AES images.** The three AES images are not
//!   in the libretro pack (A). They are present in C and E. A gate that needs
//!   them fetches them from one of those archives.
//! - **Undumped revisions.** No BIOS was found whose hash is not
//!   in a reference table, except `NeoOpen`. Other undumped revisions, if they
//!   exist, are not known to this inventory.
//!
//! # Demo rows
//!
//! The private demo matrix (five unprotected sets and one exact revision per
//! protection recipe, with the member hashes checked) is in issue #824. Set
//! names and hashes only. The protection recipe of each set is S-NG-PROT's
//! (issue #843), not this module's.
//!
//! # Known unknowns
//!
//! - [U-2408] — System-type and slot-count sense bits
//! - [U-2410] — BIOS role matrix per board and the 512 KiB BIOS
//! - [U-2412] — Debug DIPs and the development BIOS
//!
//! # References
//!
//! Pinned revisions are those in `docs/process/CLEAN-ROOM.md` (the Neo Geo AES
//! / MVS cartridge row). Only hashes, sizes, names and the descriptions'
//! facts are taken. The descriptions are in our words.
//!
//! 1. MAME `src/mame/snk/neogeo.cpp`, MVS BIOS table —
//!    `ref: mame@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeo.cpp:2253-2295`.
//! 2. MAME, Irritating Maze set —
//!    `ref: mame@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeo.cpp:8025-8052`.
//! 3. MAME, AES set (BIOS images, L0, no SM1/SFIX) —
//!    `ref: mame@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeo.cpp:2402-2423`.
//! 4. MAME, Universe BIOS groups (2.2 and newer, 1.3 to 2.1, 1.2 and older) —
//!    `ref: mame@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeo.cpp:2204-2252`.
//! 5. MAME, system SM1, SFIX and L0 loads and the `neogeo` set —
//!    `ref: mame@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeo.cpp:2296-2394`.
//! 6. `FBNeo` BIOS list (AES images, trackball BIOS) —
//!    `ref: FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/d_neogeo.cpp:1676-1678,1798`.
//! 7. `FBNeo`, `NeoOpen` BIOS entry —
//!    `ref: FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/d_neogeo.cpp:1701`.
//! 8. MAME, Kizuna Encounter 4-way set —
//!    `ref: mame@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeo.cpp:7315-7350`.
//! 9. S-NG-SYS, firmware roles and quirks 12 and 17 — `crates/top-core/src/neogeo/board.rs`.
//!
//! Provenance. Written 2026-12-17 for CORPUS0 (#824). Archive members were
//! hashed in memory from single-file copies that were deleted afterwards. The
//! reference files were read at the pinned revisions in a scratch folder and
//! removed. Nothing from them is copied here beyond the facts listed above.
