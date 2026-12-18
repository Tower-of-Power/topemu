// SPDX-License-Identifier: MPL-2.0
//! The Atari 2600 event viewer: chip accesses on the beam grid and the cycle
//! budget of each line (ADR-0020, ADR-0013).
//!
//! # What it records
//!
//! Every bus cycle that reaches the TIA, every cycle that reaches the RIOT's I/O
//! ports and timer (its RAM does not count) and every cartridge access that can
//! be a bank-switch hotspot. Each record carries the beam position at which the
//! chip sees it, the instruction that issued it, the 13-bit bus address and the
//! byte. Alongside the records the capture counts, for each line, the CPU cycles
//! that ran and whether the program wrote WSYNC, which gives the budget of the
//! line (76 cycles on an ordinary line) and of each region.
//!
//! # Beam position
//!
//! The collector sees only bus cycles, so it keeps its own line counter. It is
//! seeded from the machine at every cut (the line, the colour clock and the end
//! of the line, which a pending RSYNC strobe moves), counts lines of 228 colour
//! clocks and shortens the line on an RSYNC strobe the way the board does: the
//! line ends three colour clocks after the bus boundary that follows the write.
//! The position of an access is the colour clock at the end of its CPU cycle, the
//! first clock on which the TIA applies a write; a cycle belongs to the line in
//! which its bus effect falls, so a write in the last cycle of a line is counted
//! in that line's budget and plotted on clock 0 of the next.
//!
//! A line's region is read at colour clock 68, where the picture would start: it
//! is VSYNC while the VSYNC pin is on, the kernel while VBLANK is off, and
//! otherwise VBLANK before the first kernel line of the field and overscan after.
//!
//! # Cartridge hotspots
//!
//! The collector does not know the mapper. The board reports a bank switch for
//! the cycle in which the cartridge's mapped banks change (`CycleFact::BankSwitch`,
//! from a comparison of the cartridge's windows around the access), and the
//! collector uses it as the attribution. A cycle that switches is an event,
//! whatever its address: on a cartridge address or the stack page (FE) it is a
//! `Cartridge` event, and a hotspot that decodes to a chip (3F and 3E at
//! `$3E`/`$3F`, UA at `$0220`/`$0240`, 0840 at `$0800`/`$0840`: all TIA decode,
//! A12 and A7 low) is the chip's event at its raw address with `bank_switch` set. A
//! hotspot access that leaves the map as it was (a read of the hotspot of the
//! bank that is already mapped) is not an event. Delayed switches (FE, WD, the
//! Supercharger) are attributed to the cycle in which the map changes.
//!
//! # Cost and determinism
//!
//! Capture is opt-in. While it is on the session takes the observed path, as it
//! does for a rule, and asks the board for its cycle facts. Nothing of either
//! exists in Play. The collector only reads the cycles it is shown, so it never
//! alters emulation, and a pass the scheduler discards rewinds it.

use alloc::{collections::VecDeque, vec::Vec};
use top_core::{
    CycleKind, ProbeEvent, Time,
    a2600::{COLOUR_TICKS, CPU_TICKS, LINE_TICKS},
};
use top_host_api::{
    A2600Event, A2600EventField, A2600EventTarget, A2600EventsView, A2600LineBudget, A2600Region,
    MAX_A2600_FIELD_EVENTS,
};

const FINALIZED_FIELDS: usize = 2;
/// Lines a field can show: 675 wraps end it.
const MAX_LINES: usize = 700;
/// The colour clock at which the picture starts.
const PICTURE_CLOCK: u64 = 68;
const BUS_MASK: u32 = 0x1fff;

const _: () = assert!(
    (FINALIZED_FIELDS + 1) * MAX_A2600_FIELD_EVENTS * size_of::<A2600Event>() <= 8 * 1024 * 1024
);

/// What the TIA pins say at some moment.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Pins {
    pub(crate) vsync: bool,
    pub(crate) blank: bool,
}

/// One line as the collector has seen it so far.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct LineRec {
    line: u16,
    /// The tick at which the line began, which is before the field's first cut
    /// when the field opens mid-line.
    start: u64,
    /// The pins at colour clock 68, once the line has reached it.
    pins: Option<Pins>,
    clocks: Option<u16>,
    cycles: u16,
    wsync: bool,
}

/// The open line and the tick it ends at.
#[derive(Clone, Copy, Debug)]
struct Beam {
    rec: LineRec,
    end: u64,
    pins: Pins,
}

impl Beam {
    fn close(&mut self, lines: &mut Vec<LineRec>) {
        let mut rec = self.rec;
        rec.pins.get_or_insert(self.pins);
        rec.clocks = u16::try_from((self.end - rec.start) / COLOUR_TICKS).ok();
        if lines.len() < MAX_LINES {
            lines.push(rec);
        }
        self.rec = LineRec {
            line: rec.line.saturating_add(1),
            start: self.end,
            pins: None,
            clocks: None,
            cycles: 0,
            wsync: false,
        };
        self.end = self.end.saturating_add(LINE_TICKS);
    }

    /// Close every line that ends at or before `tick`.
    fn advance(&mut self, tick: u64, lines: &mut Vec<LineRec>) {
        while tick >= self.end {
            // A long gap that nothing can explain must not spin: past the line
            // limit the counter only moves.
            if lines.len() >= MAX_LINES {
                let skipped = (tick - self.end) / LINE_TICKS + 1;
                self.rec.line = self
                    .rec
                    .line
                    .saturating_add(u16::try_from(skipped).unwrap_or(u16::MAX));
                self.rec.start = self.end + (skipped - 1) * LINE_TICKS;
                self.end = self.rec.start + LINE_TICKS;
                return;
            }
            self.close(lines);
        }
    }
}

/// What a pass of the collector hands to the log.
#[derive(Default)]
pub(crate) struct Pass {
    events: Vec<A2600Event>,
    lines: Vec<LineRec>,
    lost: u64,
    /// The instruction that issued the last cycle, for the next pass.
    pub(crate) pc: u32,
    /// The TIA pins after the last cycle of the pass.
    pins: Option<Pins>,
    /// The console was powered off and on during the pass, which restarts the
    /// beam: the counter this collector was seeded with no longer holds.
    pub(crate) power_cycled: bool,
}

/// The collector of one armed pass.
pub(crate) struct Capture {
    beam: Beam,
    pc: u32,
    /// The board said the cycle about to be shown changed the cartridge's banks.
    switch: bool,
    capacity: usize,
    pass: Pass,
}

/// What a rewind restores.
#[derive(Clone, Copy)]
pub(crate) struct Mark {
    beam: Beam,
    pc: u32,
    events: usize,
    lines: usize,
    lost: u64,
    power_cycled: bool,
    switch: bool,
}

/// Where the machine stands at a cut, for seeding a pass.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Seed {
    pub(crate) line: u16,
    /// The tick of colour clock 0 of the line the cut is in.
    pub(crate) start: u64,
    pub(crate) position: u16,
    pub(crate) end: u64,
    pub(crate) pins: Pins,
}

impl Capture {
    pub(crate) fn new(seed: Seed, pc: u32, capacity: usize) -> Self {
        Self {
            beam: Beam {
                rec: LineRec {
                    line: seed.line,
                    start: seed.start,
                    pins: (u64::from(seed.position) >= PICTURE_CLOCK).then_some(seed.pins),
                    clocks: None,
                    cycles: 0,
                    wsync: false,
                },
                end: seed.end,
                pins: seed.pins,
            },
            pc,
            switch: false,
            capacity,
            pass: Pass::default(),
        }
    }

    pub(crate) fn mark(&self) -> Mark {
        Mark {
            beam: self.beam,
            pc: self.pc,
            events: self.pass.events.len(),
            lines: self.pass.lines.len(),
            lost: self.pass.lost,
            power_cycled: self.pass.power_cycled,
            switch: self.switch,
        }
    }

    /// A power input reached the machine in this pass.
    pub(crate) fn power_cycled(&mut self) {
        self.switch = false;
        self.pass.power_cycled = true;
    }

    /// The cartridge changed its mapped banks in the cycle that the next probe
    /// event completes.
    pub(crate) fn bank_switch(&mut self) {
        self.switch = true;
    }

    pub(crate) fn rewind(&mut self, mark: &Mark) {
        self.beam = mark.beam;
        self.pc = mark.pc;
        self.switch = mark.switch;
        self.pass.events.truncate(mark.events);
        self.pass.lines.truncate(mark.lines);
        self.pass.lost = mark.lost;
        self.pass.power_cycled = mark.power_cycled;
    }

    /// Read one probe event. Only instruction starts and completed cycles matter.
    pub(crate) fn observe(&mut self, event: &ProbeEvent) {
        match *event {
            ProbeEvent::Insn { pc, .. } => self.pc = pc,
            ProbeEvent::After {
                addr,
                data,
                kind,
                at,
                ..
            } => self.cycle(addr, data, kind, at),
            _ => {}
        }
    }

    fn cycle(&mut self, addr: u32, data: u32, kind: CycleKind, at: u64) {
        self.beam.advance(at, &mut self.pass.lines);
        self.beam.rec.cycles = self.beam.rec.cycles.saturating_add(1);
        let bus = addr & BUS_MASK;
        let write = kind == CycleKind::Write;
        let switch = core::mem::take(&mut self.switch);
        let Some(target) = target(bus, switch) else {
            return;
        };
        let tia_register = (target == A2600EventTarget::Tia).then_some(bus & 0x3f);
        if write && tia_register == Some(2) {
            self.beam.rec.wsync = true;
        }
        // The write lands at the end of its cycle, which can be the next line.
        let landing = at + 1;
        self.beam.advance(landing, &mut self.pass.lines);
        let beam = &mut self.beam;
        let clock = (landing - beam.rec.start) / COLOUR_TICKS;
        if clock >= PICTURE_CLOCK && beam.rec.pins.is_none() {
            beam.rec.pins = Some(beam.pins);
        }
        let byte = u8::try_from(data & 0xff).expect("masked");
        if write && let Some(register) = tia_register {
            match register {
                0 => beam.pins.vsync = byte & 2 != 0,
                1 => beam.pins.blank = byte & 2 != 0,
                // RSYNC: the line ends three colour clocks after the bus
                // boundary that follows the strobe.
                3 => beam.end = landing + CPU_TICKS,
                _ => {}
            }
        }
        if self.pass.events.len() < self.capacity {
            self.pass.events.push(A2600Event {
                tick: at,
                line: beam.rec.line,
                clock: u16::try_from(clock).unwrap_or(u16::MAX),
                pc: self.pc,
                target,
                address: u16::try_from(bus).expect("13 bits"),
                write,
                value: byte,
                bank_switch: switch,
            });
        } else {
            self.pass.lost = self.pass.lost.saturating_add(1);
        }
    }

    /// Settle the pass at its cut: close the lines that ended and keep the open
    /// one as it stands.
    pub(crate) fn finish(mut self, cut: u64) -> Pass {
        self.beam.advance(cut, &mut self.pass.lines);
        let mut open = self.beam.rec;
        open.clocks = None;
        if self.pass.lines.len() < MAX_LINES {
            self.pass.lines.push(open);
        }
        self.pass.events.retain(|event| event.tick < cut);
        self.pass.pc = self.pc;
        self.pass.pins = Some(self.beam.pins);
        self.pass
    }
}

/// The chip a bus cycle reaches, when it is an event. A cycle that switched the
/// cartridge's banks and reaches no chip I/O belongs to the cartridge.
fn target(bus: u32, switch: bool) -> Option<A2600EventTarget> {
    let cartridge = switch.then_some(A2600EventTarget::Cartridge);
    if bus & 0x1000 != 0 {
        cartridge
    } else if bus & 0x80 == 0 {
        Some(A2600EventTarget::Tia)
    } else if bus & 0x200 != 0 {
        // The RIOT selects its I/O and timer with A9 high and its RAM with A9 low.
        Some(A2600EventTarget::Riot)
    } else {
        cartridge
    }
}

/// One retained interval of a field.
struct Interval {
    index: Option<u64>,
    start: Time,
    end: Time,
    complete: bool,
    events: Vec<A2600Event>,
    lines: Vec<LineRec>,
    lost: u64,
}

/// Bounded history of the capture. Fields are retained at session cuts.
pub(crate) struct Log {
    epoch: u64,
    fields: VecDeque<Interval>,
    partial: Option<Interval>,
    evicted_fields: u64,
    gaps: u64,
    /// The instruction that issued the last recorded cycle.
    pub(crate) pc: u32,
    /// The pins the last pass ended with. A write at the last cycle of a pass
    /// is still in flight in the TIA at the cut, so the machine cannot say.
    pub(crate) pins: Option<Pins>,
}

impl Log {
    pub(crate) fn new(epoch: u64) -> Self {
        Self {
            epoch,
            fields: VecDeque::new(),
            partial: None,
            evicted_fields: 0,
            gaps: 0,
            pc: 0,
            pins: None,
        }
    }

    /// The records a pass that starts at `from` may still add.
    pub(crate) fn capacity(&self, from: Time) -> usize {
        let used = self
            .partial
            .as_ref()
            .filter(|field| field.end == from)
            .map_or(0, |field| field.events.len());
        MAX_A2600_FIELD_EVENTS - used
    }

    /// Fold a pass that ran from `from` to `end`.
    pub(crate) fn retain(&mut self, pass: Pass, from: Time, end: Time) {
        if end == from {
            return;
        }
        self.pc = pass.pc;
        self.pins = pass.pins;
        if self.partial.as_ref().is_some_and(|field| field.end != from)
            || (self.partial.is_none() && self.fields.back().is_some_and(|field| field.end != from))
        {
            self.partial = None;
            self.gaps = self.gaps.saturating_add(1);
        }
        let field = self.partial.get_or_insert_with(|| Interval {
            index: None,
            start: from,
            end,
            complete: false,
            events: Vec::new(),
            lines: Vec::new(),
            lost: 0,
        });
        field.end = end;
        field.lost = field.lost.saturating_add(pass.lost);
        field.events.extend(pass.events);
        // A line that begins at the cut has seen nothing yet. The next pass
        // seeds it again, and a finished field must not end on an empty line.
        for mut rec in pass.lines.into_iter().filter(|rec| rec.start < end.edge) {
            match field.lines.last_mut() {
                Some(last) if last.line == rec.line => {
                    last.cycles = last.cycles.saturating_add(rec.cycles);
                    last.wsync |= rec.wsync;
                    last.pins = last.pins.or(rec.pins);
                    last.clocks = rec.clocks;
                }
                _ => {
                    // A field that opens mid-line counts only the cycles after
                    // the cut, so the length of that line says nothing.
                    if field.lines.is_empty() && rec.start < from.edge {
                        rec.clocks = None;
                    }
                    field.lines.push(rec);
                }
            }
        }
    }

    /// The field ending at `end` is complete as the session reports it.
    pub(crate) fn finish_field(&mut self, index: u64, start: u64, end: u64, complete: bool) {
        let end = Time::md(end);
        if self.partial.as_ref().is_none_or(|field| field.end != end) {
            return;
        }
        let mut field = self.partial.take().expect("checked above");
        field.index = Some(index);
        field.complete = complete && field.start.edge == start;
        if self.fields.len() == FINALIZED_FIELDS {
            self.fields.pop_front();
            self.evicted_fields = self.evicted_fields.saturating_add(1);
        }
        self.fields.push_back(field);
    }

    pub(crate) fn view(&self, cut: Time) -> A2600EventsView {
        A2600EventsView {
            epoch: self.epoch,
            cut,
            fields: self
                .fields
                .iter()
                .chain(self.partial.as_ref())
                .map(project)
                .collect(),
            evicted_fields: self.evicted_fields,
            gaps: self.gaps,
        }
    }
}

fn project(field: &Interval) -> A2600EventField {
    let mut seen_kernel = false;
    let mut region = A2600Region::Vblank;
    let lines = field
        .lines
        .iter()
        .map(|rec| {
            // A line still short of clock 68 keeps the region of the one before.
            if let Some(pins) = rec.pins {
                region = if pins.vsync {
                    A2600Region::Vsync
                } else if !pins.blank {
                    seen_kernel = true;
                    A2600Region::Kernel
                } else if seen_kernel {
                    A2600Region::Overscan
                } else {
                    A2600Region::Vblank
                };
            }
            A2600LineBudget {
                line: rec.line,
                region,
                clocks: rec.clocks,
                cycles: rec.cycles,
                wsync: rec.wsync,
            }
        })
        .collect();
    let mut events = field.events.clone();
    events.sort_by_key(|event| event.tick);
    A2600EventField {
        field_index: field.index,
        start: field.start,
        end: field.end,
        complete: field.complete,
        events,
        lines,
        lost: field.lost,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_core::a2600::LINE_CLOCKS;

    fn seed(line: u16, position: u16) -> Seed {
        let start = 1_000 * LINE_TICKS;
        Seed {
            line,
            start,
            position,
            end: start + LINE_TICKS,
            pins: Pins {
                vsync: false,
                blank: true,
            },
        }
    }

    /// The tick of the strobe of the CPU cycle that starts at `cycle` cycles into
    /// the line seeded at 1000 lines.
    fn strobe(cycle: u64) -> u64 {
        1_000 * LINE_TICKS + (cycle + 1) * CPU_TICKS - 1
    }

    #[test]
    fn a_write_lands_on_the_clock_after_its_cycle() {
        let mut capture = Capture::new(seed(5, 0), 0, 16);
        capture.pc = 0xf000;
        // STA RESP0 after a WSYNC release: fetch, operand, write on cycle 2.
        capture.cycle(0xf000, 0x85, CycleKind::Fetch, strobe(0));
        capture.cycle(0xf001, 0x10, CycleKind::Read, strobe(1));
        capture.cycle(0x0010, 0x00, CycleKind::Write, strobe(2));
        let pass = capture.finish(strobe(2) + 1);
        assert_eq!(pass.events.len(), 1);
        let event = pass.events[0];
        assert_eq!((event.line, event.clock), (5, 9));
        assert_eq!((event.pc, event.address, event.write), (0xf000, 0x10, true));
        assert_eq!(event.register(), Some("RESP0"));
        assert_eq!(pass.lines[0].cycles, 3);
    }

    #[test]
    fn the_last_cycle_of_a_line_lands_on_the_next_one() {
        let mut capture = Capture::new(seed(5, 0), 0, 16);
        let last = u64::from(LINE_CLOCKS) / 3 - 1;
        capture.cycle(0x0002, 0, CycleKind::Write, strobe(last));
        let pass = capture.finish(strobe(last) + 1);
        let event = pass.events[0];
        assert_eq!((event.line, event.clock), (6, 0));
        // The cycle and the WSYNC strobe belong to the line that held them.
        assert_eq!((pass.lines[0].line, pass.lines[0].cycles), (5, 1));
        assert!(pass.lines[0].wsync);
        assert_eq!(pass.lines[0].clocks, Some(LINE_CLOCKS));
    }

    #[test]
    fn a_held_line_is_a_line_with_no_cycles() {
        let mut capture = Capture::new(seed(5, 0), 0, 16);
        capture.cycle(0xf000, 0xea, CycleKind::Fetch, strobe(0));
        capture.cycle(0xf000, 0xea, CycleKind::Fetch, strobe(0) + 3 * LINE_TICKS);
        let pass = capture.finish(strobe(0) + 3 * LINE_TICKS + 1);
        let cycles: Vec<_> = pass
            .lines
            .iter()
            .map(|rec| (rec.line, rec.cycles))
            .collect();
        assert_eq!(cycles, [(5, 1), (6, 0), (7, 0), (8, 1)]);
    }

    #[test]
    fn an_rsync_strobe_shortens_the_line() {
        let mut capture = Capture::new(seed(5, 0), 0, 16);
        // STA RSYNC in the first cycles of the line: the line ends three colour
        // clocks after the boundary that follows the strobe.
        capture.cycle(0x0003, 0, CycleKind::Write, strobe(2));
        capture.cycle(0x0009, 7, CycleKind::Write, strobe(4));
        let pass = capture.finish(strobe(4) + 1);
        assert_eq!(pass.lines[0].clocks, Some(12));
        assert_eq!((pass.events[1].line, pass.events[1].clock), (6, 3));
    }

    #[test]
    fn the_region_is_read_where_the_picture_starts() {
        let mut capture = Capture::new(seed(5, 0), 0, 16);
        // VBLANK off in the first cycles of the line: the line is a kernel line.
        capture.cycle(0x0001, 0, CycleKind::Write, strobe(2));
        capture.cycle(0x0009, 7, CycleKind::Write, strobe(30));
        let pass = capture.finish(1_000 * LINE_TICKS + LINE_TICKS);
        assert_eq!(
            pass.lines[0].pins,
            Some(Pins {
                vsync: false,
                blank: false
            })
        );
    }

    #[test]
    fn rewind_drops_what_followed_the_mark() {
        let mut capture = Capture::new(seed(5, 0), 0, 16);
        capture.cycle(0x0009, 1, CycleKind::Write, strobe(2));
        let mark = capture.mark();
        capture.cycle(0x0002, 0, CycleKind::Write, strobe(5));
        capture.rewind(&mark);
        let pass = capture.finish(strobe(5) + 1);
        assert_eq!(pass.events.len(), 1);
        assert!(!pass.lines[0].wsync);
        assert_eq!(pass.lines[0].cycles, 1);
    }

    #[test]
    fn the_cap_counts_what_it_drops() {
        let mut capture = Capture::new(seed(5, 0), 0, 1);
        capture.cycle(0x0009, 1, CycleKind::Write, strobe(2));
        capture.cycle(0x0009, 2, CycleKind::Write, strobe(5));
        let pass = capture.finish(strobe(5) + 1);
        assert_eq!((pass.events.len(), pass.lost), (1, 1));
    }

    #[test]
    fn classification_keeps_chip_accesses_only() {
        use A2600EventTarget::{Riot, Tia};
        assert_eq!(target(0x09, false), Some(Tia));
        assert_eq!(target(0x0c, false), Some(Tia));
        assert_eq!(target(0x280, false), Some(Riot));
        assert_eq!(target(0x294, false), Some(Riot));
        assert_eq!(target(0x80, false), None);
        assert_eq!(target(0x1ff8, false), None);
        assert_eq!(target(0x1234, false), None);
    }

    #[test]
    fn a_bank_switch_makes_any_cycle_an_event() {
        use A2600EventTarget::{Cartridge, Riot, Tia};
        // A hotspot on a cartridge address, in the window or not, and on the stack page.
        assert_eq!(target(0x1ff8, true), Some(Cartridge));
        assert_eq!(target(0x1000, true), Some(Cartridge));
        assert_eq!(target(0x01fe, true), Some(Cartridge));
        // A hotspot in chip space stays the chip's event.
        assert_eq!(target(0x3f, true), Some(Tia));
        assert_eq!(target(0x220, true), Some(Tia));
        assert_eq!(target(0x800, true), Some(Tia));
        assert_eq!(target(0x280, true), Some(Riot));
    }

    #[test]
    fn the_board_fact_attributes_the_switch_to_its_own_cycle() {
        let mut capture = Capture::new(seed(5, 0), 0, 16);
        // A read of a hotspot that switches, one that leaves the map alone, and a
        // write to TIA space that switches (3F).
        capture.bank_switch();
        capture.cycle(0x1ff8, 0xa9, CycleKind::Read, strobe(0));
        capture.cycle(0x1ff9, 0xa9, CycleKind::Read, strobe(1));
        capture.bank_switch();
        capture.cycle(0x003f, 0x01, CycleKind::Write, strobe(2));
        capture.cycle(0x0009, 0x01, CycleKind::Write, strobe(3));
        let pass = capture.finish(strobe(3) + 1);
        let seen: Vec<_> = pass
            .events
            .iter()
            .map(|event| (event.address, event.target, event.bank_switch))
            .collect();
        assert_eq!(
            seen,
            [
                (0x1ff8, A2600EventTarget::Cartridge, true),
                (0x003f, A2600EventTarget::Tia, true),
                (0x0009, A2600EventTarget::Tia, false),
            ]
        );
    }

    #[test]
    fn a_rewind_forgets_a_fact_that_was_never_shown_a_cycle() {
        let mut capture = Capture::new(seed(5, 0), 0, 16);
        let mark = capture.mark();
        capture.bank_switch();
        capture.rewind(&mark);
        capture.cycle(0x1ff8, 0xa9, CycleKind::Read, strobe(0));
        assert!(capture.finish(strobe(0) + 1).events.is_empty());
    }

    #[test]
    fn a_field_opening_mid_line_does_not_claim_the_length_of_its_first_line() {
        let mut log = Log::new(1);
        let mut capture = Capture::new(seed(0, 15), 0, 16);
        capture.cycle(0x0009, 1, CycleKind::Write, strobe(20));
        // A write in the next line closes the first one.
        capture.cycle(0x0009, 1, CycleKind::Write, strobe(80));
        let from = Time::md(1_000 * LINE_TICKS + 15 * COLOUR_TICKS);
        let end = Time::md(strobe(80) + 1);
        log.retain(capture.finish(end.edge), from, end);
        let view = log.view(end);
        assert_eq!(view.fields.len(), 1);
        assert_eq!(view.fields[0].lines[0].clocks, None);
        assert_eq!(view.fields[0].events.len(), 2);
    }

    #[test]
    fn passes_of_one_line_add_up() {
        let mut log = Log::new(1);
        let from = Time::md(1_000 * LINE_TICKS);
        let cut = Time::md(strobe(4) + 1);
        let end = Time::md(strobe(10) + 1);
        let mut first = Capture::new(seed(0, 0), 0, 16);
        first.cycle(0x0002, 0, CycleKind::Write, strobe(3));
        log.retain(first.finish(cut.edge), from, cut);
        let mut second = Capture::new(
            Seed {
                position: 15,
                ..seed(0, 0)
            },
            0,
            16,
        );
        second.cycle(0x0009, 0, CycleKind::Write, strobe(8));
        log.retain(second.finish(end.edge), cut, end);
        let view = log.view(end);
        let line = view.fields[0].lines[0];
        assert_eq!((line.line, line.cycles, line.wsync), (0, 2, true));
        assert_eq!(view.fields[0].events.len(), 2);
    }
}
