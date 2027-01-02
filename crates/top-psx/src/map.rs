// SPDX-License-Identifier: MPL-2.0
//! PlayStation address segments, physical memory map and bus decode.
//!
//! # Used in
//!
//! - Every console model. The RAM window and the sizes of the expansion and
//!   firmware regions can be changed by the registers in [`crate::memctl`];
//!   this module describes the layout the firmware sets up.
//!
//! # Overview
//!
//! The CPU has no memory management unit. The top three address bits choose
//! a segment, and three of the four segments show the same 512 MiB of
//! physical space \[1] (`doc (psx-spx)`).
//!
//! | Segment | Addresses | Physical | Instruction cache |
//! |---|---|---|---|
//! | KUSEG | `0x0000_0000`..`0x7fff_ffff` | same address, first 512 MiB only | used |
//! | KSEG0 | `0x8000_0000`..`0x9fff_ffff` | address − `0x8000_0000` | used |
//! | KSEG1 | `0xa000_0000`..`0xbfff_ffff` | address − `0xa000_0000` | bypassed |
//! | KSEG2 | `0xc000_0000`..`0xffff_ffff` | CPU-internal control only | — |
//!
//! # Register / port map
//!
//! | Physical address | Size | Contents |
//! |---|---:|---|
//! | `0x0000_0000` | 2 MiB | main RAM, repeated through the first 8 MiB |
//! | `0x1f00_0000` | 8 MiB | expansion region 1 (parallel port) |
//! | `0x1f80_0000` | 1 KiB | scratchpad |
//! | `0x1f80_1000` | 4 KiB | I/O ports, see below |
//! | `0x1f80_2000` | 8 KiB | expansion region 2 |
//! | `0x1fa0_0000` | 2 MiB | expansion region 3 |
//! | `0x1fc0_0000` | 512 KiB | firmware ROM |
//! | `0xfffe_0130` | 4 bytes | cache control, in KSEG2 |
//!
//! I/O blocks, as offsets from `0x1f80_1000`:
//!
//! | Offset | Block |
//! |---|---|
//! | `0x000`..`0x023` | memory control |
//! | `0x040`..`0x04f` | controller and memory card port |
//! | `0x050`..`0x05f` | serial port |
//! | `0x060`..`0x063` | RAM size |
//! | `0x070`..`0x077` | interrupt status and mask |
//! | `0x080`..`0x0ff` | DMA |
//! | `0x100`..`0x12f` | timers |
//! | `0x800`..`0x803` | CD-ROM controller |
//! | `0x810`..`0x817` | graphics |
//! | `0x820`..`0x827` | motion decoder |
//! | `0xc00`..`0xfff` | sound |
//!
//! Not on the CPU bus: 1 MiB of video RAM, 512 KiB of sound RAM and the
//! 32 KiB CD sector buffer \[1].
//!
//! # Behaviour and quirks
//!
//! 1. Main RAM is 2 MiB and appears four times in the first 8 MiB with the
//!    bank size the firmware selects \[1]. Other settings end the range
//!    earlier or later (see [`crate::memctl::RamBanks`]).
//! 2. The scratchpad is reachable through KUSEG and KSEG0 but not through
//!    KSEG1 \[1]. What a KSEG1 access to its address does is not stated;
//!    [`translate`] reports [`Access::Fault`] meanwhile (U-4582).
//! 3. KUSEG addresses from `0x2000_0000` up are not mapped and raise a bus
//!    error \[1].
//! 4. KSEG2 holds only the cache control register \[1]. Other KSEG2 addresses
//!    are reported as [`Access::Fault`] meanwhile (U-4582).
//! 5. Addresses inside the I/O page that belong to no block decode to
//!    [`Region::IoUnused`]. \[1] says that gaps in the I/O page raise a bus
//!    error, but lists several as readable garbage (U-4582).
//! 6. That KUSEG fetches use the instruction cache like KSEG0 fetches is
//!    `inferred` from the segment description in \[1].
//! 7. The scratchpad cannot hold code: an instruction fetch from it raises
//!    a bus error \[1]. The board enforces this.
//! 8. Code can run from expansion regions 1 and 3. Capcom's arcade boards
//!    have a ROM in each, and the comparison runs code from both \[2]
//!    (`single-source`). Star Gladiator needs it: in our own run it fetches
//!    from `0x1fb8_286c`, and the picture stays black if that faults.
//!
//! # Known unknowns
//!
//! - U-4582: read values and faults of unused addresses.
//!
//! # References
//!
//! 1. `psx-spx`, "Memory Map" and "I/O Map",
//!    <https://psx-spx.consoledev.net/memorymap/> and
//!    <https://psx-spx.consoledev.net/iomap/>. Community specification.
//! 2. `ref: mame@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/sony/zn.cpp:624-629`.

/// Size of main RAM in bytes \[1].
pub const RAM_LEN: u32 = 0x0020_0000;
/// Size of the address range in which main RAM repeats by default \[1].
pub const RAM_WINDOW: u32 = 0x0080_0000;
/// First address of expansion region 1 \[1].
pub const EXPANSION1_BASE: u32 = 0x1f00_0000;
/// Size of expansion region 1 \[1].
pub const EXPANSION1_LEN: u32 = 0x0080_0000;
/// First address of the scratchpad \[1].
pub const SCRATCHPAD_BASE: u32 = 0x1f80_0000;
/// Size of the scratchpad \[1].
pub const SCRATCHPAD_LEN: u32 = 0x0000_0400;
/// First address of the I/O page \[1].
pub const IO_BASE: u32 = 0x1f80_1000;
/// Size of the I/O page \[1].
pub const IO_LEN: u32 = 0x0000_1000;
/// First address of expansion region 2 \[1].
pub const EXPANSION2_BASE: u32 = 0x1f80_2000;
/// Size of expansion region 2 \[1].
pub const EXPANSION2_LEN: u32 = 0x0000_2000;
/// First address of expansion region 3 \[1].
pub const EXPANSION3_BASE: u32 = 0x1fa0_0000;
/// Size of expansion region 3 \[1].
pub const EXPANSION3_LEN: u32 = 0x0020_0000;
/// First address of the firmware ROM \[1].
pub const FIRMWARE_BASE: u32 = 0x1fc0_0000;
/// Size of a retail firmware ROM \[1].
pub const FIRMWARE_LEN: u32 = 0x0008_0000;
/// Address of the cache control register, in KSEG2 \[1].
pub const CACHE_CONTROL: u32 = 0xfffe_0130;
/// First physical address outside the mapped 512 MiB \[1].
pub const PHYSICAL_LIMIT: u32 = 0x2000_0000;
/// Size of video RAM in bytes; it is not on the CPU bus \[1].
pub const VRAM_LEN: usize = 0x0010_0000;
/// Size of sound RAM in bytes; it is not on the CPU bus \[1].
pub const SOUND_RAM_LEN: usize = 0x0008_0000;
/// Size of the CD sector buffer in bytes; it is not on the CPU bus \[1].
pub const CD_BUFFER_LEN: usize = 0x8000;

/// The four address segments chosen by the top three address bits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Segment {
    Kuseg,
    Kseg0,
    Kseg1,
    Kseg2,
}

/// The segment an address belongs to.
#[must_use]
pub const fn segment(address: u32) -> Segment {
    match address >> 29 {
        0..=3 => Segment::Kuseg,
        4 => Segment::Kseg0,
        5 => Segment::Kseg1,
        _ => Segment::Kseg2,
    }
}

/// What a CPU address reaches.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Access {
    /// A physical bus address. `cacheable` says whether an instruction
    /// fetch at this address goes through the instruction cache.
    Bus { physical: u32, cacheable: bool },
    /// The CPU-internal cache control register.
    CacheControl,
    /// No mapping: the access raises a bus error. Quirks 2 and 4 name the
    /// cases where this outcome is a choice and not a documented fact.
    Fault,
}

/// Translates a CPU address to what it reaches (overview table, quirks 2–4).
#[must_use]
pub const fn translate(address: u32) -> Access {
    match segment(address) {
        Segment::Kuseg => {
            if address < PHYSICAL_LIMIT {
                Access::Bus {
                    physical: address,
                    cacheable: true,
                }
            } else {
                Access::Fault
            }
        }
        Segment::Kseg0 => Access::Bus {
            physical: address & (PHYSICAL_LIMIT - 1),
            cacheable: true,
        },
        Segment::Kseg1 => {
            let physical = address & (PHYSICAL_LIMIT - 1);
            if physical.wrapping_sub(SCRATCHPAD_BASE) < SCRATCHPAD_LEN {
                Access::Fault
            } else {
                Access::Bus {
                    physical,
                    cacheable: false,
                }
            }
        }
        Segment::Kseg2 => {
            if address & !3 == CACHE_CONTROL {
                Access::CacheControl
            } else {
                Access::Fault
            }
        }
    }
}

/// The device a physical address selects. Each value carries the byte
/// offset inside its block.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Region {
    /// Main RAM, by the byte in the chips.
    Ram(u32),
    Expansion1(u32),
    Scratchpad(u32),
    MemoryControl(u32),
    ControllerPort(u32),
    SerialPort(u32),
    RamSize,
    Interrupt(u32),
    Dma(u32),
    Timers(u32),
    Cdrom(u32),
    Gpu(u32),
    Mdec(u32),
    Spu(u32),
    /// An address of the I/O page that belongs to no block (quirk 5). The
    /// offset is from the start of the I/O page.
    IoUnused(u32),
    Expansion2(u32),
    Expansion3(u32),
    Firmware(u32),
    /// Nothing answers: a bus error.
    Unmapped,
}

/// Decodes a physical address of a console with the layout the firmware sets
/// up (quirk 1). [`crate::MemoryProfile`] applies the RAM window, the region
/// sizes of [`crate::memctl`] and the memories of other boards.
#[must_use]
pub const fn decode(physical: u32) -> Region {
    match physical {
        0..=0x007f_ffff => Region::Ram(physical & (RAM_LEN - 1)),
        0x1fc0_0000..=0x1fc7_ffff => Region::Firmware(physical - FIRMWARE_BASE),
        _ => decode_outside_memories(physical),
    }
}

/// Decodes a physical address outside main RAM and the program ROM. No
/// board can move these regions.
#[must_use]
pub(crate) const fn decode_outside_memories(physical: u32) -> Region {
    match physical {
        0x1f00_0000..=0x1f7f_ffff => Region::Expansion1(physical - EXPANSION1_BASE),
        0x1f80_0000..=0x1f80_03ff => Region::Scratchpad(physical - SCRATCHPAD_BASE),
        0x1f80_1000..=0x1f80_1fff => decode_io(physical - IO_BASE),
        0x1f80_2000..=0x1f80_3fff => Region::Expansion2(physical - EXPANSION2_BASE),
        0x1fa0_0000..=0x1fbf_ffff => Region::Expansion3(physical - EXPANSION3_BASE),
        _ => Region::Unmapped,
    }
}

/// Decodes an offset inside the I/O page (second table of the header).
#[must_use]
pub const fn decode_io(offset: u32) -> Region {
    match offset {
        0x000..=0x023 => Region::MemoryControl(offset),
        0x040..=0x04f => Region::ControllerPort(offset - 0x040),
        0x050..=0x05f => Region::SerialPort(offset - 0x050),
        0x060..=0x063 => Region::RamSize,
        0x070..=0x077 => Region::Interrupt(offset - 0x070),
        0x080..=0x0ff => Region::Dma(offset - 0x080),
        0x100..=0x12f => Region::Timers(offset - 0x100),
        0x800..=0x803 => Region::Cdrom(offset - 0x800),
        0x810..=0x817 => Region::Gpu(offset - 0x810),
        0x820..=0x827 => Region::Mdec(offset - 0x820),
        0xc00..=0xfff => Region::Spu(offset - 0xc00),
        _ => Region::IoUnused(offset),
    }
}
