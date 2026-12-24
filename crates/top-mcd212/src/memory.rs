// SPDX-License-Identifier: MPL-2.0
//! Memory control: when a processor access to DRAM, ROM or nothing ends.
//!
//! # Use of a line
//!
//! The DRAM is shared in display periods of 32 CLK, each with a slot for
//! channel 1, a system slot, a slot for channel 2 and a system slot
//! (`timing`, quirk 5). Official \[1] figure 4-2 gives the order of the
//! work in a line, here from the start of the line as [`beam`](crate::beam)
//! counts it, which is the end of the previous picture part:
//!
//! | Periods | Work | At 1920 CLK | At 1792 CLK |
//! |---|---|---|---|
//! | 1 | refresh, both channels | 0 | 0 |
//! | 0–8, or more in the ICA | control instructions, two per period and channel | 1–8 | 1–4 |
//! | the rest | free run | 9 | 5–8 |
//! | 1 | refresh, both channels | 10 | 9 |
//! | pixels / 8 + 1 | display fetches of an active line | 11–59 | 10–55 |
//!
//! # Behaviour and quirks
//!
//! 1. **Free run.** Outside the slots that a channel uses, a system access
//!    starts at once. Official \[1] §4.2.
//! 2. **Slot.** In a half period whose channel slot is used, the system
//!    access starts 11 CLK into the half, the start of the system slot. One
//!    that comes later waits for the next half: the slot has the length of one
//!    access. The second part is inferred; \[2] accepts it until the end of
//!    the slot ([U-4626]).
//! 3. **Position of the display fetches.** They end with the line. The
//!    figure gives the number of periods and not the clock; one period more
//!    than the picture needs is fetched ahead. Inferred ([U-4620]).
//! 4. **Who fetches.** A channel uses its display slots when its plane is
//!    coded; RGB555 uses both. Runs need fewer fetches than the line has
//!    slots, and the datasheet says that the rest is free run. This crate
//!    keeps the slots used for run-length files too ([U-4626]).
//! 5. **ROM.** The acknowledge comes 11–12 CLK after the strobe, or with
//!    `DD` = 1 after 3–4, 5–6, 7–8 or 9–10 for `DD1`,`DD2` = 00, 01, 10, 11.
//!    Official \[1] table 3-2. Which of the two depends on the phase.
//! 6. **No answer.** With `BE` = 1 an access left without acknowledge for one
//!    whole line ends with a bus error. Official \[1] §3.7.
//!
//! # Known unknowns
//!
//! - [U-4620]: clock of the display fetches.
//! - [U-4626]: late requests and run-length lines.
//!
//! # References
//!
//! - \[1] Motorola, *MCD212 Video Decoder and System Controller*, MCD212/D
//!   rev 0, 1995, §3.6 (table 3-2), §3.7, §4.2 (figures 4-1 and 4-2).
//! - \[2] MAME at commit `6d6de13e5f38`, `src/mame/philips/mcd212.cpp:1148`.
//!
//! [U-4620]: ../../../docs/unknowns/U-4620-cdi-mcd212-fetch-positions.md
//! [U-4626]: ../../../docs/unknowns/U-4626-cdi-mcd212-slot-arbitration.md

use crate::beam::Line;
use crate::coding::Coding;
use crate::program::Plane;
use crate::regs::{CSR1W_BE, CSR1W_DD, CSR1W_DD1, CSR1W_DD2, Channel};
use crate::timing::{ROM_ACK_DEFAULT_CLK, SLOT_PERIOD_CLK, VIDEO_SLOT_CLK};
use crate::{Mcd212, Mcd212State};

/// Normal pixels supplied by one display period.
const PIXELS_PER_PERIOD: u32 = 8;
/// Control instructions one channel fetches in a period.
const INSTRUCTIONS_PER_PERIOD: u32 = 2;
/// Half a display period: one channel slot and one system slot.
const HALF_CLK: u32 = SLOT_PERIOD_CLK / 2;

/// CLK periods until a ROM access is acknowledged, least and most (quirk 5).
#[must_use]
pub const fn rom_ack_clk(csr1w: u16) -> (u32, u32) {
    if csr1w & CSR1W_DD == 0 {
        return ROM_ACK_DEFAULT_CLK;
    }
    match (csr1w & CSR1W_DD1 != 0, csr1w & CSR1W_DD2 != 0) {
        (false, false) => (3, 4),
        (false, true) => (5, 6),
        (true, false) => (7, 8),
        (true, true) => (9, 10),
    }
}

impl Mcd212State {
    /// The plane of `channel` reads coded bytes from DRAM (quirk 4).
    fn fetches_display(&self, channel: Channel) -> bool {
        let [a, b] = self.codings();
        match (channel, b) {
            (_, Coding::Rgb555) => true,
            (Channel::One, _) => a != Coding::Off,
            (Channel::Two, _) => b != Coding::Off,
        }
    }

    /// The coding methods of plane A and plane B. A code the datasheet does
    /// not list shows nothing (U-4624).
    pub(crate) fn codings(&self) -> [Coding; 2] {
        let codes = [
            (Plane::A, (self.image_coding & 0xf) as u8),
            (Plane::B, ((self.image_coding >> 8) & 0xf) as u8),
        ];
        codes.map(|(plane, code)| Coding::from_code(plane, code).unwrap_or(Coding::Off))
    }
}

impl Mcd212 {
    /// CLK periods until a ROM access that starts now is acknowledged.
    #[must_use]
    pub const fn rom_ack_clk(&self) -> (u32, u32) {
        rom_ack_clk(self.state.channel(Channel::One).csrw)
    }

    /// CLK periods after which an access without acknowledge ends with a bus
    /// error, or `None` while the timer is off. The caller then reports it
    /// with [`Self::flag_bus_error`].
    #[must_use]
    pub const fn bus_error_clk(&self) -> Option<u32> {
        if self.state.channel(Channel::One).csrw & CSR1W_BE == 0 {
            None
        } else {
            Some(self.raster().clk_per_line())
        }
    }

    /// CLK periods from now until a system access to DRAM can start.
    #[must_use]
    pub fn dram_wait(&self) -> u32 {
        let clk = self.state.beam.clk();
        let line = self.raster().clk_per_line();
        let mut half = clk - clk % HALF_CLK;
        // A late request looks at the following halves. The free run comes
        // back within a line, so the search is short in practice.
        while self.slot_used(half) {
            let start = half + VIDEO_SLOT_CLK;
            if start >= clk {
                return start - clk;
            }
            half += HALF_CLK;
            if half >= line {
                // The next line starts with a refresh in both channels.
                return half + VIDEO_SLOT_CLK - clk;
            }
        }
        half.saturating_sub(clk)
    }

    /// Whether the channel slot that starts at `half` in this line is used.
    fn slot_used(&self, half: u32) -> bool {
        let period = half / SLOT_PERIOD_CLK;
        let channel = if half % SLOT_PERIOD_CLK == 0 {
            Channel::One
        } else {
            Channel::Two
        };
        let raster = self.raster();
        let display = raster.active_normal_pixels() / PIXELS_PER_PERIOD + 1;
        let first = raster.clk_per_line() / SLOT_PERIOD_CLK - display;
        if period == 0 || period + 1 == first {
            return true;
        }
        let control = self.state.beam.instructions(channel);
        if period <= control.div_ceil(INSTRUCTIONS_PER_PERIOD) {
            return true;
        }
        period >= first
            && matches!(self.line(), Line::Active(_))
            && self.display_enabled()
            && self.state.fetches_display(channel)
    }
}
