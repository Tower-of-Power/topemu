// SPDX-License-Identifier: MPL-2.0
//! # Start and end of a render
//!
//! ## Overview
//!
//! A write to `STARTRENDER` starts a render. The program then waits for one of
//! three interrupts: the ISP is done with the last tile, the TSP is done with
//! it, or the last pixel is in the frame buffer. [`RenderControl`] knows
//! whether a render runs and raises the interrupts. It does not draw: the board
//! takes the snapshot at the start, gives it to the renderer and says how long
//! the render takes ([`Duration`]).
//!
//! ## Register map
//!
//! No register of its own. The owner calls [`RenderControl::start`] when a write
//! hits the trigger `STARTRENDER`, and [`RenderControl::reset`] after a write to
//! `SOFTRESET`.
//!
//! ## Behaviour and quirks
//!
//! 1. The interrupts are `SB_ISTNRM` bit 1 for the ISP, bit 2 for the TSP and
//!    bit 0 for the frame buffer. (official \[1] §8.4, table 8-29, confidence
//!    high)
//! 2. A program that starts a render before the interrupt of the TSP must reset
//!    the CORE first. (official \[1] §8.4.2, confidence high) What happens
//!    without the reset is not documented. Such a start does nothing here.
//!    (provisional, U-5228)
//! 3. After the interrupt of the TSP a new render may start, even if the last
//!    pixels of the old one are not stored yet. (official \[1] §8.4.2 by
//!    implication, confidence medium) The missing interrupt then comes at the
//!    start of the new render. (provisional, U-5228)
//! 4. A CORE reset ends the render without interrupts, and no render starts
//!    while the reset is held. (confidence low, U-5228)
//!
//! ## Known unknowns
//!
//! U-5228: how long a render takes, and quirks 2 to 4.
//!
//! ## References
//!
//! 1. Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*,
//!    developer documentation, 2 September 1999: `STARTRENDER` and `SOFTRESET`
//!    in §8.4.2, "Drawing Core-related Interrupts" in table 8-29.

use top_state::Pod;

use crate::core_regs::{CoreRegs, SOFTRESET, SoftReset};
use crate::sb::{Interrupts, normal};

const ISP: usize = 0;
const TSP: usize = 1;
const VIDEO: usize = 2;
/// Interrupt of each end, in the order of the constants above.
const INTERRUPTS: [u32; 3] = [
    normal::RENDER_DONE_ISP,
    normal::RENDER_DONE_TSP,
    normal::RENDER_DONE_VIDEO,
];

/// Clocks from the start of a render to its three ends. The unit is the
/// caller's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Duration {
    /// The ISP is done with the last tile.
    pub isp: u32,
    /// The TSP is done with the last tile.
    pub tsp: u32,
    /// The last pixel is in the frame buffer.
    pub video: u32,
}

/// The render that runs, if any.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct RenderControl {
    /// Clocks to each end. Zero after the end, whatever the size of the last
    /// step, so that the state does not tell how the time was cut.
    #[id(1)]
    left: [u32; 3],
    /// Bit `n` is set until end `n` has raised its interrupt.
    #[id(2)]
    pending: u32,
}

impl RenderControl {
    /// The value before anything has happened.
    const fn blank() -> Self {
        Self {
            left: [0; 3],
            pending: 0,
        }
    }
}

impl Default for RenderControl {
    fn default() -> Self {
        Self::blank()
    }
}

impl RenderControl {
    /// A write to `STARTRENDER`. When it returns true the render has started
    /// and the caller takes the snapshot now.
    pub fn start(&mut self, regs: &CoreRegs, duration: Duration, irq: &mut Interrupts) -> bool {
        if self.busy() || SoftReset(regs.read(SOFTRESET)).pipeline() {
            return false;
        }
        if self.is_pending(VIDEO) {
            irq.raise_normal(INTERRUPTS[VIDEO]);
        }
        self.left = [duration.isp, duration.tsp, duration.video];
        self.pending = 0b111;
        true
    }

    /// A write to `SOFTRESET`, after `regs` has the new value (quirk 4).
    pub fn reset(&mut self, regs: &CoreRegs) {
        if SoftReset(regs.read(SOFTRESET)).pipeline() {
            self.pending = 0;
        }
    }

    /// Whether a new render has to wait or needs a reset (quirk 2).
    #[must_use]
    pub const fn busy(&self) -> bool {
        self.is_pending(ISP) || self.is_pending(TSP)
    }

    /// Clocks to the next interrupt, if there is one.
    #[must_use]
    pub fn next_event(&self) -> Option<u32> {
        (0..3)
            .filter(|&end| self.is_pending(end))
            .map(|end| self.left[end])
            .min()
    }

    /// Lets `clocks` pass and raises the interrupts of that time.
    pub fn advance(&mut self, clocks: u32, irq: &mut Interrupts) {
        for (end, interrupt) in INTERRUPTS.into_iter().enumerate() {
            if !self.is_pending(end) {
                continue;
            }
            if self.left[end] <= clocks {
                self.pending &= !(1 << end);
                self.left[end] = 0;
                irq.raise_normal(interrupt);
            } else {
                self.left[end] -= clocks;
            }
        }
    }

    const fn is_pending(&self, end: usize) -> bool {
        self.pending & (1 << end) != 0
    }
}
