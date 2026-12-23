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
//! Machine execution belongs to `top-machine-cd32` (plan crate map).
//! This crate is a skeleton: the address decode ([`map`]), the pad
//! ([`pad`]) and the firmware identity below. The remaining board units
//! are tickets B-2 to B-9 of the plan.
//!
//! # Address decode
//!
//! 24-bit addresses; end points inclusive.
//!
//! ```text
//! $000000-$1FFFFF  Chip RAM (ROM overlaid from $000000 while OVL is high)
//! $200000-$9FFFFF  expansion memory space, empty on the stock console
//! $B80000-$B8FFFF  Akiko
//! $BF0000-$BFFFFF  interface adapters: CIA-A when A12 is low (odd bytes),
//!                  CIA-B when A13 is low (even bytes), register on A11-A8
//! $DFF000-$DFFFFF  custom chip registers
//! $E00000-$E7FFFF  extended ROM
//! $E80000-$EFFFFF  autoconfiguration space
//! $F00000-$F7FFFF  diagnostic / expansion ROM space
//! $F80000-$FFFFFF  Kickstart ROM
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. After reset the overlay line (CIA-A port A bit 0) is high and the
//!    Kickstart ROM answers at `$000000`, so the processor finds its
//!    reset vectors; the ROM clears the line early in its start-up.
//!    (Official \[1] chapter 8 for the mechanism.)
//! 2. Both interface adapters can be selected by one address, because
//!    each is decoded from its own address line. (Official \[1] appendix
//!    F.)
//! 3. What an address outside the table returns, and how far the custom
//!    register block and Akiko are mirrored, is `U-4907`.
//! 4. The firmware is two images identified by SHA-1; the values in
//!    [`firmware`] come from an emulator's user documentation and have
//!    not been checked against a file. (Secondary \[4].)
//!
//! # Known unknowns
//!
//! - `U-4907`: unmapped reads and mirrors.
//! - `U-4930`: pad identification bits and clock edge.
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
//!
//! Research provenance: documentation only; no emulator source, vendor
//! source or firmware disassembly was consulted for this crate.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

pub mod map;
pub mod pad;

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
