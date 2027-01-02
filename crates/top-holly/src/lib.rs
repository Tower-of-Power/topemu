// SPDX-License-Identifier: MPL-2.0
//! # Sega Dreamcast Holly system chip
//!
//! **Used in:** every Sega Dreamcast console board (HKT-3000 family and
//! later revisions), Sega NAOMI / NAOMI 2 (315-6267 / 315-6318A), and Sammy
//! Atomiswave (315-6267 / 315-6318A). Shared bus DMA, G1, interrupt and Maple
//! contracts serve all three boards while keeping Dreamcast defaults intact.
//! (Dreamcast: official \[1]; NAOMI and Atomiswave: single-source via the
//! board studies)
//!
//! **Status:** skeleton. This crate holds the register map and the bit
//! fields, the interrupt block (`sb.rs`), the sync generator (`spg.rs`), the
//! window of the video output (`vo.rs`) and the two paths into texture memory
//! (`vram.rs`).
//! The parameter, region, object-list and texture formats are in
//! `top-pvr2-format`, which the renderer shares. The tile accelerator reads
//! its input (`ta.rs`) and writes the display list (`ta_bin.rs`). The two DMA
//! paths that feed it are in `ta_dma.rs`, the video converter in `yuv.rs`.
//!
//! ## Overview
//!
//! Holly combines two blocks behind the SH-4 bus.
//!
//! - The `PowerVR2` CORE, a tile-based deferred renderer with its tile
//!   accelerator (TA), its sync pulse generator (SPG) and the video output.
//! - The system bus controller: interrupt collection, the channel 2 and sort
//!   DMA paths into the TA, the Maple peripheral bus, the G1 bus (boot ROM,
//!   flash, GD-ROM) and the G2 bus (AICA, modem, expansion).
//!
//! A frame goes through four steps. (official \[1], \[2])
//!
//! 1. The program writes display lists into the TA FIFO, one list type at a
//!    time: opaque, opaque modifier volume, translucent, translucent modifier
//!    volume, punch-through. See `param.rs` of `top-pvr2-format`.
//! 2. The TA converts each input primitive into an ISP/TSP parameter block in
//!    texture memory, and appends an object-list entry to the object pointer
//!    block of every 32 by 32 pixel tile the primitive's bounding box touches.
//! 3. The program writes a region array: one entry per tile to render, with
//!    the pointers to that tile's five object lists. See `region.rs` of
//!    `top-pvr2-format`.
//! 4. `STARTRENDER` makes the CORE walk the region array. For each tile the
//!    image synthesis processor (ISP) resolves visibility per pixel from the
//!    plane equations, the texture and shading processor (TSP) shades the
//!    visible fragments, and the tile is written to the frame buffer or to a
//!    texture.
//!
//! ## Register map
//!
//! Physical addresses in SH-4 area 0 and area 4. (official \[1] §2, §8)
//!
//! | Address | Block | Module |
//! |---|---|---|
//! | `005F6800–005F69FF` | System bus: DMA into the TA, interrupts, settings | `ta_dma.rs`, `sb.rs`, `control.rs` |
//! | `005F6C00–005F6CFF` | Maple bus host | `maple.rs` |
//! | `005F7000–005F70FF` | G1 bus: GD-ROM task file | crate `top-gdrom` |
//! | `005F7400–005F74FF` | G1 bus: GD-ROM DMA | `bus_dma.rs` |
//! | `005F7800–005F7CFF` | G2 bus and graphics: DMA channels | `bus_dma.rs` |
//! | `005F8000–005F9FFF` | `PowerVR2` CORE registers | `core_regs.rs`, `render.rs` |
//! | `04000000–047FFFFF` | Texture memory, 64-bit access path (8 MiB DC; `04000000–04FFFFFF` 16 MiB NAOMI) | `vram.rs` |
//! | `05000000–057FFFFF` | Texture memory, 32-bit access path (8 MiB DC; `05000000–05FFFFFF` 16 MiB NAOMI) | `vram.rs` |
//! | `10000000–107FFFFF` | TA FIFO: polygon path | `ta.rs` |
//! | `10800000–10FFFFFF` | TA FIFO: YUV converter path | `yuv.rs` |
//! | `11000000–11FFFFFF` | TA FIFO: direct texture path | `ta_dma.rs`, `vram.rs` |
//!
//! ## Behaviour and quirks
//!
//! 1. Texture memory on Dreamcast is two 4 MiB SDRAM banks (8 MiB total,
//!    [`vram::VramGeometry::DREAMCAST`]). On NAOMI and each NAOMI 2 CLX2 it is
//!    two 8 MiB pages of two 4 MiB banks (16 MiB total,
//!    [`vram::VramGeometry::NAOMI`], U-5841). Within each 8 MiB page the 32-bit
//!    path sees bank 0 at offsets `000000–3FFFFF` and bank 1 at
//!    `400000–7FFFFF`, while bit 23 selects the page on 16 MiB. The 64-bit path
//!    interleaves the banks: 32-bit word `n` of the 64-bit view is word `n / 2`
//!    of bank `n % 2`. Textures use the 64-bit view. Frame buffers and display
//!    lists (region array, object lists, parameters) use the 32-bit view.
//!    (banks: official \[1] §2.4; display lists: \[4] and the measurements
//!    that `ta_bin.rs` cites, confidence high; 16 MiB NAOMI page/bank layout:
//!    single-source \[5], U-5841)
//! 2. The TA accepts input in units of 32 bytes. A 64-byte parameter is two
//!    consecutive units. (official \[1] §3.4, confidence high)
//! 3. A list is open from its first global parameter to its end-of-list
//!    parameter, and each list type can be sent once per frame unless
//!    `TA_LIST_CONT` continues the frame. (official \[1] §3.4, confidence
//!    medium)
//! 4. The CORE interrupt outputs feed `SB_ISTNRM` in `sb.rs`; Holly has no
//!    interrupt register of its own inside the CORE block. (official \[1]
//!    §8.4, confidence high)
//! 5. Depth is a 32-bit floating-point `1/w` value compared per pixel; there
//!    is no fixed-point depth buffer in memory. The rounding of the internal
//!    depth is not documented (U-5223).
//!
//! ## Known unknowns
//!
//! - U-5220: reset values and field layouts this skeleton does not assert.
//! - U-5222: mip-map level offsets for VQ and palette textures.
//! - U-5224: tile accelerator errors.
//! - U-5232: what opens and closes a tile accelerator list.
//! - U-5233: object pointer blocks of different sizes.
//! - U-5234: tile lists with several user clip modes.
//! - U-5235: sort DMA with malformed blocks.
//! - U-5236: details of the YUV converter.
//! - U-5244: time and edge cases of the G1, G2 and graphics DMA.
//! - U-5228: how long a render takes.
//! - U-5223: internal depth and colour precision of the ISP and the TSP.
//! - U-5841: bank and page bit assignment in the 16 MiB NAOMI narrow VRAM view.
//!
//! ## References
//!
//! 1. Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*,
//!    developer documentation: §2 "Memory map", §3 "CORE and TA", §8 "System
//!    bus registers". Section titles are quoted from memory (confidence
//!    medium on the numbering).
//! 2. NEC / `VideoLogic`, *`PowerVR` Series 2 (`CLX2`) hardware
//!    specification*, as summarised in reference 1.
//! 3. Marcus Comstedt, *Dreamcast Programming*, public hardware notes:
//!    "`PowerVR`". <https://mc.pp.se/dc/pvr.html>
//! 4. `KallistiOS`, the homebrew system library: register, interrupt event
//!    and parameter declarations. <https://github.com/KallistiOS/KallistiOS>
//! 5. `docs/research/naomi/README.md` §§1, 3, `docs/research/naomi/plan.md`
//!    §2.2, and `docs/unknowns/U-5841-naomi-vram-banks.md` (16 MiB CLX2 VRAM
//!    geometry, citing MAME `src/mame/sega/naomi.cpp:1313–1320,1532–1537` and
//!    Flycast `core/hw/pvr/pvr_mem.h:21–34`).

#![no_std]
#![forbid(unsafe_code)]

pub mod bus_dma;
pub mod control;
pub mod core_regs;
pub mod maple;
pub mod poll;
pub mod render;
pub mod sb;
pub mod spg;
pub mod ta;
pub mod ta_bin;
pub mod ta_dma;
pub mod vo;
pub mod vram;
pub mod yuv;
