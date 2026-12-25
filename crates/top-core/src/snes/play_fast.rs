// SPDX-License-Identifier: MPL-2.0
//! Bit-exact Play-mode scheduler fast path for SNES (`SnesAvStage` with the `()`
//! observer, empty `DebugRequest`, no Super Game Boy, and no external latch).
//!
//! Combines six semantics-preserving optimizations:
//! 1. Concrete `DirectVideoSink` scanline run batching (eliminates per-pixel
//!    `dyn DebugObserver` / `FieldWriter::span` dispatch).
//! 2. Lazy PPU catch-up via monomorphized `PpuCore::catch_up_to`, synchronized
//!    strictly through `now + 1` before any `$2100–$213F` access, warm reset
//!    (`now`), or exit (`target_master`).
//! 3. Lazy 12-tick APU slot catch-up via `Apu::catch_up_slots` and lazy audio
//!    interval closing, preserving exact 3-phase tied-edge port visibility
//!    (`apu.tick` -> `master strobe` -> `apu.sample_port`).
//! 4. O(1) multi-clock master skipping across DRAM refresh holds, DMA/HDMA
//!    countdowns, CPU cycle countdowns, startup wait, and dormant `STP`/`WAI`
//!    windows, updating `Io::h_counter` in closed form for `old_h >= 10`. A
//!    light gun latches the counters at one known clock of its line, which ends
//!    a skip like the other events of the line.
//! 5. Lazy catch-up of the NEC DSP, ST018 and Cx4. Each owns its oscillator and
//!    meets the console only at host accesses, so it runs up to the edge of such
//!    an access, to the last edge before a warm reset, and to the exit cut. The
//!    Cx4 also drives `/IRQ`, so it runs before every interrupt sample.
//! 6. Lazy counting of the S-RTC and the RTC-4513 in closed form, up to and
//!    including the edge of each access to their ports and of a warm reset.
//!
//! An MSU-1 bounds the lazy work. Its next 44.1 kHz sample ends every skip and
//! CPU segment, and the S-APU meets it there, because the sample takes the mute
//! state of the S-DSP. A sample or a data byte that the host cannot give ends
//! the run at the same cut as in the reference loop.
//!
//! The performance panel measures this loop, not the reference loop: a field
//! with profiling hooks runs the same code. A stage opens once per batch, never
//! per master clock: the S-PPU and the S-DSP at each catch-up, the S-SMP at each
//! of its cycles, the S-CPU at each segment. The rest is the enclosing
//! `Scheduler` stage: the master events, DMA, the output mixer, the cartridge
//! chips, and the few S-CPU cycles that such an event splits. The work counts
//! are those of the reference loop. Empty hooks erase all of it.

use alloc::vec::Vec;
use core::cmp::Ordering;
use top_cart::snes::Msu1ReadError;
use top_time::{SnesTimebase, Time};
use top_w65c816::{CycleCompletion, CycleKind, Dormant, InterruptLines};

use crate::profile::{Hooks, Stage};

use super::{
    SnesSample,
    audio::AudioClock,
    board::{BusSpeed, CpuStepping},
    chips::{
        cx4::is_host_window as cx4_host_window,
        msu1::{Msu1Scalars, SUBTICKS_PER_IN, SUBTICKS_PER_OUT, mix_stereo},
    },
    dma::Phase,
    fault_probe::{BusAccess, FaultEvent},
    machine::{
        BusBeat, CpuCycle, Machine, offset, refresh_offset, speed, system_bank, wram_offset,
    },
    video::DirectVideoSink,
    witness::BusSource,
};

/// Publish each closed output interval, with the MSU-1 in it.
fn output<'s>(
    pcm: &'s mut Vec<SnesSample>,
    pcm_stereo: &'s mut Vec<[i16; 2]>,
    msu1: &'s mut Option<Msu1Scalars>,
) -> impl FnMut(SnesSample) + 's {
    move |mut sample| {
        if let Some(msu1) = msu1.as_mut() {
            sample.stereo = mix_stereo(sample.stereo, msu1.close_output_interval());
        }
        pcm.push(sample);
        pcm_stereo.push(sample.stereo);
    }
}

/// The next MSU-1 sample.
#[derive(Clone, Copy)]
struct Msu1Sample {
    /// Its instant, in `1/SUBTICKS_PER_OUT` of the audio clock coordinate.
    point: u128,
    /// The first master edge at or after it.
    master: u64,
}

/// MSU-1 media that the host could not give.
struct Msu1Fault {
    cut: Time,
    error: Msu1ReadError,
    /// Whether the reference loop had brought the other chips and the mixer to
    /// the cut. It had not if the sample is older than the cut, because it
    /// reads such a sample first.
    settled: bool,
}

struct PlayBus<'a, 'b, 'w, H> {
    hooks: H,
    grid: SnesTimebase,
    audio: AudioClock,
    pal: bool,
    /// The first master edge that the cartridge clock has not counted.
    clock_master: u64,
    msu1_sample: Option<Msu1Sample>,
    ppu_master: u64,
    ppu_raster: top_sppu::Raster,
    ppu_line_start: u64,
    video: &'a mut DirectVideoSink<'b, 'w>,
    pcm: &'a mut Vec<SnesSample>,
    pcm_stereo: &'a mut Vec<[i16; 2]>,
}

impl<H: Hooks> PlayBus<'_, '_, '_, H> {
    fn catch_up_ppu(&mut self, m: &mut Machine, target_master: u64) {
        if self.ppu_master < target_master {
            let _ppu = self.hooks.scope(Stage::SnesPpu);
            // Every line is a whole number of four-clock groups, so one line
            // start gives the phase of the dots of the whole interval.
            let dots = |edge: u64| (edge - self.ppu_line_start).div_ceil(4);
            self.hooks
                .work(Stage::SnesPpu, dots(target_master) - dots(self.ppu_master));
            m.state.ppu.catch_up_to(
                &mut self.ppu_raster,
                &m.ppu_ram,
                self.pal,
                &mut self.ppu_line_start,
                &mut self.ppu_master,
                target_master,
                self.video,
            );
        }
    }

    fn catch_up_apu_to(&mut self, m: &mut Machine, end_apu: u64) {
        if m.state.apu < end_apu {
            m.apu.catch_up_slots(
                &mut m.state.apu_phase,
                &mut m.state.mixer,
                self.audio,
                m.state.apu,
                end_apu,
                &mut output(self.pcm, self.pcm_stereo, &mut m.state.msu1),
                self.hooks,
            );
            m.state.apu = end_apu;
        }
    }

    fn catch_up_apu_strict_before_master(&mut self, m: &mut Machine, master_edge: u64) -> bool {
        let (r, s) = self.grid.ratio();
        let point = u128::from(master_edge) * u128::from(r);
        let denom = u128::from(s);
        let floor = u64::try_from(point / denom).unwrap_or(u64::MAX);
        let rem = point % denom;
        let strict_end = if rem == 0 { floor } else { floor + 1 };
        self.catch_up_apu_to(m, strict_end);
        rem == 0
    }

    fn catch_up_apu_before_master(&mut self, m: &mut Machine, master_edge: u64) -> Option<u64> {
        let tied = self.catch_up_apu_strict_before_master(m, master_edge);
        if tied {
            let a_tie = m.state.apu;
            m.apu.tick_slot_phase1_only(
                &mut m.state.apu_phase,
                &mut m.state.mixer,
                self.audio,
                a_tie,
                &mut output(self.pcm, self.pcm_stereo, &mut m.state.msu1),
                self.hooks,
            );
            m.state.apu = a_tie + 1;
            Some(a_tie)
        } else {
            None
        }
    }

    /// Count the cartridge clock over every master edge before `end`.
    fn catch_up_clock(&mut self, m: &mut Machine, end: u64) {
        if let Some(chip) = &mut m.state.misc {
            chip.advance(m.board, end - self.clock_master);
        }
        self.clock_master = end;
    }

    /// The instant of `at` on the scale of [`Msu1Sample::point`].
    fn msu1_point(&self, at: Time) -> u128 {
        self.audio.position(at) * u128::from(SUBTICKS_PER_OUT)
    }

    fn next_msu1_sample(&self, m: &Machine) -> Option<Msu1Sample> {
        let edge = m.state.msu1.as_ref()?.sample_edge;
        let point = u128::from(edge) * u128::from(self.audio.width()) * u128::from(SUBTICKS_PER_IN);
        let master = point.div_ceil(self.msu1_point(Time::snes_master(1)));
        Some(Msu1Sample {
            point,
            master: u64::try_from(master).unwrap_or(u64::MAX),
        })
    }

    /// Execute the MSU-1 sample at `sample`. The master edges before it have
    /// run; the APU edges before it run here.
    fn step_msu1_sample(
        &mut self,
        m: &mut Machine,
        sample: Msu1Sample,
    ) -> Result<(), Msu1ReadError> {
        let apu = sample.point.div_ceil(self.msu1_point(Time::snes_apu(1)));
        self.catch_up_apu_to(m, u64::try_from(apu).unwrap_or(u64::MAX));
        let width = self.audio.width();
        let interval = u128::from(width) * u128::from(SUBTICKS_PER_OUT);
        // An interval that ends at the same instant closes first.
        while u128::from(m.state.mixer.index() + 1) * interval <= sample.point {
            let closed = m.state.mixer.close(width);
            output(self.pcm, self.pcm_stereo, &mut m.state.msu1)(closed);
        }
        let start = u128::from(m.state.mixer.index()) * u128::from(SUBTICKS_PER_OUT);
        let muted = m.apu.dsp.muted();
        if let (Some(msu1), Some(device)) = (&mut m.state.msu1, &m.msu1) {
            let edge = u128::from(msu1.sample_edge) * u128::from(SUBTICKS_PER_IN);
            let offset = u16::try_from(edge.saturating_sub(start)).unwrap_or(SUBTICKS_PER_OUT);
            msu1.step_sample_edge(offset, muted, device.source())?;
        }
        Ok(())
    }

    /// Execute every MSU-1 sample before `at`.
    fn catch_up_msu1(&mut self, m: &mut Machine, at: Time) -> Result<(), Msu1Fault> {
        let end = self.msu1_point(at);
        while let Some(sample) = self.msu1_sample.filter(|sample| sample.point < end) {
            if let Err(error) = self.step_msu1_sample(m, sample) {
                // The reference loop finds out at the first edge from here on.
                let edges = [
                    Time::snes_master(sample.master),
                    Time::snes_apu(m.state.apu),
                ];
                let cut = edges.into_iter().fold(at, |first, edge| {
                    if self.grid.compare(edge, first) == Some(Ordering::Less) {
                        edge
                    } else {
                        first
                    }
                });
                return Err(Msu1Fault {
                    cut: self.grid.normalize(cut).unwrap_or(cut),
                    error,
                    settled: self.msu1_point(cut) == sample.point,
                });
            }
            self.msu1_sample = self.next_msu1_sample(m);
        }
        Ok(())
    }

    /// The MSU-1 work due at master edge `now`, in the order of the reference
    /// loop: older samples, the data byte that this edge reads, and a sample at
    /// the very same instant.
    fn sync_msu1(&mut self, m: &mut Machine, now: u64) -> Result<(), Msu1Fault> {
        let at = Time::snes_master(now);
        m.clear_msu1_preflight();
        self.catch_up_msu1(m, at)?;
        if m.will_read_msu1_data(now) {
            m.preflight_msu1_data().map_err(|error| Msu1Fault {
                cut: at,
                error,
                settled: true,
            })?;
        }
        if let Some(sample) = self.msu1_sample.filter(|sample| sample.master == now) {
            if let Err(error) = self.step_msu1_sample(m, sample) {
                m.clear_msu1_preflight();
                return Err(Msu1Fault {
                    cut: at,
                    error,
                    settled: true,
                });
            }
            self.msu1_sample = self.next_msu1_sample(m);
        }
        Ok(())
    }

    /// Bring the chip that answers `address` to master edge `edge`. The ST018
    /// catches itself up inside the host access.
    fn catch_up_chip(&mut self, m: &mut Machine, address: u32, edge: u64) {
        if m.state
            .misc
            .as_ref()
            .is_some_and(|chip| chip.clock_answers(address))
        {
            self.catch_up_clock(m, edge + 1);
            return;
        }
        if m.cart.nec_target(address).is_some() {
            let _chip = self.hooks.scope(Stage::Scheduler);
            m.catch_up_nec(Time::snes_master(edge));
        } else if cx4_host_window(address) {
            let _chip = self.hooks.scope(Stage::Scheduler);
            m.catch_up_cx4(Time::snes_master(edge));
        }
    }
}

impl<H: Hooks> BusAccess for PlayBus<'_, '_, '_, H> {
    const WANTS_METADATA: bool = false;

    fn read(&mut self, m: &mut Machine, beat: BusBeat) -> u8 {
        if system_bank(beat.address) {
            let reg = offset(beat.address);
            if (0x2100..=0x213f).contains(&reg) {
                self.catch_up_ppu(m, beat.at.edge + 1);
            } else if (0x2140..=0x217f).contains(&reg) {
                let tied = self.catch_up_apu_before_master(m, beat.at.edge);
                let value = m.read_from(beat.address, beat.at.edge, beat.source);
                if let Some(a_tie) = tied {
                    m.apu.sample_port(&mut m.state.apu_phase, a_tie);
                }
                return value;
            }
        }
        self.catch_up_chip(m, beat.address, beat.at.edge);
        m.read_from(beat.address, beat.at.edge, beat.source)
    }

    fn write(&mut self, m: &mut Machine, beat: BusBeat, math_finished: bool) {
        if system_bank(beat.address) {
            let reg = offset(beat.address);
            if (0x2100..=0x213f).contains(&reg) {
                self.catch_up_ppu(m, beat.at.edge + 1);
                let _ = m.write_from(
                    beat.address,
                    beat.data,
                    beat.at.edge,
                    math_finished,
                    beat.source,
                );
                if reg == 0x2133 {
                    self.ppu_raster.setini = m.state.raster.setini;
                }
                return;
            }
            if (0x2140..=0x217f).contains(&reg) {
                let tied = self.catch_up_apu_before_master(m, beat.at.edge);
                let _ = m.write_from(
                    beat.address,
                    beat.data,
                    beat.at.edge,
                    math_finished,
                    beat.source,
                );
                if let Some(a_tie) = tied {
                    m.apu.sample_port(&mut m.state.apu_phase, a_tie);
                }
                return;
            }
        }
        self.catch_up_chip(m, beat.address, beat.at.edge);
        let _ = m.write_from(
            beat.address,
            beat.data,
            beat.at.edge,
            math_finished,
            beat.source,
        );
    }

    fn fault(&mut self, _: FaultEvent) {}
}

const CO_PLAIN: u8 = 0;
const CO_SA1: u8 = 1;
const CO_GSU: u8 = 2;
const CO_CX4: u8 = 3;

impl Machine {
    pub(super) fn can_run_play_fast(&self) -> bool {
        self.sgb.is_none() && !self.state.ppu.has_external_latch()
    }

    /// Run the chips with their own oscillator to the last edge before master
    /// edge `edge`, for a warm reset there or a fault found there. Their
    /// memories survive a reset, so the work of the interval must not be lost.
    /// The caller has retired the APU edges before `edge`, and none at the same
    /// instant.
    fn catch_up_chips_before(&mut self, edge: u64) {
        let master = edge.checked_sub(1).map(Time::snes_master);
        let apu = self.state.apu.checked_sub(1).map(Time::snes_apu);
        for at in [master, apu].into_iter().flatten() {
            self.catch_up_nec(at);
            self.catch_up_cx4(at);
        }
        self.catch_up_st018_master(edge);
    }

    /// Whether another board decodes the cartridge bus ahead of the plain ROM.
    fn has_cartridge_overlay(&self) -> bool {
        self.xband.is_some() || self.bsx.is_some() || self.sufami_turbo.is_some()
    }

    /// A CPU read in the upper half of a bank through the Satellaview or the
    /// Sufami Turbo. Neither decodes by the clock. `None` leaves the read to
    /// the full decode, which the XBAND always takes.
    fn read_cartridge_overlay(&mut self, address: u32) -> Option<u8> {
        if offset(address) < 0x8000 {
            return None;
        }
        if let (Some(scalars), Some(bsx)) = (&mut self.state.bsx, &self.bsx) {
            return bsx.read_cart(scalars, &self.cart, address);
        }
        self.sufami_turbo.as_ref()?.peek_cart(&self.cart, address)
    }

    fn next_master_event(&self, now: u64, target_master: u64, pal: bool) -> u64 {
        if now == self.state.line_start || self.state.raster.h < 10 {
            return 0;
        }
        let h = self.state.raster.h;
        let v = self.state.raster.v;
        let mut stop_h = self.state.raster.line_clocks(pal);
        if !pal && self.state.raster.field && v == 240 && h < 1292 {
            stop_h = stop_h.min(1292);
        }
        let r_off = refresh_offset(self.board, self.state.line_start);
        if h < r_off {
            stop_h = stop_h.min(r_off);
        }
        if v == 0 {
            let off = u16::from(self.state.line_start.to_le_bytes()[0] & 7);
            let init_clock = if self.board.cpu() == CpuStepping::SCpuRev1 {
                20 - off
            } else {
                12 + off
            };
            if h < init_clock {
                stop_h = stop_h.min(init_clock);
            }
        }
        if v < self.state.raster.display_end && self.state.dma.hdma_enabled() && h < 1104 {
            stop_h = stop_h.min(1104);
        }
        if let Some(gun_h) = self.state.io.light_gun_clock(&self.state.raster)
            && h < gun_h
        {
            stop_h = stop_h.min(gun_h);
        }
        let mut max_k = u64::from(stop_h.saturating_sub(h + 1));
        max_k = max_k.min(u64::from(
            self.state.io.max_idle_skip(self.state.raster, now),
        ));
        max_k = max_k.min(target_master - now);
        if let Some(reset_at) = self.state.reset
            && reset_at > now
        {
            max_k = max_k.min(reset_at - now);
        }
        max_k
    }

    fn try_skip_master(
        &mut self,
        now: u64,
        target_master: u64,
        pal: bool,
        wai_observed: Option<InterruptLines>,
    ) -> u64 {
        let max_k = self.next_master_event(now, target_master, pal);
        if max_k == 0 {
            return 0;
        }
        let k = if self.state.refresh_remaining > 0 {
            let skip = max_k.min(u64::from(self.state.refresh_remaining));
            self.state.refresh_remaining -= u8::try_from(skip).unwrap_or(0);
            skip
        } else if self.state.dma.phase == Phase::Halt {
            max_k
        } else if self.state.dma.phase != Phase::Idle {
            let skip = max_k.min(u64::from(self.state.dma.idle_clocks()));
            if skip > 0 {
                self.state.dma.advance_idle(u8::try_from(skip).unwrap_or(0));
            }
            skip
        } else if self.state.dma.has_pending_hdma() && self.state.cycle.is_none() {
            0
        } else if let Some(pending) = &mut self.state.cycle {
            let external = pending.pins.valid_address() || pending.pins.is_write();
            let idle = if external && !pending.pins.is_write() && pending.clocks >= 5 {
                pending.clocks - 5
            } else {
                pending.clocks - 1
            };
            let skip = max_k.min(u64::from(idle));
            pending.clocks -= u8::try_from(skip).unwrap_or(0);
            skip
        } else if now < self.state.startup {
            max_k.min(self.state.startup - now)
        } else if self.state.sa1.is_none()
            && self.state.gsu.is_none()
            && self
                .state
                .cx4
                .as_ref()
                .is_none_or(|cx4| cx4.core.is_completely_idle())
        {
            match self.state.cpu.dormant() {
                Dormant::Stopped if !self.state.cpu.reset_pending() => max_k,
                Dormant::WaitingForInterrupt
                    if !self.state.cpu.reset_pending()
                        && wai_observed.is_some_and(|observed| {
                            !observed.nmi && !observed.irq && observed == self.lines()
                        }) =>
                {
                    max_k
                }
                _ => 0,
            }
        } else {
            0
        };
        if k == 0 {
            return 0;
        }
        if let (Some(sa1), Some(iram)) = (&mut self.state.sa1, &mut self.sa1_iram) {
            sa1.tick_batch_play(&mut self.cart, iram, now, now + k, pal);
        }
        if let (Some(gsu), Some(mut chip_bus)) = (&mut self.state.gsu, self.cart.gsu_bus_mut()) {
            gsu.tick_n(&mut chip_bus, k);
        }
        let old_h = self.state.raster.h;
        let delta = u16::try_from(k).unwrap_or(u16::MAX);
        let new_h = old_h + delta;
        self.state.raster.h = new_h;
        self.state.io.advance_h_counter(old_h, new_h);
        self.state.master += k;
        k
    }

    fn run_cpu_segment<H: Hooks>(
        &mut self,
        now: u64,
        target_master: u64,
        pal: bool,
        bus: &mut PlayBus<'_, '_, '_, H>,
    ) -> bool {
        let seg_len = self.next_master_event(now, target_master, pal);
        if seg_len == 0 {
            return false;
        }
        let seg_end = now + seg_len;
        let _cpu = bus.hooks.scope(Stage::SnesCpu);
        match (self.state.sa1.is_some(), self.state.gsu.is_some()) {
            (false, false) if self.state.cx4.is_some() => {
                self.run_cpu_segment_mode::<CO_CX4, H>(now, seg_end, pal, bus)
            }
            (false, false) => self.run_cpu_segment_mode::<CO_PLAIN, H>(now, seg_end, pal, bus),
            (true, false) => self.run_cpu_segment_mode::<CO_SA1, H>(now, seg_end, pal, bus),
            (false, true) => self.run_cpu_segment_mode::<CO_GSU, H>(now, seg_end, pal, bus),
            (true, true) => false,
        }
    }

    #[allow(clippy::too_many_lines)]
    fn run_cpu_segment_mode<const MODE: u8, H: Hooks>(
        &mut self,
        now: u64,
        seg_end: u64,
        pal: bool,
        bus: &mut PlayBus<'_, '_, '_, H>,
    ) -> bool {
        let m0 = now;
        let h0 = self.state.raster.h;
        let mut synced_h = h0;
        let mut t = now;
        let mut co_t = now;
        let overlay = self.has_cartridge_overlay();
        let sync_at = |s: &mut super::machine::Scalars, synced_h: &mut u16, edge: u64| {
            let new_h = h0 + u16::try_from(edge - m0).unwrap_or(0) + 1;
            if new_h != *synced_h {
                s.raster.h = new_h;
                s.io.advance_h_counter(*synced_h, new_h);
                *synced_h = new_h;
            }
            s.master = edge;
        };

        while let Some(mut pending) = self.state.cycle {
            let c = u64::from(pending.clocks);
            if t + c > seg_end {
                break;
            }
            self.state.cycle = None;
            let t_end = t + c - 1;
            let pins = pending.pins;
            let external = pins.valid_address() || pins.is_write();
            let mut had_fallback = false;

            if external && !pins.is_write() && pending.clocks >= 5 {
                let t_strobe = t + (c - 5);
                if let Some(off) = wram_offset(pins.addr) {
                    let byte = self
                        .wram
                        .bytes()
                        .get(off)
                        .copied()
                        .unwrap_or(self.state.mdr);
                    pending.data = byte;
                    self.state.mdr = byte;
                } else {
                    let fast_rom = if MODE == CO_SA1 {
                        self.state
                            .sa1
                            .as_ref()
                            .and_then(|sa1| sa1.host_read_plain_rom(&self.cart, pins.addr))
                    } else if overlay {
                        self.read_cartridge_overlay(pins.addr)
                    } else {
                        self.cart.read_plain_rom(pins.addr, self.state.gsu.as_ref())
                    };
                    if let Some(byte) = fast_rom {
                        pending.data = byte;
                        self.state.mdr = byte;
                    } else if self.msu1.is_some()
                        && system_bank(pins.addr)
                        && offset(pins.addr) == 0x2001
                    {
                        // The host must have the byte before this edge begins.
                        self.state.cycle = Some(pending);
                        break;
                    } else {
                        if MODE == CO_SA1
                            && let (Some(sa1), Some(iram)) =
                                (&mut self.state.sa1, &mut self.sa1_iram)
                        {
                            let _chip = bus.hooks.scope(Stage::Scheduler);
                            sa1.tick_batch_play(&mut self.cart, iram, co_t, t_strobe + 1, pal);
                            co_t = t_strobe + 1;
                        } else if MODE == CO_GSU
                            && let (Some(gsu), Some(mut chip_bus)) =
                                (&mut self.state.gsu, self.cart.gsu_bus_mut())
                        {
                            let _chip = bus.hooks.scope(Stage::Scheduler);
                            gsu.tick_n(&mut chip_bus, t_strobe + 1 - co_t);
                            co_t = t_strobe + 1;
                        }
                        sync_at(&mut self.state, &mut synced_h, t_strobe);
                        pending.data = bus.read(
                            self,
                            BusBeat {
                                at: Time::snes_master(t_strobe),
                                address: pins.addr,
                                data: 0,
                                write: false,
                                dma: false,
                                kind: Some(pins.kind),
                                source: BusSource::Cpu,
                                raster_write: None,
                                dma_channel: None,
                            },
                        );
                        had_fallback = true;
                    }
                }
            }

            let lines = if MODE == CO_SA1 {
                if let (Some(sa1), Some(iram)) = (&mut self.state.sa1, &mut self.sa1_iram) {
                    let _chip = bus.hooks.scope(Stage::Scheduler);
                    sa1.tick_batch_play(&mut self.cart, iram, co_t, t_end + 1, pal);
                }
                co_t = t_end + 1;
                self.lines()
            } else if MODE == CO_GSU {
                if let (Some(gsu), Some(mut chip_bus)) =
                    (&mut self.state.gsu, self.cart.gsu_bus_mut())
                {
                    let _chip = bus.hooks.scope(Stage::Scheduler);
                    gsu.tick_n(&mut chip_bus, t_end - co_t);
                }
                let pre_lines = self.lines();
                if let (Some(gsu), Some(mut chip_bus)) =
                    (&mut self.state.gsu, self.cart.gsu_bus_mut())
                {
                    let _chip = bus.hooks.scope(Stage::Scheduler);
                    gsu.tick_n(&mut chip_bus, 1);
                }
                co_t = t_end + 1;
                pre_lines
            } else {
                if MODE == CO_CX4 {
                    let _chip = bus.hooks.scope(Stage::Scheduler);
                    self.catch_up_cx4(Time::snes_master(t_end));
                }
                self.lines()
            };

            let finished = self.state.math.tick();
            let start_dma = self.state.dma.mask != 0;
            self.state.irq_lock = false;

            if pins.is_write() {
                if let Some(off) = wram_offset(pins.addr) {
                    self.state.mdr = pins.data;
                    let _ = self.wram.set(off, pins.data);
                } else {
                    sync_at(&mut self.state, &mut synced_h, t_end);
                    bus.write(
                        self,
                        BusBeat {
                            at: Time::snes_master(t_end),
                            address: pins.addr,
                            data: pins.data,
                            write: true,
                            dma: false,
                            kind: Some(pins.kind),
                            source: BusSource::Cpu,
                            raster_write: None,
                            dma_channel: None,
                        },
                        finished,
                    );
                    had_fallback = true;
                }
            }

            self.sample_nmi(lines);
            let _ = self.state.cpu.complete_cycle(CycleCompletion {
                data: pending.data,
                lines,
            });
            if self.state.cpu.at_instruction_boundary() && self.state.instruction_active {
                self.state.instruction_active = false;
                self.state.retired = self.state.retired.wrapping_add(1);
            }
            t = t_end + 1;

            if had_fallback && start_dma && self.state.dma.mask != 0 {
                self.state.dma.start(t_end, pending.speed);
                break;
            }
            if had_fallback && self.state.dma.grant_hdma(t_end, pending.speed) {
                break;
            }

            let next_lines = self.lines();
            if let Some(next_pins) = self.state.cpu.propose_cycle(next_lines) {
                self.sample_nmi(next_lines);
                self.state.instruction_active |= next_pins.kind == CycleKind::ValidProgramFetch;
                let bus_speed = u8::from(speed(next_pins, self.state.fastrom));
                if MODE == CO_SA1
                    && (next_pins.valid_address() || next_pins.is_write())
                    && let Some(sa1) = &mut self.state.sa1
                {
                    sa1.host_access(next_pins.addr, bus_speed == u8::from(BusSpeed::Fast));
                }
                self.state.cycle = Some(CpuCycle {
                    pins: next_pins,
                    clocks: bus_speed,
                    speed: bus_speed,
                    data: 0,
                });
            } else {
                break;
            }
            if had_fallback {
                break;
            }
        }

        if t == now {
            return false;
        }
        if MODE == CO_SA1 && co_t < t {
            if let (Some(sa1), Some(iram)) = (&mut self.state.sa1, &mut self.sa1_iram) {
                let _chip = bus.hooks.scope(Stage::Scheduler);
                sa1.tick_batch_play(&mut self.cart, iram, co_t, t, pal);
            }
        } else if MODE == CO_GSU
            && co_t < t
            && let (Some(gsu), Some(mut chip_bus)) = (&mut self.state.gsu, self.cart.gsu_bus_mut())
        {
            let _chip = bus.hooks.scope(Stage::Scheduler);
            gsu.tick_n(&mut chip_bus, t - co_t);
        }
        let final_h = h0 + u16::try_from(t - m0).unwrap_or(0);
        if final_h != synced_h {
            self.state.raster.h = final_h;
            self.state.io.advance_h_counter(synced_h, final_h);
        }
        self.state.master = t;
        true
    }

    #[allow(clippy::too_many_lines)]
    pub(super) fn run_play_fast<H: Hooks>(
        &mut self,
        target: Time,
        video: &mut DirectVideoSink<'_, '_>,
        pcm: &mut Vec<SnesSample>,
        pcm_stereo: &mut Vec<[i16; 2]>,
        hooks: H,
    ) -> Result<Time, (Time, Msu1ReadError)> {
        let grid = self.board.clocks();
        let Some((target_master, target_apu)) = grid.frontiers(target) else {
            return Ok(target);
        };
        let pal = self.board.pal();
        let retired = self.state.retired;
        let mut bus = PlayBus {
            hooks,
            grid,
            audio: AudioClock::new(self.board),
            pal,
            clock_master: self.state.master,
            msu1_sample: None,
            ppu_master: self.state.master,
            ppu_raster: self.state.raster.inner(),
            ppu_line_start: self.state.line_start,
            video,
            pcm,
            pcm_stereo,
        };
        bus.msu1_sample = bus.next_msu1_sample(self);
        let mut fault = None;
        let mut wai_observed: Option<InterruptLines> = None;
        while self.state.master < target_master {
            let now = self.state.master;
            if self.msu1.is_some()
                && let Err(found) = bus.sync_msu1(self, now)
            {
                fault = Some(found);
                break;
            }
            let stop = bus
                .msu1_sample
                .map_or(target_master, |msu1| msu1.master.min(target_master));
            if self.state.reset == Some(now) {
                bus.catch_up_ppu(self, now);
                let tied = bus.catch_up_apu_strict_before_master(self, now);
                self.catch_up_chips_before(now);
                bus.catch_up_clock(self, now + 1);
                let at = Time::snes_master(now);
                bus.audio.publish(
                    &mut self.state.mixer,
                    at,
                    true,
                    &mut output(bus.pcm, bus.pcm_stereo, &mut self.state.msu1),
                );
                self.apu.reset(&mut self.state.apu_phase, self.state.apu);
                bus.audio.change(&mut self.state.mixer, at, [0; 2]);
                let tied_edge = if tied {
                    let a = self.state.apu;
                    let _ = self.apu.tick(&mut self.state.apu_phase, a, None, hooks);
                    self.state.apu = a + 1;
                    Some(a)
                } else {
                    None
                };
                self.reset(now);
                self.state.master += 1;
                if let Some(a) = tied_edge {
                    self.apu.sample_port(&mut self.state.apu_phase, a);
                }
                bus.ppu_master = now + 1;
                bus.ppu_raster = self.state.raster.inner();
                bus.ppu_line_start = self.state.line_start;
                wai_observed = None;
                continue;
            }
            if self.state.refresh_remaining == 0
                && self.state.dma.phase == Phase::Idle
                && !self.state.dma.has_pending_hdma()
                && self.state.dma.mask == 0
                && now >= self.state.startup
                && self.state.cycle.is_some()
                && self.run_cpu_segment(now, stop, pal, &mut bus)
            {
                wai_observed = None;
                continue;
            }
            if self.try_skip_master(now, stop, pal, wai_observed) > 0 {
                continue;
            }
            wai_observed = None;
            let _ = self.tick_sa1(now);
            self.catch_up_cx4(Time::snes_master(now));
            let mut lines = self.lines();
            if let (Some(gsu), Some(mut chip_bus)) = (&mut self.state.gsu, self.cart.gsu_bus_mut())
            {
                gsu.tick(&mut chip_bus);
            }
            {
                let s = &mut self.state;
                if now != s.line_start {
                    s.raster.advance(self.board);
                    if s.raster.h == 0 {
                        s.line_start = now;
                    }
                }
                let _ = s.io.tick_light_gun(&mut s.raster);
                s.io.tick(s.raster, now);
                s.dma
                    .sample_hdma(now, s.line_start, s.raster, self.board.cpu());
                if s.raster.h == refresh_offset(self.board, s.line_start) {
                    s.refresh_remaining = 40;
                }
            }
            if self.state.refresh_remaining != 0 {
                self.state.refresh_remaining -= 1;
                self.state.master += 1;
                continue;
            }
            if self.state.dma.phase == Phase::Idle
                && self.state.cycle.is_none()
                && self.state.dma.grant_hdma(now, u8::from(BusSpeed::Fast))
            {
                self.state.master += 1;
                continue;
            }
            if self.state.dma.phase != Phase::Idle {
                self.tick_dma(now, &mut bus);
                if self.state.dma.phase != Phase::Idle {
                    self.state.master += 1;
                    continue;
                }
                lines = self.lines();
            }
            if let Some(mut pending) = self.state.cycle.take() {
                pending.clocks -= 1;
                let pins = pending.pins;
                let external = pins.valid_address() || pins.is_write();
                if external && !pins.is_write() && pending.clocks == 4 {
                    pending.data = bus.read(
                        self,
                        BusBeat {
                            at: Time::snes_master(now),
                            address: pins.addr,
                            data: 0,
                            write: false,
                            dma: false,
                            kind: Some(pins.kind),
                            source: BusSource::Cpu,
                            raster_write: None,
                            dma_channel: None,
                        },
                    );
                }
                if pending.clocks != 0 {
                    self.state.cycle = Some(pending);
                    self.state.master += 1;
                    continue;
                }
                let finished = self.state.math.tick();
                let start_dma = self.state.dma.mask != 0;
                self.state.irq_lock = false;
                if pins.is_write() {
                    bus.write(
                        self,
                        BusBeat {
                            at: Time::snes_master(now),
                            address: pins.addr,
                            data: pins.data,
                            write: true,
                            dma: false,
                            kind: Some(pins.kind),
                            source: BusSource::Cpu,
                            raster_write: None,
                            dma_channel: None,
                        },
                        finished,
                    );
                }
                self.sample_nmi(lines);
                let _ = self.state.cpu.complete_cycle(CycleCompletion {
                    data: pending.data,
                    lines,
                });
                if self.state.cpu.at_instruction_boundary() && self.state.instruction_active {
                    self.state.instruction_active = false;
                    self.state.retired = self.state.retired.wrapping_add(1);
                }
                if start_dma && self.state.dma.mask != 0 {
                    self.state.dma.start(now, pending.speed);
                    self.state.master += 1;
                    continue;
                }
                if self.state.dma.grant_hdma(now, pending.speed) {
                    self.state.master += 1;
                    continue;
                }
            }
            if now >= self.state.startup {
                let lines = self.lines();
                if let Some(pins) = self.state.cpu.propose_cycle(lines) {
                    self.sample_nmi(lines);
                    self.state.instruction_active |= pins.kind == CycleKind::ValidProgramFetch;
                    let bus_speed = u8::from(speed(pins, self.state.fastrom));
                    if (pins.valid_address() || pins.is_write())
                        && let Some(sa1) = &mut self.state.sa1
                    {
                        sa1.host_access(pins.addr, bus_speed == u8::from(BusSpeed::Fast));
                    }
                    self.state.cycle = Some(CpuCycle {
                        pins,
                        clocks: bus_speed,
                        speed: bus_speed,
                        data: 0,
                    });
                } else {
                    self.end_dormant_irq_lock();
                    if self.state.cpu.dormant() == Dormant::WaitingForInterrupt {
                        wai_observed = Some(lines);
                    }
                }
            }
            self.state.master += 1;
        }
        if fault.is_none() {
            fault = bus.catch_up_msu1(self, target).err();
        }
        let cut = fault.as_ref().map_or(target, |fault| fault.cut);
        let (end_master, end_apu) = grid.frontiers(cut).unwrap_or((target_master, target_apu));
        let settled = fault.as_ref().is_none_or(|fault| fault.settled);
        bus.catch_up_clock(self, end_master);
        bus.catch_up_apu_to(self, end_apu);
        if settled {
            self.catch_up_nec(cut);
            self.catch_up_cx4(cut);
            self.catch_up_st018_master(end_master);
        } else {
            self.catch_up_chips_before(end_master);
        }
        bus.catch_up_ppu(self, end_master);
        bus.video.flush();
        if settled {
            bus.audio.publish(
                &mut self.state.mixer,
                cut,
                false,
                &mut output(bus.pcm, bus.pcm_stereo, &mut self.state.msu1),
            );
        }
        // A segment retires many instructions: count them once.
        hooks.work(Stage::SnesCpu, self.state.retired.wrapping_sub(retired));
        match fault {
            None => Ok(cut),
            Some(fault) => Err((cut, fault.error)),
        }
    }
}
