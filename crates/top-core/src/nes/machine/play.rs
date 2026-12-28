// SPDX-License-Identifier: MPL-2.0
//! Proved Play path for whole grants in [`NesMachine::advance_debug`].
//!
//! The edge loop hands us a fresh grant after arbitration. Its pins and
//! timing are fixed until completion. Run the same dots through each CPU
//! phase, including ties, and re-arbitrate every cycle. A DMA claim, an
//! intervening VRC7 step, a host event or an exclusive cut returns control
//! to the edge loop with a real receipt or hold. Exact scheduling, observers,
//! fault probes, line steps, extra sprites and light guns use that loop alone.
//!
//! Within a single raster and PCM interval we can deliver the dot codes as
//! one span and integrate each unchanged DAC level once. Nothing survives
//! the pass except the model's own state. The edge loop closes partial PCM
//! intervals at every cut.

use top_6502::{Direction, Proposal};
use top_apu::ApuStems;
use top_bus::av::{FrameSink, PixelCode, Span};
use top_ppu::PpuRevision;
use top_time::NesTimebase;

use super::{NesMachine, PcmOutput, Vrc7Audio, Ym2413Audio};
use crate::{Exec, Execution};

type Levels = (ApuStems, i16);

pub(super) struct Batch {
    pixels: [PixelCode; NesTimebase::NTSC.dots_per_line() as usize],
    len: usize,
}

impl Batch {
    pub(super) const fn new() -> Self {
        Self {
            pixels: [PixelCode(0); NesTimebase::NTSC.dots_per_line() as usize],
            len: 0,
        }
    }

    pub(super) fn run<X: Exec>(
        &mut self,
        machine: &mut NesMachine,
        exec: &mut Execution<'_, X>,
        mut request: Proposal,
        stop_on_frame_cut: bool,
        mut levels: Levels,
        output: &mut impl FrameSink,
    ) -> Levels {
        let tb = machine.config.profile.timebase();
        let revision = PpuRevision::from_timing(tb.profile());
        let span = Span {
            raster: machine.ppu.state.line,
            start: machine.board.next_ppu_dot_at,
            period: tb.ppu_dot_ticks(),
        };
        // Leave dot 340 to the model. On a short NTSC line its time slot
        // is already dot 0 of the next line. Never predict a rendering change.
        let dot = machine.ppu.state.dot;
        let last = if stop_on_frame_cut && span.raster == tb.vblank_start_line() && dot <= 1 {
            1
        } else {
            tb.dots_per_line() - 1
        };
        let line_limit = span
            .start
            .saturating_add(u64::from(last.saturating_sub(dot)) * span.period);
        let limit = exec
            .stop_at()
            .min(machine.host.next_edge())
            .min(line_limit)
            .min(next_pcm_edge(machine.mixer.at(), tb));

        self.len = 0;
        while machine.board.next_cpu_cycle_at < limit {
            let end = machine.board.next_cpu_cycle_at;
            let vrc7_at = machine
                .vrc7_audio
                .as_ref()
                .map_or(u64::MAX, Vrc7Audio::due_tick);
            let ym2413_at = machine
                .ym2413_audio
                .as_ref()
                .map_or(u64::MAX, Ym2413Audio::due_tick);
            if vrc7_at < end || ym2413_at < end {
                break;
            }
            let sample = end - tb.cpu_ticks() + tb.phi2_edge();
            let effect = end - 1;
            self.dots_through(machine, revision, sample);
            let lines = machine.sample_lines();
            machine
                .cpu
                .sample(request.id, sample, lines)
                .expect("granted CPU sample");

            self.dots_through(machine, revision, effect);
            let (cpu, mut bus) = machine.cpu_bus();
            bus.at = effect;
            cpu.effect_on(request, effect, |proposal| bus.transfer(proposal))
                .expect("granted CPU effect");
            // Only APU register writes can change native DACs at the strobe.
            // Cartridge reads can also drive expansion audio (MMC5 PCM).
            let stems = if matches!(request.direction, Direction::Write(_))
                && (0x4000..=0x4017).contains(&request.pin_address)
            {
                machine.apu.stems()
            } else {
                levels.0
            };
            update_levels(machine, &mut levels, stems, effect, output);

            self.dots_through(machine, revision, end);
            if vrc7_at == end
                && let Some(unit) = &mut machine.vrc7_audio
            {
                unit.step(tb.profile());
                machine.audio.set_sample(unit.held_sample());
            }
            if ym2413_at == end
                && let Some(unit) = &mut machine.ym2413_audio
            {
                unit.step(tb.profile());
                machine.audio.set_sample(unit.held_sample());
            }
            let next = machine.step_cpu_boundary(exec, end, tb, None, Some(request));
            let stems = machine.apu.stems();
            update_levels(machine, &mut levels, stems, end, output);
            let Some(proposal) = next else {
                break;
            };
            request = proposal;
        }
        if self.len != 0 {
            output.span(span, &self.pixels[..self.len]);
        }
        levels
    }

    fn dots_through(&mut self, machine: &mut NesMachine, revision: PpuRevision, through: u64) {
        while machine.board.next_ppu_dot_at <= through {
            if machine.ppu.state.dot == 0 && machine.ppu.state.line == 0 {
                machine.shutter.picture_eye = machine.shutter.live_eye(machine.joy.out_latched);
            }
            machine.cart.tick_ppu_dot();
            let event = machine.ppu.tick_dot_into(
                revision,
                &mut machine.cart,
                machine.board.m2_cycle,
                &mut self.pixels[self.len],
            );
            self.len += 1;
            machine.board.next_ppu_dot_at = machine
                .board
                .next_ppu_dot_at
                .saturating_add(revision.dot_ticks());
            if event.frame_cut {
                machine.board.frame_cut_seq = machine.board.frame_cut_seq.wrapping_add(1);
            }
        }
    }
}

fn update_levels(
    machine: &mut NesMachine,
    held: &mut Levels,
    stems: ApuStems,
    at: u64,
    output: &mut impl FrameSink,
) {
    let next = (stems, machine.expansion_sample());
    if *held != next {
        machine
            .mixer
            .advance(at, machine.config.profile.timing(), &mut PcmOutput(output));
        let level = machine.mixed_audio_level(stems);
        machine.mixer.hold(level);
        *held = next;
    }
}

/// First floor(k * num / den) strictly after `at` on the power-on grid.
/// Each block of `num` ticks contains `den` samples, so only the remainder
/// enters the products even near the terminal horizon.
fn next_pcm_edge(at: u64, tb: NesTimebase) -> u64 {
    let (num, den) = tb.audio_48k_period();
    let phase = at % num;
    let k = ((phase + 1) * den).div_ceil(num);
    at.saturating_add(k * num / den - phase)
}
