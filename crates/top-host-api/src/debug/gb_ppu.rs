// SPDX-License-Identifier: MPL-2.0
//! Read-only Game Boy PPU snapshots at the debugger cut (ADR-0025, #826).

use alloc::boxed::Box;

/// PPU registers and raster counters sampled together.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GbPpuRegisters {
    pub lcdc: u8,
    /// CPU-visible STAT, including the OAM DMA mode override.
    pub stat: u8,
    /// CPU-visible LY, which can differ from the physical line.
    pub ly: u8,
    pub lyc: u8,
    pub scx: u8,
    pub scy: u8,
    pub wx: u8,
    pub wy: u8,
    pub bgp: u8,
    pub obp0: u8,
    pub obp1: u8,
    pub line: u8,
    pub dot: u16,
    pub physical_mode: u8,
    /// Internal window row, or -1 before the first trigger.
    pub window_line: i16,
}

/// Color-family PPU state, also present in DMG compatibility mode.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GbPpuColor {
    /// Native CGB rendering uses map and OBJ palette/bank attributes.
    pub native: bool,
    /// CPU-selected VRAM bank.
    pub vbk: u8,
    /// Eight four-color palettes in little-endian RGB555, with raw bit 15 retained.
    pub bg_ram: [u8; 64],
    pub obj_ram: [u8; 64],
}

/// One physical OAM slot and its selection on the current visible line.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GbPpuSprite {
    /// Live OAM bytes in Y, X, tile, flags order.
    pub bytes: [u8; 4],
    /// Y and X retained by the scan, including entries already fetched in mode 3.
    pub selected_yx: Option<[u8; 2]>,
}

/// Raw PPU memory and registers. No read is subject to CPU bus access gates.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GbPpuView {
    pub registers: GbPpuRegisters,
    /// Physical VRAM in bank order, 8 KiB per bank.
    pub vram: Box<[u8]>,
    pub oam: [GbPpuSprite; 40],
    pub color: Option<GbPpuColor>,
}
