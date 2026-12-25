// SPDX-License-Identifier: MPL-2.0
//! GBA Game Pak wrapper around the shared Seiko S-3511A clock (`top-s3511a`).
//!
//! Composed beside `top-cart` inside `top-core/src/gba/` because
//! `tools/arch_lint.py` forbids `chip -> chip` dependencies. Saved in the
//! optional `GBAK 1` chunk only on RTC-fitted boards.
//!
//! The chip runs on the 16,777,216 Hz GBA master-cycle grid and advances
//! lazily: when a clock pin is touched, at a cut read (`gba_rtc`), and at the
//! scheduled INT deadline. When no INT output is enabled, `next_deadline`
//! returns `None` and ordinary bus beats do no clock work.
//!
//! See `crates/top-cart/src/gba/cart/rtc.rs` for the verified wire command
//! order and hour bit-7 findings, and `docs/unknowns/U-2660-gba-rtc-register-edges.md`
//! for GBA-vs-datasheet divergences (including command `0x6C` force-IRQ).

use core::num::NonZeroU32;

use top_cart::gba::cart::{CartError, RtcSeed};
use top_s3511a::{Options, S3511a, Seed};
use top_state::Pod;
use top_time::{GbaCut, GbaTimebase, civil::ClockAct};

const CLOCK_HZ: NonZeroU32 = match NonZeroU32::new(16_777_216) {
    Some(rate) => rate,
    None => unreachable!(),
};
const CONTROL_WRITABLE: u8 = 0x6a;
const SCK: u8 = 1;
const SIO: u8 = 2;
const CS: u8 = 4;

const GBA_OPTIONS: Options = Options {
    force_irq_on_test_start: true,
};

/// The `GBAK 1` scalar record of an RTC-fitted Game Pak.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
pub struct GbaRtc {
    #[id(1)]
    chip: S3511a,
    /// Last GBA reference edge (in ticks) to which `chip` was advanced.
    #[id(2)]
    last_edge: u64,
    /// Cached `chip.int_low()` for falling-edge detection on active-low INT.
    #[id(3)]
    int_low: bool,
    /// Whether CS is currently driven high (SIO reads low when deselected).
    #[id(4)]
    cs_high: bool,
}

impl GbaRtc {
    /// Seed a running, battery-backed cartridge clock with `POWER` clear.
    ///
    /// # Errors
    /// Rejects invalid calendar fields, non-writable control bits or an
    /// out-of-range subsecond phase.
    pub fn new(seed: RtcSeed) -> Result<Self, CartError> {
        let chip = S3511a::from_seed(
            CLOCK_HZ,
            Seed {
                year: seed.year,
                month: seed.month,
                day: seed.day,
                weekday: seed.weekday,
                hour: seed.hour,
                minute: seed.minute,
                second: seed.second,
                status: seed.control,
                phase: u64::from(seed.subsecond),
            },
        )
        .ok_or(CartError::InvalidRtcSeed)?;
        Ok(Self {
            int_low: chip.int_low(),
            chip,
            last_edge: 0,
            cs_high: false,
        })
    }

    /// Check chip invariants without a cut timestamp.
    #[must_use]
    pub fn valid_state(&self) -> bool {
        self.chip.valid()
            && self.chip.ticks_per_second() == u64::from(CLOCK_HZ.get())
            && self.int_low == self.chip.int_low()
    }

    /// Check chip invariants and deadline consistency at `cut`.
    #[must_use]
    pub fn valid(&self, cut: GbaCut) -> bool {
        self.valid_state()
            && self.last_edge <= cut.edge()
            && self.next_deadline().is_none_or(|due| due >= cut)
    }

    /// Next reference cut at which `chip.int_low()` changes, or `None` when
    /// no enabled interrupt mode can produce another transition.
    #[must_use]
    pub fn next_deadline(&self) -> Option<GbaCut> {
        let cycles = self.chip.next_int_edge()?;
        let edge = self
            .last_edge
            .checked_add(cycles.checked_mul(GbaTimebase::MASTER_CYCLE)?)?;
        (edge < GbaTimebase::HORIZON).then_some(GbaCut::new(edge))
    }

    /// Advance the chip lazily to `at` in whole master cycles. Returns `true`
    /// on a falling edge of the active-low INT output.
    pub fn advance_to(&mut self, at: GbaCut) -> bool {
        let delta = at.edge().saturating_sub(self.last_edge) / GbaTimebase::MASTER_CYCLE;
        if delta == 0 {
            return false;
        }
        let before = self.int_low;
        self.chip.advance(delta);
        self.last_edge = self
            .last_edge
            .saturating_add(delta.saturating_mul(GbaTimebase::MASTER_CYCLE));
        let after = self.chip.int_low();
        self.int_low = after;
        !before && after
    }

    /// Apply new GPIO output pin levels (`SCK=1, SIO=2, CS=4`) at `at`.
    /// Returns `true` if a falling edge on INT or the `0x6C` force-IRQ strobe
    /// asserts Game Pak IRQ.
    pub fn set_pins(&mut self, at: GbaCut, pins: u8) -> bool {
        let mut irq = self.advance_to(at);
        let cs = pins & CS != 0;
        let sck = pins & SCK != 0;
        let sio = pins & SIO != 0;
        self.cs_high = cs;
        let force = self.chip.set_pins_with_options(cs, sck, sio, GBA_OPTIONS);
        let after = self.chip.int_low();
        irq |= force || (!self.int_low && after);
        self.int_low = after;
        irq
    }

    /// Change the calendar at `at`, as requested by the player (ADR-0069 A5).
    /// Control bits, INT register and serial state are preserved; `Set` also
    /// restarts the subsecond phase at `at`.
    pub fn change(&mut self, at: GbaCut, act: ClockAct) {
        let _ = self.advance_to(at);
        match act {
            ClockAct::Set(date) => {
                self.chip.set_date(date);
                self.chip.clear_phase();
                self.last_edge = at.edge();
            }
            ClockAct::Advance(seconds) => {
                self.chip.advance_seconds(seconds);
            }
        }
        self.int_low = self.chip.int_low();
    }

    /// Console reset drops CS; the battery calendar and status survive.
    pub fn deselect(&mut self, at: GbaCut) {
        let _ = self.advance_to(at);
        self.cs_high = false;
        let _ = self
            .chip
            .set_pins_with_options(false, true, false, GBA_OPTIONS);
        self.int_low = self.chip.int_low();
    }

    /// Logic level driven back on GPIO bit 1 (`SIO`). Reads `false` (0) when
    /// CS is low to match the GBA baseline.
    #[must_use]
    pub const fn sio_level(&self) -> bool {
        self.cs_high && !self.chip.sio_low()
    }

    /// Read the running calendar at `at` without mutating saved state.
    #[must_use]
    pub fn now(&self, at: GbaCut) -> RtcSeed {
        let mut copy = self.chip;
        let delta = at.edge().saturating_sub(self.last_edge) / GbaTimebase::MASTER_CYCLE;
        if delta > 0 {
            copy.advance(delta);
        }
        let seed = copy.seed();
        RtcSeed {
            year: seed.year,
            month: seed.month,
            day: seed.day,
            weekday: seed.weekday,
            hour: seed.hour,
            minute: seed.minute,
            second: seed.second,
            control: seed.status & CONTROL_WRITABLE,
            subsecond: u32::try_from(seed.phase).unwrap_or(0),
        }
    }
}
