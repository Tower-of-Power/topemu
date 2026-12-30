// SPDX-License-Identifier: MPL-2.0
//! External 16-bit local memory bus and VRAM shift-register transfer interface.
//!
//! The TMS34010 addresses 512 MiB of memory as 32-bit bit addresses
//! (`0x0000_0000..=0xFFFF_FFFF`). External transfers are 16-bit word-aligned
//! (`bit_addr & !0xF`). Pixel accesses are tagged separately with
//! [`AccessKind::Pixel`] so boards can trigger dual-port VRAM shift-register
//! transfers (`DPYCTL.SRT`) strictly on pixel operations and never on
//! instruction fetches or general data accesses.

/// Classification of an external TMS34010 local bus access.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccessKind {
    /// Instruction fetch (direct when cache is disabled, or 4-word subsegment
    /// cache fill when enabled). Never triggers VRAM shift-register transfers.
    Fetch,
    /// Non-pixel data read or write (stack, vectors, `MOVE`, `MOVB`, `MMTM`,
    /// `MMFM`, host port). Never triggers VRAM shift-register transfers.
    Data,
    /// Pixel read or write (`PIXT`, `DRAV`, `LINE`, `FILL`, `PIXBLT`).
    /// Eligible for VRAM shift-register transfers when `DPYCTL.SRT` is set.
    Pixel,
}

/// External local memory bus attached to a [`crate::Tms34010`].
///
/// All addresses passed to this trait are 32-bit bit addresses aligned to a
/// 16-bit word boundary (`bit_addr & 0xF == 0`). On-chip I/O registers in
/// `0xC000_0000..=0xC000_01FF` are intercepted internally by the CPU and do
/// not reach this trait.
pub trait Tms34010Bus {
    /// Read a 16-bit little-endian word from the word-aligned bit address.
    fn read_word(&mut self, bit_addr: u32, kind: AccessKind) -> u16;

    /// Write a 16-bit little-endian word to the word-aligned bit address.
    fn write_word(&mut self, bit_addr: u32, data: u16, kind: AccessKind);

    /// Additional local-memory wait states (in `LOCALCLK` machine states) for
    /// an access at `bit_addr`. Defaults to `0` (2 machine states per word).
    fn wait_states(&self, _bit_addr: u32, _kind: AccessKind) -> u32 {
        0
    }

    /// Dual-port VRAM memory-to-shift-register transfer triggered by a **pixel
    /// read** while `DPYCTL.SRT` (bit 11) is set.
    ///
    /// Returns the 16-bit word observed on the local data bus during the
    /// transfer (typically `0` on Midway boards).
    fn to_shiftreg(&mut self, _bit_addr: u32) -> u16 {
        0
    }

    /// Dual-port VRAM shift-register-to-memory transfer triggered by a **pixel
    /// write** while `DPYCTL.SRT` (bit 11) is set.
    ///
    /// `data` carries the 16-bit value driven on the local data bus.
    #[expect(
        clippy::wrong_self_convention,
        reason = "hardware callback named after VRAM shift-register-to-memory transfer"
    )]
    fn from_shiftreg(&mut self, _bit_addr: u32, _data: u16) {}
}
