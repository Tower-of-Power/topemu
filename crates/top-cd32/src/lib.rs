// SPDX-License-Identifier: MPL-2.0
//! Commodore Amiga CD32 board: memory map, firmware slots and controller
//! ports.
//!
//! # Overview
//!
//! The console is a 68EC020 at half the master crystal, the AGA chipset
//! (Alice, Lisa, Paula), two 8520-compatible interface adapters, the
//! Akiko gate array with a double-speed CD drive, 2 MiB of Chip RAM, two
//! 512 KiB ROMs and 1 KiB of save EEPROM. It has two controller ports, an
//! auxiliary keyboard connector and an expansion bay that takes the
//! MPEG module. (Consensus \[2]\[3]; research note
//! `docs/research/cd32/README.md`.)
//!
//! `top-machine-cd32` assembles the board and runs it.
//! This crate has the parts without a kernel: the address decode ([`map`]), the pad
//! ([`pad`]), the mouse ([`mouse`]), the controller ports ([`port`]), the
//! access to Chip RAM ([`ram`]) and the firmware identity below. The
//! remaining board units are tickets B-2 and B-7 to B-9 of the plan.
//!
//! # Address decode
//!
//! 24-bit addresses; end points inclusive. Rows marked W come from `WinUAE`
//! \[6] alone; the others are documented or common to the sources.
//!
//! ```text
//! $000000-$1FFFFF  Chip RAM (ROM overlaid from $000000 after reset, quirk 1)
//! $200000-$9FFFFF  expansion memory space, empty on the stock console
//! $A80000-$AFFFFF  Kickstart ROM again                                    W
//! $B00000-$B7FFFF  extended ROM again                                     W
//! $B80000-$B8FFFF  Akiko, in the lower half
//! $B90000-$B9FFFF  custom chip registers again                            W
//! $BE0000-$BFFFFF  interface adapters, register on A11-A8: CIA-A when A13
//!                  is high (odd bytes), CIA-B when it is low (even
//!                  bytes). MAME [7] decodes $BF0000-$BFFFFF only
//! $C00000-$CFFFFF  custom chip registers again
//! $DD0000-$DEFFFF  board identification (quirk 6)                         W
//! $DF0000-$DFFFFF  custom chip registers, documented at $DFF000
//! $E00000-$E7FFFF  extended ROM, on a 16-bit data bus (quirk 5)
//! $E80000-$EFFFFF  autoconfiguration space
//! $F00000-$F7FFFF  diagnostic / expansion ROM space
//! $F80000-$FFFFFF  Kickstart ROM, on a 16-bit data bus (quirk 5)
//! ```
//!
//! # Interface adapter lines
//!
//! CIA-A port A as wired here (`WinUAE` \[6]; MAME \[7] agrees except where
//! noted). The computers use the same bits as in \[1] appendix F.
//!
//! ```text
//! bit 0    CD audio on when high; an input reads as high. The driver of
//!          AROS [8] agrees; MAME has the opposite level (U-4904). On the
//!          computers this is the overlay
//! bit 1    power light, on when low
//! bits 2-5 floppy inputs of the computers; no drive on this console
//! bit 6    port 1 fire, and the shift clock of its pad
//! bit 7    port 2 fire, and the shift clock of its pad
//! ```
//!
//! The event counter of CIA-A does not count the vertical sync of the
//! picture. Akiko feeds it a pulse of its own every 313 lines, or every
//! 262 lines while bit 23 of its control register is set. (`WinUAE`.) CIA-B
//! counts horizontal sync. (Official \[1].)
//!
//! # Behaviour and quirks
//!
//! 1. After reset the Kickstart ROM answers at `$000000`, so the processor
//!    finds its reset vectors. The first write to any CIA-A register ends
//!    this; port A bit 0 does not control it as it does on the computers.
//!    (`WinUAE`.)
//! 2. An address selects exactly one interface adapter. On the computers
//!    each has its own address line and one address can select both; here
//!    A12 is not decoded. The byte lane of the other adapter reads 0.
//!    (`WinUAE`.)
//! 3. An address that no unit answers reads 0. `WinUAE` has this as a
//!    setting of its CD32 model; MAME returns ones for every Amiga. A
//!    write-only custom register is a different case. Both are `U-4907`.
//! 4. The firmware is two images identified by SHA-1; the values in
//!    [`firmware`] come from an emulator's user documentation and have
//!    not been checked against a file. (Secondary \[4].)
//! 5. The two ROMs are 16 bits wide, so a long-word read takes two bus
//!    cycles. (`WinUAE`.)
//! 6. `$DE1000` gives an identification byte, one bit per read in bit 7,
//!    highest bit first: `$F1`. An Amiga 1200 gives `$D1` there. (`WinUAE`.)
//! 7. The interrupt of Akiko joins CIA-A on the `PORTS` request of Paula,
//!    processor level 2. (`WinUAE`, MAME.)
//!
//! # Known unknowns
//!
//! - `U-4904`: the level that mutes CD audio, and the unused port bits.
//! - `U-4907`: unmapped reads and mirrors.
//! - `U-4930`: pad identification bits and clock edge.
//! - `U-4969`: the pull-ups of the button pins in mice and joysticks.
//!
//! # References
//!
//! - \[1] Commodore-Amiga, *Amiga Hardware Reference Manual*, 3rd
//!   edition, chapter 8 and appendix F.
//! - \[2] Wikipedia, "Amiga CD32".
//! - \[3] The Big Book of Amiga Hardware, CD32 entry.
//! - \[4] FS-UAE documentation, "Kickstart ROMs".
//! - \[5] Gerd Kautzmann, "CD32 Gamepad" pin and shift-register
//!   description.
//! - \[6] `WinUAE`, `memory.cpp`, `cia.cpp`, `custom.cpp`, `gayle.cpp`,
//!   `inputdevice.cpp`, with its CD32 preset.
//! - \[7] MAME, `amiga.cpp`.
//! - \[8] AROS, `arch/m68k-amiga`: `devs/cd/cd32.c` and
//!   `lowlevel/readjoyport.c`.
//!
//! The revisions of \[6] to \[8] are pinned in
//! `docs/research/cd32/references.md`. They were read for the behaviour
//! above, which is described and implemented in our own words.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

pub mod map;
pub mod mouse;
pub mod pad;
pub mod port;
pub mod ram;

#[cfg(test)]
mod tests;

pub use top_aga::beam::Standard;

/// The family machine tag for chunked state files (plan decision D15).
pub const MACHINE_TAG: [u8; 4] = *b"CD32";

/// Bytes of Chip RAM.
pub const CHIP_RAM_BYTES: usize = 2 * 1024 * 1024;

/// Firmware images the console needs (quirk 4).
pub mod firmware {
    /// Bytes of each of the two ROM images.
    pub const ROM_BYTES: usize = 512 * 1024;
    /// SHA-1 of Kickstart 3.1 revision 40.60 for the CD32, as lower-case
    /// hexadecimal. Secondary source; unverified against a file.
    pub const KICKSTART_SHA1: &str = "3525be8887f79b5929e017b42380a79edfee542d";
    /// SHA-1 of the CD32 extended ROM revision 40.60. Secondary source;
    /// unverified against a file.
    pub const EXTENDED_SHA1: &str = "5bef3d628ce59cc02a66e6e4ae0da48f60e78f7f";
}
