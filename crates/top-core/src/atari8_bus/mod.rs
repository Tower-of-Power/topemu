// SPDX-License-Identifier: MPL-2.0
//! Shared SALLY/ANTIC bus arbiter and its per-pass GTIA and POKEY staging.
//!
//! This module lives temporarily in the kernel so both assemblies can share
//! one scheduler while the first board still lives here. It leaves the kernel
//! in the PR that moves that assembly out.
//!
//! Each opening completes the prior CPU sample before arbitration. A granted
//! transfer effects once at phi2, with GTIA reads seeing the odd colour first.
//! Cuts are exclusive. The board retains the slot phase and any pending CPU
//! receipt, while the arbiter settles all deferred chip clocks before returning.
//!
//! The board owns the address maps, pin wiring, resource table, fingerprint,
//! and observation vocabulary. See ADR-0036 and ADR-0039 for the tie orders.

use {
    crate::{Exec, Execution},
    top_6502::{AccessKind, Cpu, Direction, Lines, Proposal, Sally, Timing},
    top_antic::{Antic, Beam, DmaKind, PmDelivery, PmTarget, PreCpu, SLOTS_PER_LINE, SlotStart},
    top_bus::av::{FrameSink, PcmBatch, PixelCode, Span},
    top_gtia::{ColourClock, DmaSlot, Gtia, Resolved, Signals},
    top_pokey::Pokey,
};

/// Bounded video and PCM batches for one execution pass.
pub struct Output<'a, S: ?Sized> {
    sink: &'a mut S,
    rate: u32,
    pixels: bool,
    origin: u64,
    span: Span,
    words: [PixelCode; LINE_CLOCKS],
    clocks: usize,
    first: u64,
    frames: [[i16; 2]; 64],
    samples: usize,
}

impl<'a, S: FrameSink + ?Sized> Output<'a, S> {
    fn new(sink: &'a mut S, period: u64, rate: u32) -> Self {
        Self {
            pixels: sink.wants_pixels(),
            sink,
            rate,
            origin: 0,
            span: Span {
                raster: 0,
                start: 0,
                period,
            },
            words: [PixelCode(0); LINE_CLOCKS],
            clocks: 0,
            first: 0,
            frames: [[0; 2]; 64],
            samples: 0,
        }
    }

    #[must_use]
    pub const fn wants_pixels(&self) -> bool {
        self.pixels
    }

    pub fn pixel(&mut self, raster: u16, origin: u64, at: u64, code: PixelCode) {
        if !self.pixels {
            return;
        }
        let count = self.clocks as u64;
        if self.origin != origin
            || self.span.raster != raster
            || self.clocks == LINE_CLOCKS
            || self.span.start + count * self.span.period != at
        {
            self.flush_video();
        }
        if self.clocks == 0 {
            self.origin = origin;
            self.span.raster = raster;
            self.span.start = at;
        }
        self.words[self.clocks] = code;
        self.clocks += 1;
    }

    pub fn pixels(&mut self, raster: u16, origin: u64, at: u64, words: &[PixelCode]) {
        if !self.pixels || words.is_empty() {
            return;
        }
        // Use the scalar entry point for the span boundary and first word.
        self.pixel(raster, origin, at, words[0]);
        let end = self.clocks + words.len() - 1;
        self.words[self.clocks..end].copy_from_slice(&words[1..]);
        self.clocks = end;
    }

    pub fn pcm(&mut self, index: u64, pcm: [i16; 2]) {
        if self.samples == 0 {
            self.first = index;
        }
        self.frames[self.samples] = pcm;
        self.samples += 1;
        if self.samples == self.frames.len() {
            self.flush_pcm();
        }
    }

    fn flush_video(&mut self) {
        if self.clocks != 0 {
            self.sink
                .raster_span(self.origin, self.span, &self.words[..self.clocks]);
            self.clocks = 0;
        }
    }

    fn flush_pcm(&mut self) {
        if self.samples != 0 {
            self.sink.pcm(PcmBatch {
                first: self.first,
                rate: self.rate,
                frames: &self.frames[..self.samples],
            });
            self.samples = 0;
        }
    }

    fn finish(&mut self) {
        self.flush_video();
        self.flush_pcm();
    }
}

/// Number of paired-pixel colour clocks in one ANTIC line.
pub const LINE_CLOCKS: usize = 2 * SLOTS_PER_LINE as usize;

/// Arbitration result retained by the board between the slot's two edges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Closed,
    Dma,
    Rdy,
    Granted,
    Reset,
}

/// Board wiring and policy used by the shared slot scheduler.
///
/// A board constructs its own execution pass with its resource table, time
/// domain and fingerprint. The scheduler uses local ticks throughout. Bus
/// callbacks receive the real edge, so CPU and ANTIC can have distinct maps,
/// strobes, and retention. A held read must use a pure peek.
pub trait Board {
    const COLOUR_TICKS: u64;
    const SLOT_TICKS: u64 = 2 * Self::COLOUR_TICKS;
    const PCM_RATE: u32;
    const CPU_MASTER: u8;

    type Select: Copy;
    type Completion;

    fn cpu(&mut self) -> &mut Cpu<Sally>;
    fn antic(&mut self) -> &mut Antic;
    fn gtia(&mut self) -> &mut Gtia;
    fn pokey(&mut self) -> &mut Pokey;
    fn lines(&self) -> Lines;

    fn next_half(&self) -> u64;
    fn set_next_half(&mut self, at: u64);
    fn phase(&self) -> Phase;
    fn set_phase(&mut self, phase: Phase);
    fn shared_bus(&self) -> u8;
    fn clear_held_read(&mut self);
    fn has_held_read(&self) -> bool;
    fn peek_held_read(&mut self, address: u16);
    fn drive_held_read(&mut self);

    fn next_input(&self) -> u64;
    /// Apply one due input in ordinal order. Return whether POT drive changed.
    fn apply_input(&mut self) -> bool;
    fn drive_pots(&mut self, at: u64);

    /// Earliest independent pin deadline, or `u64::MAX` if there is none.
    fn next_pin_edge(&self) -> u64 {
        u64::MAX
    }

    /// Close integration on the old levels before applying any inputs.
    fn begin_edge(&mut self, _at: u64, _output: &mut Output<'_, impl FrameSink + ?Sized>) {}

    /// Service a due pin deadline outside phi2, after same-tick host inputs.
    fn service_pins(&mut self, _at: u64, _output: &mut Output<'_, impl FrameSink + ?Sized>) {}

    /// Resolve incoming pin edges at phi2 before POKEY's whole clock.
    /// This also services any independent deadline falling exactly at phi2.
    fn before_pokey(&mut self, _at: u64, _output: &mut Output<'_, impl FrameSink + ?Sized>) {}

    /// Publish drive and mapping changes after the transfer and bus sample.
    /// Resolve any reply and final IRQ level before the arbiter samples lines.
    fn after_transfer(&mut self, _at: u64, _output: &mut Output<'_, impl FrameSink + ?Sized>) {}

    /// Whether this board may fuse two otherwise ordinary edges. Enable
    /// only when skipping the split-path pin hooks preserves their effects.
    fn can_coalesce(&self) -> bool {
        false
    }

    fn reset_pending(&self) -> bool;

    /// Opening-edge reset wiring, after settling deferred clocks on reset.
    /// A board may request an ANTIC RNMI here before ANTIC opens the slot.
    fn step_reset(&mut self, at: u64);

    fn cpu_select(&self, address: u16, direction: Direction) -> Self::Select;
    fn antic_select(&self, address: u16) -> Self::Select;
    fn is_gtia(selected: Self::Select) -> bool;
    fn is_pokey(selected: Self::Select) -> bool;
    fn needs_eager_audio(selected: Self::Select, address: u16, direction: Direction) -> bool;

    fn cpu_bus(
        &mut self,
        at: u64,
        selected: Self::Select,
        address: u16,
        direction: Direction,
    ) -> u8;
    fn observed_cpu_bus<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        at: u64,
        beam: Beam,
        selected: Self::Select,
        request: Proposal,
    ) -> u8;
    fn dma_read<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        at: u64,
        selected: Self::Select,
        address: u16,
        kind: Option<DmaKind>,
    );
    /// Supply the bus sample for an unaddressed refresh.
    fn refresh(&mut self, _at: u64) {}
    fn field_cut(&mut self);

    fn clock_pokey(&mut self);
    /// Whether the board's input drive permits deferring POKEY clocks.
    fn can_defer_audio(&self) -> bool {
        false
    }
    fn audio_edge(&mut self, at: u64, output: &mut Output<'_, impl FrameSink + ?Sized>);
    fn audio_batch(
        &mut self,
        first: u64,
        clocks: u16,
        output: &mut Output<'_, impl FrameSink + ?Sized>,
    );

    fn pack_colour(colour: ColourClock) -> PixelCode;
    fn video_clock(
        &mut self,
        beam: Beam,
        x: u8,
        resolved: Resolved,
        output: &mut Output<'_, impl FrameSink + ?Sized>,
    );
    fn video_clocks(
        &mut self,
        origin: u64,
        raster: u16,
        at: u64,
        words: &[PixelCode],
        held: Option<ColourClock>,
        output: &mut Output<'_, impl FrameSink + ?Sized>,
    );
    fn finish_output(&mut self, cut: u64, output: &mut Output<'_, impl FrameSink + ?Sized>);

    fn capture_opening(&mut self, _start: SlotStart, _pm: Option<PmDelivery>) {}
    fn capture_an(&mut self, _an: u8) {}

    fn before_cpu_complete(&self) -> Self::Completion;
    fn after_cpu_complete<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        at: u64,
        beam: Beam,
        completion: Self::Completion,
    );
    fn observe_timing<X: Exec>(
        &self,
        run: &mut Execution<'_, X>,
        at: u64,
        beam: Beam,
        odd: bool,
        reset: bool,
    );
    fn observe_reset<X: Exec>(&self, run: &mut Execution<'_, X>, at: u64);
    fn observe_opening<X: Exec>(
        &self,
        run: &mut Execution<'_, X>,
        at: u64,
        beam: Beam,
        nmi: bool,
        kind: Option<DmaKind>,
    );
    fn observe_slot_owner<X: Exec>(&self, run: &mut Execution<'_, X>, at: u64, beam: Beam);
    fn observe_insn<X: Exec>(
        &self,
        run: &mut Execution<'_, X>,
        at: u64,
        beam: Beam,
        request: Proposal,
    );
    fn observe_before<X: Exec>(
        &self,
        run: &mut Execution<'_, X>,
        at: u64,
        beam: Beam,
        request: Proposal,
    );
    fn observe_colour<X: Exec>(&self, run: &mut Execution<'_, X>, beam: Beam, x: u8, signals: u32);
    fn observe_audio<X: Exec>(&self, run: &mut Execution<'_, X>, at: u64);
}

struct Arbiter<'a, B> {
    board: &'a mut B,
    audio: LazyAudio,
    video: LazyVideo,
}

/// Advance board edges strictly before the current execution stop bound.
/// All deferred GTIA and POKEY work is settled before delivering the cut.
pub fn run_output<B: Board, X: Exec>(
    board: &mut B,
    run: &mut Execution<'_, X>,
    sink: &mut (impl FrameSink + ?Sized),
) {
    Arbiter {
        board,
        audio: LazyAudio::default(),
        video: LazyVideo::EMPTY,
    }
    .run_output(run, sink);
}

impl<B: Board> Arbiter<'_, B> {
    fn run_output<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        sink: &mut (impl FrameSink + ?Sized),
    ) {
        let mut output = Output::new(sink, B::COLOUR_TICKS, B::PCM_RATE);
        loop {
            let mut input = self.board.next_input();
            let pins = self.board.next_pin_edge();
            let at = self.board.next_half().min(input).min(pins);
            if at >= run.stop_at() {
                break;
            }
            let try_granted = !X::OBSERVED
                && at + B::COLOUR_TICKS < run.stop_at().min(input).min(pins)
                && self.board.phase() == Phase::Closed
                && self.board.can_coalesce();
            let bus = self.board.shared_bus();
            if try_granted && let Some(an) = self.board.antic().open_ready_slot(bus) {
                self.granted_slot(at, an, &mut output);
                continue;
            }
            if X::OBSERVED {
                run.note_executed(at);
            }
            self.board.begin_edge(at, &mut output);
            let mut pot_inputs_changed = false;
            while input == at {
                if !X::OBSERVED {
                    self.video.settle(self.board, &mut output);
                    self.settle_audio(&mut output);
                }
                pot_inputs_changed |= self.board.apply_input();
                input = self.board.next_input();
            }
            let clock_due = self.board.next_half() == at;
            if clock_due && at % B::SLOT_TICKS != 0 {
                if self.board.next_pin_edge() == at {
                    self.video.settle(self.board, &mut output);
                    self.settle_audio(&mut output);
                }
                self.transfer(run, at, pot_inputs_changed, &mut output);
            } else {
                if self.board.next_pin_edge() == at {
                    self.video.settle(self.board, &mut output);
                    self.settle_audio(&mut output);
                    self.board.service_pins(at, &mut output);
                }
                if pot_inputs_changed {
                    self.board.drive_pots(at);
                }
                if clock_due {
                    self.open_slot(run, at, try_granted, &mut output);
                }
            }
            if clock_due {
                if X::OBSERVED {
                    self.board.observe_audio(run, at);
                }
                if X::OBSERVED || !self.audio.deferred_current {
                    self.board.audio_edge(at, &mut output);
                }
                self.board.set_next_half(at + B::COLOUR_TICKS);
            }
        }
        if !X::OBSERVED {
            self.video.settle(self.board, &mut output);
        }
        self.settle_audio(&mut output);
        self.board.finish_output(run.stop_at(), &mut output);
        output.finish();
    }

    #[inline]
    fn granted_slot(
        &mut self,
        at: u64,
        even_an: u8,
        output: &mut Output<'_, impl FrameSink + ?Sized>,
    ) {
        // The plain ANTIC opening only touches ANTIC, so it can be checked
        // before consuming the previous CPU receipt at this same edge.
        let (address, direction) = self.board.cpu().begin_granted_slot(at);
        let beam = self.board.antic().beam();
        self.board.capture_opening(
            SlotStart {
                halt: false,
                rdy: true,
                nmi: false,
                refresh: false,
                special_address: None,
            },
            None,
        );
        self.video.clock(self.board, output, beam, false, even_an);
        self.clock_lazy_audio(at, false, output);
        self.play_audio_edge(at, output);

        let phi2 = at + B::COLOUR_TICKS;
        self.board.set_next_half(phi2);
        let selected = self.board.cpu_select(address, direction);
        let gtia = B::is_gtia(selected);
        let gtia_read = gtia && direction == Direction::Read;
        self.clock_lazy_audio(
            phi2,
            B::needs_eager_audio(selected, address, direction),
            output,
        );
        if gtia_read {
            let odd_an = self.board.antic().odd_an();
            self.video.clock(self.board, output, beam, true, odd_an);
        }
        if gtia {
            self.video.settle(self.board, output);
        }
        let data = self.board.cpu_bus(phi2, selected, address, direction);
        if !gtia_read {
            let odd_an = self.board.antic().odd_an();
            self.video.clock(self.board, output, beam, true, odd_an);
        }
        let lines = self.board.lines();
        self.finish_antic(self.board.shared_bus());
        self.board
            .cpu()
            .sample_granted_slot(at, phi2, at + B::SLOT_TICKS, data, lines);
        self.board.clear_held_read();
        self.play_audio_edge(phi2, output);
        self.board.set_next_half(at + B::SLOT_TICKS);
    }

    fn dma_read<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        at: u64,
        address: u16,
        kind: Option<DmaKind>,
        output: &mut Output<'_, impl FrameSink + ?Sized>,
    ) {
        let selected = self.board.antic_select(address);
        if !X::OBSERVED && B::is_gtia(selected) {
            self.video.settle(self.board, output);
        }
        if !X::OBSERVED && B::is_pokey(selected) {
            self.settle_audio(output);
        }
        self.board.dma_read(run, at, selected, address, kind);
    }

    fn open_slot<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        at: u64,
        tried_plain: bool,
        output: &mut Output<'_, impl FrameSink + ?Sized>,
    ) {
        let beam = self.board.antic().beam();
        self.complete_cpu(run, at, beam);
        let reset = self.step_reset(run, at, output);
        let beam = self.board.antic().beam();
        if X::OBSERVED {
            self.board.observe_timing(run, at, beam, false, reset);
        }
        let bus = self.board.shared_bus();
        let (start, pre, opening) = if !X::OBSERVED
            && !tried_plain
            && let Some((start, pre)) = self.board.antic().open_plain_slot(bus)
        {
            (start, pre, None)
        } else {
            let start = self.board.antic().begin_slot(bus);
            let opening = if X::OBSERVED {
                self.board.antic().opening_dma()
            } else {
                None
            };
            if X::OBSERVED {
                self.board
                    .observe_opening(run, at, beam, start.nmi, opening);
            }
            if start.refresh {
                self.board.refresh(at);
            }
            if let Some(address) = start.special_address {
                self.dma_read(run, at, address, opening, output);
            }
            let bus = self.board.shared_bus();
            let pre = self.board.antic().complete_pre_cpu(bus);
            (start, pre, opening)
        };
        self.board.capture_opening(start, pre.pm);
        let proposal = if start.halt {
            // ANTIC can raise an NMI that SALLY retains even with the bus
            // released. On a granted cycle recognition belongs to phi2.
            let lines = self.board.lines();
            self.board.cpu().hold_offered_cycle(lines);
            None
        } else {
            self.board.cpu().proposal()
        };
        self.even_clock(run, beam, pre, output);
        if X::OBSERVED {
            self.board.clock_pokey();
        } else {
            self.clock_lazy_audio(at, false, output);
        }
        let phase = match proposal {
            _ if start.halt => Phase::Dma,
            None => Phase::Reset,
            Some(request) if !start.rdy && request.would_read_now() => Phase::Rdy,
            Some(request) => {
                if request.kind == AccessKind::Opcode && X::OBSERVED {
                    self.board.observe_insn(run, at, beam, request);
                }
                let effect = at + B::COLOUR_TICKS;
                self.board
                    .cpu()
                    .grant(
                        request.id,
                        at,
                        Timing::timed(effect, effect, at + B::SLOT_TICKS),
                    )
                    .expect("SALLY grant follows its proposal");
                self.board.clear_held_read();
                Phase::Granted
            }
        };
        self.board.set_phase(phase);
        if X::OBSERVED && opening.is_none() {
            self.board.observe_slot_owner(run, at, beam);
        }
    }

    fn clock_transfer_audio(
        &mut self,
        at: u64,
        grant: Option<Proposal>,
        pot_inputs_changed: bool,
        output: &mut Output<'_, impl FrameSink + ?Sized>,
    ) {
        if self.board.antic().beam().cycle == 0 && output.wants_pixels() {
            // Odd AN can publish the previous raster before this edge's mix.
            self.settle_audio(output);
        }
        let eager = pot_inputs_changed
            || grant.is_some_and(|request| {
                B::needs_eager_audio(
                    self.board
                        .cpu_select(request.pin_address, request.direction),
                    request.pin_address,
                    request.direction,
                )
            });
        self.clock_lazy_audio(at, eager, output);
    }

    fn step_reset<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        at: u64,
        output: &mut Output<'_, impl FrameSink + ?Sized>,
    ) -> bool {
        let reset = self.board.reset_pending();
        if reset {
            if !X::OBSERVED {
                self.settle_audio(output);
            }
            if X::OBSERVED {
                self.board.observe_reset(run, at);
            }
            if !X::OBSERVED {
                self.video.settle(self.board, output);
            }
        }
        self.board.step_reset(at);
        reset
    }

    fn even_clock<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        beam: Beam,
        pre: PreCpu,
        output: &mut Output<'_, impl FrameSink + ?Sized>,
    ) {
        if X::OBSERVED {
            let mut seen = None;
            self.gtia_clock(
                beam,
                false,
                pre.even_an,
                pre.pm,
                output,
                Some(|signals: Signals| {
                    seen = Some(signals.pack());
                }),
            );
            if let Some(signals) = seen {
                self.board
                    .observe_colour(run, beam, 2 * beam.cycle, signals);
            }
        } else {
            if let Some(pm) = pre.pm {
                self.video.settle(self.board, output);
                self.gtia_dma(beam, pm);
            }
            self.video
                .clock(self.board, output, beam, false, pre.even_an);
        }
    }

    fn drive_held_read<X: Exec>(
        &mut self,
        address: u16,
        output: &mut Output<'_, impl FrameSink + ?Sized>,
    ) {
        // RDY leaves the address driven. Latch it once without asserting
        // the selected device's read strobe, even across intervening DMA.
        if !self.board.has_held_read() {
            if !X::OBSERVED {
                let selected = self.board.cpu_select(address, Direction::Read);
                if B::is_gtia(selected) {
                    self.video.settle(self.board, output);
                }
                if B::is_pokey(selected) {
                    self.settle_audio(output);
                }
            }
            self.board.peek_held_read(address);
        }
        self.board.drive_held_read();
    }

    #[inline]
    fn complete_cpu<X: Exec>(&mut self, run: &mut Execution<'_, X>, at: u64, beam: Beam) {
        if let Some(id) = self.board.cpu().occupied() {
            let completion = X::OBSERVED.then(|| self.board.before_cpu_complete());
            self.board
                .cpu()
                .complete(id, at)
                .expect("previous phi2 sample is due");
            if let Some(completion) = completion {
                run.note_commit(B::CPU_MASTER, at);
                self.board.after_cpu_complete(run, at, beam, completion);
            }
        }
    }

    fn transfer<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        at: u64,
        pot_inputs_changed: bool,
        output: &mut Output<'_, impl FrameSink + ?Sized>,
    ) {
        let beam = self.board.antic().beam();
        if X::OBSERVED {
            self.board.observe_timing(run, at, beam, true, false);
        }
        self.board.before_pokey(at, output);
        let grant = self.board.cpu().in_flight().map(|(request, _, _)| request);
        let selected = grant.map(|request| {
            self.board
                .cpu_select(request.pin_address, request.direction)
        });
        // The key scan sees newly accepted pins. The charge increment ends
        // at this edge with the old drive, before changing the POT inputs.
        if X::OBSERVED {
            self.board.clock_pokey();
        } else {
            self.clock_transfer_audio(at, grant, pot_inputs_changed, output);
        }
        if pot_inputs_changed {
            self.board.drive_pots(at);
        }
        if let Some(request) = grant
            && X::OBSERVED
        {
            self.board.observe_before(run, at, beam, request);
        }
        let gtia_access = selected.is_some_and(B::is_gtia);
        let gtia_read =
            gtia_access && grant.is_some_and(|request| request.direction == Direction::Read);
        if gtia_read {
            self.odd_clock(run, output);
        }
        if !X::OBSERVED && gtia_access {
            self.video.settle(self.board, output);
        }
        if let Some((request, selected)) = grant.zip(selected) {
            let byte = if X::OBSERVED {
                self.board
                    .observed_cpu_bus(run, at, beam, selected, request)
            } else {
                self.board
                    .cpu_bus(at, selected, request.pin_address, request.direction)
            };
            self.board
                .cpu()
                .effect_on(request, at, |_| byte)
                .expect("SALLY effect follows grant once");
        }
        if !gtia_read {
            self.odd_clock(run, output);
        }
        if let Some(address) = self.board.antic().playfield_address() {
            let kind = X::OBSERVED.then(|| self.board.antic().transfer_dma());
            self.dma_read(run, at, address, kind, output);
        } else if self.board.phase() == Phase::Rdy
            && let Some(request) = self.board.cpu().proposal()
        {
            self.drive_held_read::<X>(request.pin_address, output);
        }
        let bus = self.board.shared_bus();
        self.board.after_transfer(at, output);
        let lines = self.board.lines();
        if X::OBSERVED {
            self.board.antic().finish_slot(bus);
            if self.board.antic().beam().frame_cut() {
                self.board.field_cut();
            }
        } else {
            self.finish_antic(bus);
        }
        if let Some(request) = grant {
            self.board
                .cpu()
                .sample(request.id, at, lines)
                .expect("sample follows the phi2 effect");
        } else {
            // RDY waits still see phi2 pin levels. HALT may already have
            // latched the opening NMI edge and this sample preserves it.
            self.board.cpu().hold_offered_cycle(lines);
        }
        self.board.set_phase(Phase::Closed);
    }

    fn odd_clock<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        output: &mut Output<'_, impl FrameSink + ?Sized>,
    ) {
        let an = self.board.antic().odd_an();
        let beam = self.board.antic().beam();
        if !X::OBSERVED {
            self.video.clock(self.board, output, beam, true, an);
            return;
        }
        let mut seen = None;
        self.gtia_clock(
            beam,
            true,
            an,
            None,
            output,
            Some(|signals: Signals| {
                seen = Some(signals.pack());
            }),
        );
        if let Some(signals) = seen {
            self.board
                .observe_colour(run, beam, 2 * beam.cycle + 1, signals);
        }
    }

    #[inline]
    fn finish_antic(&mut self, bus: u8) {
        if !self.board.antic().finish_plain_slot() {
            self.board.antic().finish_slot(bus);
            if self.board.antic().beam().frame_cut() {
                self.board.field_cut();
            }
        }
    }

    #[inline]
    fn play_audio_edge(&mut self, at: u64, output: &mut Output<'_, impl FrameSink + ?Sized>) {
        if !self.audio.deferred_current {
            self.board.audio_edge(at, output);
        }
    }

    fn gtia_dma(&mut self, beam: Beam, pm: PmDelivery) {
        let target = match pm.target {
            PmTarget::Missiles => DmaSlot::Missiles,
            PmTarget::Player(player) => DmaSlot::Player(player),
        };
        self.board
            .gtia()
            .dma(beam.cycle, target, pm.byte, pm.odd_line);
    }

    fn gtia_clock(
        &mut self,
        beam: Beam,
        odd: bool,
        an: u8,
        pm: Option<PmDelivery>,
        output: &mut Output<'_, impl FrameSink + ?Sized>,
        tap: Option<impl FnOnce(Signals)>,
    ) {
        if let Some(pm) = pm {
            self.gtia_dma(beam, pm);
        }
        let x = 2 * beam.cycle + u8::from(odd);
        let resolved = self.board.gtia().clock_tap(x, an, tap);
        self.board.video_clock(beam, x, resolved, output);
        self.board.capture_an(an);
    }

    #[inline]
    fn clock_lazy_audio(
        &mut self,
        at: u64,
        eager: bool,
        output: &mut Output<'_, impl FrameSink + ?Sized>,
    ) {
        if eager {
            self.settle_audio(output);
        } else {
            if self.audio.remaining == 0 {
                if self.audio.owed != 0 {
                    self.flush_audio_batch(output);
                }
                // The first input clock after a split must restore the steady drive.
                if self.board.can_defer_audio() {
                    (self.audio.remaining, self.audio.quiet_prefix) =
                        self.board.pokey().constant_half_clocks();
                }
            }
            let batch = &mut self.audio;
            if batch.remaining != 0 {
                if batch.owed == 0 {
                    batch.first = at;
                }
                batch.owed += 1;
                batch.remaining -= 1;
                batch.deferred_current = true;
                return;
            }
        }
        self.board.clock_pokey();
        self.audio.deferred_current = false;
    }

    fn settle_audio(&mut self, output: &mut Output<'_, impl FrameSink + ?Sized>) {
        self.audio.remaining = 0;
        if self.audio.owed != 0 {
            self.flush_audio_batch(output);
        }
    }

    fn flush_audio_batch(&mut self, output: &mut Output<'_, impl FrameSink + ?Sized>) {
        let clocks = core::mem::take(&mut self.audio.owed);
        self.board
            .pokey()
            .advance_constant(clocks, self.audio.quiet_prefix);
        self.board.audio_batch(self.audio.first, clocks, output);
    }
}

#[derive(Default)]
struct LazyAudio {
    first: u64,
    owed: u16,
    remaining: u16,
    quiet_prefix: u16,
    // A DMA read may settle the current edge before the normal mixer call.
    deferred_current: bool,
}

struct LazyVideo {
    codes: [u8; LINE_CLOCKS],
    words: [PixelCode; LINE_CLOCKS],
    len: usize,
    origin: u64,
    raster: u16,
    x: u8,
}

impl LazyVideo {
    const EMPTY: Self = Self {
        codes: [0; LINE_CLOCKS],
        words: [PixelCode(0); LINE_CLOCKS],
        len: 0,
        origin: 0,
        raster: 0,
        x: 0,
    };

    #[inline]
    fn clock<B: Board>(
        &mut self,
        board: &mut B,
        output: &mut Output<'_, impl FrameSink + ?Sized>,
        beam: Beam,
        odd: bool,
        an: u8,
    ) {
        let x = 2 * beam.cycle + u8::from(odd);
        if self.len == 0 {
            self.origin = board.next_half() - u64::from(x) * B::COLOUR_TICKS;
            self.raster = beam.line;
            self.x = x;
        }
        self.codes[self.len] = an;
        self.len += 1;
        board.capture_an(an);
        // End at the line boundary. Clock 1 can publish the preceding raster,
        // so settle it before the audio edge to retain sink callback order.
        if usize::from(x) == LINE_CLOCKS - 1 || x == 1 {
            self.settle(board, output);
        }
    }

    fn settle<B: Board>(
        &mut self,
        board: &mut B,
        output: &mut Output<'_, impl FrameSink + ?Sized>,
    ) {
        if self.len == 0 {
            return;
        }
        // Only a held tail can leave an output word untouched.
        self.words[self.len - 1] = PixelCode(0);
        let words = &mut self.words[..self.len];
        let held = board
            .gtia()
            .clock_bulk(self.x, &self.codes[..self.len], words, B::pack_colour);
        board.video_clocks(
            self.origin,
            self.raster,
            self.origin + u64::from(self.x) * B::COLOUR_TICKS,
            words,
            held,
            output,
        );
        self.len = 0;
    }
}
