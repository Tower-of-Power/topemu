// SPDX-License-Identifier: MPL-2.0
//! # Holly system bus block: registers and interrupts
//!
//! **Used in:** Sega Dreamcast (HKT-3000), Sega NAOMI / NAOMI 2, and Sammy
//! Atomiswave. (Dreamcast: official \[1]; NAOMI and Atomiswave: single-source
//! \[3]\[4])
//!
//! ## Overview
//!
//! The system bus block starts at physical address `005F6800`. It gathers
//! every interrupt source outside the SH-4's own on-chip peripherals into
//! three status registers, routes them through three mask sets to three
//! interrupt levels, and controls the two DMA paths that feed the tile
//! accelerator: channel 2 DMA and sort DMA. (official \[1] §8.4.1,
//! confidence high)
//!
//! ## Register map
//!
//! Offsets from [`BASE`]; every register is 32 bits wide.
//!
//! | Offset | Name | Function |
//! |---|---|---|
//! | `000` | `SB_C2DSTAT` | channel 2 DMA destination address |
//! | `004` | `SB_C2DLEN` | channel 2 DMA length in bytes |
//! | `008` | `SB_C2DST` | channel 2 DMA start and busy |
//! | `010` | `SB_SDSTAW` | sort DMA start link table address |
//! | `014` | `SB_SDBAAW` | sort DMA link base address |
//! | `018` | `SB_SDWLT` | sort DMA link width: 0 is 16 bits, 1 is 32 bits |
//! | `01C` | `SB_SDLAS` | sort DMA link address shift: 1 multiplies by 32 |
//! | `020` | `SB_SDST` | sort DMA start and busy |
//! | `040` | `SB_DBREQM` | DBREQ mask |
//! | `044` | `SB_BAVLWC` | BAVL wait count |
//! | `048` | `SB_C2DPRYC` | DMA priority count |
//! | `04C` | `SB_C2DMAXL` | channel 2 DMA maximum burst length |
//! | `060` | `SB_SDDIV` | sort DMA start links read, read only |
//! | `080` | `SB_TFREM` | TA FIFO remaining amount, read only |
//! | `084` | `SB_LMMODE0` | bus select for the TA texture path, lower area |
//! | `088` | `SB_LMMODE1` | bus select for the TA texture path, upper area |
//! | `08C` | `SB_FFST` | FIFO status, read only |
//! | `090` | `SB_SFRES` | system reset trigger |
//! | `09C` | `SB_SBREV` | system bus revision, read only |
//! | `0A0` | `SB_RBSPLT` | SH-4 root bus split enable |
//! | `100` | `SB_ISTNRM` | normal interrupt status |
//! | `104` | `SB_ISTEXT` | external interrupt status |
//! | `108` | `SB_ISTERR` | error interrupt status |
//! | `110`, `114`, `118` | `SB_IML2NRM`, `EXT`, `ERR` | level 2 masks |
//! | `120`, `124`, `128` | `SB_IML4NRM`, `EXT`, `ERR` | level 4 masks |
//! | `130`, `134`, `138` | `SB_IML6NRM`, `EXT`, `ERR` | level 6 masks |
//! | `140`, `144` | `SB_PDTNRM`, `SB_PDTEXT` | interrupts that start PVR DMA |
//! | `150`, `154` | `SB_G2DTNRM`, `SB_G2DTEXT` | interrupts that start G2 DMA |
//!
//! ## Behaviour and quirks
//!
//! 1. A source sets its status bit whether or not any mask selects it. A
//!    level's request line is the OR of `status AND mask` over the three
//!    status registers. (official \[1], confidence high)
//! 2. Writing 1 to a bit of `SB_ISTNRM` or `SB_ISTERR` clears it. Writing 0
//!    has no effect. (official \[1], confidence high)
//! 3. `SB_ISTEXT` bits follow the level of the device's interrupt line and
//!    are cleared at the device (reading the GD-ROM status register, writing
//!    the AICA interrupt reset register); a write to `SB_ISTEXT` has no
//!    effect. (official \[1], confidence high)
//! 4. `SB_ISTNRM` bit 30 reads as the OR of all `SB_ISTEXT` bits and bit 31
//!    as the OR of all `SB_ISTERR` bits. (official \[1], confidence high)
//! 5. The three levels reach the SH-4 on its encoded IRL pins: level 6 as
//!    IRL code 9 (`INTEVT` `320`), level 4 as IRL code 11 (`INTEVT` `360`),
//!    level 2 as IRL code 13 (`INTEVT` `3A0`). The highest pending level
//!    wins. (official \[1] §8.4.1 and SH7750 hardware manual \[2] §19,
//!    confidence high)
//! 6. `SB_SFRES` resets the system when `7611` is written. (official \[1],
//!    confidence medium)
//! 7. G1 DMA completion (`SB_ISTNRM` bit 14, [`normal::G1_DMA_DONE`]) and the
//!    external G1 device interrupt (`SB_ISTEXT` bit 0,
//!    [`external::G1_EXTERNAL`]) are tracked independently on Dreamcast, NAOMI
//!    and Atomiswave so cartridge, DIMM and optical-drive completion edges
//!    never conflate with level-triggered external requests. (Dreamcast:
//!    official \[1]; arcade boards: single-source \[3]\[4])
//!
//! The two DMA paths into the tile accelerator are in `ta_dma.rs`, the other
//! DMA channels and the registers `140` to `154` in `bus_dma.rs`.
//!
//! ## References
//!
//! 1. Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*,
//!    developer documentation, 2 September 1999, §8.4.1.1 "System
//!    registers".
//! 2. Hitachi / Renesas, *SH7750 Series Hardware Manual*, §19 "Interrupt
//!    controller (INTC)", table of IRL interrupt codes and `INTEVT` values.
//! 3. MAME contributors, `src/mame/sega/naomi.cpp:1297–1304,1346–1407` and
//!    `src/mame/sega/naomig1.cpp:48–64` at commit
//!    `163c0f30944484b8689670514e2d4e06ffbf1f40` (single-source).
//! 4. MAME contributors, `src/mame/sega/dc_atomiswave.cpp:796–807` at commit
//!    `7713cf7196a5f412c206117ce2c0d01320e5379f` (single-source).

use top_state::Pod;

/// Physical address of the first system bus register.
pub const BASE: u32 = 0x005F_6800;

pub const SB_C2DSTAT: u32 = 0x000;
pub const SB_C2DLEN: u32 = 0x004;
pub const SB_C2DST: u32 = 0x008;
pub const SB_SDSTAW: u32 = 0x010;
pub const SB_SDBAAW: u32 = 0x014;
pub const SB_SDWLT: u32 = 0x018;
pub const SB_SDLAS: u32 = 0x01C;
pub const SB_SDST: u32 = 0x020;
pub const SB_DBREQM: u32 = 0x040;
pub const SB_BAVLWC: u32 = 0x044;
pub const SB_C2DPRYC: u32 = 0x048;
pub const SB_C2DMAXL: u32 = 0x04C;
pub const SB_SDDIV: u32 = 0x060;
pub const SB_TFREM: u32 = 0x080;
pub const SB_LMMODE0: u32 = 0x084;
pub const SB_LMMODE1: u32 = 0x088;
pub const SB_FFST: u32 = 0x08C;
pub const SB_SFRES: u32 = 0x090;
pub const SB_SBREV: u32 = 0x09C;
pub const SB_RBSPLT: u32 = 0x0A0;
pub const SB_ISTNRM: u32 = 0x100;
pub const SB_ISTEXT: u32 = 0x104;
pub const SB_ISTERR: u32 = 0x108;
pub const SB_IML2NRM: u32 = 0x110;
pub const SB_IML2EXT: u32 = 0x114;
pub const SB_IML2ERR: u32 = 0x118;
pub const SB_IML4NRM: u32 = 0x120;
pub const SB_IML4EXT: u32 = 0x124;
pub const SB_IML4ERR: u32 = 0x128;
pub const SB_IML6NRM: u32 = 0x130;
pub const SB_IML6EXT: u32 = 0x134;
pub const SB_IML6ERR: u32 = 0x138;
pub const SB_PDTNRM: u32 = 0x140;
pub const SB_PDTEXT: u32 = 0x144;
pub const SB_G2DTNRM: u32 = 0x150;
pub const SB_G2DTEXT: u32 = 0x154;

/// Value that triggers a system reset when written to `SB_SFRES`.
pub const SFRES_KEY: u32 = 0x7611;

/// Bit numbers of `SB_ISTNRM`. (official \[1], confidence high)
pub mod normal {
    /// End of render: video output stage.
    pub const RENDER_DONE_VIDEO: u32 = 0;
    /// End of render: ISP.
    pub const RENDER_DONE_ISP: u32 = 1;
    /// End of render: TSP.
    pub const RENDER_DONE_TSP: u32 = 2;
    /// `VBlank` in.
    pub const VBLANK_IN: u32 = 3;
    /// `VBlank` out.
    pub const VBLANK_OUT: u32 = 4;
    /// `HBlank` in.
    pub const HBLANK_IN: u32 = 5;
    /// End of transfer into the YUV converter.
    pub const YUV_DONE: u32 = 6;
    /// End of the opaque list.
    pub const OPAQUE_DONE: u32 = 7;
    /// End of the opaque modifier volume list.
    pub const OPAQUE_MODIFIER_DONE: u32 = 8;
    /// End of the translucent list.
    pub const TRANSLUCENT_DONE: u32 = 9;
    /// End of the translucent modifier volume list.
    pub const TRANSLUCENT_MODIFIER_DONE: u32 = 10;
    /// End of DMA: `PowerVR` interface.
    pub const PVR_DMA_DONE: u32 = 11;
    /// End of DMA: Maple.
    pub const MAPLE_DMA_DONE: u32 = 12;
    /// Maple transfer ran into `VBlank`.
    pub const MAPLE_VBLANK_OVER: u32 = 13;
    /// End of DMA: GD-ROM / G1 bus.
    pub const GD_DMA_DONE: u32 = 14;
    /// Board-neutral alias of [`GD_DMA_DONE`] for G1 DMA completion (normal
    /// bit 14, tracked separately from [`super::external::G1_EXTERNAL`]).
    pub const G1_DMA_DONE: u32 = GD_DMA_DONE;
    /// End of DMA: AICA (G2 channel 0).
    pub const AICA_DMA_DONE: u32 = 15;
    /// End of DMA: G2 external device 1.
    pub const EXT1_DMA_DONE: u32 = 16;
    /// End of DMA: G2 external device 2.
    pub const EXT2_DMA_DONE: u32 = 17;
    /// End of DMA: G2 development port.
    pub const DEV_DMA_DONE: u32 = 18;
    /// End of DMA: channel 2.
    pub const CH2_DMA_DONE: u32 = 19;
    /// End of DMA: sort DMA.
    pub const SORT_DMA_DONE: u32 = 20;
    /// End of the punch-through list.
    pub const PUNCH_THROUGH_DONE: u32 = 21;
    /// Read-only summary of `SB_ISTEXT`.
    pub const EXT_SUMMARY: u32 = 30;
    /// Read-only summary of `SB_ISTERR`.
    pub const ERR_SUMMARY: u32 = 31;
    /// The bits a source can set.
    pub const SOURCE_MASK: u32 = 0x003F_FFFF;
}

/// Bit numbers of `SB_ISTEXT`. (official \[1], confidence high)
pub mod external {
    pub const GD_ROM: u32 = 0;
    /// Board-neutral alias of [`GD_ROM`] for the external G1 interrupt line.
    pub const G1_EXTERNAL: u32 = GD_ROM;
    pub const AICA: u32 = 1;
    pub const MODEM: u32 = 2;
    /// Expansion (G2 external) device, for example the broadband adapter or
    /// NAOMI DIMM mailbox external source 3.
    pub const EXPANSION: u32 = 3;
    pub const SOURCE_MASK: u32 = 0x0000_000F;
}

/// Bit numbers of `SB_ISTERR`. (official \[1], confidence high)
pub mod error {
    pub const RENDER_ISP_OUT_OF_CACHE: u32 = 0;
    pub const RENDER_HAZARD_STRIP_BUFFER: u32 = 1;
    pub const TA_PARAMETER_OVERFLOW: u32 = 2;
    pub const TA_OBJECT_LIST_OVERFLOW: u32 = 3;
    pub const TA_ILLEGAL_PARAMETER: u32 = 4;
    pub const TA_FIFO_OVERFLOW: u32 = 5;
    pub const PVR_ILLEGAL_ADDRESS: u32 = 6;
    pub const PVR_DMA_OVERRUN: u32 = 7;
    pub const MAPLE_ILLEGAL_ADDRESS: u32 = 8;
    pub const MAPLE_DMA_OVERRUN: u32 = 9;
    pub const MAPLE_WRITE_FIFO_OVERFLOW: u32 = 10;
    pub const MAPLE_ILLEGAL_COMMAND: u32 = 11;
    pub const G1_ILLEGAL_ADDRESS: u32 = 12;
    pub const G1_GD_DMA_OVERRUN: u32 = 13;
    /// Board-neutral alias of [`G1_GD_DMA_OVERRUN`] for G1 DMA overrun.
    pub const G1_DMA_OVERRUN: u32 = G1_GD_DMA_OVERRUN;
    pub const G1_ROM_FLASH_ACCESS_DURING_DMA: u32 = 14;
    /// First of four bits: AICA, external 1, external 2, development port.
    pub const G2_ILLEGAL_ADDRESS_FIRST: u32 = 15;
    /// First of four bits, same order.
    pub const G2_DMA_OVERRUN_FIRST: u32 = 19;
    /// First of four bits, same order.
    pub const G2_DMA_TIME_OUT_FIRST: u32 = 23;
    pub const G2_CPU_ACCESS_TIME_OUT: u32 = 27;
    pub const SORT_DMA_COMMAND_ERROR: u32 = 28;
    pub const SH4_INHIBITED_AREA_ACCESS: u32 = 31;
    pub const SOURCE_MASK: u32 = 0x9FFF_FFFF;
}

/// One of the three interrupt levels Holly drives (quirk 5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    L2,
    L4,
    L6,
}

impl Level {
    /// The levels from highest to lowest priority.
    pub const DESCENDING: [Self; 3] = [Self::L6, Self::L4, Self::L2];

    /// Index into the mask arrays of [`Interrupts`].
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::L2 => 0,
            Self::L4 => 1,
            Self::L6 => 2,
        }
    }

    /// SH-4 interrupt priority level.
    #[must_use]
    pub const fn priority(self) -> u32 {
        match self {
            Self::L2 => 2,
            Self::L4 => 4,
            Self::L6 => 6,
        }
    }

    /// Code on the SH-4 IRL pins as the SH-4 decodes it (15 minus the
    /// priority).
    #[must_use]
    pub const fn irl_code(self) -> u32 {
        15 - self.priority()
    }

    /// `INTEVT` exception code the SH-4 reports.
    #[must_use]
    pub const fn intevt(self) -> u32 {
        match self {
            Self::L2 => 0x3A0,
            Self::L4 => 0x360,
            Self::L6 => 0x320,
        }
    }
}

/// Interrupt status and mask registers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Interrupts {
    #[id(1)]
    normal: u32,
    /// Level of each external line, as last reported by its device.
    #[id(2)]
    external: u32,
    #[id(3)]
    error: u32,
    /// `SB_IML2NRM`, `SB_IML4NRM`, `SB_IML6NRM`.
    #[id(4)]
    mask_normal: [u32; 3],
    #[id(5)]
    mask_external: [u32; 3],
    #[id(6)]
    mask_error: [u32; 3],
}

impl Interrupts {
    /// The value before anything has happened.
    const fn blank() -> Self {
        Self {
            normal: 0,
            external: 0,
            error: 0,
            mask_normal: [0; 3],
            mask_external: [0; 3],
            mask_error: [0; 3],
        }
    }
}

impl Default for Interrupts {
    fn default() -> Self {
        Self::blank()
    }
}

impl Interrupts {
    /// Sets a normal status bit (a bit number of [`normal`]).
    pub const fn raise_normal(&mut self, bit: u32) {
        self.normal |= (1 << bit) & normal::SOURCE_MASK;
    }

    /// Sets an error status bit (a bit number of [`error`]).
    pub const fn raise_error(&mut self, bit: u32) {
        self.error |= (1 << bit) & error::SOURCE_MASK;
    }

    /// Sets every normal and error bit that is set in `other`. Returns the
    /// normal ones, also those that were set before. With a fresh `other` the
    /// owner learns which sources were raised by one action.
    pub const fn raise_from(&mut self, other: &Self) -> u32 {
        self.normal |= other.normal;
        self.error |= other.error;
        other.normal
    }

    /// Reports the level of an external line (a bit number of [`external`]).
    pub const fn set_external(&mut self, bit: u32, asserted: bool) {
        let mask = (1 << bit) & external::SOURCE_MASK;
        if asserted {
            self.external |= mask;
        } else {
            self.external &= !mask;
        }
    }

    /// Level of an external line (a bit number of [`external`]).
    #[must_use]
    pub const fn external(&self, bit: u32) -> bool {
        self.external & (1 << bit) != 0
    }

    /// Reads a status or mask register; `None` when `offset` is not one of
    /// them.
    #[must_use]
    pub const fn read(&self, offset: u32) -> Option<u32> {
        let value = match offset {
            SB_ISTNRM => {
                let mut value = self.normal;
                if self.external != 0 {
                    value |= 1 << normal::EXT_SUMMARY;
                }
                if self.error != 0 {
                    value |= 1 << normal::ERR_SUMMARY;
                }
                value
            }
            SB_ISTEXT => self.external,
            SB_ISTERR => self.error,
            SB_IML2NRM => self.mask_normal[0],
            SB_IML4NRM => self.mask_normal[1],
            SB_IML6NRM => self.mask_normal[2],
            SB_IML2EXT => self.mask_external[0],
            SB_IML4EXT => self.mask_external[1],
            SB_IML6EXT => self.mask_external[2],
            SB_IML2ERR => self.mask_error[0],
            SB_IML4ERR => self.mask_error[1],
            SB_IML6ERR => self.mask_error[2],
            _ => return None,
        };
        Some(value)
    }

    /// Applies a program write; returns false when `offset` is not a status
    /// or mask register (quirks 2 and 3).
    pub const fn write(&mut self, offset: u32, value: u32) -> bool {
        match offset {
            SB_ISTNRM => self.normal &= !value,
            SB_ISTEXT => {}
            SB_ISTERR => self.error &= !value,
            SB_IML2NRM => self.mask_normal[0] = value & normal::SOURCE_MASK,
            SB_IML4NRM => self.mask_normal[1] = value & normal::SOURCE_MASK,
            SB_IML6NRM => self.mask_normal[2] = value & normal::SOURCE_MASK,
            SB_IML2EXT => self.mask_external[0] = value & external::SOURCE_MASK,
            SB_IML4EXT => self.mask_external[1] = value & external::SOURCE_MASK,
            SB_IML6EXT => self.mask_external[2] = value & external::SOURCE_MASK,
            SB_IML2ERR => self.mask_error[0] = value & error::SOURCE_MASK,
            SB_IML4ERR => self.mask_error[1] = value & error::SOURCE_MASK,
            SB_IML6ERR => self.mask_error[2] = value & error::SOURCE_MASK,
            _ => return false,
        }
        true
    }

    /// True when `level` requests an interrupt (quirk 1).
    #[must_use]
    pub const fn pending(&self, level: Level) -> bool {
        let i = level.index();
        (self.normal & self.mask_normal[i]) != 0
            || (self.external & self.mask_external[i]) != 0
            || (self.error & self.mask_error[i]) != 0
    }

    /// The highest level that requests an interrupt.
    #[must_use]
    pub const fn highest_pending(&self) -> Option<Level> {
        if self.pending(Level::L6) {
            Some(Level::L6)
        } else if self.pending(Level::L4) {
            Some(Level::L4)
        } else if self.pending(Level::L2) {
            Some(Level::L2)
        } else {
            None
        }
    }
}
