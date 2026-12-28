// SPDX-License-Identifier: MPL-2.0
//! Neo Geo AES and MVS board variant rows (I-NG-VARIANTS, #929).
//!
//! # Used in
//!
//! Board selection and qualification for the Neo Geo cartridge family (AES home
//! consoles and MVS arcade boards MV-1 through MV-6F, including the earliest
//! `LSPC-A0 + PRO-B0 + PRO-C0` chipset revision).
//!
//! # Overview
//!
//! Each [`BoardVariant`] row records the hardware facts settled by our merged
//! specifications without guessing missing entries. Rows that lack required
//! facts in S-NG-SYS / S-NG-MVS stay [`Availability::Unavailable`] with
//! a clear reason string. The
//! multi-slot boards (`MV-2B` through `MV-6F`) became available with
//! I-NG-SLOTS1 (#927).
//!
//! Runtime differences enacted by this cut:
//! - **Memory card slot absence** (`MV-1F`, `MV-1FZ`, `MV-1A`, `MV-1AX`,
//!   `MV-1B`, `MV-1C`): `$800000..=$BFFFFF` reads open bus, card writes and
//!   `$380011` bank writes are ignored, status B bits 6..4 stay absent (`0x70`),
//!   and inserting a card is rejected (`card.rs` quirk 8, U-2401) \[3].
//! - **Coin lockouts and extra coins** (`Fit`): `MV-1A` through `MV-1C` drop
//!   coin lockouts (`Fit::JAMMA_NO_LOCKOUT`); single-slot JAMMA boards read
//!   coins 3 and 4 open (`mvs.rs` quirks 4 and 6) \[2].
//! - **Slot-count sense bits**: `$300081` bit 6 is 0 for 1/2 slots and 1 for
//!   4/6 slots; `$320001` bit 5 is 1 for 6 slots only (S-NG-SYS quirk 9,
//!   U-2408) \[1].
//! - **Chipset generation (`LSPC-A0 + PRO-B0 + PRO-C0` vs `LSPC2-A2 + NEO-B1`
//!   vs `NEO-MGA/GRC/GRC2/GRZ`)**: `top-lspc` §9.6 specifies that `LSPC-A0`
//!   boards use the `LSPC2-A2` digital contract until a hardware witness shows
//!   a difference (U-2411, U-2468) \[5]. No change is made to `top-lspc`, so
//!   Neo Geo CD is untouched.
//! - **Audio output class**: `top-opnb` §8.6 specifies that the core's digital
//!   output is the unit-weight sum for every board; stereo vs mono is a
//!   presentation-layer profile (U-2477) \[6].
//! - **PAL timing**: only `AesPal` straps the LSPC2-A2 to PAL. Firmware
//!   region selection leaves this board input alone \[5].
//!
//! # Variant table
//!
//! ```text
//! Key         Name      Board  TV    Slots  Chipset       Card     Audio        Lockouts  Coins34  Mahjong  8-pin  LEDs  Marquee  Available
//! aes         AES       AES    NTSC  1      LSPC2-A2      BuiltIn  Stereo       no        no       no       no     no    no       yes
//! aes-early   AES-early AES    NTSC  1      LSPC-A0       BuiltIn  Stereo       no        no       no       no     no    no       yes
//! aes-pal     AES-PAL   AES    PAL   1      LSPC2-A2      BuiltIn  Stereo       no        no       no       no     no    no       yes
//! mv-1        MV-1      MVS    NTSC  1      LSPC-A0       Header   Stereo       yes       no       yes (2)  no     yes   no       yes
//! mv-1f       MV-1F     MVS    NTSC  1      LSPC2-A2      None     Stereo       yes       no       yes (2)  no     yes   no       yes
//! mv-1fz      MV-1FZ    MVS    NTSC  1      LSPC2-A2      None     Mono         yes       no       no       no     no    no       yes
//! mv-1a       MV-1A     MVS    NTSC  1      NEO-MGA+GRC   None     Unspecified  no        no       no       no     no    no       yes
//! mv-1ax      MV-1AX    MVS    NTSC  1      NEO-MGA+GRC   None     Unspecified  no        no       no       no     no    no       yes
//! mv-1b       MV-1B     MVS    NTSC  1      NEO-GRC2      None     Unspecified  no        no       no       yes    no    no       yes
//! mv-1c       MV-1C     MVS    NTSC  1      NEO-GRZ       None     Unspecified  no        no       no       yes    no    no       yes
//! mv-1t       MV-1T     MVS    NTSC  1      Unspecified   Unspec.  Unspecified  unspec.   unspec.  unspec.  unspec. unspec. unspec.  no (U-2440)
//! mv-1ach     MV-1ACH   MVS    NTSC  1      NEO-MGA+GRC   Unspec.  Unspecified  no        no       no       no     no    no       no (U-2440)
//! mv-2b       MV-2B     MVS    NTSC  2      LSPC-A0       Header   Unspecified  yes       yes      yes (2)  no     yes   yes      yes
//! mv-2f       MV-2F     MVS    NTSC  2      LSPC2-A2      BuiltIn  Stereo       yes       yes      yes (2)  no     yes   yes      yes
//! mv-4        MV-4      MVS    NTSC  4      LSPC-A0       Header   Unspecified  yes       yes      yes (2)  no     yes   yes      yes
//! mv-4f       MV-4F     MVS    NTSC  4      LSPC2-A2      Header   Stereo       yes       yes      yes (2)  no     yes   yes      yes
//! mv-6        MV-6      MVS    NTSC  6      LSPC-A0       Header   Unspecified  yes       yes      yes (2)  no     yes   yes      yes
//! mv-6f       MV-6F     MVS    NTSC  6      LSPC2-A2      Header   Stereo       yes       yes      yes (2)  no     yes   yes      yes
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Chipset generations.** `LSPC-A0 + PRO-B0 + PRO-C0` (Gen 1) carries no
//!    PAL status pin. `LSPC2-A2 + NEO-B1` (Gen 2) adds the PAL flag pin.
//!    `NEO-GRC2` (`MV-1B`) and `NEO-GRZ` (`MV-1C`)
//!    integrate the sprite serializer \[1]\[5].
//! 2. **MV-1B SM1 and MV-1C 512 KiB BIOS.** S-NG-SYS notes `MV-1B` has no SM1
//!    ROM and `MV-1C` uses a 512 KiB mask-ROM BIOS, but CORPUS0 holds only the
//!    stock SM1 pair and maps the first 128 KiB of the 512 KiB BIOS dumps
//!    (U-2410). Both rows carry flags documenting those facts without changing
//!    firmware loading until U-2410 is settled \[1].
//! 3. **MV-1T and MV-1ACH.** `MV-1T` is absent from all merged specifications
//!    (its `Fit::JAMMA_NO_LOCKOUT` field in `VARIANT_SPECS` is an unobservable
//!    placeholder because availability is checked before boot).
//!    `MV-1ACH` appears only in S-NG-SYS's Generation 3 line (`board.rs:507`)
//!    and is omitted from `mvs.rs` and `card.rs`. Both stay unavailable under
//!    `U-2440` \[1]\[2]\[3].
//! 4. **MV-6F chipset and LED displays.** The generation table omits `MV-6F`.
//!    The card and slot references name the board but leave its chipset and
//!    LED wiring open (U-2440) \[1]\[3]\[4]. The Generation 2 model has been
//!    available since I-NG-SLOTS1 (#927). Its empty-slot crosshatch passes
//!    BOOT1 (single-source, \[7]). This leaves the hardware question open.
//! 5. **Multi-slot boards.** `MV-2B`, `MV-2F`, `MV-4`, `MV-4F`, `MV-6` and
//!    `MV-6F` encode their qualified `Fit`, card slot, LED/marquee flags and
//!    sense bits here, enabled by I-NG-SLOTS1 (#927) \[4].
//! 6. **Audio output class.** `top-opnb` §8.6 separates stereo AES/MVS
//!    boards (the default MAME configuration) from mono `MV-1FZ` (and
//!    dedicated mono game cabinets). Per-model `Stereo` labels here follow
//!    that default rather than individual board measurements; boards not
//!    covered by it stay [`AudioOutput::Unspecified`] (`U-2477`). All boards
//!    share the same unit-weight digital sum \[6].
//! 7. **AES-PAL.** The reset strap sets bit 3 on reads of `$3C0006` and
//!    extends the field to 312 lines at the same 384 dots per line. The
//!    256 visible lines include both 16-line borders (consensus, \[5]).
//!    At the wrap to `$0C8`, the board takes the vertical interrupt and
//!    the mode-bit-6 timer reload from the LSPC. With bit 0 of `$3C000E`
//!    set, the timer pauses for 48 lines (single die-traced lineage,
//!    U-2469, \[5]). CPU, sound and watchdog clocks stay on the AES grid.
//!
//! # Known unknowns
//!
//! - [U-2401] — Open bus on cardless boards
//! - [U-2406] — AES crystal and field rate (NTSC and PAL)
//! - [U-2408] — System-type and slot-count sense bits
//! - [U-2410] — MV-1B SM1 absence and 512 KiB MV-1C BIOS banking
//! - [U-2411] — Chipset revision differences at the system level
//! - [U-2440] — MV-1T, MV-1ACH and MV-6F board variant facts
//! - [U-2468] — LSPC-A0 differences from LSPC2-A2
//! - [U-2469] — PAL timer-stop window and sync, interrupt and reload phases
//! - [U-2477] — Board audio mixer gains and mono/stereo classification
//!
//! # References
//!
//! 1. S-NG-SYS, `crates/top-neogeo/src/board.rs:15-19,261-276,437-516`
//!    (chipset generations, sense bits, BIOS notes, firmware roles).
//! 2. S-NG-MVS, `crates/top-neogeo/src/mvs.rs:24-37,112-139,738-768`
//!    (connector table, coins 3/4, lockouts, mahjong ports, 8-pin header).
//! 3. S-NG-MVS card, `crates/top-neogeo/src/card.rs:14-20,94-98`
//!    (card-slot presence and open-bus rule without a card connector).
//! 4. S-NG-MVS slots, `crates/top-neogeo/src/slots.rs:16-26`
//!    (multi-slot counts, LED displays and EL marquee).
//! 5. S-NG-AV LSPC, `crates/top-lspc/src/lib.rs:1009-1142` §§9.5–9.7
//!    (serializer placement, LSPC-A0 contract, PAL strap and timing).
//! 6. S-NG-AV OPNB, `crates/top-opnb/src/lib.rs` §8.6
//!    (stereo vs mono presentation profiles, unit-weight digital sum).
//! 7. BOOT1, `docs/process/neogeo-boot-matrix.tsv`, row `mvs:mv-6f`.

use crate::{mvs::Fit, profile::Board};
use core::fmt;
use top_state::pod_enum;

/// Video chipset generation (S-NG-SYS "Chipset revisions", `board.rs:504-510`) \[1].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Chipset {
    /// Generation 1: `LSPC-A0 + PRO-B0 + PRO-C0` (uses LSPC2-A2 contract; U-2468).
    LspcA0 = 0,
    /// Generation 2: `LSPC2-A2 + NEO-B1` with PAL flag pin (U-2469).
    Lspc2A2 = 1,
    /// Generation 3: `NEO-MGA + NEO-GRC`.
    NeoMgaGrc = 2,
    /// Generation 4: `NEO-GRC2` (integrated serializer; `top-lspc` §9.5).
    NeoGrc2 = 3,
    /// Generation 5: `NEO-GRZ` (integrated serializer; `top-lspc` §9.5).
    NeoGrz = 4,
    /// Chipset not documented in our merged specs (U-2440).
    Unspecified = 5,
}

impl Chipset {
    /// Human-readable chipset label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::LspcA0 => "LSPC-A0+PRO-B0+PRO-C0",
            Self::Lspc2A2 => "LSPC2-A2+NEO-B1",
            Self::NeoMgaGrc => "NEO-MGA+NEO-GRC",
            Self::NeoGrc2 => "NEO-GRC2",
            Self::NeoGrz => "NEO-GRZ",
            Self::Unspecified => "unspecified",
        }
    }

    /// Whether the video chip exposes a PAL status pin \[1]\[5].
    #[must_use]
    pub const fn has_pal_flag_pin(self) -> bool {
        matches!(self, Self::Lspc2A2)
    }

    /// Whether the sprite serializer is integrated into the main chipset (`top-lspc` §9.5) \[5].
    #[must_use]
    pub const fn integrated_serializer(self) -> bool {
        matches!(self, Self::NeoGrc2 | Self::NeoGrz)
    }
}

/// Memory-card slot wiring (S-NG-MVS `card.rs:14-20`) \[3].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum CardSlot {
    /// Onboard memory-card slot (AES, MV-2F).
    BuiltIn = 0,
    /// Memory-card connector via header (MV-1, MV-2B, MV-4, MV-4F, MV-6, MV-6F).
    Header = 1,
    /// No memory-card connector; `$800000..=$BFFFFF` reads open bus (card quirk 8).
    None = 2,
    /// Card-slot presence not documented in our merged specs (U-2440).
    Unspecified = 3,
}

impl CardSlot {
    /// Whether the board fits a physical memory-card slot.
    #[must_use]
    pub const fn is_present(self) -> bool {
        matches!(self, Self::BuiltIn | Self::Header)
    }
}

/// Presentation-layer audio output class (`top-opnb` §8.6, U-2477) \[6].
///
/// All boards share the same core digital unit-weight sum.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum AudioOutput {
    /// Stereo output (AES and stereo MVS boards).
    Stereo = 0,
    /// Mono speaker output (MV-1FZ and mono single-slot drivers).
    Mono = 1,
    /// Not explicitly classified in `top-opnb` §8.6 (U-2477).
    Unspecified = 2,
}

impl AudioOutput {
    /// Human-readable label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Stereo => "stereo",
            Self::Mono => "mono",
            Self::Unspecified => "unspecified",
        }
    }
}

/// Broadcast timing selected by the board's video strap at reset \[5].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum TvStandard {
    Ntsc = 0,
    Pal = 1,
}

/// Whether a board variant row can be booted in the current core.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Availability {
    /// All required hardware facts and runtime features are implemented.
    Available,
    /// Refused at boot with the given human-readable reason.
    Unavailable(&'static str),
}

const UNAVAIL_MV1T: Availability = Availability::Unavailable(
    "MV-1T chipset, card-slot, audio and connector differences are not documented in S-NG-SYS/S-NG-MVS (U-2440)",
);
const UNAVAIL_MV1ACH: Availability = Availability::Unavailable(
    "MV-1ACH card-slot and connector differences are not documented in S-NG-MVS (U-2440)",
);

/// Packed boolean hardware features of a [`BoardVariant`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VariantFlags(u8);

impl VariantFlags {
    pub const NONE: Self = Self(0);
    /// Special-controller 8-pin header (`MV-1B`, `MV-1C`).
    pub const HEADER_8PIN: u8 = 1 << 0;
    /// Two 2-digit seven-segment LED displays (`slots.rs:22-25`).
    pub const LED_DISPLAYS: u8 = 1 << 1;
    /// EL marquee lamp per slot (multi-slot boards only, `slots.rs:23-24`).
    pub const EL_MARQUEE: u8 = 1 << 2;
    /// Soldered BIOS ROM (`AES`, `MV-1AX`, `MV-1B`, `MV-1C`).
    pub const SOLDERED_BIOS: u8 = 1 << 3;
    /// 512 KiB mask-ROM BIOS (`MV-1C`, U-2410).
    pub const MASK_ROM_BIOS: u8 = 1 << 4;
    /// Vertical cartridge slot (`MV-1C`, `board.rs:509`).
    pub const VERTICAL_SLOT: u8 = 1 << 5;
    /// S-NG-SYS notes no SM1 ROM (`MV-1B`, U-2410).
    pub const NO_SM1_NOTE: u8 = 1 << 6;

    /// Combine bit flags.
    #[must_use]
    pub const fn from_bits(bits: u8) -> Self {
        Self(bits)
    }

    /// Test whether `flag` is set.
    #[must_use]
    pub const fn has(self, flag: u8) -> bool {
        self.0 & flag != 0
    }
}

/// Board variant identity. Discriminants are append-only for savestate identity.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[repr(u8)]
pub enum BoardVariant {
    /// Standard NTSC AES home console (LSPC2-A2).
    Aes = 0,
    /// Early NTSC AES revision with first-generation LSPC-A0 chipset (`top-lspc` §9.6).
    AesEarly = 1,
    /// PAL AES home console with the LSPC2-A2 PAL strap set.
    AesPal = 2,
    /// Single-slot MV-1 with LSPC-A0, card header, lockouts, mahjong ports and LEDs.
    #[default]
    Mv1 = 3,
    /// Single-slot MV-1F with LSPC2-A2, no card slot, lockouts, mahjong ports and LEDs.
    Mv1F = 4,
    /// Single-slot MV-1FZ with LSPC2-A2, no card slot, lockouts, no mahjong/LEDs, mono.
    Mv1Fz = 5,
    /// Single-slot MV-1A with NEO-MGA+NEO-GRC, no card slot, no lockouts/mahjong/LEDs.
    Mv1A = 6,
    /// Single-slot MV-1AX (MV-1A with soldered BIOS).
    Mv1Ax = 7,
    /// Single-slot MV-1B with NEO-GRC2, soldered BIOS, 8-pin header, no SM1 note (U-2410).
    Mv1B = 8,
    /// Single-slot MV-1C with NEO-GRZ, vertical slot, 8-pin header, 512 KiB mask-ROM BIOS (U-2410).
    Mv1C = 9,
    /// Single-slot MV-1T (unavailable: missing from S-NG-SYS/S-NG-MVS, U-2440).
    Mv1T = 10,
    /// Single-slot MV-1ACH (unavailable: missing from S-NG-MVS, U-2440).
    Mv1Ach = 11,
    /// Two-slot MV-2B with LSPC-A0 (I-NG-SLOTS1, #927).
    Mv2B = 12,
    /// Two-slot MV-2F with LSPC2-A2 and built-in card slot (I-NG-SLOTS1, #927).
    Mv2F = 13,
    /// Four-slot MV-4 with LSPC-A0 (I-NG-SLOTS1, #927).
    Mv4 = 14,
    /// Four-slot MV-4F with LSPC2-A2 (I-NG-SLOTS1, #927).
    Mv4F = 15,
    /// Six-slot MV-6 with LSPC-A0 (I-NG-SLOTS1, #927).
    Mv6 = 16,
    /// Six-slot MV-6F with LSPC2-A2 (I-NG-SLOTS1, #927; see U-2440).
    Mv6F = 17,
}

pod_enum!(BoardVariant: u8 {
    Aes = 0, AesEarly = 1, AesPal = 2,
    Mv1 = 3, Mv1F = 4, Mv1Fz = 5, Mv1A = 6, Mv1Ax = 7, Mv1B = 8, Mv1C = 9,
    Mv1T = 10, Mv1Ach = 11,
    Mv2B = 12, Mv2F = 13, Mv4 = 14, Mv4F = 15, Mv6 = 16, Mv6F = 17,
});

/// Static hardware specification of one [`BoardVariant`] row.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VariantSpec {
    pub key: &'static str,
    pub name: &'static str,
    pub board: Board,
    pub tv: TvStandard,
    pub slots: u8,
    pub chipset: Chipset,
    pub card_slot: CardSlot,
    pub audio: AudioOutput,
    pub fit: Fit,
    pub mahjong_ports: u8,
    pub flags: VariantFlags,
    pub availability: Availability,
}

impl VariantSpec {
    /// Whether the board fits the 8-pin special-controller header (`MV-1B`, `MV-1C`).
    #[must_use]
    pub const fn header_8pin(self) -> bool {
        self.flags.has(VariantFlags::HEADER_8PIN)
    }

    /// Whether the board fits the two 7-segment LED displays (`slots.rs:22-25`).
    #[must_use]
    pub const fn led_displays(self) -> bool {
        self.flags.has(VariantFlags::LED_DISPLAYS)
    }

    /// Whether the board fits the EL marquee lamp outputs (`slots.rs:23-24`).
    #[must_use]
    pub const fn el_marquee(self) -> bool {
        self.flags.has(VariantFlags::EL_MARQUEE)
    }

    /// Whether the board ships with a soldered BIOS ROM.
    #[must_use]
    pub const fn soldered_bios(self) -> bool {
        self.flags.has(VariantFlags::SOLDERED_BIOS)
    }

    /// Whether the board ships with a 512 KiB mask-ROM BIOS (`MV-1C`, U-2410).
    #[must_use]
    pub const fn mask_rom_bios(self) -> bool {
        self.flags.has(VariantFlags::MASK_ROM_BIOS)
    }

    /// Whether the board uses a vertical cartridge slot (`MV-1C`, `board.rs:509`).
    #[must_use]
    pub const fn vertical_slot(self) -> bool {
        self.flags.has(VariantFlags::VERTICAL_SLOT)
    }

    /// Whether S-NG-SYS notes the board omits the SM1 ROM (`MV-1B`, U-2410).
    #[must_use]
    pub const fn no_sm1_note(self) -> bool {
        self.flags.has(VariantFlags::NO_SM1_NOTE)
    }
}

#[allow(clippy::too_many_arguments)]
const fn row(
    key: &'static str,
    name: &'static str,
    board: Board,
    tv: TvStandard,
    slots: u8,
    chipset: Chipset,
    card_slot: CardSlot,
    audio: AudioOutput,
    fit: Fit,
    mahjong_ports: u8,
    flags: u8,
    availability: Availability,
) -> VariantSpec {
    VariantSpec {
        key,
        name,
        board,
        tv,
        slots,
        chipset,
        card_slot,
        audio,
        fit,
        mahjong_ports,
        flags: VariantFlags::from_bits(flags),
        availability,
    }
}

const MULTI_FLAGS: u8 = VariantFlags::LED_DISPLAYS | VariantFlags::EL_MARQUEE;

/// Ordered by [`BoardVariant`] discriminant (0..=17).
const VARIANT_SPECS: [VariantSpec; 18] = [
    row(
        "aes",
        "AES",
        Board::Aes,
        TvStandard::Ntsc,
        1,
        Chipset::Lspc2A2,
        CardSlot::BuiltIn,
        AudioOutput::Stereo,
        Fit::JAMMA_NO_LOCKOUT,
        0,
        VariantFlags::SOLDERED_BIOS,
        Availability::Available,
    ),
    row(
        "aes-early",
        "AES-early",
        Board::Aes,
        TvStandard::Ntsc,
        1,
        Chipset::LspcA0,
        CardSlot::BuiltIn,
        AudioOutput::Stereo,
        Fit::JAMMA_NO_LOCKOUT,
        0,
        VariantFlags::SOLDERED_BIOS,
        Availability::Available,
    ),
    row(
        "aes-pal",
        "AES-PAL",
        Board::Aes,
        TvStandard::Pal,
        1,
        Chipset::Lspc2A2,
        CardSlot::BuiltIn,
        AudioOutput::Stereo,
        Fit::JAMMA_NO_LOCKOUT,
        0,
        VariantFlags::SOLDERED_BIOS,
        Availability::Available,
    ),
    row(
        "mv-1",
        "MV-1",
        Board::Mvs,
        TvStandard::Ntsc,
        1,
        Chipset::LspcA0,
        CardSlot::Header,
        AudioOutput::Stereo,
        Fit::JAMMA,
        2,
        VariantFlags::LED_DISPLAYS,
        Availability::Available,
    ),
    row(
        "mv-1f",
        "MV-1F",
        Board::Mvs,
        TvStandard::Ntsc,
        1,
        Chipset::Lspc2A2,
        CardSlot::None,
        AudioOutput::Stereo,
        Fit::JAMMA,
        2,
        VariantFlags::LED_DISPLAYS,
        Availability::Available,
    ),
    row(
        "mv-1fz",
        "MV-1FZ",
        Board::Mvs,
        TvStandard::Ntsc,
        1,
        Chipset::Lspc2A2,
        CardSlot::None,
        AudioOutput::Mono,
        Fit::JAMMA,
        0,
        0,
        Availability::Available,
    ),
    row(
        "mv-1a",
        "MV-1A",
        Board::Mvs,
        TvStandard::Ntsc,
        1,
        Chipset::NeoMgaGrc,
        CardSlot::None,
        AudioOutput::Unspecified,
        Fit::JAMMA_NO_LOCKOUT,
        0,
        0,
        Availability::Available,
    ),
    row(
        "mv-1ax",
        "MV-1AX",
        Board::Mvs,
        TvStandard::Ntsc,
        1,
        Chipset::NeoMgaGrc,
        CardSlot::None,
        AudioOutput::Unspecified,
        Fit::JAMMA_NO_LOCKOUT,
        0,
        VariantFlags::SOLDERED_BIOS,
        Availability::Available,
    ),
    row(
        "mv-1b",
        "MV-1B",
        Board::Mvs,
        TvStandard::Ntsc,
        1,
        Chipset::NeoGrc2,
        CardSlot::None,
        AudioOutput::Unspecified,
        Fit::JAMMA_NO_LOCKOUT,
        0,
        VariantFlags::HEADER_8PIN | VariantFlags::SOLDERED_BIOS | VariantFlags::NO_SM1_NOTE,
        Availability::Available,
    ),
    row(
        "mv-1c",
        "MV-1C",
        Board::Mvs,
        TvStandard::Ntsc,
        1,
        Chipset::NeoGrz,
        CardSlot::None,
        AudioOutput::Unspecified,
        Fit::JAMMA_NO_LOCKOUT,
        0,
        VariantFlags::HEADER_8PIN
            | VariantFlags::SOLDERED_BIOS
            | VariantFlags::MASK_ROM_BIOS
            | VariantFlags::VERTICAL_SLOT,
        Availability::Available,
    ),
    row(
        "mv-1t",
        "MV-1T",
        Board::Mvs,
        TvStandard::Ntsc,
        1,
        Chipset::Unspecified,
        CardSlot::Unspecified,
        AudioOutput::Unspecified,
        Fit::JAMMA_NO_LOCKOUT,
        0,
        0,
        UNAVAIL_MV1T,
    ),
    row(
        "mv-1ach",
        "MV-1ACH",
        Board::Mvs,
        TvStandard::Ntsc,
        1,
        Chipset::NeoMgaGrc,
        CardSlot::Unspecified,
        AudioOutput::Unspecified,
        Fit::JAMMA_NO_LOCKOUT,
        0,
        0,
        UNAVAIL_MV1ACH,
    ),
    row(
        "mv-2b",
        "MV-2B",
        Board::Mvs,
        TvStandard::Ntsc,
        2,
        Chipset::LspcA0,
        CardSlot::Header,
        AudioOutput::Unspecified,
        Fit::MVS_EDGE,
        2,
        MULTI_FLAGS,
        Availability::Available,
    ),
    row(
        "mv-2f",
        "MV-2F",
        Board::Mvs,
        TvStandard::Ntsc,
        2,
        Chipset::Lspc2A2,
        CardSlot::BuiltIn,
        AudioOutput::Stereo,
        Fit::MVS_EDGE,
        2,
        MULTI_FLAGS,
        Availability::Available,
    ),
    row(
        "mv-4",
        "MV-4",
        Board::Mvs,
        TvStandard::Ntsc,
        4,
        Chipset::LspcA0,
        CardSlot::Header,
        AudioOutput::Unspecified,
        Fit::MVS_EDGE,
        2,
        MULTI_FLAGS,
        Availability::Available,
    ),
    row(
        "mv-4f",
        "MV-4F",
        Board::Mvs,
        TvStandard::Ntsc,
        4,
        Chipset::Lspc2A2,
        CardSlot::Header,
        AudioOutput::Stereo,
        Fit::MVS_EDGE,
        2,
        MULTI_FLAGS,
        Availability::Available,
    ),
    row(
        "mv-6",
        "MV-6",
        Board::Mvs,
        TvStandard::Ntsc,
        6,
        Chipset::LspcA0,
        CardSlot::Header,
        AudioOutput::Unspecified,
        Fit::MVS_EDGE,
        2,
        MULTI_FLAGS,
        Availability::Available,
    ),
    row(
        "mv-6f",
        "MV-6F",
        Board::Mvs,
        TvStandard::Ntsc,
        6,
        Chipset::Lspc2A2,
        CardSlot::Header,
        AudioOutput::Stereo,
        Fit::MVS_EDGE,
        2,
        MULTI_FLAGS,
        Availability::Available,
    ),
];

impl BoardVariant {
    /// Every registered board variant row.
    pub const ALL: [Self; 18] = [
        Self::Aes,
        Self::AesEarly,
        Self::AesPal,
        Self::Mv1,
        Self::Mv1F,
        Self::Mv1Fz,
        Self::Mv1A,
        Self::Mv1Ax,
        Self::Mv1B,
        Self::Mv1C,
        Self::Mv1T,
        Self::Mv1Ach,
        Self::Mv2B,
        Self::Mv2F,
        Self::Mv4,
        Self::Mv4F,
        Self::Mv6,
        Self::Mv6F,
    ];

    /// Default variant for a coarse [`Board`] profile.
    #[must_use]
    pub const fn default_for(board: Board) -> Self {
        match board {
            Board::Aes => Self::Aes,
            Board::Mvs => Self::Mv1,
        }
    }

    /// Parse a lower-case variant slug (case-sensitive).
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.key() == key)
    }

    /// Static specification table for this variant.
    #[must_use]
    pub const fn spec(self) -> VariantSpec {
        VARIANT_SPECS[self as usize]
    }

    /// Stable CLI/TSV slug for this variant.
    #[must_use]
    pub const fn key(self) -> &'static str {
        self.spec().key
    }

    /// Human-readable variant name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        self.spec().name
    }

    /// Coarse board family (`Aes` or `Mvs`).
    #[must_use]
    pub const fn board(self) -> Board {
        self.spec().board
    }

    /// Cabinet connector fit (inert on AES).
    #[must_use]
    pub const fn fit(self) -> Fit {
        self.spec().fit
    }

    /// Whether this board fits a physical memory-card slot (`card.rs:14-20`).
    #[must_use]
    pub const fn has_card_slot(self) -> bool {
        self.spec().card_slot.is_present()
    }

    /// Whether this row can be booted today.
    #[must_use]
    pub const fn is_available(self) -> bool {
        matches!(self.spec().availability, Availability::Available)
    }

    /// Human-readable reason when this row is unavailable.
    #[must_use]
    pub const fn unavailable_reason(self) -> Option<&'static str> {
        match self.spec().availability {
            Availability::Available => None,
            Availability::Unavailable(reason) => Some(reason),
        }
    }

    /// `$300081` bit 6 sense value: 0 for 1/2 slots, 1 for 4/6 slots
    /// (S-NG-SYS quirk 9, U-2408: Geolith comment and `FBNeo` consensus) \[1].
    #[must_use]
    pub const fn slot_sense_300081(self) -> bool {
        self.spec().slots >= 4
    }

    /// `$320001` bit 5 six-slot sense value: 1 for 6 slots, 0 otherwise
    /// (S-NG-SYS quirk 9, U-2408: consensus of all three references) \[1].
    #[must_use]
    pub const fn slot_sense_320001(self) -> bool {
        self.spec().slots >= 6
    }
}

impl fmt::Display for BoardVariant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

const _: () = {
    assert!(BoardVariant::ALL.len() == VARIANT_SPECS.len());
    assert!(BoardVariant::default_for(Board::Aes).is_available());
    assert!(BoardVariant::default_for(Board::Mvs).is_available());
    assert!(BoardVariant::AesPal.is_available());
    assert!(!BoardVariant::Mv1T.is_available());
    assert!(!BoardVariant::Mv1Ach.is_available());
    assert!(BoardVariant::Mv2B.is_available());
    assert!(BoardVariant::Mv2F.is_available());
    assert!(BoardVariant::Mv4.is_available());
    assert!(BoardVariant::Mv4F.is_available());
    assert!(BoardVariant::Mv6.is_available());
    assert!(BoardVariant::Mv6F.is_available());
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{mvs::Cabinet, slots::BOARD_SLOT_COUNTS};

    #[test]
    fn all_variants_have_unique_keys_and_discriminants_and_round_trip() {
        for (i, &variant) in BoardVariant::ALL.iter().enumerate() {
            assert_eq!(variant as usize, i);
            assert_eq!(BoardVariant::from_key(variant.key()), Some(variant));
            assert!(BOARD_SLOT_COUNTS.contains(&variant.spec().slots));
            for &other in &BoardVariant::ALL[i + 1..] {
                assert_ne!(variant.key(), other.key());
                assert_ne!(variant as u8, other as u8);
            }
        }
        assert_eq!(BoardVariant::from_key("unknown"), None);
    }

    #[test]
    fn lspc_a0_vs_lspc2_a2_chipset_and_pal_flag_distinction() {
        let a0 = [
            BoardVariant::AesEarly,
            BoardVariant::Mv1,
            BoardVariant::Mv2B,
            BoardVariant::Mv4,
            BoardVariant::Mv6,
        ];
        for v in a0 {
            assert_eq!(v.spec().chipset, Chipset::LspcA0, "{v}");
            assert!(!v.spec().chipset.has_pal_flag_pin(), "{v}");
            assert!(!v.spec().chipset.integrated_serializer(), "{v}");
        }
        let a2 = [
            BoardVariant::Aes,
            BoardVariant::AesPal,
            BoardVariant::Mv1F,
            BoardVariant::Mv1Fz,
            BoardVariant::Mv2F,
            BoardVariant::Mv4F,
            BoardVariant::Mv6F,
        ];
        for v in a2 {
            assert_eq!(v.spec().chipset, Chipset::Lspc2A2, "{v}");
            assert!(v.spec().chipset.has_pal_flag_pin(), "{v}");
        }
        assert!(BoardVariant::Mv1B.spec().chipset.integrated_serializer());
        assert!(BoardVariant::Mv1C.spec().chipset.integrated_serializer());
    }

    #[test]
    fn card_slot_presence_matches_s_ng_mvs_table() {
        for v in [
            BoardVariant::Aes,
            BoardVariant::AesEarly,
            BoardVariant::AesPal,
            BoardVariant::Mv2F,
        ] {
            assert_eq!(v.spec().card_slot, CardSlot::BuiltIn, "{v}");
            assert!(v.has_card_slot(), "{v}");
        }
        for v in [
            BoardVariant::Mv1,
            BoardVariant::Mv2B,
            BoardVariant::Mv4,
            BoardVariant::Mv4F,
            BoardVariant::Mv6,
            BoardVariant::Mv6F,
        ] {
            assert_eq!(v.spec().card_slot, CardSlot::Header, "{v}");
            assert!(v.has_card_slot(), "{v}");
        }
        for v in [
            BoardVariant::Mv1F,
            BoardVariant::Mv1Fz,
            BoardVariant::Mv1A,
            BoardVariant::Mv1Ax,
            BoardVariant::Mv1B,
            BoardVariant::Mv1C,
        ] {
            assert_eq!(v.spec().card_slot, CardSlot::None, "{v}");
            assert!(!v.has_card_slot(), "{v}");
        }
    }

    #[test]
    fn lockouts_and_extra_coins_match_s_ng_mvs_table() {
        for v in [BoardVariant::Mv1, BoardVariant::Mv1F, BoardVariant::Mv1Fz] {
            assert_eq!(v.fit(), Fit::JAMMA, "{v}");
            let mut cab = Cabinet::power_on(v.fit());
            assert!(cab.locked_out(0));
            cab.write(v.fit(), crate::mvs::COIN_LOCKOUT_1_OFF);
            assert!(!cab.locked_out(0));
        }
        for v in [
            BoardVariant::Mv1A,
            BoardVariant::Mv1Ax,
            BoardVariant::Mv1B,
            BoardVariant::Mv1C,
        ] {
            assert_eq!(v.fit(), Fit::JAMMA_NO_LOCKOUT, "{v}");
            let mut cab = Cabinet::power_on(v.fit());
            assert!(!cab.locked_out(0));
            cab.write(
                v.fit(),
                crate::mvs::COIN_LOCKOUT_1_OFF | crate::mvs::COIN_OUTPUT_ON_BIT,
            );
            assert!(!cab.locked_out(0));
        }
        for v in [
            BoardVariant::Mv2B,
            BoardVariant::Mv2F,
            BoardVariant::Mv4,
            BoardVariant::Mv4F,
            BoardVariant::Mv6,
            BoardVariant::Mv6F,
        ] {
            assert_eq!(v.fit(), Fit::MVS_EDGE, "{v}");
        }
    }

    #[test]
    fn mahjong_and_8pin_header_and_displays_match_specs() {
        assert_eq!(BoardVariant::Mv1.spec().mahjong_ports, 2);
        assert_eq!(BoardVariant::Mv1F.spec().mahjong_ports, 2);
        assert_eq!(BoardVariant::Mv1Fz.spec().mahjong_ports, 0);
        assert!(BoardVariant::Mv1.spec().led_displays());
        assert!(BoardVariant::Mv1F.spec().led_displays());
        assert!(!BoardVariant::Mv1Fz.spec().led_displays());
        assert!(!BoardVariant::Mv1A.spec().led_displays());
        assert!(BoardVariant::Mv1B.spec().header_8pin());
        assert!(BoardVariant::Mv1C.spec().header_8pin());
        assert!(!BoardVariant::Mv1A.spec().header_8pin());
        for v in [
            BoardVariant::Mv2B,
            BoardVariant::Mv2F,
            BoardVariant::Mv4,
            BoardVariant::Mv4F,
            BoardVariant::Mv6,
            BoardVariant::Mv6F,
        ] {
            assert!(v.spec().el_marquee(), "{v}");
            assert!(v.spec().led_displays(), "{v}");
            assert_eq!(v.spec().mahjong_ports, 2, "{v}");
        }
    }

    #[test]
    fn audio_output_matches_opnb_8_6() {
        for v in [
            BoardVariant::Aes,
            BoardVariant::AesEarly,
            BoardVariant::AesPal,
            BoardVariant::Mv1,
            BoardVariant::Mv1F,
            BoardVariant::Mv2F,
            BoardVariant::Mv4F,
            BoardVariant::Mv6F,
        ] {
            assert_eq!(v.spec().audio, AudioOutput::Stereo, "{v}");
        }
        assert_eq!(BoardVariant::Mv1Fz.spec().audio, AudioOutput::Mono);
        for v in [
            BoardVariant::Mv1A,
            BoardVariant::Mv1Ax,
            BoardVariant::Mv1B,
            BoardVariant::Mv1C,
            BoardVariant::Mv1T,
            BoardVariant::Mv1Ach,
            BoardVariant::Mv2B,
            BoardVariant::Mv4,
            BoardVariant::Mv6,
        ] {
            assert_eq!(v.spec().audio, AudioOutput::Unspecified, "{v}");
        }
    }

    #[test]
    fn slot_sense_bits_follow_s_ng_sys_quirk_9() {
        assert!(!BoardVariant::Mv1.slot_sense_300081());
        assert!(!BoardVariant::Mv1.slot_sense_320001());
        assert!(!BoardVariant::Mv2F.slot_sense_300081());
        assert!(!BoardVariant::Mv2F.slot_sense_320001());
        assert!(BoardVariant::Mv4F.slot_sense_300081());
        assert!(!BoardVariant::Mv4F.slot_sense_320001());
        assert!(BoardVariant::Mv6F.slot_sense_300081());
        assert!(BoardVariant::Mv6F.slot_sense_320001());
    }

    #[test]
    fn mv1b_and_mv1c_metadata_reflect_u2410() {
        let grc2 = BoardVariant::Mv1B.spec();
        assert_eq!(grc2.chipset, Chipset::NeoGrc2);
        assert!(grc2.soldered_bios());
        assert!(grc2.no_sm1_note());
        assert!(!grc2.mask_rom_bios());

        let grz = BoardVariant::Mv1C.spec();
        assert_eq!(grz.chipset, Chipset::NeoGrz);
        assert!(grz.soldered_bios());
        assert!(grz.mask_rom_bios());
        assert!(grz.vertical_slot());
    }

    #[test]
    fn only_aes_pal_selects_the_pal_strap() {
        for variant in BoardVariant::ALL {
            assert_eq!(
                variant.spec().tv == TvStandard::Pal,
                variant == BoardVariant::AesPal
            );
        }
        assert_eq!(BoardVariant::AesPal.unavailable_reason(), None);
        assert_eq!(BoardVariant::default_for(Board::Aes), BoardVariant::Aes);
    }

    #[test]
    fn unavailable_variants_carry_clear_reasons() {
        assert!(
            BoardVariant::Mv1T
                .unavailable_reason()
                .unwrap()
                .contains("U-2440")
        );
        assert!(
            BoardVariant::Mv1Ach
                .unavailable_reason()
                .unwrap()
                .contains("U-2440")
        );
        for v in [
            BoardVariant::Mv2B,
            BoardVariant::Mv2F,
            BoardVariant::Mv4,
            BoardVariant::Mv4F,
            BoardVariant::Mv6,
            BoardVariant::Mv6F,
        ] {
            assert!(v.is_available(), "{v}");
            assert_eq!(v.unavailable_reason(), None, "{v}");
        }
        assert_eq!(BoardVariant::Mv1.unavailable_reason(), None);
    }
}
