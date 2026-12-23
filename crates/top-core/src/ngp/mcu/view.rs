// SPDX-License-Identifier: MPL-2.0
//! Read-only copies of the MCU's state for the debugger's viewers (F-NGP-DBG3).
//!
//! A view copies the scalars as the peripherals hold them at the current cut. Taking one
//! reads nothing through the bus, so it never applies a read strobe, clears a request or
//! advances a deadline. The registers keep the encoding the program wrote. Decoding them
//! into names and fields belongs to the host.

use super::Mcu;

/// The interrupt controller. A source's index is its [`Source`] discriminant.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IrqView {
    /// One bit per source: its request latch is set.
    pub pending: u32,
    /// The level the program wrote, 0..=7. NMI and the watchdog are fixed at 7.
    pub levels: [u8; 24],
    /// `IIMC` (`$7B`).
    pub iimc: u8,
    /// The four micro-DMA start selectors (`DMA0V..DMA3V`), vector offset divided by four.
    pub dma_vectors: [u8; 4],
    /// Input pin levels, one bit per source.
    pub pins: u32,
}

/// An 8-bit timer pair (T0/T1 or T2/T3).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PairView {
    pub mode: u8,
    pub count: [u8; 2],
    pub compare: [u8; 2],
    pub buffer: u8,
    pub suspended: bool,
    /// The flip-flop output.
    pub ff: bool,
}

/// A 16-bit timer (T4 or T5, or T6 or T7 on the second unit).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WideView {
    pub mode: u8,
    pub control: u8,
    pub count: u16,
    pub compare: [u16; 2],
    pub buffer: u16,
    pub capture: [u16; 2],
    pub output: bool,
    pub ff5: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TimersView {
    /// `TRUN` (`$20`).
    pub run: u8,
    /// The prescaler phase.
    pub phase: u16,
    pub pairs: [PairView; 2],
    pub wide: [WideView; 2],
    /// `TFFCR` (`$25`) as the controller holds it.
    pub control: u8,
    /// `TRDC` (`$29`).
    pub trdc: u8,
    /// `T45CR` (`$3A`).
    pub t45cr: u8,
    /// Timer input pin levels.
    pub inputs: u8,
    /// The Z80 interrupt request from the T3 flip-flop is raised.
    pub z80_irq: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AdcView {
    /// `ADMOD` without the live busy and end bits.
    pub mode: u8,
    /// The channel being converted.
    pub channel: u8,
    /// Scheduler ticks until the conversion in progress completes, zero when idle.
    pub remaining: u16,
    /// A scan finished and its end flag is still up.
    pub end: bool,
    /// The 10-bit results of channels 0..=3.
    pub results: [u16; 4],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SerialView {
    /// `SCnCR`.
    pub control: u8,
    /// `SCnMOD`.
    pub mode: u8,
    /// `BRnCR`.
    pub baud: u8,
    /// A byte waits for the transmitter.
    pub queued: bool,
    /// Ticks (or T2 matches) until the transmit request or the end of the stop bit.
    pub remaining: u32,
    /// The stop bit's length once the frame ends.
    pub stop: Option<u32>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct McuView {
    pub irq: IrqView,
    pub timers: TimersView,
    pub adc: AdcView,
    pub serial: [SerialView; 2],
    /// The console's clock gear register (`$80`), bits 2..0.
    pub gear: u8,
    /// `WDMOD` (`$6E`).
    pub wdmod: u8,
    /// The watchdog is counting.
    pub watchdog: bool,
    /// Watchdog states elapsed in the current period.
    pub watchdog_elapsed: u32,
    /// The watchdog period in the same states.
    pub watchdog_period: u32,
    /// The tick where the watchdog runs out if nothing restarts it and no standby stops it.
    pub watchdog_due: Option<u64>,
    /// `ODE` (`$58`).
    pub open_drain: u8,
    /// The clocks are gated by a standby mode.
    pub gated: bool,
}

impl Mcu {
    /// A read-only copy of every peripheral's scalars.
    #[must_use]
    pub fn view(&self) -> McuView {
        McuView {
            irq: self.irq.view(),
            timers: self.timers.view(),
            adc: self.adc.view(),
            serial: [self.serial[0].view(), self.serial[1].view()],
            gear: self.gear,
            wdmod: self.wdmod,
            watchdog: self.watchdog,
            watchdog_elapsed: self.elapsed,
            watchdog_period: self.period(),
            watchdog_due: self
                .watchdog
                .then(|| self.now + u64::from(self.period() - self.elapsed)),
            open_drain: self.ode,
            gated: self.gated,
        }
    }
}
