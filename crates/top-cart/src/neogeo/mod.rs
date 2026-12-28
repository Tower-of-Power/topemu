// SPDX-License-Identifier: MPL-2.0
//! Neo Geo AES / MVS cartridge: how the console sees the regions (S-NG-CART, part 4).
//!
//! This module holds the specification and its first implementation: the
//! [`Cartridge`] regions, the [`PWindows`] bank latch, the NEO-ZMC
//! [`z80_banking::Z80Banks`] and the [`pcm_buses::PcmRegions`] routing
//! (I-NG-CORE1, #874). Running protection devices remain I-NG-PROT cuts. The regions and load operations are in
//! `top-content::neogeo::layout`. The Z80 side is in [`z80_banking`] and the
//! sample buses are in [`pcm_buses`]. Protection and encryption recipes
//! (S-NG-PROT) are in [`protection`].
//!
//! # Used in
//!
//! The Neo Geo AES console and the MVS boards of one, two, four and six slots.
//! A cartridge is the same on both. What differs per console is which slot is
//! active and the BIOS side of the vector overlay (S-NG-SYS, S-NG-MVS).
//!
//! # Overview
//!
//! The 68000 sees the P region through two windows, a fixed one and a banked
//! one. The Z80 sees M1 through four banked windows. The YM2610 sees V through
//! two 24-bit buses. The LSPC2 reads C and S directly. A plain cartridge has no
//! logic of its own for P. The bank latch is a few gates on the PROG board. The
//! Z80 banking is the NEO-ZMC logic on the CHA board \[1]\[2].
//!
//! # Register / port map (68000 side)
//!
//! ```text
//! Address                Access   Function
//! $000000..$0FFFFF       read     fixed P window (first 1 MiB of P). The first $80 bytes
//!                                 can show the BIOS vectors (S-NG-SYS)
//! $200000..$2FFFFF       read     banked P window (1 MiB, bank chosen below)
//! $2FFFF0..$2FFFFF       write    P bank register (any address in these 16 bytes)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Windows.** The fixed window maps P offset 0 to `$0FFFFF`. The banked
//!    window shows 1 MiB of P starting at `$100000 + 1 MiB * bank`. P offset
//!    `$100000` is therefore bank 0 and the banked window never shows the
//!    first MiB at a non-zero bank. With bank latch values `0..=7`, P is at
//!    most 9 MiB, which matches the largest catalogue entry (`$900000`) \[3]\[4]\[5].
//!    Confidence `consensus` (MAME, Geolith, `FBNeo`).
//! 2. **Which register bits.** The bank number is the low three bits of the
//!    written value. The register decodes the whole 16-byte range
//!    `$2FFFF0..$2FFFFF` with no sub-decode. Confidence `consensus` for the
//!    range and the three bits \[3]\[4]\[5].
//! 3. **Reset and power-on.** With a P larger than 1 MiB, the banked window shows
//!    bank 0 (offset `$100000`). With a P of 1 MiB or less, the banked window
//!    shows P offset 0 (a second view of the fixed window). Confidence
//!    `consensus` (MAME and Geolith and `FBNeo` set the same initial base)
//!    \[3]\[4]\[5]. Whether a reset clears the latch is observed divergence: MAME
//!    has no reset hook for it and keeps the value, Geolith's reset path
//!    clears it and `FBNeo`'s reset zeroes its bank variable \[3]\[4]\[5].
//!    `single-source` for each; the hardware answer is U-2419.
//! 4. **Bank beyond the P data.** A bank is mapped only when `(bank + 1) MiB`
//!    is below the P size; otherwise the window falls back to bank 0. MAME
//!    tests exactly this, so for P of exactly 3 MiB banks 0 and 1 are valid
//!    and 2 to 7 give bank 0 (a partly-present bank, such as bank 1 of a
//!    2.5 MiB P, is still mapped). `FBNeo` does the same \[3]\[5]. Geolith masks the
//!    value with a mask from the bank count and therefore maps some invalid
//!    values to valid banks (3 MiB P: value 3 gives bank 1) \[4]. Contract:
//!    MAME (the cartridge reference), `consensus (MAME, FBNeo)`; the Geolith
//!    difference is recorded. Boards with a larger or different latch (PVC,
//!    SMA, KOF98 overlay, the P transform sets) are S-NG-PROT.
//! 5. **P of 1 MiB or less ignores the register.** MAME leaves the window at
//!    offset 0 and does not accept a non-zero bank when P is at most 1 MiB \[3].
//!    `FBNeo` maps the window to the P data directly and has no latch for these
//!    sizes \[5]. Geolith's mask is zero and it computes `$100000` for any value,
//!    which is outside a 1 MiB P \[4]. Contract: MAME, `single-source (MAME)`,
//!    with U-2418 for what a real board reads there.
//! 6. **Byte and word writes.** MAME's handler takes the full 16-bit data with no
//!    byte-lane information and uses `value & 7`. Geolith and `FBNeo` accept a
//!    byte write to any address in the range and use the byte value, whatever
//!    the address parity \[3]\[4]\[5]. Contract: a write of any width latches
//!    `value & 7`, where `value` is the 16-bit word for a word write and the
//!    written byte for a byte write at either address parity. Confidence
//!    `consensus (Geolith, FBNeo)` for the byte path and `single-source (MAME)`
//!    for the word path. Whether the hardware latch sees D0..D2 of the low lane
//!    only, so that even-address byte writes would not latch, is U-2419.
//! 7. **P region size and wrap in the fixed window.** The fixed window reads the
//!    zero fill beyond the loaded P data (layout quirk 3). `FBNeo` mirrors the
//!    data. Contract: MAME. U-2418.
//! 8. **Cartridge RAM windows.** Some titles have cartridge RAM or I/O in the
//!    banked window (for example `$200000..$201FFF` or `$2FE000..$2FFFFF`).
//!    That is device behaviour for S-NG-PROT and S-NG-MVS, not this spec. The
//!    bank latch rule above applies only where no device claims the address.
//! 9. **Slot change.** Switching the active MVS slot replaces P, C, S, M1 and
//!    V together and resets the bank state and the Z80 banks (S-NG-MVS settles
//!    what resets). This spec states only that every region is per slot.
//! 10. **C and S are not windowed.** They are read by the LSPC2 through its own
//!     address latches, so the 68000 has no view of C or S through this
//!     interface. S-NG-AV settles the fetch timing.
//!
//! # Region to bus map
//!
//! ```text
//! Region  Reader         Address space seen by the reader
//! P       68000          24-bit, two windows (above)
//! S       LSPC2          tile code * 32 (12 bits, plus fix-bank bits on some boards)
//! M1      Z80            16-bit, 32 KiB fixed + four banked windows (z80_banking)
//! VA      YM2610 ADPCM-A 24-bit logical byte address (pcm_buses)
//! VB      YM2610 ADPCM-B 24-bit logical byte address (pcm_buses)
//! C       LSPC2          tile code * 128 (20 bits)
//! ```
//!
//! # Known unknowns
//!
//! - U-2418: reads past the loaded P data, and for P at most 1 MiB.
//! - U-2419: bank latch reset value, byte-lane and width of the latch write.
//!
//! # References
//!
//! 1. MAME board notes: CHA and PROG split and chip functions (`ref:
//!    MAME@7713cf7:src/mame/snk/neogeo.cpp:185-212`). `single-source (MAME)`
//!    quoting the community wiki (not re-read).
//! 2. Board list (MVS CHA and PROG names, `neogeo.cpp:214-262`), used only for
//!    the region-to-board split.
//! 3. MAME banked window (`ref: MAME@7713cf7:src/mame/snk/neogeo.cpp:1141-1160`
//!    register, `:1300-1311` initial base, `:1392-1420` slot setup, `:1412-1413`
//!    window and register range).
//! 4. Geolith banked window (`ref: Geolith@b165a0d:src/geo_m68k.c:196-215`
//!    default board, `:1280-1296` reset, `:1471-1479` mask).
//! 5. `FBNeo` banked window (`ref:
//!    FBNeo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:982-999` register,
//!    `:1032-1052` handlers, `:1205-1241` mapping).
//!
//! Provenance. The three emulators were read at the pinned revisions of
//! `docs/process/CLEAN-ROOM.md`. No code is copied. The 3-bit latch width and
//! the 9 MiB maximum agree with the catalogue facts of the layout module.

pub mod pcm_buses;
pub mod protection;
pub mod z80_banking;

use alloc::boxed::Box;
use top_state::{pod_enum, pod_struct};

/// Bytes in one P window and in one bank step.
pub const MIB: usize = 0x10_0000;
/// Size in bytes of the battery-backed cartridge RAM on `BrezzaSoft`
/// cartridges (`jockeygp`, `vliner`; S-NG-PROT R6, quirk 49).
pub const CART_RAM_8K_BYTES: usize = 0x2000;
/// Cartridge region count of the prepared image that this module reads.
pub const REGIONS: usize = 6;
/// Byte offset of the `"NEO-GEO"` signature in normalized big-endian P ROM.
pub const HEADER_MAGIC_OFFSET: usize = 0x100;
/// Seven-byte `"NEO-GEO"` header signature at [`HEADER_MAGIC_OFFSET`].
pub const HEADER_MAGIC: [u8; 7] = *b"NEO-GEO";
/// Byte offset of the 16-bit big-endian BCD NGH number in normalized P ROM.
pub const HEADER_NGH_OFFSET: usize = 0x108;
/// The three linkable NGH numbers in 68000 BCD form (S-NG-MVS quirk 21):
/// Riding Hero (`006`), League Bowling (`019`) and Thrash Rally (`038`).
pub const LINKABLE_NGH: [u16; 3] = [0x0006, 0x0019, 0x0038];

/// The multi-play link-cable hardware profile of a cartridge PROG board
/// (S-NG-MVS quirks 21, 22, 26 and 28).
///
/// Only Riding Hero (NGH 006), League Bowling (NGH 019) and Thrash Rally
/// (NGH 038) carry the communications MCU window at `$200000`/`$200001`.
/// The discriminants feed the configuration fingerprint, so they never change.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum LinkProfile {
    /// Plain cartridge: `$200000`/`$200001` belongs to the banked P window.
    #[default]
    None = 0,
    /// Linkable PROG board (PROG-HERO / PROG42G-COM): `$200000`/`$200001`
    /// answers as the link window on both AES and MVS.
    Linkable = 1,
}

impl LinkProfile {
    /// Select the link profile from a 16-bit BCD NGH number (`0x0006`, `0x0019`
    /// or `0x0038`; S-NG-MVS quirk 21).
    #[must_use]
    pub const fn from_ngh(ngh: u16) -> Self {
        if is_linkable_ngh(ngh) {
            Self::Linkable
        } else {
            Self::None
        }
    }

    /// Select the link profile from the `"NEO-GEO"` header of a normalized
    /// big-endian P region (S-NG-MVS quirks 21 and 28).
    #[must_use]
    pub fn from_program(p: &[u8]) -> Self {
        program_ngh(p).map_or(Self::None, Self::from_ngh)
    }

    /// Whether this cartridge carries the link window.
    #[must_use]
    pub const fn is_linkable(self) -> bool {
        matches!(self, Self::Linkable)
    }
}

/// Whether `ngh` (16-bit BCD) is one of the three linkable titles (S-NG-MVS
/// quirk 21): Riding Hero (`0x0006`), League Bowling (`0x0019`) or Thrash
/// Rally (`0x0038`).
#[must_use]
pub const fn is_linkable_ngh(ngh: u16) -> bool {
    matches!(ngh, 0x0006 | 0x0019 | 0x0038)
}

/// Read the 16-bit big-endian BCD NGH number at `$0108` of a normalized P
/// region, when `$0100..$0107` holds `"NEO-GEO"`.
#[must_use]
pub fn program_ngh(p: &[u8]) -> Option<u16> {
    if p.get(HEADER_MAGIC_OFFSET..HEADER_MAGIC_OFFSET + HEADER_MAGIC.len())
        != Some(HEADER_MAGIC.as_slice())
    {
        return None;
    }
    let bytes = p.get(HEADER_NGH_OFFSET..HEADER_NGH_OFFSET + 2)?;
    Some(u16::from_be_bytes([bytes[0], bytes[1]]))
}

/// The fix bank type of a recipe (S-NG-AV LSPC §9.4, S-NG-PROT recipe table).
///
/// It is a parameter the recipe hands to the LSPC fetch adapter, not a device:
/// the cartridge chip that adds the bank bits is not modelled as state. It has
/// a visible effect only when S is larger than 128 KiB. The discriminants feed
/// the configuration fingerprint, so they never change.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum FixBank {
    /// The plain map. Larger S data is not banked.
    #[default]
    None = 0,
    /// One bank per map row, from the marker words at VRAM `$7500` and `$7580`.
    PerLine = 1,
    /// One bank per map cell, from the packed words at VRAM `$7500` to `$75DF`.
    PerTile = 2,
}

/// NEO-SMA chip variant shared by the load-time `SmaP` transform (S-NG-PROT T4)
/// and the runtime `SmaDevice` (S-NG-PROT R1).
///
/// The discriminants match the S-NG-PROT variant order (`0..=5`) and are stable.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[repr(u8)]
pub enum SmaVariant {
    /// `kof99`, `kof99h`, `kof99e`, `kof99k`.
    Kof99 = 0,
    /// `garou`, `garouha`.
    Garou = 1,
    /// `garouh`.
    Garouh = 2,
    /// `mslug3`.
    Mslug3 = 3,
    /// `mslug3a`.
    Mslug3a = 4,
    /// `kof2000`.
    Kof2000 = 5,
}

impl SmaVariant {
    /// All six NEO-SMA variants in S-NG-PROT order.
    pub const ALL: [Self; 6] = [
        Self::Kof99,
        Self::Garou,
        Self::Garouh,
        Self::Mslug3,
        Self::Mslug3a,
        Self::Kof2000,
    ];

    /// Zero-based variant index (`0..6`).
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }

    /// Canonical proposed `SmaP` transform recipe token (S-NG-PROT T4).
    #[must_use]
    pub const fn p_transform_token(self) -> &'static str {
        match self {
            Self::Kof99 => "sma-p-kof99",
            Self::Garou => "sma-p-garou",
            Self::Garouh => "sma-p-garouh",
            Self::Mslug3 => "sma-p-mslug3",
            Self::Mslug3a => "sma-p-mslug3a",
            Self::Kof2000 => "sma-p-kof2000",
        }
    }

    /// Canonical proposed `SmaDevice` recipe token (S-NG-PROT R1).
    #[must_use]
    pub const fn device_token(self) -> &'static str {
        match self {
            Self::Kof99 => "sma-kof99",
            Self::Garou => "sma-garou",
            Self::Garouh => "sma-garouh",
            Self::Mslug3 => "sma-mslug3",
            Self::Mslug3a => "sma-mslug3a",
            Self::Kof2000 => "sma-kof2000",
        }
    }

    /// Corresponding [`ProtectionKind`] variant for this SMA chip.
    #[must_use]
    pub const fn protection_kind(self) -> ProtectionKind {
        match self {
            Self::Kof99 => ProtectionKind::SmaKof99,
            Self::Garou => ProtectionKind::SmaGarou,
            Self::Garouh => ProtectionKind::SmaGarouh,
            Self::Mslug3 => ProtectionKind::SmaMslug3,
            Self::Mslug3a => ProtectionKind::SmaMslug3a,
            Self::Kof2000 => ProtectionKind::SmaKof2000,
        }
    }
}

/// Which runtime protection device the cartridge carries (S-NG-PROT R1–R6).
///
/// The discriminants feed the configuration fingerprint, so they never change.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum ProtectionKind {
    /// Plain cartridge: only the standard P bank latch (`$2FFFF0..=$2FFFFF`).
    #[default]
    None = 0,
    /// `PRO-CT0` / `ALPHA-8921` challenge-response serializer (`fatfury2`, `ssideki`, R4).
    ProCt0 = 1,
    /// KOF98 `$000100..=$000103` header overlay (`kof98`, R3).
    Kof98Overlay = 2,
    /// Metal Slug X serial protection (`mslugx`, R5).
    MslugxSerial = 3,
    /// `NEO-PVC` cartridge RAM, colour conversion and banking (`mslug5`, `svc`, `kof2003`, R2).
    Pvc = 4,
    /// NEO-SMA protection (`kof99`, `kof99h`, `kof99e`, `kof99k`, R1).
    SmaKof99 = 5,
    /// NEO-SMA protection (`garou`, `garouha`, R1).
    SmaGarou = 6,
    /// NEO-SMA protection (`garouh`, R1).
    SmaGarouh = 7,
    /// NEO-SMA protection (`mslug3`, R1).
    SmaMslug3 = 8,
    /// NEO-SMA protection (`mslug3a`, R1).
    SmaMslug3a = 9,
    /// NEO-SMA protection (`kof2000`, R1).
    SmaKof2000 = 10,
}

impl ProtectionKind {
    /// Return the [`SmaVariant`] when this cartridge carries a NEO-SMA device.
    #[must_use]
    pub const fn sma_variant(self) -> Option<SmaVariant> {
        match self {
            Self::SmaKof99 => Some(SmaVariant::Kof99),
            Self::SmaGarou => Some(SmaVariant::Garou),
            Self::SmaGarouh => Some(SmaVariant::Garouh),
            Self::SmaMslug3 => Some(SmaVariant::Mslug3),
            Self::SmaMslug3a => Some(SmaVariant::Mslug3a),
            Self::SmaKof2000 => Some(SmaVariant::Kof2000),
            Self::None | Self::ProCt0 | Self::Kof98Overlay | Self::MslugxSerial | Self::Pvc => None,
        }
    }

    /// Whether this cartridge carries any NEO-SMA protection variant.
    #[must_use]
    pub const fn is_sma(self) -> bool {
        self.sma_variant().is_some()
    }
}

pod_enum!(ProtectionKind: u8 {
    None = 0,
    ProCt0 = 1,
    Kof98Overlay = 2,
    MslugxSerial = 3,
    Pvc = 4,
    SmaKof99 = 5,
    SmaGarou = 6,
    SmaGarouh = 7,
    SmaMslug3 = 8,
    SmaMslug3a = 9,
    SmaKof2000 = 10,
});

/// Whether `HACK-0028` (Metal Slug X `$0FFF` work-RAM read shortcut) is enabled.
///
/// Matches `docs/hacks/REGISTRY.toml` (`default = true`). Disabling it lets a
/// strict run reproduce the unmodelled failure (S-NG-PROT quirk 47, U-2436).
/// Ignored unless [`Cartridge::protection`] is [`ProtectionKind::MslugxSerial`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum MslugxWorkRamHack {
    /// Strict mode: `$0FFF` returns `0` without reading 68000 work RAM.
    Disabled = 0,
    /// Registry default: `$0FFF` reads 68000 work RAM at `$10F00A` (`HACK-0028`).
    #[default]
    Enabled = 1,
}

/// Battery-backed cartridge RAM and auxiliary I/O profile for `BrezzaSoft`
/// cartridges (S-NG-PROT R6, quirks 49–52, U-2437).
///
/// Orthogonal to [`ProtectionKind`] and [`LinkProfile`]. The discriminants
/// feed the configuration fingerprint, so they never change.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum CartRamProfile {
    /// Plain cartridge: no cartridge-side battery RAM or V-Liner I/O.
    #[default]
    None = 0,
    /// 8 KiB battery-backed RAM at `$200000..=$201FFF` (`jockeygp`, `jockeygpa`).
    Ram8K = 1,
    /// 8 KiB battery-backed RAM at `$200000..=$201FFF` plus V-Liner operator
    /// panel and auxiliary input ports at `$280000` and `$2C0000` (`vliner*`).
    Ram8KVlinerIo = 2,
}

pod_enum!(CartRamProfile: u8 {
    None = 0,
    Ram8K = 1,
    Ram8KVlinerIo = 2,
});

impl CartRamProfile {
    /// Byte length of the cartridge battery RAM (`8192` when present, `0` otherwise).
    #[must_use]
    pub const fn ram_bytes(self) -> usize {
        match self {
            Self::None => 0,
            Self::Ram8K | Self::Ram8KVlinerIo => CART_RAM_8K_BYTES,
        }
    }

    /// Whether the cartridge carries the 8 KiB battery-backed RAM window.
    #[must_use]
    pub const fn has_ram(self) -> bool {
        !matches!(self, Self::None)
    }

    /// Whether the cartridge carries the V-Liner `$280000` / `$2C0000` input ports.
    #[must_use]
    pub const fn has_vliner_io(self) -> bool {
        matches!(self, Self::Ram8KVlinerIo)
    }
}

/// The six normalized regions of one cartridge, in guest order (S-NG-CART
/// layout part 1). The core never pads a region to a power of two. A region
/// the recipe did not declare is empty. The regions are media: they stay
/// outside state and rewind, and identity carries their digests.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Cartridge {
    /// 68000 program, big-endian bytes.
    pub p: Box<[u8]>,
    /// Fix-layer tiles, 32 bytes per 8 by 8 tile.
    pub s: Box<[u8]>,
    /// Z80 program, stored once.
    pub m1: Box<[u8]>,
    /// ADPCM-A samples.
    pub va: Box<[u8]>,
    /// ADPCM-B samples. `None` routes the B bus to [`Self::va`] (`pcm_buses` quirk 2).
    pub vb: Option<Box<[u8]>>,
    /// Sprite tiles, 128 bytes per 16 by 16 tile in the cartridge plane order.
    pub c: Box<[u8]>,
    /// The recipe's fix bank type, which the LSPC adapter receives.
    pub fix_bank: FixBank,
    /// The recipe's runtime protection device, if any.
    pub protection: ProtectionKind,
    /// Policy for `HACK-0028` when [`Self::protection`] is [`ProtectionKind::MslugxSerial`].
    pub mslugx_workram_hack: MslugxWorkRamHack,
    /// Multi-play link-cable hardware profile of the cartridge PROG board.
    pub link: LinkProfile,
    /// Battery-backed cartridge RAM and V-Liner I/O profile (`BrezzaSoft`, R6).
    pub cart_ram: CartRamProfile,
}

impl Cartridge {
    /// The ADPCM bus routing of this cartridge.
    #[must_use]
    pub fn pcm(&self) -> pcm_buses::PcmRegions<'_> {
        pcm_buses::PcmRegions {
            a: &self.va,
            b: self.vb.as_deref(),
        }
    }

    /// Z80 bank state at power-on for this cartridge's M1.
    #[must_use]
    pub fn z80_banks(&self) -> z80_banking::Z80Banks {
        z80_banking::Z80Banks::linear()
    }
}

/// The P bank latch and its two windows (S-NG-CART quirks 1 to 6).
///
/// The state is the *effective* bank: a written value that the P size cannot
/// map has already fallen back to bank 0 (quirk 4), so equal states always
/// show equal windows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PWindows {
    bank: u8,
}

pod_struct!(PWindows { 1 => bank: u8 => 0..8 });

impl Default for PWindows {
    fn default() -> Self {
        Self::new()
    }
}

impl PWindows {
    /// Power-on and slot-switch state: bank 0 (quirk 3).
    #[must_use]
    pub const fn new() -> Self {
        Self { bank: 0 }
    }

    /// The effective bank number, `0..=7`.
    #[must_use]
    pub const fn bank(self) -> u8 {
        self.bank
    }

    /// Whether `p_len` can map `bank`: a bank is mapped only when
    /// `(bank + 1) MiB` is below the P size (quirk 4).
    #[must_use]
    pub const fn maps(p_len: usize, bank: u8) -> bool {
        (bank as usize + 1) * MIB < p_len
    }

    /// A write to `$2FFFF0..=$2FFFFF` of any width and either byte lane
    /// latches `value & 7` (quirk 6). A P of 1 MiB or less ignores the write
    /// (quirk 5). A bank the P cannot map falls back to bank 0 (quirk 4).
    pub fn write(&mut self, p_len: usize, value: u16) {
        self.try_write(p_len, value);
    }

    /// Whether the cartridge accepts this latch write, including a reselect.
    pub fn try_write(&mut self, p_len: usize, value: u16) -> bool {
        if p_len <= MIB {
            return false;
        }
        let bank = (value & 7) as u8;
        self.bank = if Self::maps(p_len, bank) { bank } else { 0 };
        true
    }

    /// Whether a restored latch value is consistent with a P of `p_len` bytes.
    #[must_use]
    pub const fn valid(self, p_len: usize) -> bool {
        self.bank < 8 && (self.bank == 0 || Self::maps(p_len, self.bank))
    }

    /// The P offset that the banked window shows at its first byte.
    ///
    /// P of 1 MiB or less shows offset 0, a second view of the fixed window
    /// (quirk 3).
    #[must_use]
    pub const fn banked_base(self, p_len: usize) -> usize {
        if p_len <= MIB {
            0
        } else {
            MIB + MIB * self.bank as usize
        }
    }

    /// One byte of the fixed window `$000000..=$0FFFFF`. Bytes past the loaded
    /// region read zero (layout quirk 3, U-2418).
    #[must_use]
    pub fn read_fixed(p: &[u8], address: u32) -> u8 {
        p.get(Self::window_offset(address)).copied().unwrap_or(0)
    }

    /// Byte within either P window, before adding the selected base.
    #[must_use]
    pub const fn window_offset(address: u32) -> usize {
        (address as usize) & (MIB - 1)
    }

    /// One byte of the banked window `$200000..=$2FFFFF`.
    #[must_use]
    pub fn read_banked(self, p: &[u8], address: u32) -> u8 {
        let offset = self.banked_base(p.len()) + Self::window_offset(address);
        p.get(offset).copied().unwrap_or(0)
    }
}

#[cfg(test)]
#[allow(clippy::cast_possible_truncation)] // Fixture bytes are patterns, not values.
mod tests {
    use super::*;

    fn p(mibs: usize) -> alloc::vec::Vec<u8> {
        // Byte value identifies the MiB it lives in.
        (0..mibs * MIB).map(|i| (i / MIB) as u8 + 1).collect()
    }

    #[test]
    fn large_p_shows_bank_zero_at_the_second_mib_after_reset() {
        let p = p(3);
        let w = PWindows::new();
        assert_eq!(PWindows::read_fixed(&p, 0), 1);
        assert_eq!(w.read_banked(&p, 0x20_0000), 2);
        assert_eq!(w.banked_base(p.len()), MIB);
    }

    #[test]
    fn bank_write_uses_three_bits_and_maps_only_when_below_the_p_size() {
        let p = p(3);
        let mut w = PWindows::new();
        w.write(p.len(), 1);
        assert_eq!(w.read_banked(&p, 0x20_0000), 3);
        // Banks 2 to 7 do not fit a 3 MiB P and fall back to bank 0.
        for value in [2, 3, 7] {
            w.write(p.len(), 1);
            w.write(p.len(), value);
            assert_eq!(w.bank(), 0, "value {value}");
        }
        // Only the low three bits count, for a word and for a byte alike.
        w.write(p.len(), 0xfff9);
        assert_eq!(w.bank(), 1);
        assert!(w.valid(p.len()));
    }

    #[test]
    fn partly_present_bank_is_mapped_and_reads_zero_past_the_data() {
        let mut p = p(2);
        p.extend_from_slice(&alloc::vec![9u8; MIB / 2]);
        let mut w = PWindows::new();
        w.write(p.len(), 1);
        assert_eq!(w.bank(), 1);
        assert_eq!(w.read_banked(&p, 0x20_0000), 9);
        assert_eq!(w.read_banked(&p, 0x28_0000), 0);
    }

    #[test]
    fn p_of_one_mib_or_less_ignores_the_latch_and_mirrors_the_fixed_window() {
        let p = p(1);
        let mut w = PWindows::new();
        w.write(p.len(), 3);
        assert_eq!(w.bank(), 0);
        assert_eq!(w.read_banked(&p, 0x20_0000), PWindows::read_fixed(&p, 0));
        let half = alloc::vec![5u8; MIB / 2];
        assert_eq!(PWindows::read_fixed(&half, 0x0f_0000), 0);
        assert!(PWindows::new().valid(half.len()));
    }

    #[test]
    fn a_restored_bank_the_p_cannot_map_is_invalid() {
        // Bank 3 maps only while 4 MiB is below the P size, so a 5 MiB P keeps it.
        let mut w = PWindows::new();
        w.write(5 * MIB, 3);
        assert_eq!(w.bank(), 3);
        assert!(w.valid(5 * MIB));
        assert!(!w.valid(4 * MIB));
        assert!(!w.valid(2 * MIB));
        assert!(!w.valid(MIB));
        // A write the P cannot map never leaves an invalid latch behind.
        w.write(4 * MIB, 3);
        assert_eq!(w.bank(), 0);
        assert!(w.valid(4 * MIB));
    }

    fn headered_p(ngh: u16) -> alloc::vec::Vec<u8> {
        let mut rom = alloc::vec![0u8; 0x200];
        rom[HEADER_MAGIC_OFFSET..HEADER_MAGIC_OFFSET + HEADER_MAGIC.len()]
            .copy_from_slice(&HEADER_MAGIC);
        rom[HEADER_NGH_OFFSET..HEADER_NGH_OFFSET + 2].copy_from_slice(&ngh.to_be_bytes());
        rom
    }

    #[test]
    fn program_ngh_reads_the_big_endian_bcd_word_behind_the_header_magic() {
        assert_eq!(program_ngh(&[]), None);
        assert_eq!(program_ngh(&alloc::vec![0u8; 0x200]), None);
        assert_eq!(program_ngh(&headered_p(0x0006)), Some(0x0006));
        assert_eq!(program_ngh(&headered_p(0x0019)), Some(0x0019));
        assert_eq!(program_ngh(&headered_p(0x0038)), Some(0x0038));
        assert_eq!(program_ngh(&headered_p(0x0242)), Some(0x0242));
        // Truncated before the NGH word returns None even when magic matches.
        let truncated = &headered_p(0x0006)[..=HEADER_NGH_OFFSET];
        assert_eq!(program_ngh(truncated), None);
    }

    #[test]
    fn link_profile_selects_only_the_three_linkable_bcd_ngh_numbers() {
        for ngh in LINKABLE_NGH {
            assert!(is_linkable_ngh(ngh), "{ngh:#06x}");
            assert_eq!(LinkProfile::from_ngh(ngh), LinkProfile::Linkable);
            assert!(LinkProfile::from_ngh(ngh).is_linkable());
            assert_eq!(
                LinkProfile::from_program(&headered_p(ngh)),
                LinkProfile::Linkable
            );
        }
        // Decimal 19 (0x0013) and 38 (0x0026) are not BCD NGH 019 / 038.
        for other in [0x0000, 0x0001, 19, 38, 0x0242, 0xffff] {
            assert!(!is_linkable_ngh(other), "{other:#06x}");
            assert_eq!(LinkProfile::from_ngh(other), LinkProfile::None);
            assert!(!LinkProfile::from_ngh(other).is_linkable());
            assert_eq!(
                LinkProfile::from_program(&headered_p(other)),
                LinkProfile::None
            );
        }
        // Without the "NEO-GEO" header signature, bytes at $108 never trigger a profile.
        let mut raw = alloc::vec![0u8; 0x200];
        raw[HEADER_NGH_OFFSET..HEADER_NGH_OFFSET + 2].copy_from_slice(&0x0006u16.to_be_bytes());
        assert_eq!(LinkProfile::from_program(&raw), LinkProfile::None);
    }
}
