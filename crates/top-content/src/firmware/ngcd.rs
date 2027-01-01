// SPDX-License-Identifier: MPL-2.0
//! Neo Geo CD firmware catalogue — system ROM and zoom ROM roles, hashes and board/region rows.
//!
//! # Used in
//!
//! Neo Geo CD host firmware loading (all four board profiles). The board
//! profiles themselves are in `crates/top-core/src/ngcd/board.rs`.
//!
//! # Overview
//!
//! Firmware identity is by SHA-1 over the file bytes, paired with the selected
//! board and guest configuration profile.
//!
//! # Behaviour and quirks
//!
//! ## 8. Firmware inventory and region rows
//!
//! Firmware SHA-1 is over the file bytes. The paired MAME and `NeoCD` stock names
//! below were confirmed as exact 16-bit byte-order aliases by hashing both byte
//! layouts. The canonical firmware identity should be derived from the
//! normalized image and include the selected board and guest configuration
//! profile. The load contract always recognizes the content by hash, with human
//! filenames given as lookup hints. the evidence index below, \[1], \[2], \[3]
//! (consensus for recognized stock firmware families and array format,
//! single-source (corpus) for the paired-file comparison).
//!
//! ```text
//! System firmware, 512 KiB                                     SHA-1                                       Verification or catalog citation
//! FRONT-SP1, `front-sp1.bin`                                   `53bc1f283cdf00fa2efbb79f2e36d4c8038d743a`  the evidence index below, [1], [3].
//! FRONT-SP1 byte-order alias, `neocd_f.rom`                    `a5f4a7a627b3083c979f6ebe1fabc5d2df6d083b`  the evidence index below, [3].
//! TOP-SP1, `top-sp1.bin`                                       `235f4d1d74364415910f73c10ae5482d90b4274f`  the evidence index below, [1], [3].
//! TOP-SP1 byte-order alias, `neocd_t.rom`                      `cc92b54a18a8bff6e595aabe8e5c360ba9e62eb5`  the evidence index below, [3].
//! Top prototype v0.02, `prototype_neocd_ver_0.02.bin`          `58f966724778d56c9c099c452e33e2264b5e1c0e`  the evidence index below, [1].
//! TOP-SP1-2 / TOP-SP1-3                                        Unknown                                     Photographed markings in [4]. The reported TOP-SP1-2 dump attempt supplies no validated hash. No verified corpus member. [5], [U-0700]
//! TOP-SPD, `neocd.bin`                                         `7bb26d1e5d1e930515219cb18bcde5b7b23e2eda`  the evidence index below, [1], [6] (CRC32), [3].
//! TOP-SPD byte-order alias, `neocd_z.rom`                      `b0f1c4fa8d4492a04431805f6537138b842b549f`  the evidence index below, [3].
//! Universe BIOS CD 3.2, `uni-bioscd32.rom`                     `5158b728e62b391fb69493743dcf7abbc62abc82`  the evidence index below, [1], [6] (CRC32).
//! Universe BIOS CD 3.3, `uni-bioscd.rom` / `uni-bioscd33.rom`  `5142f205912869b673a71480c5828b1eaed782a8`  the evidence index below, [1], [6] (CRC32), [3].
//! SMKDan front 0.07b, `neocd_sf.rom`                           `4a94719ee5d0e3f2b981498f70efc1b8f1cef325`  the evidence index below, [3].
//! SMKDan top 0.07b, `neocd_st.rom`                             `19729b51bdab60c42aafef6e20ea9234c7eb8410`  the evidence index below, [3].
//! SMKDan CDZ 0.07b, `neocd_sz.rom`                             `6a947457031dd3a702a296862446d7485aa89dbb`  the evidence index below, [3], [6] (CRC32).
//! SMKDan top and CDZ 0.07 release                              Unknown                                     Patch family in [7], signatures in [2]. No SHA-1 in the pinned manifests, and no verified corpus member.
//! ```
//!
//! **Auxiliary ROM.** The 128 KiB `000-lo.lo` (SHA-1
//! `5992277debadeb64d1c1c64b0a92d9293eaf7e4a`) supplies the LSPC sprite
//! vertical zoom lookup for every board and every system firmware. MAME lists
//! it in both CD sets. Geolith's front/top configuration gets it from
//! `neocdz.zip` even though the BIOS comes from `neocd.zip`. `NeoCD` synthesizes
//! its table. Require the hashed image for the proposed profile with no
//! inferred substitute. \[4], the evidence index below, \[1], \[8], \[9]
//! (consensus for the CD LSPC lookup and M-NGCD policy for its input image).
//!
//! Stock CD nationality is board input and firmware interprets it. The
//! photographed top-board country table and Geolith map put Japan, USA, Europe
//! at low nibble $F, $E, $D of the high byte of $FF011C. Asia is an unverified
//! frontend choice and Geolith aliases it to Europe there. Universe BIOS CD has
//! its own guest settings that can override visible nationality and mode.
//! Geolith's fresh card convenience writes come from the frontend region and
//! use its CDZ system selection. These do not establish hardware straps and
//! must not silently overwrite an existing card. \[10], \[11], \[1], \[12],
//! \[13], \[14], [U-0713] (single-source for the top strap table / Geolith
//! readback, guest behavior and historical distribution where cited).
//!
//! ```text
//! Board × compatible firmware                Region rows with evidence                                                                                                                                      Override-only or still unqualified
//! Front × FRONT-SP1                          Japan stock family and Geolith board profile                                                                                                                   US/Europe/Asia overrides. No stock front export board established. [15], [4], [16], [8]
//! Early top × TOP-SP1                        Japan, USA and Europe top-loader region choices, with explicit strap values in Geolith's top-board documentation                                               Asia aliases Europe. Regional PCB/hash binding beyond the known early TOP-SP1 needs confirmation. [4], [10], [16]
//! Late top × TOP-SP1-2/3                     Late physical ROM markings, Japan/US/Europe possible through the top-board interface                                                                           Exact shipped board × hash × region rows unqualified. Running early TOP-SP1 on this row is an explicit override. [4], [5], [U-0700], [U-0713]
//! CDZ × TOP-SPD                              Japan stock; MAME/FBNeo provide CDZ export options                                                                                                             US/Europe/Asia overrides. MAME's US set name establishes an emulated choice only. [4], [16], [1], [6], [12]
//! CDZ × Universe BIOS CD 3.2/3.3             Firmware support in MAME and FBNeo for both; Geolith profiles 3.3 as CDZ. Region chosen by guest options.                                                      Exact 3.2 vs 3.3 guest region and card defaults are unqualified here. [1], [6], [8], [13]
//! Front / top × Universe BIOS CD 3.3         Published install and CD-player support on front/top mechanisms. Preserve the chosen mainboard with its native drive interface and use the guest region menu.  Separate early/late traces and 3.2 coverage still needed. Geolith's CD Universe selection models a CDZ and is insufficient evidence of other pairings. [13], [8], [U-0712]
//! Front / early top / CDZ × matching SMKDan  Firmware authorship and mechanism-targeted mods, and the 0.07b hashes above                                                                                    Modified guest execution and region override rows, with late top and mismatched mechanisms unqualified. [7], [2], [6]
//! Top prototype × early-model experiment     MAME's prototype catalog                                                                                                                                       Hardware board and region unknown. Explicit diagnostic override only. [1], [U-0700]
//! ```
//!
//! **Corpus verification.** Members were verified against the hashes above.
//! Universe BIOS CD 3.2 and 3.3 were verified. Late-top and `SMKDan` 0.07 remain
//! unqualified. the evidence index below, [U-0714].
//!
//! # Known unknowns
//!
//! - [U-0700] — Neo Geo CD PCB assignments and late top-loader ROMs
//! - [U-0713] — Neo Geo CD nationality straps and guest overrides
//! - [U-0712] — Neo Geo CD ordered boot traces by firmware revision
//! - [U-0714] — Neo Geo CD uncataloged firmware variants
//!
//! # References
//!
//! 1. M-BIOS,
//!    [M-BIOS](https://github.com/mamedev/mame/blob/7713cf7196a5f412c206117ce2c0d01320e5379f/src/mame/snk/neogeocd.cpp#L1126-L1176)
//!    — `ref:
//!    MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeocd.cpp:1126-1176`.
//!
//! 2. N-BIOS,
//!    [N-BIOS](https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/bios.cpp#L149-L288)
//!    — `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/bios.cpp:149-288`.
//!
//! 3. N-catalog,
//!    [N-catalog](https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/README.md#L41-L74)
//!    — `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:README.md:41-74`.
//!
//! 4. ROM, [ROM](https://wiki.neogeodev.org/index.php/System_ROM)
//!
//! 5. Late, [Late](https://github.com/libretro/neocd_libretro/issues/96)
//!
//! 6. F-catalog,
//!    [F-catalog](https://github.com/finalburnneo/FBNeo/blob/c6e0c6995e71524e90757740645c857257cefd44/src/burn/drv/neogeo/d_neogeo.cpp#L2010-L2029)
//!    — `ref:
//!    FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/d_neogeo.cpp:2010-2029`.
//!
//! 7. SMK, [SMK](https://smkdan.eludevisibility.org/ngcd/)
//!
//! 8. G-load,
//!    [G-load](https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo.c#L204-L240)
//!    — `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo.c:204-240`,
//!    `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:libretro/libretro.c:1193-1270`,
//!    `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:libretro/libretro.c:1315-1333`.
//!
//! 9. N-map,
//!    [N-map](https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/memory.cpp#L26-L45)
//!    — `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory.cpp:26-45`,
//!    `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory.cpp:76-104`,
//!    `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory.cpp:184-253`.
//!
//! 10. G-reg,
//!     [G-reg](https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo_cd.c#L983-L1286)
//!     — `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_cd.c:983-1286`.
//!
//! 11. G-reset,
//!     [G-reset](https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo.c#L482-L536)
//!     — `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo.c:482-536`,
//!     `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo.c:732-756`,
//!     `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_cd.c:1982-2072`,
//!     `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_z80.c:233-242`.
//!
//! 12. F-reg,
//!     [F-reg](https://github.com/finalburnneo/FBNeo/blob/c6e0c6995e71524e90757740645c857257cefd44/src/burn/drv/neogeo/neo_run.cpp#L3351-L3580)
//!     — `ref:
//!    FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/neo_run.cpp:3351-3580`.
//!
//! 13. Universe,
//!     [Universe](https://consolemods.org/wiki/Neo_Geo:UNIVERSE_BIOS_(UniBIOS))
//!
//! 14. Country straps, [Country
//!     straps](https://www.neogeocdworld.info/medias/pdf/mod_krau.pdf#page=1)
//!
//! 15. Boards,
//!     [Boards](https://wiki.neogeodev.org/index.php?title=CD_hardware_versions&oldid=8764)
//!
//! 16. Distribution, [Distribution](https://en.wikipedia.org/wiki/Neo_Geo_CD)
//!
//! [U-0700]: archived source
//! [U-0713]: archived source
//! [U-0712]: archived source
//! [U-0714]: archived source
use super::images;
use sha1::{Digest, Sha1};
use std::path::{Path, PathBuf};
pub use top_core::ngcd::{Board, Profile, Region};
use top_core::ngcd::{Firmware, SYSTEM_ROM_LEN, ZOOM_ROM_LEN};

pub const CATALOG_REVISION: u16 = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role {
    System,
    Zoom,
}

impl Role {
    #[must_use]
    pub const fn size(self) -> usize {
        match self {
            Self::System => SYSTEM_ROM_LEN,
            Self::Zoom => ZOOM_ROM_LEN,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Revision {
    FrontStock,
    EarlyTopStock,
    CdzStock,
    Universe32,
    Universe33,
    FrontDebug007b,
    EarlyTopDebug007b,
    CdzDebug007b,
    EarlyTopPrototype002,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Transform {
    None,
    SwapWordBytes,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Entry {
    pub sha1: &'static str,
    pub revision: Option<Revision>,
    pub transform: Transform,
}

impl Entry {
    #[must_use]
    pub const fn role(self) -> Role {
        if self.revision.is_some() {
            Role::System
        } else {
            Role::Zoom
        }
    }
}

const fn image(sha1: &'static str, revision: Revision, transform: Transform) -> Entry {
    Entry {
        sha1,
        revision: Some(revision),
        transform,
    }
}

use Revision::{
    CdzDebug007b, CdzStock, EarlyTopDebug007b, EarlyTopPrototype002, EarlyTopStock, FrontDebug007b,
    FrontStock, Universe32, Universe33,
};
use Transform::{None as Raw, SwapWordBytes};

// the NGCD board spec (`crates/top-core/src/ngcd/board.rs`) §8 (single-source catalogue identification). A private corpus
// check of the reset vectors found guest 68000 order in neocd_f/t/z.rom.
// The stock .bin files, top prototype, Universe CD 3.2/3.3 and all three
// SMKDan 0.07b variants have swapped 16-bit words. 000-lo.lo stays raw.
pub const CATALOG: &[Entry] = &[
    image(
        "53bc1f283cdf00fa2efbb79f2e36d4c8038d743a",
        FrontStock,
        SwapWordBytes,
    ),
    image("a5f4a7a627b3083c979f6ebe1fabc5d2df6d083b", FrontStock, Raw),
    image(
        "235f4d1d74364415910f73c10ae5482d90b4274f",
        EarlyTopStock,
        SwapWordBytes,
    ),
    image(
        "cc92b54a18a8bff6e595aabe8e5c360ba9e62eb5",
        EarlyTopStock,
        Raw,
    ),
    image(
        "7bb26d1e5d1e930515219cb18bcde5b7b23e2eda",
        CdzStock,
        SwapWordBytes,
    ),
    image("b0f1c4fa8d4492a04431805f6537138b842b549f", CdzStock, Raw),
    image(
        "5158b728e62b391fb69493743dcf7abbc62abc82",
        Universe32,
        SwapWordBytes,
    ),
    image(
        "5142f205912869b673a71480c5828b1eaed782a8",
        Universe33,
        SwapWordBytes,
    ),
    image(
        "4a94719ee5d0e3f2b981498f70efc1b8f1cef325",
        FrontDebug007b,
        SwapWordBytes,
    ),
    image(
        "19729b51bdab60c42aafef6e20ea9234c7eb8410",
        EarlyTopDebug007b,
        SwapWordBytes,
    ),
    image(
        "6a947457031dd3a702a296862446d7485aa89dbb",
        CdzDebug007b,
        SwapWordBytes,
    ),
    image(
        "58f966724778d56c9c099c452e33e2264b5e1c0e",
        EarlyTopPrototype002,
        SwapWordBytes,
    ),
    Entry {
        sha1: "5992277debadeb64d1c1c64b0a92d9293eaf7e4a",
        revision: None,
        transform: Raw,
    },
];

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Selection {
    #[default]
    Stock,
    /// Explicit non-stock choice or early-top stock on late-top hardware.
    Revision(Revision),
    /// Derive the choice from the hash of a separately selected file.
    Image,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Strap {
    #[default]
    Auto,
    Japan,
    Usa,
    Europe,
    AsiaAlias,
}

impl Strap {
    const fn region(self) -> Region {
        match self {
            Self::Auto | Self::Japan => Region::Japan,
            Self::Usa => Region::Usa,
            Self::Europe | Self::AsiaAlias => Region::Europe,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Request {
    pub board: Option<Board>,
    pub strap: Strap,
    pub selection: Selection,
}

#[derive(Debug)]
pub struct Diagnostic {
    pub profile: Profile,
    pub role: Role,
    pub required_len: usize,
    pub accepted: Vec<Entry>,
    pub cause: Cause,
}

#[derive(Debug)]
pub enum Cause {
    Missing,
    NativeLateStockUnavailable,
    BoardRequired,
    IncompatibleSelection,
    WrongLength {
        observed_len: u64,
    },
    IncompatibleImage {
        observed_sha1: String,
        observed_len: usize,
    },
    Io(std::io::Error),
}

pub struct Resolved {
    pub profile: Profile,
    pub requested_strap: Strap,
    pub strap_override: bool,
    pub requested_selection: Selection,
    pub firmware: Firmware,
    pub system: Entry,
    pub zoom: Entry,
    pub catalogue_revision: u16,
}

impl Resolved {
    #[must_use]
    pub fn diagnostic_only(&self) -> bool {
        matches!(
            self.system.revision,
            Some(FrontDebug007b | EarlyTopDebug007b | CdzDebug007b | EarlyTopPrototype002)
        )
    }
}

const fn native(revision: Revision) -> Option<Board> {
    match revision {
        FrontStock | FrontDebug007b => Some(Board::Front),
        EarlyTopStock | EarlyTopDebug007b | EarlyTopPrototype002 => Some(Board::EarlyTop),
        CdzStock | CdzDebug007b => Some(Board::Cdz),
        Universe32 | Universe33 => None,
    }
}

const fn stock(board: Board) -> Option<Revision> {
    match board {
        Board::Front => Some(FrontStock),
        Board::EarlyTop => Some(EarlyTopStock),
        Board::LateTop => None,
        Board::Cdz => Some(CdzStock),
    }
}

fn compatible(board: Board, revision: Revision, explicit: bool) -> bool {
    match revision {
        Universe32 => board == Board::Cdz,
        Universe33 => true,
        EarlyTopStock if explicit && board == Board::LateTop => true,
        _ => native(revision) == Some(board),
    }
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha1::digest(bytes))
}

fn identify(catalogue: &[Entry], role: Role, len: usize, digest: &str) -> Option<Entry> {
    (len == role.size()).then_some(())?;
    catalogue
        .iter()
        .copied()
        .find(|entry| entry.role() == role && entry.sha1 == digest)
}

fn accepted(catalogue: &[Entry], request: Request, profile: Profile, role: Role) -> Vec<Entry> {
    catalogue
        .iter()
        .copied()
        .filter(|entry| {
            if entry.role() != role {
                return false;
            }
            let Some(revision) = entry.revision else {
                return true;
            };
            match request.selection {
                Selection::Stock => stock(profile.board) == Some(revision),
                Selection::Revision(chosen) => {
                    chosen == revision && compatible(profile.board, revision, true)
                }
                Selection::Image => request
                    .board
                    .is_none_or(|board| compatible(board, revision, true)),
            }
        })
        .collect()
}

fn problem(
    catalogue: &[Entry],
    request: Request,
    profile: Profile,
    role: Role,
    cause: Cause,
) -> Diagnostic {
    Diagnostic {
        profile,
        role,
        required_len: role.size(),
        accepted: accepted(catalogue, request, profile, role),
        cause,
    }
}

fn identify_input(
    catalogue: &[Entry],
    request: Request,
    profile: Profile,
    role: Role,
    bytes: &[u8],
) -> Result<Entry, Diagnostic> {
    let observed_sha1 = digest(bytes);
    identify(catalogue, role, bytes.len(), &observed_sha1).ok_or_else(|| {
        problem(
            catalogue,
            request,
            profile,
            role,
            Cause::IncompatibleImage {
                observed_sha1,
                observed_len: bytes.len(),
            },
        )
    })
}

/// Resolve explicitly supplied firmware by exact length and raw SHA-1.
/// Pass `Selection::Image` to infer the firmware choice from a selected
/// image. An automatic board follows an identified stock image.
///
/// # Errors
/// Returns the missing or incompatible role and the catalogue entries
/// admitted by the selected profile.
pub fn resolve(
    request: Request,
    system: Option<Vec<u8>>,
    zoom: Option<Vec<u8>>,
) -> Result<Resolved, Diagnostic> {
    resolve_with(CATALOG, request, system, zoom)
}

fn resolve_with(
    catalogue: &[Entry],
    request: Request,
    system: Option<Vec<u8>>,
    zoom: Option<Vec<u8>>,
) -> Result<Resolved, Diagnostic> {
    let (profile, system, bytes) = resolve_system(catalogue, request, system)?;
    complete(catalogue, request, profile, system, bytes, zoom)
}

fn initial_profile(request: Request) -> Profile {
    let named_board = match request.selection {
        Selection::Revision(revision) => native(revision),
        Selection::Stock | Selection::Image => None,
    };
    Profile {
        board: request.board.or(named_board).unwrap_or(Board::EarlyTop),
        region: request.strap.region(),
    }
}

fn resolve_system(
    catalogue: &[Entry],
    mut request: Request,
    system: Option<Vec<u8>>,
) -> Result<(Profile, Entry, Vec<u8>), Diagnostic> {
    let mut profile = initial_profile(request);
    let observed = system
        .as_ref()
        .map(|bytes| identify_input(catalogue, request, profile, Role::System, bytes))
        .transpose()?;
    let inferred = match request.selection {
        Selection::Stock => None,
        Selection::Revision(revision) => Some(revision),
        Selection::Image => observed.and_then(|entry| entry.revision),
    };
    if request.board.is_none()
        && let Some(revision) = inferred
    {
        profile.board = native(revision).ok_or_else(|| {
            problem(
                catalogue,
                request,
                profile,
                Role::System,
                Cause::BoardRequired,
            )
        })?;
    }
    request.board = Some(profile.board);
    let chosen = match request.selection {
        Selection::Stock => Some(stock(profile.board).ok_or_else(|| {
            problem(
                catalogue,
                request,
                profile,
                Role::System,
                Cause::NativeLateStockUnavailable,
            )
        })?),
        _ => inferred,
    };
    if chosen.is_some_and(|revision| {
        !compatible(
            profile.board,
            revision,
            request.selection != Selection::Stock,
        )
    }) {
        return Err(problem(
            catalogue,
            request,
            profile,
            Role::System,
            Cause::IncompatibleSelection,
        ));
    }
    let system =
        system.ok_or_else(|| problem(catalogue, request, profile, Role::System, Cause::Missing))?;
    let system_entry = observed.expect("identified supplied system ROM");
    if system_entry.revision != chosen {
        return Err(problem(
            catalogue,
            request,
            profile,
            Role::System,
            Cause::IncompatibleImage {
                observed_sha1: system_entry.sha1.to_owned(),
                observed_len: system.len(),
            },
        ));
    }
    Ok((profile, system_entry, system))
}

fn complete(
    catalogue: &[Entry],
    request: Request,
    profile: Profile,
    system_entry: Entry,
    mut system: Vec<u8>,
    zoom: Option<Vec<u8>>,
) -> Result<Resolved, Diagnostic> {
    let zoom =
        zoom.ok_or_else(|| problem(catalogue, request, profile, Role::Zoom, Cause::Missing))?;
    let zoom_entry = identify_input(catalogue, request, profile, Role::Zoom, &zoom)?;
    if system_entry.transform == SwapWordBytes {
        for word in system.as_chunks_mut::<2>().0 {
            word.swap(0, 1);
        }
    }
    let firmware = Firmware::from_normalized(system.into_boxed_slice(), zoom.into_boxed_slice())
        .expect("catalogue checked both dimensions");
    Ok(Resolved {
        profile,
        requested_strap: request.strap,
        strap_override: request.strap == Strap::AsiaAlias
            || matches!(profile.board, Board::Front | Board::Cdz)
                && profile.region != Region::Japan,
        requested_selection: request.selection,
        firmware,
        system: system_entry,
        zoom: zoom_entry,
        catalogue_revision: CATALOG_REVISION,
    })
}

/// Identify a loose image for the host's firmware inventory. The selected
/// board and region are checked separately by `load` at launch.
///
/// # Errors
/// Reports errors opening or reading the file.
pub fn inspect(path: &Path) -> std::io::Result<Option<Entry>> {
    let len = images::size(path)?;
    let role = [Role::System, Role::Zoom]
        .into_iter()
        .find(|role| len == role.size() as u64);
    let Some(role) = role else { return Ok(None) };
    let digest = images::identify(path)?.sha1_hex();
    Ok(identify(CATALOG, role, role.size(), &digest))
}

/// Read bounded firmware inputs from host paths and resolve them by hash.
///
/// # Errors
/// Returns a typed I/O, missing-role or compatibility diagnostic.
pub fn load(
    request: Request,
    system: Option<&Path>,
    zoom: Option<&Path>,
) -> Result<Resolved, Diagnostic> {
    let read = |profile: Profile, role: Role, path: Option<&Path>| {
        path.map(|path| {
            let file = images::open(path)
                .map_err(|error| problem(CATALOG, request, profile, role, Cause::Io(error)))?;
            let observed_len = file.size();
            if observed_len != role.size() as u64 {
                return Err(problem(
                    CATALOG,
                    request,
                    profile,
                    role,
                    Cause::WrongLength { observed_len },
                ));
            }
            images::read_exact(file, role.size() as u64)
                .map_err(|error| problem(CATALOG, request, profile, role, Cause::Io(error)))
        })
        .transpose()
    };
    let system = read(initial_profile(request), Role::System, system)?;
    let (profile, entry, system) = resolve_system(CATALOG, request, system)?;
    complete(
        CATALOG,
        request,
        profile,
        entry,
        system,
        read(profile, Role::Zoom, zoom)?,
    )
}

/// The catalogued images of the BIOS folder and its ZIP archives, loose files
/// first ([`images::visit`]).
#[must_use]
pub fn scan(folder: &Path) -> Vec<(Entry, PathBuf)> {
    const ROLES: [Role; 2] = [Role::System, Role::Zoom];
    images::scan(
        folder,
        |len| ROLES.iter().any(|role| len == role.size() as u64),
        |image| {
            let digest = image.identity.sha1_hex();
            ROLES
                .into_iter()
                .filter(|role| role.size() as u64 == image.identity.size)
                .find_map(|role| identify(CATALOG, role, role.size(), &digest))
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_recognized_word_orders_and_requires_both_roles() {
        let mut system = vec![0; SYSTEM_ROM_LEN];
        system[..4].copy_from_slice(&[0x01, 0x02, 0x03, 0x04]);
        let mut swapped = system.clone();
        swapped[..4].copy_from_slice(&[0x02, 0x01, 0x04, 0x03]);
        let zoom = vec![0x67; ZOOM_ROM_LEN];
        let known = [
            image(digest(&system).leak(), EarlyTopStock, Raw),
            image(digest(&swapped).leak(), EarlyTopStock, SwapWordBytes),
            Entry {
                sha1: digest(&zoom).leak(),
                revision: None,
                transform: Raw,
            },
        ];
        let request = Request::default();
        let canonical = resolve_with(&known, request, Some(system.clone()), Some(zoom.clone()))
            .ok()
            .unwrap();
        let alias = resolve_with(&known, request, Some(swapped), Some(zoom.clone()))
            .ok()
            .unwrap();
        assert_eq!(canonical.firmware.identity(), alias.firmware.identity());
        assert_eq!(canonical.system.transform, Raw);
        assert_eq!(alias.system.transform, SwapWordBytes);
        let missing = resolve_with(&known, request, Some(system.clone()), None)
            .err()
            .unwrap();
        assert_eq!(missing.role, Role::Zoom);
        assert_eq!(missing.required_len, ZOOM_ROM_LEN);
        assert!(matches!(missing.cause, Cause::Missing));
        assert_eq!(missing.accepted, [known[2]]);
        assert!(matches!(
            resolve(request, Some(system), Some(zoom))
                .err()
                .unwrap()
                .cause,
            Cause::IncompatibleImage { .. }
        ));
    }

    #[test]
    fn auto_diagnostics_include_all_boards_until_an_image_resolves_one() {
        let wrong = vec![0x21; SYSTEM_ROM_LEN];
        let mut request = Request {
            selection: Selection::Image,
            ..Request::default()
        };
        let unknown = resolve(request, Some(wrong.clone()), None).err().unwrap();
        assert_eq!(unknown.accepted.len(), 12);
        request.board = Some(Board::Front);
        let explicit = resolve(request, Some(wrong.clone()), None).err().unwrap();
        assert!(
            explicit
                .accepted
                .iter()
                .all(|row| matches!(row.revision, Some(FrontStock | FrontDebug007b | Universe33)))
        );

        request.board = None;
        request.selection = Selection::Revision(CdzStock);
        let mismatch = resolve(request, Some(wrong), None).err().unwrap();
        assert_eq!(mismatch.profile.board, Board::Cdz);
        assert_eq!(mismatch.accepted.len(), 2);
        assert!(
            mismatch
                .accepted
                .iter()
                .all(|row| row.revision == Some(CdzStock))
        );

        let system = vec![0xa5; SYSTEM_ROM_LEN];
        let row = image(digest(&system).leak(), FrontStock, Raw);
        request.selection = Selection::Image;
        let missing = resolve_with(&[row], request, Some(system), None)
            .err()
            .unwrap();
        assert_eq!(missing.role, Role::Zoom);
        assert_eq!(missing.profile.board, Board::Front);
    }

    #[test]
    fn profiles_refuse_unsupported_pairs() {
        let system = vec![0; SYSTEM_ROM_LEN];
        let zoom = vec![0; ZOOM_ROM_LEN];
        let known = [
            image(digest(&system).leak(), Universe32, Raw),
            Entry {
                sha1: digest(&zoom).leak(),
                revision: None,
                transform: Raw,
            },
        ];
        let mut request = Request {
            selection: Selection::Image,
            strap: Strap::AsiaAlias,
            ..Request::default()
        };
        let identify =
            |request| resolve_with(&known, request, Some(system.clone()), Some(zoom.clone()));
        assert!(matches!(
            identify(request).err().unwrap().cause,
            Cause::BoardRequired
        ));
        request.board = Some(Board::Front);
        assert!(matches!(
            identify(request).err().unwrap().cause,
            Cause::IncompatibleSelection
        ));
        request.board = Some(Board::Cdz);
        let accepted = identify(request).ok().unwrap();
        assert_eq!(
            accepted.profile,
            Profile {
                board: Board::Cdz,
                region: Region::Europe
            }
        );
        assert_eq!(accepted.requested_strap, Strap::AsiaAlias);
        assert!(accepted.strap_override);
        request.strap = Strap::Auto;
        assert!(!identify(request).ok().unwrap().strap_override);
        request.strap = Strap::Usa;
        assert!(identify(request).ok().unwrap().strap_override);
        request.board = Some(Board::LateTop);
        request.selection = Selection::Stock;
        assert!(matches!(
            resolve(request, None, None).err().unwrap().cause,
            Cause::NativeLateStockUnavailable
        ));
    }

    /// NGCD-BASE0 private matrix: every system image the catalogue admits on
    /// every board, as an explicit board choice. Later cuts that claim
    /// "NGCD unchanged" rerun these configurations (docs/process/NGCD-BASELINES.md).
    #[test]
    fn explicit_system_image_board_matrix_is_seventeen_configurations() {
        let boards = [Board::Front, Board::EarlyTop, Board::LateTop, Board::Cdz];
        let matrix: Vec<String> = CATALOG
            .iter()
            .filter_map(|entry| Some((entry.sha1, entry.revision?)))
            .flat_map(|(sha1, revision)| {
                boards
                    .into_iter()
                    .filter(move |&board| compatible(board, revision, true))
                    .map(move |board| format!("{sha1} {board:?}"))
            })
            .collect();
        assert_eq!(
            matrix,
            [
                "53bc1f283cdf00fa2efbb79f2e36d4c8038d743a Front",
                "a5f4a7a627b3083c979f6ebe1fabc5d2df6d083b Front",
                "235f4d1d74364415910f73c10ae5482d90b4274f EarlyTop",
                "235f4d1d74364415910f73c10ae5482d90b4274f LateTop",
                "cc92b54a18a8bff6e595aabe8e5c360ba9e62eb5 EarlyTop",
                "cc92b54a18a8bff6e595aabe8e5c360ba9e62eb5 LateTop",
                "7bb26d1e5d1e930515219cb18bcde5b7b23e2eda Cdz",
                "b0f1c4fa8d4492a04431805f6537138b842b549f Cdz",
                "5158b728e62b391fb69493743dcf7abbc62abc82 Cdz",
                "5142f205912869b673a71480c5828b1eaed782a8 Front",
                "5142f205912869b673a71480c5828b1eaed782a8 EarlyTop",
                "5142f205912869b673a71480c5828b1eaed782a8 LateTop",
                "5142f205912869b673a71480c5828b1eaed782a8 Cdz",
                "4a94719ee5d0e3f2b981498f70efc1b8f1cef325 Front",
                "19729b51bdab60c42aafef6e20ea9234c7eb8410 EarlyTop",
                "6a947457031dd3a702a296862446d7485aa89dbb Cdz",
                "58f966724778d56c9c099c452e33e2264b5e1c0e EarlyTop",
            ]
        );
    }
}
