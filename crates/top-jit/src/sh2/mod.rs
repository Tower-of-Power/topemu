// SPDX-License-Identifier: MPL-2.0
//! SH-2 recompiler for x86-64 and ARM64: runs cached code of an SH7604 as host
//! code, for a stretch of clocks.
//!
//! [`Sh2Regions::run`] starts at `Registers::pc` and stops where the interpreter
//! has to go on. What is outside the registers belongs to the caller, behind
//! [`Sh2Host`]: the cache with its LRU bits, the memory and what an access
//! costs. This module knows no board. [`Sh2Regions`] is a [`StretchEngine`] of
//! `top-sh7604`, whose [`StretchMemory`] is the host for a real CPU.
//!
//! # Model replaced (`docs/process/FAST-PATHS.md`)
//!
//! `top_sh7604::isa::Registers::execute`, for an issue of one clock per
//! instruction and the clocks that [`Sh2Host`] asks for, as in the Play profile
//! of `top-sh7604`. The class is **Proved**: `tests/sh2_regions.rs` runs random
//! programs both ways and compares registers, slot, cache, memory and clocks
//! after each stretch. Accurate does not use it.
//!
//! # What a stretch sees
//!
//! Nothing but [`Sh2Host`] and the registers. Interrupts, timers and DMA are for
//! the caller to settle before and after. Every instruction is judged alone, so a
//! stretch can end between a branch and its slot:
//!
//! - Its fetch costs nothing if the line is the current one or is in the cache,
//!   and the clocks of the fill if not. One clock has to be left after the fill.
//! - It costs one clock, and the clocks of its access. If they are not left, it
//!   does not happen at all.
//!
//! # Guards
//!
//! - **Code.** The host code of a region looks up each line that it enters and
//!   compares the instructions in it with those that it was made from. If they
//!   differ it leaves before the first of them, and the region is made again. A
//!   store into the current line, and an access that takes the line out of the
//!   cache or the LRU order, makes the code look the line up again, as
//!   [`Access::refetch`] asks.
//! - **Clocks.** Every loop checks what is left. The code never runs an
//!   instruction that it cannot pay.
//! - **Instructions.** `MAC`, `TAS`, the byte operations at `@(R0,GBR)`,
//!   everything that writes SR, `SLEEP`, `TRAPA`, `RTE` and illegal words are
//!   never translated. The region ends before them.
//! - **Address.** A region is used only for the address that it starts at, and
//!   only in the cached space.
//!
//! # Host memory
//!
//! Regions go into one W^X [`ExecutableArena`], sealed whenever one runs. When it
//! is full, all regions are dropped. Nothing here is saved or hashed.
//!
//! # Known costs, not measured
//!
//! - Every fetch of a line and every access is a call from the host code, which
//!   also catches a panic.
//! - [`Sh2Config::heat`] and the arena size are estimates.
//!
//! # References
//!
//! - `docs/adr/0095-foundation-b-block-execution-and-lockstep.md` §§2–5
//! - `crates/top-sh7604/src/play_stretch.rs` (fetch and LRU order)
//! - ares, `ares/component/processor/sh2/recompiler.cpp` and
//!   `ares/md/m32x/sh7604.cpp`, for the shape only: blocks run until a number of
//!   clocks has passed, and the devices of the chip are served after that

mod frontend;
mod native;

use core::any::Any;

use top_bus::Size;
use top_sh7604::counts as k;
use top_sh7604::isa::Registers;
pub use top_sh7604::{StretchAccess as Access, StretchLine as LineFetch, StretchRun as Sh2Run};
use top_sh7604::{StretchEngine, StretchMemory};

use crate::backend::NativeCompiler;
use crate::context::HelperId;
use crate::ir::IrBlock;
use crate::ir_interp::{IrHelperHost, interpret_block};
use crate::mem::{CompiledBlockHandle, ExecutableArena, MemError};
use frontend::{Exit, FETCH, LAYOUT, LOAD, LOAD_FAILED, Line, NO_WORD, Region, STORE};

/// Entries of the table from an address to its region. A power of two.
const TABLE: usize = 8192;

/// What a stretch of SH-2 code can reach.
///
/// `clocks` is always what is left. A method that returns `None` changes
/// nothing, and the stretch ends there: the access needs the board, or the
/// clocks are not enough.
pub trait Sh2Host {
    /// Returns the code of the line at `line`, as a fetch would see it if that
    /// is known without a change. It only decides what is translated.
    fn peek_line(&self, line: u32) -> Option<[u8; 16]>;

    /// Makes `line` the current line of the code. This is free and changes
    /// nothing if it already is. `line` is in the cached space.
    ///
    /// Returns `None` if the clocks of the fill and one more are not left.
    fn fetch_line(&mut self, line: u32, clocks: u32) -> Option<LineFetch>;

    /// Reads an aligned operand.
    fn load(&mut self, address: u32, size: Size, clocks: u32) -> Option<Access>;

    /// Writes the low bits of `value` to an aligned operand.
    fn store(&mut self, address: u32, size: Size, value: u32, clocks: u32) -> Option<Access>;
}

impl Sh2Host for StretchMemory<'_, '_> {
    fn peek_line(&self, line: u32) -> Option<[u8; 16]> {
        StretchMemory::peek_line(self, line)
    }

    fn fetch_line(&mut self, line: u32, clocks: u32) -> Option<LineFetch> {
        StretchMemory::fetch_line(self, line, clocks)
    }

    fn load(&mut self, address: u32, size: Size, clocks: u32) -> Option<Access> {
        StretchMemory::load(self, address, size, clocks)
    }

    fn store(&mut self, address: u32, size: Size, value: u32, clocks: u32) -> Option<Access> {
        StretchMemory::store(self, address, size, value, clocks)
    }
}

impl StretchEngine for Sh2Regions {
    fn run(
        &mut self,
        regs: &mut Registers,
        memory: &mut StretchMemory<'_, '_>,
        clocks: u32,
    ) -> Sh2Run {
        Sh2Regions::run(self, regs, memory, clocks)
    }
}

/// Settings of [`Sh2Regions`]. They change speed only.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Sh2Config {
    /// Host memory for code, rounded up to whole pages.
    pub arena_bytes: usize,
    /// A region is made when its address was asked for this many times.
    pub heat: u32,
}

impl Sh2Config {
    /// Returns the default settings.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            arena_bytes: 4 * 1024 * 1024,
            heat: 16,
        }
    }
}

impl Default for Sh2Config {
    fn default() -> Self {
        Self::new()
    }
}

/// What the regions hold and have done.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Sh2Stats {
    /// Regions with host code now, those that no address leads to included.
    pub regions: usize,
    /// Regions made so far.
    pub compiled: u64,
    /// Regions left because their code had changed.
    pub changed: u64,
    /// Calls into a region.
    pub entries: u64,
    /// Instructions that ran in regions.
    pub instructions: u64,
}

/// Runs the code, or stands in for it.
#[derive(Debug)]
enum Runner {
    Native {
        compiler: NativeCompiler,
        arena: ExecutableArena,
    },
    Interpreted,
    /// The system refused to change the code memory.
    Off,
}

#[derive(Debug)]
enum Code {
    Native(CompiledBlockHandle),
    Interpreted(IrBlock),
}

#[derive(Debug)]
struct Compiled {
    lines: Box<[Line]>,
    code: Code,
}

/// What is known about the code at one address.
#[derive(Clone, Copy, Debug)]
struct Entry {
    pc: u32,
    /// How often it was asked for without a region.
    heat: u32,
    /// How often its region was dropped or not made. Each time doubles the heat
    /// that the next one needs.
    misses: u8,
    region: Option<usize>,
}

impl Entry {
    /// No code is at an odd address.
    const EMPTY: Self = Self::at(1);

    const fn at(pc: u32) -> Self {
        Self {
            pc,
            heat: 0,
            misses: 0,
            region: None,
        }
    }

    fn miss(&mut self) {
        self.region = None;
        self.heat = 0;
        self.misses = self.misses.saturating_add(1);
    }
}

/// Runs the cached code of one SH-2 as host code.
#[derive(Debug)]
pub struct Sh2Regions {
    runner: Runner,
    heat: u32,
    table: Box<[Entry]>,
    regions: Vec<Compiled>,
    stats: Sh2Stats,
    /// Measurement only: why the region of an address is gone.
    gone: std::collections::HashMap<u32, usize>,
}

impl Sh2Regions {
    /// Reserves the host memory.
    ///
    /// # Errors
    /// [`MemError::UnsupportedPlatform`] if there is no code generator for this
    /// processor or system, and any other [`MemError`] if the system refuses the
    /// memory. The code then stays with the interpreter.
    pub fn new(config: Sh2Config) -> Result<Self, MemError> {
        let compiler = NativeCompiler::host().ok_or(MemError::UnsupportedPlatform)?;
        let arena = ExecutableArena::new(config.arena_bytes)?;
        Ok(Self::with_runner(
            Runner::Native { compiler, arena },
            config.heat,
        ))
    }

    /// Runs the regions through the interpreter of the IR, which is slow. It
    /// shows whether a difference comes from this module or from the code
    /// generator of the host.
    #[must_use]
    pub fn interpreted(config: Sh2Config) -> Self {
        Self::with_runner(Runner::Interpreted, config.heat)
    }

    fn with_runner(runner: Runner, heat: u32) -> Self {
        Self {
            runner,
            heat,
            table: vec![Entry::EMPTY; TABLE].into_boxed_slice(),
            regions: Vec::new(),
            stats: Sh2Stats::default(),
            gone: std::collections::HashMap::new(),
        }
    }

    /// Returns the counters.
    #[must_use]
    pub fn stats(&self) -> Sh2Stats {
        Sh2Stats {
            regions: self.regions.len(),
            ..self.stats
        }
    }

    /// Runs instructions from `regs.pc` for at most `clocks`, which has to be the
    /// start of an instruction that is not a slot.
    ///
    /// It can stop before the clocks are used, or before the first instruction.
    /// The caller then runs the next instruction itself.
    ///
    /// A panic of `host` reaches the caller. The regions can run again after it,
    /// but `regs` cannot: some instructions of the stretch are in it, `pc` is not
    /// an address, and the clocks and a pending slot are lost.
    pub fn run<H: Sh2Host>(&mut self, regs: &mut Registers, host: &mut H, clocks: u32) -> Sh2Run {
        let mut run = Sh2Run::default();
        k::add(7, 1);
        while run.slot.is_none() && run.clocks < clocks {
            let pc = regs.pc;
            let Some(index) = self.region_at(pc, host) else {
                break;
            };
            let region = &self.regions[index];
            let left = clocks - run.clocks;
            let mut session = Session {
                host: &mut *host,
                lines: &region.lines,
                parked: 0,
                changed: false,
                why: 0,
                panic: None,
            };
            regs.pc = NO_WORD;
            let sample = self.stats.entries % 32 == 0
                && !k::SAMPLE.load(core::sync::atomic::Ordering::Relaxed);
            let from = if sample { k::clock() } else { 0 };
            let outcome = match (&region.code, &self.runner) {
                (Code::Native(code), Runner::Native { arena, .. }) => {
                    native::execute(arena, *code, regs, &mut session, u64::from(left))
                }
                (Code::Interpreted(block), _) => {
                    interpret(block, regs, &mut session, u64::from(left))
                }
                (Code::Native(_), _) => None,
            };
            let to = if sample { k::clock() } else { 0 };
            let Some(outcome) = outcome else {
                regs.pc = pc;
                self.runner = Runner::Off;
                self.clear();
                break;
            };

            let exit = Exit::decode(outcome.next_pc, outcome.aux);
            let unpaid = u32::from(exit.unpaid);
            let remaining = outcome.remaining + session.parked + u64::from(unpaid);
            let retired = outcome.retired - unpaid;
            let word = exit
                .word
                .or_else(|| u16::try_from(regs.pc).ok())
                .or(run.word);
            let changed = session.changed;
            k::add(10, 1);
            k::add(11, retired.into());
            k::add(12, u64::from(retired == 0));
            k::add(
                if changed {
                    13
                } else if session.why != 0 {
                    session.why
                } else if session.parked != 0 {
                    14
                } else if remaining == 0 || exit.unpaid {
                    18
                } else {
                    19
                },
                1,
            );
            if sample {
                k::add(30, 1);
                k::add(31, retired.into());
                k::add(32, to - from);
            }
            // The host never takes more than it was given.
            #[allow(clippy::cast_possible_truncation)]
            {
                run.clocks += left - remaining as u32;
            }
            run.retired = run.retired.wrapping_add(retired);
            run.word = word;
            run.slot = exit.slot;
            regs.pc = exit.pc;
            self.stats.entries += 1;
            self.stats.instructions += u64::from(retired);
            if changed {
                self.stats.changed += 1;
                self.table[slot_of(pc)].miss();
                self.gone.insert(pc, 25);
            }
            if retired == 0 || exit.unpaid {
                break;
            }
        }
        run
    }

    /// The region that starts at `pc`. Counts the question, and makes the region
    /// when it was asked often enough.
    fn region_at<H: Sh2Host>(&mut self, pc: u32, host: &H) -> Option<usize> {
        let entry = &mut self.table[slot_of(pc)];
        if entry.pc != pc {
            if entry.region.is_some() {
                k::add(34, 1);
                self.gone.insert(entry.pc, 24);
            }
            *entry = Entry::at(pc);
        }
        if entry.region.is_some() {
            return entry.region;
        }
        entry.heat = entry.heat.saturating_add(1);
        if u64::from(entry.heat) < u64::from(self.heat) << entry.misses.min(16) {
            k::add(8 + usize::from(entry.misses != 0), 1);
            return None;
        }
        let from = k::clock();
        let compiled = self.compile(pc, host);
        k::add(28, k::clock() - from);
        if let Some(index) = compiled {
            let why = self.gone.remove(&pc).unwrap_or(23);
            k::add(why, 1);
            k::add(29, self.regions[index].lines.len() as u64);
        } else {
            k::add(33, 1);
        }
        let entry = &mut self.table[slot_of(pc)];
        // `compile` can have cleared the table.
        *entry = Entry { pc, ..*entry };
        if compiled.is_none() {
            entry.miss();
        }
        entry.region = compiled;
        compiled
    }

    fn compile<H: Sh2Host>(&mut self, pc: u32, host: &H) -> Option<usize> {
        if matches!(self.runner, Runner::Off) {
            return None;
        }
        let region = Region::plan(pc, |line| host.peek_line(line))?;
        let block = region.lower().ok()?;
        let code = match &self.runner {
            Runner::Native { compiler, .. } => {
                let code = compiler.compile(&block).ok()?;
                let handle = match self.write(code.arch, &code.bytes) {
                    Err(MemError::OutOfMemory { .. }) => {
                        self.clear();
                        self.write(code.arch, &code.bytes)
                    }
                    other => other,
                };
                Code::Native(handle.ok()?)
            }
            _ => Code::Interpreted(block),
        };
        self.stats.compiled += 1;
        self.regions.push(Compiled {
            lines: region.lines().into(),
            code,
        });
        Some(self.regions.len() - 1)
    }

    /// Copies code into the arena and seals it again in any case: the regions
    /// before this one still run.
    fn write(
        &mut self,
        arch: crate::regalloc::TargetArch,
        bytes: &[u8],
    ) -> Result<CompiledBlockHandle, MemError> {
        let Runner::Native { arena, .. } = &mut self.runner else {
            return Err(MemError::UnsupportedPlatform);
        };
        arena.reopen_for_write()?;
        let written = arena.write_block(arch, bytes);
        arena.seal()?;
        written
    }

    /// Drops all regions, for example after a state was loaded. This is never
    /// needed for a correct result.
    pub fn clear(&mut self) {
        k::add(27, 1);
        for entry in &self.table {
            if entry.region.is_some() {
                self.gone.insert(entry.pc, 26);
            }
        }
        self.regions.clear();
        self.table.fill(Entry::EMPTY);
        if let Runner::Native { arena, .. } = &mut self.runner
            && arena.reset().is_err()
        {
            self.runner = Runner::Off;
        }
    }
}

fn slot_of(pc: u32) -> usize {
    ((pc >> 1) ^ (pc >> 14)) as usize & (TABLE - 1)
}

/// State of the host code when it left the region.
struct Left {
    next_pc: u64,
    aux: u64,
    remaining: u64,
    retired: u32,
}

/// What the helpers of a running region work on.
struct Session<'a, H> {
    host: &'a mut H,
    lines: &'a [Line],
    /// Clocks taken away from the code so that it leaves before the next
    /// instruction. They are not used.
    parked: u64,
    /// The region left because its code had changed.
    changed: bool,
    /// Measurement only: which request failed.
    why: usize,
    /// What the host panicked with while host code ran.
    panic: Option<Box<dyn Any + Send>>,
}

impl<H: Sh2Host> Session<'_, H> {
    /// Makes line `index` of the region the current one. Returns 1 if the code
    /// has to leave: nothing was paid, or the line holds other code.
    fn fetch(&mut self, clocks: &mut u64, index: u64) -> u64 {
        let line = usize::try_from(index)
            .ok()
            .and_then(|index| self.lines.get(index));
        let (Some(line), left @ 1..) = (line, clocks_left(*clocks)) else {
            return 1;
        };
        k::add(20, 1);
        let Some(fetch) = self.host.fetch_line(line.address, left) else {
            self.why = 17;
            return 1;
        };
        debug_assert!(fetch.clocks < left, "a fetch leaves a clock for the issue");
        *clocks = clocks.saturating_sub(u64::from(fetch.clocks));
        if line.matches(fetch.bytes) {
            return 0;
        }
        self.changed = true;
        1
    }

    fn load(&mut self, clocks: &mut u64, address: u64, size: u64) -> u64 {
        let Some((address, size)) = operand(address, size) else {
            return LOAD_FAILED;
        };
        k::add(21, 1);
        let Some(access) = self.host.load(address, size, clocks_left(*clocks)) else {
            self.why = 15;
            k::add(k::area(address), 1);
            return LOAD_FAILED;
        };
        self.pay(clocks, access);
        u64::from(match size {
            Size::Byte => sh_sign(access.value, 24),
            Size::Word => sh_sign(access.value, 16),
            Size::Long => access.value,
        })
    }

    fn store(&mut self, clocks: &mut u64, address: u64, value: u64, size: u64) -> u64 {
        let Some((address, size)) = operand(address, size) else {
            return 1;
        };
        // The register has 32 bits.
        #[allow(clippy::cast_possible_truncation)]
        let value = value as u32;
        k::add(22, 1);
        let Some(access) = self.host.store(address, size, value, clocks_left(*clocks)) else {
            self.why = 16;
            k::add(k::area(address), 1);
            return 1;
        };
        self.pay(clocks, access);
        0
    }

    fn pay(&mut self, clocks: &mut u64, access: Access) {
        debug_assert!(u64::from(access.clocks) <= *clocks, "an access is paid");
        *clocks = clocks.saturating_sub(u64::from(access.clocks));
        if access.refetch {
            self.parked += core::mem::take(clocks);
        }
    }
}

/// Every counter starts from the `u32` of [`Sh2Regions::run`].
fn clocks_left(clocks: u64) -> u32 {
    u32::try_from(clocks).unwrap_or(u32::MAX)
}

/// Sign-extends the low `32 - shift` bits.
#[allow(clippy::cast_possible_wrap, clippy::cast_sign_loss)]
const fn sh_sign(value: u32, shift: u32) -> u32 {
    (((value << shift) as i32) >> shift) as u32
}

/// An operand, or `None` if its address is an address error.
fn operand(address: u64, size: u64) -> Option<(u32, Size)> {
    let size = match size {
        1 => Size::Byte,
        2 => Size::Word,
        _ => Size::Long,
    };
    let address = u32::try_from(address).ok()?;
    (address & (size as u32 - 1) == 0).then_some((address, size))
}

impl<H: Sh2Host> IrHelperHost for Session<'_, H> {
    fn call(
        &mut self,
        id: HelperId,
        _guest_state: &mut [u8],
        remaining_cycles: &mut u64,
        arg0: u64,
        arg1: u64,
        arg2: u64,
    ) -> u64 {
        match id {
            FETCH => self.fetch(remaining_cycles, arg0),
            LOAD => self.load(remaining_cycles, arg0, arg1),
            STORE => self.store(remaining_cycles, arg0, arg1, arg2),
            _ => unreachable!("the code calls three helpers"),
        }
    }
}

/// Runs a region through the interpreter of the IR, on a copy of the registers.
fn interpret<H: Sh2Host>(
    block: &IrBlock,
    regs: &mut Registers,
    session: &mut Session<'_, H>,
    clocks: u64,
) -> Option<Left> {
    let mut guest = [0; size_of::<Registers>()];
    for (offset, register) in registers(regs) {
        guest[offset..offset + 4].copy_from_slice(&register.to_le_bytes());
    }
    let outcome = interpret_block(block, &mut guest, clocks, session, u64::MAX).ok()?;
    for (offset, register) in registers(regs) {
        let mut bytes = [0; 4];
        bytes.copy_from_slice(&guest[offset..offset + 4]);
        *register = u32::from_le_bytes(bytes);
    }
    Some(Left {
        next_pc: outcome.next_pc,
        aux: outcome.exit_aux,
        remaining: outcome.remaining_cycles,
        retired: outcome.instructions_retired,
    })
}

/// All registers with the offsets that the code has for them.
fn registers(regs: &mut Registers) -> impl Iterator<Item = (usize, &mut u32)> {
    let offsets = (0..16).map(|n| LAYOUT.r as usize + 4 * n);
    offsets.zip(regs.r.iter_mut()).chain([
        (core::mem::offset_of!(Registers, pc), &mut regs.pc),
        (LAYOUT.sr as usize, &mut regs.sr),
        (LAYOUT.pr as usize, &mut regs.pr),
        (LAYOUT.gbr as usize, &mut regs.gbr),
        (core::mem::offset_of!(Registers, vbr), &mut regs.vbr),
        (LAYOUT.mach as usize, &mut regs.mach),
        (LAYOUT.macl as usize, &mut regs.macl),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::regalloc::X64Abi;

    /// Code that looks alike on every host must also compile for every host.
    const HOSTS: [NativeCompiler; 3] = [
        NativeCompiler::X86_64(X64Abi::SysV),
        NativeCompiler::X86_64(X64Abi::Win64),
        NativeCompiler::AArch64,
    ];

    const BASE: u32 = 0x0600_0000;

    fn plan(words: &[u16], entry: u32) -> Option<Region> {
        Region::plan(entry, |line| {
            let first = (line.checked_sub(BASE)? / 2) as usize;
            let mut bytes = [0; 16];
            for (pair, word) in bytes.chunks_exact_mut(2).zip(words.get(first..)?) {
                pair.copy_from_slice(&word.to_be_bytes());
            }
            Some(bytes)
        })
    }

    #[test]
    fn spec_derived_every_word_compiles_alone_and_in_a_slot() {
        // The word before a NOP, then after a BRA to itself, then after a JMP.
        // The step is odd, so every field of the words takes every value.
        let mut alone = 0;
        let mut slots = 0;
        for word in (0..=u16::MAX).step_by(7) {
            for words in [[word, 0x0009], [0xaffe, word], [0x412b, word]] {
                let Some(region) = plan(&words, BASE) else {
                    continue;
                };
                if words[0] == word {
                    alone += 1;
                } else {
                    slots += 1;
                }
                let block = region.lower().expect("valid IR");
                let host = HOSTS[usize::from(word) % HOSTS.len()];
                host.compile(&block).expect("code");
            }
        }
        assert!(alone > 7_300, "{alone}");
        assert!(slots > 10_800, "{slots}");
    }

    #[test]
    fn harness_sanity_what_ends_a_region() {
        // MAC.L, MAC.W, TAS, AND.B, LDC SR, LDC.L SR, RTE, TRAPA, SLEEP, illegal.
        for word in [
            0x012f, 0x412f, 0x411b, 0xcd01, 0x410e, 0x4107, 0x002b, 0xc301, 0x001b, 0xffff,
        ] {
            assert!(plan(&[word], BASE).is_none(), "{word:04x}");
            let after = plan(&[0x0009, word], BASE).expect("the NOP");
            assert_eq!(after.len(), 1, "{word:04x}");
            assert!(plan(&[0xaffe, word], BASE).is_none(), "slot {word:04x}");
        }
        // MOVA and MOV.L @(disp,PC) in the slot of a branch: only with a known
        // target.
        for word in [0xc701, 0xd101] {
            assert!(plan(&[0xa000, word], BASE).is_some());
            assert!(plan(&[0x000b, word], BASE).is_none());
        }
        // An odd address and the space without a cache.
        assert!(plan(&[0x0009], BASE + 1).is_none());
        assert!(Region::plan(BASE | 0x2000_0000, |_| Some([0; 16])).is_none());
    }

    #[test]
    fn harness_sanity_a_region_follows_its_branches() {
        // 0: BT 8; 2: BRA 0 with its slot at 4; 6: not reached; 8: RTS, NOP.
        let words = [0x8902, 0xaffd, 0x0009, 0x7101, 0x000b, 0x0009];
        let region = plan(&words, BASE).expect("a region");
        assert_eq!(region.len(), 3);
        let [line] = region.lines() else {
            panic!("one line");
        };
        let bytes = |words: &[u16]| {
            let mut bytes = [0; 16];
            for (pair, word) in bytes.chunks_exact_mut(2).zip(words) {
                pair.copy_from_slice(&word.to_be_bytes());
            }
            bytes
        };
        // Only what is not code may change.
        let mut other = words;
        other[3] = 0xffff;
        assert!(line.matches(bytes(&other)));
        other[4] = 0x0009;
        assert!(!line.matches(bytes(&other)));
    }
}
