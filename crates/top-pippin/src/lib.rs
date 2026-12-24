// SPDX-License-Identifier: MPL-2.0
//! # Apple Pippin board (Bandai Pippin Atmark, Pippin @WORLD, Katz Media KMP 2000)
//!
//! **State of this crate: skeleton.** It holds what the research note
//! (`docs/research/pippin/README.md`) establishes: the models, the address
//! map, a bus over RAM, frame buffer, ROM and host bridge for the `top-ppc`
//! core. The interrupt controller, the DMA channels, the video controller
//! and its clock generator are units that `top-machine-pippin` puts on the
//! bus. The other devices are decoded and not modelled: an access to one is
//! reported, not guessed.
//!
//! ## Overview
//!
//! A `PowerPC` 603 at 66 MHz on a cut-down PCI-generation Macintosh board:
//! a host bridge and memory controller, one I/O controller (interrupts,
//! descriptor-based DMA, chip selects for SCSI, serial, the Cuda
//! microcontroller, audio and floppy) and on-board video with its own 1 MB
//! frame buffer. 6 MB of memory on the first model with that buffer, a
//! 4 MB ROM on a plug-in board, 128 KB of flash storage \[1] (see the
//! research note for the confidence of each fact).
//!
//! ## Memory map
//!
//! No Apple document with the map was found. The rows marked "reference"
//! are what the reference emulator decodes \[2]; \[3] agrees except where a
//! note says so.
//!
//! ```text
//! range                     unit                              confidence
//! 0x00000000 + n * 16 MiB   RAM bank n: 0, 1 on the board,    reference
//!                           2, 3 in the expansion slot
//! 0x40000000 .. 0x4007FFFF  flash storage, one byte in the    reference
//!                           top lane of each word (U-5080)
//! 0xF0000000 .. 0xF00FFFFF  frame buffer, 1 MiB               reference
//! 0xF0800000 .. 0xF08007FF  video controller registers        reference
//! 0xF1000000 .. 0xF10003FF  colour table, 256 words           reference
//! 0xF2000000 .. 0xF27FFFFF  expansion bus input and output    reference
//! 0xF2800000 .. 0xF2BFFFFF  configuration address             reference
//! 0xF2C00000 .. 0xF2DFFFFF  configuration data                reference
//! 0xF2E00000 .. 0xF2FFFFFF  special / interrupt acknowledge   reference
//! 0xF3000000 .. 0xF301FFFF  I/O controller, once software     reference
//!                           has put it there (below)
//! 0xF8000000 .. 0xF80007FF  memory controller registers       reference
//! 0xFFC00000 .. 0xFFFFFFFF  ROM, 4 MiB                        reference; the
//!                           reset vector is inside it         (manual)
//! ```
//!
//! The host bridge with its registers is in `bridge`. The I/O controller is
//! device 16 of the expansion bus. Its base is a configuration register that
//! the ROM writes; `0xF3000000` is the value the reference names. Offsets from the base:
//!
//! ```text
//! 0x00020 events, 0x00024 mask, 0x00028 clear (write), 0x0002C levels
//! 0x08000 + 0x100 * n   DMA channel n
//! 0x10000 SCSI          0x11000 Ethernet     0x12000 serial, compact
//! 0x13000 serial        0x14000 audio codec  0x15000 floppy
//! 0x16000 VIA (Cuda), 8 KiB, a register every 0x200
//! 0x18000 second SCSI   0x19000 Ethernet address
//! 0x1A000 + 0x1000 * n  chip select n + 1; 4 is the high address and 6
//!                       the data of the parameter RAM
//! ```
//!
//! Registers of the I/O controller are little-endian. The others with more
//! than one byte are big-endian; the video controller puts its fields at
//! the most significant end of the word. The block of the console's
//! controller is taken to be that of the Macintosh boards with the same
//! part, and Ethernet is not expected on a console. The CD-ROM drive is on
//! the second SCSI controller, `map::DISC_SCSI` (U-5055).
//!
//! ## Interrupts
//!
//! `map::Interrupt` lists the sources (reference). A source is active high
//! in the level register. Mask bit 31 selects the mode: clear, an event is
//! latched when a source rises; set, on both edges. An event stays until
//! software writes its clear bit, even if its source falls (U-5026, \[4]);
//! clear bit 31 in the second mode clears all of them. The processor input
//! is active while an event is not masked.
//! The input of the video controller comes from the firmware of two
//! consoles (U-5023); `map::VIDEO_INTERRUPT` is the one place that names it.
//!
//! ## DMA channels
//!
//! `map::DmaChannel` lists the assignment (reference). Channel `n` requests
//! interrupt bit `n`. The registers and the command descriptor are in `dma`;
//! U-5024 is what the part may do beyond them.
//!
//! ## Behaviour and quirks
//!
//! 1. **Unmapped accesses.** A data read that no unit answers returns all
//!    ones and a write is dropped, as in \[3]; a fetch ends with an error.
//!    Each one is counted so that the machine can report it (U-5025). An access to a device that is not modelled yet ends with an
//!    error.
//! 2. **Writes to ROM.** Ignored and counted (U-5025).
//! 3. **RAM banks.** Each bank answers in a window of 16 MiB, so RAM has
//!    holes. A bank holds 1, 4, 8 or 16 MiB. A real bank repeats inside its
//!    window, and the ROM sizes memory by it. As in the reference, only the
//!    pages that the ROM probes repeat (U-5022) and the rest of a window is
//!    unmapped.
//! 4. **Video.** 640×480 in 8-bit indexed or 16-bit direct colour \[1]. A
//!    direct pixel takes each component through the colour table (U-5042).
//!    The registers are in `video`; the scale of the frame-buffer address
//!    is U-5043 (`video::first_pixel`). Timing per output is U-5040, the
//!    convolution filter U-5041.
//! 5. **Pixel clock.** A separate part on the serial bus of the Cuda makes
//!    it; see `clock`.
//!
//! ## Known unknowns
//!
//! - U-5020: clock tree. U-5021: whether the memory map is that of the
//!   hardware. U-5022: RAM per model and bank aliases.
//! - U-5023: interrupt bits of the video controller. U-5024: DMA command
//!   descriptor. U-5026: latched events. U-5027: registers of the host
//!   bridge. U-5055: SCSI controller of the drive. U-5080: flash.
//! - U-5025: unmapped accesses and writes to ROM.
//! - U-5040: video timing. U-5041: convolution filter. U-5042: colour
//!   table. U-5043: frame-buffer registers.
//!
//! ## References
//!
//! - \[1] `docs/research/pippin/README.md` and the sources it cites.
//! - \[2] MAME `43299ee947b34307404b8c726a19cefd1357d1ad`:
//!   `src/mame/apple/pippin.cpp:97-275`, `src/mame/apple/heathrow.cpp:55-113`,
//!   `src/mame/apple/bandit.cpp:67-376`, `src/mame/apple/taos.cpp`,
//!   `src/mame/apple/athensprime.cpp:22-115`,
//!   `src/devices/machine/pci.cpp:52-73, 208-300, 1004-1067`.
//! - \[3] `DingusPPC` `82aa59be4a51fd1c891925433d8afe2f6477fb49`:
//!   `machines/machinepippin.cpp:38-90` (ROM, banks, bus slots),
//!   `devices/memctrl/aspen.cpp:28-178`, `devices/video/taos.h:39-118`,
//!   `devices/common/clockgen/athens.cpp:43-167`, `devices/video/taos.cpp:35-265`, `devices/common/pci/bandit.cpp:145-355`,
//!   `devices/ioctrl/grandcentral.cpp:160-560`,
//!   `devices/ioctrl/macio.h:59-89`, `cpu/ppc/ppcmmu.cpp:800-910`.
//! - \[4] Operating-system drivers of the same interrupt controller, for
//!   comparison: Linux `19ccdec18fd37b0d8444f1eccf231f2e344450a2`,
//!   `arch/powerpc/platforms/powermac/pic.c`, and NetBSD
//!   `4133890626cf48aa23d1b706909ea90e348f8e67`,
//!   `sys/arch/macppc/macppc/pic_ohare.c`.
//! - \[5] `ClassicMac` `980eb68d488446e0c9ca05b80b48367bf3e62626`:
//!   `pippin/hw_display_pippin_taos.c:22-73, 296-306, 470-490`.
//!
//! Savestate identity (machine tag, chunk ids, memory block ids, schema
//! rows) is in `top-machine-pippin`.

#![no_std]
#![forbid(unsafe_code)]
#![allow(
    clippy::cast_possible_truncation,
    reason = "pixel components and sizes bounded by the 32 MiB RAM limit are narrowed on purpose"
)]

extern crate alloc;

pub mod bridge;
pub mod clock;
pub mod dma;
pub mod interrupt;
pub mod map;
pub mod memory;
pub mod model;
pub mod video;

#[cfg(test)]
mod tests;
