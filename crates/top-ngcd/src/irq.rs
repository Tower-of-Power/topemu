// SPDX-License-Identifier: MPL-2.0
//! Neo Geo CD board interrupt controller — LC8953/LC98000 IRQ latches for the 68000.
//!
//! # Used in
//!
//! Neo Geo CD (all four board profiles). Board decode and reset are in
//! `crates/top-core/src/ngcd/board.rs`.
//!
//! # Overview
//!
//! Interrupt request, board status and acknowledge latches for the four 68000
//! sources. This module implements the latching and priority; the CPU-space
//! acknowledge timing is the composition's.
//!
//! # Register / port map
//!
//! ## 3. 68000 interrupts and reset
//!
//! The interrupt level determines priority and SR masking. The vector number is
//! the byte supplied at acknowledge, with a handler pointer found at four times
//! that number in the selected vector table. CD boards route video sources to
//! the following levels/vectors. `NeoCD` reports probing SR in the handlers, and
//! MAME explicitly substitutes video vectors in CPU space. \[1], \[2], \[3],
//! \[4] (consensus for levels and vectors of the four modeled sources).
//!
//! ```text
//! Source               Level  Vector number → table byte address  Gate                                                                                                                                                 Software acknowledge
//! LSPC VBlank          1      $1A → $68                           $FF0004 bits 5 and 4 both set ($0030). An event while masked is latched once and issued on the first enabling write in Geolith.                      $3C000C bit 2
//! CD decoder           2      $15 → $54                           $FF0002 bits 10 and 8 both set ($0500), and decoder enabled, its IRQ enabled and asserted during the sector event.                                   $FF000F bit 5 ($20)
//! Drive communication  2      $16 → $58                           $FF0002 bits 6 and 4 both set ($0050), and $FF0181 nonzero. Occurs on drive communication ticks, including idle.                                     $FF000F bit 4 ($10)
//! LSPC timer           3      $19 → $64                           Enable and reload control go through $3C0006 and $3C0008/$3C000A. Geolith uses the LSPC enable only and has no separate board mask for this source.  $3C000C bit 1. Bit 0 clears the same level in Geolith.
//! ```
//!
//! \[5], \[6], \[1], \[7], \[2], \[8], \[3] (consensus on $FF0002 masks with
//! `NeoCD` and `VBlank` mask with NeoCD/FBNeo, single-source (Geolith) for masked
//! `VBlank` replay, timer gate and acknowledge side effects). Preserve all bits
//! of the `VBlank` mask register for stack save/restore. `NeoCD` additionally
//! requires $FF0004 & $0300 == $0300 for the raster IRQ and drops masked `VBlank`
//! edges. `FBNeo` and MAME generally favor communication over decoder when both
//! are pending and model a third level-2 source at $17 → $5C. `NeoCD` also favors
//! communication. Geolith favors decoder. MAME connects a third-source callback
//! at the consumer, with no corresponding assertion found in its temporary CD
//! device. Geolith logs writes acknowledging bit 3/$5C and bit 2/$60 without
//! generating these events. \[5], \[1], \[2], \[8], \[9], \[10], \[3], \[11],
//! [U-0704] (single-source per implementation).
//!
//! Geolith keeps latched CD readback bits at $FF000F separately from CPU
//! pending bits. A level-2 CPU acknowledge removes the winning pending bit,
//! leaves the status bit set and presents the other source if pending. A
//! software acknowledge clears the selected status and pending bits. It does
//! not acknowledge the decoder device's independent status. Level 1 and 3 CPU
//! acknowledges also clear their presented levels in Geolith. This permits
//! testing the difference between taking an interrupt and writing its board
//! acknowledge. The CPU-space access is separate from an ordinary memory access
//! to $`FFFFFx`. \[5], \[1], \[6], \[3], [U-0704] (single-source (Geolith) for
//! pending and software status lifetimes).
//!
//! # Behaviour and quirks
//!
//! # Known unknowns
//!
//! - [U-0704] — Neo Geo CD IRQ masks, priority and extra vectors
//!
//! # References
//!
//! 1. G-IRQ,
//!    [G-IRQ](https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo_m68k.c#L1339-L1366)
//!    — `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_m68k.c:1339-1366`,
//!    `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_m68k.c:1280-1286`,
//!    `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_cd.c:150-189`.
//!
//! 2. N-IRQ,
//!    [N-IRQ](https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/neogeocd.cpp#L195-L252)
//!    — `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/neogeocd.cpp:195-252`.
//!
//! 3. M-IRQ,
//!    [M-IRQ](https://github.com/mamedev/mame/blob/7713cf7196a5f412c206117ce2c0d01320e5379f/src/mame/snk/neogeocd.cpp#L862-L863)
//!    — `ref:
//!    MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeocd.cpp:862-863`,
//!    `ref:
//!    MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeocd.cpp:938-945`,
//!    `ref:
//!    MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeocd.cpp:1006-1067`.
//!
//! 4. Vectors, [Vectors](https://wiki.neogeodev.org/index.php/68k_vector_table)
//!
//! 5. G-reg,
//!    [G-reg](https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo_cd.c#L983-L1286)
//!    — `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_cd.c:983-1286`.
//!
//! 6. G-sector,
//!    [G-sector](https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo_cd.c#L232-L237)
//!    — `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_cd.c:232-237`,
//!    `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_cd.c:1759-1824`.
//!
//! 7. G-LSPC,
//!    [G-LSPC](https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo_lspc.c#L1012-L1044)
//!    — `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_lspc.c:1012-1044`,
//!    `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo.c:771-800`.
//!
//! 8. N-masks,
//!    [N-masks](https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/neogeocd.h#L86-L104)
//!    — `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/neogeocd.h:86-104`.
//!
//! 9. N-timers,
//!    [N-timers](https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/timergroup.cpp#L14-L67)
//!    — `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/timergroup.cpp:14-67`,
//!    `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/timergroup.cpp:165-214`.
//!
//! 10. F-IRQ,
//!     [F-IRQ](https://github.com/finalburnneo/FBNeo/blob/c6e0c6995e71524e90757740645c857257cefd44/src/burn/drv/neogeo/neo_run.cpp#L1825-L1899)
//!     — `ref:
//!    FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/neo_run.cpp:1825-1899`,
//!     `ref:
//!    FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/neo_run.cpp:4718-4740`,
//!     `ref:
//!    FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/neo_run.cpp:5195-5217`.
//!
//! 11. M-CD,
//!     [M-CD](https://github.com/mamedev/mame/blob/7713cf7196a5f412c206117ce2c0d01320e5379f/src/mame/shared/megacdcd.cpp#L1224-L1256)
//!     — `ref:
//!    MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/shared/megacdcd.cpp:1117-1141`,
//!     `ref:
//!    MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/shared/megacdcd.cpp:1160-1173`,
//!     `ref:
//!    MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/shared/megacdcd.cpp:1224-1256`.
//!
//! [U-0704]: archived source
use top_state::pod_struct;

// The pending bits are the shared `neo_irq` masks the debugger reports.
const VBLANK: u8 = top_bus::neo_irq::VBLANK;
const TIMER: u8 = top_bus::neo_irq::TIMER;
const COMM: u8 = top_bus::neo_irq::COMMUNICATION;
const DECODER: u8 = top_bus::neo_irq::DECODER;

#[derive(Clone, Copy)]
pub struct Irq {
    pub cd_mask: u16,
    vblank_mask: u16,
    vblank_latched: bool,
    pub comm_enabled: bool,
    pub status: u8,
    pending: u8,
}

pod_struct!(Irq {
    1 => cd_mask: u16, 2 => vblank_mask: u16, 3 => vblank_latched: bool,
    4 => comm_enabled: bool, 5 => status: u8, 6 => pending: u8,
});

impl Default for Irq {
    fn default() -> Self {
        Self::POWER_ON
    }
}

impl Irq {
    /// A cold start clears the board masks and latches (board spec section 3.1,
    /// U-0704).
    const POWER_ON: Self = Self {
        cd_mask: 0,
        vblank_mask: 0,
        vblank_latched: false,
        comm_enabled: false,
        status: 0,
        pending: 0,
    };

    pub const fn vblank_mask(self) -> u16 {
        self.vblank_mask
    }

    pub fn set_vblank_mask(&mut self, value: u16) {
        self.vblank_mask = value;
        if value & 0x30 == 0x30 && core::mem::take(&mut self.vblank_latched) {
            self.pending |= VBLANK;
        }
    }

    pub fn vblank(&mut self) {
        if self.vblank_mask & 0x30 == 0x30 {
            self.pending |= VBLANK;
        } else {
            self.vblank_latched = true;
        }
    }

    pub fn timer(&mut self) {
        self.pending |= TIMER;
    }

    pub const fn communication_unmasked(self) -> bool {
        self.cd_mask & 0x0050 == 0x0050
    }

    pub fn communication(&mut self) {
        if self.comm_enabled && self.communication_unmasked() {
            self.assert_cd(COMM);
        }
    }

    pub const fn decoder_enabled(self) -> bool {
        self.cd_mask & 0x0500 == 0x0500
    }

    pub const fn decoder_pending(self) -> bool {
        self.status & DECODER != 0
    }

    pub fn decoder(&mut self) {
        if self.decoder_enabled() {
            self.assert_cd(DECODER);
        }
    }

    fn assert_cd(&mut self, source: u8) {
        self.status |= source;
        self.pending |= source;
    }

    /// The pending requests, as `top_bus::neo_irq` bits.
    pub const fn pending(self) -> u8 {
        self.pending
    }

    pub const fn level(self) -> u8 {
        if self.pending & TIMER != 0 {
            3
        } else if self.pending & (DECODER | COMM) != 0 {
            2
        } else if self.pending & VBLANK != 0 {
            1
        } else {
            0
        }
    }

    pub fn acknowledge(&mut self, level: u8) -> Option<u8> {
        let (source, vector) = match level {
            3 => (TIMER, 0x19),
            2 if self.pending & DECODER != 0 => (DECODER, 0x15),
            2 => (COMM, 0x16),
            1 => (VBLANK, 0x1a),
            _ => return None,
        };
        if self.pending & source == 0 {
            return None;
        }
        self.pending &= !source;
        Some(vector)
    }

    pub fn acknowledge_cd(&mut self, bits: u8) {
        let clear = bits & (DECODER | COMM);
        self.status &= !clear;
        self.pending &= !clear;
    }

    pub fn acknowledge_video(&mut self, bits: u16) {
        if bits & 3 != 0 {
            self.pending &= !TIMER;
        }
        if bits & 4 != 0 {
            self.pending &= !VBLANK;
            self.vblank_latched = false;
        }
    }

    pub const fn valid(self) -> bool {
        self.status & !(COMM | DECODER) == 0
            && self.pending & !(VBLANK | TIMER | self.status) == 0
            && (!self.vblank_latched || self.vblank_mask & 0x30 != 0x30)
    }
}
