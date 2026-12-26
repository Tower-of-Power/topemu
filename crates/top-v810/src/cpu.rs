// SPDX-License-Identifier: MPL-2.0
//! Scheduler-facing phase engine. The board owns time, effects and arbitration.

use crate::{
    Beat, Bus, BusResult, BusState, Class, Grant, Nvc, Op, Path, PcFx, Phase, Profile,
    RESET_VECTOR, Space, Width, WordBus,
    bus::{Transfer, Use},
    cache::{IMAGE_WORDS, halfword},
    decode_as, instruction_len,
    profile::{NvcRegisters, Own},
    psw,
    state::{Frame, Snapshot},
    string::StringWork,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InterruptLines {
    /// Highest asserted external level, in 0..=15.
    pub irq: Option<u8>,
    /// An inactive-to-active transition latches an NMI.
    pub nmi: bool,
}

impl InterruptLines {
    /// Both inputs inactive. The board drives them from its first clock.
    pub(crate) const INACTIVE: Self = Self {
        irq: None,
        nmi: false,
    };
}

impl Default for InterruptLines {
    fn default() -> Self {
        Self::INACTIVE
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Halt {
    #[default]
    Running,
    Normal,
    Fatal,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ExceptionKind {
    #[default]
    Regular,
    Duplex,
    Fatal,
    Interrupt,
    Nmi,
    Reset,
}

/// Acceptance or completed synchronous exception entry.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Exception {
    pub kind: ExceptionKind,
    pub code: u16,
    pub return_pc: u32,
    pub handler: Option<u32>,
}

/// One architectural instruction completed. A synchronous exception is
/// reported after its entry, an aborted continuation has no retirement.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Retirement {
    pub pc: u32,
    pub next_pc: u32,
    pub first: u16,
    pub extension: Option<u16>,
    pub op: Op,
}

/// A CPU phase visible to the board. The board calls `advance` only at an
/// eligible edge below its exclusive horizon. On `Clock`, schedule the
/// next phase one CPU clock later. Untimed events may share an edge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    Clock,
    /// Before the first fetch. IRQ and the instruction address trap have
    /// already been checked at this issue boundary.
    Instruction(u32),
    /// The request persists with the same sequence until granted.
    Request(Beat),
    Waiting(Grant),
    Exception(Exception),
    Retired(Retirement),
    /// Committed bit-string register progress. The next phase can accept IRQ.
    StringProgress,
    Halted(Halt),
}

/// A response did not match the outstanding beat and left the CPU unchanged.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AccessError;

/// A V810 core of one [`Profile`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Core<P: Profile> {
    pub(crate) s: Snapshot,
    pub(crate) own: P::Own,
}

/// The core of the NEC PC-FX.
pub type Cpu = Core<PcFx>;

/// The core of the Nintendo Virtual Boy.
pub type NvcCpu = Core<Nvc>;

impl Cpu {
    /// Apply changed bytes at PC..PC+4 to the stopped instruction. An
    /// outstanding fetch will see storage at its effect. A cache hit may
    /// already have prepared operands, so rebuild those from the edited
    /// decode without revisiting the instruction boundary.
    ///
    /// Returns false without changes if an issued beat or partial execution
    /// prevents replacement. The board must validate before writing storage.
    pub fn debug_edit_instruction(&mut self, bus: &impl Bus, edits: [Option<u8>; 4]) -> bool {
        let overlay = |word: u16, start: usize| {
            let [lo, hi] = word.to_le_bytes();
            u16::from_le_bytes([edits[start].unwrap_or(lo), edits[start + 1].unwrap_or(hi)])
        };
        let Frame { first, tail, .. } = self.s.frame;
        let patched = overlay(first, 0);
        let opcode = edits[0].is_some() || edits[1].is_some();
        let extension = edits[2].is_some() || edits[3].is_some();
        // Before decode, an aligned cache fill can already contain both
        // halfwords. Editing only the second one would otherwise be lost
        // when the CPU installs the delivered word.
        if extension
            && self.s.phase == Phase::First
            && self.s.pc & 2 == 0
            && self.s.transfer.is_some_and(|t| {
                t.use_ == Use::FillFirst && t.delivered.is_some() && (!t.split || t.high)
            })
        {
            return false;
        }
        if opcode || (extension && instruction_len(first) == 4) {
            match self.s.phase {
                Phase::Boundary => {}
                Phase::First | Phase::Tail => {
                    // A split fill may already hold its low half. Never
                    // change a delivered result or cancel an issued tail.
                    let shorten = self.s.phase == Phase::Tail && instruction_len(patched) == 2;
                    if self.s.transfer.is_some_and(|t| {
                        t.high || t.delivered.is_some() || (shorten && t.announced)
                    }) {
                        return false;
                    }
                    if self.s.phase == Phase::Tail {
                        if shorten {
                            self.s.transfer = None;
                        }
                        self.fetched(true, patched);
                    }
                }
                _ => {
                    if !self.accept_edit() {
                        return false;
                    }
                    self.s.frame = Frame::EMPTY;
                    self.fetched(true, patched);
                    if self.s.phase == Phase::Tail && instruction_len(first) == 4 {
                        self.fetched(false, overlay(tail, 2));
                    }
                }
            }
        }
        for (offset, edit) in (0_u32..).zip(edits) {
            if let Some(byte) = edit {
                self.s
                    .cache
                    .debug_edit_byte(self.s.pc.wrapping_add(offset), byte);
            }
        }
        // A longer replacement needs its own extension. Resolve a hit or
        // prepare the transfer now, leaving a valid continuation at the cut.
        if self.s.phase == Phase::Tail && self.s.transfer.is_none() {
            self.fetch(bus);
        }
        true
    }
}

impl NvcCpu {
    /// The registers a [`Snapshot`] does not hold. Save them beside it.
    #[must_use]
    pub const fn own_registers(&self) -> NvcRegisters {
        self.own
    }

    /// Put them back after [`Core::restore`], which clears them. Every value is
    /// possible.
    pub const fn restore_own_registers(&mut self, registers: NvcRegisters) {
        self.own = registers;
    }
}

impl<P: Profile> Default for Core<P> {
    fn default() -> Self {
        Self::new()
    }
}

impl<P: Profile> Core<P> {
    /// Reset state, independently of board wiring.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            s: Snapshot::RESET,
            own: <P::Own as Own>::RESET,
        }
    }

    #[must_use]
    pub const fn pc(&self) -> u32 {
        self.s.pc
    }

    #[must_use]
    pub const fn registers(&self) -> &[u32; 32] {
        &self.s.gpr
    }

    #[must_use]
    pub const fn halt(&self) -> Halt {
        self.s.halt
    }

    #[must_use]
    pub fn system_register(&self, id: u8) -> u32 {
        match id {
            0 => self.s.eipc,
            1 => self.s.eipsw,
            2 => self.s.fepc,
            3 => self.s.fepsw,
            4 => self.s.ecr,
            5 => self.s.psw,
            6 => P::PIR,
            7 => 0xe0,
            24 => u32::from(self.s.ice) << 1,
            25 => self.s.adtre,
            30 => P::SR30,
            _ => self.own.read(id),
        }
    }

    /// Whether the current instruction can still see a register edit. A
    /// debugger cut usually falls after its fetch was issued. An instruction
    /// from the cache may also have latched operands or prepared a transfer
    /// that no bus has seen, so those take a fresh start from decode.
    fn accept_edit(&mut self) -> bool {
        let fresh = match self.s.phase {
            Phase::Boundary | Phase::First | Phase::Tail | Phase::Prepare => return true,
            Phase::Execute | Phase::StringStart => self.s.transfer.is_none(),
            Phase::Data => self.s.transfer.is_some_and(|t| !t.announced && !t.high),
            _ => false,
        };
        if fresh {
            self.s.transfer = None;
            self.s.clocks = 0;
            let Frame { first, tail, .. } = self.s.frame;
            self.s.frame = Frame {
                first,
                ..Frame::EMPTY
            };
            self.fetched(false, tail);
        }
        fresh
    }

    /// Edit PC before the current instruction executes (including normal
    /// HALT). An issued fetch is abandoned, so the board must drop its receipt.
    /// Returns false if the instruction has already taken effect in part.
    pub fn set_pc(&mut self, pc: u32) -> bool {
        if !self.accept_edit() {
            return false;
        }
        if self.s.phase != Phase::Boundary {
            self.s.transfer = None;
            self.clear_work();
        }
        self.s.pc = pc & !1;
        true
    }

    /// Edit a GPR before the current instruction executes. r0 discards writes.
    pub fn set_register(&mut self, register: u8, value: u32) -> bool {
        if register >= 32 || !self.accept_edit() {
            return false;
        }
        self.write(register, value);
        true
    }

    /// Edit a writable system register before the current instruction executes.
    /// CHCW accepts its retained ICE bit only. Cache maintenance belongs to LDSR.
    pub fn set_system_register(&mut self, id: u8, value: u32) -> bool {
        let writable =
            matches!(id, 0..=3 | 5 | 25) || P::Own::has(id) || (id == 24 && value & !2 == 0);
        if !writable || !self.accept_edit() {
            return false;
        }
        self.load_system(id, value);
        true
    }

    /// Currently applied interrupt input levels.
    #[must_use]
    pub const fn interrupts(&self) -> InterruptLines {
        self.s.lines
    }

    /// Update the input pins at a board event. Update before a coincident CPU
    /// phase. Out-of-range IRQ levels are treated as deasserted.
    pub fn set_interrupts(&mut self, mut lines: InterruptLines) {
        lines.irq = lines.irq.filter(|&level| level < 16);
        self.s.nmi_pending |= !self.s.lines.nmi && lines.nmi;
        self.s.lines = lines;
        if self.s.phase == Phase::Maintenance {
            self.s.held_irq = self.s.held_irq.max(self.eligible_irq(lines.irq));
        }
    }

    /// Request reset at the next CPU edge. If a board has already granted an
    /// irrevocable beat, finish/deliver it first. On acceptance the board
    /// discards any still-posted request and releases any CAXI lock.
    pub fn request_reset(&mut self) {
        self.s.reset_pending = true;
    }

    /// Exact posted, granted or applied receipt at this cut, if there is one.
    #[must_use]
    pub fn bus_state(&self) -> Option<BusState> {
        self.s.transfer.and_then(|t| t.state(self.s.pc))
    }

    /// The whole source register of a store or output in progress. A beat
    /// carries only the bytes of its width. A board whose device takes the
    /// other lanes of a narrow write reads them here.
    #[must_use]
    pub fn store_register(&self) -> Option<u32> {
        self.s
            .transfer
            .is_some_and(|t| t.use_ == Use::Store)
            .then_some(self.s.frame.a)
    }

    /// Install a board receipt at the grant edge, before advancing time.
    /// # Errors
    /// Rejects a stale, mismatched or already-granted request.
    pub fn grant(&mut self, grant: Grant) -> Result<(), AccessError> {
        if self.bus_state() != Some(BusState::Request(grant.beat)) {
            return Err(AccessError);
        }
        let transfer = self.s.transfer.as_mut().ok_or(AccessError)?;
        transfer.grant = Some(grant.token);
        Ok(())
    }

    /// Deliver an applied beat. Board waits are elapsed outside the CPU.
    /// Call once at the effect, even when occupancy lasts past that edge.
    /// # Errors
    /// Rejects a stale or duplicate receipt and checks read/write and lanes.
    pub fn complete_bus(&mut self, grant: Grant, result: BusResult) -> Result<(), AccessError> {
        if self.bus_state() != Some(BusState::Granted(grant)) {
            return Err(AccessError);
        }
        let transfer = self.s.transfer.as_mut().ok_or(AccessError)?;
        transfer.delivered = Some(match result {
            BusResult::Written if transfer.use_.write() => 0,
            BusResult::Read(data)
                if !transfer.use_.write() && data & !grant.beat.width.mask() == 0 =>
            {
                data
            }
            _ => return Err(AccessError),
        });
        Ok(())
    }

    /// Counts occupied entries and valid four-byte sub-blocks, including when
    /// cache lookup is disabled.
    #[must_use]
    pub fn icache_occupancy(&self) -> (u16, u16) {
        self.s.cache.occupancy()
    }

    /// Valid sub-blocks the next advance will displace by completing a refill.
    /// Explicit clears, restores and resets have no demand evictions.
    #[must_use]
    pub fn pending_icache_eviction(&self) -> u8 {
        let Some(transfer) = self.s.transfer else {
            return 0;
        };
        if self.s.reset_pending
            || transfer.clocks != 0
            || transfer.delivered.is_none()
            || (transfer.split && !transfer.high)
            || !matches!(transfer.use_, Use::FillFirst | Use::FillTail)
        {
            return 0;
        }
        self.s.cache.replaced_subblocks(transfer.address)
    }

    /// Advance to the next visible phase at the current board edge. After
    /// a grant, the board may suspend until effect. Request retries cost no
    /// CPU clocks and do not consume additional request sequences.
    pub fn advance(&mut self, bus: &impl Bus) -> Event {
        loop {
            if self.s.reset_pending && !matches!(self.bus_state(), Some(BusState::Granted(_))) {
                let return_pc = self.s.pc;
                let (sequence, lines) = (self.s.sequence, self.s.lines);
                self.s = Snapshot::RESET;
                self.own = P::Own::RESET;
                self.s.sequence = sequence;
                self.s.lines = lines;
                return Event::Exception(Exception {
                    kind: ExceptionKind::Reset,
                    code: 0xfff0,
                    return_pc,
                    handler: Some(RESET_VECTOR),
                });
            }
            if self.s.transfer.is_some() {
                if let Some(event) = self.advance_transfer(bus) {
                    return event;
                }
                continue;
            }
            if self.can_abort() {
                if let Some(event) = self.external_exception() {
                    return event;
                }
            }
            if self.s.clocks != 0 {
                self.s.clocks -= 1;
                return Event::Clock;
            }
            match self.s.phase {
                Phase::Boundary => {
                    if let Some(event) = self.boundary() {
                        return event;
                    }
                }
                Phase::First | Phase::Tail => self.fetch(bus),
                Phase::Prepare => self.prepare(bus),
                Phase::Execute => {
                    if let Some(event) = self.execute() {
                        return event;
                    }
                }
                Phase::DataCommit => self.commit_data(),
                Phase::Data => unreachable!("an operand bus phase owns its transfer"),
                Phase::StringStart => self.start_string(),
                Phase::String => self.advance_string(bus),
                Phase::StringSearch => return self.finish_search(),
                Phase::StringBoundary => self.s.phase = Phase::String,
                Phase::Maintenance => {
                    if self.s.index == IMAGE_WORDS {
                        self.finish(self.next_pc());
                    } else {
                        self.maintenance(bus);
                    }
                }
                Phase::Fatal => {
                    if let Some(event) = self.fatal_step(bus) {
                        return event;
                    }
                }
                Phase::Retire => return self.retirement(),
            }
        }
    }

    fn boundary(&mut self) -> Option<Event> {
        if self.s.halt != Halt::Fatal {
            if let Some(event) = self.external_exception() {
                return Some(event);
            }
        }
        if self.s.halt != Halt::Running {
            return Some(Event::Halted(self.s.halt));
        }
        if self.s.psw & psw::AE != 0 && self.s.adtre == self.s.pc {
            return self.fault(0xffc0, 0xffff_ffc0, self.s.pc, false);
        }
        self.s.phase = Phase::First;
        Some(Event::Instruction(self.s.pc))
    }

    fn fetch(&mut self, bus: &impl Bus) {
        let first = self.s.phase == Phase::First;
        let address = self.s.pc.wrapping_add(if first { 0 } else { 2 });
        if self.cache_active(bus) {
            if let Some(value) = self.s.cache.lookup(address) {
                self.fetched(first, value);
            } else {
                let base = address & !3;
                let split = bus.word_bus(Space::Fetch, base, false) == WordBus::Split16;
                self.transfer(Transfer::new(
                    if first { Use::FillFirst } else { Use::FillTail },
                    base,
                    Width::Word,
                    split,
                    if split { 3 } else { 2 },
                    0,
                    0,
                ));
            }
        } else {
            self.transfer(Transfer::new(
                if first { Use::First } else { Use::Tail },
                address,
                Width::Half,
                false,
                if first { 0 } else { 2 },
                0,
                0,
            ));
        }
    }

    pub(crate) fn cache_active(&self, bus: &impl Bus) -> bool {
        self.s.ice && bus.cache_enabled()
    }

    fn fetched(&mut self, first: bool, value: u16) {
        if first {
            self.s.frame.first = value;
            if instruction_len(value) == 4 {
                self.s.phase = Phase::Tail;
                return;
            }
        } else {
            self.s.frame.tail = value;
        }
        let op = self.instruction().op;
        self.s.frame.form = op as u16;
        self.s.frame.graph = op.continuation_digest();
        self.s.phase = Phase::Prepare;
    }

    pub(crate) fn instruction(&self) -> crate::Instruction {
        decode_as::<P>(self.s.frame.first, self.s.frame.tail)
    }

    pub(crate) fn next_pc(&self) -> u32 {
        self.s
            .pc
            .wrapping_add(u32::from(instruction_len(self.s.frame.first)))
    }

    pub(crate) fn write(&mut self, register: u8, value: u32) {
        if register != 0 {
            self.s.gpr[usize::from(register & 31)] = value;
        }
    }

    pub(crate) fn flags(&mut self, mask: u32, bits: u32) {
        self.s.psw = (self.s.psw & !mask) | bits;
    }

    pub(crate) fn finish(&mut self, pc: u32) {
        self.s.frame.next_pc = self.s.pc;
        self.s.pc = pc;
        self.s.previous = self.instruction().op.form().class;
        self.s.phase = Phase::Retire;
        self.s.string = StringWork::EMPTY;
    }

    fn retirement(&mut self) -> Event {
        let instruction = self.instruction();
        let event = Retirement {
            pc: self.s.frame.next_pc,
            next_pc: self.s.pc,
            first: instruction.first,
            extension: (instruction.byte_len() == 4).then_some(instruction.extension),
            op: instruction.op,
        };
        self.clear_work();
        Event::Retired(event)
    }

    fn clear_work(&mut self) {
        self.s.phase = Phase::Boundary;
        self.s.frame = Frame::EMPTY;
        self.s.string = StringWork::EMPTY;
        self.s.index = 0;
        self.s.clocks = 0;
        self.s.fault_code = 0;
        self.s.fault_pc = 0;
        self.s.fault_retires = false;
    }

    fn eligible_irq(&self, irq: Option<u8>) -> Option<u8> {
        irq.filter(|&level| {
            self.s.psw & (psw::NP | psw::EP | psw::ID) == 0
                && u32::from(level) >= (self.s.psw & psw::I) >> 16
        })
    }

    fn external_exception(&mut self) -> Option<Event> {
        let irq = self.s.lines.irq.max(self.s.held_irq);
        self.s.held_irq = None;
        let pc = self.s.pc;
        if self.s.nmi_pending && self.s.psw & psw::NP == 0 {
            self.s.nmi_pending = false;
            return Some(self.enter(ExceptionKind::Nmi, 0xffd0, 0xffff_ffd0, pc, false));
        }
        let level = self.eligible_irq(irq)?;
        let code = 0xfe00 + 16 * u16::from(level);
        let event = self.enter(
            ExceptionKind::Interrupt,
            code,
            0xffff_0000 | u32::from(code),
            pc,
            false,
        );
        self.flags(psw::I, u32::from((level + 1).min(15)) << 16);
        self.s.previous = Class::Other;
        Some(event)
    }

    fn can_abort(&self) -> bool {
        (self.s.phase == Phase::Execute
            && self.instruction().op.form().path == Path::Abortable
            && self.s.clocks < self.instruction().op.form().clocks)
            || self.s.phase == Phase::StringBoundary
    }

    pub(crate) fn fault(
        &mut self,
        code: u16,
        handler: u32,
        pc: u32,
        retires: bool,
    ) -> Option<Event> {
        if self.s.psw & psw::NP != 0 {
            self.s.phase = Phase::Fatal;
            self.s.index = 0;
            self.s.fault_code = code;
            self.s.fault_pc = pc;
            self.s.fault_retires = retires;
            return None;
        }
        let kind = if self.s.psw & psw::EP == 0 {
            ExceptionKind::Regular
        } else {
            ExceptionKind::Duplex
        };
        Some(self.enter(kind, code, handler, pc, retires))
    }

    fn enter(
        &mut self,
        kind: ExceptionKind,
        code: u16,
        mut handler: u32,
        pc: u32,
        retires: bool,
    ) -> Event {
        if matches!(kind, ExceptionKind::Nmi | ExceptionKind::Duplex) {
            self.s.fepc = pc;
            self.s.fepsw = self.s.psw;
            self.s.ecr = (self.s.ecr & 0xffff) | (u32::from(code) << 16);
            self.flags(psw::AE, psw::NP | psw::ID);
            handler = 0xffff_ffd0;
        } else {
            self.s.eipc = pc;
            self.s.eipsw = self.s.psw;
            self.s.ecr = (self.s.ecr & 0xffff_0000) | u32::from(code);
            self.flags(psw::AE, psw::EP | psw::ID);
        }
        self.s.halt = Halt::Running;
        if retires {
            self.finish(handler);
        } else {
            self.s.pc = handler;
            self.clear_work();
        }
        Event::Exception(Exception {
            kind,
            code,
            return_pc: pc,
            handler: Some(handler),
        })
    }

    fn fatal_step(&mut self, bus: &impl Bus) -> Option<Event> {
        let value = match self.s.index {
            0 => 0xffff_0000 | u32::from(self.s.fault_code),
            1 => self.s.psw,
            2 => self.s.fault_pc,
            _ => {
                self.s.halt = Halt::Fatal;
                let event = Exception {
                    kind: ExceptionKind::Fatal,
                    code: self.s.fault_code,
                    return_pc: self.s.fault_pc,
                    handler: None,
                };
                if self.s.fault_retires {
                    self.finish(self.s.pc);
                } else {
                    self.clear_work();
                }
                return Some(Event::Exception(event));
            }
        };
        let address = u32::from(self.s.index) * 4;
        let split = bus.word_bus(Space::Memory, address, true) == WordBus::Split16;
        self.transfer(Transfer::new(
            Use::Fatal,
            address,
            Width::Word,
            split,
            0,
            0,
            value,
        ));
        None
    }

    pub(crate) fn start_maintenance(&mut self, address: u32, restore: bool) {
        self.s.phase = Phase::Maintenance;
        self.s.index = 0;
        self.s.frame.address = address;
        self.s.frame.result = u32::from(restore);
        self.s.held_irq = self.eligible_irq(self.s.lines.irq);
    }

    fn maintenance(&mut self, bus: &impl Bus) {
        let address = self
            .s
            .frame
            .address
            .wrapping_add(u32::from(self.s.index) * 4);
        let dump = self.s.frame.result == 0;
        let split = bus.word_bus(Space::Memory, address, dump) == WordBus::Split16;
        let kind = if dump {
            Use::CacheWrite
        } else {
            Use::CacheRead
        };
        let word = if dump {
            self.s.cache.image_word(self.s.index)
        } else {
            0
        };
        self.transfer(Transfer::new(kind, address, Width::Word, split, 2, 2, word));
    }

    pub(crate) fn transfer(&mut self, mut transfer: Transfer) {
        transfer.sequence = self.s.sequence;
        self.s.transfer = Some(transfer);
        self.s.sequence = self.s.sequence.wrapping_add(1);
    }

    fn advance_transfer(&mut self, bus: &impl Bus) -> Option<Event> {
        let mut transfer = self.s.transfer?;
        if transfer.clocks != 0 {
            transfer.clocks -= 1;
            self.s.transfer = Some(transfer);
            return Some(Event::Clock);
        }
        if let Some(data) = transfer.delivered {
            self.s.transfer = None;
            if transfer.split && !transfer.high {
                transfer.high = true;
                transfer.low = data as u16;
                transfer.sequence = self.s.sequence;
                self.s.sequence = self.s.sequence.wrapping_add(1);
                transfer.clocks = transfer.next_clocks;
                transfer.announced = false;
                transfer.grant = None;
                transfer.delivered = None;
                self.s.transfer = Some(transfer);
            } else {
                let value = if transfer.high {
                    (data << 16) | u32::from(transfer.low)
                } else {
                    data
                };
                return self.transferred(bus, transfer, value);
            }
            return None;
        }
        transfer.announced = true;
        self.s.transfer = Some(transfer);
        let beat = transfer.beat(self.s.pc);
        Some(transfer.grant.map_or(Event::Request(beat), |token| {
            Event::Waiting(Grant { beat, token })
        }))
    }

    fn transferred(&mut self, bus: &impl Bus, transfer: Transfer, data: u32) -> Option<Event> {
        match transfer.use_ {
            Use::First | Use::Tail => self.fetched(transfer.use_ == Use::First, data as u16),
            Use::FillFirst | Use::FillTail => {
                self.s.cache.fill(transfer.address, data);
                let first = transfer.use_ == Use::FillFirst;
                self.fetched(
                    first,
                    halfword(data, self.s.pc.wrapping_add(if first { 0 } else { 2 })),
                );
            }
            Use::Load | Use::Store | Use::CaxiWrite => self.data_complete(transfer, data),
            Use::CaxiRead => self.caxi_write(bus, data),
            Use::StringSource | Use::StringDestination | Use::StringWrite => {
                return self.string_transferred(transfer.use_, data);
            }
            Use::CacheRead | Use::CacheWrite => {
                if transfer.use_ == Use::CacheRead {
                    self.s.cache.load_image_word(self.s.index, data);
                }
                self.s.index += 1;
            }
            Use::Fatal => self.s.index += 1,
        }
        None
    }
}
