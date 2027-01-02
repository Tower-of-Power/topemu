// SPDX-License-Identifier: MPL-2.0
//! Demand-only cartridge interpreter.
//! The board owns the continuation alongside the two independent clocks.
//!
//! Debugger contract (ADR-0013, instruction step). Sampled external levels
//! and on-chip sources report acceptance only when they start a frame.
//! The last vector read commits the handler PC. An interrupt ends there
//! without retiring an instruction. A synchronous exception instead ends
//! the trapping instruction there. A sleeping pass has no such boundary.
//!
//! Official, Hitachi SH7604 Hardware Manual rev. 4.0, tables 4.3 and
//! 4.6, §§4.3.1–2. CPU word and longword operands must be aligned.
//! The FE register page excludes longwords and FF excludes bytes. An
//! invalid width or alignment raises vector 9 before a register strobe.
#![allow(clippy::cast_possible_truncation)]
use super::{Action, CycleKind, Operand, Sh7604, Size, cache};
use crate::decode::{class, classes, decode};
use crate::isa::Load;
use top_state::{MemBlock, pod_enum, pod_struct};

const TICK: u64 = top_time::SH2_TICKS as u64;

/// Admission is separate from the effect. In particular a retry never
/// samples a word, and a paid word is never admitted a second time.
pub enum Admission {
    Word(u8),
    InvalidCartridge,
    RetryMd,
    RetryBoth,
    PaletteEntry,
    Denied,
}

/// Memory that a CPU may use inside a stretch without asking the port.
///
/// An access here equals the port's own path for the same address in every
/// result, and has no other effect: nothing waits, answers or changes except
/// the bytes. What a board leaves out is always correct. Such an access ends
/// the stretch and the turn loop performs it.
pub struct Direct<'a> {
    pub ram: Option<Ram<'a>>,
    pub rom: &'a [Rom<'a>],
}

/// Read and write memory. An access through the cache-through area or with the
/// cache off takes no clock, like [`PlayPort::sdram`].
pub struct Ram<'a> {
    /// Physical address of the first byte (bits 28 to 0).
    pub base: u32,
    pub block: &'a mut MemBlock,
    /// Clocks of one line fill.
    pub fill: u8,
}

/// Read only memory. A write here ends the stretch.
pub struct Rom<'a> {
    /// Physical address of the first byte (bits 28 to 0).
    pub base: u32,
    pub bytes: &'a [u8],
    /// Clocks of one word without the cache. A longword is two words.
    pub word: u8,
    /// Clocks of one line fill: its eight words and its tail.
    pub fill: u8,
}

pub trait PlayPort {
    /// Clocks that a CPU runs before it offers the turn to its peer. At most
    /// 255: the clocks left are one saved byte. A change needs a new identity
    /// of the board's schedule.
    const STRETCH: u16 = 10;
    const OBSERVED: bool;
    const PRO_CART: bool = false;
    /// Whether [`Self::accessed`] does anything.
    const DATA: bool = false;
    const SH2_TRACE: bool = false;
    fn sh2_trace(&mut self, _master: u8, _build: impl FnOnce() -> top_bus::observe::Sh2TraceEvent) {
    }
    fn instruction(&mut self, pc: u32, at: u64);
    fn retired(&mut self, at: u64);
    /// Keep debugger history across turns, even without an observer.
    fn retain_interrupt(&mut self, _accepted: Option<u64>) {}
    /// An asynchronous entry started at this tick.
    fn accepted(&mut self, _at: u64) {}
    /// The vector read committed at this tick, before any handler issue.
    fn handler_entry(&mut self, _pc: u32, _at: u64) {}
    /// A data access of the CPU, not of its DMAC, completed in this tick.
    /// `data` is the write payload or the value read.
    fn accessed(&mut self, _op: Operand, _data: u32, _at: u64) {}
    fn interrupt(&mut self, at: u64) -> u8;
    /// The last edge at which [`Self::interrupt`] must still answer as it
    /// just did, if this CPU accesses only its cache and [`Self::direct`]
    /// until then. None of [`Self::requests`] may rise until then either. An
    /// edge in the past promises nothing.
    fn quiet_until(&self) -> u64 {
        0
    }
    /// What a stretch may use without this port. Asked at the start of each
    /// stretch and valid until it ends.
    fn direct(&mut self) -> Direct<'_> {
        Direct {
            ram: None,
            rom: &[],
        }
    }
    fn acknowledge_reset(&mut self);
    fn requests(&self) -> [bool; 2];
    fn release_pwm(&mut self);
    fn admit(&mut self, op: Operand, at: u64, entered: bool, retry: bool, dma: bool) -> Admission;
    fn external_fill_tail(&self, _address: u32) -> u8 {
        12
    }
    /// Whether both CPUs can see what an access at this physical address reads
    /// or changes. The CPU then offers the turn once it has paid for the
    /// access and before the access takes effect, so such accesses take effect
    /// in the order of their clocks. Its DMAC makes no offer.
    fn shared(&self, _address: u32) -> bool {
        false
    }
    /// A whole cache line the board would deliver without charging a clock.
    /// It must equal the eight word effects it replaces, which must have no
    /// side effect of their own. `None` takes the word path.
    fn free_line(&self, _base: u32) -> Option<[u32; 4]> {
        None
    }
    fn effect(&mut self, op: Operand, at: u64, dma: bool) -> u32;
    fn sdram(&mut self, op: Operand, at: u64, dma: bool) -> u32;
    fn capture(&self, base: u32) -> [u32; 4];
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    ResetPc,
    ResetSp,
    Issue,
    Fetch,
    Execute,
    PushSr,
    PushPc,
    Vector,
    Dma,
    Read,
    Write,
    Memory,
    Boot,
}
pod_enum!(Phase:u8{ResetPc=0,ResetSp=1,Issue=2,Fetch=3,Execute=4,PushSr=5,PushPc=6,Vector=7,Dma=8,Read=9,Write=10,Memory=11,Boot=12});

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Beat {
    #[default]
    Start,
    Admit,
    Palette,
    Effect,
    Filled,
    Waiting,
}
pod_enum!(Beat:u8{Start=0,Admit=1,Palette=2,Effect=3,Filled=4,Waiting=5});

#[derive(Clone, Copy)]
pub struct PlayState {
    phase: Phase,
    resume: Phase,
    beat: Beat,
    op: Option<Operand>,
    value: u32,
    index: u8,
    fill: Option<u8>,
    line: [u32; 4],
    owed: u8,
    peer: u8,
    // Once the clocks to the next offer to the MD. At an SH endpoint the MD
    // already waits at the outer target, so nothing could follow from it.
    // Zero since then. A state saved before may hold up to 50.
    md: u8,
    dma: u8,
    unit: u8,
    irq: bool,
    held: bool,
    // Next internal source after a suspended interrupt frame. Zero for external entry.
    service: u8,
}
pod_struct!(PlayState {
    1=>phase:Phase,2=>resume:Phase,3=>beat:Beat,4=>op:Option<Operand>,5=>value:u32,
    6=>index:u8,7=>fill:Option<u8>,8=>line:[u32;4],9=>owed:u8,10=>peer:u8,11=>md:u8,
    12=>dma:u8,13=>unit:u8,14=>irq:bool,15=>held:bool,16=>service:u8,
});

impl PlayState {
    /// Continuation of a CPU leaving power-on reset, also installed while the
    /// board holds RES.
    const POWER_ON: Self = Self {
        // Power-on reset reads PC from 0, then SP from 4 (reset table in the
        // crate header).
        phase: Phase::ResetPc,
        // No bus access is in progress. `begin` writes these before use, and
        // each access restores them at its end.
        resume: Phase::ResetPc,
        beat: Beat::Start,
        op: None,
        value: 0,
        index: 0,
        fill: None,
        line: [0; 4],
        // No paid clocks remain from a cut.
        owed: 0,
        // Expired turn counter: the first charged step offers the peer, then
        // reloads `PlayPort::STRETCH`. A scheduling choice, not chip state.
        peer: 0,
        md: 0,
        // A DMA pass starts at channel 0, unit 0.
        dma: 0,
        unit: 0,
        // No interrupt level was sampled and no service pass is suspended.
        irq: false,
        service: 0,
        // The next turn with RES asserted applies the reset once.
        held: false,
    };

    #[must_use]
    pub fn valid(&self) -> bool {
        // Any clock count in `peer` is a turn that ends.
        self.service <= 4
            && self.md <= 50
            && self.owed <= 12
            && self.dma <= 2
            && self.unit < 8
            && self.fill.is_none_or(|way| way < 4)
            && self.index <= 8
            && (self.fill.is_some() || self.index == 0 || self.split_word())
            && (self.phase != Phase::Memory
                || matches!(
                    self.resume,
                    Phase::Execute
                        | Phase::Read
                        | Phase::Write
                        | Phase::ResetSp
                        | Phase::Boot
                        | Phase::PushPc
                        | Phase::Vector
                        | Phase::Issue
                ))
            && (self.phase == Phase::Memory || self.beat == Beat::Start)
            && (self.phase == Phase::Memory) == self.op.is_some()
            && self.resume != Phase::Memory
            && (self.beat != Beat::Filled || self.fill.is_some())
            && (self.index < 8 || self.beat == Beat::Filled)
            && (!matches!(self.phase, Phase::Read | Phase::Write) || self.dma < 2)
    }
    #[must_use]
    pub fn offer_at_cut(&self) -> bool {
        self.owed != 0 && self.owed >= self.peer
    }
    #[must_use]
    pub fn split_word(&self) -> bool {
        self.op.is_some_and(|op| op.size == Size::Long) && self.index == 1
    }
    fn begin(&mut self, op: Operand, resume: Phase) {
        self.op = Some(op);
        self.phase = Phase::Memory;
        self.resume = resume;
        self.beat = Beat::Start;
        self.value = 0;
        self.index = 0;
        self.fill = None;
    }
}

// An uncached SDRAM operand neither charges clocks nor yields to the peer.
// Complete it here, with the result of `begin` and `finish_play_access`.
#[inline]
fn immediate_sdram(port: &mut impl PlayPort, op: Operand, at: u64) -> Option<u32> {
    if op.address.wrapping_sub(0x2600_0000) >= 0x4_0000 {
        return None;
    }
    let address = op.address & 0x1fff_ffff & !(op.size as u32 - 1);
    Some(port.sdram(Operand { address, ..op }, at, false))
}

impl Default for PlayState {
    #[inline]
    fn default() -> Self {
        Self::POWER_ON
    }
}

fn read(address: u32, size: Size) -> Operand {
    Operand {
        address,
        size,
        kind: CycleKind::Read,
        data: 0,
    }
}

/// The cache line of the last fetch hit: a derived hint, never saved.
///
/// While it holds, the next fetch from the line needs no way search, and no
/// LRU update either: repeating the newest touch of a set changes nothing.
/// A matching tag alone would not be enough for that, so the hint ends with
/// every access that can change the set: a purge, an address or data array
/// access, a cache control access, and a hit or fill in the same set.
///
/// The owner keeps one per CPU across consecutive turns and must start from
/// [`Sh7604::play_line`] whenever anything but [`Sh7604::play_turn`] ran on
/// that CPU.
#[derive(Clone, Copy)]
pub struct FetchLine {
    /// Line address, or an odd value that no line has.
    base: u32,
    index: usize,
}

impl FetchLine {
    const NONE: Self = Self { base: 1, index: 0 };

    #[inline]
    fn get(self, pc: u32) -> Option<usize> {
        (pc & !15 == self.base).then_some(self.index_at(pc))
    }

    #[inline]
    fn index_at(self, pc: u32) -> usize {
        self.index | (pc & 15) as usize
    }

    #[inline]
    fn cached_access(&mut self, addr: u32) {
        if (addr ^ self.base) & 0x3f0 == 0 {
            *self = Self::NONE;
        }
    }

    /// Any access that leaves the resident path, before it takes effect.
    #[inline]
    fn access(&mut self, addr: u32) {
        match addr >> 29 {
            0 => self.cached_access(addr),
            1 => {} // Cache-through: neither looks up nor allocates.
            _ => *self = Self::NONE,
        }
    }
}

impl Sh7604 {
    /// The fetch line of a CPU that starts a series of turns.
    ///
    /// # Panics
    /// The turns read instructions from the cache array as they stand there,
    /// so a processor with a fetch mask has no such line and cannot use them.
    #[must_use]
    pub fn play_line(&self) -> FetchLine {
        assert!(
            !self.fetch_masked(),
            "a processor with a fetch mask has no Play turns"
        );
        FetchLine::NONE
    }

    // Paid clocks can cross a public cut. Deliver the entire step once,
    // before sampling its effect. No periodic offer inside a multi-clock step.
    #[inline]
    fn play_charge<P: PlayPort>(&mut self, p: &mut PlayState, n: u8, until: u64) -> bool {
        self.s.now += u64::from(n) * TICK;
        if self.s.now >= until {
            p.owed = n;
            return true;
        }
        self.endpoint::<P>(p, n)
    }
    #[inline]
    fn endpoint<P: PlayPort>(&mut self, p: &mut PlayState, n: u8) -> bool {
        self.s.peripherals.play_step(u16::from(n));
        let offer = p.peer <= n;
        p.peer = if offer { P::STRETCH as u8 } else { p.peer - n };
        offer
    }

    fn play_exception<P: PlayPort>(
        &mut self,
        p: &mut PlayState,
        port: &mut P,
        level: u8,
        vector: u8,
        pc: u32,
    ) {
        let s = &mut self.s;
        s.clear_operands();
        s.stack_sr = s.regs.sr;
        s.stack_pc = pc;
        s.slot = None;
        s.vector = vector;
        // Preserve the entry kind across a cut. The sampled pin alone
        // would misclassify a trap with a masked IRQ or an on-chip IRQ.
        s.asynchronous_entry = level != 0;
        if s.asynchronous_entry {
            port.retain_interrupt(Some(s.now));
            if P::OBSERVED {
                port.accepted(s.now);
            }
            s.regs.sr = (s.regs.sr & !0xf0) | (u32::from(level) << 4);
            self.last_interrupt = Some(s.now);
        }
        p.phase = Phase::PushSr;
    }

    /// Returns at a peer offer or the enclosing exclusive cut.
    #[allow(clippy::too_many_lines)]
    #[inline(never)]
    pub fn play_turn<P: PlayPort>(
        &mut self,
        p: &mut PlayState,
        port: &mut P,
        hint: &mut FetchLine,
        start: u64,
        until: u64,
        released: bool,
    ) -> u64 {
        const { assert!(P::STRETCH != 0 && P::STRETCH <= u8::MAX as u16) }
        debug_assert!(!self.fetch_masked(), "see `play_line`");
        if !released {
            *hint = FetchLine::NONE;
            if !p.held {
                port.retain_interrupt(None);
                self.reset(false);
                self.s.peripherals.dma = crate::dma::Dma::POWER;
                *p = PlayState {
                    held: true,
                    ..PlayState::default()
                };
            }
            self.s.now = until.div_ceil(TICK) * TICK;
            return until;
        }
        p.held = false;
        if self.s.now >= until {
            return until;
        }
        if p.owed != 0 {
            let n = core::mem::take(&mut p.owed);
            if self.endpoint::<P>(p, n) && self.s.now > start {
                return self.s.now;
            }
        }
        let mut line = *hint;
        loop {
            let s = &mut self.s;
            match p.phase {
                Phase::Issue | Phase::Fetch | Phase::Execute => {
                    // Stay in one dispatch for a resident instruction. A
                    // suspended fetch or operand rejoins at its unpaid phase.
                    if p.phase == Phase::Issue {
                        let level = port.interrupt(s.now);
                        p.irq = level != 0;
                        if level != 0
                            && s.slot.is_none()
                            && !s.irq_defer
                            && (level == 14 || level > ((s.regs.sr >> 4) & 15) as u8)
                        {
                            if level == 14 {
                                port.acknowledge_reset();
                            }
                            self.play_exception(p, port, level, 64 + level / 2, self.s.regs.pc);

                            continue;
                        }
                        let mask = (s.regs.sr >> 4) as u8 & 15;
                        let chip = &s.peripherals;
                        let dma = chip.dma.play_enabled();
                        let internal = chip.play_interrupts_enabled();
                        // Code in the other areas would leave at once. An
                        // enabled DMAC or source may still have nothing to do
                        // after any instruction of the stretch: nothing that
                        // runs there reaches its registers, and the port
                        // bounds the requests.
                        if !P::OBSERVED
                            && s.regs.pc >> 29 <= 1
                            && (level == 0 || level != 14 && level <= mask)
                            && !self.short.keeps(s.regs.pc)
                            && (!dma || chip.dma.play_select(0, port.requests()).is_none())
                            && (!internal || chip.play_interrupts_quiet(mask))
                        {
                            let sample = port.quiet_until().max(s.now).saturating_add(TICK);
                            let room = sample.min(until - 1).saturating_sub(s.now);
                            let offer = u64::from(p.peer.saturating_sub(1));
                            // Most offers come first. They need no division.
                            let limit = if room >= offer * TICK {
                                offer as u16
                            } else {
                                (room / TICK) as u16
                            };
                            if limit != 0 {
                                let first = s.now;
                                let run = {
                                    use core::sync::atomic::Ordering::Relaxed;
                                    use crate::counts as k;
                                    k::CPU.store(usize::from(self.config.master == 4), Relaxed);
                                    k::add(0, 1);
                                    let sample = k::get(0) % 32 == 0;
                                    k::SAMPLE.store(sample, Relaxed);
                                    let (retired, slept, made) =
                                        (self.retired, k::get(6), k::get(28));
                                    let from = if sample { k::clock() } else { 0 };
                                    let run = self.stretch(
                                        port.direct(),
                                        &mut line,
                                        limit,
                                        level == 0,
                                    );
                                    let to = if sample { k::clock() } else { 0 };
                                    let retired =
                                        self.retired - retired - (k::get(6) - slept);
                                    k::add(1, retired);
                                    k::add(2, run.clocks.into());
                                    if sample {
                                        k::SAMPLE.store(false, Relaxed);
                                        k::add(3, 1);
                                        k::add(4, retired);
                                        k::add(5, to - from - (k::get(28) - made));
                                        let zero = k::clock();
                                        k::add(35, k::clock() - zero);
                                    }
                                    run
                                };
                                debug_assert!(run.clocks <= limit);
                                self.s.now += u64::from(run.clocks) * TICK;
                                self.s.peripherals.play_step(run.clocks);
                                p.peer -= run.clocks as u8;
                                // The turn loop scans and releases the
                                // requests after each instruction. Only the
                                // scan after the last one is left to do.
                                let scans = dma || internal;
                                let ended = run.phase == Phase::Issue;
                                if scans && (ended || run.issue != 0) {
                                    p.dma = 0;
                                }
                                if run.issue != 0 {
                                    port.release_pwm();
                                    let last = first + u64::from(run.issue) * TICK;
                                    let same = port.interrupt(last);
                                    debug_assert_eq!(same, level, "the level moved in a stretch");
                                }
                                p.phase = run.phase;
                                if ended && scans {
                                    debug_assert!(
                                        self.s.peripherals.play_irq(mask, 0).is_none(),
                                        "a source rose in a stretch"
                                    );
                                    p.phase = Phase::Dma;
                                } else if ended {
                                    port.release_pwm();
                                }
                                continue;
                            }
                        }
                        p.phase = Phase::Fetch;
                        // Specialize the one-clock issue step. Multi-clock
                        // transfers still use the same endpoint below.
                        s.now += TICK;
                        if s.now >= until {
                            p.owed = 1;
                            break;
                        }
                        if self.endpoint::<P>(p, 1) {
                            break;
                        }
                    }
                    let s = &mut self.s;
                    if p.phase == Phase::Fetch {
                        let pc = s.regs.pc;
                        if P::OBSERVED {
                            port.instruction(pc, s.now);
                        }
                        s.operand = 0;
                        if let Some(index) = line.get(pc) {
                            s.word = cache::get(&self.data, index, Size::Word) as u16;
                            p.phase = Phase::Execute;
                        } else if pc >> 29 == 0
                            && s.cache.ccr & 1 != 0
                            && let Some(way) = s.cache.play_hit(pc)
                        {
                            line = FetchLine {
                                base: pc & !15,
                                index: cache::index(way, pc & !15),
                            };
                            s.word =
                                cache::get(&self.data, cache::index(way, pc), Size::Word) as u16;
                            p.phase = Phase::Execute;
                        } else {
                            let fetch = Operand {
                                kind: CycleKind::Fetch,
                                ..read(pc, Size::Word)
                            };
                            let Some(value) = immediate_sdram(port, fetch, s.now) else {
                                p.begin(fetch, Phase::Execute);
                                continue;
                            };
                            s.word = value as u16;
                            p.phase = Phase::Execute;
                        }
                    }
                    // A demand fetch can suspend after the PC probe. Only
                    // the first EX consumes a word, never an operand resume.
                    if P::OBSERVED && P::SH2_TRACE && s.operand == 0 {
                        let master = self.config.master;
                        port.sh2_trace(master, || s.trace_instruction(master, s.now));
                    }
                    let op = decode(s.word);
                    let kind = classes(op);
                    let pc = s.regs.pc;
                    // A pass that stays asleep is no instruction boundary
                    // (ADR-0013: a step on a sleeping CPU stays pending).
                    let mut asleep = false;
                    if kind & class::REGISTER != 0 {
                        s.regs.register_effect(op, s.word);
                        s.regs.pc = s.slot.take().unwrap_or(pc.wrapping_add(2));
                    } else if matches!(op, crate::decode::Instruction::Sleep) && s.slot.is_none() {
                        // Repeat the cached instruction until an IRQ is sampled.
                        // Every issue still clocks peripherals and offers the peer.
                        asleep = !p.irq;
                        if p.irq {
                            s.regs.pc = pc.wrapping_add(2);
                        }
                    } else if s.slot.is_none() && kind & class::BRANCH != 0 {
                        (s.regs.pc, s.slot, _) = s.regs.branch_flow(op, s.word, false);
                    } else if kind & class::LOAD != 0
                        && let Some(load) = Load::decode(op)
                    {
                        let value = if s.operand == 0 {
                            let base = s.slot.map_or(pc.wrapping_add(4), |v| v.wrapping_add(2));
                            let operand = load.address(&s.regs, s.word, base);
                            load.postincrement(&mut s.regs, s.word, operand.address);
                            let addr = operand.address;
                            if addr >> 29 == 0
                                && s.cache.ccr & 1 != 0
                                && let Some(way) = s.cache.play_hit(addr)
                            {
                                line.cached_access(addr);
                                let value =
                                    cache::get(&self.data, cache::index(way, addr), operand.size);
                                s.play_operand(port, self.config.master, operand, value);
                                value
                            } else if let Some(value) = immediate_sdram(port, operand, s.now) {
                                s.play_operand(port, self.config.master, operand, value);
                                value
                            } else {
                                p.begin(operand, Phase::Execute);
                                continue;
                            }
                        } else {
                            s.values[0]
                        };
                        load.writeback(&mut s.regs, s.word, value);
                        s.regs.pc = s.slot.take().unwrap_or(pc.wrapping_add(2));
                    } else if kind & class::STORE != 0 {
                        if s.operand == 0 {
                            let operand = s.regs.store_operand(op, s.word);
                            let Some(value) = immediate_sdram(port, operand, s.now) else {
                                p.begin(operand, Phase::Execute);
                                continue;
                            };
                            s.play_operand(port, self.config.master, operand, value);
                        }
                        s.regs.pc = s.slot.take().unwrap_or(pc.wrapping_add(2));
                    } else {
                        match s.regs.execute_decoded(
                            op,
                            s.word,
                            s.slot,
                            s.operand,
                            s.values,
                            self.config.isa,
                        ) {
                            Action::Access(operand) => {
                                p.begin(operand, Phase::Execute);
                                continue;
                            }
                            Action::Retire { slot_target, .. } => s.slot = slot_target,
                            Action::Exception { vector, saved_pc } => {
                                self.play_exception(p, port, 0, vector, saved_pc);
                                continue;
                            }
                            Action::Sleep => {
                                asleep = !p.irq;
                                if !p.irq {
                                    s.regs.pc = pc;
                                }
                                s.slot = None;
                            }
                        }
                    }
                    s.clear_operands();
                    s.irq_defer = kind & class::SYSTEM_TRANSFER != 0;
                    self.retired = self.retired.wrapping_add(1);
                    if P::OBSERVED && !asleep {
                        port.retired(s.now);
                    }
                    if !s.peripherals.dma.play_enabled() && !s.peripherals.play_interrupts_enabled()
                    {
                        port.release_pwm();
                        p.phase = Phase::Issue;
                        continue;
                    }
                    p.dma = 0;
                    p.phase = Phase::Dma;
                    if s.slot.is_none() {
                        self.play_service(p, port);
                    }
                }
                Phase::Dma => {
                    if s.peripherals.dma.play_enabled()
                        && let Some(i) = s.peripherals.dma.play_select(p.dma, port.requests())
                    {
                        p.dma = i;
                        p.unit = 0;
                        p.phase = Phase::Read;
                    } else {
                        port.release_pwm();
                        p.phase = Phase::Issue;
                    }
                }
                Phase::Read | Phase::Write => {
                    let op = s.peripherals.dma.play_operand(p.dma, p.unit, p.value);
                    p.begin(
                        op,
                        if p.phase == Phase::Read {
                            Phase::Write
                        } else {
                            Phase::Read
                        },
                    );
                }
                Phase::ResetPc => p.begin(read(0, Size::Long), Phase::ResetSp),
                Phase::ResetSp => p.begin(read(4, Size::Long), Phase::Boot),
                Phase::Boot => unreachable!(),
                Phase::PushSr | Phase::PushPc => {
                    let sr = p.phase == Phase::PushSr;
                    s.regs.r[15] = s.regs.r[15].wrapping_sub(4);
                    p.begin(
                        Operand {
                            address: s.regs.r[15],
                            size: Size::Long,
                            kind: CycleKind::Write,
                            data: if sr { s.stack_sr } else { s.stack_pc },
                        },
                        if sr { Phase::PushPc } else { Phase::Vector },
                    );
                }
                Phase::Vector => p.begin(
                    read(s.regs.vbr.wrapping_add(4 * u32::from(s.vector)), Size::Long),
                    Phase::Issue,
                ),
                Phase::Memory => {
                    if let Some(op) = p.op {
                        line.access(op.address);
                    }
                    if self.play_memory(p, port, until) && (self.s.now > start || p.owed != 0) {
                        break;
                    }
                }
            }
        }
        *hint = line;
        self.s.now.min(until)
    }
}

impl super::Scalars {
    /// An instruction leaves no completed operand behind, so the state after
    /// it does not depend on the path of its accesses.
    #[inline]
    fn clear_operands(&mut self) {
        if self.operand != 0 {
            self.operand = 0;
            self.values = [0; 2];
        }
    }

    fn play_operand<P: PlayPort>(&self, port: &mut P, master: u8, op: Operand, value: u32) {
        if P::OBSERVED && P::SH2_TRACE {
            port.sh2_trace(master, || self.trace_operand(master, self.now, op, value));
        }
        if P::DATA {
            port.accessed(
                op,
                if op.kind.is_write() { op.data } else { value },
                self.now,
            );
        }
    }
}

impl Sh7604 {
    // Each accepted source raises the mask before the next source is
    // tested. Completing a frame resumes this scan, then the one DMAC pass.
    #[inline]
    fn play_service(&mut self, p: &mut PlayState, port: &mut impl PlayPort) {
        let mask = (self.s.regs.sr >> 4) as u8 & 15;
        if let Some((level, vector, next)) = self.s.peripherals.play_irq(mask, p.service) {
            p.service = next;
            self.play_exception(p, port, level, vector, self.s.regs.pc);
        } else {
            p.service = 0;
            p.phase = Phase::Dma;
        }
    }

    fn finish_play_access<P: PlayPort>(&mut self, p: &mut PlayState, port: &mut P, value: u32) {
        let s = &mut self.s;
        let op = p.op.take().expect("active access");
        if p.resume == Phase::Execute && op.kind != CycleKind::Fetch {
            s.play_operand(port, self.config.master, op, value);
        } else if P::DATA && !matches!(p.resume, Phase::Execute | Phase::Read | Phase::Write) {
            let data = if op.kind.is_write() { op.data } else { value };
            port.accessed(op, data, s.now);
        }
        p.phase = p.resume;
        // Back to the latches of a turn without an access, so that a saved
        // state does not tell which path the last one took.
        p.resume = Phase::ResetPc;
        p.value = 0;
        p.index = 0;
        p.beat = Beat::Start;
        if p.fill.take().is_some() {
            p.line = [0; 4];
        }
        match p.phase {
            Phase::Execute if op.kind == CycleKind::Fetch => s.word = value as u16,
            Phase::Execute => {
                s.values[usize::from(s.operand)] = value;
                s.operand += 1;
            }
            Phase::Read | Phase::Write => {
                if p.phase == Phase::Write {
                    p.value = value;
                }
                p.unit += 1;
                if s.peripherals.dma.play_complete(p.dma, p.unit) {
                    p.dma += 1;
                    p.unit = 0;
                    p.phase = Phase::Dma;
                }
            }
            Phase::ResetSp => s.regs.pc = value,
            Phase::Boot => {
                s.regs.r[15] = value;
                p.phase = Phase::Issue;
            }
            Phase::Issue => {
                s.regs.pc = value;
                if s.asynchronous_entry {
                    if P::OBSERVED {
                        port.handler_entry(value, s.now);
                    }
                    port.retain_interrupt(None);
                    s.asynchronous_entry = false;
                } else if P::OBSERVED {
                    port.retired(s.now);
                }
                if p.service != 0 {
                    self.play_service(p, port);
                }
            }
            _ => {}
        }
    }

    #[allow(clippy::too_many_lines)]
    fn play_memory<P: PlayPort>(&mut self, p: &mut PlayState, port: &mut P, until: u64) -> bool {
        let op = p.op.expect("active access");
        let addr = op.address;
        let write = op.kind.is_write();
        let dma = matches!(p.resume, Phase::Read | Phase::Write);
        let physical = addr & 0x1fff_ffff & !(op.size as u32 - 1);
        if p.beat == Beat::Start {
            if p.resume == Phase::Execute
                && addr >= 0xffff_fe00
                && (addr & (op.size as u32 - 1) != 0
                    || (addr < 0xffff_ff00 && op.size == Size::Long)
                    || (addr >= 0xffff_ff00 && op.size == Size::Byte))
            {
                p.op = None;
                self.play_exception(p, port, 0, 9, self.s.regs.pc.wrapping_add(2));
                return false;
            }
            let c = &mut self.s.cache;
            let value = if dma {
                None
            } else {
                match addr >> 29 {
                    0 if c.ccr & 1 != 0 && op.kind != CycleKind::RmwRead => {
                        if let Some(way) = c.play_hit(addr) {
                            let index = cache::index(way, addr);
                            if write {
                                cache::put(
                                    &mut self.code_lines,
                                    &mut self.data,
                                    index,
                                    op.size,
                                    op.data,
                                );
                                None
                            } else {
                                Some(cache::get(&self.data, index, op.size))
                            }
                        } else {
                            if !write && let Some(way) = c.play_replaces(addr, self.s.regs.pc) {
                                p.fill = Some(way as u8);
                            }
                            None
                        }
                    }
                    2 => {
                        if write {
                            c.purge(addr, false);
                        }
                        Some(0)
                    }
                    3 => Some(c.play_array(addr, write.then_some(op.data))),
                    6 => {
                        let index = addr as usize & 4095;
                        if write {
                            cache::put(
                                &mut self.code_lines,
                                &mut self.data,
                                index,
                                op.size,
                                op.data,
                            );
                        }
                        Some(cache::get(&self.data, index, op.size))
                    }
                    7 if addr == 0xffff_fe92 => {
                        if write {
                            c.play_configure(op.data as u8);
                        }
                        Some(u32::from(c.ccr))
                    }
                    7 => Some(
                        self.s
                            .peripherals
                            .play_access(addr, op.size, write, op.data),
                    ),
                    4 | 5 => Some(0),
                    _ => None,
                }
            };
            if let Some(value) = value {
                self.finish_play_access(p, port, value);
                return false;
            }
            if physical.wrapping_sub(0x0600_0000) <= 0x4_0000 - op.size as u32 {
                if p.fill.is_some() {
                    p.line = port.capture(physical & !15);
                    p.beat = Beat::Filled;
                    return self.play_charge::<P>(p, 12, until);
                }
                let value = port.sdram(
                    Operand {
                        address: physical,
                        ..op
                    },
                    self.s.now,
                    dma,
                );
                self.finish_play_access(p, port, value);
                return false;
            }
            p.beat = Beat::Admit;
            // Eight free words with a free tail charge no clock, so no offer,
            // cut, interrupt sample or peer write can fall between them, and
            // plain ROM reads change nothing. The batch ends in the state the
            // last word leaves. A charge on any word or on the tail, a read
            // with a side effect, or a wait inside the line would break this:
            // `free_line` must then answer `None`.
            if p.fill.is_some()
                && let Some(line) = port.free_line(physical & !15)
            {
                p.line = line;
                p.beat = Beat::Filled;
            }
        }
        if p.beat == Beat::Filled {
            let way = usize::from(p.fill.expect("victim"));
            let base = cache::index(way, addr & !15);
            for (i, v) in p.line.into_iter().enumerate() {
                cache::put(
                    &mut self.code_lines,
                    &mut self.data,
                    base + 4 * i,
                    Size::Long,
                    v,
                );
            }
            self.s.cache.play_fill(addr, way);
            let value = cache::get(&self.data, cache::index(way, addr), op.size);
            self.finish_play_access(p, port, value);
            return false;
        }
        let offset = u32::from(p.index) * 2;
        let word = if p.fill.is_some() {
            read((physical & !15) + offset, Size::Word)
        } else if op.size == Size::Long {
            Operand {
                address: physical + offset,
                size: Size::Word,
                data: if p.index == 0 {
                    op.data >> 16
                } else {
                    op.data & 65535
                },
                ..op
            }
        } else {
            Operand {
                address: physical,
                ..op
            }
        };
        let mut denied = false;
        // Waiting belongs to a palette retry on the ordinary path. In the
        // PRO cart aperture it retains the invalid word through its delay.
        let invalid = P::PRO_CART
            && p.beat == Beat::Waiting
            && (0x0200_0000..=0x03ff_ffff).contains(&word.address);
        if p.beat != Beat::Effect && !invalid {
            match port.admit(
                word,
                self.s.now,
                matches!(p.beat, Beat::Palette | Beat::Waiting),
                p.beat == Beat::Waiting,
                dma,
            ) {
                Admission::RetryBoth => {
                    p.beat = Beat::Waiting;
                    p.peer = 0;
                    return self.play_charge::<P>(p, 1, until);
                }
                Admission::RetryMd => return self.play_charge::<P>(p, 1, until),
                Admission::PaletteEntry => {
                    p.beat = Beat::Palette;
                    return self.play_charge::<P>(p, 1, until);
                }
                Admission::Word(n) => {
                    p.beat = Beat::Effect;
                    if !dma && port.shared(word.address) {
                        p.peer = 0;
                    }
                    if n != 0 {
                        return self.play_charge::<P>(p, n, until);
                    }
                }
                Admission::InvalidCartridge => {
                    p.beat = Beat::Waiting;
                    return self.play_charge::<P>(p, 2, until);
                }
                Admission::Denied => denied = true,
            }
        }
        let v = if denied {
            0
        } else if invalid {
            if word.size == Size::Byte {
                0xff
            } else {
                0xffff
            }
        } else {
            port.effect(word, self.s.now, dma)
        };
        if p.fill.is_some() {
            let lane = &mut p.line[usize::from(p.index / 2)];
            *lane = (*lane << 16) | (v & 65535);
        } else {
            p.value = (p.value << 16) | v;
        }
        p.index += 1;
        p.beat = Beat::Admit;
        if p.fill.is_some() && p.index == 8 {
            p.beat = Beat::Filled;
            let tail = port.external_fill_tail(word.address);
            return tail != 0 && self.play_charge::<P>(p, tail, until);
        }
        if p.fill.is_none() && (op.size != Size::Long || p.index == 2) {
            self.finish_play_access(p, port, p.value);
        }
        false
    }
}

impl PlayState {
    #[must_use]
    pub fn matches_cpu(&self, cpu: &super::Scalars, cut: u64) -> bool {
        self.valid()
            && cpu.now >= cut
            && cpu.now <= cut.saturating_add(12 * TICK)
            && cpu.now % TICK == 0
            && (self.owed != 0 || cpu.now < cut.saturating_add(TICK))
            && (self.phase != Phase::Memory || self.resume != Phase::Execute || cpu.operand < 2)
            && (!matches!(self.resume, Phase::Read | Phase::Write)
                || self.phase != Phase::Memory
                || self.dma < 2)
            && self.phase != Phase::Boot
    }
}

#[path = "play_stretch.rs"]
mod stretch;
pub use stretch::{StretchAccess, StretchEngine, StretchLine, StretchMemory, StretchRun};
pub(super) use stretch::Short;

#[cfg(test)]
#[path = "play_tests.rs"]
mod tests;
