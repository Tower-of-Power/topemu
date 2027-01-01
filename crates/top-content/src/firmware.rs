// SPDX-License-Identifier: MPL-2.0
//! Host-side firmware lookup. A catalog match identifies the image; matching
//! size alone only establishes that it is a candidate. This module also owns
//! the Mega CD BIOS catalog (digest metadata only — never image bytes), the
//! ranked automatic selection, and the no-disc / Mode 1 launch contract that
//! desktop, headless and libretro frontends share.
//!
//! # Used in
//!
//! Every frontend that constructs an `MdCd` session: desktop and headless
//! (`apps/top-app`) and libretro hosts resolve the regional CD BIOS here
//! before publishing a session. Machine-side identity rules for the chosen
//! image are in `crates/top-core/src/mcd/bios.rs`; composition decode is in
//! `crates/top-core/src/mcd/mod.rs`.
//!
//! # Overview
//!
//! The catalog holds all 28 known Mega CD BIOS revisions (131,072 bytes
//! each) by SHA-1, slot (USA/Europe/Japan), model class and selection rank.
//! Rank 1 in each region is the historical default image, so existing users
//! keep the same BIOS and machine identity. `LaserActive` images are refused
//! (their PAC needs an unemulated `LaserDisc` player); CDX, `WonderMega` and
//! beta images boot only on explicit choice, on the Model 1 board profile,
//! with the model shown in session status. Unknown-hash images of the right
//! size stay `Candidate` and boot only by explicit choice. The catalog table
//! below is also parsed by the `l1_catalog_matches_all_28_spec_rows` test in
//! this file, which reads the retained copy at
//! `docs/specs/mcd/bios-catalog-launch.md` — that file is kept solely as
//! that test's input.
//!
//! # Register / port map
//!
//! ```text
//! Slots       Tmss, Mars68k/Master/Slave, CdUsa, CdEurope, CdJapan, Svp,
//!             SnesIpl, SgbBios, Sgb2Bios, FdsBios, LynxBoot, GbaBios,
//!             GamecomInternal, GamecomSystem,
//!             Odyssey2Firmware, C52Firmware, G7400Firmware, JopacFirmware,
//!             TvboyCharacters, Odyssey2Characters, Ef9341Characters, VoiceInternal, VoiceSpeech,
//!             IntvExec, IntvSearsExec, IntvTwoExec, IntvGrom, IntvSpeech,
//!             PsxJapan, PsxAmerica, PsxEurope,
//!             ChannelfFirst, ChannelfSecond,
//!             N64PifNtsc, N64PifPal, N64PifMpal,
//!             DcBoot, PyutaJr, SaturnJapan, SaturnOverseas
//! CD BIOS     131072 bytes, SHA-1 catalogued below (28 entries)
//! BRAM file   <Saves>/mega-cd-<usa|europe|japan>.brm (8192 bytes raw);
//!             libretro: scd_U.brm / scd_E.brm / scd_J.brm
//! No-disc     <States>/mega-cd-<region>-nodisc.slot<N>.state
//! Libretro    bios_CD_U.bin / bios_CD_E.bin / bios_CD_J.bin
//! ```
//!
//! # Behaviour and quirks
//!
//! ## 1. Catalog
//!
//! ### 1.1 Entries
//!
//! All entries are 131,072 bytes. The catalog stays digest metadata only
//! (`firmware.rs` rule). Each row's evidence is N (`single-source`,
//! catalog identification). The MAME default hashes the catalog holds today
//! are N's *Sega CD (USA) (Rev B)*, *Mega-CD (Europe)* and
//! *Mega-CD (Japan) (Rev E)*. Today's labels for them ("Model 1 v1.10",
//! "v1.00", "v1.00P") become the No-Intro names.
//!
//! ```text
//! | No-Intro name | Slot | Model class | Selection | SHA-1 |
//! | Sega CD (USA) (Rev B) | USA | Model 1 | auto #1 | `f4f315adcef9b8feb0364c21ab7f0eaf5457f3ed` |
//! | Sega CD (USA) | USA | Model 1 | auto #2 | `c5c24e6439a148b7f4c7ea269d09b7a23fe25075` |
//! | Sega CD 2 (USA) (Rev A) | USA | Model 2 | auto #3 | `5adb6c3af218c60868e6b723ec47e36bbdf5e6f0` |
//! | Sega CD 2 (USA) | USA | Model 2 | auto #4 | `5a8c4b91d3034c1448aac4b5dc9a6484fce51636` |
//! | Sega CD 2A (USA) | USA | Model 2 | auto #5 | `328a3228c29fba244b9db2055adc1ec4f7a87e6b` |
//! | LaserActive (USA) (v1.02) | USA | LaserActive | refused | `8af162223bb12fc19b414f126022910372790103` |
//! | LaserActive (USA) (v1.04) | USA | LaserActive | refused | `aa811861f8874775075bd3f53008c8aaf59b07db` |
//! | Sega CDX (USA) | USA | CDX / Multi-Mega | explicit choice only | `2b125c0545afa089b617f2558e686ea723bdc06e` |
//! | X'Eye (USA) | USA | WonderMega M2 / X'Eye | explicit choice only | `651f14d5a5e0ecb974a60c0f43b1d2006323fb09` |
//! | Mega-CD (Europe) | Europe | Model 1 | auto #1 | `f891e0ea651e2232af0c5c4cb46a0cae2ee8f356` |
//! | Mega-CD 2 (Europe) (v2.11) | Europe | Model 2 | auto #2 | `9de4eda59f544db2d5fd7e6514601f7b648d8eb4` |
//! | Mega-CD 2 (Europe) (Rev A) | Europe | Model 2 | auto #3 | `f5f60f03501908962446ee02fc27d98694dd157d` |
//! | Mega-CD 2 (Europe) | Europe | Model 2 | auto #4 | `7063192ae9f6b696c5b81bc8f0a9fe6f0c400e58` |
//! | Multi-Mega (Europe) | Europe | CDX / Multi-Mega | explicit choice only | `75548ac9aaa6e81224499f9a1403b2b42433f5b7` |
//! | Mega-CD (Japan) (Rev E) | Japan | Model 1 | auto #1 | `4846f448160059a7da0215a5df12ca160f26dd69` |
//! | Mega-CD (Japan) (Rev D) | Japan | Model 1 | auto #2 | `9e1495e62b000e1e1c868c0f3b6982e1abbb8a94` |
//! | Mega-CD (Japan) (Rev C) | Japan | Model 1 | auto #3 | `0d5485e67c3f033c41d677cc9936afd6ad618d5f` |
//! | Mega-CD (Japan) (Rev B) | Japan | Model 1 | auto #4 | `6a40a5cec00c3b49a4fd013505c5580baa733a29` |
//! | Mega-CD (Japan) (Rev A) | Japan | Model 1 | auto #5 | `062e6a912e3683f7f127cbfd6314b44f93c42db7` |
//! | Mega-CD (Japan) (Rev H) | Japan | Model 1 | auto #6 | `230ebfc49dc9e15422089474bcc9fa040f2c57eb` |
//! | Mega-CD (Asia) (Ja) (Rev H) | Japan | Model 1 | auto #7 | `e4193c6ae44c3cea002707d2a88f1fbcced664de` |
//! | Mega-CD (Japan) (v1.11B) | Japan | Model 1 | auto #8 | `204758d5a64c24e96e1a9fe6bd82e1878fef7ade` |
//! | Mega-CD 2 (Japan) | Japan | Model 2 | auto #9 | `d203cfe22c03ae479dd8ca33840cf8d9776eb3ff` |
//! | LaserActive (Japan) (v1.02) | Japan | LaserActive | refused | `26237b333db4a4c6770297fa5e655ea95840d5d9` |
//! | LaserActive (Japan) (v1.05) | Japan | LaserActive | refused | `b3b1d880e288b6dc79eec0ff1b0480c229ec141d` |
//! | Mega-CD (Japan) (Beta) | Japan | Model 1 | explicit choice only | `f30d109d1c2f7c9feaf38600c65834261db73d1f` |
//! | WonderMega (Japan) (En) | Japan | WonderMega | explicit choice only | `3fc9358072f74bd24e3e297ea11b2bf15a7af891` |
//! | WonderMega M2 (Japan) (En) | Japan | WonderMega M2 / X'Eye | explicit choice only | `b3f32e409bd5508c89ed8be33d41a58d791d0e5d` |
//! ```
//!
//! The slot follows No-Intro's region label, not the header's region byte.
//! *`LaserActive` (USA) (v1.02)* carries a Japanese header region byte (O). The
//! *Asia* revision is a Japan-slot image.
//!
//! ### 1.2 Model class
//!
//! ```text
//! | Class | How identified | M1 behaviour |
//! | Model 1, Model 2 | No-Intro name. *Sega CD 2A* is Model 2 (its model string reads as a CD2 boot ROM, O). | Boots on the Model 1 board profile. A Model 2 BIOS shows "Model 2 BIOS on Model 1 hardware" in the session status. |
//! | CDX / Multi-Mega | Model string `CDX BOOT ROM` (O). G uses the same string to select its CDX profile (`loadrom.c:433–437`). | Boots on the Model 1 profile only when the user picks it explicitly. Same status note. G's CDX difference (five-bit CDC selector, CD spec) is M5. |
//! | WonderMega | Model string `WONDER-MEGA BOOT` (O; G `loadrom.c:423–427`). | Explicit choice only, Model 1 profile, status note. Its CXD2554M fader (G `scd.c:1491–1502`) is M5. |
//! | WonderMega M2 / X'Eye | Model string `WONDERMEGA2 BOOT` on both (O; G groups them, `loadrom.c:428–432`). | Explicit choice only, Model 1 profile, status note. SM5841A fader is M5. |
//! | LaserActive | Model string `MEGA-LD BOOT ROM` (O). | **Refused.** The PAC module needs the LaserDisc player and its own Sub-side registers (B maps a LaserActive window at `$FD0000`, `segacd.c:1637`). We do not emulate them. |
//! | Beta | No-Intro name. | Explicit choice only. |
//! | Unknown hash, right size | — | Stays a `Candidate` and boots only by explicit choice (unchanged `detected()` rule: the three CD slots share one size). |
//! ```
//!
//! ### 1.3 Automatic selection
//!
//! When no BIOS is chosen for the slot, resolve from the BIOS folder:
//!
//! 1. Collect verified images whose catalog slot is the needed region and
//!    whose selection is "auto".
//! 2. Pick the lowest "auto #" rank among them. Rank 1 is today's default
//!    in every region, so existing users keep the same image and identity.
//! 3. If none qualifies, report the existing "Choose … in Settings → BIOS"
//!    message. Never auto-pick an "explicit choice only" image, an unknown
//!    hash or a refused one.
//!
//! An explicit choice always wins (`Folder::resolve` rule). An explicit
//! `LaserActive` choice is refused at preflight with its own message (§3.1).
//!
//!
//! ## 3. Launch contract
//!
//! ### 3.1 Common preflight
//!
//! Same transactional rule as the MSU-MD launch (`crates/top-core/src/mcd/mod.rs`
//! "Desktop pairing and common preflight"): every check runs before the new
//! session is published, and a failed launch leaves the running session
//! untouched.
//!
//! Checks, in order, with draft messages:
//!
//! 1. Machine region has a CD slot. Otherwise: "The selected machine region has no Mega CD BIOS slot."
//! 2. A BIOS resolves (§1.3). Otherwise the existing "Choose Mega CD BIOS ·
//!    <region> in Settings → BIOS."
//! 3. The BIOS is not refused. `LaserActive`: "The `LaserActive` BIOS needs its `LaserDisc` player, which isn't emulated. Choose another BIOS in Settings → BIOS."
//! 4. The BRAM file, if present, has the right length (`crates/top-core/src/mcd/bram.rs` §3).
//!    Otherwise: "<path> is <n> bytes; Mega CD backup RAM must be 8,192
//!    bytes."
//! 5. The core accepts the inputs (§2).
//!
//! ### 3.2 Desktop
//!
//! - **Entry points.** A "Mega CD (no disc)" item in the system menu, and a
//!   library row of the same name. Both use the machine region setting. The
//!   library row is shown once a CD BIOS for that region resolves, and it is
//!   not counted as a game.
//! - **Status.** The session status shows the system, "No disc", the BIOS
//!   name (catalog name, or "Unrecognized BIOS" plus the first 8 hex digits
//!   of its SHA-1), the profile when strict, and the model note from §1.2.
//! - **Saves.** BRAM persists through the save offer path to the file named
//!   in §4. "Import backup RAM…" and "Export backup RAM…" sit with the
//!   existing save actions.
//! - **Savestates.** Slots use the stem in §4. A slot made with one BIOS
//!   refuses to load under another through the existing identity check.
//! - **Hand-off to M2.** The no-disc session is the one where M2 opens the
//!   tray and inserts a disc. M1d does not add disc insertion.
//!
//! ### 3.3 Headless
//!
//! Add an action next to `open_cd` (`headless.rs` `Action`):
//!
//! ```json
//! {"op": "open_mega_cd", "region": "japan", "bios": "optional/path.bin", "bram": "optional/path.brm", "strict": false}
//! ```
//!
//! - `region` is optional: `usa`, `europe` or `japan`. An explicit region selects
//!   the machine straps and matching BIOS slot, exactly like the desktop regional
//!   entries. Omission retains the configured machine region (USA by default).
//!   The BIOS does not override the selected region; a verified mismatch is refused.
//!   The trace CLI accepts `--headless-mega-cd BIOS \[FIELDS] \[--region usa|europe|japan]`.
//! - No `rom` and no `cue`. M2 adds an optional `cue` or `chd`.
//! - `bios` absent: resolve as on desktop from the config's BIOS folder and
//!   choices (§1.3). `bios` present: that file only, and an unknown hash
//!   boots as `Candidate`.
//! - `bram` absent: the default save path (§4) under the configured saves
//!   folder, with the headless save policy the cartridge actions already
//!   use. `bram` present: that file is read at launch and written back
//!   through the same offer path.
//! - On success print one line, like `open_cd` does:
//!   `topemu: mega-cd no-disc bios=<sha256> (<region>, <model class>, <Verified|Candidate>) profile=<id>`.
//! - The existing `run_cd` debug entry keeps its ROM requirement. Add an
//!   equivalent `run_mega_cd(bios, fields)` for the M1e trace runs.
//!
//! ### 3.4 Libretro (contract now, build optional in M1d)
//!
//! The libretro core has no Mega CD today (`valid_extensions` has no disc
//! type, `retro_load_game_special` returns false). F2 owns disc content. The
//! no-disc part is small, so M1d may include it if it stays under the M1d
//! review budget. Otherwise F2 implements it as written here.
//!
//! - **Firmware names** in the frontend system directory:
//!   `bios_CD_U.bin`, `bios_CD_E.bin`, `bios_CD_J.bin`. These are G's names
//!   (`libretro/libretro.c:3416–3418`), so existing `RetroArch` setups work.
//!   An unknown hash logs a warning and boots as `Candidate`. A missing
//!   file names the expected path, like the 32X firmware message.
//! - **No content.** Set `RETRO_ENVIRONMENT_SET_SUPPORT_NO_GAME`. Loading
//!   with no content boots the Mega CD BIOS for the region core option.
//!   Loading a cartridge is unchanged.
//! - **BRAM.** The core owns the file in `RETRO_ENVIRONMENT_GET_SAVE_DIRECTORY`,
//!   named `scd_U.brm`, `scd_E.brm` or `scd_J.brm` (G's default "per bios"
//!   names, `libretro/libretro.c:1401–1406`). The format is the raw 8 KiB
//!   image of `crates/top-core/src/mcd/bram.rs` §3, the same bytes G writes. A user can reuse
//!   G's files. Do not expose it as `RETRO_MEMORY_SAVE_RAM`. G does not
//!   either, because it is not per-content.
//!
//!
//! ## 4. Files and names
//!
//! ```text
//! | What | Desktop / headless default | Libretro |
//! | Internal BRAM, region R | `<Saves>/mega-cd-<r>.brm`, `r` ∈ `usa`, `europe`, `japan` | `<save dir>/scd_U.brm`, `scd_E.brm`, `scd_J.brm` |
//! | No-disc savestate slot N | `<States>/mega-cd-<r>-nodisc.slot<N>.state` | frontend-managed |
//! | BIOS choice | existing config keys `mega_cd_usa`, `mega_cd_europe`, `mega_cd_japan` | system directory names above |
//! ```
//!
//! Mode 1 (MSU-MD) sessions use the same BRAM file for their region
//! (`crates/top-core/src/mcd/bram.rs` §2). Their cartridge `.srm` naming is unchanged.
//!
//!
//! ## 5. Tests
//!
//! ```text
//! | # | Test |
//! | L1 | Catalog: every §1.1 SHA-1 identifies its slot, class and selection. A verified image chosen for the wrong slot is refused (existing `validate_slot`). |
//! | L2 | Selection: a folder with several USA images picks rank 1. Without rank 1 it picks the next rank. A folder with only CDX/X'Eye/Beta/unknown images selects none and reports the BIOS message. Synthetic files with forged catalog entries, built in the test, never corpus bytes. |
//! | L3 | LaserActive explicit choice refused at preflight. The running session survives. |
//! | L4 | No-disc launch with an authored 128 KiB stand-in (unknown hash, `Candidate`). Session status, BRAM file created only after the first confirmed write, wrong-length BRAM refused before publish. |
//! | L5 | Headless `open_mega_cd` with and without `bios`/`bram`. The printed line matches. `run_mega_cd` runs N fields. |
//! | L6 | Identity (§1.4, if adopted): the same image under `Candidate` and `Verified` gives the same identity. |
//! | L7 | Libretro (if built in M1d): missing firmware message, no-content boot, BRAM file name and length. |
//! | L8 | Stock headless script and trace CLI launch each region with authored firmware; scripts cover explicit BIOS and configured regional slot. Desktop regional entries and session board straps agree. |
//! ```
//!
//!
//! Mode 1 firmware selection (cartridge-boot attachment):
//!
//! - Require a user-supplied, unmodified 128 KiB regional CD BIOS. Select
//!   the `CdJapan`/`CdUsa`/`CdEurope` slot from the resolved machine region
//!   (including an explicit machine-region override) through this module;
//!   desktop and headless use the same resolver. A dummy disc data track is
//!   not the sole region authority.
//! - Respect explicit BIOS-path overrides while retaining size/known-slot
//!   validation: a catalog-known wrong-region image is an actionable
//!   mismatch, never silently picked. Unknown-hash, size-valid images remain
//!   candidates with their actual hash, not verified model/region
//!   certifications. Report selected slot, catalog status and hash. TMSS
//!   selection remains independent. Never bundle, download, patch region
//!   checks or manufacture firmware.
//! - "BIOS present" means the bytes and identity are available at the real
//!   aperture; "BIOS executed" requires trace evidence of fetches/calls. An
//!   authored stand-in tests mapping automatically; compatibility rows use
//!   only owner-supplied, hash-identified firmware.
//!
//! ## Desktop pairing and common preflight (F1/S1)
//!
//! One cartridge library row may have one attached CUE. Automatic selection follows
//! the direct-path host companion matching policy below; it does not search the
//! directory for candidate names.
//! Use the existing classifier in `apps/top-app/src/library.rs` and reconcile
//! `crates/top-runtime/src/content.rs::is_media`; do not add a third classifier.
//! Audio members never become library rows. Broader audio exclusion remains intact.
//!
//! Badge the cartridge with candidate/ready/error/off and show the selected CUE and
//! failure reason on inspection. Preflight fully parses/resolves/imports/cap-checks
//! the disc, resolves regional firmware, validates cartridge decode/options and
//! prepares immutable content identity before publishing a composite session.
//! Progress/cancellation uses host time only, never advances emulation.
//!
//! Automatic discovery is advisory: boot ordinary MD unless preflight succeeds.
//! Malformed/missing/ambiguous/over-cap/BIOS-failed automatic candidates retain plain
//! MD launch and expose the attachment error. An explicit attach/override requests
//! a composite launch: failure reports the error and retains the running session,
//! without silently mounting nothing. An explicit Off ignores discovery. An explicit
//! path may use a different stem. Keep this choice per cartridge, portable relative
//! paths where possible, and revalidate after moves/changes. A standalone CUE does
//! not imply CD-first boot support. No second BIOS page or audio library entries.
//!
//! Desktop and headless share prepared-content construction and transactional
//! state/load/reset. Identity uses disc-content's fail-closed rules (`crates/top-content/src/disc/mod.rs`),
//! including the visible MP3 cross-architecture limitation. Optional MD rewind,
//! run-ahead or debugger capabilities require hybrid coverage or are explicitly
//! unavailable; do not silently advertise an MD-only implementation for `MdCd`.
//!
//!
//! ### Automatic host companion matching (owner decision, 2026-12-09)
//!
//! Automatic MD+ and Mode 1 discovery checks only `rom.with_extension("cue")`,
//! then `rom.with_extension("CUE")`. It never lists the ROM directory, searches
//! subdirectories, or falls back to an unrelated CUE because it is the only one
//! in the folder. The first regular file at those paths wins. Filesystem case
//! rules apply: ordinary macOS/Windows volumes accept case differences; on
//! case-sensitive Linux the stem must have the ROM's exact spelling and the
//! extension must be `.cue` or `.CUE`. Other names use the existing manual
//! **Choose pack…** / disc selection path. Explicitly saved pairings still apply.
//!
//! Discovery does not open ZIP/BIN payloads or import disc tracks. MD+ eligibility
//! reads at most 64 KiB plus one overflow byte from the matching CUE; data tracks
//! are rejected for MD+. Full track validation, hashing and resident import occur
//! only after an actual pack/disc association is selected, never merely because
//! an unrelated CUE/BIN is nearby. This is host selection policy, not hardware
//! behavior; it does not change `MegaSD`'s device-launcher naming convention.
//!
//! # Known unknowns
//!
//! - U-0222 — H-INT vector high word (machine side, `crates/top-core/src/mcd/bios.rs`); catalog identification itself is single-source (No-Intro names/hashes).
//!
//! # References
//!
//! 1. **N** — No-Intro *Sega - Mega Drive - Genesis* set, `[BIOS]` entries, hashed one file at a time in the owner's corpus (SHA-1 below); `single-source` catalog identification. Names and region labels are No-Intro's.
//! 2. **O** — byte observations on those files (hashes and 16-byte model strings only): `$FFFF` at `$70` in every image; model strings listed in section 1.2.
//! 3. **G** — Genesis Plus GX at `2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0`, `core/loadrom.c`, `libretro/libretro.c` (CDX/WonderMega model strings, firmware file names, per-region BRAM names).
//! 4. This repository's launch code at the time of the contract: `apps/top-app/src/{bios.rs,headless.rs,launch.rs}`, `crates/top-libretro/src/ffi.rs` (desktop/headless/libretro entry points named in section 3).
//! 5. Machine identity and core inputs for the resolved BIOS: `crates/top-core/src/mcd/bios.rs`. BRAM contract: `crates/top-core/src/mcd/bram.rs`.
pub mod a2600;
pub mod a8;
pub mod catalogue;
pub mod channelf;
pub mod dc;
pub mod fds;
pub mod gamecom;
pub mod gb;
pub mod gba;
pub mod identity;
pub mod images;
pub mod intv;
pub mod lynx;
pub mod n64;
pub mod neogeo;
pub mod ngcd;
pub mod ngp;
pub mod odyssey2;
pub mod pcfx;
pub mod pippin;
pub mod psx;
pub mod saturn;
pub mod snes;
pub mod tdo;
pub mod tvboy;

use top_cart::a7800::Firmware as A7800Firmware;

use identity::Identity;
use sha1::{Digest, Sha1};
use std::{
    io,
    path::{Path, PathBuf},
};
use top_core::{CdRegion, SegaPacBios};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Slot {
    Tmss,
    Mars68k,
    MarsMaster,
    MarsSlave,
    CdUsa,
    CdEurope,
    CdJapan,
    Svp,
    LynxBoot,
    GbaBios,
    SnesIpl,
    SgbBios,
    Sgb2Bios,
    FdsBios,
    A7800NtscBios,
    A7800PalBios,
    A7800HscRom,
    A5200Stock,
    A5200Open,
    A8XegsOs,
    A8Basic,
    A8XegsGame,
    A8XegsCombined,
    ColecoBios,
    ColecoPalBios,
    /// The ROM inside the Game.com's processor.
    GamecomInternal,
    /// The Game.com's system ROM.
    GamecomSystem,
    /// MC6847 internal character generator, independent of the cartridge.
    TvboyCharacters,
    /// Processor ROM of the Odyssey², the Videopac G7000 and the Brazilian
    /// Odyssey.
    Odyssey2Firmware,
    /// Processor ROM of the Videopac C52.
    C52Firmware,
    /// Processor ROM of the Videopac+ G7400.
    G7400Firmware,
    /// Processor ROM of the Brandt Jopac JO7400.
    JopacFirmware,
    /// Character ROM inside the 8244 or 8245 of every console.
    Odyssey2Characters,
    /// Second character generator of the G7400 and Jopac.
    Ef9341Characters,
    /// ROM inside the speech processor of The Voice.
    VoiceInternal,
    /// Serial speech ROM of The Voice.
    VoiceSpeech,
    /// The Executive of the first Intellivision.
    IntvExec,
    /// The Executive of the Sears model.
    IntvSearsExec,
    /// The Executive of the Intellivision II, with its extension.
    IntvTwoExec,
    /// The graphics ROM, the same in every model.
    IntvGrom,
    /// The resident ROM of the optional Intellivoice SP0256-012.
    IntvSpeech,
    /// The `PlayStation` firmware of Japan.
    PsxJapan,
    /// The `PlayStation` firmware of North America, and of the Asian consoles.
    PsxAmerica,
    /// The `PlayStation` firmware of Europe.
    PsxEurope,
    /// The Channel F firmware chip at address `0000`, in either version.
    ChannelfFirst,
    /// The Channel F firmware chip at address `0400`.
    ChannelfSecond,
    /// The boot ROM of the Nintendo 64 for Japan and North America.
    N64PifNtsc,
    /// The boot ROM of the Nintendo 64 for Europe and Australia.
    N64PifPal,
    /// The boot ROM of the Nintendo 64 for Brazil.
    N64PifMpal,
    /// The 2 MiB boot ROM of the Sega Dreamcast.
    DcBoot,
    /// The Japanese Pyūta Jr. system ROM, also used with an empty slot.
    PyutaJr,
    /// Sega Saturn boot ROM for Japanese consoles.
    SaturnJapan,
    /// Sega Saturn boot ROM shared by North America and Europe.
    SaturnOverseas,
}

impl Slot {
    /// The original key remains the 60 Hz console's slot.
    #[must_use]
    pub const fn for_coleco(video: top_core::coleco::VideoStandard) -> Self {
        use top_core::coleco::VideoStandard;
        match video {
            VideoStandard::Ntsc => Self::ColecoBios,
            VideoStandard::Pal => Self::ColecoPalBios,
        }
    }

    #[must_use]
    pub const fn for_cd(region: top_core::CdRegion) -> Self {
        match region {
            top_core::CdRegion::Japan => Slot::CdJapan,
            top_core::CdRegion::Usa => Slot::CdUsa,
            top_core::CdRegion::Europe => Slot::CdEurope,
        }
    }

    /// Slots for user-installed firmware. The Atari 5200 open BIOS is bundled.
    pub const ALL: &'static [Self] = &[
        Self::Tmss,
        Self::Mars68k,
        Self::MarsMaster,
        Self::MarsSlave,
        Self::CdUsa,
        Self::CdEurope,
        Self::CdJapan,
        Self::Svp,
        Self::LynxBoot,
        Self::GbaBios,
        Self::SnesIpl,
        Self::SgbBios,
        Self::Sgb2Bios,
        Self::FdsBios,
        Self::A7800NtscBios,
        Self::A7800PalBios,
        Self::A7800HscRom,
        Self::A5200Stock,
        Self::A8XegsOs,
        Self::A8Basic,
        Self::A8XegsGame,
        Self::A8XegsCombined,
        Self::ColecoBios,
        Self::ColecoPalBios,
        Self::GamecomInternal,
        Self::GamecomSystem,
        Self::TvboyCharacters,
        Self::Odyssey2Firmware,
        Self::C52Firmware,
        Self::G7400Firmware,
        Self::JopacFirmware,
        Self::Odyssey2Characters,
        Self::Ef9341Characters,
        Self::VoiceInternal,
        Self::VoiceSpeech,
        Self::IntvExec,
        Self::IntvSearsExec,
        Self::IntvTwoExec,
        Self::IntvGrom,
        Self::IntvSpeech,
        Self::PsxJapan,
        Self::PsxAmerica,
        Self::PsxEurope,
        Self::ChannelfFirst,
        Self::ChannelfSecond,
        Self::N64PifNtsc,
        Self::N64PifPal,
        Self::N64PifMpal,
        Self::DcBoot,
        Self::PyutaJr,
        Self::SaturnJapan,
        Self::SaturnOverseas,
    ];

    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Tmss => "tmss",
            Self::Mars68k => "32x_68000",
            Self::MarsMaster => "32x_master",
            Self::MarsSlave => "32x_slave",
            Self::CdUsa => "mega_cd_usa",
            Self::CdEurope => "mega_cd_europe",
            Self::CdJapan => "mega_cd_japan",
            Self::Svp => "svp",
            Self::LynxBoot => "lynx-boot",
            Self::GbaBios => gba::GBA_BIOS_ID,
            Self::SnesIpl => snes::STOCK_IPL_ID,
            Self::SgbBios => snes::SGB1_BIOS_ID,
            Self::Sgb2Bios => snes::SGB2_BIOS_ID,
            Self::FdsBios => fds::FDS_BIOS_ID,
            Self::A7800NtscBios => "a7800-ntsc-bios",
            Self::A7800PalBios => "a7800-pal-bios",
            Self::A7800HscRom => "a7800-hsc-rom",
            Self::A5200Stock => "a5200-stock-bios",
            Self::A5200Open => "a5200-open-bios",
            Self::A8XegsOs => "a8-os-16k",
            Self::A8Basic => "a8-basic",
            Self::A8XegsGame => "a8-xegs-game",
            Self::A8XegsCombined => "a8-xegs-combined",
            Self::ColecoBios => "coleco-bios",
            Self::ColecoPalBios => "coleco-pal-bios",
            Self::GamecomInternal => "gamecom-internal",
            Self::GamecomSystem => "gamecom-system",
            Self::TvboyCharacters => "tvboy-characters",
            Self::Odyssey2Firmware => "odyssey2-firmware",
            Self::C52Firmware => "odyssey2-c52-firmware",
            Self::G7400Firmware => "odyssey2-g7400-firmware",
            Self::JopacFirmware => "odyssey2-jopac-firmware",
            Self::Odyssey2Characters => "odyssey2-characters",
            Self::Ef9341Characters => "odyssey2-ef9341-characters",
            Self::VoiceInternal => "odyssey2-voice-processor",
            Self::VoiceSpeech => "odyssey2-voice-speech",
            Self::IntvExec => "intv-exec",
            Self::IntvSearsExec => "intv-exec-sears",
            Self::IntvTwoExec => "intv-exec-2",
            Self::IntvGrom => "intv-grom",
            Self::IntvSpeech => "intv-speech",
            Self::PsxJapan => "psx-bios-japan",
            Self::PsxAmerica => "psx-bios-usa",
            Self::PsxEurope => "psx-bios-europe",
            Self::ChannelfFirst => "channelf-1",
            Self::ChannelfSecond => "channelf-2",
            Self::N64PifNtsc => "n64-pif-ntsc",
            Self::N64PifPal => "n64-pif-pal",
            Self::N64PifMpal => "n64-pif-mpal",
            Self::DcBoot => "dc-boot",
            Self::PyutaJr => "pyuta-jr",
            Self::SaturnJapan => "saturn-japan",
            Self::SaturnOverseas => "saturn-overseas",
        }
    }

    #[must_use]
    pub const fn size(self) -> u64 {
        match self {
            Self::SnesIpl => snes::STOCK_IPL_LEN,
            Self::SgbBios => snes::SGB1_BIOS_LEN,
            Self::Sgb2Bios => snes::SGB2_BIOS_LEN,
            Self::Mars68k => 256,
            Self::MarsSlave | Self::ChannelfFirst | Self::ChannelfSecond => 1024,
            Self::LynxBoot => lynx::BOOT_ROM_LEN,
            Self::GbaBios => gba::BIOS_LEN,
            Self::Tmss
            | Self::MarsMaster
            | Self::Svp
            | Self::A5200Stock
            | Self::A5200Open
            | Self::IntvGrom
            | Self::IntvSpeech => 2048,
            Self::FdsBios => fds::FDS_BIOS_SIZE,
            Self::A7800NtscBios => A7800Firmware::NtscBios.bytes(),
            Self::A7800PalBios => A7800Firmware::PalBios.bytes(),
            Self::A7800HscRom => A7800Firmware::HighScore.bytes(),
            Self::A8XegsOs => a8::XL_OS_LEN as u64,
            Self::A8Basic => a8::BASIC_LEN as u64,
            Self::A8XegsGame => a8::GAME_LEN as u64,
            Self::A8XegsCombined => a8::COMBINED_LEN as u64,
            Self::GamecomInternal => gamecom::INTERNAL_LEN,
            Self::GamecomSystem => gamecom::SYSTEM_LEN,
            Self::TvboyCharacters => top_core::tvboy::MASK_LEN as u64,
            Self::Odyssey2Firmware
            | Self::C52Firmware
            | Self::G7400Firmware
            | Self::JopacFirmware => odyssey2::FIRMWARE_LEN as u64,
            Self::Odyssey2Characters => odyssey2::CHARACTER_ROM_LEN as u64,
            Self::Ef9341Characters => odyssey2::EF_CHARACTER_ROM_LEN as u64,
            Self::VoiceInternal => odyssey2::VOICE_INTERNAL_LEN as u64,
            Self::VoiceSpeech => odyssey2::VOICE_ROM_LEN as u64,
            Self::ColecoBios | Self::ColecoPalBios | Self::IntvExec | Self::IntvSearsExec => 0x2000,
            Self::IntvTwoExec => 0x2200,
            Self::PsxJapan | Self::PsxAmerica | Self::PsxEurope => psx::LEN,
            Self::N64PifNtsc | Self::N64PifPal | Self::N64PifMpal => n64::BOOT_ROM_LEN,
            Self::DcBoot => dc::LEN,
            Self::SaturnJapan | Self::SaturnOverseas => saturn::LEN,
            Self::PyutaJr => top_core::pyuta::FIRMWARE_LEN as u64,
            Self::CdUsa | Self::CdEurope | Self::CdJapan => 131_072,
        }
    }

    const fn is_a8(self) -> bool {
        matches!(
            self,
            Self::A8XegsOs | Self::A8Basic | Self::A8XegsGame | Self::A8XegsCombined
        )
    }

    /// A firmware chip of the Channel F (ADR-0049).
    const fn is_channelf(self) -> bool {
        matches!(self, Self::ChannelfFirst | Self::ChannelfSecond)
    }

    /// A boot ROM of the Nintendo 64 (ADR-0059).
    const fn is_n64(self) -> bool {
        matches!(self, Self::N64PifNtsc | Self::N64PifPal | Self::N64PifMpal)
    }

    const fn is_saturn(self) -> bool {
        matches!(self, Self::SaturnJapan | Self::SaturnOverseas)
    }

    /// The boot ROM of the Sega Dreamcast (ADR-0060).
    const fn is_dc(self) -> bool {
        matches!(self, Self::DcBoot)
    }

    /// A ROM of the Odyssey² family (ADR-0048).
    #[must_use]
    pub const fn is_odyssey2(self) -> bool {
        matches!(
            self,
            Self::Odyssey2Firmware
                | Self::C52Firmware
                | Self::G7400Firmware
                | Self::JopacFirmware
                | Self::Odyssey2Characters
                | Self::Ef9341Characters
                | Self::VoiceInternal
                | Self::VoiceSpeech
        )
    }

    /// The firmware of a `PlayStation` region (ADR-0053).
    #[must_use]
    pub const fn is_psx(self) -> bool {
        matches!(self, Self::PsxJapan | Self::PsxAmerica | Self::PsxEurope)
    }

    /// Check the size on the opened file and bound the read, including if the
    /// size changes during the read.
    ///
    /// # Errors
    /// Reports an unreadable file, a wrong size or a match for a different slot.
    pub fn read(self, path: &Path) -> io::Result<Vec<u8>> {
        self.read_and_identify(path).map(|(bytes, _)| bytes)
    }

    /// Inspect a file chosen for this slot, without opening it when its
    /// digests are known ([`identity`]). [`Self::read`] verifies what it reads.
    ///
    /// # Errors
    /// Reports an unreadable file, a wrong size or a match for a different slot.
    pub fn inspect(self, path: &Path) -> io::Result<Dump> {
        let identity = images::identify_sized(path, self.size())?;
        let dump = Dump::identify(path.to_owned(), &identity, CATALOG);
        dump.validate_slot(self)?;
        Ok(dump)
    }

    /// [`Self::read`] with what is known of the image.
    ///
    /// # Errors
    /// As [`Self::read`].
    pub fn read_identified(self, path: &Path) -> io::Result<(Vec<u8>, Dump)> {
        self.read_and_identify(path)
    }

    fn read_and_identify(self, path: &Path) -> io::Result<(Vec<u8>, Dump)> {
        let bytes = images::read_exact(images::open(path)?, self.size())?;
        let dump = Dump::identify(path.to_owned(), &Identity::of(&bytes), CATALOG);
        dump.validate_slot(self)?;
        Ok((bytes, dump))
    }
}

/// BIOS model metadata; the emulated board remains Model 1 in M1.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CdClass {
    Model1,
    Model2,
    Cdx,
    WonderMega,
    WonderMega2,
    LaserActive,
}
impl CdClass {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Model1 => "Model 1",
            Self::Model2 => "Model 2",
            Self::Cdx => "CDX / Multi-Mega",
            Self::WonderMega => "WonderMega",
            Self::WonderMega2 => "WonderMega M2 / X'Eye",
            Self::LaserActive => "LaserActive",
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CdSelection {
    Automatic(u8),
    Explicit,
    Refused,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CdRevision {
    pub model: CdClass,
    pub selection: CdSelection,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Known {
    slot: Slot,
    sha1: &'static str,
    revision: &'static str,
    cd: Option<CdRevision>,
}

// Authored M6 C2 firmware doubles (testroms/32xcd/SHA1SUMS).
const C2_CD_SHA1: &str = "c552d45a2cf0dcf85d3ad915a1b961eed9ef3f16";
const C2_MARS: &[Known] = &[
    Known {
        slot: Slot::Mars68k,
        sha1: "d7cb40d0fd468f359136970cd18c1e30340498b2",
        cd: None,
        revision: "Test image (32X CD 68000)",
    },
    Known {
        slot: Slot::MarsMaster,
        sha1: "37d58b1a9ceffc30860c7adb17afb825a6bc25d8",
        cd: None,
        revision: "Test image (32X CD SH-2 master)",
    },
    Known {
        slot: Slot::MarsSlave,
        sha1: "8d5c7aaca635b5b6f5c96da3f690340eddc66321",
        cd: None,
        revision: "Test image (32X CD SH-2 slave)",
    },
];

// Digest and length metadata only. Each row cites its dump catalog.
// Confidence: single-source (catalog identification).
const CATALOG: &[Known] = &[
    // Single-source (MAME), docs/research/pyuta/README.md §6, M6.
    Known {
        slot: Slot::PyutaJr,
        sha1: crate::pyuta::SYSTEM_SHA1,
        revision: "Tomy Pyūta Jr. (Japan)",
        cd: None,
    },
    // Consensus of MAME and openMSX: docs/research/coleco/README.md, firmware.
    Known {
        slot: Slot::ColecoBios,
        sha1: "45bedc4cbdeac66c7df59e9e599195c778d86a92",
        revision: "Original (60 Hz)",
        cd: None,
    },
    // Single-source (MAME): docs/research/coleco/README.md §1.9.
    Known {
        slot: Slot::ColecoPalBios,
        sha1: "160077afb139943725c634d6539898db59f33657",
        revision: "European (50 Hz)",
        cd: None,
    },
    tvboy::MASK,
    Known {
        slot: Slot::A5200Stock,
        sha1: "6ad7a1e8c9fad486fbec9498cb48bf5bc3adc530",
        revision: "C019156",
        cd: None,
    },
    Known {
        slot: Slot::A5200Stock,
        sha1: "1d2a3f00109d75d2d79fecb565775eb95b7d04d5",
        revision: "C019156A",
        cd: None,
    },
    Known {
        slot: Slot::A5200Open,
        sha1: top_core::a5200::OPEN_BIOS_SHA1,
        revision: "TopEmu Atari 5200 monitor",
        cd: None,
    },
    Known {
        slot: Slot::A7800NtscBios,
        sha1: A7800Firmware::NtscBios.sha1(),
        revision: "Atari 7800 NTSC BIOS",
        cd: None,
    },
    Known {
        slot: Slot::A7800PalBios,
        sha1: A7800Firmware::PalBios.sha1(),
        revision: "Atari 7800 PAL BIOS",
        cd: None,
    },
    Known {
        slot: Slot::A7800HscRom,
        sha1: A7800Firmware::HighScore.sha1(),
        revision: "Atari 7800 High Score Cartridge ROM",
        cd: None,
    },
    // No-Intro / TOSEC: https://abdess.github.io/retrobios/systems/sega/#gen_bootmd-2-kb-download
    Known {
        slot: Slot::Tmss,
        sha1: "3f50b76b0529db7f79c396b5e808cc0786ffc311",
        cd: None,
        revision: "World (May 1990)",
    },
    // Authored cold-start regression ROMs, reconstructed by the session tests.
    Known {
        slot: Slot::Mars68k,
        sha1: "9d6d02fe9a987a948cfaf97a218abb5be7460250",
        cd: None,
        revision: "Test image (synthetic 32X 68000)",
    },
    Known {
        slot: Slot::MarsMaster,
        sha1: "bb321d7e5e5f1f03fc9cb79b9541985aad3f4e99",
        cd: None,
        revision: "Test image (synthetic 32X SH-2 master)",
    },
    Known {
        slot: Slot::MarsSlave,
        sha1: "65b08bbe18290692c9bc3956ba51a71e4b7c464c",
        cd: None,
        revision: "Test image (synthetic 32X SH-2 slave)",
    },
    // MAME 0.289 good retail dumps: https://data.spludlow.co.uk/mame/machine/32x
    Known {
        slot: Slot::Mars68k,
        sha1: "dbebd76a448447cb6e524ac3cb0fd19fc065d944",
        cd: None,
        revision: "Retail 68000",
    },
    Known {
        slot: Slot::MarsMaster,
        sha1: "1e5b0b2441a4979b6966d942b20cc76c413b8c5e",
        cd: None,
        revision: "Retail Master SH-2",
    },
    Known {
        slot: Slot::MarsSlave,
        sha1: "4103668c1bbd66c5e24558e73d4f3f92061a109a",
        cd: None,
        revision: "Retail Slave SH-2",
    },
    // `crates/top-content/src/firmware.rs` §1.1, No-Intro; single-source catalog identification.
    Known {
        slot: Slot::CdUsa,
        sha1: "f4f315adcef9b8feb0364c21ab7f0eaf5457f3ed",
        revision: "Sega CD (USA) (Rev B)",
        cd: Some(CdRevision {
            model: CdClass::Model1,
            selection: CdSelection::Automatic(1),
        }),
    },
    Known {
        slot: Slot::CdUsa,
        sha1: "c5c24e6439a148b7f4c7ea269d09b7a23fe25075",
        revision: "Sega CD (USA)",
        cd: Some(CdRevision {
            model: CdClass::Model1,
            selection: CdSelection::Automatic(2),
        }),
    },
    Known {
        slot: Slot::CdUsa,
        sha1: "5adb6c3af218c60868e6b723ec47e36bbdf5e6f0",
        revision: "Sega CD 2 (USA) (Rev A)",
        cd: Some(CdRevision {
            model: CdClass::Model2,
            selection: CdSelection::Automatic(3),
        }),
    },
    Known {
        slot: Slot::CdUsa,
        sha1: "5a8c4b91d3034c1448aac4b5dc9a6484fce51636",
        revision: "Sega CD 2 (USA)",
        cd: Some(CdRevision {
            model: CdClass::Model2,
            selection: CdSelection::Automatic(4),
        }),
    },
    Known {
        slot: Slot::CdUsa,
        sha1: "328a3228c29fba244b9db2055adc1ec4f7a87e6b",
        revision: "Sega CD 2A (USA)",
        cd: Some(CdRevision {
            model: CdClass::Model2,
            selection: CdSelection::Automatic(5),
        }),
    },
    Known {
        slot: Slot::CdUsa,
        sha1: "8af162223bb12fc19b414f126022910372790103",
        revision: "LaserActive (USA) (v1.02)",
        cd: Some(CdRevision {
            model: CdClass::LaserActive,
            selection: CdSelection::Refused,
        }),
    },
    Known {
        slot: Slot::CdUsa,
        sha1: "aa811861f8874775075bd3f53008c8aaf59b07db",
        revision: "LaserActive (USA) (v1.04)",
        cd: Some(CdRevision {
            model: CdClass::LaserActive,
            selection: CdSelection::Refused,
        }),
    },
    Known {
        slot: Slot::CdUsa,
        sha1: "2b125c0545afa089b617f2558e686ea723bdc06e",
        revision: "Sega CDX (USA)",
        cd: Some(CdRevision {
            model: CdClass::Cdx,
            selection: CdSelection::Explicit,
        }),
    },
    Known {
        slot: Slot::CdUsa,
        sha1: "651f14d5a5e0ecb974a60c0f43b1d2006323fb09",
        revision: "X'Eye (USA)",
        cd: Some(CdRevision {
            model: CdClass::WonderMega2,
            selection: CdSelection::Explicit,
        }),
    },
    Known {
        slot: Slot::CdEurope,
        sha1: "f891e0ea651e2232af0c5c4cb46a0cae2ee8f356",
        revision: "Mega-CD (Europe)",
        cd: Some(CdRevision {
            model: CdClass::Model1,
            selection: CdSelection::Automatic(1),
        }),
    },
    Known {
        slot: Slot::CdEurope,
        sha1: "9de4eda59f544db2d5fd7e6514601f7b648d8eb4",
        revision: "Mega-CD 2 (Europe) (v2.11)",
        cd: Some(CdRevision {
            model: CdClass::Model2,
            selection: CdSelection::Automatic(2),
        }),
    },
    Known {
        slot: Slot::CdEurope,
        sha1: "f5f60f03501908962446ee02fc27d98694dd157d",
        revision: "Mega-CD 2 (Europe) (Rev A)",
        cd: Some(CdRevision {
            model: CdClass::Model2,
            selection: CdSelection::Automatic(3),
        }),
    },
    Known {
        slot: Slot::CdEurope,
        sha1: "7063192ae9f6b696c5b81bc8f0a9fe6f0c400e58",
        revision: "Mega-CD 2 (Europe)",
        cd: Some(CdRevision {
            model: CdClass::Model2,
            selection: CdSelection::Automatic(4),
        }),
    },
    Known {
        slot: Slot::CdEurope,
        sha1: "75548ac9aaa6e81224499f9a1403b2b42433f5b7",
        revision: "Multi-Mega (Europe)",
        cd: Some(CdRevision {
            model: CdClass::Cdx,
            selection: CdSelection::Explicit,
        }),
    },
    Known {
        slot: Slot::CdJapan,
        sha1: "4846f448160059a7da0215a5df12ca160f26dd69",
        revision: "Mega-CD (Japan) (Rev E)",
        cd: Some(CdRevision {
            model: CdClass::Model1,
            selection: CdSelection::Automatic(1),
        }),
    },
    Known {
        slot: Slot::CdJapan,
        sha1: "9e1495e62b000e1e1c868c0f3b6982e1abbb8a94",
        revision: "Mega-CD (Japan) (Rev D)",
        cd: Some(CdRevision {
            model: CdClass::Model1,
            selection: CdSelection::Automatic(2),
        }),
    },
    Known {
        slot: Slot::CdJapan,
        sha1: "0d5485e67c3f033c41d677cc9936afd6ad618d5f",
        revision: "Mega-CD (Japan) (Rev C)",
        cd: Some(CdRevision {
            model: CdClass::Model1,
            selection: CdSelection::Automatic(3),
        }),
    },
    Known {
        slot: Slot::CdJapan,
        sha1: "6a40a5cec00c3b49a4fd013505c5580baa733a29",
        revision: "Mega-CD (Japan) (Rev B)",
        cd: Some(CdRevision {
            model: CdClass::Model1,
            selection: CdSelection::Automatic(4),
        }),
    },
    Known {
        slot: Slot::CdJapan,
        sha1: "062e6a912e3683f7f127cbfd6314b44f93c42db7",
        revision: "Mega-CD (Japan) (Rev A)",
        cd: Some(CdRevision {
            model: CdClass::Model1,
            selection: CdSelection::Automatic(5),
        }),
    },
    Known {
        slot: Slot::CdJapan,
        sha1: "230ebfc49dc9e15422089474bcc9fa040f2c57eb",
        revision: "Mega-CD (Japan) (Rev H)",
        cd: Some(CdRevision {
            model: CdClass::Model1,
            selection: CdSelection::Automatic(6),
        }),
    },
    Known {
        slot: Slot::CdJapan,
        sha1: "e4193c6ae44c3cea002707d2a88f1fbcced664de",
        revision: "Mega-CD (Asia) (Ja) (Rev H)",
        cd: Some(CdRevision {
            model: CdClass::Model1,
            selection: CdSelection::Automatic(7),
        }),
    },
    Known {
        slot: Slot::CdJapan,
        sha1: "204758d5a64c24e96e1a9fe6bd82e1878fef7ade",
        revision: "Mega-CD (Japan) (v1.11B)",
        cd: Some(CdRevision {
            model: CdClass::Model1,
            selection: CdSelection::Automatic(8),
        }),
    },
    Known {
        slot: Slot::CdJapan,
        sha1: "d203cfe22c03ae479dd8ca33840cf8d9776eb3ff",
        revision: "Mega-CD 2 (Japan)",
        cd: Some(CdRevision {
            model: CdClass::Model2,
            selection: CdSelection::Automatic(9),
        }),
    },
    Known {
        slot: Slot::CdJapan,
        sha1: "26237b333db4a4c6770297fa5e655ea95840d5d9",
        revision: "LaserActive (Japan) (v1.02)",
        cd: Some(CdRevision {
            model: CdClass::LaserActive,
            selection: CdSelection::Refused,
        }),
    },
    Known {
        slot: Slot::CdJapan,
        sha1: "b3b1d880e288b6dc79eec0ff1b0480c229ec141d",
        revision: "LaserActive (Japan) (v1.05)",
        cd: Some(CdRevision {
            model: CdClass::LaserActive,
            selection: CdSelection::Refused,
        }),
    },
    Known {
        slot: Slot::CdJapan,
        sha1: "f30d109d1c2f7c9feaf38600c65834261db73d1f",
        revision: "Mega-CD (Japan) (Beta)",
        cd: Some(CdRevision {
            model: CdClass::Model1,
            selection: CdSelection::Explicit,
        }),
    },
    Known {
        slot: Slot::CdJapan,
        sha1: "3fc9358072f74bd24e3e297ea11b2bf15a7af891",
        revision: "WonderMega (Japan) (En)",
        cd: Some(CdRevision {
            model: CdClass::WonderMega,
            selection: CdSelection::Explicit,
        }),
    },
    Known {
        slot: Slot::CdJapan,
        sha1: "b3f32e409bd5508c89ed8be33d41a58d791d0e5d",
        revision: "WonderMega M2 (Japan) (En)",
        cd: Some(CdRevision {
            model: CdClass::WonderMega2,
            selection: CdSelection::Explicit,
        }),
    },
    // corpus/firmware/svp-irom.toml and MAME 0.289:
    // https://data.spludlow.co.uk/mame/machine/md_rom_svp
    Known {
        slot: Slot::Svp,
        sha1: "0b951ea9c6094b3c34e4f0b64d031c75c237564f",
        cd: None,
        revision: "Virtua Racing SSP1601",
    },
];

#[derive(Debug)]
pub struct Dump {
    pub path: PathBuf,
    pub size: u64,
    pub sha1: String,
    known: Option<Known>,
    pac: Option<SegaPacBios>,
}

impl Dump {
    /// The dump of a file with these bytes that no catalogue knows.
    #[cfg(test)]
    fn unknown(path: &str, bytes: &[u8]) -> Self {
        Self::identify(path.into(), &Identity::of(bytes), &[])
    }

    fn identify(path: PathBuf, identity: &Identity, catalog: &[Known]) -> Self {
        let size = identity.size;
        let hash = identity.sha1_hex();
        let sha256_hex = (size == snes::STOCK_IPL_LEN
            || size == snes::SGB1_BIOS_LEN
            || size == snes::SGB2_BIOS_LEN)
            .then(|| identity.sha256_hex());
        let known = catalog
            .iter()
            .find(|entry| entry.slot.size() == size && entry.sha1 == hash)
            .copied()
            .or_else(|| lynx::identify(size, &hash))
            .or_else(|| gba::identify(size, &hash))
            .or_else(|| a8::identify(size, &hash))
            .or_else(|| gamecom::identify(size, &hash))
            .or_else(|| odyssey2::identify(size, &hash))
            .or_else(|| intv::identify(size, &hash))
            .or_else(|| psx::identify(size, &hash))
            .or_else(|| channelf::identify(size, &hash))
            .or_else(|| n64::identify(size, &hash))
            .or_else(|| dc::identify(size, &hash))
            .or_else(|| saturn::identify(size, &hash))
            .or_else(|| {
                sha256_hex
                    .as_deref()
                    .and_then(|sha256| snes::identify(size, &hash, sha256))
            })
            .or_else(|| fds::identify(size, identity.sha256));
        let pac = known
            .filter(|row| row.cd.is_some_and(|cd| cd.model == CdClass::LaserActive))
            .and_then(|_| SegaPacBios::identify(identity.sha256));
        Self {
            path,
            size,
            sha1: hash,
            known,
            pac,
        }
    }

    fn validate_slot(&self, slot: Slot) -> io::Result<()> {
        if (slot.is_a8()
            || slot == Slot::TvboyCharacters
            || slot.is_odyssey2()
            || intv::image(slot).is_some()
            || slot.is_psx()
            || slot.is_channelf()
            || slot.is_n64()
            || slot.is_dc()
            || slot.is_saturn()
            || matches!(
                slot,
                Slot::A7800NtscBios
                    | Slot::A7800PalBios
                    | Slot::A7800HscRom
                    | Slot::A5200Stock
                    | Slot::A5200Open
                    | Slot::ColecoBios
                    | Slot::ColecoPalBios
                    | Slot::PyutaJr
                    | Slot::GamecomInternal
                    | Slot::GamecomSystem
            ))
            && self.known.is_none()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("Unverified {} image (SHA-1 {}).", slot.key(), self.sha1),
            ));
        }
        if slot == Slot::LynxBoot && self.known.is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("Unknown Atari Lynx boot ROM SHA-1 {}.", self.sha1),
            ));
        }
        if slot == Slot::GbaBios && self.known.is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("Unknown Game Boy Advance BIOS SHA-1 {}.", self.sha1),
            ));
        }
        if slot == Slot::SnesIpl && self.known.is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "Unverified SNES S-SMP IPL ROM (SHA-1 {}). Expected the 64-byte Sony S-SMP IPL dump (SHA-256 {}).",
                    self.sha1,
                    snes::STOCK_IPL_SHA256
                ),
            ));
        }
        if slot == Slot::SgbBios && self.known.is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "Unverified Super Game Boy (SGB) SNES program BIOS (SHA-1 {}). Expected a verified 262,144-byte SGB1 program ROM (v1.0, v1.1, or v1.2).",
                    self.sha1,
                ),
            ));
        }
        if slot == Slot::Sgb2Bios && self.known.is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "Unverified Super Game Boy 2 (SGB2) SNES program BIOS (SHA-1 {}). Expected the verified 524,288-byte SGB2 program ROM (v1.0).",
                    self.sha1,
                ),
            ));
        }
        if slot == Slot::FdsBios && self.known.is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "Unverified Famicom Disk System BIOS ROM (SHA-1 {}). Expected the verified 8,192-byte RP2C33A-01A BIOS dump.",
                    self.sha1,
                ),
            ));
        }
        if let Some(known) = self.known.filter(|known| known.slot != slot) {
            return Err(io::Error::other(format!(
                "{} is verified for {}, but {} is selected.",
                known.revision,
                known.slot.key(),
                slot.key()
            )));
        }
        Ok(())
    }

    /// # Errors
    /// Refuses Sega PAC firmware in the ordinary Mega CD profile.
    pub fn check_cd_supported(&self) -> io::Result<()> {
        if self
            .cd_revision()
            .is_some_and(|cd| cd.selection == CdSelection::Refused)
        {
            return Err(io::Error::other(
                "The LaserActive BIOS requires the Sega PAC profile. Choose another BIOS for Mega CD.",
            ));
        }
        Ok(())
    }

    /// Where a list of Mega CD images for one region puts this one: the
    /// automatic rule's order, then the images it never picks, then the
    /// unverified ones.
    #[must_use]
    pub fn cd_order(&self) -> (u8, u8) {
        match self.cd_revision().map(|cd| cd.selection) {
            Some(CdSelection::Automatic(rank)) => (0, rank),
            Some(_) => (1, 0),
            None => (2, 0),
        }
    }

    #[must_use]
    pub fn cd_revision(&self) -> Option<CdRevision> {
        self.known.and_then(|entry| entry.cd)
    }

    #[must_use]
    pub fn revision(&self) -> Option<&'static str> {
        self.known.map(|entry| entry.revision)
    }
}

#[derive(Debug, Default)]
pub struct Folder {
    dumps: Vec<Dump>,
}

impl Folder {
    /// Scan the folder and the ZIP archives in it ([`images::visit`]).
    /// Unreadable files are skipped, as are subfolders and images of sizes
    /// that no slot accepts. Loose files come first. An archive member counts
    /// only when the catalog knows it and no earlier image has its content: a
    /// matching size alone says nothing about one file of a large set.
    ///
    /// # Errors
    /// Reports failure to open the folder.
    pub fn scan(path: &Path) -> io::Result<Self> {
        Self::scan_with(path, Slot::ALL, CATALOG)
    }

    /// [`Self::scan`] for a launch that needs an image in each of `slots`.
    /// Files of the other sizes are not read, and cloud-only files are read
    /// only when the others do not fill every slot.
    ///
    /// # Errors
    /// Reports failure to open the folder.
    pub fn scan_for(path: &Path, slots: &[Slot]) -> io::Result<Self> {
        Self::scan_until(path, slots, |folder| {
            slots.iter().all(|&slot| folder.detected(slot).is_some())
        })
    }

    /// [`Self::scan_for`] with another answer to when no cloud-only file is
    /// needed.
    ///
    /// # Errors
    /// Reports failure to open the folder.
    pub fn scan_until(
        path: &Path,
        slots: &[Slot],
        is_enough: impl Fn(&Self) -> bool,
    ) -> io::Result<Self> {
        identity::local_first(
            || Self::scan_with(path, slots, CATALOG),
            |found| found.as_ref().ok().is_none_or(&is_enough),
        )
    }

    fn scan_with(path: &Path, slots: &[Slot], catalog: &[Known]) -> io::Result<Self> {
        let mut dumps: Vec<Dump> = Vec::new();
        images::visit(
            path,
            |size| slots.iter().any(|slot| slot.size() == size),
            |image| {
                let dump = Dump::identify(image.path.to_owned(), &image.identity, catalog);
                if !image.archived
                    || (dump.known.is_some() && dumps.iter().all(|other| other.sha1 != dump.sha1))
                {
                    dumps.push(dump);
                }
            },
        )?;
        Ok(Self { dumps })
    }

    /// Unknown size matches are candidates for slots that accept unverified dumps.
    /// Verified images are only considered for the slot they identify.
    pub fn candidates(&self, slot: Slot) -> impl Iterator<Item = &Dump> {
        self.dumps.iter().filter(move |dump| {
            dump.size == slot.size()
                && dump.known.map_or(
                    !slot.is_a8()
                        && slot != Slot::TvboyCharacters
                        && !slot.is_odyssey2()
                        && intv::image(slot).is_none()
                        && !slot.is_psx()
                        && !slot.is_channelf()
                        && !slot.is_n64()
                        && !slot.is_dc()
                        && !slot.is_saturn()
                        && !matches!(
                            slot,
                            Slot::LynxBoot
                                | Slot::GbaBios
                                | Slot::SnesIpl
                                | Slot::SgbBios
                                | Slot::Sgb2Bios
                                | Slot::FdsBios
                                | Slot::A7800NtscBios
                                | Slot::A7800PalBios
                                | Slot::A7800HscRom
                                | Slot::A5200Stock
                                | Slot::A5200Open
                                | Slot::ColecoBios
                                | Slot::ColecoPalBios
                                | Slot::PyutaJr
                                | Slot::GamecomInternal
                                | Slot::GamecomSystem
                        ),
                    |known| {
                        known.slot == slot
                            && known
                                .cd
                                .is_none_or(|cd| cd.selection != CdSelection::Refused)
                    },
                )
        })
    }

    #[must_use]
    pub fn detected(&self, slot: Slot) -> Option<&Dump> {
        if let Some(known) = self
            .dumps
            .iter()
            .filter(|dump| {
                dump.known.is_some_and(|known| {
                    known.slot == slot
                        && known
                            .cd
                            .is_none_or(|cd| matches!(cd.selection, CdSelection::Automatic(_)))
                })
            })
            .min_by_key(|dump| match dump.cd_revision().map(|cd| cd.selection) {
                Some(CdSelection::Automatic(rank)) => rank,
                _ if slot.is_saturn() => saturn::rank(slot, &dump.sha1).unwrap_or(u8::MAX),
                _ => psx::known_rank(&dump.sha1)
                    .unwrap_or_else(|| snes::sgb_program_rank(&dump.sha1)),
            })
        {
            return Some(known);
        }
        let mut candidates = self.candidates(slot);
        let first = candidates.next()?;
        // The Odyssey² and Channel F slots never take an unverified image, so
        // they do not compete for one.
        let unique_size = Slot::ALL
            .iter()
            .filter(|other| {
                other.size() == slot.size() && !other.is_odyssey2() && !other.is_channelf()
            })
            .count()
            == 1;
        (unique_size && candidates.next().is_none()).then_some(first)
    }

    /// Exact, region-matched Sega PAC firmware choices, including alternate revisions.
    pub fn sega_pac_candidates(&self, region: CdRegion) -> impl Iterator<Item = &Dump> {
        self.dumps
            .iter()
            .filter(move |dump| dump.pac.is_some_and(|pac| pac.region() == region))
    }

    /// The preferred regional BIOS, or the alternate if it is the only one available.
    #[must_use]
    pub fn detected_sega_pac(&self, region: CdRegion) -> Option<&Dump> {
        self.sega_pac_candidates(region)
            .min_by_key(|dump| !dump.pac.is_some_and(SegaPacBios::preferred))
    }

    /// An explicit choice wins, even if its file is currently unavailable.
    /// Only SVP can fall back to a file beside the cartridge.
    #[must_use]
    pub fn resolve(
        &self,
        slot: Slot,
        override_path: Option<&Path>,
        cartridge: Option<&Path>,
    ) -> Option<PathBuf> {
        override_path
            .map(Path::to_owned)
            .or_else(|| self.detected(slot).map(|dump| dump.path.clone()))
            .or_else(|| {
                cartridge
                    .filter(|_| slot == Slot::Svp)
                    .map(|cart| cart.with_file_name("svp.bin"))
                    .filter(|path| path.exists())
            })
    }
}

/// Read and validate a 128 KiB Mega CD BIOS for `region`, binding its
/// catalog status: a catalog-known image for another slot is refused by
/// [`Slot::read_and_identify`]; an unknown-hash, size-valid image stays a
/// `Candidate` under the explicit regional profile (`crates/top-core/src/mcd/mod.rs`).
///
/// # Errors
/// Reports an unreadable file, a wrong size, a verified image for a
/// different slot, or an invalid core BIOS identity.
pub fn cd_bios(path: &Path, region: top_core::CdRegion) -> io::Result<(top_core::CdBios, Dump)> {
    cd_bios_with_catalog(path, region, CATALOG)
}

fn cd_bios_with_catalog(
    path: &Path,
    region: top_core::CdRegion,
    catalog: &[Known],
) -> io::Result<(top_core::CdBios, Dump)> {
    let (bytes, dump) = read_cd_image(path, catalog)?;
    dump.validate_slot(Slot::for_cd(region))?;
    dump.check_cd_supported()?;
    make_cd_bios(bytes, region, &dump).map(|bios| (bios, dump))
}

/// The BIOS of a Mega CD or of a Sega PAC in an image that the caller already
/// chose, with the status of the catalog. The machine still refuses an image
/// that its board does not run.
///
/// # Errors
/// Refuses an image of another size.
pub fn cd_bios_image(bytes: Vec<u8>, region: CdRegion) -> io::Result<top_core::CdBios> {
    let dump = Dump::identify(PathBuf::new(), &Identity::of(&bytes), CATALOG);
    make_cd_bios(bytes, region, &dump)
}

fn read_cd_image(path: &Path, catalog: &[Known]) -> io::Result<(Vec<u8>, Dump)> {
    let bytes = images::read_exact(images::open(path)?, top_core::CD_BIOS_LEN as u64)?;
    let dump = Dump::identify(path.to_owned(), &Identity::of(&bytes), catalog);
    Ok((bytes, dump))
}

fn make_cd_bios(bytes: Vec<u8>, region: CdRegion, dump: &Dump) -> io::Result<top_core::CdBios> {
    let status = if dump.revision().is_some() {
        top_core::CdBiosStatus::Verified
    } else {
        top_core::CdBiosStatus::Candidate
    };
    top_core::CdBios::new(
        bytes.into_boxed_slice(),
        region,
        top_core::CdModel::Model1,
        status,
    )
    .map_err(|error| io::Error::other(format!("CD BIOS rejected: {error:?}")))
}

/// Read a verified Sega PAC BIOS for the given NTSC region.
///
/// # Errors
/// Refuses unreadable files, unknown or mismatched firmware, and PAL slots.
pub fn sega_pac_bios(path: &Path, region: CdRegion) -> io::Result<(top_core::CdBios, Dump)> {
    let (bytes, dump) = read_cd_image(path, CATALOG)?;
    check_sega_pac(&dump, region)?;
    let bios = top_core::CdBios::new(
        bytes.into_boxed_slice(),
        region,
        top_core::CdModel::Model1,
        top_core::CdBiosStatus::Verified,
    )
    .map_err(|error| io::Error::other(format!("Sega PAC BIOS rejected: {error:?}")))?;
    Ok((bios, dump))
}

/// [`sega_pac_bios`] for a list: what the image is, without reading a file
/// that is known.
///
/// # Errors
/// As [`sega_pac_bios`].
pub fn inspect_sega_pac_bios(path: &Path, region: CdRegion) -> io::Result<Dump> {
    let identity = images::identify_sized(path, top_core::CD_BIOS_LEN as u64)?;
    let dump = Dump::identify(path.to_owned(), &identity, CATALOG);
    check_sega_pac(&dump, region)?;
    Ok(dump)
}

fn check_sega_pac(dump: &Dump, region: CdRegion) -> io::Result<()> {
    let pac = dump.pac.ok_or_else(|| {
        io::Error::other(format!("Unrecognized Sega PAC BIOS (SHA-1 {}).", dump.sha1))
    })?;
    if pac.region() != region {
        let label = |region| match region {
            CdRegion::Japan => "Japan",
            CdRegion::Usa => "USA",
            CdRegion::Europe => "Europe",
        };
        return Err(io::Error::other(format!(
            "This is the {} Sega PAC BIOS. The selected region is {}.",
            label(pac.region()),
            label(region)
        )));
    }
    Ok(())
}

fn read_mars_image<const N: usize>(
    slot: Slot,
    label: &str,
    path: Option<&Path>,
    fixture: bool,
) -> io::Result<Box<[u8; N]>> {
    let path = path
        .ok_or_else(|| io::Error::other(format!("Choose the {label} BIOS in Settings → BIOS.")))?;
    let (bytes, dump) = slot
        .read_and_identify(path)
        .map_err(|error| io::Error::other(format!("{label} BIOS ({}): {error}", path.display())))?;
    let authored = fixture
        && C2_MARS
            .iter()
            .any(|image| image.slot == slot && image.sha1 == dump.sha1);
    if dump.revision().is_none() && !authored {
        return Err(io::Error::other(format!(
            "Unrecognized {label} BIOS SHA-1 {:x} ({}).",
            Sha1::digest(&bytes),
            path.display()
        )));
    }
    bytes
        .into_boxed_slice()
        .try_into()
        .map_err(|_| io::Error::other("Invalid adapter BIOS size"))
}

/// Read and identify the three distinct adapter ROMs before creating the machine.
/// # Errors
/// Names the missing slot, unreadable file or unidentified image.
pub fn mars_bios(paths: &[Option<PathBuf>; 3]) -> io::Result<top_core::S32xFirmware> {
    read_mars_set(paths, false).map_err(|(_, error)| error)
}

fn read_mars_set(
    paths: &[Option<PathBuf>; 3],
    fixture: bool,
) -> Result<top_core::S32xFirmware, (Slot, io::Error)> {
    Ok(top_core::S32xFirmware {
        overlay: read_mars_image(Slot::Mars68k, "32X 68000 (M)", paths[0].as_deref(), fixture)
            .map_err(|e| (Slot::Mars68k, e))?,
        master: read_mars_image(
            Slot::MarsMaster,
            "32X SH-2 master",
            paths[1].as_deref(),
            fixture,
        )
        .map_err(|e| (Slot::MarsMaster, e))?,
        slave: read_mars_image(
            Slot::MarsSlave,
            "32X SH-2 slave",
            paths[2].as_deref(),
            fixture,
        )
        .map_err(|e| (Slot::MarsSlave, e))?,
    })
}

/// Firmware preflight is independent of the title's advertised territories.
#[derive(Debug)]
pub enum S32xCdFirmwareError {
    Missing(Slot),
    InvalidDump {
        slot: Slot,
        source: io::Error,
    },
    UnsupportedBoard,
    RegionMismatch {
        expected: CdRegion,
        actual: CdRegion,
    },
}

impl Folder {
    /// Resolve each role once, retaining explicit choices and catalog auto ranks.
    /// A valid set does not establish that the disc will boot (crates/top-core/src/x32cd/mod.rs note 9).
    ///
    /// # Errors
    /// Identifies missing or invalid slots, incompatible boards and wrong regions.
    pub fn x32cd_firmware(
        &self,
        board: top_core::Board,
        override_path: impl Fn(Slot) -> Option<PathBuf>,
    ) -> Result<top_core::S32xCdFirmware, S32xCdFirmwareError> {
        self.x32cd_firmware_with_metadata(board, override_path)
            .map(|(firmware, _)| firmware)
    }

    /// Resolve the firmware and return the CD catalog entry for launch status.
    ///
    /// # Errors
    /// Identifies missing or invalid slots, incompatible boards and wrong regions.
    pub fn x32cd_firmware_with_metadata(
        &self,
        board: top_core::Board,
        override_path: impl Fn(Slot) -> Option<PathBuf>,
    ) -> Result<(top_core::S32xCdFirmware, Dump), S32xCdFirmwareError> {
        self.load_x32cd_firmware(board, override_path, false)
    }

    /// Resolve 32X CD firmware for a runner or test that opts into the authored C2 doubles.
    ///
    /// # Errors
    /// Identifies missing or invalid slots, incompatible boards and wrong regions.
    pub fn x32cd_firmware_with_c2_doubles(
        &self,
        board: top_core::Board,
        override_path: impl Fn(Slot) -> Option<PathBuf>,
    ) -> Result<top_core::S32xCdFirmware, S32xCdFirmwareError> {
        self.load_x32cd_firmware(board, override_path, true)
            .map(|(firmware, _)| firmware)
    }

    fn load_x32cd_firmware(
        &self,
        board: top_core::Board,
        override_path: impl Fn(Slot) -> Option<PathBuf>,
        allow_c2: bool,
    ) -> Result<(top_core::S32xCdFirmware, Dump), S32xCdFirmwareError> {
        use S32xCdFirmwareError::{InvalidDump, Missing, UnsupportedBoard};
        let region = top_core::cd_region_from_board(board).ok_or(UnsupportedBoard)?;
        let resolve = |slot| {
            self.resolve(slot, override_path(slot).as_deref(), None)
                .ok_or(Missing(slot))
        };
        let slot = Slot::for_cd(region);
        let path = resolve(slot)?;
        let (bytes, dump) =
            read_cd_image(&path, CATALOG).map_err(|source| InvalidDump { slot, source })?;
        check_x32cd_cd(&dump, region, allow_c2)?;
        let cd =
            make_cd_bios(bytes, region, &dump).map_err(|source| InvalidDump { slot, source })?;
        let paths = [
            Some(resolve(Slot::Mars68k)?),
            Some(resolve(Slot::MarsMaster)?),
            Some(resolve(Slot::MarsSlave)?),
        ];
        let adapter = read_mars_set(&paths, allow_c2)
            .map_err(|(slot, source)| InvalidDump { slot, source })?;
        Ok((top_core::S32xCdFirmware { cd, adapter }, dump))
    }
}

fn check_x32cd_cd(
    dump: &Dump,
    expected: CdRegion,
    allow_c2: bool,
) -> Result<(), S32xCdFirmwareError> {
    if !allow_c2 && dump.sha1 == C2_CD_SHA1 {
        return Err(S32xCdFirmwareError::InvalidDump {
            slot: Slot::for_cd(expected),
            source: io::Error::other("This Mega CD BIOS is a 32X CD test image."),
        });
    }
    dump.check_cd_supported()
        .map_err(|source| S32xCdFirmwareError::InvalidDump {
            slot: Slot::for_cd(expected),
            source,
        })?;
    if let Some(known) = dump.known
        && let Some(actual) = [CdRegion::Japan, CdRegion::Usa, CdRegion::Europe]
            .into_iter()
            .find(|&r| Slot::for_cd(r) == known.slot)
        && actual != expected
    {
        return Err(S32xCdFirmwareError::RegionMismatch { expected, actual });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn pyuta_discovery_binds_the_catalogue_to_size_and_digest_not_filename() {
        let slot = Slot::PyutaJr;
        let known = CATALOG.iter().find(|row| row.slot == slot).unwrap();
        assert_eq!(known.sha1, crate::pyuta::SYSTEM_SHA1);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("unrelated.dat");
        let bytes = vec![0x36; top_core::pyuta::FIRMWARE_LEN];
        fs::write(&path, &bytes).unwrap();
        let digest = format!("{:x}", Sha1::digest(&bytes));
        let fixture = Known {
            sha1: Box::leak(digest.into_boxed_str()),
            ..*known
        };
        let folder = Folder::scan_with(dir.path(), Slot::ALL, &[fixture]).unwrap();
        let selected = folder.detected(slot).unwrap();
        assert_eq!(selected.path, path);
        selected.validate_slot(slot).unwrap();
        assert!(folder.detected(Slot::GbaBios).is_none());
        assert!(Folder::scan(dir.path()).unwrap().detected(slot).is_none());
    }

    #[test]
    fn l1_catalog_matches_all_28_spec_rows() {
        let spec = include_str!("../../../docs/specs/mcd/bios-catalog-launch.md");
        let entries: Vec<_> = CATALOG.iter().filter(|entry| entry.cd.is_some()).collect();
        assert_eq!(entries.len(), 28);
        let distinct: std::collections::BTreeSet<_> =
            entries.iter().map(|entry| entry.sha1).collect();
        assert_eq!(distinct.len(), 28);
        for entry in entries {
            let row = spec.lines().find(|line| line.contains(entry.sha1)).unwrap();
            let columns: Vec<_> = row.split('|').map(str::trim).collect();
            assert_eq!(entry.revision, columns[1]);
            assert_eq!(
                entry.slot,
                match columns[2] {
                    "USA" => Slot::CdUsa,
                    "Europe" => Slot::CdEurope,
                    "Japan" => Slot::CdJapan,
                    _ => panic!("slot"),
                }
            );
            let cd = entry.cd.unwrap();
            assert_eq!(cd.model.label(), columns[3]);
            assert_eq!(
                match cd.selection {
                    CdSelection::Automatic(rank) => format!("auto #{rank}"),
                    CdSelection::Explicit => "explicit choice only".into(),
                    CdSelection::Refused => "refused".into(),
                },
                columns[4]
            );
            for slot in [Slot::CdUsa, Slot::CdJapan, Slot::CdEurope] {
                let dump = Dump {
                    path: "synthetic".into(),
                    size: slot.size(),
                    sha1: entry.sha1.into(),
                    known: Some(*entry),
                    pac: None,
                };
                assert_eq!(dump.validate_slot(slot).is_ok(), slot == entry.slot);
            }
        }
    }

    fn forged(name: &str, selection: CdSelection, slot: Slot) -> Dump {
        let mut dump = Dump::identify(name.into(), &Identity::of(&vec![0; 131_072]), &[]);
        dump.known = Some(Known {
            slot,
            sha1: "67dfd19f3eb3649d6f3f6631e44d0bd36b8d8d19",
            revision: "Synthetic",
            cd: Some(CdRevision {
                model: if selection == CdSelection::Refused {
                    CdClass::LaserActive
                } else {
                    CdClass::Model1
                },
                selection,
            }),
        });
        dump
    }

    #[test]
    fn sega_pac_selection_is_region_specific_and_prefers_the_owner_defaults() {
        let folder = Folder {
            dumps: [
                ("us-1.02", SegaPacBios::Usa102),
                ("jp-1.05", SegaPacBios::Japan105),
                ("us-1.04", SegaPacBios::Usa104),
                ("jp-1.02", SegaPacBios::Japan102),
            ]
            .into_iter()
            .map(|(name, row)| {
                let mut dump = forged(name, CdSelection::Refused, Slot::for_cd(row.region()));
                dump.pac = Some(row);
                dump
            })
            .collect(),
        };
        for row in [SegaPacBios::Usa104, SegaPacBios::Japan102] {
            let region = row.region();
            assert_eq!(folder.sega_pac_candidates(region).count(), 2);
            assert_eq!(folder.detected_sega_pac(region).unwrap().pac, Some(row));
            assert!(folder.detected(Slot::for_cd(region)).is_none());
        }
        assert!(folder.detected_sega_pac(CdRegion::Europe).is_none());
        let only_alternate = Folder {
            dumps: folder.dumps.into_iter().take(1).collect(),
        };
        assert_eq!(
            only_alternate.detected_sega_pac(CdRegion::Usa).unwrap().pac,
            Some(SegaPacBios::Usa102)
        );
    }

    #[test]
    #[allow(clippy::too_many_lines)] // Synthetic catalog rows and ranked-selection discriminators.
    fn l2_automatic_selection_uses_region_and_rank_only() {
        let dir = std::env::temp_dir().join(format!("top-cd-selection-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let scratch = Scratch(dir);
        let catalog = [
            Known {
                slot: Slot::CdUsa,
                sha1: "67dfd19f3eb3649d6f3f6631e44d0bd36b8d8d19",
                revision: "a-rank-3",
                cd: Some(CdRevision {
                    model: CdClass::Model2,
                    selection: CdSelection::Automatic(3),
                }),
            },
            Known {
                slot: Slot::CdUsa,
                sha1: "2fc7018c641b699707c9bc5ec21ebb79d08a40ea",
                revision: "b-cdx",
                cd: Some(CdRevision {
                    model: CdClass::Cdx,
                    selection: CdSelection::Explicit,
                }),
            },
            Known {
                slot: Slot::CdUsa,
                sha1: "8938d9576b43d50f82ae868c71917923d0ba0892",
                revision: "c-refused",
                cd: Some(CdRevision {
                    model: CdClass::LaserActive,
                    selection: CdSelection::Refused,
                }),
            },
            Known {
                slot: Slot::CdJapan,
                sha1: "9156fa1e81f4bc076482aacefcd7e3c7afc5ddba",
                revision: "d-other-region",
                cd: Some(CdRevision {
                    model: CdClass::Model1,
                    selection: CdSelection::Automatic(1),
                }),
            },
            Known {
                slot: Slot::CdUsa,
                sha1: "509084be083913cbc7ecc0a710035f9f05ca9338",
                revision: "e-rank-1",
                cd: Some(CdRevision {
                    model: CdClass::Model1,
                    selection: CdSelection::Automatic(1),
                }),
            },
            Known {
                slot: Slot::CdJapan,
                sha1: "2a78cdb1664f1315ff7a647c44210e379ec36318",
                revision: "f-beta",
                cd: Some(CdRevision {
                    model: CdClass::Model1,
                    selection: CdSelection::Explicit,
                }),
            },
            Known {
                slot: Slot::CdUsa,
                sha1: "fff3124f8be6897fafc6097da575739ad8841ef5",
                revision: "g-xeye",
                cd: Some(CdRevision {
                    model: CdClass::WonderMega2,
                    selection: CdSelection::Explicit,
                }),
            },
        ];
        for (byte, entry) in catalog.iter().enumerate() {
            fs::write(
                scratch.0.join(entry.revision),
                vec![u8::try_from(byte).unwrap(); 131_072],
            )
            .unwrap();
        }
        fs::write(scratch.0.join("unknown"), vec![0xff; 131_072]).unwrap();
        let scan = || Folder::scan_with(&scratch.0, Slot::ALL, &catalog).unwrap();
        assert_eq!(
            scan().detected(Slot::CdJapan).unwrap().path,
            scratch.0.join("d-other-region")
        );
        assert_eq!(
            scan().detected(Slot::CdUsa).unwrap().path,
            scratch.0.join("e-rank-1")
        );
        let folder = scan();
        let mut listed: Vec<_> = folder.candidates(Slot::CdUsa).collect();
        listed.sort_by_key(|dump| dump.cd_order());
        assert_eq!(
            listed
                .iter()
                .map(|dump| dump.path.file_name().unwrap().to_str().unwrap())
                .collect::<Vec<_>>(),
            ["e-rank-1", "a-rank-3", "b-cdx", "g-xeye", "unknown"]
        );
        fs::remove_file(scratch.0.join("e-rank-1")).unwrap();
        assert_eq!(
            scan().detected(Slot::CdUsa).unwrap().path,
            scratch.0.join("a-rank-3")
        );
        fs::remove_file(scratch.0.join("a-rank-3")).unwrap();
        fs::remove_file(scratch.0.join("d-other-region")).unwrap();
        let folder = scan();
        assert!(folder.detected(Slot::CdUsa).is_none());
        assert!(folder.detected(Slot::CdJapan).is_none());
        assert!(folder.resolve(Slot::CdUsa, None, None).is_none());
        let choices: Vec<_> = folder
            .candidates(Slot::CdUsa)
            .map(|dump| dump.path.file_name().unwrap().to_str().unwrap())
            .collect();
        assert_eq!(choices, ["b-cdx", "g-xeye", "unknown"]);
        assert_eq!(
            folder.resolve(Slot::CdUsa, Some(Path::new("chosen")), None),
            Some("chosen".into())
        );
    }

    #[test]
    fn archives_supply_catalogued_images_and_loose_files_win() {
        use std::io::Write as _;
        use zip::{ZipWriter, write::SimpleFileOptions};

        let dir = tempfile::tempdir().unwrap();
        let known = vec![1_u8; 131_072];
        let sha1: &'static str = Box::leak(format!("{:x}", Sha1::digest(&known)).into_boxed_str());
        let catalog = [Known {
            slot: Slot::CdUsa,
            sha1,
            revision: "known",
            cd: Some(CdRevision {
                model: CdClass::Model1,
                selection: CdSelection::Automatic(1),
            }),
        }];
        let archive = dir.path().join("a set.zip");
        let mut zip = ZipWriter::new(fs::File::create(&archive).unwrap());
        for (name, bytes) in [("unknown.bin", &vec![2; 131_072]), ("any name", &known)] {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();

        let folder = Folder::scan_with(dir.path(), Slot::ALL, &catalog).unwrap();
        let slot = catalog[0].slot;
        let member = archive.join("any name");
        assert_eq!(folder.detected(slot).unwrap().path, member);
        // The unknown member is not offered as a candidate.
        assert_eq!(folder.candidates(slot).count(), 1);
        assert_eq!(slot.read(&member).unwrap(), known);

        let loose = dir.path().join("z loose.bin");
        fs::write(&loose, &known).unwrap();
        let folder = Folder::scan_with(dir.path(), Slot::ALL, &catalog).unwrap();
        assert_eq!(folder.detected(slot).unwrap().path, loose);
        assert_eq!(folder.candidates(slot).count(), 1);
    }

    #[test]
    fn l3_laseractive_preflight_refuses_explicit_choice() {
        let dump = forged("laseractive", CdSelection::Refused, Slot::CdUsa);
        assert_eq!(
            dump.check_cd_supported().unwrap_err().to_string(),
            "The LaserActive BIOS requires the Sega PAC profile. Choose another BIOS for Mega CD."
        );
        let dir = std::env::temp_dir().join(format!("top-laseractive-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let scratch = Scratch(dir);
        let path = scratch.0.join("stand-in.bin");
        fs::write(&path, vec![0; 131_072]).unwrap();
        let catalog = [dump.known.unwrap()];
        let refused = cd_bios_with_catalog(&path, top_core::CdRegion::Usa, &catalog).unwrap_err();
        assert_eq!(
            refused.to_string(),
            dump.check_cd_supported().unwrap_err().to_string()
        );
        forged("cdx", CdSelection::Explicit, Slot::CdUsa)
            .check_cd_supported()
            .unwrap();
    }

    #[test]
    fn x32cd_resolves_all_four_roles_and_never_substitutes_a_bad_override() {
        use S32xCdFirmwareError::{InvalidDump, Missing, UnsupportedBoard};
        let scratch =
            Scratch(std::env::temp_dir().join(format!("top-x32cd-fw-{}", std::process::id())));
        fs::create_dir(&scratch.0).unwrap();
        let board = top_core::Board::EARLY_NTSC;
        let mut overlay = [0; 256];
        overlay[0x70..0x74].copy_from_slice(&[0, 0xff, 0, 0]);
        // Authored vectors and sleep loop from the session test catalog.
        let mut master = [0; 2048];
        master[..14].copy_from_slice(&[0, 0, 0, 8, 6, 3, 0xf0, 0, 0, 0x1b, 0xaf, 0xfd, 0, 9]);
        let cd = vec![0; top_core::CD_BIOS_LEN];
        let files = [
            (Slot::CdUsa, cd.as_slice()),
            (Slot::Mars68k, &overlay[..]),
            (Slot::MarsMaster, &master[..]),
            (Slot::MarsSlave, &master[..1024]),
        ];
        let dir = &scratch.0;
        let path = |slot: Slot| dir.join(slot.key());
        let load = || {
            Folder::scan(dir).unwrap().x32cd_firmware(board, |slot| {
                (slot == Slot::CdUsa && path(slot).exists()).then(|| path(slot))
            })
        };
        for (slot, bytes) in files {
            assert!(matches!(load(), Err(Missing(role)) if role == slot));
            fs::write(path(slot), bytes).unwrap();
        }
        let set = load().unwrap();
        assert_eq!(set.cd.identity().region, CdRegion::Usa);
        assert_eq!(set.cd.identity().status, top_core::CdBiosStatus::Candidate);
        assert_eq!(set.disc_acceptance(), top_core::DiscAcceptance::Unverified);
        let folder = Folder::scan(dir).unwrap();
        for (slot, _) in files {
            let result = folder.x32cd_firmware(board, |role| {
                if role == slot {
                    Some(path(if slot == Slot::Mars68k {
                        Slot::MarsSlave
                    } else {
                        Slot::Mars68k
                    }))
                } else {
                    (role == Slot::CdUsa).then(|| path(role))
                }
            });
            assert!(matches!(result, Err(InvalidDump { slot: bad, .. }) if bad == slot));
        }
        fs::write(path(Slot::MarsMaster), [0xa5; 2048]).unwrap();
        assert!(matches!(
            folder.x32cd_firmware(board, |slot| Some(path(slot))),
            Err(InvalidDump {
                slot: Slot::MarsMaster,
                ..
            })
        ));
        let domestic_pal = top_core::Board {
            pal: true,
            overseas: false,
            ..board
        };
        assert!(matches!(
            folder.x32cd_firmware(domestic_pal, |_| None),
            Err(UnsupportedBoard)
        ));
    }

    #[test]
    fn x32cd_distinguishes_wrong_region_from_refused_dump() {
        let japan = forged("jp", CdSelection::Automatic(0), Slot::CdJapan);
        assert!(matches!(
            check_x32cd_cd(&japan, CdRegion::Usa, false),
            Err(S32xCdFirmwareError::RegionMismatch {
                expected: CdRegion::Usa,
                actual: CdRegion::Japan
            })
        ));
        let pac = forged("pac", CdSelection::Refused, Slot::CdUsa);
        assert!(matches!(
            check_x32cd_cd(&pac, CdRegion::Usa, false),
            Err(S32xCdFirmwareError::InvalidDump {
                slot: Slot::CdUsa,
                source,
            }) if source.to_string().contains("LaserActive")
        ));
    }

    #[test]
    fn x32cd_cd_firmware_double_requires_opt_in() {
        let mut dump = forged("test BIOS", CdSelection::Explicit, Slot::CdUsa);
        dump.known = None;
        dump.sha1 = C2_CD_SHA1.into();
        assert!(matches!(
            check_x32cd_cd(&dump, CdRegion::Usa, false),
            Err(S32xCdFirmwareError::InvalidDump {
                slot: Slot::CdUsa,
                ..
            })
        ));
        assert!(check_x32cd_cd(&dump, CdRegion::Usa, true).is_ok());
    }

    #[test]
    fn coleco_slots_only_take_their_recorded_profile_images() {
        use top_core::coleco::VideoStandard;

        // The European identity is single-source (MAME). Compare metadata
        // with the board's records without needing either ROM.
        for (video, other) in [
            (VideoStandard::Ntsc, Slot::ColecoPalBios),
            (VideoStandard::Pal, Slot::ColecoBios),
        ] {
            let slot = Slot::for_coleco(video);
            assert_ne!(slot, other);
            let rows: Vec<_> = CATALOG.iter().filter(|row| row.slot == slot).collect();
            assert_eq!(rows.len(), 1);
            let image = video.recorded_firmware().next().unwrap();
            assert_eq!(slot.size(), image.len as u64);
            let digest = sha1::digest::Output::<Sha1>::from(image.sha1);
            assert_eq!(rows[0].sha1, format!("{digest:x}"));

            let dump = Dump {
                path: "console.bin".into(),
                size: slot.size(),
                sha1: rows[0].sha1.into(),
                known: Some(*rows[0]),
                pac: None,
            };
            dump.validate_slot(slot).unwrap();
            assert!(dump.validate_slot(other).is_err());
            let folder = Folder { dumps: vec![dump] };
            assert!(folder.detected(slot).is_some());
            assert!(folder.detected(other).is_none());
        }
    }

    #[test]
    fn unknown_8k_images_are_not_coleco_bios_candidates() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("console.bin");
        fs::write(&path, [0; 8192]).unwrap();
        let folder = Folder::scan(dir.path()).unwrap();
        for slot in [Slot::ColecoBios, Slot::ColecoPalBios] {
            assert_eq!(folder.candidates(slot).count(), 0);
            assert!(slot.read(&path).is_err());
        }
    }

    #[test]
    fn regional_override_reports_verified_wrong_slot() {
        let bytes = vec![0; top_core::CD_BIOS_LEN];
        let catalog = [Known {
            slot: Slot::CdJapan,
            sha1: "67dfd19f3eb3649d6f3f6631e44d0bd36b8d8d19",
            cd: None,
            revision: "Synthetic Japan",
        }];
        let dump = Dump::identify("stand-in".into(), &Identity::of(&bytes), &catalog);
        dump.validate_slot(Slot::CdJapan).unwrap();
        let reason = dump.validate_slot(Slot::CdUsa).unwrap_err().to_string();
        assert!(reason.contains("mega_cd_japan") && reason.contains("mega_cd_usa"));
    }

    #[test]
    fn bios_detection_uses_hash_then_unambiguous_size() {
        let dir = std::env::temp_dir().join(format!("top-firmware-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let scratch = Scratch(dir);
        let write = |name, bytes: &[u8]| {
            let path = scratch.0.join(name);
            fs::write(&path, bytes).unwrap();
            path
        };
        let rom = scratch.0.join("game.md");
        let tmss = write("renamed.image", &[1; 2048]);
        let known = [Known {
            slot: Slot::Tmss,
            sha1: "26ad4b31297bba77aef87b93bf185e908d26b101",
            cd: None,
            revision: "Test",
        }];
        let svp = write("svp.bin", &[0; 2048]);
        let slave = write("no-extension", &[0; 1024]);
        let dir = &scratch.0;
        let folder = Folder::scan_with(dir, Slot::ALL, &known).unwrap();
        assert_eq!(folder.detected(Slot::Tmss).unwrap().path, tmss);
        assert_eq!(
            folder.detected(Slot::Tmss).unwrap().revision(),
            Some("Test")
        );
        assert_eq!(folder.detected(Slot::MarsSlave).unwrap().path, slave);
        assert_eq!(folder.detected(Slot::MarsSlave).unwrap().revision(), None);
        assert_eq!(
            folder.resolve(Slot::Tmss, Some(&svp), Some(&rom)),
            Some(svp.clone())
        );
        assert_eq!(folder.resolve(Slot::Tmss, None, Some(&rom)), Some(tmss));
        assert_eq!(
            folder.resolve(Slot::Svp, None, Some(&rom)),
            Some(svp.clone())
        );
        assert_eq!(folder.resolve(Slot::CdUsa, None, Some(&rom)), None);
        assert!(folder.detected(Slot::Svp).is_none());
        assert_eq!(
            folder
                .candidates(Slot::Svp)
                .map(|dump| &dump.path)
                .collect::<Vec<_>>(),
            vec![&svp]
        );
        let verified_svp = write("renamed-svp.image", &[2; 2048]);
        let catalog_with_svp = [
            known[0],
            Known {
                slot: Slot::Svp,
                sha1: "15721c7f4c8b27318880bf5fe021b4478253bde2",
                cd: None,
                revision: "Test SVP",
            },
        ];
        let folder = Folder::scan_with(dir, Slot::ALL, &catalog_with_svp).unwrap();
        assert_eq!(
            folder.resolve(Slot::Svp, None, Some(&rom)),
            Some(verified_svp)
        );
        assert_eq!(
            folder.resolve(Slot::Svp, Some(&svp), Some(&rom)),
            Some(svp.clone())
        );
        write("other-slave", &[1; 1024]);
        assert!(
            Folder::scan(dir)
                .unwrap()
                .detected(Slot::MarsSlave)
                .is_none()
        );
    }
}
