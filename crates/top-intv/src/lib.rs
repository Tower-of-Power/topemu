// SPDX-License-Identifier: MPL-2.0
//! Mattel Intellivision Master Component board units and connectors.
//!
//! # Used in
//!
//! The Intellivision Master Component, the Intellivision II, the Sears and
//! Tandy models and the later reissues (consensus \[1]\[5]).
//!
//! # Overview
//!
//! A CP1610 processor, the STIC video chip and an AY-3-8914 sound chip share
//! one 16-bit multiplexed bus. Every device decodes the processor's bus
//! phases itself and keeps its own copy of the address latch. The board has
//! 240 bytes of scratch RAM, 352 words of system RAM that also hold the
//! background table, a 4096-word Executive ROM, and the two graphics
//! memories behind the STIC. Two hand controllers are read through the
//! sound chip's I/O ports. One crystal clocks everything: the STIC at the
//! crystal rate, the sound chip at half and the processor's machine cycle
//! at a quarter (consensus \[1]\[5]).
//!
//! # Register / port map
//!
//! ```text
//! range        width  device
//! 0000..003F   14     STIC registers (aliases in the STIC crate)
//! 0080..0081   16     Intellivoice, when attached
//! 00F0..00FF   8      ECS sound chip, when attached
//! 0100..01EF   8      scratch RAM
//! 01F0..01FF   8      AY-3-8914, in its own register order
//! 0200..035F   16     system RAM (0200..02EF background table)
//! 0400..04FF   10     Executive extension, Intellivision II only
//! 1000..1FFF   10     Executive ROM
//! 3000..37FF   8      GROM, through the STIC
//! 3800..3FFF   8      GRAM, through the STIC
//! 4000..47FF   8      ECS RAM, when attached
//! 5000..6FFF          cartridge, standard position
//! other               cartridge or peripheral, else the floating bus
//!
//! sound chip address   AY-3-8910 register
//! 01F0 01F1 01F2       R0 R2 R4    tone period low, A B C
//! 01F3                 R11         envelope period low
//! 01F4 01F5 01F6       R1 R3 R5    tone period high, A B C
//! 01F7                 R12         envelope period high
//! 01F8                 R7          enables and port directions
//! 01F9                 R6          noise period
//! 01FA                 R13         envelope shape
//! 01FB 01FC 01FD       R8 R9 R10   level, A B C (6 bits)
//! 01FE                 R14         port A: right hand controller
//! 01FF                 R15         port B: left hand controller
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Vectors.** The board answers the processor's IAB phase with
//!    `$1000` at reset and `$1004` for an interrupt (consensus \[1]).
//! 2. **Widths.** Narrow devices drive only their low bits. Scratch RAM and
//!    the sound chip return zero in bits 15:8; the Executive returns zero
//!    in bits 15:10 (consensus \[1]). What narrow devices leave on the
//!    undriven lines electrically is part of U-4302.
//! 3. **Floating bus.** An address nothing answers reads `$FFFF` (single
//!    source \[1], U-4302).
//! 4. **Stack.** R6 grows upward. The Executive starts it at `$02F1`, just
//!    above the background table (consensus \[1]\[3]).
//! 5. **Sound chip levels.** The level registers are six bits wide. Bits
//!    5:4 equal to zero select the fixed level in bits 3:0; any other value
//!    selects the envelope, attenuated for `10` and `01` (U-4303).
//! 6. **Hand controllers.** Each controller pulls port lines low. A port
//!    reads the inverted OR of the patterns of every closed contact, so
//!    many combinations cannot be told apart (consensus \[1]\[4]; U-4307).
//! 7. **Cartridge.** The cartridge sees the whole bus and the phase lines
//!    and may answer any address the console leaves free. Original boards
//!    are fixed address maps, some with RAM, a few with 4K page switching
//!    (consensus \[1]). The map description in [`cartridge`] covers them.
//! 8. **Time base.** On the project's reference grids one crystal period is
//!    45 ticks (180 per machine cycle, 2 688 120 per frame) on an NTSC board
//!    (3 579 545 Hz on the 161 079 525 Hz grid) and 4 ticks (16 per machine
//!    cycle, 319 488 per frame) on a PAL board (4 000 000 Hz on the
//!    16 000 000 Hz grid; ADR-0050 §2, U-4305, U-4318).
//!
//! # Known unknowns
//!
//! - [U-4302](../../../docs/unknowns/U-4302-intv-stic-readback-and-floating-bus.md) — floating bus and undriven lines.
//! - [U-4303](../../../docs/unknowns/U-4303-intv-ay-3-8914-level-envelope-and-dac.md) — sound chip level registers.
//! - [U-4304](../../../docs/unknowns/U-4304-intv-firmware-image-identities.md) — firmware identities.
//! - [U-4305](../../../docs/unknowns/U-4305-intv-pal-secam-timing-and-palette.md) — PAL boards.
//! - [U-4318](../../../docs/unknowns/U-4318-intv-pal-stic-windows-busrq-and-audio.md) — PAL STIC windows, BUSRQ, border and audio details.
//! - [U-4307](../../../docs/unknowns/U-4307-intv-hand-controller-multiple-contacts.md) — controller contacts.
//! - [U-4309](../../../docs/unknowns/U-4309-intv-power-on-memory-state.md) — power-on memory contents.
//!
//! # References
//!
//! - \[1] Intellivision Wiki, pages "Memory Map", "PSG", "Hand Controller", "Hardware". <http://wiki.intellivision.us/>
//! - \[2] General Instrument, *AY-3-8910/8912 Programmable Sound Generator Data Manual* and the AY-3-8914 catalog entry.
//! - \[3] *Your Friend the EXEC*, Mattel Electronics programmer's guide, prose chapters.
//! - \[4] "Intellivision controller" pin and contact write-up, archived at <https://arcarc.xmission.com/>.
//! - \[5] `TopEmu`, `docs/research/intv/hardware.md` and `docs/research/intv/plan.md`.
//!
//! # Provenance
//!
//! Written from the documents above. No emulator source, vendor source or
//! firmware disassembly was consulted. The machine tag and chunk
//! identities are assigned at integration (plan D13).

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod bus;
pub mod cartridge;
pub mod controller;
pub mod ecs;
pub mod jlp;
pub mod memory;
pub mod open_firmware;
pub mod profile;
pub mod psg;
pub mod voice;

/// Launch identity tag of the family (ADR-0050 §3).
pub const MACHINE_TAG: [u8; 4] = *b"INTV";

#[cfg(test)]
mod open_firmware_tests;
#[cfg(test)]
mod tests;
