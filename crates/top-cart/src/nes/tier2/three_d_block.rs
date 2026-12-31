// SPDX-License-Identifier: MPL-2.0
//! Hwang Shinwei `3D-BLOCK` (NES 2.0 mapper 355)
//!
//! ## Used in
//!
//! *3D Block* (1989) and *Block Force*, both unlicensed \[1].
//!
//! ## Overview
//!
//! 32 KiB PRG-ROM without banking, 8 KiB CHR-RAM and vertical mirroring, as on
//! NROM-256, plus a `PIC16C54` microcontroller that watches the CPU address bus
//! and drives `/IRQ` \[1]. This module has the memory map and the program image.
//! `crates/top-nes/src/three_d_block.rs` runs the microcontroller and has its
//! pin map and timing.
//!
//! ## Register map
//!
//! None. CPU writes have no effect on the memory map, and the microcontroller
//! does not see the data lines.
//!
//! ## Behaviour and quirks
//!
//! 1. **Program image (`single-source` \[1]).** NES 2.0 stores the 512 words as one
//!    miscellaneous ROM of 1024 little-endian bytes after PRG-ROM. The games do
//!    not work without it, so an image without it is refused by name. iNES 1.0
//!    and UNIF cannot carry it.
//! 2. **Identity.** The payload hash of the mounted board covers PRG-ROM and the
//!    program image. A saved state from another program image does not load.
//! 3. **State.** All registers stay cold. The microcontroller state belongs to
//!    its own unit and file chunk (`NPIC`).
//!
//! ## Known unknowns
//!
//! `U-3926`: clock source and phase, reset wiring and fuses.
//!
//! ## References
//!
//! \[1] `NESdev` Wiki, NES 2.0 Mapper 355, <https://www.nesdev.org/wiki/NES_2.0_Mapper_355>.

use super::{Registers, Tier2Board};

/// Bytes in the program image of the microcontroller.
pub const MCU_ROM_BYTES: usize = 1024;

impl Registers {
    pub(super) fn valid_three_d_block(self) -> bool {
        self.only_latches(0, [0, 0])
    }
}

impl Tier2Board {
    /// Mount the microcontroller program and bind saved states to it.
    #[cfg(any(feature = "board-exceptions", feature = "identify"))]
    pub(in crate::nes) fn mount_mcu_rom(&mut self, program: &[u8; MCU_ROM_BYTES]) {
        use sha2::{Digest, Sha256};

        let mut hash = Sha256::new();
        hash.update(self.config.payload_sha256);
        hash.update(program);
        self.config.payload_sha256 = hash.finalize().into();
        self.mcu_rom = Some(alloc::boxed::Box::new(*program));
    }

    /// Program image of the cartridge microcontroller, on mapper 355.
    #[must_use]
    pub fn mcu_rom(&self) -> Option<&[u8; MCU_ROM_BYTES]> {
        self.mcu_rom.as_deref()
    }
}
