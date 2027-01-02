// SPDX-License-Identifier: MPL-2.0
//! Neo Geo cartridge systems (AES, MVS): firmware inventory per board row (CORPUS0).
//!
//! The inventory is a specification (M-NG CORPUS0, issue #824). The catalogue and
//! the per-row loader below implement it (I-NG-PREP1, issue #870). The BIOS
//! boot cut (BOOT1) feeds the result to the core. Board behaviour, the
//! firmware roles and the Q5 source swap are S-NG-SYS
//! (`crates/top-neogeo/src/board.rs`, "Firmware roles and accepted images").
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
//! # Loader behaviour (I-NG-PREP1)
//!
//! The code below the header resolves the files a host supplies for one board
//! row. It is our design from the quirks above and the ADR-0021 section "Boards,
//! firmware and resolution". No other source was consulted.
//!
//! 8. **Identity is the SHA-1 of the stored file.** The loader checks the size
//!    first (128 KiB for every role, plus 512 KiB for the BIOS role), then looks
//!    the SHA-1 up in the whole catalogue. A file name never takes part.
//! 9. **Typed errors, first failing role.** Roles are checked in the order BIOS,
//!    SM1, SFIX, L0 and the first failure is reported with the images the row
//!    accepts for that role, in catalogue order. Causes: missing role, wrong
//!    length, unknown hash, wrong role (the hash is catalogued for another role)
//!    and incompatible board (the hash is catalogued for this role, but not for
//!    this row). A host path that cannot be read is a separate I/O cause. Size
//!    is checked before the file is read.
//! 10. **Rows.** `MVS` loads BIOS, SM1, SFIX and L0 and accepts the stock MVS
//!     images and the Universe BIOS. `MVS-game` loads the same four roles and
//!     accepts only the game-carried BIOS images (quirk 5). `AES` loads BIOS and
//!     L0 and accepts the two console images and Universe 1.3 and later.
//!     `AES-dev` loads BIOS and L0 and accepts the development ROM only. An
//!     image whose rows column reads "none adopted" is identified and accepted
//!     by no row. A role a row does not load is neither opened nor checked
//!     (quirk 2). `MVS-game` taking the stock SM1, SFIX and L0 is our reading
//!     of "an MVS image that a single game ships with": the set carries a BIOS
//!     only. Confidence: derived from the inventory, not observed.
//! 11. **Normalization.** The BIOS is returned in guest byte order (each 16-bit
//!     word's bytes swapped, quirk 1) and cut to its first 128 KiB (quirk 3).
//!     The other roles are returned as stored. The machine identity records the
//!     SHA-256 of these guest-order bytes ([`Firmware::guest_sha256`]), never
//!     the stored file's SHA-1. The byte-order rule is applied to every BIOS
//!     row, including the two game-carried images that CORPUS0 did not check
//!     (quirk 1).
//! 12. **Eligibility.** [`Class`] carries the ADR-0021 claim rule: a Universe
//!     BIOS, the development ROM and an unadopted image refuse claims that need
//!     vendor behaviour ([`Resolved::vendor_claims`]).
//! 13. **Preference order.** [`accepted`] lists a row's images in catalogue
//!     order, which is the CORPUS0 order. The host's automatic MVS choice is the
//!     first image it finds, so `sp-s2.sp1` comes first.
//! 14. **Fixture interface.** The resolver takes the catalogue as a parameter
//!     in its private form, so tests build synthetic firmware and a synthetic
//!     catalogue from the hashes of their own bytes and never touch real
//!     images. As for the Neo Geo CD, only [`CATALOG`] is public.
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
//! 9. S-NG-SYS, firmware roles and quirks 12 and 17 — `crates/top-neogeo/src/board.rs`.
//!
//! Provenance. Written 2026-12-17 for CORPUS0 (#824). Archive members were
//! hashed in memory from single-file copies that were deleted afterwards. The
//! reference files were read at the pinned revisions in a scratch folder and
//! removed. Nothing from them is copied here beyond the facts listed above.
use super::{identity::Identity, images};
use sha1::{Digest, Sha1};
use sha2::Sha256;
use std::fmt;
use std::path::{Path, PathBuf};
use top_core::neogeo::{
    Board, Firmware as CoreFirmware, FirmwareError, board::BIOS_WINDOW_BYTES,
    board_profile::ZOOM_BYTES,
};

/// Revision of the catalogue below. Bump it when a row is added, removed or
/// changes its accepted board rows.
pub const CATALOG_REVISION: u16 = 1;

/// Size of every system image except the two mask-ROM BIOS files (quirk 3).
pub const IMAGE_BYTES: usize = BIOS_WINDOW_BYTES;
/// Size of the two NEO-MVH MV-1C mask-ROM BIOS files.
pub const MASK_ROM_BYTES: usize = 4 * BIOS_WINDOW_BYTES;

/// A firmware role.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Role {
    /// The 68000 system ROM.
    Bios,
    /// The Z80 system ROM (MVS rows only).
    Sm1,
    /// The system fix-layer ROM (MVS rows only).
    Sfix,
    /// The Y-zoom table (`000-lo`), shared with the Neo Geo CD.
    L0,
}

impl Role {
    /// Every role in load order.
    pub const ALL: [Role; 4] = [Role::Bios, Role::Sm1, Role::Sfix, Role::L0];

    /// Short name used in messages.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Bios => "BIOS",
            Self::Sm1 => "SM1",
            Self::Sfix => "SFIX",
            Self::L0 => "L0",
        }
    }

    /// File sizes the role accepts, as stored.
    #[must_use]
    pub const fn stored_lengths(self) -> &'static [usize] {
        match self {
            Self::Bios => &[IMAGE_BYTES, MASK_ROM_BYTES],
            Self::Sm1 | Self::Sfix | Self::L0 => &[IMAGE_BYTES],
        }
    }

    /// Size of the normalized image the core receives.
    #[must_use]
    pub const fn guest_len(self) -> usize {
        IMAGE_BYTES
    }
}

/// A board row of the inventory: the configuration a firmware set loads for.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Row {
    /// Any MVS board with its stock BIOS choices.
    Mvs,
    /// An MVS board running the BIOS that a single game carries.
    MvsGame,
    /// The home console.
    Aes,
    /// The home console running the official development ROM.
    AesDev,
}

const MVS: u8 = 1;
const MVS_GAME: u8 = 2;
const AES: u8 = 4;
const AES_DEV: u8 = 8;
const ALL_ROWS: u8 = MVS | MVS_GAME | AES | AES_DEV;

impl Row {
    /// Every row.
    pub const ALL: [Row; 4] = [Row::Mvs, Row::MvsGame, Row::Aes, Row::AesDev];

    const fn bit(self) -> u8 {
        match self {
            Self::Mvs => MVS,
            Self::MvsGame => MVS_GAME,
            Self::Aes => AES,
            Self::AesDev => AES_DEV,
        }
    }

    /// Short name used in messages.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Mvs => "MVS",
            Self::MvsGame => "MVS-game",
            Self::Aes => "AES",
            Self::AesDev => "AES-dev",
        }
    }

    /// The roles a row loads. An AES row never loads SM1 or SFIX (quirk 2).
    #[must_use]
    pub const fn roles(self) -> &'static [Role] {
        match self {
            Self::Mvs | Self::MvsGame => &Role::ALL,
            Self::Aes | Self::AesDev => &[Role::Bios, Role::L0],
        }
    }
}

/// How an image is positioned among the firmware choices.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Class {
    /// A vendor image of a console or board.
    Stock,
    /// A vendor image that one game ships with and needs.
    GameCarried,
    /// A third-party Universe BIOS: identified firmware with per-claim
    /// eligibility.
    Universe,
    /// The official development ROM, a diagnostic row.
    Development,
    /// Identified, but no board row adopts it.
    Unadopted,
}

impl Class {
    /// Whether a claim that needs vendor behaviour (movies, netplay,
    /// accuracy) may use an image of this class.
    #[must_use]
    pub const fn vendor_claims(self) -> bool {
        matches!(self, Self::Stock | Self::GameCarried)
    }
}

/// One catalogue row: an identified image.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Entry {
    /// The file name the reference sets use. A lookup hint, never identity.
    pub name: &'static str,
    /// Lower-case hex SHA-1 of the file bytes as stored.
    pub sha1: &'static str,
    /// File size in bytes.
    pub len: usize,
    /// The role the image fills.
    pub role: Role,
    /// The firmware class.
    pub class: Class,
    rows: u8,
}

impl Entry {
    /// Whether a board row accepts this image.
    #[must_use]
    pub const fn accepted_by(self, row: Row) -> bool {
        self.rows & row.bit() != 0
    }

    /// The rows that accept this image, in [`Row::ALL`] order.
    pub fn rows(self) -> impl Iterator<Item = Row> {
        Row::ALL
            .into_iter()
            .filter(move |row| self.accepted_by(*row))
    }
}

const fn bios(name: &'static str, sha1: &'static str, len: usize, rows: u8, class: Class) -> Entry {
    Entry {
        name,
        sha1,
        len,
        role: Role::Bios,
        class,
        rows,
    }
}

const fn system(name: &'static str, sha1: &'static str, role: Role, rows: u8) -> Entry {
    Entry {
        name,
        sha1,
        len: IMAGE_BYTES,
        role,
        class: Class::Stock,
        rows,
    }
}

/// The inventory, in preference order: the first stock Europe image of a row
/// is the host's automatic choice (ADR-0021, "Boards, firmware and
/// resolution"). Hashes are the SHA-1 of the file bytes as the reference sets
/// store them.
pub const CATALOG: &[Entry] = &[
    bios(
        "sp-s2.sp1",
        "4f5ed7105b7128794654ce82b51723e16e389543",
        IMAGE_BYTES,
        MVS,
        Class::Stock,
    ),
    bios(
        "sp-s.sp1",
        "09576ff20b4d6b365e78e6a5698ea450262697cd",
        IMAGE_BYTES,
        MVS,
        Class::Stock,
    ),
    bios(
        "sp-45.sp1",
        "cdf1f49e3ff2bac528c21ed28449cf35b7957dc1",
        MASK_ROM_BYTES,
        MVS,
        Class::Stock,
    ),
    bios(
        "sp-s3.sp1",
        "720a3e20d26818632aedf2c2fd16c54f213543e1",
        IMAGE_BYTES,
        MVS,
        Class::Stock,
    ),
    bios(
        "sp-u2.sp1",
        "5c6bba07d2ec8ac95776aa3511109f5e1e2e92eb",
        IMAGE_BYTES,
        MVS,
        Class::Stock,
    ),
    bios(
        "sp-e.sp1",
        "5dbff7531cf04886cde3ef022fb5ca687573dcb8",
        IMAGE_BYTES,
        MVS,
        Class::Stock,
    ),
    bios(
        "sp1-u2",
        "62d372269e1b3161c64ae21123655a0a22ffd1bb",
        IMAGE_BYTES,
        MVS,
        Class::Stock,
    ),
    bios(
        "sp1-u4.bin",
        "866817f47aa84d903d0b819d61f6ef356893d16a",
        IMAGE_BYTES,
        MVS,
        Class::Stock,
    ),
    bios(
        "sp1-u3.bin",
        "73d774746196f377111cd7aa051cc8bb5dd948b3",
        IMAGE_BYTES,
        MVS,
        Class::Stock,
    ),
    bios(
        "vs-bios.rom",
        "ecf01eda815909f1facec62abf3594eaa8d11075",
        IMAGE_BYTES,
        MVS,
        Class::Stock,
    ),
    bios(
        "sp-j2.sp1",
        "b6f97acd282fd7e94d9426078a90f059b5e9dd91",
        IMAGE_BYTES,
        MVS,
        Class::Stock,
    ),
    bios(
        "sp1.jipan.1024",
        "18a987ce2229df79a8cf6a84f968f0e42ce4e59d",
        IMAGE_BYTES,
        MVS,
        Class::Stock,
    ),
    bios(
        "japan-j3.bin",
        "e92910e20092577a4523a6b39d578a71d4de7085",
        IMAGE_BYTES,
        MVS,
        Class::Stock,
    ),
    bios(
        "sp1-j3.bin",
        "46b2b409b5b68869e367b40c846373623edb632a",
        IMAGE_BYTES,
        MVS,
        Class::Stock,
    ),
    bios(
        "sp-j3.sp1",
        "52c21ea817928904b80745a8c8d15cbad61e1dc1",
        MASK_ROM_BYTES,
        MVS,
        Class::Stock,
    ),
    bios(
        "sp-1v1_3db8c.bin",
        "fe1c6dd3dfcf97d960065b1bb46c1e11cb7bf271",
        IMAGE_BYTES,
        MVS,
        Class::Stock,
    ),
    bios(
        "236-bios.sp1",
        "de369cb4a7df147b55168fa7aaf0b98c753b735e",
        IMAGE_BYTES,
        MVS_GAME,
        Class::GameCarried,
    ),
    bios(
        "236-bios_japan_hack.sp1",
        "f4aa64bfe0b93e5df07b4fe2e0f638d91c7f2e71",
        IMAGE_BYTES,
        MVS_GAME,
        Class::GameCarried,
    ),
    bios(
        "neo-epo.bin",
        "1b3b22092f30c4d1b2c15f04d1670eb1e9fbea07",
        IMAGE_BYTES,
        AES,
        Class::Stock,
    ),
    bios(
        "neo-po.bin",
        "4e4a440cae46f3889d20234aebd7f8d5f522e22c",
        IMAGE_BYTES,
        AES,
        Class::Stock,
    ),
    bios(
        "neodebug.rom",
        "081c49aa8cc7dad5939833dc1b18338321ea0a07",
        IMAGE_BYTES,
        AES_DEV,
        Class::Development,
    ),
    bios(
        "uni-bios_4_0.rom",
        "938a0bda7d9a357240718c2cec319878d36b8f72",
        IMAGE_BYTES,
        MVS | AES,
        Class::Universe,
    ),
    bios(
        "uni-bios_3_3.rom",
        "0ad92efb0c2338426635e0159d1f60b4473d0785",
        IMAGE_BYTES,
        MVS | AES,
        Class::Universe,
    ),
    bios(
        "uni-bios_3_2.rom",
        "c92f18c3f1edda543d264ecd0ea915240e7c8258",
        IMAGE_BYTES,
        MVS | AES,
        Class::Universe,
    ),
    bios(
        "uni-bios_3_1.rom",
        "29329a3448c2505e1ff45ffa75e61e9693165153",
        IMAGE_BYTES,
        MVS | AES,
        Class::Universe,
    ),
    bios(
        "uni-bios_3_0.rom",
        "97a5eff3b119062f10e31ad6f04fe4b90d366e7f",
        IMAGE_BYTES,
        MVS | AES,
        Class::Universe,
    ),
    bios(
        "uni-bios_2_3.rom",
        "5b02900a3ccf3df168bdcfc98458136fd2b92ac0",
        IMAGE_BYTES,
        MVS | AES,
        Class::Universe,
    ),
    bios(
        "uni-bios_2_3o.rom",
        "1b8a72c720cdb5ee3f1d735bbcf447b09204b8d9",
        IMAGE_BYTES,
        MVS | AES,
        Class::Universe,
    ),
    bios(
        "uni-bios_2_2.rom",
        "5241a4fb0c63b1a23fd1da8efa9c9a9bd3b4279c",
        IMAGE_BYTES,
        MVS | AES,
        Class::Universe,
    ),
    bios(
        "uni-bios_2_1.rom",
        "c23732c4491d966cf0373c65c83c7a4e88f0082c",
        IMAGE_BYTES,
        MVS | AES,
        Class::Universe,
    ),
    bios(
        "uni-bios_2_0.rom",
        "37bcd4d30f3892078b46841d895a6eff16dc921e",
        IMAGE_BYTES,
        MVS | AES,
        Class::Universe,
    ),
    bios(
        "uni-bios_1_3.rom",
        "eca8851d30557b97c309a0d9f4a9d20e5b14af4e",
        IMAGE_BYTES,
        MVS | AES,
        Class::Universe,
    ),
    bios(
        "uni-bios_1_2.rom",
        "682e13ec1c42beaa2d04473967840c88fd52c75a",
        IMAGE_BYTES,
        MVS,
        Class::Universe,
    ),
    bios(
        "uni-bios_1_2o.rom",
        "af88ef837f44a3af2d7144bb46a37c8512b67770",
        IMAGE_BYTES,
        MVS,
        Class::Universe,
    ),
    bios(
        "uni-bios_1_1.rom",
        "4153d533c02926a2577e49c32657214781ff29b7",
        IMAGE_BYTES,
        MVS,
        Class::Universe,
    ),
    bios(
        "uni-bios_1_0.rom",
        "3b4c0cd26c176fc6b26c3a2f95143dd478f6abf9",
        IMAGE_BYTES,
        MVS,
        Class::Universe,
    ),
    bios(
        "neopen.sp1",
        "11f95ee6c73b1bcc11d03d5b3127ba5948920c76",
        IMAGE_BYTES,
        0,
        Class::Unadopted,
    ),
    system(
        "sm1.sm1",
        "42f9d7ddd6c0931fd64226a60dc73602b2819dcf",
        Role::Sm1,
        MVS | MVS_GAME,
    ),
    system(
        "sfix.sfix",
        "fd4a618cdcdbf849374f0a50dd8efe9dbab706c3",
        Role::Sfix,
        MVS | MVS_GAME,
    ),
    system(
        "000-lo.lo",
        "5992277debadeb64d1c1c64b0a92d9293eaf7e4a",
        Role::L0,
        ALL_ROWS,
    ),
];

/// The firmware inputs a host supplies, by role. A role a row does not load is
/// ignored.
#[derive(Clone, Default)]
pub struct Inputs {
    /// The 68000 system ROM file.
    pub bios: Option<Vec<u8>>,
    /// The Z80 system ROM file.
    pub sm1: Option<Vec<u8>>,
    /// The system fix-layer ROM file.
    pub sfix: Option<Vec<u8>>,
    /// The Y-zoom table file.
    pub l0: Option<Vec<u8>>,
}

impl Inputs {
    fn take(&mut self, role: Role) -> Option<Vec<u8>> {
        match role {
            Role::Bios => self.bios.take(),
            Role::Sm1 => self.sm1.take(),
            Role::Sfix => self.sfix.take(),
            Role::L0 => self.l0.take(),
        }
    }
}

/// Host paths of the firmware files, by role. A role a row does not load is
/// never opened.
#[derive(Clone, Copy, Debug, Default)]
pub struct Paths<'a> {
    /// The 68000 system ROM file.
    pub bios: Option<&'a Path>,
    /// The Z80 system ROM file.
    pub sm1: Option<&'a Path>,
    /// The system fix-layer ROM file.
    pub sfix: Option<&'a Path>,
    /// The Y-zoom table file.
    pub l0: Option<&'a Path>,
}

impl<'a> Paths<'a> {
    fn get(&self, role: Role) -> Option<&'a Path> {
        match role {
            Role::Bios => self.bios,
            Role::Sm1 => self.sm1,
            Role::Sfix => self.sfix,
            Role::L0 => self.l0,
        }
    }
}

/// Why a firmware role could not be resolved.
#[derive(Debug)]
pub struct Diagnostic {
    /// The requested row.
    pub row: Row,
    /// The role that failed.
    pub role: Role,
    /// The catalogue entries the row accepts for that role, in preference
    /// order.
    pub accepted: Vec<Entry>,
    /// What went wrong.
    pub cause: Cause,
}

/// The cause of a [`Diagnostic`].
#[derive(Debug)]
pub enum Cause {
    /// The row loads the role and no image was supplied.
    Missing,
    /// The file size is not one the role accepts.
    WrongLength {
        /// The size found.
        observed_len: u64,
    },
    /// The size is right and the SHA-1 is in no catalogue row.
    UnknownHash {
        /// SHA-1 of the supplied bytes.
        observed_sha1: String,
        /// Size of the supplied bytes.
        observed_len: usize,
    },
    /// The image is identified, but it fills another role.
    WrongRole {
        /// The identified image.
        observed: Entry,
    },
    /// The image is identified for this role, but the requested row does not
    /// accept it.
    IncompatibleBoard {
        /// The identified image.
        observed: Entry,
    },
    /// The file could not be read.
    Io(std::io::Error),
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (row, role) = (self.row.name(), self.role.name());
        match &self.cause {
            Cause::Missing => write!(f, "{row} needs a {role} image"),
            Cause::WrongLength { observed_len } => {
                write!(
                    f,
                    "{role} image has {observed_len} bytes, which {role} never has"
                )
            }
            Cause::UnknownHash {
                observed_sha1,
                observed_len,
            } => write!(
                f,
                "{role} image ({observed_len} bytes, SHA-1 {observed_sha1}) is not in the catalogue"
            ),
            Cause::WrongRole { observed } => {
                write!(
                    f,
                    "image {} is a {} image, not {role}",
                    observed.sha1,
                    observed.role.name()
                )
            }
            Cause::IncompatibleBoard { observed } => {
                write!(f, "{role} image {} is not accepted by {row}", observed.sha1)
            }
            Cause::Io(error) => write!(f, "{role} image: {error}"),
        }
    }
}

impl std::error::Error for Diagnostic {}

/// The normalized images the core receives, in guest byte order.
#[derive(Clone, Eq, PartialEq)]
pub struct Firmware {
    bios: Box<[u8]>,
    sm1: Option<Box<[u8]>>,
    sfix: Option<Box<[u8]>>,
    l0: Box<[u8]>,
}

impl Firmware {
    /// The 68000 system ROM, 128 KiB, in guest byte order.
    #[must_use]
    pub fn bios(&self) -> &[u8] {
        &self.bios
    }

    /// The Z80 system ROM, present on MVS rows only.
    #[must_use]
    pub fn sm1(&self) -> Option<&[u8]> {
        self.sm1.as_deref()
    }

    /// The system fix-layer ROM, present on MVS rows only.
    #[must_use]
    pub fn sfix(&self) -> Option<&[u8]> {
        self.sfix.as_deref()
    }

    /// The Y-zoom table.
    #[must_use]
    pub fn l0(&self) -> &[u8] {
        &self.l0
    }

    /// SHA-256 of a role's guest-order bytes, the form a machine identity
    /// records. `None` when the row does not load the role.
    #[must_use]
    pub fn guest_sha256(&self, role: Role) -> Option<[u8; 32]> {
        let bytes = match role {
            Role::Bios => Some(&*self.bios),
            Role::Sm1 => self.sm1.as_deref(),
            Role::Sfix => self.sfix.as_deref(),
            Role::L0 => Some(&*self.l0),
        };
        bytes.map(|bytes| Sha256::digest(bytes).into())
    }

    /// The set in the form the core boots on `board`. Every host uses this one
    /// conversion.
    ///
    /// The core takes the 64 KiB lookup table, and the catalogued L0 file is
    /// 128 KiB. The table is its first 64 KiB: 256 shrink values of 256 rows
    /// each, which is all the LSPC addresses (`top-lspc` header, "vertical
    /// shrink", from the wiki's L0 ROM page and Geolith's lookup). The Neo Geo
    /// CD board reads the same half.
    ///
    /// # Errors
    /// [`ConversionError`] when a role does not fit the board. A set that
    /// [`load`] or [`resolve`] returned for a row of the same board fits.
    pub fn to_core(&self, board: Board) -> Result<CoreFirmware, ConversionError> {
        let table = self.l0.get(..ZOOM_BYTES).ok_or(ConversionError::ShortL0 {
            observed_len: self.l0.len(),
        })?;
        CoreFirmware::new(
            board,
            self.bios.clone(),
            self.sm1.clone(),
            self.sfix.clone(),
            Box::from(table),
        )
        .map_err(ConversionError::Core)
    }
}

/// Why a resolved set does not convert to the core's form.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConversionError {
    /// The L0 image does not hold a whole lookup table.
    ShortL0 {
        /// The size found.
        observed_len: usize,
    },
    /// The core refused a role.
    Core(FirmwareError),
}

impl fmt::Display for ConversionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ShortL0 { observed_len } => write!(
                f,
                "L0 image has {observed_len} bytes; its zoom table needs {ZOOM_BYTES}"
            ),
            Self::Core(error) => f.write_str(match error {
                FirmwareError::Bios => "BIOS image has an unsupported size",
                FirmwareError::Zoom => "L0 zoom table has an unsupported size",
                FirmwareError::MissingSystemPair => "an MVS board needs SM1 and SFIX images",
                FirmwareError::UnexpectedSystemPair => {
                    "an AES board does not take SM1 or SFIX images"
                }
                FirmwareError::SystemPairSize => "SM1 or SFIX image has an unsupported size",
            }),
        }
    }
}

impl std::error::Error for ConversionError {}

impl fmt::Debug for Firmware {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Firmware")
            .field("bios", &self.bios.len())
            .field("sm1", &self.sm1.as_ref().map(|b| b.len()))
            .field("sfix", &self.sfix.as_ref().map(|b| b.len()))
            .field("l0", &self.l0.len())
            .finish()
    }
}

/// A resolved firmware set.
#[derive(Debug)]
pub struct Resolved {
    /// The row it was resolved for.
    pub row: Row,
    /// The identified 68000 system ROM.
    pub bios: Entry,
    /// The identified Z80 system ROM, on MVS rows.
    pub sm1: Option<Entry>,
    /// The identified system fix-layer ROM, on MVS rows.
    pub sfix: Option<Entry>,
    /// The identified Y-zoom table.
    pub l0: Entry,
    /// The normalized images.
    pub firmware: Firmware,
    /// [`CATALOG_REVISION`] at resolution time.
    pub catalogue_revision: u16,
}

impl Resolved {
    /// Whether a claim that needs vendor behaviour may use this set. A
    /// Universe BIOS, the development ROM and an unadopted image refuse it.
    #[must_use]
    pub fn vendor_claims(&self) -> bool {
        self.bios.class.vendor_claims()
    }
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha1::digest(bytes))
}

/// The entries a row accepts for a role, in catalogue (preference) order.
fn accepted_in(catalogue: &[Entry], row: Row, role: Role) -> Vec<Entry> {
    catalogue
        .iter()
        .copied()
        .filter(|entry| entry.role == role && entry.accepted_by(row))
        .collect()
}

/// The entries a row accepts for a role, in preference order.
#[must_use]
pub fn accepted(row: Row, role: Role) -> Vec<Entry> {
    accepted_in(CATALOG, row, role)
}

fn problem(catalogue: &[Entry], row: Row, role: Role, cause: Cause) -> Diagnostic {
    Diagnostic {
        row,
        role,
        accepted: accepted_in(catalogue, row, role),
        cause,
    }
}

fn identify_input(
    catalogue: &[Entry],
    row: Row,
    role: Role,
    bytes: &[u8],
) -> Result<Entry, Diagnostic> {
    if !role.stored_lengths().contains(&bytes.len()) {
        return Err(problem(
            catalogue,
            row,
            role,
            Cause::WrongLength {
                observed_len: bytes.len() as u64,
            },
        ));
    }
    let observed_sha1 = digest(bytes);
    let Some(entry) = catalogue
        .iter()
        .copied()
        .find(|entry| entry.sha1 == observed_sha1)
    else {
        return Err(problem(
            catalogue,
            row,
            role,
            Cause::UnknownHash {
                observed_sha1,
                observed_len: bytes.len(),
            },
        ));
    };
    // SHA-1 is unique per row, so this only guards a catalogue typo.
    if entry.len != bytes.len() {
        return Err(problem(
            catalogue,
            row,
            role,
            Cause::WrongLength {
                observed_len: bytes.len() as u64,
            },
        ));
    }
    if entry.role != role {
        return Err(problem(
            catalogue,
            row,
            role,
            Cause::WrongRole { observed: entry },
        ));
    }
    if !entry.accepted_by(row) {
        return Err(problem(
            catalogue,
            row,
            role,
            Cause::IncompatibleBoard { observed: entry },
        ));
    }
    Ok(entry)
}

/// Normalize a stored image into the bytes the core receives. BIOS words are
/// stored low byte first (quirk 1). A 512 KiB mask-ROM image maps its first
/// 128 KiB only (quirk 3).
fn normalize(role: Role, mut bytes: Vec<u8>) -> Box<[u8]> {
    bytes.truncate(role.guest_len());
    if role == Role::Bios {
        for word in bytes.as_chunks_mut::<2>().0 {
            word.swap(0, 1);
        }
    }
    bytes.into_boxed_slice()
}

/// What the core receives for the file `stored` of `role`: the normalized image,
/// and of an L0 only the part with the zoom table, as [`Firmware::to_core`]
/// gives it. `None` when no file of this role has that size.
///
/// The catalogue does not take part. This is for a caller that knows the
/// digest of the image it wants.
#[must_use]
pub fn core_image(role: Role, stored: &[u8]) -> Option<Box<[u8]>> {
    if !role.stored_lengths().contains(&stored.len()) {
        return None;
    }
    let image = normalize(role, stored.to_vec());
    Some(match role {
        Role::L0 => image[..ZOOM_BYTES].into(),
        Role::Bios | Role::Sm1 | Role::Sfix => image,
    })
}

/// Resolve explicitly supplied firmware by size and SHA-1 for one board row.
///
/// The first failing role in [`Role::ALL`] order is reported. A role the row
/// does not load is ignored, even when supplied.
///
/// # Errors
/// A [`Diagnostic`] naming the role, the accepted catalogue entries and the
/// cause: missing, wrong length, unknown hash, wrong role or a row that does
/// not accept the image.
pub fn resolve(row: Row, inputs: Inputs) -> Result<Resolved, Diagnostic> {
    resolve_with(CATALOG, row, inputs)
}

/// The fixture interface: resolution against a caller-supplied catalogue, so
/// tests use synthetic images and never real firmware.
fn resolve_with(catalogue: &[Entry], row: Row, mut inputs: Inputs) -> Result<Resolved, Diagnostic> {
    assemble(catalogue, row, |role| {
        inputs
            .take(role)
            .ok_or_else(|| problem(catalogue, row, role, Cause::Missing))
    })
}

/// Fetch, identify and normalize each role the row loads, in [`Role::ALL`]
/// order, so the first failing role is the one reported whatever the source.
fn assemble(
    catalogue: &[Entry],
    row: Row,
    mut fetch: impl FnMut(Role) -> Result<Vec<u8>, Diagnostic>,
) -> Result<Resolved, Diagnostic> {
    let mut entries: [Option<Entry>; 4] = [None; 4];
    let mut images: [Option<Box<[u8]>>; 4] = [None, None, None, None];
    for (slot, role) in Role::ALL.into_iter().enumerate() {
        if !row.roles().contains(&role) {
            continue;
        }
        let bytes = fetch(role)?;
        entries[slot] = Some(identify_input(catalogue, row, role, &bytes)?);
        images[slot] = Some(normalize(role, bytes));
    }
    let [bios_entry, sm1, sfix, l0_entry] = entries;
    let [bios, sm1_image, sfix_image, l0] = images;
    Ok(Resolved {
        row,
        bios: bios_entry.expect("every row loads the BIOS"),
        sm1,
        sfix,
        l0: l0_entry.expect("every row loads L0"),
        firmware: Firmware {
            bios: bios.expect("every row loads the BIOS"),
            sm1: sm1_image,
            sfix: sfix_image,
            l0: l0.expect("every row loads L0"),
        },
        catalogue_revision: CATALOG_REVISION,
    })
}

/// Identify a loose file for the host's firmware inventory.
///
/// # Errors
/// Reports errors opening or reading the file.
pub fn inspect(path: &Path) -> std::io::Result<Option<Entry>> {
    if !is_stored_length(images::size(path)?) {
        return Ok(None);
    }
    Ok(inspect_identity(&images::identify(path)?))
}

/// Identify in-memory bytes by size and SHA-1 for the firmware inventory.
#[must_use]
pub fn inspect_bytes(bytes: &[u8]) -> Option<Entry> {
    let len = bytes.len();
    if !Role::ALL
        .iter()
        .any(|role| role.stored_lengths().contains(&len))
    {
        return None;
    }
    inspect_identity(&Identity::of(bytes))
}

fn inspect_identity(image: &Identity) -> Option<Entry> {
    let sha1 = image.sha1_hex();
    CATALOG
        .iter()
        .copied()
        .find(|entry| entry.sha1 == sha1 && entry.len as u64 == image.size)
}

/// Read bounded firmware files from host paths and resolve them by hash.
///
/// A role the row does not load is never opened.
///
/// # Errors
/// A [`Diagnostic`], with [`Cause::Io`] when a file cannot be read and
/// [`Cause::WrongLength`] when its size is wrong (checked before reading).
pub fn load(row: Row, paths: Paths<'_>) -> Result<Resolved, Diagnostic> {
    load_with(CATALOG, row, paths)
}

fn load_with(catalogue: &[Entry], row: Row, paths: Paths<'_>) -> Result<Resolved, Diagnostic> {
    assemble(catalogue, row, |role| {
        let path = paths
            .get(role)
            .ok_or_else(|| problem(catalogue, row, role, Cause::Missing))?;
        let io = |error: std::io::Error| problem(catalogue, row, role, Cause::Io(error));
        let file = images::open(path).map_err(io)?;
        let len = file.size();
        if !role.stored_lengths().iter().any(|l| *l as u64 == len) {
            return Err(problem(
                catalogue,
                row,
                role,
                Cause::WrongLength { observed_len: len },
            ));
        }
        images::read_exact(file, len).map_err(io)
    })
}

/// Whether some role is stored in files of this size.
fn is_stored_length(len: u64) -> bool {
    Role::ALL
        .iter()
        .any(|role| role.stored_lengths().iter().any(|&l| l as u64 == len))
}

/// The catalogued images of the BIOS folder and its ZIP archives, loose files
/// first ([`images::visit`]).
#[must_use]
pub fn scan(folder: &Path) -> Vec<(Entry, PathBuf)> {
    images::scan(folder, is_stored_length, |image| {
        inspect_identity(&image.identity)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Synthetic firmware: every image is a fill byte with a marker pair at
    /// the front, and the catalogue row is built from its own hash.
    fn synthetic(fill: u8, len: usize) -> Vec<u8> {
        let mut bytes = vec![fill; len];
        bytes[..4].copy_from_slice(&[0x12, 0x34, 0x56, 0x78]);
        bytes
    }

    fn row_for(name: &'static str, bytes: &[u8], role: Role, rows: u8, class: Class) -> Entry {
        Entry {
            name,
            sha1: digest(bytes).leak(),
            len: bytes.len(),
            role,
            class,
            rows,
        }
    }

    struct Fixture {
        mvs: Vec<u8>,
        mask_rom: Vec<u8>,
        aes: Vec<u8>,
        dev: Vec<u8>,
        universe: Vec<u8>,
        game: Vec<u8>,
        unadopted: Vec<u8>,
        sm1: Vec<u8>,
        sfix: Vec<u8>,
        l0: Vec<u8>,
        catalogue: Vec<Entry>,
    }

    fn fixture() -> Fixture {
        let mvs = synthetic(0x11, IMAGE_BYTES);
        let mut mask_rom = synthetic(0xFF, MASK_ROM_BYTES);
        mask_rom[4..IMAGE_BYTES].fill(0x77);
        let aes = synthetic(0x22, IMAGE_BYTES);
        let dev = synthetic(0x33, IMAGE_BYTES);
        let universe = synthetic(0x44, IMAGE_BYTES);
        let game = synthetic(0x55, IMAGE_BYTES);
        let unadopted = synthetic(0x66, IMAGE_BYTES);
        let sm1 = synthetic(0x88, IMAGE_BYTES);
        let sfix = synthetic(0x99, IMAGE_BYTES);
        let l0 = synthetic(0xAA, IMAGE_BYTES);
        let catalogue = vec![
            row_for("mvs", &mvs, Role::Bios, MVS, Class::Stock),
            row_for("mask", &mask_rom, Role::Bios, MVS, Class::Stock),
            row_for("aes", &aes, Role::Bios, AES, Class::Stock),
            row_for("dev", &dev, Role::Bios, AES_DEV, Class::Development),
            row_for("uni", &universe, Role::Bios, MVS | AES, Class::Universe),
            row_for("game", &game, Role::Bios, MVS_GAME, Class::GameCarried),
            row_for("none", &unadopted, Role::Bios, 0, Class::Unadopted),
            row_for("sm1", &sm1, Role::Sm1, MVS | MVS_GAME, Class::Stock),
            row_for("sfix", &sfix, Role::Sfix, MVS | MVS_GAME, Class::Stock),
            row_for("l0", &l0, Role::L0, ALL_ROWS, Class::Stock),
        ];
        Fixture {
            mvs,
            mask_rom,
            aes,
            dev,
            universe,
            game,
            unadopted,
            sm1,
            sfix,
            l0,
            catalogue,
        }
    }

    impl Fixture {
        fn inputs(&self, bios: &[u8]) -> Inputs {
            Inputs {
                bios: Some(bios.to_vec()),
                sm1: Some(self.sm1.clone()),
                sfix: Some(self.sfix.clone()),
                l0: Some(self.l0.clone()),
            }
        }

        fn resolve(&self, row: Row, inputs: Inputs) -> Result<Resolved, Diagnostic> {
            resolve_with(&self.catalogue, row, inputs)
        }
    }

    fn swapped(bytes: &[u8]) -> Vec<u8> {
        bytes
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|pair| [pair[1], pair[0]])
            .collect()
    }

    #[test]
    fn an_mvs_row_loads_all_four_roles_and_swaps_bios_words_only() {
        let f = fixture();
        let resolved = f.resolve(Row::Mvs, f.inputs(&f.mvs)).unwrap();
        assert_eq!(resolved.row, Row::Mvs);
        assert_eq!(resolved.bios.name, "mvs");
        assert_eq!(resolved.sm1.unwrap().name, "sm1");
        assert_eq!(resolved.sfix.unwrap().name, "sfix");
        assert_eq!(resolved.l0.name, "l0");
        assert_eq!(resolved.catalogue_revision, CATALOG_REVISION);
        let firmware = &resolved.firmware;
        assert_eq!(firmware.bios(), swapped(&f.mvs));
        assert_eq!(&firmware.bios()[..4], &[0x34, 0x12, 0x78, 0x56]);
        assert_eq!(firmware.sm1(), Some(f.sm1.as_slice()));
        assert_eq!(firmware.sfix(), Some(f.sfix.as_slice()));
        assert_eq!(firmware.l0(), f.l0.as_slice());
        assert_eq!(
            firmware.guest_sha256(Role::Bios),
            Some(Sha256::digest(swapped(&f.mvs)).into())
        );
        assert_eq!(
            firmware.guest_sha256(Role::L0),
            Some(Sha256::digest(&f.l0).into())
        );
        assert!(resolved.vendor_claims());
    }

    #[test]
    fn a_core_image_is_what_the_resolved_set_gives_the_core() {
        let f = fixture();
        for bios in [&f.mvs, &f.mask_rom] {
            let resolved = f.resolve(Row::Mvs, f.inputs(bios)).unwrap();
            let core = resolved.firmware.to_core(Board::Mvs).unwrap();
            for (role, stored, expected) in [
                (Role::Bios, bios, Some(core.bios())),
                (Role::Sm1, &f.sm1, core.sm1()),
                (Role::Sfix, &f.sfix, core.sfix()),
                (Role::L0, &f.l0, Some(core.l0())),
            ] {
                assert_eq!(core_image(role, stored).as_deref(), expected, "{role:?}");
                assert_eq!(core_image(role, &stored[1..]), None, "{role:?}");
            }
        }
        assert_eq!(core_image(Role::L0, &f.mask_rom), None);
    }

    #[test]
    fn an_aes_row_loads_bios_and_l0_and_ignores_the_mvs_pair() {
        let f = fixture();
        // The pair is supplied, and even malformed: the row never looks at it.
        let mut inputs = f.inputs(&f.aes);
        inputs.sm1 = Some(vec![1, 2, 3]);
        let resolved = f.resolve(Row::Aes, inputs).unwrap();
        assert_eq!(resolved.bios.name, "aes");
        assert!(resolved.sm1.is_none() && resolved.sfix.is_none());
        assert!(resolved.firmware.sm1().is_none() && resolved.firmware.sfix().is_none());
        assert_eq!(resolved.firmware.guest_sha256(Role::Sm1), None);
        assert_eq!(resolved.firmware.guest_sha256(Role::Sfix), None);
        let bare = Inputs {
            bios: Some(f.aes.clone()),
            l0: Some(f.l0.clone()),
            ..Inputs::default()
        };
        assert!(f.resolve(Row::Aes, bare).is_ok());
    }

    /// Every catalogued L0 file is 128 KiB and the core takes a 64 KiB table.
    #[test]
    fn a_resolved_set_converts_for_its_board_with_the_first_half_of_l0() {
        let mut f = fixture();
        f.l0[ZOOM_BYTES..].fill(0x5C);
        let known = f.catalogue.iter_mut().find(|e| e.role == Role::L0).unwrap();
        *known = row_for("l0", &f.l0, Role::L0, ALL_ROWS, Class::Stock);
        for (row, board, bios) in [
            (Row::Mvs, Board::Mvs, &f.mvs),
            (Row::Mvs, Board::Mvs, &f.mask_rom),
            (Row::Aes, Board::Aes, &f.aes),
        ] {
            let resolved = f.resolve(row, f.inputs(bios)).unwrap();
            assert_eq!(resolved.firmware.l0().len(), 2 * ZOOM_BYTES);
            let core = resolved.firmware.to_core(board).unwrap();
            assert_eq!(core.l0(), &f.l0[..ZOOM_BYTES]);
            assert_eq!(core.bios(), resolved.firmware.bios());
            assert_eq!(core.sm1(), resolved.firmware.sm1());
            assert_eq!(core.sfix(), resolved.firmware.sfix());
            assert_eq!(core.sm1().is_some(), board == Board::Mvs);
        }
    }

    #[test]
    fn a_set_that_does_not_fit_the_board_names_the_role() {
        let f = fixture();
        let mut short = f.resolve(Row::Mvs, f.inputs(&f.mvs)).unwrap().firmware;
        short.l0 = vec![0; ZOOM_BYTES - 1].into_boxed_slice();
        let error = short.to_core(Board::Mvs).unwrap_err();
        assert_eq!(
            error,
            ConversionError::ShortL0 {
                observed_len: ZOOM_BYTES - 1
            }
        );
        assert_eq!(
            error.to_string(),
            "L0 image has 65535 bytes; its zoom table needs 65536"
        );

        let console = f.resolve(Row::Aes, f.inputs(&f.aes)).unwrap().firmware;
        let error = console.to_core(Board::Mvs).unwrap_err();
        assert_eq!(
            error,
            ConversionError::Core(FirmwareError::MissingSystemPair)
        );
        assert!(error.to_string().contains("SM1 and SFIX"));
    }

    #[test]
    fn the_mask_rom_bios_maps_its_first_128_kib() {
        let f = fixture();
        let resolved = f.resolve(Row::Mvs, f.inputs(&f.mask_rom)).unwrap();
        assert_eq!(resolved.bios.len, MASK_ROM_BYTES);
        assert_eq!(resolved.firmware.bios().len(), IMAGE_BYTES);
        assert_eq!(
            resolved.firmware.bios(),
            swapped(&f.mask_rom[..IMAGE_BYTES])
        );
    }

    #[test]
    fn the_development_rom_universe_and_game_images_load_on_their_rows() {
        let f = fixture();
        let dev = f.resolve(Row::AesDev, f.inputs(&f.dev)).unwrap();
        assert!(!dev.vendor_claims());
        let uni_aes = f.resolve(Row::Aes, f.inputs(&f.universe)).unwrap();
        let uni_mvs = f.resolve(Row::Mvs, f.inputs(&f.universe)).unwrap();
        assert!(!uni_aes.vendor_claims() && !uni_mvs.vendor_claims());
        let game = f.resolve(Row::MvsGame, f.inputs(&f.game)).unwrap();
        assert!(game.vendor_claims());
        assert!(game.sm1.is_some() && game.sfix.is_some());
    }

    #[test]
    fn a_missing_role_is_reported_with_the_accepted_images() {
        let f = fixture();
        let mut inputs = f.inputs(&f.mvs);
        inputs.sm1 = None;
        let error = f.resolve(Row::Mvs, inputs).err().unwrap();
        assert_eq!((error.row, error.role), (Row::Mvs, Role::Sm1));
        assert!(matches!(error.cause, Cause::Missing));
        assert_eq!(error.accepted.len(), 1);
        assert_eq!(error.accepted[0].name, "sm1");

        let error = f.resolve(Row::Aes, Inputs::default()).err().unwrap();
        assert_eq!(error.role, Role::Bios);
        assert!(matches!(error.cause, Cause::Missing));
        let names: Vec<_> = error.accepted.iter().map(|e| e.name).collect();
        assert_eq!(names, ["aes", "uni"]);

        let bios_only = Inputs {
            bios: Some(f.aes.clone()),
            ..Inputs::default()
        };
        let error = f.resolve(Row::Aes, bios_only).err().unwrap();
        assert_eq!(error.role, Role::L0);
        assert!(matches!(error.cause, Cause::Missing));
    }

    #[test]
    fn a_wrong_length_is_rejected_before_hashing() {
        let f = fixture();
        let mut inputs = f.inputs(&f.mvs);
        inputs.bios = Some(vec![0; 100]);
        let error = f.resolve(Row::Mvs, inputs).err().unwrap();
        assert_eq!(error.role, Role::Bios);
        assert!(matches!(
            error.cause,
            Cause::WrongLength { observed_len: 100 }
        ));

        // 512 KiB is a BIOS size and no other role's.
        let mut inputs = f.inputs(&f.mvs);
        inputs.sm1 = Some(f.mask_rom.clone());
        let error = f.resolve(Row::Mvs, inputs).err().unwrap();
        assert_eq!(error.role, Role::Sm1);
        assert!(matches!(
            error.cause,
            Cause::WrongLength {
                observed_len: 524_288
            }
        ));

        let mut inputs = f.inputs(&f.mvs);
        inputs.l0 = Some(Vec::new());
        let error = f.resolve(Row::Mvs, inputs).err().unwrap();
        assert!(matches!(
            error.cause,
            Cause::WrongLength { observed_len: 0 }
        ));
    }

    #[test]
    fn an_unknown_hash_reports_the_observed_digest() {
        let f = fixture();
        let mut unknown = f.mvs.clone();
        unknown[IMAGE_BYTES - 1] ^= 0xFF;
        let error = f.resolve(Row::Mvs, f.inputs(&unknown)).err().unwrap();
        assert_eq!(error.role, Role::Bios);
        let Cause::UnknownHash {
            observed_sha1,
            observed_len,
        } = error.cause
        else {
            panic!("expected an unknown hash");
        };
        assert_eq!(observed_sha1, digest(&unknown));
        assert_eq!(observed_len, IMAGE_BYTES);
        assert!(!error.accepted.is_empty());
    }

    #[test]
    fn an_image_of_another_role_is_a_wrong_role() {
        let f = fixture();
        let error = f.resolve(Row::Mvs, f.inputs(&f.sm1)).err().unwrap();
        assert_eq!(error.role, Role::Bios);
        let Cause::WrongRole { observed } = error.cause else {
            panic!("expected a wrong role");
        };
        assert_eq!(observed.role, Role::Sm1);

        let mut inputs = f.inputs(&f.mvs);
        inputs.l0 = Some(f.sfix.clone());
        let error = f.resolve(Row::Mvs, inputs).err().unwrap();
        assert_eq!(error.role, Role::L0);
        assert!(
            matches!(error.cause, Cause::WrongRole { observed } if observed.role == Role::Sfix)
        );
    }

    #[test]
    fn an_image_the_row_does_not_accept_is_an_incompatible_board() {
        let f = fixture();
        let cases: [(Row, &[u8], &str); 8] = [
            (Row::Aes, &f.mvs, "mvs"),
            (Row::Aes, &f.dev, "dev"),
            (Row::AesDev, &f.aes, "aes"),
            (Row::Mvs, &f.aes, "aes"),
            (Row::Mvs, &f.game, "game"),
            (Row::MvsGame, &f.mvs, "mvs"),
            (Row::Mvs, &f.unadopted, "none"),
            (Row::Aes, &f.unadopted, "none"),
        ];
        for (row, bios, name) in cases {
            let error = f.resolve(row, f.inputs(bios)).err().unwrap();
            assert_eq!(error.role, Role::Bios, "{row:?} {name}");
            let Cause::IncompatibleBoard { observed } = error.cause else {
                panic!("{row:?} {name}: expected an incompatible board");
            };
            assert_eq!(observed.name, name);
            assert!(!observed.accepted_by(row));
            assert!(error.accepted.iter().all(|entry| entry.accepted_by(row)));
        }
    }

    #[test]
    fn the_first_failing_role_is_the_one_reported() {
        let f = fixture();
        let inputs = Inputs {
            bios: Some(vec![0; 7]),
            sm1: None,
            sfix: None,
            l0: None,
        };
        assert_eq!(f.resolve(Row::Mvs, inputs).err().unwrap().role, Role::Bios);
        let inputs = Inputs {
            bios: Some(f.mvs.clone()),
            sm1: None,
            sfix: Some(vec![0; 7]),
            l0: None,
        };
        assert_eq!(f.resolve(Row::Mvs, inputs).err().unwrap().role, Role::Sm1);
    }

    #[test]
    fn diagnostics_render_a_sentence_for_every_cause() {
        let f = fixture();
        let mut inputs = f.inputs(&f.mvs);
        inputs.sm1 = None;
        let text = f.resolve(Row::Mvs, inputs).err().unwrap().to_string();
        assert_eq!(text, "MVS needs a SM1 image");
        let text = f
            .resolve(Row::Aes, f.inputs(&f.mvs))
            .err()
            .unwrap()
            .to_string();
        assert!(text.contains("not accepted by AES"), "{text}");
        let mut inputs = f.inputs(&f.mvs);
        inputs.bios = Some(vec![0; 3]);
        let text = f.resolve(Row::Mvs, inputs).err().unwrap().to_string();
        assert!(text.contains("3 bytes"), "{text}");
    }

    #[test]
    fn host_paths_load_through_bounded_reads() {
        let f = fixture();
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, bytes: &[u8]| {
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        };
        let bios = write("bios", &f.mvs);
        let sm1 = write("sm1", &f.sm1);
        let sfix = write("sfix", &f.sfix);
        let l0 = write("l0", &f.l0);
        let paths = Paths {
            bios: Some(&bios),
            sm1: Some(&sm1),
            sfix: Some(&sfix),
            l0: Some(&l0),
        };
        let resolved = load_with(&f.catalogue, Row::Mvs, paths).unwrap();
        assert_eq!(resolved.firmware.bios(), swapped(&f.mvs));

        // An AES row never opens the pair, so a missing file there is fine.
        let gone = dir.path().join("absent");
        let aes_bios = write("aes", &f.aes);
        let paths = Paths {
            bios: Some(&aes_bios),
            sm1: Some(&gone),
            sfix: Some(&gone),
            l0: Some(&l0),
        };
        assert!(load_with(&f.catalogue, Row::Aes, paths).is_ok());

        let short = write("short", &[0; 9]);
        let paths = Paths {
            bios: Some(&short),
            ..paths
        };
        let error = load_with(&f.catalogue, Row::Aes, paths).err().unwrap();
        assert!(matches!(
            error.cause,
            Cause::WrongLength { observed_len: 9 }
        ));

        let paths = Paths {
            bios: Some(&gone),
            ..paths
        };
        let error = load_with(&f.catalogue, Row::Aes, paths).err().unwrap();
        assert_eq!(error.role, Role::Bios);
        assert!(matches!(error.cause, Cause::Io(_)));

        let paths = Paths {
            bios: Some(dir.path()),
            ..paths
        };
        let error = load_with(&f.catalogue, Row::Aes, paths).err().unwrap();
        assert!(matches!(error.cause, Cause::Io(_)));

        // The first failing role wins even when a later file is also bad.
        let paths_mixed = Paths {
            bios: None,
            sm1: Some(&short),
            ..Paths::default()
        };
        let error = load_with(&f.catalogue, Row::Mvs, paths_mixed)
            .err()
            .unwrap();
        assert_eq!(error.role, Role::Bios);
        assert!(matches!(error.cause, Cause::Missing));
        let unknown = write("unknown", &vec![0x5A; IMAGE_BYTES]);
        let paths_mixed = Paths {
            bios: Some(&unknown),
            sm1: Some(&short),
            ..Paths::default()
        };
        let error = load_with(&f.catalogue, Row::Mvs, paths_mixed)
            .err()
            .unwrap();
        assert_eq!(error.role, Role::Bios);
        assert!(matches!(error.cause, Cause::UnknownHash { .. }));

        let paths = Paths {
            bios: Some(&aes_bios),
            l0: None,
            ..paths
        };
        let error = load_with(&f.catalogue, Row::Aes, paths).err().unwrap();
        assert_eq!(error.role, Role::L0);
        assert!(matches!(error.cause, Cause::Missing));
    }

    #[test]
    fn real_catalogue_has_the_corpus0_inventory() {
        assert_eq!(CATALOG.len(), 40);
        let by_role = |role| CATALOG.iter().filter(|e| e.role == role).count();
        assert_eq!(by_role(Role::Bios), 37);
        assert_eq!(by_role(Role::Sm1), 1);
        assert_eq!(by_role(Role::Sfix), 1);
        assert_eq!(by_role(Role::L0), 1);
        let mut hashes: Vec<_> = CATALOG.iter().map(|e| e.sha1).collect();
        hashes.sort_unstable();
        hashes.dedup();
        assert_eq!(hashes.len(), CATALOG.len(), "SHA-1 identifies one row");
        let mut names: Vec<_> = CATALOG.iter().map(|e| e.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), CATALOG.len());
        for entry in CATALOG {
            assert_eq!(entry.sha1.len(), 40, "{}", entry.name);
            assert!(
                entry
                    .sha1
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
                "{}",
                entry.name
            );
            assert!(entry.role.stored_lengths().contains(&entry.len));
        }
        let mask: Vec<_> = CATALOG
            .iter()
            .filter(|e| e.len == MASK_ROM_BYTES)
            .map(|e| e.name)
            .collect();
        assert_eq!(mask, ["sp-45.sp1", "sp-j3.sp1"]);
    }

    #[test]
    fn real_catalogue_rows_follow_the_inventory() {
        let names =
            |row, role| -> Vec<&str> { accepted(row, role).into_iter().map(|e| e.name).collect() };
        // The automatic MVS choice is the first stock Europe image.
        assert_eq!(names(Row::Mvs, Role::Bios)[0], "sp-s2.sp1");
        assert_eq!(names(Row::Mvs, Role::Bios).len(), 16 + 15);
        assert_eq!(
            names(Row::MvsGame, Role::Bios),
            ["236-bios.sp1", "236-bios_japan_hack.sp1"]
        );
        assert_eq!(names(Row::AesDev, Role::Bios), ["neodebug.rom"]);
        let aes = names(Row::Aes, Role::Bios);
        assert_eq!(aes.len(), 2 + 11);
        assert!(aes.contains(&"neo-epo.bin") && aes.contains(&"neo-po.bin"));
        assert!(aes.contains(&"uni-bios_1_3.rom") && !aes.contains(&"uni-bios_1_2.rom"));
        assert!(
            CATALOG
                .iter()
                .filter(|e| e.name == "neopen.sp1")
                .all(|e| e.rows().next().is_none() && e.class == Class::Unadopted)
        );
        for row in Row::ALL {
            for role in Role::ALL {
                let loaded = row.roles().contains(&role);
                assert_eq!(!accepted(row, role).is_empty(), loaded, "{row:?} {role:?}");
            }
        }
        assert_eq!(
            CATALOG
                .iter()
                .filter(|e| e.class == Class::Universe)
                .count(),
            15
        );
    }

    #[test]
    fn the_l0_image_is_the_one_the_neo_geo_cd_catalogues() {
        let l0 = CATALOG.iter().find(|e| e.role == Role::L0).unwrap();
        let cd = super::super::ngcd::CATALOG
            .iter()
            .find(|e| e.revision.is_none())
            .unwrap();
        assert_eq!(l0.sha1, cd.sha1);
    }
}
