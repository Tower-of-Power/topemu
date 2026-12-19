// SPDX-License-Identifier: MPL-2.0
//! Mega Drive / Genesis address decode, lane helpers, and PBC host decode.
//!
//! # Overview
//!
//! This module decodes every bus cycle on a standalone Mega Drive / Genesis in
//! native 16-bit mode and in original Power Base Converter (PBC) compatibility
//! mode. It maps a [`CycleReq`] and the board's current latch snapshot ([`Map`])
//! to a [`Route`] carrying the selected [`Target`], the effective target
//! address, and the local bus reservation bitmask ([`Bus::Main`],
//! [`Bus::Sound`]). Scheduler timing, `/DTACK` readiness, side effects, and
//! expansion-connector overrides (`32X`, Mega CD, SVP) remain in
//! `top-core::md`.
//!
//! Native mode covers four coupled decode surfaces:
//!
//! - The 24-bit main 68000 bus (`$000000-$FFFFFF`), including mirrored Work
//!   RAM, bare-board floating/open regions, I/O and control pages, and the
//!   `TMSS` overlay and lock latches (`consensus` \[1]\[2]\[10]\[11], `hw-measured`
//!   \[2]).
//! - The 68000-to-Z80 aperture (`$A00000-$A0FFFF`), masked to 15 bits when
//!   the sound bus is granted to the main CPU (`hw-measured` \[2], `consensus`
//!   \[10]\[11]).
//! - The Z80 local map (`$0000-$7EFF`), its direct VDP/PSG window
//!   (`$7F00-$7F1F`), and its 9-bit banked bridge into the 24-bit main map
//!   (`$8000-$FFFF`) (`official` \[1]\[4], `consensus` \[10]\[11]).
//! - The sparse VDP/PSG aperture inside `$C00000-$DFFFFF` (`hw-measured` \[2],
//!   `single-source` \[11]).
//!
//! Compatibility mode (`pbc_sound`) models the host ASIC port and memory
//! selection when `/M3` is held low by an original Power Base Converter while
//! the Z80 owns the bus (`single-source` \[12]\[13]\[14]).
//!
//! # Register / port map
//!
//! ## Main 68000 bus (`$000000-$FFFFFF`, masked to 24 bits)
//!
//! Intervals are inclusive. Bare-board targets without an expansion or
//! cartridge responder return [`Target::Float`] (acknowledged, undriven lanes)
//! or [`Target::Open`] (unacknowledged open wait).
//!
//! ```text
//! Address                 Target              Notes / evidence
//! $000000-$3FFFFF         TmssRom / Cartridge TmssRom when internal_boot is set; else Cartridge /CE0 [1][2][9][11] (consensus; overlay qualifiers single-source [9])
//! $400000-$7FFFFF         Float               High external window (bare board) [2][9] (hw-measured / single-source)
//! $800000-$9FFFFF         Open                Reserved expansion space [2] (hw-measured)
//! $A00000-$A0FFFF         Z80 aperture/Float  15-bit mirror on Bus::Sound when sound_accessible; else Float on Bus::Main [2][10][11] (hw-measured / consensus)
//! $A10000-$A10001         Version             Hardware version byte register [1][10] (official)
//! $A10002-$A1001F         Io                  Controller / serial I/O registers [1][10] (official)
//! $A10020-$A100FF         Float               I/O select page tail [9][10] (single-source; mirror hypothesis U-0141)
//! $A10100-$A10FFF         Open                Outside I/O select [9] (single-source)
//! $A11000-$A110FF         MemoryMode          Development memory-mode page [1][11] (official / single-source)
//! $A11100-$A111FF         BusRequest          Z80 BUSREQ / BUSACK page [1][9][10] (official / single-source)
//! $A11200-$A112FF         Reset               Z80 RESET control page [1][10] (official / single-source)
//! $A11300-$A113FF         Float               Unused control page [9][11] (single-source)
//! $A11400-$A11FFF         Open                Outside control decode [9][11] (single-source)
//! $A12000-$A120FF         Float               Expansion /FDC select page [9][11] (single-source)
//! $A12100-$A12FFF         Open                Outside /FDC select [9] (single-source)
//! $A13000-$A130FF         Float               Cartridge /TIME select page [9][11] (single-source)
//! $A13100-$A13FFF         Open                Outside /TIME select [9] (single-source)
//! $A14000, $A14002        Signature / Open    Word-only when tmss is enabled [1][9][11] (single-source; byte acceptance U-0141)
//! $A14100-$A14101         BootSelect / Open   Lower-lane write/access when tmss is enabled [9][10][11] (consensus; readback U-0141)
//! $A14004-$A14FFF         Open                Remaining TMSS pages [9][11] (single-source, U-0141)
//! $A15000-$BFFFFF         Open                Reserved space on bare board [2][8] (single-source)
//! $C00000-$DFFFFF         VDP/PSG / Open      Sparse mask when unlocked; else Open [2][11] (hw-measured / single-source)
//! $E00000-$FFFFFF         WorkRam             64 KiB Work RAM mirrored across 2 MiB [2][10] (hw-measured)
//! ```
//!
//! ## `$A00000` Z80 aperture (offset `address & $7FFF`, granted bridge)
//!
//! ```text
//! Offset        Target       Notes / evidence
//! $0000-$3FFF   SoundRam     8 KiB Z80 RAM mirrored (low 13 bits) [2][10] (hw-measured / consensus)
//! $4000-$5FFF   Ym           FM chip register/status window [1][2][10] (consensus)
//! $6000-$60FF   Bank         Serial bank-shift register write / float read [1][2] (consensus; partial sequence U-0125)
//! $6100-$7EFF   SoundFloat   Unmapped local Z80 space [2][10] (single-source, U-0095)
//! $7F00-$7FFF   Open         Loopback to occupied main bus returns open wait [2][10] (hw-measured / consensus)
//! ```
//!
//! ## Sparse VDP / PSG decode (`address & $E700E0 == $C00000`)
//!
//! Only addresses matching `selects_vdp` enter `vdp_port`, which decodes the
//! low five address bits (`address & $1F`). Ignored bits are `A8-A15`, `A19`,
//! and `A20`.
//!
//! ```text
//! Offset        Read          Write                 Notes / evidence
//! $00-$03       VdpData       VdpData               VDP data port [2][10][11] (consensus)
//! $04-$07       VdpStatus     VdpStatus             VDP status / control port [2][10][11] (consensus)
//! $08-$0F       VdpCounter    Open                  HV counter read; write is open wait [2][11] (hw-measured / single-source)
//! $10-$17       Open          Psg (lower) / Float   PSG accepts lower lane only [2][11] (hw-measured / single-source)
//! $18-$1B       Float         VdpDebug              Debug/test slot [2][10][11] (single-source, U-0003)
//! $1C-$1F       Float         VdpDebug              Debug/test register [2][10] (single-source, U-0003)
//! ```
//!
//! Note: [`vdp_port`] routes all writes at `$18-$1F` to [`Target::VdpDebug`],
//! matching the existing `top-core::md` baseline; revision-specific effects at
//! `$18-$1B` versus `$1C-$1F` remain tracked under `U-0003`.
//!
//! ## Z80 local and banked map (`$0000-$FFFF`)
//!
//! ```text
//! Address / kind          Buses           Target / translation
//! IoRead/IoWrite/Iack     Sound           SoundFloat (native MD has no Z80 I/O responder) [1][10] (consensus)
//! $0000-$3FFF             Sound           SoundRam [1][2][10] (consensus)
//! $4000-$5FFF             Sound           Ym [1][2][10] (consensus)
//! $6000-$60FF             Sound           Bank [1][2][10] (consensus, U-0125)
//! $6100-$7EFF             Sound           SoundFloat [2][10] (single-source, U-0095)
//! $7F00-$7F1F             Main | Sound    Translated to $C00000 | (addr & $1F); reads at $C00010-$C00017 -> SoundFloat [2][10][11] (consensus)
//! $7F20-$7FFF             Sound           SoundFloat (local fallback) [2][10] (single-source, U-0095)
//! $8000-$FFFF             Main | Sound    Translated to (bank << 15) | (addr & $7FFF); $A00000-$A0FFFF -> Open; $E00000-$FFFFFF reads -> SoundFloat [1][2][4][10] (consensus)
//! ```
//!
//! ## PBC compatibility-mode Z80 memory and I/O map (`pbc_sound`)
//!
//! All compatibility-mode routes reserve only [`Bus::Sound`] and preserve the
//! full masked 16-bit Z80 address on [`Route::address`].
//!
//! ```text
//! Cycle / address         Target              Notes / evidence
//! Memory $0000-$BFFF      PbcMedia            SMS cartridge / card media windows [12][13] (consensus)
//! Memory $C000-$FFFF      PbcUpper            8 KiB Work RAM and mirror / mapper strobes [12][13] (consensus)
//! Iack                    PbcUnclaimed        No IM2 device vector [12] (single-source)
//! IoRead  $40-$7F even    PbcVCounter         Live V counter [12][14] (single-source)
//! IoRead  $40-$7F odd     PbcHCounter         Latched H counter [12][14] (single-source)
//! IoRead  $80-$BF even    PbcVdpData          Buffered VDP data read [12][14] (single-source)
//! IoRead  $80-$BF odd     PbcVdpStatus        VDP status / IRQ ack read [12][14] (single-source)
//! IoRead  $C0, $DC        PbcPadA             Controller port A [12][13] (single-source, U-0442)
//! IoRead  $C1, $DD        PbcPadB             Controller port B [12][13] (single-source, U-0442)
//! IoWrite $00-$3F even    PbcMemoryControl    Memory control ($3E alias) [12][13] (single-source)
//! IoWrite $00-$3F odd     PbcPinControl       Pin control ($3F alias) [12][13] (single-source)
//! IoWrite $40-$7F any     PbcPsg              Host PSG byte write [12][14] (single-source)
//! IoWrite $80-$BF even    PbcVdpData          VDP data byte write [12][14] (single-source)
//! IoWrite $80-$BF odd     PbcVdpControl       VDP control byte write [12][14] (single-source)
//! Other IoRead / IoWrite  PbcUnclaimed        Unclaimed host port (reads $FF on MD+PBC) [12][13] (single-source, U-0442)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **24-bit mask and big-endian lanes.** [`Map::route_for`] masks every
//!    incoming address to 24 bits (`$FFFFFF`). On the 16-bit main bus, even
//!    bytes select the upper lane (`/UDS`, `D15-D8`, [`upper`]), odd bytes
//!    select the lower lane (`/LDS`, `D7-D0`, [`lower`]), and word or long
//!    beats select both lanes. A 68000 byte write duplicates its low byte onto
//!    both halves of the 16-bit word ([`bus_word`]). [`byte_value_for`] takes
//!    the low byte for byte-sized requests or non-main masters, and the high
//!    byte for main-CPU word/long accesses.
//! 2. **Z80 aperture and bank bridge.** When `sound_accessible` is set, the
//!    68000 sees the Z80 bus at `$A00000-$A0FFFF` folded by 15 bits onto
//!    [`Bus::Sound`]; offsets `$7F00-$7FFF` yield [`Target::Open`] instead of
//!    re-entering the main bus. From the Z80 side, `$7F00-$7F1F` forwards to
//!    `$C00000-$C0001F` and `$8000-$FFFF` shifts through the 9-bit `bank`
//!    register onto [`Bus::Main`] | [`Bus::Sound`]. Reads in `$C00010-$C00017`
//!    from `$7F00-$7F1F`, and reads in `$E00000-$FFFFFF` through the bank
//!    window, yield [`Target::SoundFloat`]; bank-window loopback to
//!    `$A00000-$A0FFFF` yields [`Target::Open`].
//! 3. **VDP sparse mask and PSG lower-lane gate.** Only addresses with
//!    `address & $E700E0 == $C00000` select the VDP/PSG aperture, and only when
//!    `unlocked` is true. Within `$10-$17`, writes reach [`Target::Psg`] only
//!    when [`lower`] holds (odd byte or word/long); even-byte writes return
//!    [`Target::Float`]. Reads in `$10-$17` return [`Target::Open`].
//! 4. **TMSS overlay, signature, and boot-select.** When `internal_boot` is
//!    true, `$000000-$3FFFFF` routes to [`Target::TmssRom`] instead of
//!    [`Target::Cartridge`]. When `tmss` is true, `$A14000` and `$A14002`
//!    select [`Target::Signature`] strictly for `Size::Word` transfers (byte
//!    accesses return [`Target::Open`]), and `$A14100..=$A14101` selects
//!    [`Target::BootSelect`] only when [`lower`] holds (even-byte accesses
//!    return [`Target::Open`]).
//! 5. **PBC compatibility decode preserves the full 16-bit address.**
//!    [`pbc_sound`] classifies I/O ports from the low byte `port`, yet stores
//!    the full masked `req.addr & $FFFF` on [`Route::address`] so receipts and
//!    traces retain aliased high address bits.
//! 6. **Frozen `Pod` wire schema.** [`Target`] carries 24 native variants
//!    (`0..24`) and 13 PBC variants (`24..37`) in fixed `#[repr(u8)]` order.
//!    [`Pod::describe`] emits only `Target::NATIVE` to keep the native
//!    transaction schema frozen; [`Target::describe_pbc`] appends the 13 PBC
//!    tags for the PBC layout discriminator. [`Target`] intentionally omits
//!    `Default` to satisfy the state-graph lint (`C6`).
//!
//! # Known unknowns
//!
//! - `U-0003`: VDP debug register effects per revision (`$18-$1F` writes).
//! - `U-0011`: TMSS lockout per ASIC revision, signature/selector strobes, and
//!   raw signature power-on values.
//! - `U-0095`: exact Z80-side float byte on granted reads to undecoded space.
//! - `U-0125`: Z80 bank-register partial-sequence behaviour.
//! - `U-0141`: discrete I/O tail mirrors, TMSS page tails, wrong-strobe
//!   termination, and per-ASIC `/DTACK` sample offsets.
//! - `U-0340`: TMSS ROM decode-width mirror divergences above `$07FF`.
//! - `U-0442`: PBC slot selection, cartridge entry, and port decoding.
//! - `U-0502`: compatibility-mode byte steering split inside the host ASIC.
//!
//! # References
//!
//! 1. Sega, *Genesis Technical Overview 1.00*, pp. 4-10, 72-79. `official`.
//! 2. Charles `MacDonald`, *Sega Genesis hardware notes*, §§1-1.3, 2.1-2.3.
//!    `hw-measured` where reporting measurements, else `single-source`.
//! 3. Motorola, *M68000 User's Manual*, 9th ed., §§5.2.1-5.3. `official`.
//! 4. Sega, *Genesis Software Development Manual*, v2.0 (1991-07-09), §§3, 5.1.
//!    `official`.
//! 5. Eke, Mask of Destiny, and Sik, *Z80 bus + I/O mapping redux* (2019-04-27).
//!    `single-source`.
//! 6. `TmEE`, *315-5402 board observations* (2015-10-24). `hw-measured` for the
//!    tested unit, else `single-source`.
//! 7. `SEGAChips` board/ASIC inventories and Sega VA5/VA6 schematic.
//!    `official` (schematic) / `single-source` (inventory).
//! 8. Mask of Destiny, *Teradrive Hardware Notes*. `single-source`.
//! 9. `Nuked-MD@594ca2a`: `arbiter.c:260-280,476-536,670-696`,
//!    `fc1004.c:136-186`, `iochip.c:230-253,355-379`,
//!    `tmss.c:31-74,106-112`. `single-source` (die-derived model).
//! 10. `Genesis-Plus-GX@2499cd3`: `core/genesis.c:81-113,159-173,308-335,394-455`,
//!     `core/mem68k.c:141-224,324-355,639-671,1362-1536`,
//!     `core/memz80.c:95-113,143-155,205-218`. `single-source`.
//! 11. `BlastEm@1935a96`: `genesis.c:1044-1053,1130-1161,1191-1258,1430-1434,1580-1592,1881-1901,1944-1988`.
//!     `single-source`.
//! 12. Charles `MacDonald`, *Sega Master System VDP documentation* (`msvdp-20021112.txt`),
//!     §3 and §13. `single-source`.
//! 13. `ConsoleMods`, *Master System Games Info* (PBC board routing and ports).
//!     `single-source`.
//! 14. Charles `MacDonald`, *Sega Master System technical documentation*
//!     (`smstech-20021112.txt`). `single-source`.
//! 15. Internal provenance specs carried over from
//!     `crates/top-core/src/md/board.rs` and `crates/top-core/src/md/pbc.rs`.

use top_bus::{CycleKind, CycleReq, Size};
use top_state::{Get, Pod, Put, StateError};

/// Local Mega Drive buses that a decoded route can reserve.
///
/// Discriminants fix the low two bits of [`Route::buses`] (`1 << bus as u8`):
/// bit 0 is the 68000 main bus and bit 1 is the Z80 sound bus.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Bus {
    Main = 0,
    Sound = 1,
}

impl Bus {
    #[must_use]
    pub const fn bit(self) -> u8 {
        1 << self as u8
    }
}

/// Bus initiator role used by Mega Drive address decode and lane helpers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Master {
    /// Main 68000 CPU.
    Main,
    /// Sound Z80 CPU.
    Sound,
    /// Another main-bus initiator (such as VDP DMA).
    Other,
}

/// Composition-supplied `CycleReq::master` IDs for the two Mega Drive CPUs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Masters {
    pub main: u8,
    pub sound: u8,
}

impl Masters {
    #[must_use]
    pub const fn classify(self, master: u8) -> Master {
        if master == self.main {
            Master::Main
        } else if master == self.sound {
            Master::Sound
        } else {
            Master::Other
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Target {
    Open,
    Float,
    Cartridge,
    TmssRom,
    WorkRam,
    SoundRam,
    Ym,
    Bank,
    SoundFloat,
    Version,
    Io,
    MemoryMode,
    BusRequest,
    Reset,
    Signature,
    BootSelect,
    VdpData,
    VdpStatus,
    VdpCounter,
    VdpDebug,
    Psg,
    Autovector,
    ResetPin,
    Svp,
    PbcMedia,
    PbcUpper,
    PbcUnclaimed,
    PbcMemoryControl,
    PbcPinControl,
    PbcVCounter,
    PbcHCounter,
    PbcPsg,
    PbcVdpData,
    PbcVdpStatus,
    PbcVdpControl,
    PbcPadA,
    PbcPadB,
}

impl Target {
    pub const NATIVE: [Self; 24] = [
        Self::Open,
        Self::Float,
        Self::Cartridge,
        Self::TmssRom,
        Self::WorkRam,
        Self::SoundRam,
        Self::Ym,
        Self::Bank,
        Self::SoundFloat,
        Self::Version,
        Self::Io,
        Self::MemoryMode,
        Self::BusRequest,
        Self::Reset,
        Self::Signature,
        Self::BootSelect,
        Self::VdpData,
        Self::VdpStatus,
        Self::VdpCounter,
        Self::VdpDebug,
        Self::Psg,
        Self::Autovector,
        Self::ResetPin,
        Self::Svp,
    ];
    const PBC: [Self; 13] = [
        Self::PbcMedia,
        Self::PbcUpper,
        Self::PbcUnclaimed,
        Self::PbcMemoryControl,
        Self::PbcPinControl,
        Self::PbcVCounter,
        Self::PbcHCounter,
        Self::PbcPsg,
        Self::PbcVdpData,
        Self::PbcVdpStatus,
        Self::PbcVdpControl,
        Self::PbcPadA,
        Self::PbcPadB,
    ];

    #[must_use]
    pub const fn is_pbc(self) -> bool {
        self as usize >= Self::NATIVE.len()
    }

    #[must_use]
    pub const fn is_pbc_board(self) -> bool {
        matches!(
            self,
            Self::PbcMedia | Self::PbcUpper | Self::PbcMemoryControl | Self::PbcUnclaimed
        )
    }

    pub fn describe_pbc<W: Put>(w: &mut W) {
        for target in Self::PBC {
            target.put(w);
        }
    }
}

const _: () = {
    let mut i = 0;
    while i < Target::NATIVE.len() {
        assert!(Target::NATIVE[i] as usize == i);
        i += 1;
    }
    let mut j = 0;
    while j < Target::PBC.len() {
        assert!(Target::PBC[j] as usize == i + j);
        j += 1;
    }
};

const TARGET_ENUM_WIRE_KIND: u8 = <CycleKind as Pod>::WIRE;

impl Pod for Target {
    const WIRE: u8 = TARGET_ENUM_WIRE_KIND;
    const WIRE_LEN: usize = u8::WIRE_LEN;

    fn put<W: Put>(&self, w: &mut W) {
        (*self as u8).put(w);
    }

    fn get<R: Get>(&mut self, r: &mut R) -> Result<(), StateError> {
        let [value] = r.get()?;
        let i = usize::from(value);
        *self = if i < Self::NATIVE.len() {
            Self::NATIVE[i]
        } else {
            *Self::PBC
                .as_slice()
                .get(i - Self::NATIVE.len())
                .ok_or(StateError::InvalidScalar)?
        };
        Ok(())
    }

    fn describe<W: Put>(w: &mut W) {
        // The native transaction schema is frozen. PBC has its own layout
        // discriminator and validates its routes against the PBC decoder.
        w.put(b"enum(");
        u8::describe(w);
        for target in Self::NATIVE {
            target.put(w);
        }
        w.put(b")");
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Route {
    pub target: Target,
    pub address: u32,
    pub buses: u8,
}

impl Route {
    #[inline]
    #[must_use]
    pub const fn uses_bus(self, bus: Bus) -> bool {
        self.buses & bus.bit() != 0
    }

    #[inline]
    #[must_use]
    pub const fn uses_mask(self, mask: u8) -> bool {
        self.buses & mask != 0
    }
}

/// Compatibility-mode selects are made in the host ASIC. Keep the full
/// address on the route and in the receipt, even for an aliased I/O port.
#[inline]
#[must_use]
pub fn pbc_sound(req: &CycleReq) -> Route {
    let [port, ..] = req.addr.to_le_bytes();
    let odd = port & 1 != 0;
    let target = match req.kind {
        CycleKind::IoRead => match (port, odd) {
            (0x40..=0x7f, false) => Target::PbcVCounter,
            (0x40..=0x7f, true) => Target::PbcHCounter,
            (0x80..=0xbf, false) => Target::PbcVdpData,
            (0x80..=0xbf, true) => Target::PbcVdpStatus,
            (0xc0 | 0xdc, _) => Target::PbcPadA,
            (0xc1 | 0xdd, _) => Target::PbcPadB,
            _ => Target::PbcUnclaimed,
        },
        CycleKind::IoWrite => match (port, odd) {
            (0x00..=0x3f, false) => Target::PbcMemoryControl,
            (0x00..=0x3f, true) => Target::PbcPinControl,
            (0x40..=0x7f, _) => Target::PbcPsg,
            (0x80..=0xbf, false) => Target::PbcVdpData,
            (0x80..=0xbf, true) => Target::PbcVdpControl,
            _ => Target::PbcUnclaimed,
        },
        CycleKind::Iack => Target::PbcUnclaimed,
        _ if req.addr & 0xffff >= 0xc000 => Target::PbcUpper,
        _ => Target::PbcMedia,
    };
    Route {
        target,
        address: req.addr & 0xffff,
        buses: Bus::Sound.bit(),
    }
}

#[allow(clippy::struct_excessive_bools)] // Independent board selects.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Map {
    pub bank: u16,
    pub sound_accessible: bool,
    pub tmss: bool,
    pub internal_boot: bool,
    pub unlocked: bool,
}

impl Map {
    #[inline]
    #[must_use]
    pub fn route(&self, req: &CycleReq, masters: Masters) -> Route {
        self.route_for(req, masters.classify(req.master))
    }

    #[inline]
    #[must_use]
    pub fn route_for(&self, req: &CycleReq, master: Master) -> Route {
        let address = req.addr & 0xff_ffff;
        if master == Master::Sound {
            return self.sound(req, address & 0xffff);
        }
        if matches!(req.kind, CycleKind::Pin) {
            return Route {
                target: Target::ResetPin,
                address,
                buses: 0,
            };
        }
        if matches!(req.kind, CycleKind::Iack) {
            return Route {
                target: Target::Autovector,
                address,
                buses: Bus::Main.bit(),
            };
        }
        if self.sound_accessible && (0xa0_0000..=0xa0_ffff).contains(&address) {
            let offset = address & 0x7fff;
            return Route {
                address: offset,
                target: if offset >= 0x7f00 {
                    Target::Open
                } else {
                    local_sound(offset)
                },
                buses: Bus::Sound.bit(),
            };
        }
        Route {
            target: self.main(req, address),
            address,
            buses: Bus::Main.bit(),
        }
    }

    fn sound(&self, req: &CycleReq, address: u32) -> Route {
        let external = match address {
            _ if matches!(
                req.kind,
                CycleKind::IoRead | CycleKind::IoWrite | CycleKind::Iack
            ) =>
            {
                return Route {
                    target: Target::SoundFloat,
                    address,
                    buses: Bus::Sound.bit(),
                };
            }
            0x7f00..=0x7f1f => 0xc0_0000 | (address & 0x1f),
            0x8000..=0xffff => (u32::from(self.bank) << 15) | (address & 0x7fff),
            _ => {
                return Route {
                    target: local_sound(address),
                    address,
                    buses: Bus::Sound.bit(),
                };
            }
        };
        let target = match external {
            0xc0_0010..=0xc0_0017 if address < 0x8000 && !req.kind.is_write() => Target::SoundFloat,
            0xa0_0000..=0xa0_ffff => Target::Open,
            0xe0_0000..=0xff_ffff if !req.kind.is_write() => Target::SoundFloat,
            _ => self.main(req, external),
        };
        Route {
            target,
            address: external,
            buses: Bus::Main.bit() | Bus::Sound.bit(),
        }
    }

    fn main(&self, req: &CycleReq, address: u32) -> Target {
        match address {
            0..=0x3f_ffff if self.internal_boot => Target::TmssRom,
            0..=0x3f_ffff => Target::Cartridge,
            0x40_0000..=0x7f_ffff
            | 0xa0_0000..=0xa0_ffff
            | 0xa1_0020..=0xa1_00ff
            | 0xa1_1300..=0xa1_13ff
            | 0xa1_2000..=0xa1_20ff
            | 0xa1_3000..=0xa1_30ff => Target::Float,
            0xa1_0000..=0xa1_0001 => Target::Version,
            0xa1_0002..=0xa1_001f => Target::Io,
            0xa1_1000..=0xa1_10ff => Target::MemoryMode,
            0xa1_1100..=0xa1_11ff => Target::BusRequest,
            0xa1_1200..=0xa1_12ff => Target::Reset,
            0xa1_4000 | 0xa1_4002 if self.tmss && req.size == Size::Word => Target::Signature,
            0xa1_4100..=0xa1_4101 if self.tmss && lower(req, address) => Target::BootSelect,
            0xc0_0000..=0xdf_ffff if self.unlocked && selects_vdp(address) => {
                vdp_port(req, address)
            }
            0xe0_0000..=0xff_ffff => Target::WorkRam,
            _ => Target::Open,
        }
    }
}

#[inline]
#[must_use]
pub const fn selects_vdp(address: u32) -> bool {
    address & 0xe7_00e0 == 0xc0_0000
}

/// Subdecode after the VDP aperture has been selected.
#[inline]
#[must_use]
pub fn vdp_port(req: &CycleReq, address: u32) -> Target {
    match (address & 0x1f, req.kind.is_write()) {
        (0..=3, _) => Target::VdpData,
        (4..=7, _) => Target::VdpStatus,
        (8..=15, false) => Target::VdpCounter,
        (16..=23, true) if lower(req, address) => Target::Psg,
        (24..=31, false) | (16..=23, true) => Target::Float,
        (24..=31, true) => Target::VdpDebug,
        _ => Target::Open,
    }
}

#[inline]
#[must_use]
pub fn sound_data_port(address: u32) -> bool {
    matches!(local_sound(address & 0x7fff), Target::SoundRam | Target::Ym)
}

fn local_sound(address: u32) -> Target {
    match address {
        0..=0x3fff => Target::SoundRam,
        0x4000..=0x5fff => Target::Ym,
        0x6000..=0x60ff => Target::Bank,
        _ => Target::SoundFloat,
    }
}

#[inline]
#[must_use]
pub fn upper(req: &CycleReq, addr: u32) -> bool {
    req.size != Size::Byte || addr & 1 == 0
}

#[inline]
#[must_use]
pub fn lower(req: &CycleReq, addr: u32) -> bool {
    req.size != Size::Byte || addr & 1 != 0
}

#[inline]
#[must_use]
pub fn bus_word(req: &CycleReq) -> u16 {
    let [low, high, ..] = req.data.to_le_bytes();
    u16::from_le_bytes([low, if req.size == Size::Byte { low } else { high }])
}

#[inline]
#[must_use]
pub const fn byte_value_for(req: &CycleReq, master: Master) -> u8 {
    let [low, high, ..] = req.data.to_le_bytes();
    if matches!(req.size, Size::Byte) || !matches!(master, Master::Main) {
        low
    } else {
        high
    }
}

#[inline]
#[must_use]
pub const fn byte_value(req: &CycleReq, masters: Masters) -> u8 {
    byte_value_for(req, masters.classify(req.master))
}
