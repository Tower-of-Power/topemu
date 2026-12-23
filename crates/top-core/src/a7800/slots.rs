// SPDX-License-Identifier: MPL-2.0
//! Exclusive-cut slot calendar. ADR-0038 defines the strobe and arbitration ties.

use core::ops::ControlFlow;

use top_6502::{AccessKind, Cpu, Direction, Lines, Proposal, Registers, Sally, Timing};
use top_bus::av::{FrameSink, PixelCode, SourceId, Span};
use top_maria::{DmaAccess, DmaBus, DmaPass, DmaStep, LINE_CELLS, LineRam, RasterSpan, Zone};
use top_state::{Pod, Stateful};
use top_time::A7800Timebase as Clock;

use super::{
    BusMaster, CartridgeInspect, DmaTarget, Machine, Stop,
    decode::{Control, Decode, Target},
    guest::GuestBoardEvent,
    ports::{HOST_SLOTS, InputEdge},
    video::{self, FrameBoundary, FrameEnd},
};

#[path = "batch.rs"]
mod batch;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
/// Why a CPU slot did not grant a pending Sally transfer.
pub enum CpuWait {
    /// MARIA owns the bus. Sally does not drive a transfer.
    #[default]
    Halt = 0,
    /// WSYNC holds a read. Sally drives its address without a device strobe.
    Rdy = 1,
}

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
    #[id(6)]
    pub(super) wait: Option<CpuWait>,
}

impl CpuSlot {
    pub(super) const fn effect(self) -> u64 {
        self.end - Clock::MASTER_PERIOD
    }

    pub(super) const fn timing(self) -> Timing {
        Timing::timed(self.effect(), self.effect(), self.end)
    }

    pub(super) const fn half_clock(self) -> u64 {
        self.grant + (self.end - self.grant) / 2
    }

    fn next(self, from: u64) -> u64 {
        if from <= self.half_clock() {
            self.half_clock()
        } else if from <= self.effect() {
            self.effect()
        } else {
            self.end
        }
    }
}

#[derive(Clone, Copy, Pod)]
pub(super) struct BoardState {
    #[id(1)]
    pub(super) slot: Option<CpuSlot>,
    #[id(2)]
    pub(super) boundary: Option<FrameBoundary>,
    #[id(3)]
    pub(super) tia_selected: bool,
    #[id(4)]
    pub(super) inputs: [Option<InputEdge>; HOST_SLOTS],
    #[id(5)]
    pub(super) dma_grant: Option<u64>,
    #[id(6)]
    pub(super) nmi_edge: bool,
    #[id(7)]
    pub(super) maria_selected: bool,
    #[id(8)]
    pub(super) handoff: Option<u64>,
}

impl BoardState {
    /// The board calendar at master tick zero.
    pub(super) const COLD: Self = Self {
        // Nothing has been granted, latched or queued before the first tick.
        slot: None,
        inputs: [None; HOST_SLOTS],
        dma_grant: None,
        nmi_edge: false,
        // No frame has closed. The first one opens at tick zero, and the
        // first displayed dot records which chip drives the picture.
        boundary: None,
        tia_selected: false,
        maria_selected: false,
        // MARIA times the frames until the 2600 lock (`board.rs`, U-1824).
        handoff: None,
    };

    pub(super) fn end_frame(&mut self, end: u64, reason: FrameEnd, aligned: bool, tia: bool) {
        let (sequence, start) = self.boundary.map_or((1, 0), |b| (b.sequence + 1, b.end));
        self.boundary = Some(FrameBoundary {
            sequence,
            start,
            end,
            reason,
            tia_selected: self.tia_selected,
            mixed: self.maria_selected && self.tia_selected,
            aligned,
        });
        self.tia_selected = tia;
        self.maria_selected = !tia;
    }
}

/// Timestamped bus, raster and pin activity for board observers.
/// DMA reads share a grant timestamp and carry their own full-width ordinal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoardEvent {
    /// A granted CPU cycle. Holds use their own event and do not issue a cycle.
    CpuIssue {
        at: u64,
        proposal: Proposal,
        registers: Registers,
        timing: Timing,
        target: Target,
        device_address: u16,
        cart_rom: Option<usize>,
        selected_bank: Option<u8>,
        /// A preceding cycle completed at this edge before the grant.
        after_completion: bool,
    },
    /// The input pin state after one queued update, in admission order at this edge.
    Input {
        at: u64,
        ordinal: u8,
        port_a: u8,
        switches: u8,
        triggers: u8,
    },
    CpuStrobe {
        at: u64,
        proposal: Proposal,
        data: u8,
        target: u16,
        /// Physical attribution sampled before this strobe changes any latch.
        memory: Option<super::MemoryLocation>,
    },
    CpuHold {
        at: u64,
        end: u64,
        proposal: Proposal,
        wait: CpuWait,
    },
    CpuSample {
        at: u64,
        lines: Lines,
    },
    CpuInterrupt {
        at: u64,
        nmi: bool,
    },
    DmaRead {
        at: u64,
        access: DmaAccess,
        data: u8,
        /// Absent for the chip's internally forced zero without a board transfer.
        target: Option<DmaTarget>,
        /// Present on the final read of either a first or incoming DLL entry.
        zone: Option<Zone>,
        /// CTRL and the write-mode latch after the logical read.
        ctrl: u8,
        write_mode: bool,
    },
    DmaComplete {
        at: u64,
        pass: DmaPass,
    },
    Dli {
        at: u64,
    },
    DmaRelease {
        at: u64,
    },
    MariaDot {
        at: u64,
        sample: RasterSpan,
        selected: bool,
    },
    /// Additional evidence from an explicitly subscribed guest collector.
    Guest {
        at: u64,
        event: GuestBoardEvent,
    },
}

impl BoardEvent {
    #[must_use]
    pub const fn edge(self) -> u64 {
        match self {
            Self::CpuIssue { at, .. }
            | Self::Input { at, .. }
            | Self::CpuStrobe { at, .. }
            | Self::CpuHold { at, .. }
            | Self::CpuSample { at, .. }
            | Self::CpuInterrupt { at, .. }
            | Self::DmaRead { at, .. }
            | Self::DmaComplete { at, .. }
            | Self::Dli { at }
            | Self::DmaRelease { at }
            | Self::MariaDot { at, .. }
            | Self::Guest { at, .. } => at,
        }
    }
}

pub(super) enum TraceControl {
    Continue,
    BreakDma,
    Ceiling(u64),
}

type Callback<'a> = dyn FnMut(BoardEvent, Option<&Machine>) -> TraceControl + 'a;

pub(super) struct Trace<'a> {
    pub(super) target: u64,
    pub(super) guest: bool,
    pub(super) callback: Option<&'a mut Callback<'a>>,
}

impl Trace<'_> {
    fn guest_event(&mut self, at: u64, event: GuestBoardEvent) {
        let _ = self.observe(BoardEvent::Guest { at, event });
    }

    fn observe(&mut self, event: BoardEvent) -> ControlFlow<()> {
        self.observe_at(event, None)
    }

    fn observe_at(&mut self, event: BoardEvent, machine: Option<&Machine>) -> ControlFlow<()> {
        let Some(callback) = &mut self.callback else {
            return ControlFlow::Continue(());
        };
        match callback(event, machine) {
            TraceControl::Continue => ControlFlow::Continue(()),
            TraceControl::BreakDma => ControlFlow::Break(()),
            TraceControl::Ceiling(edge) => {
                // Finish this edge to see all its events. A pre-phase cut
                // within the edge is reconstructed from the entry slot.
                self.target = self.target.min(edge.max(event.edge() + 1));
                ControlFlow::Continue(())
            }
        }
    }
}

impl Machine {
    pub(super) fn next_frame(&self, from: u64) -> u64 {
        if self.bus.control.fallback() {
            let start = self.board.boundary.map_or(0, |b| b.end);
            return start.saturating_add(u64::from(top_tia::FIELD_WRAP_LIMIT) * Clock::TIA_LINE);
        }
        let field = self.parameters.timebase.maria_field();
        (from - from % field).saturating_add(field)
    }

    fn raster_boundary(&mut self, at: u64) {
        if at == 0 || self.board.boundary.is_some_and(|b| b.end >= at) {
            return;
        }
        let tia = self.bus.control.tia_video();
        if self.bus.control.fallback() {
            if at % Clock::TIA_COLOUR == 0
                && let Some(boundary) = self.bus.tia.next_boundary(at)
            {
                let reason = match boundary.reason {
                    top_tia::FieldEnd::QualifiedFall => FrameEnd::TiaVsync,
                    top_tia::FieldEnd::Forced675 => FrameEnd::TiaWrapLimit,
                };
                self.board.end_frame(at, reason, boundary.aligned, tia);
            }
        } else if at % self.parameters.timebase.maria_field() == 0 {
            self.board.end_frame(at, FrameEnd::MariaField, true, tia);
        }
    }

    pub(super) fn advance(
        &mut self,
        from: u64,
        output: Option<&mut dyn FrameSink>,
        trace: Trace<'_>,
    ) -> Result<u64, (u64, Stop)> {
        if self.can_batch(output.as_deref(), &trace) {
            return self.advance_batch(from, output, trace);
        }
        self.advance_exact(from, output, trace, true)
    }

    fn advance_exact(
        &mut self,
        from: u64,
        output: Option<&mut dyn FrameSink>,
        trace: Trace<'_>,
        announce: bool,
    ) -> Result<u64, (u64, Stop)> {
        let mut line_ram = [[0; LINE_CELLS]; 2];
        for (row, saved) in line_ram
            .iter_mut()
            .zip(self.line_ram.bytes().chunks_exact(LINE_CELLS))
        {
            row.copy_from_slice(saved);
        }
        let result = self.advance_calendar(from, output, trace, &mut line_ram, announce);
        for (i, row) in line_ram.iter().enumerate() {
            let start = i * LINE_CELLS;
            if self.line_ram.bytes()[start..start + LINE_CELLS] != row[..] {
                assert!(self.line_ram.write(start, row));
            }
        }
        result
    }

    #[allow(clippy::too_many_lines)] // One ordered pass over the board deadlines.
    fn advance_calendar(
        &mut self,
        from: u64,
        mut output: Option<&mut dyn FrameSink>,
        mut trace: Trace<'_>,
        line_ram: &mut LineRam,
        announce: bool,
    ) -> Result<u64, (u64, Stop)> {
        let hz = self.parameters.timebase.ticks_per_second();
        let present_video = output.as_ref().is_some_and(|sink| sink.wants_pixels());
        let listening = output.as_ref().and_then(|sink| sink.a7800_listening_mask());
        let stop_on_frame = output
            .as_ref()
            .is_some_and(|sink| sink.a7800_stop_after_frame());
        if announce
            && present_video
            && let Some(sink) = output.as_deref_mut()
        {
            let source = if self.bus.control.tia_video() {
                SourceId::Tia
            } else {
                SourceId::Maria
            };
            sink.a7800_select(from, source);
        }
        let mut cursor = from;
        let mut guns = self.bus.ports.has_gun();
        // A debugger cut between reads has already processed the other work
        // at the grant edge, including the first held CPU slot.
        if self.maria.dma_bus() == DmaBus::Granted && cursor < trace.target {
            self.drain_dma(cursor, line_ram, &mut trace)?;
            cursor += 1;
        }
        let mut tia = cursor
            .saturating_add((Clock::TIA_COLOUR - cursor % Clock::TIA_COLOUR) % Clock::TIA_COLOUR);
        let mut xm_edge = self.bus.xm.as_ref().map_or(u64::MAX, |xm| xm.next_edge(hz));
        while cursor < trace.target {
            let dot = self.maria.next_dot().saturating_mul(Clock::MARIA_DOT);
            let audio = self.mixer.next(hz);
            let cpu = self.board.slot.map_or(0, |slot| slot.next(cursor));
            let input = self.board.inputs[0].map_or(u64::MAX, |edge| edge.at);
            let at = dot.min(tia).min(audio).min(cpu).min(input).min(xm_edge);
            if at >= trace.target {
                break;
            }
            if at == cpu && !self.slot_fits(at) {
                self.integrate_audio(at, listening, &mut output);
                self.raster_boundary(at);
                return Err((at, Stop::TimeExhausted));
            }

            self.raster_boundary(at);
            if stop_on_frame
                && self
                    .board
                    .boundary
                    .is_some_and(|b| b.end == at && at > from)
            {
                trace.target = at;
                break;
            }
            self.audio_edge(at, audio, hz, &mut xm_edge, listening, &mut output);
            if at == input {
                self.apply_inputs(at, &mut trace);
                // A swap can plug the light gun in or out.
                guns = self.bus.ports.has_gun();
            }
            // The sensor reaches the TIA before a VBLANK write or a read on
            // this edge.
            if guns && at == dot && self.bus.ports.settle_guns() {
                self.bus.publish_triggers();
            }
            if at == tia {
                let code = self.bus.clock_tia(at);
                self.emit_tia_clock(at, code, present_video, guns, &mut output);
                self.mixer.tia_level = self.bus.tia.audio.level();
                tia = tia.saturating_add(Clock::TIA_COLOUR);
            } else if guns && at == dot && self.bus.control.fallback() {
                self.bus.ports.repeat_gun_sample();
            }

            if at == dot {
                self.maria.begin_dot();
                if self.maria.dma_bus() == DmaBus::Idle && self.board.dma_grant.take().is_some() {
                    let _ = trace.observe(BoardEvent::DmaRelease { at });
                }
            }
            let after_completion = at == cpu
                && trace.callback.is_some()
                && self
                    .board
                    .slot
                    .is_some_and(|slot| slot.end == at && slot.wait.is_none());
            let was_tia = self.bus.control.tia_video();
            self.service_cpu_pins(at, at == cpu, &mut trace);
            if present_video
                && was_tia != self.bus.control.tia_video()
                && let Some(sink) = output.as_deref_mut()
            {
                let source = if was_tia {
                    SourceId::Maria
                } else {
                    SourceId::Tia
                };
                sink.a7800_select(at, source);
            }
            if at == dot {
                self.emit_maria_dot(at, line_ram, &mut output, &mut trace, guns, present_video);
            }
            if at == cpu && self.board.slot.is_none() {
                self.arbitrate::<true>(at, after_completion, &mut trace);
            }
            if self.maria.dma_bus() == DmaBus::Granted {
                self.drain_dma(at, line_ram, &mut trace)?;
            }
            cursor = at + 1;
            if stop_on_frame && self.board.boundary.is_some_and(|b| b.end == cursor) {
                trace.target = trace.target.min(cursor);
            }
        }
        self.integrate_audio(trace.target, listening, &mut output);
        self.raster_boundary(trace.target);
        Ok(trace.target)
    }

    pub(super) fn has_debug_edge(&self, at: u64) -> bool {
        self.maria.dma_bus() == DmaBus::Granted
            || self.maria.next_dot().saturating_mul(Clock::MARIA_DOT) == at
            || self.board.slot.map_or(0, |slot| slot.next(at)) == at
            || self.board.inputs[0].is_some_and(|input| input.at == at)
    }

    fn slot_fits(&self, at: u64) -> bool {
        if at.saturating_add(Clock::CPU_SLOW) < u64::MAX {
            return true;
        }
        let proposal = if let Some(slot) = self.board.slot {
            if slot.end != at {
                return true;
            }
            if slot.wait.is_some() {
                self.cpu.proposal()
            } else {
                // Preflight on a copy so a terminal cut leaves completion pending.
                let mut cpu = Cpu::<Sally>::new(Registers::ZERO);
                cpu.load_scalars(&self.cpu.snapshot());
                let (proposal, _, _) = cpu.in_flight().expect("board slot has a CPU receipt");
                cpu.complete(proposal.id, at).expect("sampled CPU cycle");
                cpu.proposal()
            }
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
        let mut maria = self.maria;
        if maria.next_dot().saturating_mul(Clock::MARIA_DOT) == at {
            let _ = maria.emit_dot(&mut [[0; LINE_CELLS]; 2]);
        }
        let period = if maria.dma_bus() == DmaBus::Idle {
            decode.period(control)
        } else {
            Clock::CPU_FAST
        };
        at.saturating_add(period) < u64::MAX
    }

    fn emit_maria_dot(
        &mut self,
        at: u64,
        line_ram: &mut LineRam,
        output: &mut Option<&mut dyn FrameSink>,
        trace: &mut Trace<'_>,
        guns: bool,
        present_video: bool,
    ) {
        let Some(mut sample) = self.maria.emit_dot(line_ram) else {
            return;
        };
        let selected = !self.bus.control.tia_video();
        self.board.maria_selected |= selected;
        if self.bus.control.fallback() {
            sample.code = top_maria::ColourCode::BLANK;
        } else if guns {
            let shown = selected && self.maria.display_dma();
            self.bus.ports.see(sample.beam, sample.code, shown);
        }
        if present_video
            && (!self.bus.control.fallback() || selected)
            && let Some(sink) = output.as_deref_mut()
        {
            video::emit(sink, at, sample, selected);
        }
        let _ = trace.observe(BoardEvent::MariaDot {
            at,
            sample,
            selected,
        });
    }

    fn emit_tia_clock(
        &mut self,
        at: u64,
        code: PixelCode,
        present_video: bool,
        guns: bool,
        output: &mut Option<&mut dyn FrameSink>,
    ) {
        let timing = self.bus.tia.video.timing;
        let raster = timing.raster();
        let x = timing.position();
        let selected = self.bus.control.tia_video();
        self.board.tia_selected |= selected;
        if guns && self.bus.control.fallback() {
            self.bus.ports.see_tia(x, raster, code, selected);
        }
        if present_video
            && (!self.bus.control.fallback() || selected)
            && let Some(sink) = output.as_deref_mut()
        {
            sink.a7800_raster(
                at - u64::from(x) * Clock::TIA_COLOUR,
                Span {
                    raster,
                    start: at,
                    period: Clock::TIA_COLOUR,
                },
                &[code],
                selected,
            );
        }
    }

    fn apply_inputs(&mut self, at: u64, trace: &mut Trace<'_>) {
        let mut ordinal = 0;
        while let Some(edge) = self.board.inputs[0].filter(|edge| edge.at == at) {
            self.board.inputs.rotate_left(1);
            self.board.inputs[HOST_SLOTS - 1] = None;
            self.bus.apply_input(edge);
            self.bus.publish_jacks(at);
            self.bus.publish_triggers();
            if trace.callback.is_some() {
                let _ = trace.observe(BoardEvent::Input {
                    at,
                    ordinal,
                    port_a: self.bus.ports.swcha(),
                    switches: self.bus.ports.switches,
                    triggers: self
                        .bus
                        .ports
                        .trigger_pins(self.bus.riot.registers, self.bus.control.tia_video()),
                });
                ordinal += 1;
            }
        }
    }

    fn service_cpu_pins(&mut self, at: u64, cpu_due: bool, trace: &mut Trace<'_>) {
        let held = self.board.slot.is_some_and(|slot| slot.wait.is_some());
        let strobe = if cpu_due {
            self.service_slot(at, trace)
        } else {
            None
        };
        if let Some((proposal, data, target, memory)) = strobe {
            let _ = trace.observe_at(
                BoardEvent::CpuStrobe {
                    at,
                    proposal,
                    data,
                    target,
                    memory,
                },
                Some(self),
            );
        }
        // Sample only after the transfer has committed any gate or IRQ write.
        if self.maria.take_dli() {
            if trace.guest {
                let prior_pending = self.board.nmi_edge
                    || self.cpu.debug_nmi_pending()
                    || self.cpu.debug_nmi_selected();
                trace.guest_event(at, GuestBoardEvent::Dli { prior_pending });
            }
            self.deliver_dli(held);
            let _ = trace.observe(BoardEvent::Dli { at });
        }
        if let Some((proposal, _, _, _)) = strobe {
            let lines = self.sample_slot(proposal, at);
            let _ = trace.observe(BoardEvent::CpuSample { at, lines });
        }
    }

    fn service_slot(
        &mut self,
        at: u64,
        trace: &mut Trace<'_>,
    ) -> Option<(Proposal, u8, u16, Option<super::MemoryLocation>)> {
        let mut slot = self.board.slot?;
        if at == slot.half_clock() {
            self.clock_connector_half();
            return None;
        }
        if at == slot.end {
            if trace.callback.is_none() && !trace.guest {
                if slot.wait.is_none() {
                    self.cpu.complete_current(at).expect("sampled CPU cycle");
                }
                self.board.slot = None;
                return None;
            }
            if let Some((proposal, _, _)) = self.cpu.in_flight() {
                let interrupt = trace
                    .guest
                    .then(|| self.guest_interrupt_completion(proposal))
                    .flatten();
                let hardware = trace
                    .callback
                    .is_some()
                    .then(|| self.cpu.debug_interrupt_vector())
                    .flatten();
                self.cpu
                    .complete(proposal.id, at)
                    .expect("sampled CPU cycle");
                if let Some(vector) = hardware {
                    let _ = trace.observe(BoardEvent::CpuInterrupt {
                        at,
                        nmi: vector == 0xfffa,
                    });
                }
                if let Some(event) = interrupt {
                    trace.guest_event(at, event);
                }
                if trace.guest
                    && proposal.kind == AccessKind::Opcode
                    && self.cpu.jammed()
                    && let Some(opcode) = slot.captured
                {
                    trace.guest_event(
                        at,
                        GuestBoardEvent::Jam {
                            pc: proposal.pin_address,
                            opcode,
                        },
                    );
                }
            }
            self.board.slot = None;
            return None;
        }

        self.clock_connector_half();
        self.bus.riot.clock(self.bus.swcha());
        if slot.wait.is_some() {
            self.hold_pins(self.board.nmi_edge);
            self.board.nmi_edge = false;
            return None;
        }

        let (proposal, _, _) = self.cpu.in_flight().expect("board slot has a CPU receipt");
        let memory = trace
            .callback
            .is_some()
            .then(|| {
                self.bus.debug_memory(
                    slot.decode,
                    BusMaster::Sally,
                    matches!(proposal.direction, Direction::Read),
                )
            })
            .flatten();
        let evidence = trace
            .guest
            .then(|| self.guest_cpu_before(slot.decode, proposal));
        let data = self.transfer_cpu(slot.decode, proposal, at);
        if let Some(evidence) = evidence {
            trace.guest_event(
                at,
                self.guest_cpu_after(evidence, proposal, data, slot.decode.address),
            );
        }
        self.capture_strobe(&mut slot, proposal, data, at);
        Some((proposal, data, slot.decode.target as u16, memory))
    }

    fn capture_strobe(&mut self, slot: &mut CpuSlot, proposal: Proposal, data: u8, at: u64) {
        self.cpu
            .capture_effect(proposal.id, at, data)
            .expect("one effect per slot");
        slot.captured = Some(data);
        self.board.slot = Some(*slot);
    }

    fn guest_interrupt_completion(&self, proposal: Proposal) -> Option<GuestBoardEvent> {
        if self.cpu.debug_completing_rti() {
            Some(GuestBoardEvent::InterruptReturned)
        } else if proposal.kind == AccessKind::Vector
            && matches!(proposal.pin_address, 0xfffb | 0xffff)
        {
            Some(GuestBoardEvent::InterruptEntered {
                nmi: proposal.pin_address == 0xfffb,
            })
        } else {
            None
        }
    }

    fn sample_slot(&mut self, proposal: Proposal, at: u64) -> Lines {
        let nmi = core::mem::take(&mut self.board.nmi_edge);
        let lines = self.lines(nmi);
        self.cpu
            .sample(proposal.id, at, lines)
            .expect("one sample per slot");
        lines
    }

    /// The slot calendar visits both connector edges in granted and held slots.
    fn clock_connector_half(&mut self) {
        self.bus.clock_connector_half();
        #[cfg(test)]
        if !self.bus.control.fallback()
            && let Some((pokey, _)) = &mut self.test_pokey
        {
            pokey.clock_half(|_| (false, false));
        }
    }

    #[cfg(test)]
    fn connector_irq(&self) -> bool {
        let asserted = self
            .test_pokey
            .as_ref()
            .is_some_and(|(pokey, connected)| *connected && pokey.irq_asserted());
        self.bus.control.maria() && asserted
    }

    pub(super) fn cartridge_irq_low(&self) -> bool {
        self.bus.sound.fitted()
            && !self.bus.control.fallback()
            && self.bus.cart.irq_low(self.bus.sound.irq())
    }

    fn lines(&self, nmi: bool) -> Lines {
        let irq_low = self.cartridge_irq_low();
        #[cfg(test)]
        let irq_low = irq_low || self.connector_irq();
        Lines {
            irq_low,
            nmi_low: nmi,
            so_low: false,
        }
    }

    fn hold_pins(&mut self, nmi: bool) {
        self.cpu.hold_offered_cycle(self.lines(nmi));
        if nmi {
            self.cpu.hold_offered_cycle(self.lines(false));
        }
    }

    fn deliver_dli(&mut self, held: bool) {
        if held {
            self.hold_pins(true);
        } else {
            self.board.nmi_edge = true;
        }
    }

    #[inline]
    fn arbitrate<const OBSERVED: bool>(
        &mut self,
        at: u64,
        after_completion: bool,
        trace: &mut Trace<'_>,
    ) {
        let proposal = self.cpu.proposal().expect("Sally drives the next cycle");
        let control = self.bus.control;
        let decode = Decode::new(
            control,
            proposal.pin_address,
            BusMaster::Sally,
            proposal.direction == Direction::Read,
        );
        if self.maria.grant_dma() {
            self.board.dma_grant = Some(at);
        }
        let wait = if self.maria.dma_bus() != DmaBus::Idle {
            Some(CpuWait::Halt)
        } else if proposal.would_read_now()
            && (control.maria() && self.maria.wsync_wait()
                || control.fallback() && self.bus.tia.video.timing.held())
        {
            Some(CpuWait::Rdy)
        } else {
            None
        };
        let period = if wait == Some(CpuWait::Halt) {
            Clock::CPU_FAST
        } else {
            decode.period(control)
        };
        let slot = CpuSlot {
            grant: at,
            end: at + period,
            control,
            decode,
            captured: None,
            wait,
        };
        if let Some(wait) = wait {
            self.hold_pins(self.board.nmi_edge);
            self.board.nmi_edge = false;
            if OBSERVED {
                let _ = trace.observe(BoardEvent::CpuHold {
                    at,
                    end: slot.end,
                    proposal,
                    wait,
                });
            }
        } else {
            if OBSERVED && trace.callback.is_some() {
                let _ =
                    trace.observe_at(self.cpu_issue(slot, proposal, after_completion), Some(self));
            }
            self.cpu
                .grant(proposal.id, at, slot.timing())
                .expect("Sally boundary");
        }
        self.board.slot = Some(slot);
    }

    pub(super) fn cpu_slot_event(&self) -> Option<BoardEvent> {
        let slot = self.board.slot?;
        Some(if let Some(wait) = slot.wait {
            BoardEvent::CpuHold {
                at: slot.grant,
                end: slot.end,
                proposal: self.cpu.proposal()?,
                wait,
            }
        } else {
            let (proposal, _, _) = self.cpu.in_flight()?;
            self.cpu_issue(slot, proposal, false)
        })
    }

    fn cpu_issue(&self, slot: CpuSlot, proposal: Proposal, after_completion: bool) -> BoardEvent {
        let decode = slot.decode;
        BoardEvent::CpuIssue {
            at: slot.grant,
            proposal,
            registers: self.cpu.registers(),
            timing: slot.timing(),
            target: decode.target,
            device_address: decode.address,
            cart_rom: (decode.target == Target::Cart
                && matches!(proposal.direction, Direction::Read))
            .then(|| self.bus.debug_cart_rom(BusMaster::Sally, decode.address))
            .flatten(),
            selected_bank: self.bus.selected_bank(),
            after_completion,
        }
    }

    fn drain_dma(
        &mut self,
        at: u64,
        ram: &mut LineRam,
        trace: &mut Trace<'_>,
    ) -> Result<(), (u64, Stop)> {
        // Equal-tick logical work can be batched until a read is observed.
        // The only implementation of each unit is the chip reference step.
        let mut memory = self.bus.dma_memory(self.maria.read_register(8), at);
        loop {
            let enters_zone = trace.callback.is_some() && self.maria.dma_next_read_enters_zone();
            match self.maria.step_dma(ram, &mut memory) {
                DmaStep::Read(access, data) => {
                    if trace.guest {
                        let (ram, mapped_storage) = memory.guest_storage(access);
                        trace.guest_event(
                            at,
                            GuestBoardEvent::Dma {
                                address: access.address,
                                value: data,
                                ram,
                                mapped_storage,
                                kind: access.kind,
                            },
                        );
                    }
                    if trace.callback.is_some()
                        && trace
                            .observe(BoardEvent::DmaRead {
                                at,
                                access,
                                data,
                                target: memory.target(access),
                                zone: enters_zone.then(|| self.maria.zone()),
                                ctrl: self.maria.inspect_register(28).unwrap_or_default(),
                                write_mode: self.maria.write_mode(),
                            })
                            .is_break()
                    {
                        return Err((at, Stop::MariaDmaRead));
                    }
                }
                DmaStep::Complete(pass) => {
                    let _ = trace.observe(BoardEvent::DmaComplete { at, pass });
                    return Ok(());
                }
                DmaStep::Inactive => unreachable!("drain requires a granted MARIA pass"),
            }
        }
    }
}

#[cfg(test)]
#[path = "timing_tests.rs"]
mod timing_tests;
