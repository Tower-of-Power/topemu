// SPDX-License-Identifier: MPL-2.0
//! Neo Geo CD copy-protection compatibility and data-speed policy — recognition replies, CPY.TXT boot checks, synthetic position indexes and the per-BIOS speed allowlist.
//!
//! # Used in
//!
//! Neo Geo CD (all four board profiles; the TOP-SPD/CDZ firmware check is
//! CDZ-specific). The drive packet and decoder mechanisms these policies gate
//! are in `crates/top-core/src/ngcd/drive.rs` and
//! `crates/top-core/src/ngcd/decoder.rs`.
//!
//! # Overview
//!
//! Registered compatibility policy for the three observable protection checks
//! and for above-native data rates. Protection Off (default) uses the
//! compatibility substitutions; Protection On exposes the mounted evidence
//! without them.
//!
//! # Behaviour and quirks
//!
//! ## 5. Owner question — copy protection
//!
//! ### 5.1 Three observable checks
//!
//! 1. **Drive recognition.** The firmware asks TOC report `$7`. Geolith and
//!    `NeoCD` reply with payload first byte `$02`, irrespective of sector
//!    evidence. `FBNeo` returns `$0F` for Twinkle Star Sprites and `$02`
//!    otherwise. Its source mentions `$02`, `$05`, `$0E` and `$0F` as accepted
//!    values. MAME's temporary controller lacks a dedicated report `$7` branch.
//!    Native generation of the code from the disc, and the operations behind
//!    the extra command bytes in §1.2, remain **unknown** [U-0723]. `ref:
//!    geolith@b165a0d:src/geo_cd.c:474-480,617-625`, `ref:
//!    neocd_libretro@b1e04c7:src/cdromcontroller.cpp:171-179,309-322`, `ref:
//!    fbneo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:2857-2875`, `ref:
//!    mame@7713cf7:src/mame/shared/megacdcd.cpp:326-338` (single-source per
//!    model).
//!
//! 2. **CDZ firmware boot check.** The reported TOP-SPD path reads whole
//!    sectors for `CPY.TXT`, `BIB.TXT` and `ABS.TXT` into consecutive 2 KiB
//!    work areas. The wiki reports a 16-bit additive checksum beginning after
//!    the stored first word in the check record and a `NEO-GEO` NUL-terminated
//!    marker before its flags. It describes deliberately malformed contents
//!    with a checksum for the *corrected* result. Equality can reject the copy.
//!    A likely prerequisite is reading the original altered contents with
//!    correction bypassed. The available wiki description gives an ambiguous
//!    checksum end and is inconsistent about a record at the start versus
//!    appended to copyright text. It cannot determine exact extents and ECC
//!    controls for every pressing. Keep the BIOS's own decisions in guest code.
//!    The flag byte selects a region check (bit 0, with a special failing
//!    console mode 5), an auxiliary-sector read into a cleared scratch area
//!    (bit 1), and a flag visible to the game (bit 2). The firmware calls
//!    disc-supplied 68000 logic following the flags and region byte and treats
//!    a nonzero result as failure. The reported `track XX+3` does not identify
//!    a reproducible LBA rule. Art of Fighting 3 is the worked example for the
//!    flag and callback path. **Single-source (`NeoGeoDev`)** for the BIOS
//!    algorithm. Independent historical patch reports support the failure
//!    symptoms. Exact extents, ECC switch, region/mode values and
//!    additional-sector mapping are [U-0727]. \[1], \[2], \[3].
//!
//! 3. **Game-side checks after boot.** The game can stop later, including in
//!    attract mode. Geolith simulates a rising data-track position index in
//!    report `$2`: `min(99, 1 + floor(data_lba / 300))` for its zero-based disc
//!    LBA, encoded as BCD. `FBNeo` contains the same four-second calculation on
//!    the image-position branch before the first track address. Its other
//!    branch returns index 1. `NeoCD` reads the represented index and contains a
//!    comment with a different example formula. Exact physical index origins,
//!    reached values and other game-side checks are still [U-0728]. The
//!    position-index workaround is emulator behaviour. The reported auxiliary
//!    data and firmware flags could serve additional checks. Fatal Fury 3 is a
//!    concrete later failure in two MAME software-list entries. **Single-source
//!    (Geolith)** for the selected compatibility formula where sources differ.
//!    **Single-source (MAME)** for the reproduction. `ref:
//!    geolith@b165a0d:src/geo_cd.c:404-430`, `ref:
//!    fbneo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:2786-2798`, `ref:
//!    fbneo@c6e0c69:src/intf/cd/cd_img.inc:1739-1748,1784-1819`, `ref:
//!    neocd_libretro@b1e04c7:src/cdromcontroller.cpp:101-113`, `ref:
//!    mame@7713cf7:hash/neocd.xml:530-555`, \[1], \[3].
//!
//! ### 5.2 Boards, BIOSes and affected titles
//!
//! TOP-SPD on the CDZ is the firmware with the documented advanced boot check.
//! Original FRONT-SP1 and TOP-SP1 generally accept ordinary properly mastered
//! CD-Rs. `NeoCD` patches recognition branches in all three families. This
//! establishes that its emulator needs accommodations in those paths, and
//! leaves the scope of any factory front/top recognition check unresolved. A
//! game-side check runs in the title's program and can be affected by BIOS and
//! drive reports even on a board without TOP-SPD. Strider reports that their
//! copies worked on their top loader. This is a witness for that board and
//! media set, while exact firmware/game/pressing combinations are [U-0728].
//! Universe BIOS CD runs on front/top/CDZ per its author. Its documented
//! sector-check suppression option can weaken guest checks independently of the
//! emulator's setting. Preserve that firmware behaviour and report its
//! implications for On-mode and integrity, including any claim that a
//! particular Universe configuration enforces the stock check. \[4], \[1],
//! \[2], \[5], \[6], `ref:
//! neocd_libretro@b1e04c7:src/bios.cpp:72-75,102-105,120-123,209-279`, `ref:
//! mame@7713cf7:src/mame/snk/neogeocd.cpp:1125-1176` (**single-source** per
//! report).
//!
//! Reported title groups, **single-source (NeoGeoDev/Strider)**, derived from
//! the shared historical list and a pressing-by-pressing audit remains open.
//! Use content hashes for any title-specific policy.
//!
//! ```text
//! Reported checks            Titles
//! CDZ boot and in-game       Art of Fighting 3 (Strider also lists the Japan box set), Real Bout Fatal Fury, Real Bout Fatal Fury Special, Real Bout Fatal Fury 2, The King of Fighters '96, '96 Neo Geo Collection, '97, '98 and '99, The Last Blade and The Last Blade 2, Samurai Shodown III, IV and RPG
//! CDZ boot only              Breakers, Ironclad/Brikin'Ger, Pleasure Goal/Futsal, Magical Drop II, Metal Slug 2, Neo Drift Out, Neo Turf Masters, Ninja Master's, Ragnagard, Stakes Winner and Twinkle Star Sprites
//! CDZ boot list discrepancy  Strider lists Metal Slug. The wiki instead lists Metal Slug X. Treat the identity and affected pressings as open [U-0728].
//! In-game only               Fatal Fury 3, The King of Fighters '95, Neo Geo CD Special, Robo Army, Soccer Brawl and Super Sidekicks 3
//! ```
//!
//! **Catalogue coverage.** The [Redump SNK – Neo Geo CD
//! DAT](http://redump.org/datfile/ngcd/) (2026-05-06, single-source catalogue
//! metadata) identifies 24 distinct track-1 programs for the two groups with
//! reported in-game checks. OPT-RULES uses those raw SHA-1 values for
//! position-index rules on stock FRONT-SP1 and TOP-SP1, and on stock TOP-SPD
//! for the combined boot and in-game group. A catalogue match identifies the
//! program. Individual rows carry their runtime verification status. Generic
//! CDZ recognition also applies to the boot-only group. The CDZ boot-record
//! overlay derives its LBA from root `CPY.TXT` with a known first-sector digest
//! and requires the observed recognition and decoder-mode sequence (U-0727).
//!
//! **Protection Removed sets.** The documented patch types change the protected
//! `CPY.TXT` sector's checksum outcome and sometimes its embedded conditionals,
//! or change a loaded `.PRG` routine so gameplay does not execute its later
//! originality check. Some types can be applied independently. ISO rebuilds may
//! also change layout, indices and EDC/ECC. This describes published methods,
//! with no claim about the unnamed contents of a specific release. The patch
//! catalogue describes distinct CDZ and in-game patches for particular source
//! revisions. The patch inventory and exact differences remain open. [U-0729].
//! \[1], \[2], \[3] (**single-source** per documentation report).
//! ### 5.3 Reference behaviour and implementation choices
//!
//! ```text
//! Reference       Compatibility behaviour and limits
//! Geolith         Fixed recognition `$02`, synthetic position index and a conditional first matching sector substitution in each decoder-reset epoch. The substitution changes a payload byte before it reaches the buffer while STAT0 reports successful decode. No evidence that this reproduces the physical malformed sector.
//! neocd_libretro  With a real BIOS it patches recognition branches for front/top/CDZ unconditionally when the signatures match, with separate optional speed patches and selected firmware checksum patches. `$7` is also fixed at `$02`. Its data path extracts 2,048 payload bytes and `$2` uses the image index, so supplied index entries can matter. No Geolith-style payload change was found in the pinned `cdrom.cpp` and `lc8951.cpp` data path.
//! MAME            Neo CD buffered read stages cooked payload and conditionally changes the matching copyright-record payload byte before transfer. It does this on the Neo CD shared-controller path with no strict toggle there. The shared TOC current-track result lacks the synthetic index, and Fatal Fury 3 can fail after boot.
//! FBNeo           Uses the same style of matching sector change and a generated index on its first-index lookup path. It also supplies `$0F` for Twinkle Star Sprites using game ID and `$02` for other titles. Its CCD/SUB adapter can read some Q fields from media, while the report's index still uses the computed first-index path.
//! ```
//!
//! **Single-source** per implementation. `ref:
//! geolith@b165a0d:src/geo_lc8951.c:61-118`, `ref:
//! geolith@b165a0d:src/geo_cd.c:404-430,474-480`, `ref:
//! neocd_libretro@b1e04c7:src/bios.cpp:72-75,102-105,120-123,209-279`, `ref:
//! neocd_libretro@b1e04c7:src/cdrom.cpp:213-238`, `ref:
//! neocd_libretro@b1e04c7:src/lc8951.cpp:339-373`, `ref:
//! neocd_libretro@b1e04c7:src/cdromcontroller.cpp:101-113,171-179`, `ref:
//! mame@7713cf7:src/mame/shared/megacdcd.cpp:373-381,1322-1375`, `ref:
//! mame@7713cf7:hash/neocd.xml:530-555`, `ref:
//! fbneo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:2786-2798,2857-2875,3284-3296`,
//! `ref: fbneo@c6e0c69:src/intf/cd/cd_img.inc:1739-1748,1784-1819`.
//!
//! **Project policy.** Prefer a registered drive/decoder compatibility policy
//! for **Protection Off (default)**. Keep the image and loaded BIOS read-only.
//! Give the supported CDZ/firmware recognition path the Geolith response and
//! use a verified hash-scoped exception only if a title proves it needs an
//! alternate. Prefer real Q or explicit positions when equivalent to the
//! expected index, with the Geolith synthetic index available for missing
//! evidence on known affected data tracks. Allow a narrowly scoped `CPY.TXT`
//! read overlay for a known protection record found in the ISO root (ADR-0016),
//! with the Geolith one-read substitution as evidence for the compatibility
//! result. Preserve ordinary homebrew files and unrelated malformed sectors.
//! Test a valid unprotected CD-R-style image with ordinary descriptor files and
//! its original payload at Native speed through real BIOS boot. Passing just
//! the recognition packet cannot satisfy a checksum or game callback that
//! examines loaded bytes.
//!
//! Firmware patching is a possible fallback when the native recognition
//! response cannot be reconstructed. It can selectively bypass a known firmware
//! check and leaves media bytes alone, but is firmware-hash-specific, may
//! interact with firmware self-checks, and cannot directly fix title-owned
//! logic. A game patch can address a confirmed later check beyond the drive
//! interface, but changes executed code and needs a revision-specific hash and
//! a separate ledger entry. Prefer each fallback only on a demonstrated need.
//! Log actually applied changes, retain option/evidence identity across
//! restores, and let ADR-0016 resolve allowed combinations under ADR-0005.
//! M-NGCD plan (D5), the hack registry (`docs/process/HACKS.md`), [U-0723],
//! [U-0727], [U-0728].
//!
//! **Protection On** exposes the mounted evidence without the compatibility
//! substitutions, allowing the selected firmware/game to enforce its own
//! checks. Use supplied main-channel bytes with correction controlled by the
//! decoder, and supplied Q or explicitly authored index positions where
//! supported. On an ordinary unprotected disc, ordinary synthesized transport
//! fields are sufficient for normal data/audio use. If a protection probe
//! requires evidence the image lacks, expose only what can be reconstructed by
//! ordinary media semantics. A cooked sector can still carry authored user
//! bytes, but gives no original parity provenance. For a known
//! protection-specific probe with no supported response, report a typed
//! evidence-unavailable result to the host and allow the guest's own rejection
//! from the actual bytes/Q or a provisional non-success recognition reply. Do
//! not silently switch to Off, manufacture a malformed sector, or report a
//! verified pass. Whether an unknown recognition reply has a specific physical
//! status is [U-0723]. The recommended provisional failure is a current-state
//! reply with zero recognition payload. Do not reject all cooked media at
//! mount. Where a user-selected firmware already suppresses a check, On still
//! passes through its behaviour and cannot attest to stock firmware
//! enforcement. This is policy, with [U-0726]–[U-0729] for remaining physical
//! and corpus questions.
//!
//! Proposed acceptance includes a matching-checksum failure versus a
//! deliberately malformed raw fixture, preserved versus missing INDEX evidence,
//! valid versus bad stored Q, and an identifiable homebrew boot with protection
//! Off. Force the normal data read of the same synthetic anomalous sector to
//! prove Off changes only the verified protection access. Exercise a
//! game-side-style check after boot and require diagnostic evidence when On
//! cannot reproduce the requested probe. Real protected-title qualification
//! needs a documented source hash and a real-hardware comparison of both
//! acceptance and rejection.
//!
//! # Known unknowns
//!
//! - [U-0723] — disc recognition queries
//! - [U-0727] — cdz checksum and auxiliary sector
//! - [U-0728] — in game checks and pressings
//! - [U-0729] — protection removed corpus provenance
//! - [U-0726] — media protection evidence
//!
//! # References
//!
//! 1. Copy protection, [Copy
//!    protection](https://wiki.neogeodev.org/index.php?title=Copy_protection&oldid=5847)
//!
//! 2. Strider, [Strider](https://neogeocdworld.info/html/aide/protections.htm)
//!
//! 3. Patch catalogue, [Patch
//!    catalogue](https://github.com/d4NY0H/neo-geo-cd-copy-protection-patches#readme)
//!
//! 4. System ROM, [System ROM](https://wiki.neogeodev.org/index.php/System_ROM)
//!
//! 5. Razoola interview, [Razoola
//!    interview](https://neogeocdworld.info/html/interview/interview_Razoola.htm)
//!
//! 6. Universe BIOS, [Universe
//!    BIOS](https://consolemods.org/wiki/Neo_Geo:UNIVERSE_BIOS_(UniBIOS)#Neo_Geo_CD_Features)
//!
//! [U-0723]: archived source
//! [U-0727]: archived source
//! [U-0728]: archived source
//! [U-0729]: archived source
//! [U-0726]: archived source

use super::protection_catalogue::{CDZ_BOOT_RECORD_SHA256, REDUMP_POSITION_PRESSINGS};
use super::{Board, Disc, Grid, dma};
use alloc::vec::Vec;
use sha2::{Digest, Sha256};
use top_bus::{HackId, NgcdProtectionLayer, NgcdProtectionReason};
use top_state::pod_struct;

/// `HackId` gating all three copy-protection compatibility paths (HACK-0026).
pub const PROTECTION_HACK: HackId = HackId::NgcdProtectionBypass;

/// Decoder/drive timing revision bound into the U-0725 speed allowlist.
pub const DECODER_TIMING_REVISION: u8 = 1;

/// Protection rule-table schema version.
pub const PROTECTION_RULES_VERSION: u16 = 4;

/// Required label for qualified above-native data rates (ADR-0016).
pub const SPEED_QUALIFICATION_LABEL: &str = "qualified against the provisional DMA model";

/// Required claim-entry notice for both hosts (ADR-0016).
pub const HARDCORE_PROTECTION_NOTICE: &str = "Hardcore requires Protection On. Discs without the required protection data may fail to boot or continue playing.";

/// Emulated CD data publication cadence multiplier (ADR-0016, U-0725).
///
/// Scales data sector publication only. Active communication keeps the board's
/// native data cadence, audio communication keeps 75/s, and CD-DA keeps 44.1 kHz.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Ord, PartialOrd, Hash)]
#[repr(u8)]
pub enum CdSpeed {
    /// Native board data cadence (75/s front/top, 150/s CDZ).
    #[default]
    Native = 0,
    /// 5/4× native board data cadence (93.75/s front/top, 187.5/s CDZ).
    X1_25 = 1,
    /// 3/2× native board data cadence (112.5/s front/top, 225/s CDZ).
    X1_5 = 2,
    // Tag 3 belonged to the unpaced 2× qualification probe.
    /// Flow-controlled data, at most twice the native rate.
    X2 = 4,
    /// Flow-controlled data, at most four times the native rate.
    X4 = 5,
    /// Flow-controlled data, at most eight times the native rate.
    X8 = 6,
    /// Publish whenever the guest is ready.
    Max = 7,
}

impl CdSpeed {
    pub const FLOW_CONTROLLED: [Self; 4] = [Self::X2, Self::X4, Self::X8, Self::Max];
    pub const ALL: [Self; 7] = [
        Self::Native,
        Self::X1_25,
        Self::X1_5,
        Self::X2,
        Self::X4,
        Self::X8,
        Self::Max,
    ];

    pub(super) const BUS_CYCLE: u64 = 4 * Grid::M68000.get() as u64;

    #[must_use]
    pub const fn flow_controlled(self) -> bool {
        matches!(self, Self::X2 | Self::X4 | Self::X8 | Self::Max)
    }

    /// Minimum data publication interval in NGCD ticks on this board.
    #[must_use]
    pub const fn data_period(self, board: Board) -> u64 {
        let native = if matches!(board, Board::Cdz) {
            Grid::CDZ_DATA_SECTOR
        } else {
            Grid::DATA_SECTOR
        };
        match self {
            Self::Native => native,
            Self::X1_25 => native * 4 / 5,
            Self::X1_5 => native * 2 / 3,
            Self::X2 => native / 2,
            Self::X4 => native / 4,
            Self::X8 => native / 8,
            Self::Max => Self::BUS_CYCLE,
        }
    }

    /// Whether this selection accelerates data publication above native speed.
    #[must_use]
    pub const fn is_enhanced(self) -> bool {
        !matches!(self, Self::Native)
    }

    /// Stable option key for settings persistence and CLI flags.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::X1_25 => "1.25x",
            Self::X1_5 => "1.5x",
            Self::X2 => "2x",
            Self::X4 => "4x",
            Self::X8 => "8x",
            Self::Max => "max",
        }
    }

    /// Parse a CLI or option-key string.
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "native" | "1x" | "1/1" => Some(Self::Native),
            "1.25x" | "5/4" => Some(Self::X1_25),
            "1.5x" | "3/2" => Some(Self::X1_5),
            "2x" | "2/1" => Some(Self::X2),
            "4x" | "4/1" => Some(Self::X4),
            "8x" | "8/1" => Some(Self::X8),
            "max" => Some(Self::Max),
            _ => None,
        }
    }

    /// Human-readable label naming both the rate and its relation to the board.
    #[must_use]
    pub const fn label(self, board: Board) -> &'static str {
        match (self, board) {
            (Self::Native, Board::Cdz) => "Native (2× · 150 sectors/s)",
            (Self::Native, _) => "Native (1× · 75 sectors/s)",
            (Self::X1_25, Board::Cdz) => "1.25× native (187.5 sectors/s)",
            (Self::X1_25, _) => "1.25× native (93.75 sectors/s)",
            (Self::X1_5, Board::Cdz) => "1.5× native (225 sectors/s)",
            (Self::X1_5, _) => "1.5× native (112.5 sectors/s)",
            (Self::X2, _) => "2× native (Fast)",
            (Self::X4, _) => "4× native (Fast)",
            (Self::X8, _) => "8× native (Fast)",
            (Self::Max, _) => "As fast as possible",
        }
    }
}

/// Measured qualification budget for one passing candidate rate (U-0725).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SpeedBudget {
    pub multiplier: CdSpeed,
    /// Worst-case ticks from sector publication to final destination write across phase sweeps.
    pub max_service_ticks: u64,
    /// Minimum remaining ticks before the next sector publication overwrites PT.
    pub min_slack_ticks: u64,
    /// Number of consecutively numbered sectors verified in the sustained run.
    pub verified_sectors: u32,
}

/// One allowlist row keyed by `Board × normalized BIOS SHA-256 × timing revisions`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SpeedAllowlistRow {
    pub board: Board,
    pub system_sha256: [u8; 32],
    pub dma_cost_revision: u8,
    pub decoder_timing_revision: u8,
    pub bios_label: &'static str,
    pub qualified: &'static [SpeedBudget],
    /// Recorded reason when no multiplier above Native is qualified.
    pub native_only_reason: Option<&'static str>,
}

/// Normalized 512 KiB system ROM SHA-256 digests for catalogued NGCD BIOS images.
const FRONT_STOCK_SHA256: [u8; 32] = [
    0x4c, 0x88, 0x12, 0x54, 0xc5, 0xaa, 0x50, 0x5c, 0xa7, 0x8d, 0xcd, 0xb5, 0x9e, 0x3d, 0x91, 0xed,
    0x73, 0x78, 0x6c, 0x79, 0x50, 0x7a, 0xb9, 0x26, 0x10, 0x21, 0x77, 0x1d, 0xfc, 0x0f, 0x51, 0x26,
];
const TOP_STOCK_SHA256: [u8; 32] = [
    0x8c, 0x79, 0xb8, 0x19, 0xf5, 0x3e, 0xaa, 0x7e, 0x2e, 0x36, 0x4e, 0x2e, 0xda, 0xbf, 0x8c, 0xe9,
    0x20, 0xe3, 0xe6, 0x9c, 0x8f, 0x44, 0x81, 0x5a, 0x33, 0x95, 0xc2, 0x0f, 0x52, 0x9b, 0x60, 0x61,
];
const CDZ_STOCK_SHA256: [u8; 32] = [
    0x99, 0xb3, 0xcd, 0x31, 0x72, 0x57, 0x3c, 0x9b, 0xac, 0xcc, 0x17, 0xc9, 0x92, 0xa7, 0x16, 0x87,
    0x88, 0xb4, 0x74, 0x7e, 0xe0, 0x85, 0xc9, 0xe1, 0x7e, 0x6f, 0x21, 0x15, 0x35, 0xe2, 0xb2, 0x47,
];
const UNIVERSE_32_SHA256: [u8; 32] = [
    0x30, 0x12, 0x5d, 0x48, 0x62, 0x37, 0x4d, 0x8c, 0xcf, 0x69, 0x22, 0x27, 0xf2, 0xb0, 0x8e, 0x3c,
    0x85, 0xeb, 0xbf, 0x2c, 0x8a, 0xc0, 0x6b, 0x69, 0x87, 0x34, 0x3b, 0x47, 0xcf, 0x8e, 0x08, 0x25,
];
const UNIVERSE_33_SHA256: [u8; 32] = [
    0x54, 0x41, 0x53, 0x00, 0x23, 0x20, 0x1b, 0xb1, 0xd9, 0x31, 0xe8, 0x9e, 0xe5, 0x88, 0x92, 0x61,
    0xa9, 0x2d, 0xbf, 0xe1, 0x74, 0xc3, 0xb2, 0xb4, 0x4c, 0xe7, 0xf0, 0x81, 0xb3, 0xc3, 0x89, 0x7d,
];

const VERIFIED_SECTORS: u32 = 4_128;

/// Firmware admission category for ADR-0005 claim eligibility (ADR-0016).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum NgcdFirmwareClass {
    /// Stock board BIOS with stock region strap.
    #[default]
    Stock = 0,
    /// Universe BIOS CD 3.2 or 3.3 (refused under Hardcore/Ranked/Verify).
    Universe = 1,
    /// Diagnostic ROM (SMKDan/prototype), uncatalogued ROM, or explicit board/region-strap override.
    DiagnosticOverride = 2,
}

impl NgcdFirmwareClass {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Stock => "stock",
            Self::Universe => "universe",
            Self::DiagnosticOverride => "diagnostic-override",
        }
    }
}

/// Derive the ADR-0016 firmware admission class from `(board, normalized system_sha256)`.
///
/// Only the verified stock `(board, system_sha256)` pairs classify as `Stock`.
/// Universe BIOS CD 3.2/3.3 hashes classify as `Universe`, and any other ROM
/// (diagnostic/prototype images, `TOP-SP1` on `LateTop`, or uncatalogued ROMs)
/// classifies as `DiagnosticOverride` so integrity claims fail closed.
#[must_use]
pub fn classify_firmware(board: Board, system_sha256: [u8; 32]) -> NgcdFirmwareClass {
    if system_sha256 == UNIVERSE_32_SHA256 || system_sha256 == UNIVERSE_33_SHA256 {
        return NgcdFirmwareClass::Universe;
    }
    match (board, system_sha256) {
        (Board::Front, s) if s == FRONT_STOCK_SHA256 => NgcdFirmwareClass::Stock,
        (Board::EarlyTop, s) if s == TOP_STOCK_SHA256 => NgcdFirmwareClass::Stock,
        (Board::Cdz, s) if s == CDZ_STOCK_SHA256 => NgcdFirmwareClass::Stock,
        _ => NgcdFirmwareClass::DiagnosticOverride,
    }
}

/// Qualification allowlist for DMA cost revision 1 / decoder timing revision 1.
/// Populated from U-0725 runs (`top-run --ngcd-qualify`) against real verified BIOS images.
pub const SPEED_ALLOWLIST: &[SpeedAllowlistRow] = &[
    SpeedAllowlistRow {
        board: Board::Front,
        system_sha256: FRONT_STOCK_SHA256,
        dma_cost_revision: dma::COST_REVISION,
        decoder_timing_revision: DECODER_TIMING_REVISION,
        bios_label: "FRONT-SP1 (stock)",
        qualified: &[
            SpeedBudget {
                multiplier: CdSpeed::X1_25,
                max_service_ticks: 8_483_958,
                min_slack_ticks: 67_306_890,
                verified_sectors: VERIFIED_SECTORS,
            },
            SpeedBudget {
                multiplier: CdSpeed::X1_5,
                max_service_ticks: 8_502_676,
                min_slack_ticks: 54_656_364,
                verified_sectors: VERIFIED_SECTORS,
            },
        ],
        native_only_reason: None,
    },
    SpeedAllowlistRow {
        board: Board::EarlyTop,
        system_sha256: TOP_STOCK_SHA256,
        dma_cost_revision: dma::COST_REVISION,
        decoder_timing_revision: DECODER_TIMING_REVISION,
        bios_label: "TOP-SP1 (stock)",
        qualified: &[
            SpeedBudget {
                multiplier: CdSpeed::X1_25,
                max_service_ticks: 8_485_134,
                min_slack_ticks: 67_305_714,
                verified_sectors: VERIFIED_SECTORS,
            },
            SpeedBudget {
                multiplier: CdSpeed::X1_5,
                max_service_ticks: 8_496_796,
                min_slack_ticks: 54_662_244,
                verified_sectors: VERIFIED_SECTORS,
            },
        ],
        native_only_reason: None,
    },
    SpeedAllowlistRow {
        board: Board::LateTop,
        system_sha256: TOP_STOCK_SHA256,
        dma_cost_revision: dma::COST_REVISION,
        decoder_timing_revision: DECODER_TIMING_REVISION,
        bios_label: "TOP-SP1 (stock, LateTop override)",
        qualified: &[
            SpeedBudget {
                multiplier: CdSpeed::X1_25,
                max_service_ticks: 8_485_134,
                min_slack_ticks: 67_305_714,
                verified_sectors: VERIFIED_SECTORS,
            },
            SpeedBudget {
                multiplier: CdSpeed::X1_5,
                max_service_ticks: 8_496_796,
                min_slack_ticks: 54_662_244,
                verified_sectors: VERIFIED_SECTORS,
            },
        ],
        native_only_reason: None,
    },
    SpeedAllowlistRow {
        board: Board::Cdz,
        system_sha256: CDZ_STOCK_SHA256,
        dma_cost_revision: dma::COST_REVISION,
        decoder_timing_revision: DECODER_TIMING_REVISION,
        bios_label: "TOP-SPD (CDZ stock)",
        qualified: &[
            SpeedBudget {
                multiplier: CdSpeed::X1_25,
                max_service_ticks: 11_064_984,
                min_slack_ticks: 26_830_440,
                verified_sectors: VERIFIED_SECTORS,
            },
            SpeedBudget {
                multiplier: CdSpeed::X1_5,
                max_service_ticks: 11_064_690,
                min_slack_ticks: 20_514_830,
                verified_sectors: VERIFIED_SECTORS,
            },
        ],
        native_only_reason: None,
    },
    SpeedAllowlistRow {
        board: Board::Cdz,
        system_sha256: UNIVERSE_32_SHA256,
        dma_cost_revision: dma::COST_REVISION,
        decoder_timing_revision: DECODER_TIMING_REVISION,
        bios_label: "Universe BIOS CD 3.2",
        qualified: &[],
        native_only_reason: Some(
            "Above-native speeds for Universe BIOS CD on CDZ await qualification (U-0725)",
        ),
    },
    SpeedAllowlistRow {
        board: Board::Front,
        system_sha256: UNIVERSE_33_SHA256,
        dma_cost_revision: dma::COST_REVISION,
        decoder_timing_revision: DECODER_TIMING_REVISION,
        bios_label: "Universe BIOS CD 3.3",
        qualified: &[
            SpeedBudget {
                multiplier: CdSpeed::X1_25,
                max_service_ticks: 11_187_582,
                min_slack_ticks: 64_603_266,
                verified_sectors: VERIFIED_SECTORS,
            },
            SpeedBudget {
                multiplier: CdSpeed::X1_5,
                max_service_ticks: 11_145_050,
                min_slack_ticks: 52_013_990,
                verified_sectors: VERIFIED_SECTORS,
            },
        ],
        native_only_reason: None,
    },
    SpeedAllowlistRow {
        board: Board::EarlyTop,
        system_sha256: UNIVERSE_33_SHA256,
        dma_cost_revision: dma::COST_REVISION,
        decoder_timing_revision: DECODER_TIMING_REVISION,
        bios_label: "Universe BIOS CD 3.3",
        qualified: &[
            SpeedBudget {
                multiplier: CdSpeed::X1_25,
                max_service_ticks: 11_187_582,
                min_slack_ticks: 64_603_266,
                verified_sectors: VERIFIED_SECTORS,
            },
            SpeedBudget {
                multiplier: CdSpeed::X1_5,
                max_service_ticks: 11_145_050,
                min_slack_ticks: 52_013_990,
                verified_sectors: VERIFIED_SECTORS,
            },
        ],
        native_only_reason: None,
    },
    SpeedAllowlistRow {
        board: Board::LateTop,
        system_sha256: UNIVERSE_33_SHA256,
        dma_cost_revision: dma::COST_REVISION,
        decoder_timing_revision: DECODER_TIMING_REVISION,
        bios_label: "Universe BIOS CD 3.3",
        qualified: &[
            SpeedBudget {
                multiplier: CdSpeed::X1_25,
                max_service_ticks: 11_187_582,
                min_slack_ticks: 64_603_266,
                verified_sectors: VERIFIED_SECTORS,
            },
            SpeedBudget {
                multiplier: CdSpeed::X1_5,
                max_service_ticks: 11_145_050,
                min_slack_ticks: 52_013_990,
                verified_sectors: VERIFIED_SECTORS,
            },
        ],
        native_only_reason: None,
    },
    SpeedAllowlistRow {
        board: Board::Cdz,
        system_sha256: UNIVERSE_33_SHA256,
        dma_cost_revision: dma::COST_REVISION,
        decoder_timing_revision: DECODER_TIMING_REVISION,
        bios_label: "Universe BIOS CD 3.3",
        qualified: &[],
        native_only_reason: Some(
            "Above-native speeds for Universe BIOS CD on CDZ await qualification (U-0725)",
        ),
    },
];

/// Look up the qualification row for `(board, system_sha256)` at the active timing revisions.
#[must_use]
pub fn speed_allowlist_row(
    board: Board,
    system_sha256: [u8; 32],
) -> Option<&'static SpeedAllowlistRow> {
    SPEED_ALLOWLIST.iter().find(|row| {
        row.board == board
            && row.system_sha256 == system_sha256
            && row.dma_cost_revision == dma::COST_REVISION
            && row.decoder_timing_revision == DECODER_TIMING_REVISION
    })
}

/// All qualified unpaced data speeds for `(board, system_sha256)` in ascending order.
/// Always includes `CdSpeed::Native`.
#[must_use]
pub fn qualified_speeds(board: Board, system_sha256: [u8; 32]) -> Vec<CdSpeed> {
    let mut speeds = alloc::vec![CdSpeed::Native];
    if let Some(row) = speed_allowlist_row(board, system_sha256) {
        for budget in row.qualified {
            if budget.multiplier.is_enhanced() && !speeds.contains(&budget.multiplier) {
                speeds.push(budget.multiplier);
            }
        }
    }
    speeds
}

/// Whether `speed` is qualified for `(board, system_sha256)` at the active timing revisions.
#[must_use]
pub fn is_speed_qualified(board: Board, system_sha256: [u8; 32], speed: CdSpeed) -> bool {
    if !speed.is_enhanced() {
        return true;
    }
    speed_allowlist_row(board, system_sha256).is_some_and(|row| {
        row.qualified
            .iter()
            .any(|budget| budget.multiplier == speed)
    })
}

/// Fast settings are offered separately from the qualified unpaced rates.
#[must_use]
pub fn is_speed_available(board: Board, system_sha256: [u8; 32], speed: CdSpeed) -> bool {
    speed.flow_controlled() || is_speed_qualified(board, system_sha256, speed)
}

/// Recorded reason why a board/BIOS pair has only Native in the unpaced group,
/// or `None` when at least one above-native multiplier is qualified.
#[must_use]
pub fn native_only_reason(board: Board, system_sha256: [u8; 32]) -> Option<&'static str> {
    match speed_allowlist_row(board, system_sha256) {
        Some(row) if !row.qualified.is_empty() => None,
        Some(row) => row
            .native_only_reason
            .or(Some("no above-native speed passed U-0725 qualification")),
        None => Some("unqualified board/BIOS pair for DMA cost revision 1"),
    }
}

/// Copy-protection policy (ADR-0016, HACK-0026).
///
/// Owner decision of 2026-12-11 (D5): `Off` is the ordinary-play product
/// preset (enabling `HACK-0026`), while `On` matches `HACK-0026`'s registry
/// default (`false`) and is required for `Hardcore`, `Ranked`, and `Verify`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum ProtectionMode {
    /// Protection bypassed via HACK-0026 (ordinary-play product preset).
    #[default]
    Off = 0,
    /// Protection enforced against mounted evidence (HACK-0026 disabled; registry default).
    On = 1,
}

impl ProtectionMode {
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "off" => Some(Self::Off),
            "on" => Some(Self::On),
            _ => None,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "Off (compatibility bypass)",
            Self::On => "On (hardware evidence)",
        }
    }

    /// Whether `HACK-0026` is enabled under this mode.
    #[must_use]
    pub const fn bypass_enabled(self) -> bool {
        matches!(self, Self::Off)
    }
}

/// Track 1 identity before decoder correction or compatibility substitutions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProtectionRuleKey {
    UserSha256([u8; 32]),
    RedumpSha1([u8; 20]),
}

impl ProtectionRuleKey {
    fn matches(self, disc: &Disc) -> bool {
        match self {
            Self::UserSha256(hash) => disc.data_track_user_sha256() == Some(hash),
            Self::RedumpSha1(hash) => disc.data_track_raw_sha1() == Some(hash),
        }
    }

    fn digest(self, hasher: &mut Sha256) {
        match self {
            Self::UserSha256(hash) => {
                hasher.update([0]);
                hasher.update(hash);
            }
            Self::RedumpSha1(hash) => {
                hasher.update([1]);
                hasher.update(hash);
            }
        }
    }
}

/// Alternate `$20` report `$7` payload byte for a confirmed pressing.
/// Generic `$02` requires no rule entry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RecognitionRule {
    pub key: ProtectionRuleKey,
    /// Whether a runtime comparison confirmed this rule on the specified board and BIOS.
    pub verified: bool,
    pub board: Option<Board>,
    pub system_sha256: Option<[u8; 32]>,
    pub payload_byte: u8,
}

/// Confirmed in-game data-track position-index check rule (ADR-0016 #2).
/// Synthesizes `min(99, 1 + floor(data_lba / 300))` in `$20` report `$2` when
/// valid Q and explicit authored multi-index evidence are absent.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PositionIndexRule {
    pub key: ProtectionRuleKey,
    /// Whether a runtime comparison confirmed this rule on the specified board and BIOS.
    pub verified: bool,
    pub board: Option<Board>,
    pub system_sha256: Option<[u8; 32]>,
    pub lba_min: u32,
    pub lba_max: u32,
}

/// Explicit one-shot protection-record override (ADR-0016 #3).
/// Requires both the disc's track-1 identity and the exact SHA-256
/// of the original 2,048-byte record at `lba`, plus board/BIOS, probe sequence,
/// decoder mode, and expected original byte.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BootRecordOverlayRule {
    pub key: ProtectionRuleKey,
    /// Whether a runtime comparison confirmed this rule on the specified board and BIOS.
    pub verified: bool,
    pub record_sha256: [u8; 32],
    pub board: Board,
    pub system_sha256: Option<[u8; 32]>,
    pub lba: u32,
    pub ctrl0_mask: u8,
    pub ctrl0_value: u8,
    pub payload_offset: u16,
    pub expected_byte: u8,
    pub replacement_byte: u8,
    pub require_recognition_probe: bool,
}

/// Versioned copy-protection rule table bound into machine identity.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProtectionRules {
    pub recognition: Vec<RecognitionRule>,
    pub position_index: Vec<PositionIndexRule>,
    pub boot_record_overlay: Vec<BootRecordOverlayRule>,
    /// Full-sector payload digests eligible for automatic stock CDZ overlays.
    pub cdz_boot_record_sha256: Vec<[u8; 32]>,
}

/// Art of Fighting 3 (World) (En,Ja,Es,Pt) — Redump CHD data-track user-byte SHA-256.
const AOF3_WORLD_DATA_USER_SHA256: [u8; 32] = [
    0x31, 0x0e, 0x3e, 0xa1, 0x19, 0x00, 0xdb, 0x84, 0xb9, 0x24, 0xf0, 0x7c, 0x0b, 0x45, 0xfd, 0x8e,
    0x64, 0xd7, 0xad, 0x3d, 0x79, 0xd2, 0x7a, 0x1d, 0x97, 0x9c, 0xce, 0x88, 0xfa, 0xde, 0x9b, 0x59,
];

/// Built-in confirmed recognition overrides (empty while generic `$02` covers tested titles).
pub const BUILTIN_RECOGNITION_RULES: &[RecognitionRule] = &[];

/// Verified position-index rules keyed by user bytes.
pub const BUILTIN_POSITION_INDEX_RULES: &[PositionIndexRule] = &[PositionIndexRule {
    key: ProtectionRuleKey::UserSha256(AOF3_WORLD_DATA_USER_SHA256),
    verified: true,
    board: Some(Board::Cdz),
    system_sha256: Some(CDZ_STOCK_SHA256),
    lba_min: 18,
    lba_max: 29_272,
}];

/// A known stock CDZ protection record found in the mounted ISO root.
#[derive(Clone, Copy)]
pub(super) struct CdzBootRecord {
    pub(super) lba: u32,
    pub(super) sha256: [u8; 32],
}

impl ProtectionRules {
    #[must_use]
    pub fn builtin() -> Self {
        let mut position_index = BUILTIN_POSITION_INDEX_RULES.to_vec();
        for (board, system_sha256) in [
            (Board::Front, FRONT_STOCK_SHA256),
            (Board::EarlyTop, TOP_STOCK_SHA256),
            (Board::Cdz, CDZ_STOCK_SHA256),
        ] {
            position_index.extend(
                REDUMP_POSITION_PRESSINGS
                    .iter()
                    .filter(|pressing| board != Board::Cdz || pressing.cdz)
                    .map(|pressing| PositionIndexRule {
                        key: ProtectionRuleKey::RedumpSha1(pressing.sha1),
                        verified: pressing.verified_on.contains(&board),
                        board: Some(board),
                        system_sha256: Some(system_sha256),
                        lba_min: 0,
                        lba_max: pressing.last_lba,
                    }),
            );
        }
        Self {
            recognition: BUILTIN_RECOGNITION_RULES.to_vec(),
            position_index,
            boot_record_overlay: Vec::new(),
            cdz_boot_record_sha256: CDZ_BOOT_RECORD_SHA256.to_vec(),
        }
    }

    #[must_use]
    pub fn empty() -> Self {
        Self {
            recognition: Vec::new(),
            position_index: Vec::new(),
            boot_record_overlay: Vec::new(),
            cdz_boot_record_sha256: Vec::new(),
        }
    }

    /// Deterministic SHA-256 over the full rule table.
    #[must_use]
    pub fn digest(&self) -> [u8; 32] {
        let mut h = Sha256::new();
        h.update(b"NGCD protection rules v2\0");
        h.update(PROTECTION_RULES_VERSION.to_le_bytes());
        h.update((self.recognition.len() as u64).to_le_bytes());
        for r in &self.recognition {
            r.key.digest(&mut h);
            h.update([u8::from(r.verified)]);
            h.update([r.board.map_or(0xff, |b| b as u8)]);
            match r.system_sha256 {
                None => h.update([0]),
                Some(s) => {
                    h.update([1]);
                    h.update(s);
                }
            }
            h.update([r.payload_byte]);
        }
        h.update((self.position_index.len() as u64).to_le_bytes());
        for r in &self.position_index {
            r.key.digest(&mut h);
            h.update([u8::from(r.verified)]);
            h.update([r.board.map_or(0xff, |b| b as u8)]);
            match r.system_sha256 {
                None => h.update([0]),
                Some(s) => {
                    h.update([1]);
                    h.update(s);
                }
            }
            h.update(r.lba_min.to_le_bytes());
            h.update(r.lba_max.to_le_bytes());
        }
        h.update((self.boot_record_overlay.len() as u64).to_le_bytes());
        for r in &self.boot_record_overlay {
            r.key.digest(&mut h);
            h.update([u8::from(r.verified)]);
            h.update(r.record_sha256);
            h.update([r.board as u8]);
            match r.system_sha256 {
                None => h.update([0]),
                Some(s) => {
                    h.update([1]);
                    h.update(s);
                }
            }
            h.update(r.lba.to_le_bytes());
            h.update([r.ctrl0_mask, r.ctrl0_value]);
            h.update(r.payload_offset.to_le_bytes());
            h.update([
                r.expected_byte,
                r.replacement_byte,
                u8::from(r.require_recognition_probe),
            ]);
        }
        h.update((self.cdz_boot_record_sha256.len() as u64).to_le_bytes());
        for digest in &self.cdz_boot_record_sha256 {
            h.update(digest);
        }
        h.finalize().into()
    }

    pub(super) fn derive_cdz_boot_record(
        &self,
        disc: &Disc,
        board: Board,
        system_sha256: [u8; 32],
    ) -> Option<CdzBootRecord> {
        if board != Board::Cdz
            || system_sha256 != CDZ_STOCK_SHA256
            || self.cdz_boot_record_sha256.is_empty()
        {
            return None;
        }
        let record = disc.cpy_record()?;
        self.cdz_boot_record_sha256
            .contains(&record.sha256)
            .then_some(record)
    }

    pub(super) fn match_recognition(
        &self,
        disc: &Disc,
        board: Board,
        system_sha256: [u8; 32],
    ) -> Option<&RecognitionRule> {
        self.recognition.iter().find(|r| {
            r.key.matches(disc)
                && r.board.is_none_or(|b| b == board)
                && r.system_sha256.is_none_or(|s| s == system_sha256)
        })
    }

    pub(super) fn match_position_index(
        &self,
        disc: &Disc,
        board: Board,
        system_sha256: [u8; 32],
        lba: u32,
    ) -> Option<&PositionIndexRule> {
        self.position_index.iter().find(|r| {
            r.key.matches(disc)
                && r.board.is_none_or(|b| b == board)
                && r.system_sha256.is_none_or(|s| s == system_sha256)
                && lba >= r.lba_min
                && lba <= r.lba_max
        })
    }

    pub(super) fn match_boot_overlay(
        &self,
        disc: &Disc,
        board: Board,
        system_sha256: [u8; 32],
        lba: u32,
        ctrl0: u8,
        recognition_probed: bool,
    ) -> Option<&BootRecordOverlayRule> {
        self.boot_record_overlay.iter().find(|r| {
            r.key.matches(disc)
                && r.board == board
                && r.system_sha256.is_none_or(|s| s == system_sha256)
                && r.lba == lba
                && (ctrl0 & r.ctrl0_mask) == r.ctrl0_value
                && (!r.require_recognition_probe || recognition_probed)
        })
    }
}

/// Cold-boot drive speed and copy-protection options (ADR-0016).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NgcdOptions {
    pub speed: CdSpeed,
    pub protection: ProtectionMode,
    pub rules: ProtectionRules,
}

impl Default for NgcdOptions {
    /// Product preset (owner decision 2026-12-11): Native speed, Protection Off.
    fn default() -> Self {
        Self {
            speed: CdSpeed::Native,
            protection: ProtectionMode::Off,
            rules: ProtectionRules::builtin(),
        }
    }
}

impl NgcdOptions {
    /// Registry-default options eligible for integrity claims: Native speed, Protection On.
    #[must_use]
    pub fn integrity_default() -> Self {
        Self {
            speed: CdSpeed::Native,
            protection: ProtectionMode::On,
            rules: ProtectionRules::builtin(),
        }
    }
}

/// Error rejecting an invalid or unqualified NGCD cold-boot option combination.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NgcdBootError {
    State(top_state::StateError),
    UnqualifiedSpeed {
        board: Board,
        speed: CdSpeed,
        reason: &'static str,
    },
}

impl core::fmt::Display for NgcdBootError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::State(err) => write!(f, "NGCD state error: {err:?}"),
            Self::UnqualifiedSpeed {
                board,
                speed,
                reason,
            } => write!(
                f,
                "CD speed {} is not qualified on {board:?}: {reason}",
                speed.label(*board)
            ),
        }
    }
}

/// Last recorded HACK-0026 substitution, retained in deterministic state.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ProtectionSubstitution {
    pub at: u64,
    pub reason: u8,
    pub disc_index: u8,
    pub lba: u32,
    pub request: u8,
    pub count: u32,
}

pod_struct!(ProtectionSubstitution {
    1 => at: u64, 2 => reason: u8 => 0..4, 3 => disc_index: u8,
    4 => lba: u32, 5 => request: u8, 6 => count: u32,
});

impl ProtectionSubstitution {
    #[must_use]
    pub const fn reason_kind(self) -> Option<NgcdProtectionReason> {
        match self.reason {
            1 => Some(NgcdProtectionReason::Recognition),
            2 => Some(NgcdProtectionReason::PositionIndex),
            3 => Some(NgcdProtectionReason::BootRecordOverlay),
            _ => None,
        }
    }
}

/// Last recorded Protection-On missing-evidence diagnostic, retained in deterministic state.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ProtectionEvidenceUnavailable {
    pub at: u64,
    pub layer: u8,
    pub disc_index: u8,
    pub lba: u32,
    pub query: u8,
    pub count: u32,
}

pod_struct!(ProtectionEvidenceUnavailable {
    1 => at: u64, 2 => layer: u8 => 0..5, 3 => disc_index: u8,
    4 => lba: u32, 5 => query: u8, 6 => count: u32,
});

impl ProtectionEvidenceUnavailable {
    #[must_use]
    pub const fn layer_kind(self) -> Option<NgcdProtectionLayer> {
        match self.layer {
            1 => Some(NgcdProtectionLayer::PhysicalRecognition),
            2 => Some(NgcdProtectionLayer::RawMainChannelParity),
            3 => Some(NgcdProtectionLayer::SubcodeQ),
            4 => Some(NgcdProtectionLayer::DecoderFeature),
            _ => None,
        }
    }
}

/// Summary of protection activity observed since cold boot (retained across restore).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProtectionStatus {
    /// Bit 0 = `Recognition`, Bit 1 = `PositionIndex`, Bit 2 = `BootRecordOverlay`.
    pub fired_reasons: u8,
    /// Bit 0 = `PhysicalRecognition`, Bit 1 = `RawMainChannelParity`, Bit 2 = `SubcodeQ`, Bit 3 = `DecoderFeature`.
    pub unavailable_layers: u8,
    pub last_substitution: Option<ProtectionSubstitution>,
    pub last_evidence_unavailable: Option<ProtectionEvidenceUnavailable>,
}

pod_struct!(ProtectionStatus {
    1 => fired_reasons: u8 => 0..8,
    2 => unavailable_layers: u8 => 0..16,
    3 => last_substitution: Option<ProtectionSubstitution>,
    4 => last_evidence_unavailable: Option<ProtectionEvidenceUnavailable>,
});

impl ProtectionStatus {
    #[must_use]
    #[allow(clippy::new_without_default)]
    pub const fn new() -> Self {
        Self {
            fired_reasons: 0,
            unavailable_layers: 0,
            last_substitution: None,
            last_evidence_unavailable: None,
        }
    }

    pub(super) fn record_substitution(
        &mut self,
        at: u64,
        reason: NgcdProtectionReason,
        disc_index: u8,
        lba: u32,
        request: u8,
    ) {
        let bit = 1u8 << (reason as u8 - 1);
        self.fired_reasons |= bit;
        let count = self
            .last_substitution
            .map_or(0, |s| s.count)
            .saturating_add(1);
        self.last_substitution = Some(ProtectionSubstitution {
            at,
            reason: reason as u8,
            disc_index,
            lba,
            request,
            count,
        });
    }

    pub(super) fn record_unavailable(
        &mut self,
        at: u64,
        layer: NgcdProtectionLayer,
        disc_index: u8,
        lba: u32,
        query: u8,
    ) {
        let bit = 1u8 << (layer as u8 - 1);
        self.unavailable_layers |= bit;
        let count = self
            .last_evidence_unavailable
            .map_or(0, |s| s.count)
            .saturating_add(1);
        self.last_evidence_unavailable = Some(ProtectionEvidenceUnavailable {
            at,
            layer: layer as u8,
            disc_index,
            lba,
            query,
            count,
        });
    }

    #[must_use]
    pub const fn any_substitution_fired(self) -> bool {
        self.fired_reasons != 0
    }

    #[must_use]
    pub const fn any_evidence_unavailable(self) -> bool {
        self.unavailable_layers != 0
    }

    #[must_use]
    pub const fn reason_fired(self, reason: NgcdProtectionReason) -> bool {
        self.fired_reasons & (1u8 << (reason as u8 - 1)) != 0
    }

    #[must_use]
    pub const fn layer_unavailable(self, layer: NgcdProtectionLayer) -> bool {
        self.unavailable_layers & (1u8 << (layer as u8 - 1)) != 0
    }
}
