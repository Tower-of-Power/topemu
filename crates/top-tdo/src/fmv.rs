// SPDX-License-Identifier: MPL-2.0
//! 3DO FMV cartridge, Woody coded video input and video interrupt service.
//!
//! # Overview
//!
//! Woody takes aligned words from MADAM and supplies elementary video
//! halfwords to the CL450 coded input port. This standalone path starts
//! at an enabled transfer. The CL450 reports picture events to Portfolio
//! through the host port. No cartridge is installed on the machine bus.
//!
//! # Register map
//!
//! Transfer inputs \[1–3] and Portfolio status word \[6]:
//!
//! ```text
//! 0330_04D0  RAM to UNCLE   aligned source, byte length minus four
//! 0340_C010/14  FMVCNTL set/clear   22 skip first video halfword
//!                                   21 skip last video halfword
//!                                    7 enable video DMA in
//! CL450 host word 10             R/W   video interrupt status
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. Portfolio sends the payload count to the CL450 before rounding
//!    the DMA range outwards to four-byte boundaries. It selects the
//!    leading and trailing halfwords to omit independently. A zero-byte
//!    write signals a discontinuity and starts no transfer \[1]. The
//!    bridge has a 16-byte video write FIFO \[2]. Confidence:
//!    `official (vendor source)` for the programming sequence and size.
//! 2. Supply bytes in ascending RAM address order. Only payload reaches
//!    the CL450, which applies its own optional byte swap \[4]. The
//!    bridge has no access to the CL450 command queue. Dispatch the
//!    corresponding packet before decoding those bytes (U-3750).
//! 3. Model contract (U-3752). Sample the effective skip bits once per
//!    transfer. Reserve space for all retained halfwords of a word before
//!    accepting it. The next DMA can begin while previous data drains
//!    in order. Each CL450 write is a separate caller-scheduled event.
//! 4. A negative MADAM count means exhaustion (`official`, \[5]). The
//!    caller supplies an effective 32-bit length with the sign extended.
//!    The bridge checks that input without modelling MADAM register masks
//!    or the bus response to a request after exhaustion (U-1037).
//! 5. Portfolio services video interrupts on the peripheral interrupt
//!    line. It reads CL450 host word 10 and releases the chip pin before
//!    clearing that word \[6]. CLIO sees a level on `INT1` bit 2 \[7].
//!    Confidence: `official (vendor source)` for the driver accesses.
//!    The standalone path leaves other sources of that level and Woody's
//!    separate vertical sync status outside the decoder handshake \[6].
//!
//! # Known unknowns
//!
//! - U-1037 — channel-specific MADAM length masks and completion.
//! - U-3743 — DMA request thresholds and control signals.
//! - U-3752 — skip latch lifetime and FIFO occupancy during alignment.
//!
//! # References
//!
//! - \[1] The 3DO Company, Portfolio OS, `trapexit/portfolio_os` at
//!   `bee7b0c8e4287083c73cb5497b658880c9e7af8e`, under `src/drivers/fmv/`:
//!   `FMVVideoDriver.c:405-444,458-504,518-540` (write and completion).
//! - \[2] Same revision, `Woody.h:122-125,139-142,180-184` (control bits
//!   and FIFO sizes), `Woody.c:119-127` (video input enable).
//! - \[3] `crates/top-machine-tdo/src/pbus.rs:280-307` (register addresses).
//! - \[4] `crates/top-cl450/src/lib.rs:53-57` (coded input port, note 4).
//! - \[5] `crates/top-madam/src/lib.rs:211-223,803-819` (DMA stack and handoff).
//! - \[6] Same revision as \[1], `CL450.h:82-86`, `CL450.c:911-934,971-975`,
//!   `FMVVideoDriver.c:549-621,666-668` and `Woody.c:139-157`.
//! - \[7] `crates/top-clio/src/lib.rs:257-268` (peripheral interrupt).

use top_cl450::CodedInput;

/// CL450 host memory index used by Portfolio's video interrupt handler (note 5).
pub const VIDEO_INTERRUPT_STATUS: u16 = 10;

const ENABLE: u32 = 1 << 7;
const SKIP_FIRST: u32 = 1 << 22;
const SKIP_LAST: u32 = 1 << 21;
const HALFWORDS: usize = 16 / 2;
const INVALID_LENGTH_BITS: u32 = (1 << 31) | 3; // Exhausted or not word aligned.

/// Woody video write FIFO and the current RAM-to-UNCLE transfer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VideoInput {
    fifo: [[u8; 2]; HALFWORDS],
    head: usize,
    used: usize,
    remaining: u32,
    skip_first: bool,
    skip_last: bool,
}

impl VideoInput {
    /// Begin a write using the effective `FMVCNTL` and sign-extended MADAM
    /// length register (note 4).
    /// Returns the payload byte count for comparison with `NewPacket`.
    /// Busy, disabled, unaligned, exhausted or empty transfers return
    /// `None` without changing the bridge. These are model diagnostics.
    #[must_use]
    pub fn start(&mut self, control: u32, dma_length: u32) -> Option<u32> {
        if self.active() || control & ENABLE == 0 || dma_length & INVALID_LENGTH_BITS != 0 {
            return None;
        }
        let total = dma_length + 4;
        let padding = (control & (SKIP_FIRST | SKIP_LAST)).count_ones() * 2;
        if total == padding {
            return None;
        }
        self.remaining = total;
        self.skip_first = control & SKIP_FIRST != 0;
        self.skip_last = control & SKIP_LAST != 0;
        Some(total - padding)
    }

    /// True until the last RAM word is accepted, even if the FIFO stalls.
    #[must_use]
    pub const fn active(&self) -> bool {
        self.remaining != 0
    }

    /// Accept one RAM word in address order. If idle or short of FIFO
    /// space, return false without consuming any part of the word.
    #[must_use]
    pub fn push(&mut self, [a, b, c, d]: [u8; 4]) -> bool {
        let first = !self.skip_first;
        let second = self.remaining != 4 || !self.skip_last;
        let needed = usize::from(first) + usize::from(second);
        if !self.active() || needed > HALFWORDS - self.used {
            return false;
        }
        if first {
            self.enqueue([a, b]);
        }
        if second {
            self.enqueue([c, d]);
        }
        self.remaining -= 4;
        self.skip_first = false;
        if self.remaining == 0 {
            self.skip_last = false;
        }
        true
    }

    fn enqueue(&mut self, pair: [u8; 2]) {
        self.fifo[(self.head + self.used) % HALFWORDS] = pair;
        self.used += 1;
    }

    /// Offer one halfword at a CL450 write event. An empty bridge or a
    /// full coded input port leaves both FIFOs unchanged.
    #[must_use]
    pub fn transfer(&mut self, input: &mut CodedInput) -> bool {
        if self.used == 0 || !input.push(self.fifo[self.head]) {
            return false;
        }
        self.fifo[self.head] = [0; 2];
        self.head = (self.head + 1) % HALFWORDS;
        self.used -= 1;
        true
    }
}

#[cfg(test)]
mod tests;
