// SPDX-License-Identifier: MPL-2.0
//! Exclusive-cut slot calendar. ADR-0038 defines the strobe and arbitration ties.

use top_6502::{Cpu, Direction, Lines, Proposal, Registers, Sally, Timing};
use top_bus::av::{FrameSink, PcmBatch};
use top_state::{Pod, Stateful};
use top_time::A7800Timebase as Clock;

use super::{
    BusMaster, Machine, Stop,
    audio::RATE,
    decode::{Control, Decode},
    ports::{HOST_SLOTS, InputEdge},
    video::{self, FrameBoundary, FrameEnd},
};

#[derive(Clone, Copy, Default, Pod)]
pub(super) struct CpuSlot {
    #[id(1)]
    pub(super) grant: u64,
    #[id(2)]
    pub(super) end: u64,
    #[id(3)]
    pub(super) control: Control,
    #[id(4)]
    pub(super) decode: Decode,
    #[id(5)]
    pub(super) captured: Option<u8>,
}

impl CpuSlot {
    pub(super) const fn effect(self) -> u64 {
        self.end - Clock::MASTER_PERIOD
    }

    pub(super) const fn midpoint(self) -> u64 {
        self.grant + (self.end - self.grant) / 2
    }

    pub(super) const fn timing(self) -> Timing {
        Timing::timed(self.effect(), self.effect(), self.end)
    }
}

#[derive(Clone, Copy, Default, Pod)]
pub(super) struct BoardState {
    #[id(1)]
    pub(super) slot: Option<CpuSlot>,
    #[id(2)]
    pub(super) boundary: Option<FrameBoundary>,
    #[id(3)]
    pub(super) tia_selected: bool,
    #[id(4)]
    pub(super) inputs: [Option<InputEdge>; HOST_SLOTS],
}

pub(super) struct Strobe {
    pub(super) at: u64,
    pub(super) proposal: Proposal,
    pub(super) data: u8,
    pub(super) target: super::decode::Target,
}

impl Machine {
    pub(super) fn next_frame(&self, from: u64) -> u64 {
        let field = self.parameters.timebase.maria_field();
        (from - from % field).saturating_add(field)
    }

    fn normal_boundary(&mut self, at: u64) {
        if at != 0
            && at % self.parameters.timebase.maria_field() == 0
            && self.board.boundary.is_none_or(|b| b.end < at)
        {
            self.board.end_frame(at, FrameEnd::MariaField);
            self.board.tia_selected = self.bus.control.tia_video();
        }
    }

    pub(super) fn advance(
        &mut self,
        from: u64,
        target: u64,
        mut output: Option<&mut dyn FrameSink>,
        mut trace: Option<&mut dyn FnMut(Strobe)>,
    ) -> Result<(), (u64, Stop)> {
        let hz = self.parameters.timebase.ticks_per_second();
        let mut line_ram = [[0; top_maria::LINE_CELLS]; 2];
        for (row, saved) in line_ram
            .iter_mut()
            .zip(self.line_ram.bytes().chunks_exact(top_maria::LINE_CELLS))
        {
            row.copy_from_slice(saved);
        }
        let mut cursor = from;
        let mut tia =
            from.saturating_add((Clock::TIA_COLOUR - from % Clock::TIA_COLOUR) % Clock::TIA_COLOUR);
        while cursor < target {
            if self.bus.control.fallback() {
                self.integrate_audio(cursor);
                return Err((cursor, Stop::Atari2600Mode));
            }
            if self.bus.control.tia_video() && output.is_some() {
                self.integrate_audio(cursor);
                self.normal_boundary(cursor);
                return Err((cursor, Stop::TiaVideo));
            }
            let dot = self.maria.next_dot().saturating_mul(Clock::MARIA_DOT);
            let audio = self.mixer.next(hz);
            let cpu = self.board.slot.map_or(0, |slot| {
                if slot.captured.is_some() {
                    slot.end
                } else {
                    slot.effect()
                }
            });
            let input = self.board.inputs[0].map_or(u64::MAX, |edge| edge.at);
            let connector_half = self
                .board
                .slot
                .filter(|slot| self.bus.sound.present() && slot.midpoint() >= cursor)
                .map_or(u64::MAX, CpuSlot::midpoint);
            let at = dot
                .min(tia)
                .min(audio)
                .min(cpu)
                .min(input)
                .min(connector_half);
            if at >= target {
                break;
            }
            if at == cpu && !self.slot_fits(at) {
                self.integrate_audio(at);
                self.normal_boundary(at);
                return Err((at, Stop::TimeExhausted));
            }

            self.normal_boundary(at);
            self.integrate_audio(at);
            if at == audio {
                let (first, sample) = self.mixer.close(hz);
                if let Some(sink) = output.as_deref_mut() {
                    sink.pcm(PcmBatch {
                        first,
                        rate: RATE,
                        frames: &[sample],
                    });
                }
            }
            self.apply_inputs(at);
            if at == tia {
                self.bus.tia.clock(at);
                self.mixer.tia_level = self.bus.tia.audio.level();
                tia = tia.saturating_add(Clock::TIA_COLOUR);
            }

            if at == dot {
                self.maria.begin_dot();
            }
            if at == connector_half {
                self.bus.sound.clock_half();
            }
            if at == cpu
                && let Some(strobe) = self.service_slot(at)
                && let Some(trace) = trace.as_deref_mut()
            {
                trace(strobe);
            }
            if at == dot {
                // #650: grant the request and persist the resumable cursor.
                // BOARD1 declines ownership, retaining free-running scanout
                // and the line-bank swap even if software enables DMA.
                let pass_dot = self.maria.beam().dot == top_maria::DMA_DOT;
                if pass_dot {
                    self.maria.set_board_enabled(false);
                }
                let span = self.maria.emit_dot(&mut line_ram);
                if pass_dot {
                    self.maria.set_board_enabled(self.bus.control.maria());
                    for (i, row) in line_ram.iter().enumerate() {
                        assert!(self.line_ram.write(i * top_maria::LINE_CELLS, row));
                    }
                }
                if let Some(sample) = span
                    && !self.bus.control.tia_video()
                    && let Some(sink) = output.as_deref_mut()
                {
                    video::emit(sink, at, sample);
                }
            }
            if at == cpu && self.board.slot.is_none() {
                self.arbitrate(at);
            }
            cursor = at + 1;
        }
        self.integrate_audio(target);
        if !self.bus.control.fallback() {
            self.normal_boundary(target);
        }
        Ok(())
    }

    fn slot_fits(&self, at: u64) -> bool {
        if at.saturating_add(Clock::CPU_SLOW) < u64::MAX {
            return true;
        }
        let proposal = if let Some(slot) = self.board.slot {
            if slot.end != at {
                return true;
            }
            // Preflight on a copy so a terminal cut leaves completion pending.
            let mut cpu = Cpu::<Sally>::new(Registers::ZERO);
            cpu.load_scalars(&self.cpu.snapshot());
            let (proposal, _, _) = cpu.in_flight().expect("board slot has a CPU receipt");
            cpu.complete(proposal.id, at).expect("sampled CPU cycle");
            cpu.proposal()
        } else {
            self.cpu.proposal()
        }
        .expect("Sally drives the next cycle");
        let control = self.bus.control;
        let decode = Decode::new(
            control,
            proposal.pin_address,
            BusMaster::Sally,
            proposal.direction == Direction::Read,
        );
        at.saturating_add(decode.period(control)) < u64::MAX
    }

    fn apply_inputs(&mut self, at: u64) {
        while let Some(edge) = self.board.inputs[0].filter(|edge| edge.at == at) {
            self.board.inputs.rotate_left(1);
            self.board.inputs[HOST_SLOTS - 1] = None;
            self.bus.ports.apply(edge);
            self.bus.publish_triggers();
        }
    }

    fn service_slot(&mut self, at: u64) -> Option<Strobe> {
        let mut slot = self.board.slot?;
        let (proposal, _, _) = self.cpu.in_flight().expect("board slot has a CPU receipt");
        if at == slot.end {
            self.cpu
                .complete(proposal.id, at)
                .expect("sampled CPU cycle");
            self.board.slot = None;
            return None;
        }

        self.clock_slot();
        let data = self.transfer(slot.decode, proposal.pin_address, proposal.direction, at);
        self.cpu
            .effect(proposal.id, at, |_| data)
            .expect("one effect per slot");
        // RIOT IRQ is unwired. #650 supplies staged DLI.
        let lines = Lines {
            irq_low: self.cartridge_irq_low(),
            ..Lines::default()
        };
        self.cpu
            .sample(proposal.id, at, lines)
            .expect("one sample per slot");
        slot.captured = Some(data);
        self.board.slot = Some(slot);
        Some(Strobe {
            at,
            proposal,
            data,
            target: slot.decode.target,
        })
    }

    fn clock_slot(&mut self) {
        // Late Φ2 precedes the bus effect and the IRQ sample.
        self.bus.sound.clock_half();
        self.bus.riot.clock(self.bus.ports.swcha());
    }

    fn arbitrate(&mut self, at: u64) {
        let proposal = self.cpu.proposal().expect("Sally drives the next cycle");
        let control = self.bus.control;
        let decode = Decode::new(
            control,
            proposal.pin_address,
            BusMaster::Sally,
            proposal.direction == Direction::Read,
        );
        // #650: arbitrate HALT before RDY here, after the old cycle and
        // this tick's dot-28 request. Denied cycles still visit the
        // connector and RIOT. Save the DMA grant tick in board state and
        // step the chip cursor through a master-tagged DmaMemory adapter.
        let slot = CpuSlot {
            grant: at,
            end: at + decode.period(control),
            control,
            decode,
            captured: None,
        };
        self.cpu
            .grant(proposal.id, at, slot.timing())
            .expect("Sally boundary");
        self.board.slot = Some(slot);
    }
}
