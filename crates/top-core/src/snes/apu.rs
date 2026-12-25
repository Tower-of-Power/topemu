// SPDX-License-Identifier: MPL-2.0
//! SNES S-SMP and S-DSP composition, used on the named SNES board rows.
//!
//! S-CPU $2140–$217F mirrors four duplex latches at S-SMP $F4–$F7.
//! S-SMP $F1 clears the inbound pairs and controls the $FFC0–$FFFF overlay.
//!
//! 1. The ceramic resonator provides a DSP ARAM slot every 12 ticks, a
//!    two-slot DSP step every 24 ticks, and one pair per 32 steps [1, 2].
//! 2. Main writes through tick 12 of a port window are visible in that
//!    window. Later writes mature at tick 24. A port read samples at the
//!    midpoint of the last window of its bus cycle, after tied main writes.
//!    Rollover precedes any tied S-SMP clear and main strobe [1, 3].
//! 3. The global scheduler applies each edge in order with lookahead off.
//!    Both CPU and DMA/HDMA B-bus strobes use the same machine I/O decode [1].
//! 4. Warm reset clears the latches and restarts the local phases. ARAM and
//!    the absolute clock and audio grid continue across reset [1–3].
//!
//! Physical port transition hazards and ARAM contention remain provisional
//! (U-1551, U-1558). Slot ordering follows the deterministic ADR contract.
//!
//! [1] `docs/adr/0028-snes-family.md` §§1, 3, 6 (binding contract).
//! [2] `crates/top-sdsp/src/lib.rs` §1 (DSP schedule).
//! [3] `crates/top-spc700/src/lib.rs` §§2–5 (SMP timing and interconnect).

use super::audio::AudioClock;
use crate::profile::{Hooks, Stage};
use top_audio::{SnesMixer, SnesSample};
use top_sdsp::{Dsp, SampleStems};
use top_spc700::{Access, Cycle, DspPort, RamDisable, Smp, SmpState};
use top_state::{MemBlock, MemClass, MemId, pod_struct};
use top_time::Time;

const SLOT_TICKS: u64 = 12;
const WINDOW_TICKS: u64 = 24;
const PORTS: core::ops::RangeInclusive<u16> = 0xf4..=0xf7;

#[derive(Clone, Copy)]
pub(super) struct ApuPhase {
    origin: u64,
    cycle_start: u64,
    sampled_port: Option<u8>,
    stems: SampleStems,
}

pod_struct!(ApuPhase {
    1 => origin: u64, 2 => cycle_start: u64, 3 => sampled_port: Option<u8>,
    4 => stems: SampleStems,
});

pub(super) struct Apu {
    pub(super) smp: Smp<MemBlock>,
    pub(super) dsp: Dsp,
}

impl Apu {
    pub(super) fn new(ipl: [u8; 64]) -> Self {
        let aram = MemBlock::new(
            MemId {
                path: [0; 4],
                key: 3,
            },
            MemClass::Volatile,
            0x1_0000,
        );
        Self {
            smp: Smp::with_aram(ipl, RamDisable::Ignored, aram),
            dsp: Dsp::new(),
        }
    }

    pub(super) fn reset(&mut self, phase: &mut ApuPhase, next_apu: u64) {
        self.smp.reset();
        self.dsp.reset();
        *phase = ApuPhase {
            origin: next_apu,
            cycle_start: next_apu,
            ..ApuPhase::COLD
        };
    }

    pub(super) fn peek(&self, address: u16) -> u8 {
        self.smp
            .peek(address, |register| self.dsp.peek_register(register))
    }

    pub(super) fn main_write(
        &mut self,
        phase: ApuPhase,
        clock: AudioClock,
        master: u64,
        register: u16,
        value: u8,
    ) {
        let position = u128::from(master) * u128::from(clock.master);
        let origin = u128::from(phase.origin) * u128::from(clock.apu);
        let offset = position.saturating_sub(origin) % u128::from(WINDOW_TICKS * clock.apu);
        let late = offset > u128::from(SLOT_TICKS * clock.apu);
        self.smp
            .cpu_port_write(register, value, if late { 2 } else { 0 });
    }

    fn cycle_ticks(&self) -> u64 {
        u64::from(self.smp.next_timing().input_clocks) * SLOT_TICKS
    }

    pub(super) fn pending_pc(&self, phase: ApuPhase, edge: u64) -> Option<u16> {
        let cpu = self.smp.cpu();
        (edge - phase.cycle_start == self.cycle_ticks()
            && cpu.instruction_boundary()
            && cpu.halted().is_none())
        .then(|| cpu.registers().pc)
    }

    pub(super) fn tick<H: Hooks>(
        &mut self,
        phase: &mut ApuPhase,
        edge: u64,
        echo_write: Option<&mut dyn FnMut(u16, u8)>,
        hooks: H,
    ) -> (Option<SampleStems>, Option<Cycle>, bool) {
        let elapsed = edge - phase.origin;
        if elapsed == 0 || elapsed % SLOT_TICKS != 0 {
            return (None, None, false);
        }
        let sample = {
            let _dsp = hooks.scope(Stage::SnesDsp);
            hooks.work(Stage::SnesDsp, 1);
            let aram = self.smp.storage_mut();
            if let Some(record) = echo_write {
                let mut observed = EchoWrites { aram, record };
                self.dsp
                    .tick_aram_slot(&mut observed as &mut dyn top_sdsp::Aram);
            } else {
                self.dsp.tick_aram_slot(aram);
            }
            self.dsp.take_sample()
        };
        if let Some(stems) = sample {
            phase.stems = stems;
        }
        if elapsed % WINDOW_TICKS == 0 {
            self.smp.commit_ports();
        }
        if edge - phase.cycle_start != self.cycle_ticks() {
            return (sample, None, false);
        }
        let (cycle, retired) = {
            let _smp = hooks.scope(Stage::SnesSmp);
            self.smp.clock_timers(self.smp.next_timing());
            let cycle = self
                .smp
                .finish_cycle(&mut DspRegisters(&mut self.dsp), phase.sampled_port.take());
            phase.cycle_start = edge;
            let retired = cycle.is_some() && self.smp.cpu().instruction_boundary();
            if retired {
                hooks.work(Stage::SnesSmp, 1);
            }
            (cycle, retired)
        };
        (sample, cycle, retired)
    }

    pub(super) fn sample_port(&self, phase: &mut ApuPhase, edge: u64) {
        if edge - phase.cycle_start + SLOT_TICKS == self.cycle_ticks()
            && let Some(Access::Read(address)) = self.smp.cpu().request()
            && PORTS.contains(&address)
        {
            phase.sampled_port = Some(self.peek(address));
        }
    }

    #[allow(clippy::too_many_arguments)] // One closed interval of the chip and its outputs.
    pub(super) fn catch_up_slots<H: Hooks>(
        &mut self,
        phase: &mut ApuPhase,
        mixer: &mut SnesMixer,
        audio: AudioClock,
        start_apu: u64,
        end_apu: u64,
        push_pcm: &mut impl FnMut(SnesSample),
        hooks: H,
    ) {
        if start_apu >= end_apu {
            return;
        }
        let rem = (start_apu - phase.origin) % SLOT_TICKS;
        let mut edge = if rem == 0 {
            start_apu
        } else {
            start_apu + (SLOT_TICKS - rem)
        };
        let mut next_smp = phase.cycle_start + self.cycle_ticks();
        let _dsp = hooks.scope(Stage::SnesDsp);
        let (mut slots, mut retired) = (0, 0);
        while edge < end_apu {
            let elapsed = edge - phase.origin;
            if elapsed > 0 {
                slots += 1;
                self.dsp.tick_aram_slot(self.smp.storage_mut());
                if let Some(stems) = self.dsp.take_sample() {
                    phase.stems = stems;
                    let _mixer = hooks.scope(Stage::Scheduler);
                    let at = Time::snes_apu(edge);
                    audio.publish(mixer, at, true, push_pcm);
                    audio.change(mixer, at, stems.output);
                }
                if elapsed % WINDOW_TICKS == 0 {
                    self.smp.commit_ports();
                }
                if edge == next_smp {
                    let _smp = hooks.scope(Stage::SnesSmp);
                    let timing = self.smp.next_timing();
                    self.smp.clock_timers(timing);
                    let cycle = self
                        .smp
                        .finish_cycle(&mut DspRegisters(&mut self.dsp), phase.sampled_port.take());
                    retired += u64::from(cycle.is_some() && self.smp.cpu().instruction_boundary());
                    phase.cycle_start = edge;
                    next_smp = phase.cycle_start + self.cycle_ticks();
                }
            }
            if edge + SLOT_TICKS == next_smp
                && let Some(Access::Read(address)) = self.smp.cpu().request()
                && PORTS.contains(&address)
            {
                phase.sampled_port = Some(self.peek(address));
            }
            edge += SLOT_TICKS;
        }
        hooks.work(Stage::SnesDsp, slots);
        hooks.work(Stage::SnesSmp, retired);
    }

    pub(super) fn tick_slot_phase1_only<H: Hooks>(
        &mut self,
        phase: &mut ApuPhase,
        mixer: &mut SnesMixer,
        audio: AudioClock,
        edge: u64,
        push_pcm: &mut impl FnMut(SnesSample),
        hooks: H,
    ) {
        let (sample, _, _) = self.tick(phase, edge, None, hooks);
        if let Some(stems) = sample {
            let at = Time::snes_apu(edge);
            audio.publish(mixer, at, true, push_pcm);
            audio.change(mixer, at, stems.output);
        }
    }
}

struct EchoWrites<'a> {
    aram: &'a mut top_state::MemBlock,
    record: &'a mut dyn FnMut(u16, u8),
}

impl top_sdsp::Aram for EchoWrites<'_> {
    fn read_byte(&self, address: u16) -> u8 {
        top_sdsp::Aram::read_byte(self.aram, address)
    }

    fn write_byte(&mut self, address: u16, value: u8) {
        top_sdsp::Aram::write_byte(self.aram, address, value);
        (self.record)(address, value);
    }
}

struct DspRegisters<'a>(&'a mut Dsp);

impl DspPort for DspRegisters<'_> {
    fn read_register(&mut self, address: u8) -> u8 {
        self.0.read_register(address)
    }

    fn write_register(&mut self, address: u8, value: u8) {
        self.0.write_register(address, value);
    }

    fn tick(&mut self, aram: &mut [u8]) {
        self.0.tick(aram);
    }
}

impl ApuPhase {
    /// Phase at time zero, before the first S-SMP cycle.
    pub(super) const COLD: Self = Self {
        origin: 0,
        cycle_start: 0,
        // No port read has sampled the S-CPU latch.
        sampled_port: None,
        // The S-DSP has finished no sample.
        stems: SampleStems::SILENT,
    };

    pub(super) const fn at_spc_boundary(self, frontier: u64) -> bool {
        self.cycle_start == frontier.saturating_sub(1) && self.sampled_port.is_none()
    }

    pub(super) const fn stems(self) -> SampleStems {
        self.stems
    }

    #[allow(clippy::large_types_passed_by_value)]
    pub(super) fn valid(self, smp: SmpState, dsp: Dsp, frontier: u64) -> bool {
        if !smp.valid()
            || !dsp.valid()
            || self.origin > self.cycle_start
            || self.cycle_start > frontier
        {
            return false;
        }
        let slots = frontier.saturating_sub(self.origin.saturating_add(1)) / SLOT_TICKS;
        let cycle_ticks = u64::from(smp.next_timing().input_clocks) * SLOT_TICKS;
        let elapsed = frontier - self.cycle_start;
        (self.cycle_start - self.origin) % WINDOW_TICKS == 0
            && elapsed <= cycle_ticks
            && (self.sampled_port.is_none() || elapsed > cycle_ticks - SLOT_TICKS)
            && dsp.at_second_slot() == (slots % 2 == 1)
            && u64::from(dsp.step()) == slots / 2 % 32
    }
}

pub(super) type Mixer = SnesMixer;
