// SPDX-License-Identifier: MPL-2.0
//! Whole instructions in one call, for a board with nothing else to do.

use crate::{
    Bus, Core, Halt, Op, Path, Phase, Profile, Space, Width, WordBus, bus::Use, cache::halfword,
    decode_as, instruction_len, psw, state::Frame,
};

/// Longest wait [`Memory::access`] may report.
const LONGEST_WAIT: u8 = 4;
/// More clocks than any refill, load or store lasts, both beats waiting.
const LONGEST_DATA: u32 = 14;
/// More clocks than any branch lasts.
const LONGEST_BRANCH: u32 = 5;
/// [`instruction_len`] by primary opcode.
const LENGTHS: [u8; 64] = {
    let mut lengths = [0; 64];
    let mut primary = 0;
    while primary < 64 {
        lengths[primary as usize] = instruction_len(primary << 10);
        primary += 1;
    }
    lengths
};

/// What [`Core::leap`] ran.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Leap {
    pub clocks: u32,
    /// Instructions retired.
    pub retired: u32,
    /// An instruction was issued, which may still be in progress.
    pub issued: bool,
}

/// Memory whose accesses have no effect outside the CPU and itself.
pub trait Memory: Bus {
    /// Whether [`Memory::access`] can serve this beat.
    fn serves(&self, address: u32, width: Width, write: bool) -> bool;

    /// Grant and apply one beat. Returns the data read and the clocks from
    /// grant to effect, at most 4.
    fn access(&mut self, address: u32, width: Width, write: Option<u32>) -> (u32, u8);
}

impl<P: Profile> Core<P> {
    /// Run instructions that touch only [`Memory`], while each is sure to
    /// retire within `limit` clocks. The state is the one [`Core::advance`]
    /// reaches at that edge. The input pins must hold.
    pub fn leap(&mut self, bus: &mut impl Memory, limit: u32) -> Leap {
        let mut run = Leap::default();
        if self.s.phase != Phase::Boundary
            || self.s.transfer.is_some()
            || self.s.halt != Halt::Running
            || self.s.reset_pending
            || self.s.held_irq.is_some()
        {
            return run;
        }
        // No instruction taken here changes these PSW bits, or the cache's.
        let cached = self.cache_active(bus);
        let level = (self.s.psw & psw::I) >> 16;
        if (self.s.nmi_pending && self.s.psw & psw::NP == 0)
            || (self.s.psw & (psw::NP | psw::EP | psw::ID) == 0
                && self.s.lines.irq.is_some_and(|irq| u32::from(irq) >= level))
        {
            return run;
        }
        let trap = (self.s.psw & psw::AE != 0).then_some(self.s.adtre);
        // Wherever this stops, the phase says what the ordinary path does next.
        while trap != Some(self.s.pc)
            && let Some(first) = self.leap_fetch(bus, &mut run, limit, 0, cached)
        {
            let mut tail = 0;
            if LENGTHS[usize::from(first >> 10)] == 4 {
                self.s.frame.first = first;
                self.s.phase = Phase::Tail;
                run.issued = true;
                let Some(word) = self.leap_fetch(bus, &mut run, limit, 2, cached) else {
                    break;
                };
                tail = word;
            }
            run.issued = true;
            let instruction = decode_as::<P>(first, tail);
            let op = instruction.op;
            let form = op.form();
            self.s.frame.first = first;
            self.s.frame.tail = tail;
            let longest = match form.path {
                Path::Load | Path::Store => Some(LONGEST_DATA),
                Path::Branch | Path::Redirect => Some(LONGEST_BRANCH),
                // They change what may interrupt the next instruction.
                Path::Simple if P::NINTENDO && matches!(op, Op::Cli | Op::Sei) => None,
                Path::Simple => (!matches!(
                    op,
                    Op::IllegalShort | Op::IllegalLong | Op::Trap | Op::Reti | Op::Halt
                ))
                .then_some(u32::from(form.clocks)),
                // Nothing can abort it while the pins hold.
                Path::Abortable => (matches!(op, Op::Div | Op::Divu)
                    && self.s.gpr[usize::from(instruction.x())] != 0)
                    .then_some(u32::from(form.clocks)),
                _ => None,
            };
            if longest.is_none_or(|longest| run.clocks + longest >= limit) {
                self.s.phase = Phase::Prepare;
                self.name_form(op);
                break;
            }
            self.prepare(bus);
            if self.s.phase == Phase::Data {
                let Some(spent) = self.leap_data(bus) else {
                    self.name_form(op);
                    break;
                };
                run.clocks += spent;
            } else {
                run.clocks += u32::from(self.s.clocks);
                self.s.clocks = 0;
                self.execute();
            }
            self.s.frame = Frame::EMPTY;
            self.s.phase = Phase::Boundary;
            run.retired += 1;
        }
        run
    }

    fn name_form(&mut self, op: Op) {
        self.s.frame.form = op as u16;
        self.s.frame.graph = op.continuation_digest();
    }

    /// The instruction halfword at `offset` from PC, refilling the cache if
    /// [`Memory`] holds it and the time allows.
    fn leap_fetch(
        &mut self,
        bus: &mut impl Memory,
        run: &mut Leap,
        limit: u32,
        offset: u32,
        cached: bool,
    ) -> Option<u16> {
        let address = self.s.pc.wrapping_add(offset);
        if !cached {
            if run.clocks + LONGEST_DATA >= limit || !bus.serves(address, Width::Half, false) {
                return None;
            }
            let (data, wait) = bus.access(address, Width::Half, None);
            debug_assert!(wait <= LONGEST_WAIT);
            run.clocks += u32::from(wait) + offset; // The tail takes 2 more clocks.
            self.s.sequence = self.s.sequence.wrapping_add(1);
            return Some(halfword(data, 0));
        }
        if let Some(word) = self.s.cache.lookup(address) {
            return Some(word);
        }
        let base = address & !3;
        let split = bus.word_bus(Space::Fetch, base, false) == WordBus::Split16;
        let width = if split { Width::Half } else { Width::Word };
        if run.clocks + LONGEST_DATA >= limit || !bus.serves(base, width, false) {
            return None;
        }
        let (mut data, wait) = bus.access(base, width, None);
        debug_assert!(wait <= LONGEST_WAIT);
        run.clocks += u32::from(wait) + if split { 3 } else { 2 };
        self.s.sequence = self.s.sequence.wrapping_add(1);
        if split {
            let (high, wait) = bus.access(base.wrapping_add(2), width, None);
            data |= high << 16;
            run.clocks += u32::from(wait);
            self.s.sequence = self.s.sequence.wrapping_add(1);
        }
        self.s.cache.fill(base, data);
        Some(halfword(data, address))
    }

    /// Complete the prepared load or store, or leave it to be posted.
    fn leap_data(&mut self, bus: &mut impl Memory) -> Option<u32> {
        let transfer = self.s.transfer?;
        let write = transfer.use_.write();
        let width = if transfer.split {
            Width::Half
        } else {
            transfer.width
        };
        if !bus.serves(transfer.address, width, write) {
            return None;
        }
        let beat = |bus: &mut _, address, shift: u32| {
            let data = (transfer.payload >> shift) & width.mask();
            Memory::access(bus, address, width, write.then_some(data))
        };
        let (mut data, wait) = beat(bus, transfer.address, 0);
        let mut clocks = u32::from(transfer.clocks) + u32::from(wait);
        self.s.transfer = None;
        if transfer.split {
            let (high, wait) = beat(bus, transfer.address.wrapping_add(2), 16);
            data |= high << 16;
            clocks += u32::from(transfer.next_clocks) + u32::from(wait);
            self.s.sequence = self.s.sequence.wrapping_add(1);
        }
        debug_assert!(matches!(transfer.use_, Use::Load | Use::Store));
        debug_assert!(wait <= LONGEST_WAIT);
        self.data_complete(transfer, data);
        clocks += u32::from(self.s.clocks);
        debug_assert!(clocks < LONGEST_DATA);
        self.s.clocks = 0;
        self.commit_data();
        Some(clocks)
    }
}
