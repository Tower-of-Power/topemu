// SPDX-License-Identifier: MPL-2.0
//! Clocks that run free between two events.
//!
//! The raster, the render timer, the real-time clock and the on-chip modules
//! of the SH-4 change at every clock, but between two events only a program
//! that looks at them can tell. So they stay behind while the processor works
//! in main RAM and texture memory, and [`HollyBoard::part_cpu_free`] brings
//! them to the present before the first access of a part that reaches anything
//! else. The result is bit-identical to bringing them up before every part, as
//! long as the scheduler runs each event at its tick and asks for the next one
//! after every part that reports [`FreePart::touched`].
//!
//! ## Accesses that do not touch
//!
//! Firmware and games wait in loops that read a device and change nothing.
//! Three such reads, of up to one word, leave [`FreePart::touched`] false. Everything
//! that is not in this list touches, and so does every write to a device.
//!
//! 1. **Boot window in read-array mode.** While
//!    [`BoardEndpoints::boot_reads_array`] holds, the window is memory: no clock
//!    changes what it gives, and a read changes nothing. A read on the bus also
//!    needs the G1 bus free, because the ROM is closed while the drive's DMA
//!    runs and a read then raises an error. An access that a cache covers does
//!    not go out on the bus, so neither condition counts for it.
//! 2. **`SPG_STATUS`.** The register is the raster position compared with other
//!    registers, and reading it changes nothing. So the raster alone comes up to
//!    the present. That is invisible as long as it stays before
//!    `Spg::clocks_to_event`: no interrupt is raised before that point, so no
//!    line changes, and what is left to the point falls by the clocks that the
//!    scheduler's count rises, so the point keeps its tick. A scheduler that
//!    runs the raster event at its tick is always before it. When the raster
//!    would reach the point, the read counts as a device access.
//! 3. **`SB_ISTNRM`.** Its bits change only when an interrupt is raised or an
//!    external line moves. The raster and the render do that at a point of their
//!    own, the endpoints at [`BoardEndpoints::next_event_at`] or in an access.
//!    So nothing has to come up to the present, and the read counts as a device
//!    access when one of these points is not ahead.
//!
//! The registers of items 2 and 3 are the ones that [`top_holly::poll`] names.

use top_holly::bus_dma::Channel;
use top_holly::core_regs::{FB_R_CTRL, FbRCtrl};
use top_holly::poll;
use top_holly::sb::Interrupts;
use top_sh7750::chip::{BURST, External, Owed};
use top_sh7750::cpu::Event;

use super::{HollyBoard, HollyBus, TA_DMA_CHANNEL, boot_content};
use crate::endpoints::BoardEndpoints;
use crate::map::{Target, decode};
use crate::profile::{BoardClocks, BoardProfile};

/// How far the free clocks have come. A scheduler keeps the counts, which are
/// part of its state, and lends them to the board.
#[derive(Debug)]
pub struct FreeClocks<'a> {
    /// Tick of the last pixel clock that the raster got.
    pub raster: &'a mut u64,
    /// Bus clocks that the render timer got.
    pub render: &'a mut u64,
    /// Crystal cycles that the real-time clock got.
    pub crystal: &'a mut u64,
    /// Core, bus and module clocks that the on-chip modules got.
    pub on_chip: &'a mut [u64; 3],
}

impl FreeClocks<'_> {
    fn owed_at(&mut self, now: u64, clocks: &BoardClocks) -> Owed {
        let periods = [clocks.core_ticks, clocks.bus_ticks, clocks.module_ticks];
        let mut owed = [0; 3];
        for ((given, owed), period) in self.on_chip.iter_mut().zip(&mut owed).zip(periods) {
            let all = now / period;
            *owed = saturated(all.saturating_sub(*given));
            *given = all;
        }
        let [core, bus, peripheral] = owed;
        Owed {
            core,
            bus,
            peripheral,
        }
    }
}

/// What one part of the SH-4 did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FreePart {
    /// The end of the step, or `None` when it goes on with another part.
    pub event: Option<Event>,
    /// The part reached a device or an on-chip register, or ended in something
    /// other than a plain instruction. Requests, DMA and the next event may
    /// have changed. After any other part they have not, and the module header
    /// lists the device reads that count as such.
    pub touched: bool,
}

impl HollyBoard {
    /// Moves the time without bringing anything up to it.
    pub const fn move_to(&mut self, now: u64) {
        self.bus.now = now;
    }

    /// Brings the free clocks and the endpoints up to the present, and the
    /// lines with them. The on-chip modules keep what they are owed, also in a
    /// saved state: save the counts with the board.
    pub fn settle_free<E: BoardEndpoints>(&mut self, endpoints: &mut E, mut free: FreeClocks<'_>) {
        self.bus.settle_free(&mut free, endpoints);
        self.sync_lines(endpoints);
    }

    /// Executes one SH-4 part like [`Self::part_cpu_with_owed`] at the time of
    /// [`Self::move_to`], and settles `free` only when the part needs it.
    ///
    /// Any of the free clocks can be behind after the part, touched or not. So
    /// the scheduler computes the raster, render and on-chip events from its
    /// own [`FreeClocks`] counts, and not from [`Self::next_event_at`], which
    /// counts a render from the present.
    pub fn part_cpu_free<E: BoardEndpoints>(
        &mut self,
        endpoints: &mut E,
        free: FreeClocks<'_>,
    ) -> FreePart {
        let mut external = FreeExternal::new(&mut self.bus, endpoints, free);
        let event = self.sh4.part(&mut external);
        external.touched |= !matches!(event, None | Some(Event::Executed | Event::ExecutedPair));
        let touched = external.finish();
        if touched {
            self.sync_lines(endpoints);
        }
        FreePart { event, touched }
    }
}

impl HollyBus {
    fn pixel_ticks(&self) -> u64 {
        let undivided = FbRCtrl(self.core.read(FB_R_CTRL)).vclk_undivided();
        self.profile.clocks.pixel_ticks(undivided)
    }

    fn settle_free<E: BoardEndpoints>(&mut self, free: &mut FreeClocks<'_>, endpoints: &mut E) {
        let now = self.now;
        endpoints.step_to(now);
        self.raise(Interrupts::default(), endpoints);

        let cycles = self.profile.clocks.crystal_cycles(now);
        if cycles > *free.crystal {
            self.rtc.run(cycles - *free.crystal);
            *free.crystal = cycles;
        }

        let pixels = self.take_pixels(free);
        if pixels > 0 {
            self.with_irq(endpoints, |bus, irq| {
                bus.spg.advance(&bus.core, irq, pixels);
            });
        }

        let render = now / self.profile.clocks.bus_ticks;
        if render > *free.render {
            let passed = render - *free.render;
            *free.render = render;
            // Without a render in progress the time has no effect.
            if self.render.next_event().is_some() {
                self.with_irq(endpoints, |bus, irq| {
                    bus.render.advance(saturated(passed), irq);
                });
            }
        }
    }

    /// Takes the pixel clocks that the raster is owed out of `free`.
    fn take_pixels(&self, free: &mut FreeClocks<'_>) -> u32 {
        let pixel = self.pixel_ticks();
        let pixels = self.now.saturating_sub(*free.raster) / pixel;
        *free.raster += pixels * pixel;
        saturated(pixels)
    }

    /// Whether no interrupt can have been raised since the clocks in `free`.
    fn before_event<E: BoardEndpoints>(&self, free: &FreeClocks<'_>, endpoints: &E) -> bool {
        let pixels = self.now.saturating_sub(*free.raster) / self.pixel_ticks();
        let render = self.now / self.profile.clocks.bus_ticks;
        let passed = render.saturating_sub(*free.render);
        saturated(pixels) < self.spg.clocks_to_event(&self.core)
            && self
                .render
                .next_event()
                .is_none_or(|left| saturated(passed) < left)
            && endpoints.next_event_at().is_none_or(|at| self.now < at)
    }

    /// Brings the raster alone up to the present. Returns false, with nothing
    /// done, when an interrupt can be due on the way.
    fn settle_raster(&mut self, free: &mut FreeClocks<'_>) -> bool {
        let before = *free.raster;
        let pixels = self.take_pixels(free);
        let advanced = self.spg.advance_before_event(&self.core, pixels);
        if !advanced {
            *free.raster = before;
        }
        advanced
    }
}

/// Clocks between two events. Something happens at every sound sample, so the
/// number is small.
fn saturated(count: u64) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// An access that no clock changes and that changes no clock.
pub(super) const fn plain(address: u32, profile: &BoardProfile) -> bool {
    matches!(
        decode(address, profile),
        Target::MainRam(_) | Target::Texture64(_) | Target::Texture32(_)
    )
}

pub(super) struct FreeExternal<'a, 'c, E: BoardEndpoints> {
    pub(super) bus: &'a mut HollyBus,
    pub(super) endpoints: &'a mut E,
    free: FreeClocks<'c>,
    /// The pixel period before the part reached a device.
    pixel: Option<u64>,
    pub(super) touched: bool,
}

impl<'a, 'c, E: BoardEndpoints> FreeExternal<'a, 'c, E> {
    pub(super) const fn new(
        bus: &'a mut HollyBus,
        endpoints: &'a mut E,
        free: FreeClocks<'c>,
    ) -> Self {
        Self {
            bus,
            endpoints,
            free,
            pixel: None,
            touched: false,
        }
    }

    /// Gives the raster the pixel clock that the accesses left, and returns
    /// whether one of them touched.
    pub(super) fn finish(self) -> bool {
        if let Some(before) = self.pixel {
            let after = self.bus.pixel_ticks();
            if after != before {
                // The new clock starts inside its period, so that the last
                // pixel is less than one ago.
                let now = self.bus.now;
                *self.free.raster = now - now.saturating_sub(*self.free.raster) % after;
            }
        }
        self.touched
    }

    /// An access to `address` begins.
    fn reach(&mut self, address: u32) {
        if !plain(address, &self.bus.profile) {
            self.reach_device();
        }
    }

    /// A device access begins.
    fn reach_device(&mut self) {
        self.touched = true;
        if self.pixel.is_none() {
            self.pixel = Some(self.bus.pixel_ticks());
            self.bus.settle_free(&mut self.free, self.endpoints);
        }
    }

    /// A read of up to one word.
    fn read<const N: usize>(&mut self, address: u32) -> [u8; N] {
        match decode(address, &self.bus.profile) {
            Target::MainRam(_) | Target::Texture64(_) | Target::Texture32(_) => {}
            Target::Boot(at)
                if self.endpoints.boot_reads_array() && !self.bus.bus_dma.busy(Channel::Drive) =>
            {
                return boot_content(at, self.endpoints);
            }
            // After a device access of this part everything is up to date, and
            // the pixel clock can be another one.
            Target::GraphicsCore(at)
                if poll::graphics_core(at)
                    && (self.pixel.is_some() || self.bus.settle_raster(&mut self.free)) => {}
            Target::SystemBus(at)
                if poll::system_bus(at)
                    && (self.pixel.is_some()
                        || self.bus.before_event(&self.free, self.endpoints)) => {}
            _ => self.reach_device(),
        }
        self.bus.read(address, self.endpoints)
    }

    /// A read of up to one word that a cache covers.
    fn read_cached<const N: usize>(&mut self, address: u32) -> [u8; N] {
        match decode(address, &self.bus.profile) {
            Target::Boot(at) => boot_content(at, self.endpoints),
            _ => self.read(address),
        }
    }
}

impl<E: BoardEndpoints> External for FreeExternal<'_, '_, E> {
    fn read8(&mut self, address: u32) -> u8 {
        u8::from_le_bytes(self.read(address))
    }

    fn read16(&mut self, address: u32) -> u16 {
        u16::from_le_bytes(self.read(address))
    }

    fn fetch_cached16(&mut self, address: u32) -> u16 {
        u16::from_le_bytes(self.read_cached(address))
    }

    fn read_cached8(&mut self, address: u32) -> u8 {
        u8::from_le_bytes(self.read_cached(address))
    }

    fn read_cached16(&mut self, address: u32) -> u16 {
        u16::from_le_bytes(self.read_cached(address))
    }

    fn read_cached32(&mut self, address: u32) -> u32 {
        u32::from_le_bytes(self.read_cached(address))
    }

    fn read32(&mut self, address: u32) -> u32 {
        u32::from_le_bytes(self.read(address))
    }

    fn read_burst(&mut self, address: u32) -> [u8; BURST] {
        self.reach(address);
        self.bus.read_burst(address, self.endpoints)
    }

    fn write8(&mut self, address: u32, value: u8) {
        self.reach(address);
        self.bus.write8(address, value, self.endpoints);
    }

    fn write16(&mut self, address: u32, value: u16) {
        self.reach(address);
        self.bus.write16(address, value, self.endpoints);
    }

    fn write32(&mut self, address: u32, value: u32) {
        self.reach(address);
        self.bus.write32(address, value, self.endpoints);
    }

    fn write_burst(&mut self, address: u32, data: &[u8; BURST]) {
        self.reach(address);
        self.bus.write_burst(address, data, self.endpoints);
    }

    fn device_write(&mut self, channel: usize, data: &[u8]) {
        self.touched = true;
        if channel != TA_DMA_CHANNEL {
            return;
        }
        if let Ok(unit) = data.try_into() {
            self.bus.channel_2_unit(unit, self.endpoints);
        }
    }

    fn owed(&mut self) -> Owed {
        self.touched = true;
        self.free.owed_at(self.bus.now, &self.bus.profile.clocks)
    }
}
