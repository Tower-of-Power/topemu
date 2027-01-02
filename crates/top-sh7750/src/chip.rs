// SPDX-License-Identifier: MPL-2.0
//! The whole SH7750: the core, its address map and the on-chip modules.
//!
//! # Overview
//!
//! **Official · \[2] §3.3 and the register tables; high unless stated.**
//! [`Sh7750`] joins the core with everything that answers before the external
//! bus. The machine implements [`External`], the bus with its 29 address bits,
//! and does three things: it runs steps, it moves DMA units, and it advances
//! each clock.
//!
//! | Logical address | Goes to |
//! |---|---|
//! | `00000000`–`7FFFFFFF` (P0, U0), `C0000000` (P3) | the TLB when MMUCR.AT is set, then the external bus |
//! | `7C000000`–`7FFFFFFF` with CCR.OCE and ORA | the RAM of the operand cache, for data |
//! | `80000000` (P1), `A0000000` (P2) | the external bus |
//! | `E0000000`–`E3FFFFFF` | the store queues |
//! | `F0000000`–`F7FFFFFF` | the arrays of the caches and the TLBs |
//! | `FC000000`–`FFFFFFFF` | the registers |
//!
//! # Behaviour and quirks
//!
//! 1. **Area 7.** A page of the TLB at external `1C000000`–`1FFFFFFF` reaches
//!    the registers, also from user mode. Without the TLB the area is reserved.
//! 2. **Store queues.** Longwords and quadwords fill them. With SQMD set, user
//!    mode gets an address error, whatever the TLB says. With AT set a write
//!    is checked like a write to its page, and PREF like a read; PREF takes the
//!    external address from the page instead of QACR.
//! 3. **PREF elsewhere** does nothing and raises nothing.
//! 4. **The cache block instructions** are checked against the TLB: OCBI like a
//!    write, OCBP and OCBWB like a read. They move no data ([`crate::cache`]).
//! 5. **Quadwords** are translated once and go out as two longwords, the lower
//!    address first.
//! 6. **Registers.** One access touches its register once. The registers of the
//!    user break controller, and TEA, TRA, EXPEVT and INTEVT, change at the end
//!    of the step part that writes them.
//! 7. **Exceptions.** Address errors and TLB exceptions leave their page number
//!    in PTEH. A TLB multiple hit resets the core and the modules like a manual
//!    reset, but EXPEVT holds its code.
//! 8. **An exception with SR.BL set** is a manual reset (**Official · \[2]
//!    §5.5.3; high**; EXPEVT: U-5200). The step still returns
//!    [`Event::Blocked`] with the cause.
//! 9. **DMA** does not pass the caches or the TLB. A unit that reads or writes
//!    a serial data register clears the request flag of the port.
//! 10. **Time.** [`Cpu::clocks`] has the core clocks of a step. The machine may
//!     let the modules lag behind the core until something happens in them; an
//!     access to a register first fetches what is missing ([`External::owed`]).
//! 11. **Stopped clocks.** STBCR stops a module: [`Sh7750::peripheral_clocks`]
//!     does not advance it and [`Sh7750::dma_unit`] moves nothing.
//!
//! # Known unknowns
//!
//! - U-5211 — accesses that the manual does not define: reserved addresses,
//!   wrong sizes, reads of the store queues, fetches from P4. Reads give zero
//!   here and writes do nothing; a narrow access uses the bytes of its place.
//! - U-5203 — the version register. The machine gives its value.
//! - The H-UDI registers read zero.
//!
//! # References
//!
//! See the crate root header: \[2] chapters 3 to 5, 9 and 14.
#![allow(clippy::cast_possible_truncation)] // Accesses narrower than registers.
// A method path does not fit all lifetimes of `Inside`.
#![allow(clippy::redundant_closure_for_method_calls)]
use top_state::pod_struct;

use crate::bsc::Bsc;
use crate::bus::{Bus, CacheOp, Fault};
use crate::cache::Cache;
use crate::cpg::{Block, Cpg, Overflow, Reset};
use crate::cpu::{Cpu, Event};
use crate::decode::Op;
use crate::dmac::{Dmac, Unit};
use crate::exception::Exception;
use crate::intc::Intc;
use crate::mem::execute_memory;
use crate::mmu::{Access, Mmu};
use crate::peripherals::ccn::{
    CCR, CCR_ICI, EXPEVT, INTEVT, MMUCR, MMUCR_SV, MMUCR_TI, MMUCR_URC_SHIFT, PTEH_ASID, PTEL_SH,
    PTEL_V, PVR, QACR_AREA, QACR0, QACR1, TEA, TRA,
};
use crate::peripherals::sci::{SCRDR1, SCTDR1};
use crate::peripherals::scif::{SCFRDR2, SCFTDR2};
use crate::peripherals::{
    EXTERNAL_MASK, StoreQueues, is_store_queue, store_queue_index, store_queue_target,
};
use crate::play::fast_mem::{FastMemoryBus, FastMemoryConfig};
use crate::port::Port;
use crate::rtc::Rtc;
use crate::sci::Sci;
use crate::scif::Scif;
use crate::tmu::Tmu;
use crate::ubc::Ubc;

/// Bytes of a burst: a cache line, a store queue, the largest DMA unit.
pub const BURST: usize = 32;

const P4: u32 = 0xE000_0000;
/// First register address in P4.
const REGISTERS: u32 = 0xFC00_0000;
const CODE_MASK: u32 = 0xFFF;
const TRA_MASK: u32 = 0x3FC;

/// What the machine puts on the pins of the chip. Addresses have 29 bits and
/// are aligned to the size; values are little endian.
pub trait External {
    fn read8(&mut self, address: u32) -> u8;
    fn read16(&mut self, address: u32) -> u16;
    /// Instruction fetch of one 16-bit word from a 29-bit external address.
    /// Defaults to [`Self::read16`].
    fn fetch16(&mut self, address: u32) -> u16 {
        self.read16(address)
    }
    /// Instruction fetch that the instruction cache covers. A board whose
    /// memory can be closed or busy for a time answers with its content: the
    /// line may be in the cache. Defaults to [`Self::fetch16`].
    fn fetch_cached16(&mut self, address: u32) -> u16 {
        self.fetch16(address)
    }
    /// Data read that the operand cache covers, as in [`Self::fetch_cached16`].
    /// Defaults to [`Self::read8`].
    fn read_cached8(&mut self, address: u32) -> u8 {
        self.read8(address)
    }
    /// See [`Self::read_cached8`]. Defaults to [`Self::read16`].
    fn read_cached16(&mut self, address: u32) -> u16 {
        self.read16(address)
    }
    /// See [`Self::read_cached8`]. Defaults to [`Self::read32`].
    fn read_cached32(&mut self, address: u32) -> u32 {
        self.read32(address)
    }
    /// Side-effect-free inspection of a 16-bit word at a 29-bit external
    /// address, if the bus supports passive reads. Defaults to `None`.
    fn peek16(&self, _address: u32) -> Option<u16> {
        None
    }
    /// Notifies the external bus of the core cycle offset elapsed so far
    /// within an executing Play block right before a data or register access.
    /// Defaults to a no-op.
    fn set_block_cycle_offset(&mut self, _cycles: u64) {}
    fn read32(&mut self, address: u32) -> u32;
    fn read_burst(&mut self, address: u32) -> [u8; BURST];
    fn write8(&mut self, address: u32, value: u8);
    fn write16(&mut self, address: u32, value: u16);
    fn write32(&mut self, address: u32, value: u32);
    fn write_burst(&mut self, address: u32, data: &[u8; BURST]);
    /// The device on DMA `channel` takes a unit.
    fn device_write(&mut self, _channel: usize, _data: &[u8]) {}
    /// The device on DMA `channel` gives a unit.
    fn device_read(&mut self, _channel: usize, _data: &mut [u8]) {}
    /// The serial port with FIFOs has sent a byte.
    fn scif_sent(&mut self, _byte: u8) {}
    /// The other serial port has sent a byte and its multiprocessor bit.
    fn sci_sent(&mut self, _byte: u8, _multiprocessor: bool) {}
    /// The program is about to use a register. Returns the clocks that the
    /// modules have not been given yet, which must end before the
    /// [`Horizon`]. The caller counts them as given.
    fn owed(&mut self) -> Owed {
        Owed::default()
    }
}

/// Clocks for the modules, in the units of [`Horizon`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Owed {
    pub core: u32,
    pub bus: u32,
    pub peripheral: u32,
}

/// Clocks until something in the chip happens by itself, `None` for never. The
/// machine advances no clock further than this in one call.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Horizon {
    /// CPU clocks at ratio 1.
    pub core: Option<u32>,
    /// Bus clocks.
    pub bus: Option<u32>,
    /// Peripheral clocks.
    pub peripheral: Option<u32>,
    /// Clocks of the RTC crystal.
    pub crystal: Option<u32>,
}

/// Everything on the chip but the core and the user break controller.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OnChip {
    pub mmu: Mmu,
    pub cache: Cache,
    pub queues: StoreQueues,
    pub intc: Intc,
    pub tmu: Tmu,
    pub dmac: Dmac,
    pub scif: Scif,
    pub sci: Sci,
    pub rtc: Rtc,
    pub cpg: Cpg,
    pub bsc: Bsc,
    pub port: Port,
    qacr: [u32; 2],
    version: u32,
}
pod_struct!(OnChip {
    1 => mmu: Mmu,
    2 => cache: Cache,
    3 => queues: StoreQueues,
    4 => intc: Intc,
    5 => tmu: Tmu,
    6 => dmac: Dmac,
    7 => scif: Scif,
    8 => sci: Sci,
    9 => rtc: Rtc,
    10 => cpg: Cpg,
    11 => bsc: Bsc,
    12 => port: Port,
    13 => qacr: [u32; 2],
    14 => version: u32,
});

impl OnChip {
    /// Whether a fetch from `address` goes through the instruction cache. The
    /// MMU's own cacheable bit is not looked at: such a fetch counts as not
    /// cached.
    #[must_use]
    pub const fn cached_fetch(&self, address: u32) -> bool {
        self.cache.covers_fetch(address) && (address >> 29 == 4 || !self.mmu.on())
    }

    /// Whether a data read from `address` goes through the operand cache, with
    /// the same exception.
    #[must_use]
    pub const fn cached_read(&self, address: u32) -> bool {
        self.cache.covers_read(address) && (address >> 29 == 4 || !self.mmu.on())
    }

    fn new(mode: u32, version: u32) -> Self {
        Self {
            mmu: Mmu::new(),
            cache: Cache::new(),
            queues: StoreQueues::new(),
            intc: Intc::new(),
            tmu: Tmu::new(),
            dmac: Dmac::new(),
            scif: Scif::new(),
            sci: Sci::new(),
            rtc: Rtc::new(),
            cpg: Cpg::new(mode & 7),
            bsc: Bsc::new(mode),
            port: Port::new(),
            qacr: [0; 2],
            version,
        }
    }

    fn reset(&mut self, kind: Reset) {
        if kind == Reset::Manual {
            self.mmu.manual_reset();
            self.rtc.manual_reset();
        } else {
            self.mmu.reset();
            self.rtc.reset();
            self.bsc.reset();
            self.port.reset();
        }
        self.cache.reset();
        self.intc.reset();
        self.tmu.reset();
        self.dmac.reset();
        self.scif.reset();
        self.sci.reset();
        self.cpg.reset(kind);
        self.update_lines();
    }

    /// Carries the request lines of the modules to the interrupt and DMA
    /// controllers. Needed after a module was changed through its field.
    pub fn update_lines(&mut self) {
        let Self { intc, dmac, .. } = self;
        self.scif.drive_dma(dmac);
        self.sci.drive_dma(dmac);
        self.tmu.drive(intc);
        dmac.drive(intc);
        self.scif.drive(intc);
        self.sci.drive(intc);
        self.rtc.drive(intc);
        self.cpg.drive(intc);
        self.bsc.drive(intc);
        self.port.drive(intc);
    }

    /// Advances the timers and the serial ports that are not stopped.
    fn peripheral_clocks<E: External + ?Sized>(&mut self, clocks: u32, external: &mut E) {
        if self.cpg.clocked(Block::Tmu) {
            self.tmu.advance(clocks);
        }
        if self.cpg.clocked(Block::Scif) {
            self.scif.advance(clocks, |byte| external.scif_sent(byte));
        }
        if self.cpg.clocked(Block::Sci) {
            self.sci
                .advance(clocks, |byte, bit| external.sci_sent(byte, bit));
        }
    }

    /// Reads the register or array longword at a P4 address that is a multiple
    /// of four. Zero when nothing is there.
    fn read(&mut self, address: u32) -> u32 {
        match address {
            QACR0 => return self.qacr[0],
            QACR1 => return self.qacr[1],
            PVR => return self.version,
            _ => {}
        }
        // Each address belongs to one module.
        self.mmu
            .read(address)
            .or_else(|| self.cache.read(address))
            .or_else(|| self.tmu.read(address))
            .or_else(|| self.dmac.read(address))
            .or_else(|| self.bsc.read(address))
            .or_else(|| self.port.read(address))
            .or_else(|| self.intc.read(address).map(u32::from))
            .or_else(|| self.scif.read(address).map(u32::from))
            .or_else(|| self.cpg.read(address).map(u32::from))
            .or_else(|| self.rtc.read(address).map(u32::from))
            .or_else(|| self.sci.read(address).map(u32::from))
            .unwrap_or(0)
    }

    /// Writes the register or array longword at a P4 address that is a multiple
    /// of four. Nothing happens when nothing is there.
    fn write(&mut self, address: u32, value: u32) -> Result<(), Exception> {
        match address {
            QACR0 => self.qacr[0] = value & QACR_AREA,
            QACR1 => self.qacr[1] = value & QACR_AREA,
            _ => {
                let half = value as u16;
                let _ = self.mmu.write(address, value)?
                    || self.cache.write(address, value)
                    || self.tmu.write(address, value)
                    || self.dmac.write(address, value)
                    || self.port.write(address, value)
                    || self.bsc.write(address, value)
                    || self.intc.write(address, half)
                    || self.scif.write(address, half)
                    || self.cpg.write(address, half)
                    || self.rtc.write(address, half)
                    || self.sci.write(address, value as u8);
            }
        }
        Ok(())
    }
}

/// The SH7750.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Sh7750 {
    pub cpu: Cpu,
    pub ubc: Ubc,
    pub on_chip: OnChip,
}
pod_struct!(Sh7750 {
    1 => cpu: Cpu,
    2 => ubc: Ubc,
    3 => on_chip: OnChip,
});

impl Sh7750 {
    /// Whether the parts of the serial ports fit together. A saved state is
    /// checked with it.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        self.on_chip.sci.is_valid() && self.on_chip.scif.is_valid()
    }

    /// State after a power-on reset. `mode` holds the levels of the pins MD7 to
    /// MD0, one bit each; `version` is what PVR reads.
    #[must_use]
    pub fn power_on(mode: u32, version: u32) -> Self {
        let mut chip = Self {
            cpu: Cpu::power_on(),
            ubc: Ubc::new(),
            on_chip: OnChip::new(mode, version),
        };
        chip.on_chip.update_lines();
        chip
    }

    /// A reset from the pins or the watchdog.
    pub fn reset(&mut self, kind: Reset) {
        self.on_chip.reset(kind);
        if kind == Reset::Manual {
            self.cpu.reset(Exception::ManualReset);
        } else {
            self.cpu.reset(Exception::PowerOnReset);
            self.ubc = Ubc::new();
        }
    }

    /// Offers the pending interrupt to the core, between two steps. Returns the
    /// INTEVT code of what it accepted.
    pub fn interrupt(&mut self) -> Option<u32> {
        self.on_chip.intc.offer(&mut self.cpu)
    }

    /// Returns `true` if [`Self::interrupt`] would accept an NMI or maskable
    /// interrupt right now without mutating state.
    #[must_use]
    pub fn has_acceptable_interrupt(&self) -> bool {
        self.on_chip.intc.would_accept(&self.cpu)
    }

    /// Runs one instruction, or a delayed branch and its slot.
    pub fn step<E: External + ?Sized>(&mut self, external: &mut E) -> Event {
        self.run(external, |ubc, cpu, inside, asid| {
            ubc.step(cpu, inside, asid)
        })
    }

    /// Runs one Exact part step while recording writes, cache-maintenance ops,
    /// TLB changes, and P4 accesses for the Play cache invalidator.
    pub(crate) fn part_with_fetch_and_effects<E: External + ?Sized>(
        &mut self,
        external: &mut E,
    ) -> (Option<Event>, Option<(u32, u16)>, MemoryEffects) {
        let mut sink = RecordEffects::default();
        let mut fetched = None;
        let event = self.run_with_sink(external, &mut sink, |ubc, cpu, inside, asid| {
            let event = ubc.part(cpu, inside, asid);
            if event != Some(Event::Exception(Exception::UserBreakBefore)) {
                fetched = inside.fetched;
            }
            event
        });
        let mut effects = sink.0;
        if matches!(event, Some(Event::Blocked(_)))
            || matches!(event, Some(Event::Exception(e)) if e.is_reset())
        {
            effects.chip_reset = true;
        }
        (event, fetched, effects)
    }

    /// Runs one Exact step on a [`FastMemoryBus`] (always routing accesses
    /// through the slow [`External`] path) while updating per-part access
    /// offsets and recording invalidation effects for Play fallback.
    pub(crate) fn step_with_effects_fast<E: FastMemoryBus + ?Sized>(
        &mut self,
        external: &mut E,
    ) -> (Event, MemoryEffects) {
        let mut sink = RecordEffects::default();
        let asid = self.on_chip.mmu.asid();
        let mut inside = InsideFast {
            external,
            user: !self.cpu.regs.privileged(),
            causes: Causes::of(&self.cpu),
            ubc: self.ubc,
            on_chip: &mut self.on_chip,
            late: [None; 2],
            touched: false,
            part_synced: false,
            fetched: None,
            sink: &mut sink,
            fast_config: FastMemoryConfig::disabled(),
            counts: FastAccessCounts::default(),
            part_offset: 0,
        };
        let event = self.ubc.step(&mut self.cpu, &mut inside, asid);
        let InsideFast { late, touched, .. } = inside;
        for (address, value) in late.into_iter().flatten() {
            self.write_late(address, value);
        }
        if touched {
            self.on_chip.update_lines();
        }
        match event {
            Event::Exception(exception) => self.after_exception(exception),
            Event::Blocked(_) => self.reset(Reset::Manual),
            _ => {}
        }
        let mut effects = sink.0;
        if matches!(event, Event::Blocked(_))
            || matches!(event, Event::Exception(e) if e.is_reset())
        {
            effects.chip_reset = true;
        }
        (event, effects)
    }

    /// Executes one decoded memory instruction using the direct-RAM fast path
    /// and fast Store Queue burst path when `fast_config.enabled` is set,
    /// keeping operand-cache RAM (`CCR.OCE && CCR.ORA`), P4 registers, MMU
    /// translation, late writes, and surgical invalidation bit-identical to
    /// [`Self::step`].
    pub(crate) fn execute_memory_play_fast<E: FastMemoryBus + ?Sized>(
        &mut self,
        external: &mut E,
        op: Op,
        word: u16,
        pc: u32,
        fast_config: FastMemoryConfig,
        initial_part_offset: u64,
    ) -> (Result<bool, Fault>, MemoryEffects, FastAccessCounts) {
        let mut sink = RecordEffects::default();
        let mut inside = InsideFast {
            external,
            user: !self.cpu.regs.privileged(),
            causes: Causes::of(&self.cpu),
            ubc: self.ubc,
            on_chip: &mut self.on_chip,
            late: [None; 2],
            touched: false,
            part_synced: false,
            fetched: None,
            sink: &mut sink,
            fast_config,
            counts: FastAccessCounts::default(),
            part_offset: initial_part_offset,
        };
        let result = execute_memory(&mut self.cpu.regs, &mut inside, op, word, pc);
        let InsideFast {
            late,
            touched,
            counts,
            ..
        } = inside;
        for (address, value) in late.into_iter().flatten() {
            self.write_late(address, value);
        }
        if touched {
            self.on_chip.update_lines();
        }
        (result, sink.0, counts)
    }

    /// Enters an exception from Play block execution using the exact same
    /// post-exception hooks (`after_exception`, `Blocked` manual reset) as
    /// [`Self::step`]. Returns `(event, chip_reset)`.
    pub(crate) fn enter_exception_from_play(
        &mut self,
        exception: Exception,
        address: Option<u32>,
        in_slot: bool,
        clocks_so_far: u32,
    ) -> (Event, bool) {
        let event = self
            .cpu
            .raise_exception_from_play(exception, address, in_slot, clocks_so_far);
        let mut chip_reset = false;
        match event {
            Event::Exception(exc) => {
                self.after_exception(exc);
                if exc.is_reset() {
                    chip_reset = true;
                }
            }
            Event::Blocked(_) => {
                self.reset(Reset::Manual);
                chip_reset = true;
            }
            _ => {}
        }
        (event, chip_reset)
    }

    /// Runs the step up to and including its next access; `None` when the step
    /// goes on with another part ([`Cpu::part`]).
    pub fn part<E: External + ?Sized>(&mut self, external: &mut E) -> Option<Event> {
        self.part_with_fetch(external).0
    }

    /// Like [`Self::part`], also reporting the logical PC and word of a newly
    /// issued instruction. Replayed accesses stay inside the core. A break
    /// before a delay slot can cancel its issue after the fetch.
    pub fn part_with_fetch<E: External + ?Sized>(
        &mut self,
        external: &mut E,
    ) -> (Option<Event>, Option<(u32, u16)>) {
        let mut fetched = None;
        let event = self.run(external, |ubc, cpu, inside, asid| {
            let event = ubc.part(cpu, inside, asid);
            if event != Some(Event::Exception(Exception::UserBreakBefore)) {
                fetched = inside.fetched;
            }
            event
        });
        (event, fetched)
    }

    /// Inspect the instruction path without filling the ITLB or changing its
    /// replacement order. A misaligned address or a TLB fault gives no word.
    pub fn peek_instruction(&self, pc: u32, external: impl FnOnce(u32) -> u16) -> Option<u16> {
        if pc & 1 != 0 {
            return None;
        }
        let mut mmu = self.on_chip.mmu;
        let user = !self.cpu.regs.privileged();
        Some(match Inside::<()>::instruction(&mut mmu, pc, user).ok()? {
            Target::External(address) => external(address),
            _ => 0,
        })
    }

    /// Resolve a logical instruction address to its 29-bit external address
    /// without filling the ITLB or changing its replacement order.
    #[must_use]
    pub fn peek_instruction_address(&self, pc: u32) -> Option<u32> {
        let user = !self.cpu.regs.privileged();
        if pc & 1 != 0 || (pc >= 0x8000_0000 && user) {
            return None;
        }
        let target = match pc >> 29 {
            4 | 5 => Inside::<()>::direct(pc),
            7 => Target::Nothing,
            _ if self.on_chip.mmu.on() => {
                let physical = self.on_chip.mmu.peek_fetch(pc, user).ok()?;
                Inside::<()>::direct(physical)
            }
            _ => Inside::<()>::direct(pc),
        };
        match target {
            Target::External(address) => Some(address),
            _ => None,
        }
    }

    /// The word at the visible PC if the current step is in progress.
    #[must_use]
    pub fn pending_opcode(&self) -> Option<u16> {
        self.cpu.pending().first().map(|word| *word as u16)
    }

    /// Inspect logical data bytes at the current cut. The board supplies
    /// passive reads for external addresses. TLB faults leave a zero in the
    /// view. Module reads see the latched values without advancing clocks.
    pub fn peek_data(&self, address: u32, out: &mut [u8], external: impl Fn(u32) -> u8) {
        let mut modules = self.on_chip;
        let mut sink = NoEffects;
        let mut inside = Inside {
            external: &mut (),
            user: !self.cpu.regs.privileged(),
            causes: Causes::of(&self.cpu),
            ubc: self.ubc,
            on_chip: &mut modules,
            late: [None; 2],
            touched: false,
            fetched: None,
            sink: &mut sink,
        };
        for (at, byte) in (address..=u32::MAX).zip(out) {
            *byte = match inside.data(at, Access::Read) {
                Ok(Target::External(physical)) => external(physical),
                Ok(Target::Ram(offset)) => self.on_chip.cache.ram_read8(offset),
                Ok(Target::Register(place)) => {
                    // Discard both translation counters and read side effects,
                    // even between adjacent lanes of a single register.
                    *inside.on_chip = self.on_chip;
                    inside.register_value(place) as u8
                }
                Ok(Target::Nothing) | Err(_) => 0,
            };
        }
    }

    fn run<E: External + ?Sized, R: Copy + Into<Option<Event>>>(
        &mut self,
        external: &mut E,
        run: impl FnOnce(&mut Ubc, &mut Cpu, &mut Inside<'_, E, NoEffects>, u32) -> R,
    ) -> R {
        let mut sink = NoEffects;
        self.run_with_sink(external, &mut sink, run)
    }

    fn run_with_sink<E: External + ?Sized, S: EffectsSink, R: Copy + Into<Option<Event>>>(
        &mut self,
        external: &mut E,
        sink: &mut S,
        run: impl FnOnce(&mut Ubc, &mut Cpu, &mut Inside<'_, E, S>, u32) -> R,
    ) -> R {
        let asid = self.on_chip.mmu.asid();
        let mut inside = Inside {
            external,
            user: !self.cpu.regs.privileged(),
            causes: Causes::of(&self.cpu),
            ubc: self.ubc,
            on_chip: &mut self.on_chip,
            late: [None; 2],
            touched: false,
            fetched: None,
            sink,
        };
        let event = run(&mut self.ubc, &mut self.cpu, &mut inside, asid);
        let Inside { late, touched, .. } = inside;
        for (address, value) in late.into_iter().flatten() {
            self.write_late(address, value);
        }
        if touched {
            self.on_chip.update_lines();
        }
        match event.into() {
            Some(Event::Exception(exception)) => self.after_exception(exception),
            Some(Event::Blocked(_)) => self.reset(Reset::Manual),
            _ => {}
        }
        event
    }

    /// Quirk 7.
    fn after_exception(&mut self, exception: Exception) {
        use Exception as E;
        if matches!(
            exception,
            E::InstructionAddressError
                | E::DataAddressErrorRead
                | E::DataAddressErrorWrite
                | E::InstructionTlbMiss
                | E::InstructionTlbProtection
                | E::InstructionTlbMultipleHit
                | E::DataTlbMissRead
                | E::DataTlbMissWrite
                | E::DataTlbProtectionRead
                | E::DataTlbProtectionWrite
                | E::DataTlbMultipleHit
                | E::InitialPageWrite
        ) {
            self.on_chip.mmu.fault(self.cpu.tea);
        }
        if exception.is_reset() {
            self.on_chip.reset(Reset::Manual);
            self.cpu.reset(exception);
        }
    }

    /// A register that the running step had borrowed (quirk 6).
    fn write_late(&mut self, address: u32, value: u32) {
        match address {
            TEA => self.cpu.tea = value,
            TRA => self.cpu.tra = value & TRA_MASK,
            EXPEVT => self.cpu.expevt = value & CODE_MASK,
            INTEVT => self.cpu.intevt = value & CODE_MASK,
            _ => {
                self.ubc.write(address, value);
            }
        }
    }

    /// Moves the next DMA unit. `None` when no channel has one; otherwise the
    /// unit it moved. The machine asks [`Cpu::holds_bus`] first.
    pub fn dma_unit<E: External + ?Sized>(&mut self, external: &mut E) -> Option<Unit> {
        let on_chip = &mut self.on_chip;
        if !on_chip.cpg.clocked(Block::Dmac) {
            return None;
        }
        let unit = on_chip.dmac.start()?;
        let mut buffer = [0; BURST];
        let data = &mut buffer[..unit.bytes as usize];
        match unit.source {
            None => external.device_read(unit.channel, data),
            Some(address) if in_area_7(address) => on_chip.dma_read(address, data),
            Some(address) => external_read(external, address & EXTERNAL_MASK, data),
        }
        match unit.destination {
            None => external.device_write(unit.channel, data),
            Some(address) if in_area_7(address) => on_chip.dma_write(address, data),
            Some(address) => external_write(external, address & EXTERNAL_MASK, data),
        }
        on_chip.dmac.finish(unit);
        on_chip.update_lines();
        Some(unit)
    }

    /// Clocks that may pass before a request line can change by itself or a
    /// serial port has sent a byte.
    #[must_use]
    pub fn horizon(&self) -> Horizon {
        let chip = &self.on_chip;
        let on = |block| chip.cpg.clocked(block);
        let timers = chip.tmu.clocks_to_event().filter(|_| on(Block::Tmu));
        let peripheral = [
            timers.map(|clocks| u32::try_from(clocks).unwrap_or(u32::MAX)),
            chip.scif.clocks_to_event().filter(|_| on(Block::Scif)),
            chip.sci.clocks_to_event().filter(|_| on(Block::Sci)),
        ];
        Horizon {
            core: chip.cpg.clocks_to_event(),
            bus: chip.bsc.clocks_to_event(),
            peripheral: peripheral.into_iter().flatten().min(),
            crystal: chip.rtc.clocks_to_event(),
        }
    }

    /// Advances the watchdog by CPU clocks at ratio 1. The machine carries out
    /// what an overflow asks for, a reset with [`Sh7750::reset`].
    pub fn core_clocks(&mut self, clocks: u32) -> Option<Overflow> {
        let overflow = self.on_chip.cpg.advance(clocks);
        if overflow.is_some() {
            self.on_chip.update_lines();
        }
        overflow
    }

    /// Advances the refresh timer by bus clocks.
    pub fn bus_clocks(&mut self, clocks: u32) {
        self.on_chip.bsc.advance(clocks);
        self.on_chip.bsc.drive(&mut self.on_chip.intc);
    }

    /// Advances the timers and the serial ports by peripheral clocks.
    pub fn peripheral_clocks<E: External + ?Sized>(&mut self, clocks: u32, external: &mut E) {
        self.on_chip.peripheral_clocks(clocks, external);
        self.on_chip.update_lines();
    }

    /// Advances the real-time clock by clocks of its crystal, and the timer
    /// channels that count its output.
    pub fn crystal_clocks(&mut self, clocks: u32) {
        let chip = &mut self.on_chip;
        let cycles = chip.rtc.advance(clocks);
        if chip.cpg.clocked(Block::Tmu) {
            for _ in 0..cycles {
                chip.tmu.rtc_clock();
            }
        }
        chip.update_lines();
    }
}

impl OnChip {
    /// A DMA unit from a register (quirk 9).
    fn dma_read(&mut self, address: u32, data: &mut [u8]) {
        let address = address | P4;
        let value = match address {
            SCFRDR2 => self.scif.dma_read().into(),
            SCRDR1 => self.sci.dma_read().into(),
            _ => self.read(address & !3) >> (8 * (address & 3)),
        };
        for (to, from) in data.iter_mut().zip(value.to_le_bytes()) {
            *to = from;
        }
    }

    /// A DMA unit into a register.
    fn dma_write(&mut self, address: u32, data: &[u8]) {
        let address = address | P4;
        let mut bytes = [0; 4];
        for (to, from) in bytes.iter_mut().zip(data) {
            *to = *from;
        }
        let value = u32::from_le_bytes(bytes);
        match address {
            SCFTDR2 => self.scif.dma_write(bytes[0]),
            SCTDR1 => self.sci.dma_write(bytes[0]),
            // The arrays, whose writes can raise an exception, are not in
            // area 7.
            _ => {
                let _ = self.write(address & !3, value << (8 * (address & 3)));
            }
        }
    }
}

const fn in_area_7(address: u32) -> bool {
    (address >> 26) & 7 == 7
}

fn external_read<E: External + ?Sized>(external: &mut E, address: u32, data: &mut [u8]) {
    match data.len() {
        1 => data[0] = external.read8(address),
        2 => data.copy_from_slice(&external.read16(address).to_le_bytes()),
        BURST => data.copy_from_slice(&external.read_burst(address)),
        _ => {
            for (address, long) in (address..).step_by(4).zip(data.chunks_exact_mut(4)) {
                long.copy_from_slice(&external.read32(address).to_le_bytes());
            }
        }
    }
}

fn external_write<E: External + ?Sized>(external: &mut E, address: u32, data: &[u8]) {
    if let Ok(block) = data.try_into() {
        external.write_burst(address, block);
        return;
    }
    match *data {
        [byte] => external.write8(address, byte),
        [low, high] => external.write16(address, u16::from_le_bytes([low, high])),
        _ => {
            for (address, long) in (address..).step_by(4).zip(data.chunks_exact(4)) {
                external.write32(
                    address,
                    u32::from_le_bytes([long[0], long[1], long[2], long[3]]),
                );
            }
        }
    }
}

/// The registers that the core itself holds, from before the step.
#[derive(Clone, Copy)]
struct Causes {
    tea: u32,
    tra: u32,
    expevt: u32,
    intevt: u32,
}

impl Causes {
    const fn of(cpu: &Cpu) -> Self {
        Self {
            tea: cpu.tea,
            tra: cpu.tra,
            expevt: cpu.expevt,
            intevt: cpu.intevt,
        }
    }
}

/// What answers an access.
enum Target {
    /// The external bus, at 29 address bits.
    External(u32),
    /// The RAM of the operand cache, at this offset.
    Ram(usize),
    /// A register or an array, at its P4 address.
    Register(u32),
    /// Nothing.
    Nothing,
}

/// Surgical TLB invalidation scope recorded during a Play step.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TlbInvalidation {
    All,
    Asid(u16),
    TwoAsids(u16, u16),
}

/// Side-effect summary captured during a Play memory operation or Exact
/// fallback step so the block cache can invalidate surgically.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct MemoryEffects {
    /// External 29-bit physical writes `(phys_addr, byte_len)`.
    pub ext_writes: [Option<(u32, u32)>; 2],
    /// External 29-bit physical data addresses accessed (read or write; up to
    /// two distinct accesses for `MAC.L`/`MAC.W`/`FMOV` 64-bit).
    pub ext_accesses: [Option<u32>; 2],
    /// External 29-bit physical address of an `OCBI`/`OCBP`/`OCBWB` op.
    pub cache_block_phys: Option<u32>,
    /// P4 register or array address accessed (read or write).
    pub p4_access: Option<u32>,
    /// `CCR.ICI` was written (global instruction cache invalidation).
    pub ccr_ici: bool,
    /// `MMUCR.TI` was written (global TLB invalidation).
    pub mmucr_ti: bool,
    /// Surgical TLB invalidation from `LDTLB` or TLB array writes.
    pub tlb: Option<TlbInvalidation>,
    /// A chip reset occurred (`Blocked` or TLB multiple hit).
    pub chip_reset: bool,
}

impl MemoryEffects {
    /// Returns the first observable device/MMIO address accessed during this
    /// step (preferring on-chip P4 registers, then any external address marked
    /// as MMIO by `policy`). A read that `policy` calls free does not count,
    /// unless the step also wrote.
    pub(crate) fn device_sync_addr<F: crate::play::CodeMemoryPolicy>(
        &self,
        policy: &F,
    ) -> Option<u32> {
        if let Some(p4) = self.p4_access {
            return Some(p4);
        }
        let wrote = self.ext_writes[0].is_some();
        self.ext_accesses
            .into_iter()
            .flatten()
            .find(|&phys| policy.is_mmio(phys) && (wrote || !policy.is_free_read(phys)))
    }

    fn push_access(&mut self, phys: u32) {
        if self.ext_accesses[0].is_none() {
            self.ext_accesses[0] = Some(phys);
        } else if self.ext_accesses[0] != Some(phys) && self.ext_accesses[1].is_none() {
            self.ext_accesses[1] = Some(phys);
        }
    }

    fn push_write(&mut self, phys: u32, len: u32) {
        if let Some((prev_addr, prev_len)) = self.ext_writes[0] {
            if prev_addr.wrapping_add(prev_len) == phys {
                self.ext_writes[0] = Some((prev_addr, prev_len.saturating_add(len)));
                return;
            }
            debug_assert!(
                self.ext_writes[1].is_none(),
                "single SH-4 step cannot exceed two non-contiguous external writes"
            );
            self.ext_writes[1] = Some((phys, len));
        } else {
            self.ext_writes[0] = Some((phys, len));
        }
    }

    fn merge_tlb(&mut self, next: TlbInvalidation) {
        self.tlb = Some(match (self.tlb, next) {
            (None, n) => n,
            (Some(TlbInvalidation::Asid(a)), TlbInvalidation::Asid(b)) if a == b => {
                TlbInvalidation::Asid(a)
            }
            (Some(TlbInvalidation::Asid(a)), TlbInvalidation::Asid(b)) => {
                TlbInvalidation::TwoAsids(a, b)
            }
            _ => TlbInvalidation::All,
        });
    }
}

trait EffectsSink {
    fn on_ext_read(&mut self, _phys: u32) {}
    fn on_ext_write(&mut self, _phys: u32, _len: u32) {}
    fn on_p4_read(&mut self, _addr: u32) {}
    fn on_p4_write(&mut self, _place: u32, _value: u32, _mmu_before: &Mmu) {}
    fn on_cache_block(&mut self, _phys: u32) {}
    fn on_ldtlb(&mut self, _mmu_before: &Mmu) {}
}

struct NoEffects;
impl EffectsSink for NoEffects {}

#[derive(Default)]
struct RecordEffects(MemoryEffects);

impl EffectsSink for RecordEffects {
    fn on_ext_read(&mut self, phys: u32) {
        self.0.push_access(phys);
    }

    fn on_ext_write(&mut self, phys: u32, len: u32) {
        self.0.push_access(phys);
        self.0.push_write(phys, len);
    }

    fn on_p4_read(&mut self, addr: u32) {
        self.0.p4_access = Some(addr);
    }

    fn on_p4_write(&mut self, place: u32, value: u32, mmu_before: &Mmu) {
        self.0.p4_access = Some(place);
        if place == CCR && value & CCR_ICI != 0 {
            self.0.ccr_ici = true;
        }
        if place == MMUCR && value & MMUCR_TI != 0 {
            self.0.mmucr_ti = true;
        }
        let bank = place >> 24;
        if !matches!(bank, 0xF2 | 0xF3 | 0xF6 | 0xF7) {
            return;
        }
        if mmu_before.mmucr() & MMUCR_SV != 0 {
            self.0.merge_tlb(TlbInvalidation::All);
            return;
        }
        // Associative UTLB write (bit 7 set on 0xF6xxxxxx).
        if bank == 0xF6 && place & 0x80 != 0 {
            let has_shared = mmu_before
                .unified()
                .iter()
                .chain(mmu_before.instruction())
                .any(|e| e.ptel & (PTEL_V | PTEL_SH) == (PTEL_V | PTEL_SH));
            if has_shared {
                self.0.merge_tlb(TlbInvalidation::All);
            } else {
                self.0
                    .merge_tlb(TlbInvalidation::Asid((mmu_before.asid() & 0xFF) as u16));
            }
            return;
        }
        let entry = match bank {
            0xF2 | 0xF3 => mmu_before.instruction()[((place >> 8) as usize) % 4],
            _ => mmu_before.unified()[((place >> 8) as usize) % 64],
        };
        let old_sh = entry.ptel & PTEL_SH != 0;
        let old_asid = (entry.pteh & PTEH_ASID) as u16;
        let (new_asid, new_sh) = match bank {
            0xF2 | 0xF6 => ((value & PTEH_ASID) as u16, old_sh),
            _ => (old_asid, (place & (1 << 23) == 0) && (value & PTEL_SH != 0)),
        };
        if old_sh || new_sh {
            self.0.merge_tlb(TlbInvalidation::All);
        } else if old_asid == new_asid {
            self.0.merge_tlb(TlbInvalidation::Asid(old_asid));
        } else {
            self.0
                .merge_tlb(TlbInvalidation::TwoAsids(old_asid, new_asid));
        }
    }

    fn on_cache_block(&mut self, phys: u32) {
        self.0.cache_block_phys = Some(phys);
    }

    fn on_ldtlb(&mut self, mmu_before: &Mmu) {
        let index = ((mmu_before.mmucr() >> MMUCR_URC_SHIFT) & 0x3F) as usize;
        let old = mmu_before.unified()[index];
        let old_valid = old.ptel & PTEL_V != 0;
        let old_sh = old_valid && (old.ptel & PTEL_SH != 0);
        let old_asid = (old.pteh & PTEH_ASID) as u16;
        let new_sh = mmu_before.ptel() & PTEL_SH != 0;
        let new_asid = (mmu_before.pteh() & PTEH_ASID) as u16;
        if (mmu_before.mmucr() & MMUCR_SV != 0) || old_sh || new_sh {
            self.0.merge_tlb(TlbInvalidation::All);
        } else if old_valid && old_asid != new_asid {
            self.0
                .merge_tlb(TlbInvalidation::TwoAsids(old_asid, new_asid));
        } else {
            self.0.merge_tlb(TlbInvalidation::Asid(new_asid));
        }
    }
}

/// The memory system as the core sees it during one step.
struct Inside<'a, E: ?Sized, S = NoEffects> {
    external: &'a mut E,
    on_chip: &'a mut OnChip,
    user: bool,
    causes: Causes,
    /// The user break controller from before the step.
    ubc: Ubc,
    /// Writes to registers that the step has borrowed, two for a quadword.
    late: [Option<(u32, u32)>; 2],
    /// A register was used: a request line may have changed.
    touched: bool,
    /// At most one new bus access per part.
    fetched: Option<(u32, u16)>,
    sink: &'a mut S,
}

impl<E: ?Sized, S> Inside<'_, E, S> {
    /// The target of an external address that the program names itself.
    const fn direct(address: u32) -> Target {
        let physical = address & EXTERNAL_MASK;
        if in_area_7(physical) {
            Target::Nothing
        } else {
            Target::External(physical)
        }
    }

    /// The target of an address from the TLB (quirk 1).
    const fn translated(physical: u32) -> Target {
        if in_area_7(physical) {
            Target::Register(physical | P4)
        } else {
            Target::External(physical)
        }
    }

    fn instruction(mmu: &mut Mmu, address: u32, user: bool) -> Result<Target, Fault> {
        Ok(match address >> 29 {
            4 | 5 => Self::direct(address),
            7 => Target::Nothing,
            _ if mmu.on() => {
                let physical = mmu
                    .fetch(address, user)
                    .map_err(|exception| Fault { exception, address })?;
                Self::direct(physical)
            }
            _ => Self::direct(address),
        })
    }

    fn data(&mut self, address: u32, access: Access) -> Result<Target, Fault> {
        match address >> 29 {
            4 | 5 => Ok(Self::direct(address)),
            7 if is_store_queue(address) => {
                self.check_queue(address, access)?;
                Ok(Target::Nothing)
            }
            7 if address >= REGISTERS || address >> 27 == 0xF000_0000 >> 27 => {
                Ok(Target::Register(address))
            }
            7 => Ok(Target::Nothing),
            _ => {
                if let Some(offset) = self.on_chip.cache.ram_offset(address) {
                    return Ok(Target::Ram(offset));
                }
                if !self.on_chip.mmu.on() {
                    return Ok(Self::direct(address));
                }
                self.translate(address, access).map(Self::translated)
            }
        }
    }

    fn translate(&mut self, address: u32, access: Access) -> Result<u32, Fault> {
        self.on_chip
            .mmu
            .data(address, access, self.user)
            .map_err(|exception| Fault { exception, address })
    }

    /// Quirk 2. Returns the external address when the TLB gives it.
    fn check_queue(&mut self, address: u32, access: Access) -> Result<Option<u32>, Fault> {
        if self.user && self.on_chip.mmu.queues_privileged() {
            let exception = match access {
                Access::Read => Exception::DataAddressErrorRead,
                Access::Write => Exception::DataAddressErrorWrite,
            };
            return Err(Fault { exception, address });
        }
        if !self.on_chip.mmu.on() {
            return Ok(None);
        }
        self.translate(address, access).map(Some)
    }

    fn register_value(&mut self, address: u32) -> u32 {
        let place = address & !3;
        let value = match place {
            TEA => self.causes.tea,
            TRA => self.causes.tra,
            EXPEVT => self.causes.expevt,
            INTEVT => self.causes.intevt,
            _ => match self.ubc.read(place) {
                Some(value) => value,
                None => self.on_chip.read(place),
            },
        };
        value >> (8 * (address & 3))
    }
}

impl<E: External + ?Sized, S: EffectsSink> Inside<'_, E, S> {
    /// Brings the modules up to date before the first use of a register.
    fn touch(&mut self) {
        if self.touched {
            return;
        }
        self.touched = true;
        let owed = self.external.owed();
        if owed != Owed::default() {
            // Before the horizon nothing overflows.
            let _ = self.on_chip.cpg.advance(owed.core);
            self.on_chip.bsc.advance(owed.bus);
            self.on_chip
                .peripheral_clocks(owed.peripheral, self.external);
        }
    }

    fn register(&mut self, address: u32) -> u32 {
        self.sink.on_p4_read(address);
        self.touch();
        self.register_value(address)
    }

    /// `logical` is the address that the program used.
    fn set_register(&mut self, address: u32, value: u32, logical: u32) -> Result<(), Fault> {
        self.touch();
        let place = address & !3;
        let value = value << (8 * (address & 3));
        self.sink.on_p4_write(place, value, &self.on_chip.mmu);
        if matches!(place, TEA | TRA | EXPEVT | INTEVT) || self.ubc.read(place).is_some() {
            let free = usize::from(self.late[0].is_some());
            self.late[free] = Some((place, value));
            return Ok(());
        }
        self.on_chip.write(place, value).map_err(|exception| Fault {
            exception,
            address: logical,
        })
    }

    /// `logical` is the address that the program used.
    fn long(&mut self, target: &Target, offset: u32, logical: u32) -> u32 {
        match *target {
            Target::External(address) => {
                let phys = address + offset;
                self.sink.on_ext_read(phys);
                if self.on_chip.cached_read(logical) {
                    self.external.read_cached32(phys)
                } else {
                    self.external.read32(phys)
                }
            }
            Target::Ram(at) => self.on_chip.cache.ram_read32(at + offset as usize),
            Target::Register(address) => self.register(address + offset),
            Target::Nothing => 0,
        }
    }

    fn set_long(
        &mut self,
        target: &Target,
        offset: u32,
        value: u32,
        logical: u32,
    ) -> Result<(), Fault> {
        match *target {
            Target::External(address) => {
                let phys = address + offset;
                self.sink.on_ext_write(phys, 4);
                self.external.write32(phys, value);
            }
            Target::Ram(at) => self.on_chip.cache.ram_write32(at + offset as usize, value),
            Target::Register(address) => {
                return self.set_register(address + offset, value, logical);
            }
            Target::Nothing if is_store_queue(logical) => {
                self.on_chip.queues.write(logical + offset, value);
            }
            Target::Nothing => {}
        }
        Ok(())
    }
}

impl<E: External + ?Sized, S: EffectsSink> Bus for Inside<'_, E, S> {
    fn fetch(&mut self, address: u32) -> Result<u16, Fault> {
        let target = Self::instruction(&mut self.on_chip.mmu, address, self.user)?;
        let word = match target {
            Target::External(at) if self.on_chip.cached_fetch(address) => {
                self.external.fetch_cached16(at)
            }
            Target::External(at) => self.external.fetch16(at),
            _ => 0,
        };
        self.fetched = Some((address, word));
        Ok(word)
    }

    fn read8(&mut self, address: u32) -> Result<u8, Fault> {
        Ok(match self.data(address, Access::Read)? {
            Target::External(phys) => {
                self.sink.on_ext_read(phys);
                if self.on_chip.cached_read(address) {
                    self.external.read_cached8(phys)
                } else {
                    self.external.read8(phys)
                }
            }
            Target::Ram(offset) => self.on_chip.cache.ram_read8(offset),
            Target::Register(address) => self.register(address) as u8,
            Target::Nothing => 0,
        })
    }

    fn read16(&mut self, address: u32) -> Result<u16, Fault> {
        Ok(match self.data(address, Access::Read)? {
            Target::External(phys) => {
                self.sink.on_ext_read(phys);
                if self.on_chip.cached_read(address) {
                    self.external.read_cached16(phys)
                } else {
                    self.external.read16(phys)
                }
            }
            Target::Ram(offset) => self.on_chip.cache.ram_read16(offset),
            Target::Register(address) => self.register(address) as u16,
            Target::Nothing => 0,
        })
    }

    fn read32(&mut self, address: u32) -> Result<u32, Fault> {
        let target = self.data(address, Access::Read)?;
        Ok(self.long(&target, 0, address))
    }

    fn read64(&mut self, address: u32) -> Result<u64, Fault> {
        let target = self.data(address, Access::Read)?;
        let high = self.long(&target, 0, address);
        let low = self.long(&target, 4, address);
        Ok((u64::from(high) << 32) | u64::from(low))
    }

    fn write8(&mut self, address: u32, value: u8) -> Result<(), Fault> {
        match self.data(address, Access::Write)? {
            Target::External(address) => {
                self.sink.on_ext_write(address, 1);
                self.external.write8(address, value);
            }
            Target::Ram(offset) => self.on_chip.cache.ram_write8(offset, value),
            Target::Register(at) => return self.set_register(at, value.into(), address),
            Target::Nothing => {}
        }
        Ok(())
    }

    fn write16(&mut self, address: u32, value: u16) -> Result<(), Fault> {
        match self.data(address, Access::Write)? {
            Target::External(address) => {
                self.sink.on_ext_write(address, 2);
                self.external.write16(address, value);
            }
            Target::Ram(offset) => self.on_chip.cache.ram_write16(offset, value),
            Target::Register(at) => return self.set_register(at, value.into(), address),
            Target::Nothing => {}
        }
        Ok(())
    }

    fn write32(&mut self, address: u32, value: u32) -> Result<(), Fault> {
        let target = self.data(address, Access::Write)?;
        self.set_long(&target, 0, value, address)
    }

    fn write64(&mut self, address: u32, value: u64) -> Result<(), Fault> {
        let target = self.data(address, Access::Write)?;
        self.set_long(&target, 0, (value >> 32) as u32, address)?;
        self.set_long(&target, 4, value as u32, address)
    }

    fn prefetch(&mut self, address: u32) -> Result<(), Fault> {
        if !is_store_queue(address) {
            return Ok(());
        }
        let target = match self.check_queue(address, Access::Read)? {
            Some(physical) => physical & !(BURST as u32 - 1),
            None => store_queue_target(address, self.on_chip.qacr[store_queue_index(address)]),
        };
        let data = self.on_chip.queues.block(address);
        self.sink.on_ext_write(target, BURST as u32);
        self.external.write_burst(target, &data);
        Ok(())
    }

    fn cache_block(&mut self, op: CacheOp, address: u32) -> Result<(), Fault> {
        let access = match op {
            CacheOp::Invalidate => Access::Write,
            CacheOp::Purge | CacheOp::WriteBack => Access::Read,
        };
        if !is_store_queue(address) {
            if let Target::External(phys) = self.data(address, access)? {
                self.sink.on_cache_block(phys);
            }
        }
        Ok(())
    }

    fn load_tlb(&mut self) {
        self.sink.on_ldtlb(&self.on_chip.mmu);
        self.on_chip.mmu.load();
    }

    fn set_privileged(&mut self, privileged: bool) {
        self.user = !privileged;
    }
}

/// Per-instruction fast-memory telemetry deltas returned by
/// [`Sh7750::execute_memory_play_fast`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct FastAccessCounts {
    pub fast_reads: u64,
    pub fast_writes: u64,
    pub slow_fallbacks: u64,
    pub sq_fast_ram_bursts: u64,
    pub sq_slow_bursts: u64,
}

/// Play-profile memory adapter wrapping a [`FastMemoryBus`].
///
/// Resolves on-chip OC-RAM (`0x7C00_0000..=0x7FFF_FFFF` with `CCR.OCE &&
/// CCR.ORA`), P4 registers/arrays, Store Queue fills, and MMU translations
/// identically to [`Inside`], and routes `Target::External(phys)` reads,
/// writes, and 32-byte Store Queue `PREF` bursts through the direct fast path
/// when `fast_config.enabled` is set.
struct InsideFast<'a, E: ?Sized, S> {
    external: &'a mut E,
    on_chip: &'a mut OnChip,
    user: bool,
    causes: Causes,
    ubc: Ubc,
    late: [Option<(u32, u32)>; 2],
    /// Step-wide flag: at least one on-chip register was touched, so
    /// `on_chip.update_lines()` must run at the end of the step.
    touched: bool,
    /// Per-part flag: resets on every `begin_part_access()` so multi-access
    /// instructions (such as `MAC.L`, `TAS.B`, `AND.B`) synchronise on-chip
    /// clocks via `external.owed()` before EACH register-access part.
    part_synced: bool,
    fetched: Option<(u32, u16)>,
    sink: &'a mut S,
    fast_config: FastMemoryConfig,
    counts: FastAccessCounts,
    part_offset: u64,
}

impl<E: ?Sized, S> InsideFast<'_, E, S> {
    const fn direct(address: u32) -> Target {
        let physical = address & EXTERNAL_MASK;
        if in_area_7(physical) {
            Target::Nothing
        } else {
            Target::External(physical)
        }
    }

    const fn translated(physical: u32) -> Target {
        if in_area_7(physical) {
            Target::Register(physical | P4)
        } else {
            Target::External(physical)
        }
    }

    fn instruction(mmu: &mut Mmu, address: u32, user: bool) -> Result<Target, Fault> {
        Ok(match address >> 29 {
            4 | 5 => Self::direct(address),
            7 => Target::Nothing,
            _ if mmu.on() => {
                let physical = mmu
                    .fetch(address, user)
                    .map_err(|exception| Fault { exception, address })?;
                Self::direct(physical)
            }
            _ => Self::direct(address),
        })
    }

    fn data(&mut self, address: u32, access: Access) -> Result<Target, Fault> {
        match address >> 29 {
            4 | 5 => Ok(Self::direct(address)),
            7 if is_store_queue(address) => {
                self.check_queue(address, access)?;
                Ok(Target::Nothing)
            }
            7 if address >= REGISTERS || address >> 27 == 0xF000_0000 >> 27 => {
                Ok(Target::Register(address))
            }
            7 => Ok(Target::Nothing),
            _ => {
                // Operand-cache RAM (CCR.OCE && CCR.ORA) always takes priority
                // over external RAM and MMU translation.
                if let Some(offset) = self.on_chip.cache.ram_offset(address) {
                    return Ok(Target::Ram(offset));
                }
                if !self.on_chip.mmu.on() {
                    return Ok(Self::direct(address));
                }
                self.translate(address, access).map(Self::translated)
            }
        }
    }

    fn translate(&mut self, address: u32, access: Access) -> Result<u32, Fault> {
        self.on_chip
            .mmu
            .data(address, access, self.user)
            .map_err(|exception| Fault { exception, address })
    }

    fn check_queue(&mut self, address: u32, access: Access) -> Result<Option<u32>, Fault> {
        if self.user && self.on_chip.mmu.queues_privileged() {
            let exception = match access {
                Access::Read => Exception::DataAddressErrorRead,
                Access::Write => Exception::DataAddressErrorWrite,
            };
            return Err(Fault { exception, address });
        }
        if !self.on_chip.mmu.on() {
            return Ok(None);
        }
        self.translate(address, access).map(Some)
    }

    fn register_value(&mut self, address: u32) -> u32 {
        let place = address & !3;
        let value = match place {
            TEA => self.causes.tea,
            TRA => self.causes.tra,
            EXPEVT => self.causes.expevt,
            INTEVT => self.causes.intevt,
            _ => match self.ubc.read(place) {
                Some(value) => value,
                None => self.on_chip.read(place),
            },
        };
        value >> (8 * (address & 3))
    }
}

impl<E: FastMemoryBus + ?Sized, S: EffectsSink> InsideFast<'_, E, S> {
    #[inline]
    fn begin_part_access(&mut self) {
        self.external.set_access_part_offset(self.part_offset);
        self.part_offset += 1;
        self.part_synced = false;
    }

    fn touch(&mut self) {
        self.touched = true;
        if self.part_synced {
            return;
        }
        self.part_synced = true;
        let owed = self.external.owed();
        if owed != Owed::default() {
            let _ = self.on_chip.cpg.advance(owed.core);
            self.on_chip.bsc.advance(owed.bus);
            self.on_chip
                .peripheral_clocks(owed.peripheral, self.external);
        }
    }

    fn register(&mut self, address: u32) -> u32 {
        self.sink.on_p4_read(address);
        self.touch();
        self.register_value(address)
    }

    fn set_register(&mut self, address: u32, value: u32, logical: u32) -> Result<(), Fault> {
        self.touch();
        let place = address & !3;
        let value = value << (8 * (address & 3));
        self.sink.on_p4_write(place, value, &self.on_chip.mmu);
        if matches!(place, TEA | TRA | EXPEVT | INTEVT) || self.ubc.read(place).is_some() {
            let free = usize::from(self.late[0].is_some());
            self.late[free] = Some((place, value));
            return Ok(());
        }
        self.on_chip.write(place, value).map_err(|exception| Fault {
            exception,
            address: logical,
        })
    }

    /// `logical` is the address that the program used.
    fn long(&mut self, target: &Target, offset: u32, logical: u32) -> u32 {
        match *target {
            Target::External(address) => {
                let phys = address + offset;
                if self.fast_config.enabled {
                    if let Some(val) = self.external.fast_read32(phys) {
                        self.counts.fast_reads += 1;
                        return val;
                    }
                }
                self.counts.slow_fallbacks += 1;
                self.sink.on_ext_read(phys);
                if self.on_chip.cached_read(logical) {
                    self.external.read_cached32(phys)
                } else {
                    self.external.read32(phys)
                }
            }
            Target::Ram(at) => self.on_chip.cache.ram_read32(at + offset as usize),
            Target::Register(address) => self.register(address + offset),
            Target::Nothing => 0,
        }
    }

    fn set_long(
        &mut self,
        target: &Target,
        offset: u32,
        value: u32,
        logical: u32,
    ) -> Result<(), Fault> {
        match *target {
            Target::External(address) => {
                let phys = address + offset;
                self.sink.on_ext_write(phys, 4);
                if self.fast_config.enabled && self.external.fast_write32(phys, value) {
                    self.counts.fast_writes += 1;
                    return Ok(());
                }
                self.counts.slow_fallbacks += 1;
                self.external.write32(phys, value);
            }
            Target::Ram(at) => self.on_chip.cache.ram_write32(at + offset as usize, value),
            Target::Register(address) => {
                return self.set_register(address + offset, value, logical);
            }
            Target::Nothing if is_store_queue(logical) => {
                self.on_chip.queues.write(logical + offset, value);
            }
            Target::Nothing => {}
        }
        Ok(())
    }
}

impl<E: FastMemoryBus + ?Sized, S: EffectsSink> Bus for InsideFast<'_, E, S> {
    fn fetch(&mut self, address: u32) -> Result<u16, Fault> {
        self.begin_part_access();
        let target = Self::instruction(&mut self.on_chip.mmu, address, self.user)?;
        let word = match target {
            Target::External(at) if self.on_chip.cached_fetch(address) => {
                self.external.fetch_cached16(at)
            }
            Target::External(at) => self.external.fetch16(at),
            _ => 0,
        };
        self.fetched = Some((address, word));
        Ok(word)
    }

    fn read8(&mut self, address: u32) -> Result<u8, Fault> {
        self.begin_part_access();
        Ok(match self.data(address, Access::Read)? {
            Target::External(phys) => {
                if self.fast_config.enabled {
                    if let Some(val) = self.external.fast_read8(phys) {
                        self.counts.fast_reads += 1;
                        return Ok(val);
                    }
                }
                self.counts.slow_fallbacks += 1;
                self.sink.on_ext_read(phys);
                if self.on_chip.cached_read(address) {
                    self.external.read_cached8(phys)
                } else {
                    self.external.read8(phys)
                }
            }
            Target::Ram(offset) => self.on_chip.cache.ram_read8(offset),
            Target::Register(address) => self.register(address) as u8,
            Target::Nothing => 0,
        })
    }

    fn read16(&mut self, address: u32) -> Result<u16, Fault> {
        self.begin_part_access();
        Ok(match self.data(address, Access::Read)? {
            Target::External(phys) => {
                if self.fast_config.enabled {
                    if let Some(val) = self.external.fast_read16(phys) {
                        self.counts.fast_reads += 1;
                        return Ok(val);
                    }
                }
                self.counts.slow_fallbacks += 1;
                self.sink.on_ext_read(phys);
                if self.on_chip.cached_read(address) {
                    self.external.read_cached16(phys)
                } else {
                    self.external.read16(phys)
                }
            }
            Target::Ram(offset) => self.on_chip.cache.ram_read16(offset),
            Target::Register(address) => self.register(address) as u16,
            Target::Nothing => 0,
        })
    }

    fn read32(&mut self, address: u32) -> Result<u32, Fault> {
        self.begin_part_access();
        let target = self.data(address, Access::Read)?;
        Ok(self.long(&target, 0, address))
    }

    fn read64(&mut self, address: u32) -> Result<u64, Fault> {
        self.begin_part_access();
        let target = self.data(address, Access::Read)?;
        if let Target::External(phys) = target {
            if self.fast_config.enabled {
                if let Some(val) = self.external.fast_read64(phys) {
                    self.counts.fast_reads += 1;
                    return Ok(val);
                }
            }
        }
        let high = self.long(&target, 0, address);
        let low = self.long(&target, 4, address);
        Ok((u64::from(high) << 32) | u64::from(low))
    }

    fn write8(&mut self, address: u32, value: u8) -> Result<(), Fault> {
        self.begin_part_access();
        match self.data(address, Access::Write)? {
            Target::External(phys) => {
                self.sink.on_ext_write(phys, 1);
                if self.fast_config.enabled && self.external.fast_write8(phys, value) {
                    self.counts.fast_writes += 1;
                    return Ok(());
                }
                self.counts.slow_fallbacks += 1;
                self.external.write8(phys, value);
            }
            Target::Ram(offset) => self.on_chip.cache.ram_write8(offset, value),
            Target::Register(at) => return self.set_register(at, value.into(), address),
            Target::Nothing => {}
        }
        Ok(())
    }

    fn write16(&mut self, address: u32, value: u16) -> Result<(), Fault> {
        self.begin_part_access();
        match self.data(address, Access::Write)? {
            Target::External(phys) => {
                self.sink.on_ext_write(phys, 2);
                if self.fast_config.enabled && self.external.fast_write16(phys, value) {
                    self.counts.fast_writes += 1;
                    return Ok(());
                }
                self.counts.slow_fallbacks += 1;
                self.external.write16(phys, value);
            }
            Target::Ram(offset) => self.on_chip.cache.ram_write16(offset, value),
            Target::Register(at) => return self.set_register(at, value.into(), address),
            Target::Nothing => {}
        }
        Ok(())
    }

    fn write32(&mut self, address: u32, value: u32) -> Result<(), Fault> {
        self.begin_part_access();
        let target = self.data(address, Access::Write)?;
        self.set_long(&target, 0, value, address)
    }

    fn write64(&mut self, address: u32, value: u64) -> Result<(), Fault> {
        self.begin_part_access();
        let target = self.data(address, Access::Write)?;
        if let Target::External(phys) = target {
            if self.fast_config.enabled {
                self.sink.on_ext_write(phys, 8);
                if self.external.fast_write64(phys, value) {
                    self.counts.fast_writes += 1;
                    return Ok(());
                }
                self.counts.slow_fallbacks += 1;
                self.external.write32(phys, (value >> 32) as u32);
                self.external.write32(phys + 4, value as u32);
                return Ok(());
            }
        }
        self.set_long(&target, 0, (value >> 32) as u32, address)?;
        self.set_long(&target, 4, value as u32, address)
    }

    fn prefetch(&mut self, address: u32) -> Result<(), Fault> {
        self.begin_part_access();
        if !is_store_queue(address) {
            return Ok(());
        }
        let target = match self.check_queue(address, Access::Read)? {
            Some(physical) => physical & !(BURST as u32 - 1),
            None => store_queue_target(address, self.on_chip.qacr[store_queue_index(address)]),
        };
        let data = self.on_chip.queues.block(address);
        self.sink.on_ext_write(target, BURST as u32);
        if self.fast_config.enabled
            && self.fast_config.fast_store_queues
            && self.external.fast_write_burst(target, &data)
        {
            self.counts.sq_fast_ram_bursts += 1;
            return Ok(());
        }
        self.counts.sq_slow_bursts += 1;
        self.external.write_burst(target, &data);
        Ok(())
    }

    fn cache_block(&mut self, op: CacheOp, address: u32) -> Result<(), Fault> {
        self.begin_part_access();
        let access = match op {
            CacheOp::Invalidate => Access::Write,
            CacheOp::Purge | CacheOp::WriteBack => Access::Read,
        };
        if !is_store_queue(address) {
            if let Target::External(phys) = self.data(address, access)? {
                self.sink.on_cache_block(phys);
            }
        }
        Ok(())
    }

    fn load_tlb(&mut self) {
        self.sink.on_ldtlb(&self.on_chip.mmu);
        self.on_chip.mmu.load();
    }

    fn set_privileged(&mut self, privileged: bool) {
        self.user = !privileged;
    }
}
