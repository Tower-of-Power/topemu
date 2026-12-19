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
/// Cartridge region count of the prepared image that this module reads.
pub const REGIONS: usize = 6;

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
}

pod_enum!(ProtectionKind: u8 {
    None = 0,
    ProCt0 = 1,
    Kof98Overlay = 2,
    MslugxSerial = 3,
});

/// Whether `HACK-0028` (Metal Slug X `$0FFF` work-RAM read shortcut) is enabled.
///
/// Matches `docs/hacks/REGISTRY.toml` (`default = true`). Disabling it lets a
/// strict run reproduce the unmodelled failure (S-NG-PROT quirk 47, U-2436).
/// Ignored unless [`Cartridge::protection`] is [`ProtectionKind::MslugxSerial`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum MslugxWorkRamHack {
    /// Strict mode: `$0FFF` returns `0` without reading 68000 work RAM.
    Disabled = 0,
    /// Registry default: `$0FFF` reads 68000 work RAM at `$10F00A` (`HACK-0028`).
    Enabled = 1,
}

impl Default for MslugxWorkRamHack {
    fn default() -> Self {
        Self::Enabled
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
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PWindows {
    bank: u8,
}

pod_struct!(PWindows { 1 => bank: u8 => 0..8 });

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
        if p_len <= MIB {
            return;
        }
        let bank = (value & 7) as u8;
        self.bank = if Self::maps(p_len, bank) { bank } else { 0 };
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
        p.get((address as usize) & (MIB - 1)).copied().unwrap_or(0)
    }

    /// One byte of the banked window `$200000..=$2FFFFF`.
    #[must_use]
    pub fn read_banked(self, p: &[u8], address: u32) -> u8 {
        let offset = self.banked_base(p.len()) + ((address as usize) & (MIB - 1));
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
}
