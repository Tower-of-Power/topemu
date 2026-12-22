// SPDX-License-Identifier: MPL-2.0
//! Native-mode calendar for independent raster and PCM streams.
//!
//! The CPU can pass ordinary slots while both rasters lag. The first
//! device access or pin edge that can distinguish the lagging states
//! catches them up. The calendar in `slots` specifies equal-tick ordering.

use top_6502::{Direction, GrantPins, Lines};
use top_bus::av::{FrameSink, PixelCode, SourceId, Span};
use top_maria::{ColourCode, DMA_DOT, DmaBus, DmaStep, LINE_CELLS, LINE_DOTS, PackedLineRam};
use top_time::A7800Timebase as Clock;

use super::{BusMaster, CpuSlot, CpuWait, Machine, Stop, Target, Trace, decode::Decode, video};

const DOT: u64 = Clock::MARIA_DOT;
const COLOUR: u64 = Clock::TIA_COLOUR;
const NEVER: u64 = u64::MAX;

struct Calendar {
    cpu: u64,
    maria: u64,
    tia_video: u64,
    tia_audio: u64,
    tia_write: u64,
    tia_closure: u64,
    pcm: u64,
    xm: u64,
    input: u64,
    field: u64,
    connector: bool,
}

impl CpuSlot {
    fn touches_raster(&self) -> bool {
        self.wait.is_none() && raster_access(self.decode)
    }
}

fn raster_access(decode: Decode) -> bool {
    decode.inptctrl || matches!(decode.target, Target::Maria | Target::Tia)
}

impl Machine {
    pub(super) fn can_batch(&self, output: Option<&dyn FrameSink>, trace: &Trace<'_>) -> bool {
        trace.callback.is_none()
            && !trace.guest
            && trace.target < NEVER - 2 * Clock::MARIA_LINE
            && !self.bus.control.fallback()
            && self.maria.dma_bus() != DmaBus::Granted
            && !self.bus.ports.has_gun()
            && !self
                .board
                .inputs
                .iter()
                .flatten()
                .any(|edge| edge.attaches_gun())
            && output.is_none_or(|sink| {
                sink.relaxed_stream_order() && sink.a7800_listening_mask().is_none()
            })
    }

    #[allow(clippy::too_many_lines)] // Keep the board's equal-edge order together.
    pub(super) fn advance_batch(
        &mut self,
        from: u64,
        mut output: Option<&mut dyn FrameSink>,
        mut trace: Trace<'_>,
    ) -> Result<u64, (u64, Stop)> {
        let hz = self.parameters.timebase.ticks_per_second();
        let field = self.parameters.timebase.maria_field();
        let video = output.as_ref().is_some_and(|sink| sink.wants_pixels());
        let stop_on_frame = output
            .as_ref()
            .is_some_and(|sink| sink.a7800_stop_after_frame());
        if video && let Some(sink) = output.as_deref_mut() {
            sink.a7800_select(from, self.video_source());
        }
        let first = from.div_ceil(COLOUR) * COLOUR;
        let connector = self.bus.sound.fitted();
        #[cfg(test)]
        let connector = connector || self.bus.test_pokey.is_some();
        let mut clock = Calendar {
            cpu: self.board.slot.map_or(0, |slot| slot.next(from)),
            maria: self.maria.next_event_dot() * DOT,
            tia_video: first,
            tia_audio: first,
            tia_write: if self.bus.tia.pending.is_some() {
                first
            } else {
                NEVER
            },
            tia_closure: first + u64::from(self.bus.tia.audio.clocks_before_closure()) * COLOUR,
            pcm: self.mixer.next(hz),
            xm: self.bus.xm.as_ref().map_or(NEVER, |xm| xm.next_edge(hz)),
            input: self.board.inputs[0].map_or(NEVER, |edge| edge.at),
            field: from.div_ceil(field).max(1).saturating_mul(field),
            connector,
        };
        if !clock.connector
            && self
                .board
                .slot
                .is_some_and(|slot| clock.cpu == slot.half_clock())
        {
            clock.cpu = self.board.slot.map_or(0, CpuSlot::effect);
        }

        loop {
            let barrier = trace
                .target
                .min(clock.field)
                .min(clock.input)
                .min(clock.maria)
                .min(clock.tia_write)
                .min(clock.tia_closure)
                .min(clock.pcm)
                .min(clock.xm);
            self.batch_cpu_before(barrier, &mut clock, &mut output, &mut trace);
            let at = clock.cpu.min(barrier);
            if at == trace.target || (at == clock.field && at > from && stop_on_frame) {
                self.batch_finish(at, &mut clock, video, &mut output);
                return Ok(at);
            }
            if at == clock.field {
                self.batch_maria_to(at, video, &mut output);
                self.batch_tia_video_to(at, &mut clock, video, &mut output);
                self.raster_boundary(at);
                clock.field = clock.field.saturating_add(field);
            }
            if at == clock.pcm || at == clock.xm {
                self.audio_edge(at, clock.pcm, hz, &mut clock.xm, None, &mut output);
                if at == clock.pcm {
                    clock.pcm = self.mixer.next(hz);
                }
            }
            if at == clock.input {
                self.apply_inputs(at, &mut trace);
                clock.input = self.board.inputs[0].map_or(NEVER, |edge| edge.at);
            }
            if at == clock.tia_write {
                self.batch_tia_video_to(at, &mut clock, video, &mut output);
                self.batch_tia_audio_to(at, &mut clock);
                self.integrate_audio(at, None, &mut output);
                let code = self.bus.clock_tia(at);
                self.emit_tia_clock(at, code, video, false, &mut output);
                self.mixer.tia_level = self.bus.tia.audio.level();
                clock.tia_video = at + COLOUR;
                clock.tia_audio = at + COLOUR;
                clock.tia_write = NEVER;
                clock.tia_closure = clock.tia_audio
                    + u64::from(self.bus.tia.audio.clocks_before_closure()) * COLOUR;
            } else if at == clock.tia_closure {
                self.integrate_audio(at, None, &mut output);
                self.batch_tia_audio_to(at + 1, &mut clock);
                self.mixer.tia_level = self.bus.tia.audio.level();
                clock.tia_closure = clock.tia_audio
                    + u64::from(self.bus.tia.audio.clocks_before_closure()) * COLOUR;
            }

            let cpu_due = at == clock.cpu;
            let strobe = cpu_due
                && self
                    .board
                    .slot
                    .is_some_and(|s| s.effect() == at && s.touches_raster());
            let grant = cpu_due
                && self.maria.dma_bus() == DmaBus::Requested
                && self.board.slot.is_none_or(|slot| at == slot.end);
            if strobe || grant {
                // TIA reads and DMA see the clock at the strobe. An
                // INPTCTRL write also leaves that sample on the old source.
                self.batch_tia_video_to(at + 1, &mut clock, video, &mut output);
            }
            let maria_sync = strobe || grant || at == clock.maria;
            if maria_sync {
                self.batch_maria_to(at, video, &mut output);
            }
            let dot_due = maria_sync && self.maria.next_dot() * DOT == at;
            if dot_due {
                self.maria.begin_dot();
                if self.maria.dma_bus() == DmaBus::Idle {
                    self.board.dma_grant = None;
                }
            }
            let was_tia = self.bus.control.tia_video();
            if cpu_due && (clock.connector || self.bus.xm.is_some()) {
                self.integrate_audio(at, None, &mut output);
            }
            self.service_cpu_pins(at, cpu_due, &mut trace);
            if video
                && was_tia != self.bus.control.tia_video()
                && let Some(sink) = output.as_deref_mut()
            {
                sink.a7800_select(at, self.video_source());
            }
            if dot_due {
                self.batch_maria_dot(at, video, &mut output);
            }
            if cpu_due {
                if self.board.slot.is_none() {
                    self.arbitrate::<false>(at, false, &mut trace);
                }
                clock.cpu = self.next_batch_cpu(at + 1, clock.connector);
            }
            if self.maria.dma_bus() == DmaBus::Granted {
                // A request from this very dot can win this very CPU end.
                self.batch_tia_video_to(at + 1, &mut clock, video, &mut output);
                self.batch_dma(at);
            }
            if maria_sync {
                clock.maria = self.maria.next_event_dot() * DOT;
            }
            if self.bus.tia.pending.is_some() && clock.tia_write == NEVER {
                clock.tia_write = (at / COLOUR + 1) * COLOUR;
            }
            if self.bus.control.fallback() {
                // The hand-off itself is exclusive at at+1. TIA VSYNC,
                // RSYNC and optical feedback use the per-edge calendar.
                let cut = at + 1;
                self.batch_finish(cut, &mut clock, video, &mut output);
                if stop_on_frame || cut == trace.target {
                    return Ok(cut);
                }
                return self.advance_exact(cut, output, trace, false);
            }
        }
    }

    fn video_source(&self) -> SourceId {
        if self.bus.control.tia_video() {
            SourceId::Tia
        } else {
            SourceId::Maria
        }
    }

    fn next_batch_cpu(&self, from: u64, connector: bool) -> u64 {
        self.board.slot.map_or(0, |slot| {
            if connector {
                slot.next(from)
            } else if from <= slot.effect() {
                slot.effect()
            } else {
                slot.end
            }
        })
    }

    fn batch_cpu_before(
        &mut self,
        limit: u64,
        clock: &mut Calendar,
        output: &mut Option<&mut dyn FrameSink>,
        trace: &mut Trace<'_>,
    ) {
        let dma = self.maria.dma_bus();
        let xm = self.bus.xm.is_some();
        let fuse = !clock.connector && !xm && dma == DmaBus::Idle && !self.maria.wsync_wait();
        let mut swcha = self.bus.swcha();
        while clock.cpu < limit {
            let at = clock.cpu;
            if fuse && self.board.slot.is_none_or(|slot| at == slot.end) {
                if self.board.slot.is_some_and(|slot| slot.wait.is_none()) {
                    self.cpu.complete_current(at).expect("sampled CPU cycle");
                }
                clock.cpu = self.batch_full_cycles(at, limit, swcha);
                // A fused RIOT write can replace the port outputs.
                swcha = self.bus.swcha();
                continue;
            }
            let Some(mut slot) = self.board.slot else {
                self.arbitrate::<false>(at, false, trace);
                clock.cpu = self.next_batch_cpu(at + 1, clock.connector);
                continue;
            };
            if at == slot.end && dma == DmaBus::Requested
                || at == slot.effect() && slot.touches_raster()
            {
                break;
            }
            let denied = slot.wait == Some(CpuWait::Halt) && dma == DmaBus::Holding
                || slot.wait == Some(CpuWait::Rdy)
                    && dma == DmaBus::Idle
                    && self.maria.wsync_wait();
            if denied && !clock.connector && !xm {
                self.batch_held(limit, clock, slot, swcha);
                break;
            }
            if clock.connector || xm {
                self.integrate_audio(at, None, output);
            }
            if at == slot.end {
                if denied {
                    // A denied Sally cycle keeps the same proposal and decode
                    // throughout a quiet halt. It still samples the pins.
                    let nmi = core::mem::take(&mut self.board.nmi_edge);
                    self.hold_pins(nmi);
                    slot.end += slot.end - slot.grant;
                    slot.grant = at;
                    self.board.slot = Some(slot);
                } else {
                    if slot.wait.is_none() {
                        self.cpu.complete_current(at).expect("sampled CPU cycle");
                    }
                    self.arbitrate::<false>(at, false, trace);
                }
                clock.cpu = self.next_batch_cpu(at + 1, clock.connector);
            } else if clock.connector && at == slot.half_clock() {
                self.bus.clock_connector_half();
                clock.cpu = slot.effect();
            } else {
                if clock.connector {
                    self.bus.clock_connector_half();
                }
                self.bus.riot.clock(swcha);
                if slot.wait.is_some() {
                    let nmi = core::mem::take(&mut self.board.nmi_edge);
                    self.hold_pins(nmi);
                } else {
                    let (proposal, _, _) =
                        self.cpu.in_flight().expect("board slot has a CPU receipt");
                    let data = self.transfer_cpu(slot.decode, proposal, at);
                    self.capture_strobe(&mut slot, proposal, data, at);
                    self.sample_slot(proposal, at);
                    if slot.decode.target == Target::Riot {
                        swcha = self.bus.swcha();
                    }
                }
                clock.cpu = slot.end;
            }
        }
    }

    fn batch_full_cycles(&mut self, mut at: u64, limit: u64, mut swcha: u8) -> u64 {
        let control = self.bus.control;
        let mut riot_clocks = 0;
        // Every hit is a passive ROM read. BIOS, mapper RAM, expansion
        // selects and compatibility-cartridge side effects have priority.
        let mut windows = (control.maria()
            && !control.bios()
            && self.bus.compat_cart.is_none()
            && self.bus.hsc.is_none())
        .then(|| self.bus.cart.sally_rom_windows())
        .flatten();
        loop {
            let proposal = self.cpu.proposal().expect("Sally drives the next cycle");
            let address = proposal.pin_address;
            let fast_end = at + Clock::CPU_FAST;
            if fast_end < limit
                && proposal.direction == Direction::Read
                && let Some(windows) = &windows
                && let Some(data) = self.bus.cart.read_sally_window(windows, address)
            {
                self.bus.residue = data;
                riot_clocks += 1;
                self.complete_batch_cycle(proposal.id, data);
                at = fast_end;
                continue;
            }

            let read = proposal.direction == Direction::Read;
            let decode = Decode::new(control, address, BusMaster::Sally, read);
            let end = at + decode.period(control);
            if end >= limit || raster_access(decode) {
                self.bus.riot.clock_run(riot_clocks, swcha);
                let slot = CpuSlot {
                    grant: at,
                    end,
                    control,
                    decode,
                    captured: None,
                    wait: None,
                };
                self.cpu
                    .grant(proposal.id, at, slot.timing())
                    .expect("Sally boundary");
                self.board.slot = Some(slot);
                return slot.effect();
            }

            riot_clocks += 1;
            let riot_access = decode.target == Target::Riot;
            if riot_access {
                self.bus.riot.clock_run(riot_clocks, swcha);
                riot_clocks = 0;
            }
            let data = self.transfer_cpu(decode, proposal, end - Clock::MASTER_PERIOD);
            if !read {
                if riot_access {
                    swcha = self.bus.swcha();
                } else if decode.target == Target::Cart && windows.is_some() {
                    windows = self.bus.cart.sally_rom_windows();
                }
            }
            self.complete_batch_cycle(proposal.id, data);
            at = end;
        }
    }

    #[inline]
    fn complete_batch_cycle(&mut self, id: u64, data: u8) {
        // Connector IRQ sources are absent on entry. A DLI from the
        // preceding boundary is sampled once, at the strobe of this cycle.
        let lines = Lines {
            nmi_low: core::mem::take(&mut self.board.nmi_edge),
            ..Lines::default()
        };
        self.cpu
            .complete_uninterrupted(id, data, lines, GrantPins::RELEASED)
            .expect("uninterrupted Sally cycle");
    }

    fn batch_held(&mut self, limit: u64, clock: &mut Calendar, mut slot: CpuSlot, swcha: u8) {
        let period = slot.end - slot.grant;
        let effect = if clock.cpu == slot.end {
            slot.effect() + period
        } else {
            slot.effect()
        };
        let ticks_before = |first| {
            (limit - 1)
                .checked_sub(first)
                .map_or(0, |ticks| 1 + ticks / period)
        };
        let grants = ticks_before(slot.end);
        let effects = ticks_before(effect);
        self.bus.riot.clock_run(effects, swcha);
        // All the denied phases sample identical pins with no connector
        // clock. The MARIA release and DLI both sit outside this interval.
        let nmi = core::mem::take(&mut self.board.nmi_edge);
        self.hold_pins(nmi);
        slot.end += grants * period;
        slot.grant += grants * period;
        self.board.slot = Some(slot);
        clock.cpu = slot.end.min(effect + effects * period);
    }

    fn batch_finish(
        &mut self,
        at: u64,
        clock: &mut Calendar,
        video: bool,
        output: &mut Option<&mut dyn FrameSink>,
    ) {
        self.batch_maria_to(at, video, output);
        self.batch_tia_video_to(at, clock, video, output);
        self.batch_tia_audio_to(at, clock);
        self.integrate_audio(at, None, output);
        self.raster_boundary(at);
    }

    fn batch_maria_to(&mut self, at: u64, video: bool, output: &mut Option<&mut dyn FrameSink>) {
        let end = at.div_ceil(DOT);
        if self.maria.next_dot() == end {
            return;
        }
        let selected = !self.bus.control.tia_video();
        self.board.maria_selected |= selected;
        let fallback = self.bus.control.fallback();
        if video
            && (!fallback || selected)
            && let Some(sink) = output.as_deref_mut()
        {
            let mut codes = [PixelCode(0); LINE_DOTS as usize];
            let bank = usize::from(self.maria.display_bank()) * LINE_CELLS;
            let cells = (&self.line_ram.bytes()[bank..bank + LINE_CELLS])
                .try_into()
                .expect("displayed Line RAM bank");
            while self.maria.next_dot() < end {
                let start = self.maria.next_dot();
                let beam = self.maria.beam();
                let count = u64::from(LINE_DOTS - beam.dot).min(end - start);
                let span = &mut codes[..usize::try_from(count).unwrap_or_default()];
                if fallback {
                    span.fill(video::pixel(ColourCode::BLANK));
                } else {
                    self.maria.render_quiet(cells, beam, span, video::pixel);
                }
                sink.a7800_raster(
                    (start - u64::from(beam.dot)) * DOT,
                    Span {
                        raster: beam.line,
                        start: start * DOT,
                        period: DOT,
                    },
                    span,
                    selected,
                );
                self.maria.skip_quiet(start + count);
            }
        } else {
            self.maria.skip_quiet(end);
        }
    }

    fn batch_maria_dot(&mut self, at: u64, video: bool, output: &mut Option<&mut dyn FrameSink>) {
        if self.maria.next_dot() % u64::from(LINE_DOTS) != u64::from(DMA_DOT) {
            self.batch_maria_to(at + 1, video, output);
            return;
        }
        let mut sample = None;
        assert!(self.line_ram.update(0, 2 * LINE_CELLS, |ram| {
            sample = self
                .maria
                .emit_dot_in(ram.try_into().expect("board Line RAM"));
        }));
        let mut sample = sample.expect("a grant follows the dot");
        let selected = !self.bus.control.tia_video();
        self.board.maria_selected |= selected;
        let fallback = self.bus.control.fallback();
        if fallback {
            sample.code = ColourCode::BLANK;
        }
        if video
            && (!fallback || selected)
            && let Some(sink) = output.as_deref_mut()
        {
            video::emit(sink, at, sample, selected);
        }
    }

    fn batch_dma(&mut self, at: u64) {
        let mut memory = self.bus.dma_memory(self.maria.read_register(8), at);
        assert!(self.line_ram.update(0, 2 * LINE_CELLS, |ram| {
            let ram: &mut PackedLineRam = ram.try_into().expect("board Line RAM");
            loop {
                match self.maria.step_dma_in(ram, &mut memory) {
                    DmaStep::Read(..) => {}
                    DmaStep::Complete(_) => break,
                    DmaStep::Inactive => unreachable!("drain requires a granted MARIA pass"),
                }
            }
        }));
    }

    fn batch_tia_video_to(
        &mut self,
        at: u64,
        clock: &mut Calendar,
        video: bool,
        output: &mut Option<&mut dyn FrameSink>,
    ) {
        if clock.tia_video >= at {
            return;
        }
        let clocks = (at - clock.tia_video).div_ceil(COLOUR);
        let selected = self.bus.control.tia_video();
        self.board.tia_selected |= selected;
        let mut sink = output.as_deref_mut().filter(|_| video);
        self.bus.tia.video.run_clock_starts(
            clock.tia_video,
            COLOUR,
            clocks,
            top_tia::Revision::default(),
            |start, raster, x, codes| {
                if let Some(sink) = &mut sink {
                    sink.a7800_raster(
                        start - u64::from(x) * COLOUR,
                        Span {
                            raster,
                            start,
                            period: COLOUR,
                        },
                        codes,
                        selected,
                    );
                }
            },
        );
        clock.tia_video += clocks * COLOUR;
    }

    fn batch_tia_audio_to(&mut self, at: u64, clock: &mut Calendar) {
        if clock.tia_audio < at {
            let clocks = (at - clock.tia_audio).div_ceil(COLOUR);
            self.bus.tia.audio.run(clocks, None, |_, _| {});
            clock.tia_audio += clocks * COLOUR;
        }
    }
}
