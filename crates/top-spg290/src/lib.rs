// SPDX-License-Identifier: MPL-2.0
//! Sunplus SPG290A clocks, video, audio, CD servo/DMA, timers, watchdog, GPIO and interrupt controller.
//!
//! # Used in
//!
//! Mattel `HyperScan` K4386 main board, U7 \[2].
//!
//! # Overview
//!
//! The video PLL derives CPU and bus clocks from 27 MHz. Timers can
//! instead use the 32768 Hz oscillator, also the watchdog source. Advance
//! one [`TICKS_PER_SECOND`] grid unit at a time to expose CPU and bus
//! edges, reset and the encoded interrupt level. This grid is local to
//! the model \[3]. Hardware descriptions are official \[1] unless qualified.
//!
//! # Register / port map
//!
//! Physical word addresses in hex, low addresses within each page.
//! \[1] pp. 35–37, 42–44, 46–50, 54–55, 167–170, 174–175, 178–180, 186–189, 195.
//!
//! ```text
//! 08010000/08030000 PPU and TV timing, see video module
//! 08050000          SPU voices, FIFO and audio DMA, see audio module
//! 08060000          CD servo 8051 bridge, CDDSP and CD DMA, see cd module
//! 08070000/08090000 MIU and buffer control, see video, audio and cd modules
//! 080A0000  00/04 R pending 31:0/39:32   08 RW four group ranks
//!           10..1C RW eight 3-bit ranks per group
//! 0816x000  x=0..5  00 RW enable 31 IRQ enable 27 flag 26 (W1C)
//!           04 RW mode 31:30 capture 27 compare 26 PWM 25
//!           08/0C RW preload/CCP   10 R count (low 16 bits)
//! 08170000  00 RW enable 31   04 RW watchdog period   08 W service
//! 08200000  14..20 RW TFT data/OE/pulls   24/28 RW CSI data:OE/pulls
//!           64/68 R TFT/CSI input          84 RW CSI edges and enables
//! 08210000  00/04 CPU gate/reset and clock   08/0C AHB gate and divider
//!           10 MIU gate   20/30/3C/44 PPU/TV/SPU/CD gates (see video, audio and cd modules)
//!           6C..80 timer gates   84 watchdog gate
//!           B4/B8 video PLL enable/select   BC audio PLL enable/select
//!           E4 source bits 13:8 and divider 7:0   E8 watchdog cause
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. Frequency changes preserve fractional CPU phase. The bus divides
//!    CPU edges. Count fast timer events every N+1 peripheral edges. Stop
//!    on illegal N=0 per p. 186. Timer gates and resets are active low.
//!    Use 67.7376 MHz from p. 35 for the second audio selection despite
//!    the different frequency on p. 47. \[1] pp. 35–37, 42–44, 47, 49–50.
//! 2. Load preload on enable and overflow. Use the field diagram on
//!    p. 188 over the reversed enable/flag prose. Capture on selected
//!    edges, pulse on equality in compare mode and change PWM level at
//!    compare and reload. Six timer flags share source seven. Watchdog
//!    accepts Axxxxxx5, a bad service resets the system. \[1] pp. 169,
//!    186–189, 195.
//! 3. Level requests combine before priority selection. Lower rank
//!    wins. Source n produces vector 63-n. Clearing a device flag does
//!    not clear another source. CSI has separate input and output latches
//!    and rising/falling W1C events. \[1] pp. 167–170, 174–175, 178, 180.
//!
//! # Known unknowns
//!
//! No range allocated. Q3 \[2] covers straps, PLL lock, IRQ ties, reload
//! phase, zero divisor, watchdog duration and retention. Start at nominal
//! 108 MHz with clocks running and divider one (divide by two). Apply
//! selects immediately. Break rank ties by source number and put sources
//! 32–39 last, outside the four documented rank registers. Assume one
//! source tick per compare pulse, IRQ on capture/compare in those modes,
//! overflow in timer/PWM mode, and zero watchdog period wraps at 2^32.
//! CPU sleep gate release and reset pulse widths are provisional. Only
//! TFT and CSI GPIO banks needed for initial pin tests are exposed.
//!
//! # References
//!
//! 1. Sunplus [SPG290 Register Guide v1.0](https://github.com/ppcasm/score-sdk/blob/c382097edc0888a44f22c3116db9c153142a31cd/documentation/score7/SPG290A_REGISTER_GUIDE_V1.0.pdf),
//!    15 Dec 2005, PDF pages cited above.
//! 2. `docs/research/hyperscan/README.md:36–45,91–127,313–321`.
//! 3. `docs/research/hyperscan/plan.md:85–126`, nominal grid and tie order.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

pub mod audio;
pub mod cd;
pub mod state;
#[cfg(test)]
mod tests;
mod timer;
pub mod video;

pub use state::{
    CD_DSP_RAM_BYTES, CD_STAGED_BYTES, CdRequestState, PPU_FRAME_BYTES, PPU_RAM_BYTES,
    PpuRequestState, Snapshot, SpuRequestState,
};

use audio::{Audio, SPU};
use cd::{CD, Cd};
use timer::{Timer, Watchdog};
use video::{BUFCTL, MIU, PPU, TV, Video, VideoEvent};

pub const TICKS_PER_SECOND: u64 = 127_008_000_000;
pub const IRQ: u32 = 0x080a_0000;
pub const TIMER: u32 = 0x0816_0000;
pub const WATCHDOG: u32 = 0x0817_0000;
pub const GPIO: u32 = 0x0820_0000;
pub const CLOCK: u32 = 0x0821_0000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Reset {
    #[default]
    None,
    Cpu,
    System,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Edges {
    pub cpu: bool,
    pub ahb: bool,
    pub reset: Reset,
    pub video: Option<VideoEvent>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Interrupts {
    pub(crate) external: u64,
    pub(crate) group: u32,
    pub(crate) ranks: [u32; 4],
}

impl Interrupts {
    fn rank(&self, source: u32) -> (u32, u32, u32) {
        let group = source / 8;
        if group == 4 {
            return (4, 0, source);
        }
        let major = (self.group >> (group * 2)) & 3;
        let minor = (self.ranks[group as usize] >> ((source & 7) * 3)) & 7;
        (major, minor, source)
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct Pins {
    pub(crate) tft: [u32; 4],
    pub(crate) tft_input: u32,
    pub(crate) csi: u32,
    pub(crate) pull: u32,
    pub(crate) input: u32,
    pub(crate) edges: u32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Spg290 {
    clocks: [u32; 59],
    cpu_phase: u64,
    pclk_phase: u64,
    slow_phase: u64,
    ahb_count: u32,
    timer_count: u32,
    timers: [Timer; 6],
    watchdog: Watchdog,
    reset: Reset,
    pins: Pins,
    interrupts: Interrupts,
    video: Video,
    audio: Audio,
    cd: Cd,
}

impl Default for Spg290 {
    fn default() -> Self {
        let mut clocks = [0; 59];
        clocks[0] = 7;
        clocks[2] = 1;
        clocks[4] = 7;
        clocks[0x20 / 4] = 3;
        clocks[0x30 / 4] = 3;
        clocks[0x3c / 4] = 3;
        clocks[0x44 / 4] = 3;
        clocks[0x6c / 4..=0x84 / 4].fill(3);
        clocks[0xb4 / 4] = 1;
        clocks[0xb8 / 4] = 7;
        clocks[0xbc / 4] = 3;
        clocks[0xe4 / 4] = 1;
        Self {
            clocks,
            cpu_phase: 0,
            pclk_phase: 0,
            slow_phase: 0,
            ahb_count: 0,
            timer_count: 0,
            timers: [Timer::default(); 6],
            watchdog: Watchdog::default(),
            reset: Reset::None,
            pins: Pins::default(),
            interrupts: Interrupts::default(),
            video: Video::default(),
            audio: Audio::default(),
            cd: Cd::default(),
        }
    }
}

fn edge(phase: &mut u64, rate: u64) -> bool {
    *phase += rate;
    if *phase < TICKS_PER_SECOND {
        return false;
    }
    *phase -= TICKS_PER_SECOND;
    true
}

impl Spg290 {
    /// Combine the 40 external levels with internal timer, video and GPIO requests.
    pub fn set_irqs(&mut self, sources: u64) {
        self.interrupts.external = sources & ((1 << 40) - 1);
    }

    #[must_use]
    pub fn pending(&self) -> u64 {
        let timers = self.timers.iter().any(Timer::irq);
        let pins = self.pins.edges;
        let gpio = pins & (pins >> 16) & 0x0f0f != 0;
        self.interrupts.external
            | self.video.pending()
            | self.audio.pending()
            | (u64::from(self.cd.irq_asserted()) << 3)
            | (u64::from(timers) << 7)
            | (u64::from(gpio) << 35)
    }

    #[must_use]
    pub fn vector(&self) -> u8 {
        let pending = self.pending();
        (0_u8..40)
            .filter(|n| pending & (1_u64 << n) != 0)
            .min_by_key(|&n| self.interrupts.rank(u32::from(n)))
            .map_or(0, |source| 63 - source)
    }

    pub fn set_inputs(&mut self, tft: u32, csi: u32) {
        self.pins.tft_input = tft & 0x000f_ffff;
        self.pins.edges |=
            ((!self.pins.input & csi & 15) << 16) | ((self.pins.input & !csi & 15) << 24);
        self.pins.input = csi & 0x1fff;
    }

    /// Drive one of the six external capture pins.
    pub fn capture(&mut self, channel: usize, level: bool) {
        if let Some(timer) = self.timers.get_mut(channel) {
            timer.capture(level, self.clocks[0x6c / 4 + channel] == 3);
        }
    }

    #[must_use]
    pub fn output(&self, channel: usize) -> Option<bool> {
        self.timers.get(channel).map(Timer::output)
    }

    #[must_use]
    pub fn memory_enabled(&self) -> bool {
        self.clocks[4] == 7
    }

    /// Fractional phase accumulator for the 27 MHz reference clock
    /// (`0..TICKS_PER_SECOND`).
    #[must_use]
    pub const fn pclk_phase(&self) -> u64 {
        self.pclk_phase
    }

    /// Current mechanical drive status latched by the CD servo bridge.
    #[must_use]
    pub const fn cd_drive_status(&self) -> cd::DriveStatus {
        self.cd.drive_status()
    }

    #[must_use]
    pub fn cpu_hz(&self) -> u64 {
        let select = self.clocks[1];
        let source = match select {
            0..=5 if self.clocks[0xb4 / 4] != 0 => match self.clocks[0xb8 / 4] {
                3 => 81_000_000,
                4 => 87_750_000,
                5 => 97_500_000,
                6 => 101_250_000,
                n @ 7..=15 => 108_000_000 + u64::from(n - 7) * 6_750_000,
                _ => 0,
            },
            6..=11 if self.clocks[0xbc / 4] & 1 != 0 => {
                if self.clocks[0xbc / 4] & 2 == 0 {
                    73_728_000
                } else {
                    67_737_600
                }
            }
            _ => 0,
        };
        source / [1, 2, 3, 4, 6, 8][select as usize % 6]
    }

    /// Advance by at most `limit` grid ticks, stopping at the first oscillator
    /// edge or reset. Return the number consumed along with the edge signals.
    /// No device can change in the skipped interval. The 27 MHz oscillator
    /// bounds all three products to at most 4703 ticks of phase.
    pub fn advance(&mut self, limit: u64) -> (u64, Edges) {
        if limit == 0 {
            return (0, Edges::default());
        }
        let rate = if self.clocks[0] & 15 == 7 {
            self.cpu_hz()
        } else {
            0
        };
        let mut count = limit
            .min((TICKS_PER_SECOND - self.pclk_phase).div_ceil(27_000_000))
            .min((TICKS_PER_SECOND - self.slow_phase).div_ceil(32_768));
        if self.reset != Reset::None || (self.clocks[0] & 0x0e != 6 && self.pending() != 0) {
            count = 1;
        } else if rate != 0 {
            count = count.min((TICKS_PER_SECOND - self.cpu_phase).div_ceil(rate));
        }
        self.cpu_phase += rate * (count - 1);
        self.pclk_phase += 27_000_000 * (count - 1);
        self.slow_phase += 32_768 * (count - 1);
        (count, self.tick())
    }

    /// Advance the common grid, with independent fractional oscillator phases.
    pub fn tick(&mut self) -> Edges {
        let slow = edge(&mut self.slow_phase, 32_768);
        let fast = edge(&mut self.pclk_phase, 27_000_000);
        if slow || fast {
            self.peripherals(slow, fast);
        }
        let video = if fast {
            if self.clocks[0x3c / 4] == 3 {
                self.audio.clock_27m();
            }
            if self.clocks[0x44 / 4] == 3 {
                self.cd.clock_27m();
            }
            self.video_clock()
        } else {
            None
        };
        if self.reset != Reset::None {
            let reset = core::mem::take(&mut self.reset);
            if reset == Reset::System {
                let status = self.clocks[0xe8 / 4];
                let external = self.interrupts.external;
                let inputs = (self.pins.tft_input, self.pins.input);
                let capture = self.timers.map(|timer| timer.input());
                let drive = self.cd.drive_status();
                *self = Self::default();
                self.interrupts.external = external;
                (self.pins.tft_input, self.pins.input) = inputs;
                for (timer, level) in self.timers.iter_mut().zip(capture) {
                    timer.capture(level, false);
                }
                self.cd.restore_drive_status(drive);
                self.clocks[0xe8 / 4] = status;
            }
            return Edges {
                reset,
                video: if reset == Reset::Cpu { video } else { None },
                ..Edges::default()
            };
        }
        if self.clocks[0] & 0x0e != 6 && self.pending() != 0 {
            self.clocks[0] = 7;
        }
        let rate = self.cpu_hz();
        let cpu = self.clocks[0] & 15 == 7 && edge(&mut self.cpu_phase, rate);
        let mut ahb = false;
        if cpu && self.clocks[2] != 0 {
            self.ahb_count += 1;
            if self.ahb_count > self.clocks[3] {
                self.ahb_count = 0;
                ahb = true;
            }
        }
        Edges {
            cpu,
            ahb,
            reset: Reset::None,
            video,
        }
    }

    fn peripherals(&mut self, slow: bool, fast: bool) {
        let select = self.clocks[0xe4 / 4];
        let divider = select & 255;
        let mut pulse = false;
        if fast && divider != 0 {
            self.timer_count += 1;
            if self.timer_count > divider {
                pulse = true;
                self.timer_count = 0;
            }
        }
        for (index, timer) in self.timers.iter_mut().enumerate() {
            let selected = if select & (256 << index) == 0 {
                pulse
            } else {
                slow
            };
            if selected && self.clocks[0x6c / 4 + index] == 3 {
                timer.tick();
            }
        }
        if slow && self.clocks[0x84 / 4] == 3 && self.watchdog.expired() {
            self.clocks[0xe8 / 4] |= 2;
            self.reset = Reset::System;
        }
    }
}

impl Spg290 {
    /// Read one aligned register without acknowledgement. Holes have no responder.
    #[must_use]
    pub fn read(&self, address: u32) -> Option<u32> {
        if address & 3 != 0 {
            return None;
        }
        let offset = address & 0xffff;
        Some(match (address & !0xffff, offset) {
            (MIU, 0x54) => self.audio.miu_base(),
            (MIU, 0x58) => self.cd.miu_base(),
            (SPU, _) => return self.audio.read(offset),
            (CD, _) => return self.cd.read(offset),
            (page @ (PPU | TV | MIU | BUFCTL), _) => return self.video.read(page, offset),
            (IRQ, 0) => {
                let [lo, mid, hi, top, ..] = self.pending().to_le_bytes();
                u32::from_le_bytes([lo, mid, hi, top])
            }
            (IRQ, 4) => (self.pending() >> 32) as u32,
            (IRQ, 8) => self.interrupts.group,
            (IRQ, 16..=28) => self.interrupts.ranks[(offset as usize - 16) / 4],
            (TIMER, 0..=0x5010) => {
                return self.timers[(offset >> 12) as usize].read(offset & 0xfff);
            }
            (WATCHDOG, 0 | 4 | 8) => self.watchdog.read(offset),
            (GPIO, 0x14..=0x20) => self.pins.tft[(offset as usize - 0x14) / 4],
            (GPIO, 0x24) => self.pins.csi,
            (GPIO, 0x28) => self.pins.pull,
            (GPIO, 0x64) => self.pins.tft_input,
            (GPIO, 0x68) => self.pins.input,
            (GPIO, 0x84) => self.pins.edges,
            (
                CLOCK,
                0..=16 | 0x20 | 0x30 | 0x3c | 0x44 | 0x6c..=0x84 | 0xb4..=0xbc | 0xe4 | 0xe8,
            ) => self.clocks[offset as usize / 4],
            _ => return None,
        })
    }

    /// Bus-visible aligned register read that applies hardware read-to-clear
    /// side effects (such as `P_CD_IRQSTS`). Use [`Self::read`] for passive
    /// inspection.
    pub fn read_bus(&mut self, address: u32) -> Option<u32> {
        if address & 3 != 0 {
            return None;
        }
        if address & !0xffff == CD {
            return self.cd.read_bus(address & 0xffff);
        }
        self.read(address)
    }

    /// Lane-masked write. Return false for a rejected address or read-only word.
    pub fn write(&mut self, address: u32, data: u32, mask: u32) -> bool {
        let Some(old) = self.read(address) else {
            return false;
        };
        let offset = address & 0xffff;
        let driven = data & mask;
        let value = (old & !mask) | driven;
        match (address & !0xffff, offset) {
            (PPU, _) if self.clocks[0x20 / 4] & 2 == 0 => return false,
            (TV, _) if self.clocks[0x30 / 4] & 2 == 0 => return false,
            (SPU, _) if self.clocks[0x3c / 4] & 2 == 0 => return false,
            (SPU, _) => return self.audio.write(offset, value, driven),
            (CD, _) if self.clocks[0x44 / 4] & 2 == 0 => return false,
            (CD, _) => return self.cd.write(offset, value, driven, mask),
            (MIU, 0x54) => self.audio.set_miu_base(value),
            (MIU, 0x58) => self.cd.set_miu_base(value),
            (BUFCTL, 0x2c | 0x30 | 0x34) if mask == 0 => return true,
            (page @ (PPU | TV | MIU | BUFCTL), _) => {
                return self.video.write(page, offset, value, driven);
            }
            (IRQ, 8) => self.interrupts.group = value & 255,
            (IRQ, 16..=28) => {
                self.interrupts.ranks[(offset as usize - 16) / 4] = value & 0x00ff_ffff;
            }
            (TIMER, _) => {
                let index = (offset >> 12) as usize;
                if self.clocks[0x6c / 4 + index] & 2 == 0 {
                    return false;
                }
                return self.timers[index].write(offset & 0xfff, value, driven);
            }
            (WATCHDOG, _) if self.clocks[0x84 / 4] & 2 != 0 => {
                if self.watchdog.write(offset, value) {
                    self.clocks[0xe8 / 4] |= 1;
                    self.reset = Reset::System;
                }
            }
            (GPIO, 0x14..=0x20) => {
                self.pins.tft[(offset as usize - 0x14) / 4] = value & 0x000f_ffff;
            }
            (GPIO, 0x24) => self.pins.csi = value & 0x1fff_1fff,
            (GPIO, 0x28) => self.pins.pull = value & 0x1fff_1fff,
            (GPIO, 0x84) => self.pins.edges = (old & !driven & 0x0f0f_0000) | (value & 0x0f0f),
            (CLOCK, _) => self.configure(offset, value, driven),
            _ => return false,
        }
        true
    }

    fn configure(&mut self, offset: u32, value: u32, driven: u32) {
        self.clocks[offset as usize / 4] = match offset {
            0 => {
                if driven & 0x40 != 0 {
                    self.reset = Reset::System;
                } else if driven & 0x30 != 0 {
                    self.reset = Reset::Cpu;
                }
                value & 15
            }
            4 | 0xb8 => value & 15,
            8 | 0xb4 => value & 1,
            12 => value & 3,
            16 | 0xbc => value & 7,
            0x20 | 0x30 => {
                if value & 2 == 0 {
                    self.video.reset(offset);
                }
                value & 3
            }
            0x3c => {
                if value & 2 == 0 {
                    self.audio.reset();
                }
                value & 3
            }
            0x44 => {
                if value & 2 == 0 {
                    self.cd.reset();
                }
                value & 3
            }
            0x6c..=0x84 => {
                if value & 2 == 0 {
                    if offset == 0x84 {
                        self.watchdog = Watchdog::default();
                    } else {
                        self.timers[(offset as usize - 0x6c) / 4].reset();
                    }
                }
                value & 3
            }
            0xe4 => value & 0x3fff,
            _ => self.clocks[0xe8 / 4] & !driven,
        };
    }
}
