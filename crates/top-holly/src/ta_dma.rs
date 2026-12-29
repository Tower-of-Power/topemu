// SPDX-License-Identifier: MPL-2.0
//! # DMA into the tile accelerator: channel 2 and sort DMA
//!
//! ## Overview
//!
//! Two transfers bring data from system memory to the tile accelerator (TA)
//! in units of 32 bytes. Channel 2 DMA copies one block; the SH-4's DMAC
//! channel 2 supplies the source address and this block the destination.
//! Sort DMA follows links in memory by itself, so that a program can sort
//! translucent polygons by writing links instead of moving data. (official
//! \[1] §2.6.4, §2.6.5, confidence high)
//!
//! [`TaDma`] holds the registers and the position of both transfers. It
//! touches neither memory nor the TA. The owner moves the data:
//!
//! - Channel 2: while [`TaDma::channel_2`] names a destination, take one unit
//!   from the SH-4's DMAC, deliver it there, and call
//!   [`TaDma::channel_2_unit`].
//! - Sort DMA: while [`TaDma::sort`] names a [`SortStep`], read that address
//!   and answer with [`TaDma::sort_link`], or deliver the unit to the polygon
//!   path and call [`TaDma::sort_unit`].
//!
//! ## Register map
//!
//! Offsets `000` to `020`, `060`, `084` and `088` of the system bus block; the
//! names and functions are in `sb.rs`. Fixed address bits read as part of the
//! value: `SB_C2DSTAT` is `10000000` plus bits 25:5, the two sort DMA
//! addresses are `08000000` plus bits 26:5. (official \[1] §8.4.1.1,
//! confidence high)
//!
//! ## Behaviour and quirks
//!
//! 1. Bits 24:23 of the destination select the TA path: 0 polygon, 1 YUV
//!    converter, 2 and 3 direct texture. Bit 25 selects an image of the same
//!    areas. (official \[1] §8.4.1.1, confidence high)
//! 2. The direct texture path writes texture memory with the 64-bit layout
//!    when its bus select register is 0, and with the 32-bit layout when the
//!    register is 1. `SB_LMMODE0` serves the area at `11000000`, `SB_LMMODE1`
//!    its image at `13000000`. (official \[1] §8.4.1.1, confidence high)
//! 3. `SB_C2DLEN` counts down. Zero at the start means 16 MiB. (official \[1]
//!    §8.4.1.1, confidence high)
//! 4. `SB_C2DSTAT` advances on the direct texture path and keeps its value on
//!    the other two. (official \[1] §2.6.4, §8.4.1.1, confidence high)
//! 5. At its end each transfer clears its start register and raises its
//!    interrupt. Writing 0 to the start register stops the transfer without an
//!    interrupt. (official \[1] §2.6.5, confidence high) A stopped channel 2
//!    transfer goes on after a new start, because its registers show the rest.
//!    A stopped sort DMA has to be set up again. (official \[1] §8.4.1.1)
//! 6. Sort DMA reads a table of start links at `SB_SDSTAW`. A link is an
//!    offset from `SB_SDBAAW`, times 32 when `SB_SDLAS` is 1. The value 1 ends
//!    a list, and the next start link follows; the value 2 ends the transfer.
//!    The two codes are compared before the shift. (official \[1] §2.6.5.3,
//!    confidence high)
//! 7. A link leads to a block of parameters that contains a global parameter.
//!    Word 6 of the global parameter is the size of the whole block in units,
//!    0 meaning 256; word 7 is the next link, always 32 bits wide. Control
//!    parameters may come first. (official \[1] §2.6.5.3, confidence high)
//! 8. When no global parameter is found the transfer stops, with the command
//!    error interrupt in place of the end interrupt. (official \[1] §2.6.5.3,
//!    confidence high) Here that is the case as soon as a block shows a vertex
//!    or a reserved parameter first, and after 256 units without a global
//!    parameter. (U-5235)
//! 9. `SB_SDDIV` counts the start links read since the start of the transfer.
//!    (official \[1] §2.6.5.3, confidence high; that a start clears it is
//!    inferred, confidence medium)
//!
//! ## Known unknowns
//!
//! U-5226 for the duration of both transfers, U-5235 for what sort DMA does
//! with malformed blocks and what `SB_SDSTAW` shows on the way, and U-5841 for
//! 16 MiB NAOMI direct texture bank/page addressing.
//!
//! ## References
//!
//! 1. Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*,
//!    developer documentation, 2 September 1999: §2.6.4 "Texture data
//!    transfers", §2.6.5 "Display list transfers", §8.4.1.1 "System
//!    registers".
//! 2. `docs/research/naomi/README.md` §§1, 3, `docs/research/naomi/plan.md`
//!    §2.2, and `docs/unknowns/U-5841-naomi-vram-banks.md` (16 MiB direct
//!    texture window `11000000–11FFFFFF` / `13000000–13FFFFFF`, citing MAME
//!    `src/mame/sega/naomi.cpp:1313–1320,1532–1537` and Flycast
//!    `core/hw/pvr/pvr_mem.h:21–34`).

use top_pvr2_format::param::{ParaType, Pcw};
use top_state::Pod;

use crate::sb::{
    Interrupts, SB_C2DLEN, SB_C2DST, SB_C2DSTAT, SB_LMMODE0, SB_LMMODE1, SB_SDBAAW, SB_SDDIV,
    SB_SDLAS, SB_SDST, SB_SDSTAW, SB_SDWLT, error, normal,
};
use crate::ta::{FIFO_POLYGON, UNIT_WORDS};
use crate::vram::{Path, VramGeometry};

/// Bytes in one unit.
pub const UNIT: u32 = 32;
/// Bits of `SB_C2DSTAT` a program can set; the rest is [`FIFO_POLYGON`].
const DESTINATION_MASK: u32 = 0x03FF_FFE0;
/// Bits of `SB_C2DLEN`.
const LENGTH_MASK: u32 = 0x00FF_FFE0;
/// Fixed bits of the sort DMA addresses: system memory.
const SYSTEM_MEMORY: u32 = 0x0800_0000;
/// Bits of a sort DMA address below the fixed ones.
const SYSTEM_MASK: u32 = 0x07FF_FFFF;
/// Link value that ends a list (quirk 6).
const END_OF_LIST: u32 = 1;
/// Link value that ends the transfer (quirk 6).
const END_OF_DMA: u32 = 2;
/// Most units a block can have (quirk 7).
const MAX_UNITS: u32 = 0x100;
/// Word of a global parameter with the size of the block.
const SIZE_WORD: usize = 6;
/// Word of a global parameter with the next link.
const LINK_WORD: usize = 7;

/// Path into the TA that an address selects (quirk 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Polygon,
    YuvConverter,
    /// Direct texture write; [`TaDma::texture_path`] gives the layout.
    Texture,
}

impl Target {
    /// Decodes an address in `10000000–13FFFFFF`.
    #[must_use]
    pub const fn of(address: u32) -> Self {
        match (address >> 23) & 3 {
            0 => Self::Polygon,
            1 => Self::YuvConverter,
            _ => Self::Texture,
        }
    }
}

/// What sort DMA reads next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortStep {
    /// A start link: 32 bits when `wide`, otherwise 16.
    Link { address: u32, wide: bool },
    /// One unit for the polygon path.
    Unit { address: u32 },
}

/// Where sort DMA stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
enum Phase {
    #[default]
    Idle = 0,
    /// The next read is a start link.
    StartLink = 1,
    /// In a block whose global parameter has not come yet.
    Search = 2,
    /// In a block of known size.
    Block = 3,
}

/// Registers and positions of the two transfers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct TaDma {
    /// `SB_C2DSTAT` without its fixed bits.
    #[id(1)]
    destination: u32,
    #[id(2)]
    length: u32,
    #[id(3)]
    channel_2_runs: bool,
    /// Address of the next start link, without the fixed bits.
    #[id(4)]
    table: u32,
    /// `SB_SDBAAW` without its fixed bits.
    #[id(5)]
    base: u32,
    /// `SB_SDWLT`: start links are 32 bits wide.
    #[id(6)]
    wide_links: bool,
    /// `SB_SDLAS`: links count units.
    #[id(7)]
    shifted_links: bool,
    /// `SB_SDDIV`.
    #[id(8)]
    links_read: u32,
    #[id(9)]
    phase: Phase,
    /// Address of the next unit, without the fixed bits.
    #[id(10)]
    unit: u32,
    /// Units of the current block that were sent.
    #[id(11)]
    #[range(0..0x101)]
    sent: u32,
    /// Units the current block has, once known.
    #[id(12)]
    size: u32,
    /// Link after the current block, once known.
    #[id(13)]
    next: u32,
    /// `SB_LMMODE0` and `SB_LMMODE1`.
    #[id(14)]
    bus_select: [u32; 2],
}

impl TaDma {
    /// The value before anything has happened.
    const fn blank() -> Self {
        Self {
            destination: 0,
            length: 0,
            channel_2_runs: false,
            table: 0,
            base: 0,
            wide_links: false,
            shifted_links: false,
            links_read: 0,
            phase: Phase::Idle,
            unit: 0,
            sent: 0,
            size: 0,
            next: 0,
            bus_select: [0; 2],
        }
    }
}

impl Default for TaDma {
    fn default() -> Self {
        Self::blank()
    }
}

impl TaDma {
    /// Reads a register; `None` when `offset` belongs to another part of the
    /// system bus block.
    #[must_use]
    pub const fn read(&self, offset: u32) -> Option<u32> {
        Some(match offset {
            SB_C2DSTAT => FIFO_POLYGON | self.destination,
            SB_C2DLEN => self.length,
            SB_C2DST => self.channel_2_runs as u32,
            SB_SDSTAW => SYSTEM_MEMORY | (self.table & !(UNIT - 1)),
            SB_SDBAAW => SYSTEM_MEMORY | self.base,
            SB_SDWLT => self.wide_links as u32,
            SB_SDLAS => self.shifted_links as u32,
            SB_SDST => !matches!(self.phase, Phase::Idle) as u32,
            SB_SDDIV => self.links_read,
            SB_LMMODE0 => self.bus_select[0],
            SB_LMMODE1 => self.bus_select[1],
            _ => return None,
        })
    }

    /// Applies a program write; returns false when `offset` belongs to another
    /// part of the system bus block. Writes to the set-up registers of a
    /// running transfer are prohibited \[1]; here they take effect.
    pub const fn write(&mut self, offset: u32, value: u32) -> bool {
        match offset {
            SB_C2DSTAT => self.destination = value & DESTINATION_MASK,
            SB_C2DLEN => self.length = value & LENGTH_MASK,
            SB_C2DST => self.channel_2_runs = value & 1 != 0,
            SB_SDSTAW => self.table = value & SYSTEM_MASK & !(UNIT - 1),
            SB_SDBAAW => self.base = value & SYSTEM_MASK & !(UNIT - 1),
            SB_SDWLT => self.wide_links = value & 1 != 0,
            SB_SDLAS => self.shifted_links = value & 1 != 0,
            SB_SDST => self.write_sort_start(value & 1 != 0),
            SB_SDDIV => {}
            SB_LMMODE0 => self.bus_select[0] = value & 1,
            SB_LMMODE1 => self.bus_select[1] = value & 1,
            _ => return false,
        }
        true
    }

    const fn write_sort_start(&mut self, start: bool) {
        if !start {
            self.phase = Phase::Idle;
        } else if matches!(self.phase, Phase::Idle) {
            self.phase = Phase::StartLink;
            self.links_read = 0;
        }
    }

    /// Layout of a direct texture write to `address` (quirk 2). It also holds
    /// for the processor's own writes to that area.
    #[must_use]
    pub const fn texture_path(&self, address: u32) -> Path {
        let image = (address >> 25) & 1;
        if self.bus_select[image as usize] == 0 {
            Path::Wide
        } else {
            Path::Narrow
        }
    }

    /// Layout and wrapped VRAM byte offset of a direct texture write to
    /// `address` (`1100_0000..=11FF_FFFF` or `1300_0000..=13FF_FFFF`) under
    /// `geometry` (`8 MiB` Dreamcast or `16 MiB` NAOMI).
    #[must_use]
    pub const fn texture_destination(&self, address: u32, geometry: VramGeometry) -> (Path, u32) {
        (self.texture_path(address), geometry.wrap(address))
    }

    /// Destination of the next channel 2 unit; `None` when the channel does
    /// not run.
    #[must_use]
    pub const fn channel_2(&self) -> Option<u32> {
        if self.channel_2_runs {
            Some(FIFO_POLYGON | self.destination)
        } else {
            None
        }
    }

    /// Accounts for one delivered channel 2 unit (quirks 3 to 5).
    pub const fn channel_2_unit(&mut self, irq: &mut Interrupts) {
        if !self.channel_2_runs {
            return;
        }
        if matches!(Target::of(self.destination), Target::Texture) {
            self.destination = self.destination.wrapping_add(UNIT) & DESTINATION_MASK;
        }
        self.length = self.length.wrapping_sub(UNIT) & LENGTH_MASK;
        if self.length == 0 {
            self.channel_2_runs = false;
            irq.raise_normal(normal::CH2_DMA_DONE);
        }
    }

    /// What sort DMA needs next; `None` when it does not run.
    #[must_use]
    pub const fn sort(&self) -> Option<SortStep> {
        match self.phase {
            Phase::Idle => None,
            Phase::StartLink => Some(SortStep::Link {
                address: SYSTEM_MEMORY | self.table,
                wide: self.wide_links,
            }),
            Phase::Search | Phase::Block => Some(SortStep::Unit {
                address: SYSTEM_MEMORY | self.unit,
            }),
        }
    }

    /// Takes the start link that [`SortStep::Link`] asked for.
    pub const fn sort_link(&mut self, value: u32, irq: &mut Interrupts) {
        if !matches!(self.phase, Phase::StartLink) {
            return;
        }
        let (value, bytes) = if self.wide_links {
            (value, 4)
        } else {
            (value & 0xFFFF, 2)
        };
        self.table = (self.table + bytes) & SYSTEM_MASK;
        self.links_read = self.links_read.wrapping_add(1);
        self.follow(value, irq);
    }

    /// Accounts for one unit delivered to the polygon path (quirks 7 and 8).
    pub fn sort_unit(&mut self, unit: &[u32; UNIT_WORDS], irq: &mut Interrupts) {
        if !matches!(self.phase, Phase::Search | Phase::Block) {
            return;
        }
        self.unit = (self.unit + UNIT) & SYSTEM_MASK;
        self.sent += 1;
        if self.phase == Phase::Search {
            match Pcw(unit[0]).para_type() {
                ParaType::PolygonOrModifierVolume | ParaType::Sprite => {
                    let size = unit[SIZE_WORD] & (MAX_UNITS - 1);
                    self.size = if size == 0 { MAX_UNITS } else { size };
                    self.next = unit[LINK_WORD];
                    self.phase = Phase::Block;
                }
                ParaType::Vertex | ParaType::Reserved => return self.fail(irq),
                ParaType::EndOfList | ParaType::UserTileClip | ParaType::ObjectListSet => {
                    if self.sent >= MAX_UNITS {
                        self.fail(irq);
                    }
                    return;
                }
            }
        }
        if self.sent >= self.size {
            self.follow(self.next, irq);
        }
    }

    /// Goes where a link leads (quirk 6).
    const fn follow(&mut self, link: u32, irq: &mut Interrupts) {
        match link {
            END_OF_LIST => self.phase = Phase::StartLink,
            END_OF_DMA => {
                self.phase = Phase::Idle;
                irq.raise_normal(normal::SORT_DMA_DONE);
            }
            _ => {
                let offset = if self.shifted_links {
                    link.wrapping_mul(UNIT)
                } else {
                    link
                };
                self.unit = self.base.wrapping_add(offset) & SYSTEM_MASK & !(UNIT - 1);
                self.sent = 0;
                self.phase = Phase::Search;
            }
        }
    }

    const fn fail(&mut self, irq: &mut Interrupts) {
        self.phase = Phase::Idle;
        irq.raise_error(error::SORT_DMA_COMMAND_ERROR);
    }
}
