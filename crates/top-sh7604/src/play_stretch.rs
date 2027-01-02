// SPDX-License-Identifier: MPL-2.0
//! A stretch: instructions that nothing outside the CPU can see or change.
//!
//! The turn loop charges, samples and offers at every issue. Inside a stretch
//! none of that can have an effect, so [`Sh7604::stretch`] only executes, and
//! the turn loop pays for all its clocks at once.
//!
//! The bound is exact and is known before the stretch starts. It is the lowest
//! of the peer offer, the turn's cut and the last interrupt sample before the
//! next device event ([`super::PlayPort::quiet_until`]). The caller starts no
//! stretch while an on-chip interrupt or a DMA transfer could follow one of its
//! instructions, or while a sampled level could still be accepted.
//!
//! # What runs here
//!
//! Every instruction whose fetch and operands use only the cache and the
//! memory of [`Direct`]. The forms up to [`range::LAST_STATUS`] that load SR
//! never do, because a new SR can unmask the sampled level. Nor do those after
//! [`range::LAST_HELD`]: TAS locks the bus, and the rest enter an exception or
//! sleep. Nor does a branch in a slot, which is an exception.
//!
//! SLEEP does run while no level is sampled at all. Then nothing can wake the
//! CPU before the bound, and it repeats the instruction until there.
//! Each pass costs its fetch and its issue, like any instruction. Only the
//! first one can fill a line, so the second one is the price of all the others,
//! and they need no execution.
//!
//! # Where none starts
//!
//! To start and to end a stretch costs the host more than a few instructions of
//! the turn loop. [`Short`] remembers where stretches stopped that early,
//! for example in a loop that polls a register of the board. The turn loop
//! keeps those instructions. The result is the same for any choice, so
//! this is no part of the state.
//!
//! # Clocks
//!
//! Each instruction is judged alone.
//!
//! 1. The fetch costs nothing from a resident line or RAM. Otherwise it costs
//!    its line fill, or its word in ROM. The stretch must have room for this
//!    cost and one clock for the issue, or it ends before the fetch.
//! 2. The execution costs the issue, and the fills or ROM words of its
//!    operands. An operand without room ends the stretch before its access.
//!    What was paid until then stays paid, and a filled line stays filled.
//!
//! A stretch that ends inside an instruction has paid its issue. The turn loop
//! continues in the phase returned, with the latches it would have itself, so a
//! stretch can also end between a branch and its slot.
//!
//! # Engine
//!
//! Where the code has jumped, and where a stretch starts, it offers the rest of
//! its clocks to the [`StretchEngine`] of the host, if there is one. The
//! interpreter here runs what the engine leaves.
use super::{Direct, FetchLine, Operand, Phase, read};
use crate::cache::{self, CacheControl, CodeLines, RAM_LEN, RAM_MASK};
use crate::decode::{Instruction, class, classes, decode, range};
use crate::isa::Load;
use crate::master::{Action, CycleKind, Sh7604, Size};
use top_state::MemBlock;

#[path = "play_engine.rs"]
mod engine;
pub use engine::{StretchAccess, StretchEngine, StretchLine, StretchMemory, StretchRun};

/// Not the address of any instruction.
const NO_PC: u32 = 1;

/// How a stretch ended.
pub(super) struct Stretch {
    /// Clocks used, at least one and at most the limit.
    pub clocks: u16,
    /// Clocks before the last issue: when the turn loop would have sampled
    /// the interrupt level for the last time.
    pub issue: u16,
    /// `Issue` after an instruction that retired, or the phase to continue.
    pub phase: Phase,
}

/// Addresses where a stretch ended after too few instructions to pay for itself.
#[derive(Clone, Copy, Debug)]
pub(in crate::master) struct Short([ShortEntry; Self::ENTRIES]);

#[derive(Clone, Copy, Debug)]
struct ShortEntry {
    pc: u32,
    /// How many more times the turn loop keeps the instruction at `pc`.
    left: u32,
}

impl Short {
    /// A power of two.
    const ENTRIES: usize = 64;
    /// A stretch of this many instructions is worth it.
    const WORTH: u16 = 4;
    /// The code may have another way from the same address, so a stretch is
    /// tried again after this many refusals.
    const TRIES: u32 = 63;

    /// No instruction is at an odd address.
    pub const NONE: Self = Self([ShortEntry { pc: 1, left: 0 }; Self::ENTRIES]);

    #[inline]
    fn entry(&mut self, pc: u32) -> &mut ShortEntry {
        &mut self.0[(pc >> 1) as usize % Self::ENTRIES]
    }

    /// Whether the turn loop keeps the instruction at `pc`.
    #[inline]
    pub fn keeps(&mut self, pc: u32) -> bool {
        let entry = self.entry(pc);
        let keeps = entry.pc == pc && entry.left != 0;
        entry.left -= u32::from(keeps);
        keeps
    }

    /// Records a stretch from `pc` that could not run its next instruction.
    #[inline]
    pub fn stopped(&mut self, pc: u32, retired: u16) {
        if retired < Self::WORTH {
            *self.entry(pc) = ShortEntry {
                pc,
                left: Self::TRIES,
            };
        }
    }
}

/// The part of `bytes`, which start at `base`, that holds a whole access.
fn window(base: u32, bytes: &[u8], physical: u32, len: usize) -> Option<&[u8]> {
    let at = physical.checked_sub(base)? as usize;
    bytes.get(at..at + len)
}

impl Direct<'_> {
    /// The bytes of one read, and its clocks as a line fill or without one.
    fn read(&self, physical: u32, len: usize, fill: bool) -> Option<(&[u8], u16)> {
        if let Some(ram) = &self.ram
            && let Some(bytes) = window(ram.base, ram.block.bytes(), physical, len)
        {
            return Some((bytes, if fill { u16::from(ram.fill) } else { 0 }));
        }
        self.rom.iter().find_map(|rom| {
            let bytes = window(rom.base, rom.bytes, physical, len)?;
            let words = len.div_ceil(2) as u16;
            let clocks = if fill {
                u16::from(rom.fill)
            } else {
                u16::from(rom.word) * words
            };
            Some((bytes, clocks))
        })
    }

    fn write(&mut self, physical: u32, bytes: &[u8]) -> Option<()> {
        let ram = self.ram.as_mut()?;
        let at = physical.checked_sub(ram.base)? as usize;
        ram.block.write(at, bytes).then_some(())
    }
}

/// One access that may use the cache and `mem`, in at most `room` clocks.
/// Returns its value and its clocks. `None` has changed nothing.
#[inline(never)]
fn direct_access(
    cache: &mut CacheControl,
    code: &mut CodeLines,
    data: &mut MemBlock,
    mem: &mut Direct<'_>,
    op: Operand,
    pc: u32,
    room: u16,
) -> Option<(u32, u16)> {
    let addr = op.address;
    let cached = match addr >> 29 {
        0 => cache.ccr & 1 != 0,
        1 => false,
        _ => return None,
    };
    let len = op.size as usize;
    let physical = addr & 0x1fff_ffff & !(op.size as u32 - 1);
    if op.kind.is_write() {
        mem.write(physical, &op.data.to_be_bytes()[4 - len..])?;
        // Write-through: a resident line changes with the memory.
        if cached && let Some(way) = cache.play_hit(addr) {
            cache::put(code, data, cache::index(way, addr), op.size, op.data);
        }
        return Some((0, 0));
    }
    if cached {
        if let Some(way) = cache.play_hit(addr) {
            return Some((cache::get(data, cache::index(way, addr), op.size), 0));
        }
        if let Some(way) = cache.play_replaces(addr, pc) {
            let (line, clocks) = mem.read(physical & !15, 16, true)?;
            if clocks > room {
                return None;
            }
            cache::put_line(code, data, way, addr, line.try_into().ok()?);
            cache.play_fill(addr, way);
            return Some((cache::get(data, cache::index(way, addr), op.size), clocks));
        }
    }
    let (bytes, clocks) = mem.read(physical, len, false)?;
    (clocks <= room).then(|| {
        let value = bytes.iter().fold(0, |v, &byte| v << 8 | u32::from(byte));
        (value, clocks)
    })
}

/// Issues whose instruction paid more than its issue clock. Any other one
/// lies exactly one clock before its end.
#[derive(Default)]
struct Waits {
    /// Clocks other than issues.
    clocks: u16,
    /// Offset of the last such issue.
    issue: u16,
    /// Clocks used once that instruction has retired.
    end: u16,
}

impl Waits {
    /// Pay `clocks` in the instruction that would retire at `used + 1`.
    #[inline]
    fn pay(&mut self, used: &mut u16, clocks: u16) {
        if clocks != 0 {
            self.issue = self.issue_before(*used + 1);
            *used += clocks;
            self.clocks += clocks;
            self.end = *used + 1;
        }
    }

    /// Repeat the instruction that would retire at `used + 1`, and that took
    /// `pass` clocks, `passes` more times.
    #[inline]
    fn repeat(&mut self, used: &mut u16, pass: u16, passes: u16) {
        let clocks = pass * passes;
        if pass > 1 {
            self.clocks += clocks - passes;
            self.issue += clocks;
            self.end += clocks;
        }
        *used += clocks;
    }

    /// The issue of the instruction that ends at `end`.
    #[inline]
    fn issue_before(&self, end: u16) -> u16 {
        if self.end == end { self.issue } else { end - 1 }
    }
}

impl Sh7604 {
    /// Run for up to `limit` clocks, at least one. `asleep` says that SLEEP
    /// sleeps, because no interrupt level is pending, not even a masked one.
    #[inline(never)]
    #[allow(clippy::too_many_lines)]
    pub(super) fn stretch(
        &mut self,
        mut mem: Direct<'_>,
        line: &mut FetchLine,
        limit: u16,
        asleep: bool,
    ) -> Stretch {
        /// The array at a fixed size, for the contiguous word fetch.
        fn array(data: &MemBlock) -> &[u8; RAM_LEN] {
            data.bytes().try_into().expect("SH-2 cache size")
        }
        let s = &mut self.s;
        let mut bytes = array(&self.data);
        let mut hint = *line;
        let start = s.regs.pc;
        let mut pc = start;
        let mut slot = s.slot;
        // Clocks of the instructions that retired, plus the waits that the
        // current one has paid.
        let mut used = 0;
        let mut waits = Waits::default();
        // Keep the last retired word in a register; only the exit latches
        // need the word or its deferral class.
        let mut last_word = 0;
        // The engine is asked at an instruction that does not follow the last
        // one, and again after the instruction that it could not run.
        let mut next = NO_PC;
        let mut again = false;
        // Whether a pass of SLEEP has retired. Nothing ends the sleep here.
        let mut slept = false;
        // Everything between two reads of `bytes` that can write the array.
        macro_rules! access {
            ($operand:expr) => {{
                let operand = $operand;
                let result = direct_access(
                    &mut s.cache,
                    &mut self.code_lines,
                    &mut self.data,
                    &mut mem,
                    operand,
                    pc,
                    limit - used - 1,
                );
                bytes = array(&self.data);
                result.map(|(value, clocks)| {
                    hint.access(operand.address);
                    waits.pay(&mut used, clocks);
                    value
                })
            }};
        }
        // The third value counts the operands that an interrupted instruction
        // has completed.
        let (phase, fetched, operand) = loop {
            if pc != next
                && used != limit
                && slot.is_none()
                && let Some(engine) = &mut self.engine
            {
                s.regs.pc = pc;
                let mut memory = StretchMemory {
                    cache: &mut s.cache,
                    code: &mut self.code_lines,
                    data: &mut self.data,
                    mem: &mut mem,
                    line: &mut hint,
                    waits: &mut waits,
                    limit,
                };
                let run = engine.run(&mut s.regs, &mut memory, u32::from(limit - used));
                debug_assert!(run.clocks <= u32::from(limit - used));
                bytes = array(&self.data);
                pc = s.regs.pc;
                slot = run.slot;
                used += run.clocks as u16;
                last_word = run.word.unwrap_or(last_word);
                again = run.retired != 0;
            }
            next = if again { NO_PC } else { pc.wrapping_add(2) };
            again = false;
            if used == limit {
                break (Phase::Issue, last_word, 0);
            }
            let index = if let Some(index) = hint.get(pc) {
                Some(index)
            } else if pc >> 29 == 0
                && s.cache.ccr & 1 != 0
                && let Some(way) = s.cache.play_hit(pc)
            {
                hint = FetchLine {
                    base: pc & !15,
                    index: cache::index(way, pc & !15),
                };
                // Use the same line offset as a hint hit, so the common
                // fetch needs only the low four PC bits on either path.
                Some(hint.index_at(pc))
            } else {
                None
            };
            let word = match index {
                Some(index) if index < RAM_MASK => {
                    u16::from_be_bytes([bytes[index], bytes[index + 1]])
                }
                // Only a word starting at the last byte wraps across the array.
                Some(_) => u16::from_be_bytes([bytes[RAM_MASK], bytes[0]]),
                None => {
                    let fetch = Operand {
                        kind: CycleKind::Fetch,
                        ..read(pc, Size::Word)
                    };
                    let Some(value) = access!(fetch) else {
                        break (Phase::Fetch, last_word, 0);
                    };
                    value as u16
                }
            };
            let op = decode(word);
            let code = op as u8;
            if code <= range::LAST_REGISTER {
                s.regs.apply_register_form(op, word);
                pc = slot.take().unwrap_or(pc.wrapping_add(2));
            } else if code > range::LAST_HELD {
                if !asleep || slot.is_some() || !matches!(op, Instruction::Sleep) {
                    break (Phase::Execute, word, 0);
                }
                if slept {
                    let pass = used + 1 - waits.issue_before(used + 1);
                    let passes = (limit - used - 1) / pass;
                    waits.repeat(&mut used, pass, passes);
                    crate::counts::add(6, passes.into());
                }
                slept = true;
            } else if code <= range::LAST_BRANCH {
                if slot.is_some() {
                    break (Phase::Execute, word, 0);
                }
                s.regs.pc = pc;
                (pc, slot, _) = s.regs.branch_flow(op, word, false);
            } else if code <= range::LAST_LOAD {
                let Some(load) = Load::decode(op) else {
                    unreachable!("load range");
                };
                let base = slot.map_or(pc.wrapping_add(4), |v| v.wrapping_add(2));
                let operand = load.address(&s.regs, word, base);
                let addr = operand.address;
                let value = if addr >> 29 == 0
                    && s.cache.ccr & 1 != 0
                    && let Some(way) = s.cache.play_hit(addr)
                {
                    hint.cached_access(addr);
                    cache::get(&self.data, cache::index(way, addr), operand.size)
                } else if let Some(value) = access!(operand) {
                    value
                } else {
                    break (Phase::Execute, word, 0);
                };
                load.postincrement(&mut s.regs, word, addr);
                load.writeback(&mut s.regs, word, value);
                pc = slot.take().unwrap_or(pc.wrapping_add(2));
            } else if code <= range::LAST_INTERNAL {
                s.regs.apply_internal_form(op, word);
                pc = slot.take().unwrap_or(pc.wrapping_add(2));
            } else if code <= range::LAST_STORE {
                // The turn loop must be able to repeat a predecrement.
                let n = usize::from(word >> 8 & 15);
                let pointer = s.regs.r[n];
                let operand = s.regs.store_operand(op, word);
                if access!(operand).is_none() {
                    s.regs.r[n] = pointer;
                    break (Phase::Execute, word, 0);
                }
                pc = slot.take().unwrap_or(pc.wrapping_add(2));
            } else if code <= range::LAST_STATUS {
                break (Phase::Execute, word, 0);
            } else {
                // Up to two operands. Their pointers move with each request,
                // which the turn loop must be able to repeat.
                s.regs.pc = pc;
                let mut beat = 0;
                let mut values = [0; 2];
                let (n, m) = (usize::from(word >> 8 & 15), usize::from(word >> 4 & 15));
                let done = loop {
                    let pointers = [s.regs.r[n], s.regs.r[m]];
                    let isa = self.config.isa;
                    match s.regs.execute_decoded(op, word, slot, beat, values, isa) {
                        Action::Access(operand) => {
                            let Some(value) = access!(operand) else {
                                [s.regs.r[n], s.regs.r[m]] = pointers;
                                break false;
                            };
                            values[usize::from(beat)] = value;
                            beat += 1;
                        }
                        Action::Retire { slot_target, .. } => {
                            slot = slot_target;
                            break true;
                        }
                        Action::Exception { .. } | Action::Sleep => unreachable!("held range"),
                    }
                };
                if !done {
                    if beat != 0 {
                        s.values = values;
                    }
                    break (Phase::Execute, word, beat);
                }
                pc = s.regs.pc;
            }
            last_word = word;
            used += 1;
        };
        let retired = used - waits.clocks;
        if phase != Phase::Issue {
            self.short.stopped(start, retired);
        }
        s.regs.pc = pc;
        s.slot = slot;
        // Only a fetched word resets the operand latch. A fetch that ends the
        // stretch at once must preserve the latches, including IRQ deferral.
        if retired != 0 || phase == Phase::Execute {
            s.word = fetched;
            s.operand = operand;
        }
        if retired != 0 {
            s.irq_defer = classes(decode(last_word)) & class::SYSTEM_TRANSFER != 0;
            self.retired = self.retired.wrapping_add(u64::from(retired));
        }
        *line = hint;
        // An interrupted instruction has paid its issue.
        let clocks = used + u16::from(phase != Phase::Issue);
        Stretch {
            clocks,
            issue: waits.issue_before(clocks),
            phase,
        }
    }
}
