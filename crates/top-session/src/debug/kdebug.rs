// SPDX-License-Identifier: MPL-2.0
//! SGDK `KDebug` console (the Gens `KMod` guest convention).
//!
//! A 68000 word write to the VDP control port at $C00004 carries the
//! operation and its byte operand \[1]\[2].
//!
//! | Register | Word | Console operation |
//! |----------|------|-------------------|
//! | $1D | $9D00 | Halt after the write takes effect |
//! | $1E | $9Exx | Append byte xx, or finish the message when xx is zero |
//! | $1F | $9F80 | Start the timer |
//! | $1F | $9F40 | Finish the timer |
//!
//! 1. An empty SGDK alert sends no writes. `KDebug_AlertNumber` sends eight uppercase
//!    hexadecimal digits, including leading zeroes, then the same terminator \[2].
//! 2. Capture observes the applied control write. A word consumed as the
//!    second half of a VDP command has no register interpretation here.
//! 3. The console timestamps lines at the terminating write. Timer start replaces
//!    an outstanding start, and a stop without a start is silent. The elapsed
//!    time is measured between write effects in MD ticks, with seven ticks
//!    per 68000 cycle \[4]. The console displays whole cycles and the exact ticks.
//!    A 68000 reset discards the partial message and outstanding timer start.
//! 4. The SDK sends bytes with no encoding metadata. The console displays
//!    UTF-8 lossily, splits at LF, and limits the message prefix to 4096 bytes.
//!
//! ## Known unknowns
//!
//! U-0962 tracks the physical behavior of these register numbers. The
//! observer leaves the existing VDP decode and effects alone.
//!
//! ## References
//!
//! The SGDK sources establish the guest writes with high confidence.
//!
//! 1. SGDK v2.11, `inc/kdebug.h:14–18` (public API).
//! 2. SGDK v2.11, `src/kdebug.s:22–24, 30–45, 53–93, 99–109` (bus traffic).
//! 3. <https://stephane-d.github.io/SGDK/kdebug_8h.html> (generated API docs).
//! 4. `crates/top-core/src/md/mod.rs:58` (68000 clock).

use alloc::{collections::VecDeque, format, sync::Arc, vec, vec::Vec};
use core::cell::RefCell;
use top_core::{
    Flow, Observer, ProbeEvent, Rewind, RuleMatch, Time,
    observe::{
        ControlWrite, Detail, InputKind, KIND_VDP_CONTROL, ObservationFact, RegisterSample,
        SOURCE_M68000, pack_occurrence,
    },
};
use top_host_api::{ConsoleLine, ConsoleView};
use top_probe::MdDebugReason;

const MAX_LINES: usize = 4096;
const MAX_MESSAGE_BYTES: usize = 4096;
const TICKS_PER_CYCLE: u64 = 7;
const HALT_RULE: u64 = 0;
type Matches = Vec<RuleMatch<MdDebugReason>>;

#[derive(Clone, Default)]
struct Decoder {
    bytes: Vec<u8>,
    truncated: bool,
    start: Option<Time>,
}

#[derive(Clone, Default)]
struct Log {
    lines: VecDeque<ConsoleLine>,
    dropped: u64,
}

impl Log {
    fn push(&mut self, line: ConsoleLine) {
        if self.lines.len() == MAX_LINES {
            self.lines.pop_front();
            self.dropped = self.dropped.saturating_add(1);
        }
        self.lines.push_back(line);
    }
}

#[derive(Default)]
pub(super) struct Console {
    decoder: Decoder,
    log: Log,
}

impl Console {
    pub(super) fn view(&self) -> ConsoleView {
        ConsoleView {
            enabled: true,
            lines: self.log.lines.iter().cloned().collect(),
            dropped: self.log.dropped,
        }
    }

    pub(super) fn clear(&mut self) {
        self.log = Log::default();
    }

    pub(super) fn new_history(&mut self) {
        *self = Self::default();
    }

    pub(super) fn begin(&self) -> Pass {
        Pass {
            decoder: self.decoder.clone(),
            log: None,
            halt: None,
        }
    }

    pub(super) fn retain(&mut self, pass: Pass) {
        self.decoder = pass.decoder;
        let Some(log) = pass.log.map(Arc::unwrap_or_clone) else {
            return;
        };
        self.log.dropped = self.log.dropped.saturating_add(log.dropped);
        for line in log.lines {
            self.log.push(line);
        }
    }
}

#[derive(Clone)]
pub(super) struct Pass {
    decoder: Decoder,
    // A replay mark shares completed lines with its pass until another
    // line arrives. The decoder and earliest halt have independent marks.
    log: Option<Arc<Log>>,
    halt: Option<(Time, u64)>,
}

impl Pass {
    fn write(&mut self, at: Time, word: u16, occurrence: u64) {
        match word {
            0x9d00 => {
                if self.halt.is_none_or(|(old, _)| at.edge < old.edge) {
                    self.halt = Some((at, occurrence));
                }
            }
            0x9e00 => self.finish_message(at),
            0x9e01..=0x9eff => {
                if self.decoder.bytes.len() < MAX_MESSAGE_BYTES {
                    self.decoder.bytes.push(word.to_le_bytes()[0]);
                } else {
                    self.decoder.truncated = true;
                }
            }
            0x9f80 => self.decoder.start = Some(at),
            0x9f40 => {
                if let Some(start) = self.decoder.start.take()
                    && let Some(ticks) = at.edge.checked_sub(start.edge)
                {
                    self.line(
                        at,
                        &format!(
                            "Timer: {} 68000 cycles ({ticks} MD ticks)",
                            ticks / TICKS_PER_CYCLE
                        ),
                    );
                }
            }
            _ => {}
        }
    }

    fn line(&mut self, at: Time, text: &str) {
        Arc::make_mut(self.log.get_or_insert_with(Default::default)).push(ConsoleLine {
            at,
            text: text.into(),
        });
    }

    fn finish_message(&mut self, at: Time) {
        if self.decoder.bytes.is_empty() {
            return;
        }
        let mut bytes = core::mem::take(&mut self.decoder.bytes);
        let text = alloc::string::String::from_utf8_lossy(&bytes);
        let mut lines = text.split_terminator('\n').peekable();
        while let Some(line) = lines.next() {
            let line = line.strip_suffix('\r').unwrap_or(line);
            if self.decoder.truncated && lines.peek().is_none() {
                self.line(at, &format!("{line} … [message truncated]"));
            } else {
                self.line(at, line);
            }
        }
        self.decoder.truncated = false;
        bytes.clear();
        self.decoder.bytes = bytes;
    }
}

pub(super) struct ConsoleObserver<'a, O> {
    base: &'a mut O,
    pass: RefCell<&'a mut Pass>,
}

impl<'a, O> ConsoleObserver<'a, O> {
    pub(super) fn new(base: &'a mut O, pass: &'a mut Pass) -> Self {
        Self {
            base,
            pass: pass.into(),
        }
    }
}

impl<O: Rewind> Rewind for ConsoleObserver<'_, O> {
    type Mark = (O::Mark, Pass);

    fn mark(&mut self) -> Self::Mark {
        (self.base.mark(), (**self.pass.get_mut()).clone())
    }

    fn rewind(&mut self, mark: &Self::Mark) {
        self.base.rewind(&mark.0);
        (**self.pass.get_mut()).clone_from(&mark.1);
    }
}

impl<O: Observer<Reason = Matches>> Observer for ConsoleObserver<'_, O> {
    type Reason = Matches;
    const ENABLED: bool = true;
    const MD_EVENTS: bool = true;
    const RULE_EVENTS: bool = true;
    const MD_BYTES: bool = O::MD_BYTES;
    const BUS_PROBES: u8 = O::BUS_PROBES;
    const BUS_STREAMS: bool = O::BUS_STREAMS;
    const VDP_DMA_FIFO: bool = O::VDP_DMA_FIFO;
    fn wants_vdp_fifo(&self) -> bool {
        self.base.wants_vdp_fifo()
    }
    fn md_vdp_fifo(&self, event: top_core::VdpFifoEvent) {
        self.base.md_vdp_fifo(event);
    }
    const VDP_RASTER: bool = O::VDP_RASTER;
    fn wants_vdp_raster(&self) -> bool {
        self.base.wants_vdp_raster()
    }
    fn md_vdp_raster(&self, event: top_core::av::md_raster::MdRasterEvent) {
        self.base.md_vdp_raster(event);
    }
    const BUS_IRQ_TELEMETRY: bool = O::BUS_IRQ_TELEMETRY;
    fn wants_bus_irq(&self) -> bool {
        self.base.wants_bus_irq()
    }
    fn md_bus_irq(&self, event: top_core::BusIrqEvent) {
        self.base.md_bus_irq(event);
    }
    const MD_RAM_WRITES: bool = O::MD_RAM_WRITES;
    const STACK_BOUNDARIES: bool = O::STACK_BOUNDARIES;

    fn md_fact(&self, fact: ObservationFact) {
        if fact.kind == KIND_VDP_CONTROL
            && fact.source == SOURCE_M68000
            && let Detail::Control {
                word,
                result: ControlWrite::Ignored | ControlWrite::Register { .. },
                ..
            } = fact.context.detail
            && let Some(beat) = fact.context.beat
            && beat.request.addr & 0x00ff_ffff == 0xc0_0004
            && beat.request.strobes() == (true, true)
        {
            let occurrence = pack_occurrence(
                fact.stage.tag(),
                fact.application_order,
                fact.slot,
                fact.subevent,
            );
            self.pass.borrow_mut().write(fact.at, word, occurrence);
        }
        self.base.md_fact(fact);
    }

    fn md_finish(
        &mut self,
        from: Time,
        until: Time,
        mut stop: impl FnMut(u16, Time, u64, u16, Matches),
    ) -> Time {
        let halt = self
            .pass
            .get_mut()
            .halt
            .filter(|(at, _)| (from.edge..until.edge).contains(&at.edge));
        let bound = halt.map_or(until, |(at, _)| Time::md(at.edge + 1));
        let cut = self.base.md_finish(from, bound, &mut stop);
        if let Some((at, occurrence)) = halt
            && cut == bound
        {
            stop(
                SOURCE_M68000,
                at,
                occurrence,
                KIND_VDP_CONTROL,
                vec![RuleMatch {
                    rule_id: HALT_RULE,
                    reason: MdDebugReason::KDebugHalt,
                }],
            );
        }
        cut
    }

    fn md_announced_handler(&self, fact: &ObservationFact) {
        self.base.md_announced_handler(fact);
    }

    fn md_instruction(&self, master: u8, start: top_core::observe::InstructionStart) {
        self.base.md_instruction(master, start);
    }

    fn md_bytes(&self, master: u8, addr: u32, bytes: &[u8]) {
        self.base.md_bytes(master, addr, bytes);
    }

    fn md_registers(&mut self, registers: Option<RegisterSample>) {
        self.base.md_registers(registers);
    }

    fn wants_pc_registers(&self, master: u8, pc: u32) -> bool {
        self.base.wants_pc_registers(master, pc)
    }

    fn md_ram_write(&mut self, write: top_core::MdRamWrite) {
        self.base.md_ram_write(write);
    }

    fn md_stack(&mut self, master: u8, event: top_core::observe::StackBoundary, bank: u16) {
        self.base.md_stack(master, event, bank);
    }

    fn event(&mut self, master: u8, event: &top_core::Event) {
        self.base.event(master, event);
    }

    fn apply(&mut self, resource: u16, event: &top_core::Apply) {
        self.base.apply(resource, event);
    }

    fn reserve(&mut self, resource: u16, event: &top_core::Reservation) {
        self.base.reserve(resource, event);
    }

    fn audio_stem(&mut self, stem: top_core::AudioStem, at: Time, level: [i16; 2]) {
        self.base.audio_stem(stem, at, level);
    }

    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Matches> {
        if matches!(
            event,
            ProbeEvent::Accept {
                master: 0,
                kind: InputKind::Reset,
                ..
            }
        ) {
            // Use the accepted edge so discovery and tie checks can rewind
            // the decoder along with the reset they observed.
            self.pass.get_mut().decoder = Decoder::default();
        }
        self.base.probe(event, resumed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_message_bytes_and_marks_truncation() {
        let mut pass = Console::default().begin();
        let at = Time::md(100);
        for _ in 0..MAX_MESSAGE_BYTES {
            pass.write(at, 0x9e61, 0);
        }
        pass.write(at, 0x9e62, 0);
        pass.write(at, 0x9e00, 0);
        let log = pass.log.unwrap();
        assert_eq!(log.lines.len(), 1);
        assert_eq!(
            log.lines[0].text.as_ref(),
            format!("{} … [message truncated]", "a".repeat(MAX_MESSAGE_BYTES))
        );
    }

    #[test]
    fn replaces_invalid_utf8_and_splits_embedded_lf() {
        let mut console = Console::default();
        let mut pass = console.begin();
        for (edge, byte) in (0..).zip(*b"a\xff\nb\r\n\0") {
            pass.write(Time::md(edge), 0x9e00 | u16::from(byte), 0);
        }
        console.retain(pass);
        let view = console.view();
        let lines: Vec<_> = view
            .lines
            .iter()
            .map(|line| (line.at.edge, line.text.as_ref()))
            .collect();
        assert_eq!(lines, [(6, "a�"), (6, "b")]);
    }

    #[test]
    fn timer_ignores_absent_start_and_backwards_ticks() {
        let mut pass = Console::default().begin();
        pass.write(Time::md(8), 0x9f40, 0);
        assert!(pass.log.is_none());
        pass.write(Time::md(10), 0x9f80, 0);
        pass.write(Time::md(9), 0x9f40, 0);
        assert!(pass.log.is_none());
        assert!(pass.decoder.start.is_none());
    }

    #[test]
    fn bounded_log_counts_lines_lost_in_the_pass_and_on_publication() {
        let mut console = Console::default();
        for count in [2, MAX_LINES + 3] {
            let mut pass = console.begin();
            for index in 0..count {
                pass.line(Time::md(index as u64), "line");
            }
            console.retain(pass);
        }
        let view = console.view();
        assert_eq!(view.dropped, 5);
        assert_eq!(view.lines.len(), MAX_LINES);
        assert_eq!(view.lines[0].at, Time::md(3));
        assert_eq!(view.lines[MAX_LINES - 1].at, Time::md(MAX_LINES as u64 + 2));
    }
}
