// SPDX-License-Identifier: MPL-2.0
//! Alice's interrupt sources on the register bus.
//!
//! A colour clock can issue a Copper register write, a hardware request
//! from the beam or Blitter, or both. The machine forwards the write to
//! Paula in the transfer phase and the hardware requests in the interrupt
//! phase (ADR-0057 §4). Paula owns the interrupt latches and priority.
//!
//! # Register map
//!
//! ```text
//! $09C INTREQ  15 SET/CLR   6 BLIT   5 VERTB   4 COPER
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. The first `STREQU` or `STRVBL` after `STRHOR` requests `VERTB`.
//!    `STRLONG` and the other refresh cycles leave that history intact.
//!    Reset starts with the horizontal strobe selected. With fixed totals,
//!    the request is in the first refresh slot for line 0, which is the
//!    last slot of the preceding line in [`crate::beam::Slot`] numbering.
//!    (Official \[1] for line 0, single source \[9] for the strobe edge.)
//! 2. `COPER` is set or cleared by a write to `INTREQ`. A Copper `MOVE`
//!    can write other request bits in the same word. The full value is
//!    forwarded in the slot in which [`crate::copper::CopperState::load`]
//!    produces the write. (Official \[1].)
//! 3. `BLIT` is issued on the completion pulse from [`crate::blit::Blitter::clock`].
//!    A stalled final D write can finish later. See quirk 10 of
//!    [`crate::blit`] for the AGA delay. (Official \[1] for the source,
//!    single source \[9] for the completion clock.)
//!
//! # References
//!
//! - \[1] Commodore-Amiga, *Amiga Hardware Reference Manual*, 3rd ed.,
//!   chapter 2, "The MOVE Instruction", and chapter 7, "Internal
//!   Interrupts" and [Vertical Blanking Interrupt](https://www.amigascene.nl/AmigaDevDocs/Hardware_Manual/Hardware_Manual_guide/node0169.html).
//! - \[9] `WinUAE` at `07491870b61a20a4b6febf977dacbc2bec25437e`,
//!   [`custom.cpp`](https://github.com/tonioni/WinUAE/blob/07491870b61a20a4b6febf977dacbc2bec25437e/custom.cpp),
//!   lines 6856, 7585 and 12212-12232;
//!   [`blitter.cpp`](https://github.com/tonioni/WinUAE/blob/07491870b61a20a4b6febf977dacbc2bec25437e/blitter.cpp),
//!   lines 423-435, 455-464 and 1882-1893.

use crate::regs::Reg;
use top_state::pod_struct;

/// `INTREQ` bit used by Copper programs.
pub const INT_COPER: u16 = 0x0010;
/// `INTREQ` bit raised at the start of vertical blank.
pub const INT_VERTB: u16 = 0x0020;
/// `INTREQ` bit raised by Blitter completion.
pub const INT_BLIT: u16 = 0x0040;

/// Interrupt-related activity of one colour clock.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Requests {
    /// Full set/clear word of a Copper `MOVE` to `INTREQ`.
    pub copper_write: Option<u16>,
    /// Newly asserted hardware sources, in `INTREQ` bit positions.
    pub hardware: u16,
}

/// Line strobe history for detecting the start of vertical blank.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Interrupts {
    /// The last line strobe selected vertical blank. False at reset.
    pub in_blank: bool,
}

pod_struct!(Interrupts {
    1 => in_blank: bool,
});

impl Default for Interrupts {
    fn default() -> Self {
        Self::RESET
    }
}

impl Interrupts {
    /// The state after reset.
    pub const RESET: Self = Self { in_blank: false };

    /// Collects the interrupt-related effects of one colour clock.
    ///
    /// Pass the granted [`crate::beam::refresh_register`] strobe, the
    /// actual register write from the Copper, and the Blitter's completion
    /// pulse. Forward an `INTREQ` write once, before the hardware requests.
    pub fn clock(
        &mut self,
        refresh: Option<Reg>,
        copper_write: Option<(Reg, u16)>,
        blitter_finished: bool,
    ) -> Requests {
        let vertical_blank = match refresh {
            Some(Reg::STREQU | Reg::STRVBL) => !core::mem::replace(&mut self.in_blank, true),
            Some(Reg::STRHOR) => {
                self.in_blank = false;
                false
            }
            _ => false,
        };
        let vertical = if vertical_blank { INT_VERTB } else { 0 };
        let blitter = if blitter_finished { INT_BLIT } else { 0 };
        Requests {
            copper_write: match copper_write {
                Some((Reg::INTREQ, value)) => Some(value),
                _ => None,
            },
            hardware: vertical | blitter,
        }
    }
}

#[cfg(test)]
mod tests;
