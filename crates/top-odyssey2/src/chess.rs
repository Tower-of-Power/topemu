// SPDX-License-Identifier: MPL-2.0
//! # Philips Videopac C7010 Chess Module
//!
//! **Used in:** Philips Videopac G7000, C52 and compatible consoles through
//! the cartridge slot (`o2_chess`, plan ticket `CHESS`, note 12 of the crate
//! header).
//!
//! ## Overview
//!
//! The C7010 houses an independent computer inside a cartridge-shaped shell:
//! a National Semiconductor NSC800 (CMOS, Z80 instruction-set compatible)
//! run at 4.433619 MHz (MAME's CPU clock; whether the real board divides a
//! 4.433619 MHz crystal by 2 is open in U-4197), 8 KiB of module ROM,
//! 2 KiB of static RAM, and two unidirectional 8-bit communication latches
//! linking the console's 8048 `MOVX` bus to the NSC800's I/O space. The
//! console's 2 KiB program ROM uses the standard single-bank mapping
//! (`Board::Standard`).
//!
//! ## Register / latch and memory map
//!
//! ```text
//! Console side (8048):
//!   Program $400-$FFF  2 KiB console ROM, Board::Standard (A10 ignored)
//!   P1 b1              NSC800 /RESET (0 = held in reset, 1 = running)
//!   P1 b0=0, b4=0      enables communication latches
//!   MOVX read  ($A0 mask: address & 0xA0 == 0xA0)  -> to_console latch
//!   MOVX write ($80 mask: address & 0x80 != 0x00, P1 b6=0) -> to_chess latch
//!
//! Module side (NSC800):
//!   MEM $0000-$1FFF    8 KiB module ROM (read-only)
//!   MEM $2000-$DFFF    unmapped ($FF on read assumed, writes ignored)
//!   MEM $E000-$E7FF    2 KiB static RAM, mirrored across $E000-$FFFF
//!   I/O $00-$FF read   to_chess latch (mirrored across every port)
//!   I/O $00-$FF write  to_console latch (mirrored across every port)
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **Reset line.** Console port 1 bit 1 (`p1::BANK1`) drives the NSC800's
//!    active-low `/RESET` line. Clearing bit 1 holds the NSC800 in reset;
//!    setting it lets execution begin at `$0000`. The two latches and the
//!    2 KiB RAM are not cleared by reset (`single-source` \[1], U-4197).
//! 2. **Latch gating.** Both latches require port 1 bits 0 and 4 low
//!    (`p1::BANK0` and `p1::RAM_N`). Console reads match
//!    `address & 0xA0 == 0xA0` and do not overlap external RAM
//!    (`$00-$7F`). Console writes match `address & 0x80 != 0` and are
//!    gated by copy mode (`p1::COPY == 0`) on the console board
//!    (`single-source` \[1]\[2], U-4197).
//! 3. **I/O mirroring.** The NSC800's low port byte is decoded identically
//!    for all 256 I/O addresses: every `IN` reads `to_chess` and every
//!    `OUT` writes `to_console` (`single-source` \[1], U-4197).
//! 4. **RAM mirroring.** The 2 KiB static RAM at `$E000-$E7FF` repeats four
//!    times across `$E000-$FFFF` (`address & 0x07FF`). Writes outside
//!    `$E000-$FFFF` are ignored (`single-source` \[1], U-4197). Unmapped
//!    reads at `$2000-$DFFF` return `$FF` as an open-bus assumption
//!    (MAME leaves that range unmapped without specifying `$FF`; U-4197).
//! 5. **Console ROM.** Because the 2 KiB console ROM has only one bank,
//!    `Board::Standard` ignores port 1 bits 0 and 1 for instruction fetches
//!    while those pins drive the latches and NSC800 reset (`single-source`
//!    \[1]).
//! 6. **Identities.** The console and module ROM digests below come from
//!    MAME's software list (`chess` set) and are `single-source` until
//!    recomputed from owner dumps.
//!
//! ## Known unknowns
//!
//! - U-4197 — C7010 schematic confirmation of clock, memory map, latches and
//!   handshake.
//!
//! ## References
//!
//! 1. MAME at commit `43299ee947b34307404b8c726a19cefd1357d1ad`:
//!    `src/devices/bus/odyssey2/chess.cpp:80-134` (NSC800 clock, ROM/RAM
//!    sizes and maps, port 1 reset and latch decode);
//!    `hash/videopac.xml` (`chess` set: dump lengths and SHA-1 digests).
//!    Read for behaviour; no code was taken.
//! 2. MAME at commit `43299ee947b34307404b8c726a19cefd1357d1ad`:
//!    `src/mame/philips/odyssey2.cpp:373-408` (console `io_read`, `io_write`
//!    copy-mode gate, and `p1_write` passing bits `0x13`).
//! 3. Tower of Power, `docs/unknowns/U-4197-chess-module-bus.md`.

use top_state::{Pod, StateError};

use crate::ports::p1;

/// Bytes of the console-side 8048 program ROM (`vp_c7010.bin`).
pub const CHESS_CONSOLE_ROM_LEN: usize = 0x800;
/// Bytes of the module-side NSC800 program ROM (`z80_c7010.bin`).
pub const CHESS_ROM_LEN: usize = 0x2000;
/// Bytes of static RAM inside the module.
pub const CHESS_RAM_LEN: usize = 0x800;
/// NSC800 T-state clock rate in hertz used from reference \[1]. Whether
/// the real board divides a 4.433619 MHz crystal by 2 is open (U-4197).
pub const CHESS_CLOCK_HZ: u32 = 4_433_619;

/// SHA-1 of the console-side 2 KiB ROM (`vp_c7010.bin`, CRC-32 `77066338`,
/// from reference \[1] `hash/videopac.xml`, `chess` set; not yet confirmed
/// from an owner dump).
pub const CHESS_CONSOLE_ROM_SHA1: &str = "7162359313f66fe759bdd8a34755a5f62f3cadfb";
/// SHA-1 of the module-side 8 KiB ROM (`z80_c7010.bin`, CRC-32 `45080245`,
/// from reference \[1] `hash/videopac.xml`, `chess` set; not yet confirmed
/// from an owner dump).
pub const CHESS_ROM_SHA1: &str = "fff3e6449a0e82e8e4ff45e5830c98fc38a8848e";

/// First NSC800 address mapped to the module's 2 KiB static RAM.
pub const CHESS_RAM_BASE: u16 = 0xe000;
/// Offset mask within the 2 KiB static RAM (mirrored across `$E000-$FFFF`).
pub const CHESS_RAM_MASK: usize = CHESS_RAM_LEN - 1;
/// Console address mask required to read `to_console`.
const READ_MASK: u8 = 0xa0;
/// Console address bit required to write `to_chess`.
const WRITE_BIT: u8 = 0x80;
/// Port 1 bits that must both be low for latch access (`BANK0` and `RAM_N`).
const LATCH_GATE: u8 = p1::BANK0 | p1::RAM_N;

const _: () = assert!(CHESS_RAM_LEN.is_power_of_two());

/// The C7010 module's latches and reset flip-flop state.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
pub struct ChessBoard {
    /// Byte written by the NSC800 for the console to read.
    #[id(1)]
    to_console: u8,
    /// Byte written by the console for the NSC800 to read.
    #[id(2)]
    to_chess: u8,
    /// Whether console port 1 bit 1 currently holds the NSC800 in reset.
    #[id(3)]
    reset_held: bool,
}

impl ChessBoard {
    /// Power-on state: latches cleared and NSC800 released from reset
    /// (console port 1 starts high).
    pub const POWER_ON: Self = Self {
        to_console: 0,
        to_chess: 0,
        reset_held: false,
    };

    /// Last byte written by the NSC800 to the console-bound latch.
    #[must_use]
    pub const fn to_console(&self) -> u8 {
        self.to_console
    }

    /// Last byte written by the console to the module-bound latch.
    #[must_use]
    pub const fn to_chess(&self) -> u8 {
        self.to_chess
    }

    /// Whether the NSC800 `/RESET` line is currently asserted (port 1 bit 1
    /// low).
    #[must_use]
    pub const fn reset_held(&self) -> bool {
        self.reset_held
    }

    /// Updates the NSC800 `/RESET` line from console port 1. Returns
    /// `true` when reset is asserted.
    pub const fn write_p1(&mut self, port1: u8) -> bool {
        self.reset_held = port1 & p1::BANK1 == 0;
        self.reset_held
    }

    /// Console `MOVX` read from the module. Answers only when port 1 bits 0
    /// and 4 are low and address bits 7 and 5 are high (note 2).
    #[must_use]
    pub const fn console_read(&self, port1: u8, address: u8) -> Option<u8> {
        if port1 & LATCH_GATE == 0 && address & READ_MASK == READ_MASK {
            Some(self.to_console)
        } else {
            None
        }
    }

    /// Console `MOVX` write to the module. Stores into `to_chess` only when
    /// port 1 bits 0, 4 and 6 are low and address bit 7 is high (note 2).
    pub const fn console_write(&mut self, port1: u8, address: u8, data: u8) -> bool {
        if port1 & (LATCH_GATE | p1::COPY) == 0 && address & WRITE_BIT != 0 {
            self.to_chess = data;
            true
        } else {
            false
        }
    }

    /// NSC800 `IN` read from any I/O port (note 3).
    #[must_use]
    pub const fn io_read(&self) -> u8 {
        self.to_chess
    }

    /// NSC800 `OUT` write to any I/O port (note 3).
    pub const fn io_write(&mut self, data: u8) {
        self.to_console = data;
    }

    /// NSC800 memory read: 8 KiB ROM at `$0000-$1FFF`, 2 KiB RAM mirrored
    /// across `$E000-$FFFF`, and `$FF` elsewhere (note 4).
    #[must_use]
    pub fn mem_read(rom: &[u8], ram: &[u8], address: u16) -> u8 {
        if usize::from(address) < CHESS_ROM_LEN {
            rom.get(usize::from(address)).copied().unwrap_or(0xff)
        } else if address >= CHESS_RAM_BASE {
            ram.get(usize::from(address) & CHESS_RAM_MASK)
                .copied()
                .unwrap_or(0xff)
        } else {
            0xff
        }
    }

    /// NSC800 memory write: only the mirrored 2 KiB RAM at `$E000-$FFFF`
    /// is writable (note 4).
    pub fn mem_write(ram: &mut [u8], address: u16, data: u8) -> bool {
        if address >= CHESS_RAM_BASE {
            if let Some(cell) = ram.get_mut(usize::from(address) & CHESS_RAM_MASK) {
                *cell = data;
                return true;
            }
        }
        false
    }

    /// Checks a restored state. Every combination of latch bytes and reset
    /// level is representable.
    ///
    /// # Errors
    /// Reserved for future invariants; currently always returns `Ok(())`.
    pub const fn validate(&self) -> Result<(), StateError> {
        Ok(())
    }
}
