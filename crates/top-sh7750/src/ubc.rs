// SPDX-License-Identifier: MPL-2.0
//! SH7750 user break controller (UBC): two channels of break conditions.
//!
//! # Overview
//!
//! **Official · \[2] chapter 20; high unless stated.** Each channel compares
//! the instruction fetches and the data accesses of the processor with an
//! address, an address space number, a direction and a size. Channel B can
//! also compare the data. A match raises the user break exception, before or
//! after the instruction.
//!
//! The controller sees every access of the core, so the owner runs the core
//! through it: [`Ubc::step`] in place of [`Cpu::step`], [`Ubc::part`] in place
//! of [`Cpu::part`]. With both channels off they add one test.
//!
//! # Register map
//!
//! | Register | Bits | Meaning |
//! |---|---|---|
//! | BARA (`FF200000`), BARB (`FF20000C`) | 31:0 | logical address |
//! | BASRA (`FF000014`), BASRB (`FF000018`) | 7:0 | address space number |
//! | BAMRA (`FF200004`), BAMRB (`FF200010`) | 3, 1:0 | ignore the low 0, 10, 12, all, 16, 20 bits (0 to 5) |
//! | | 2 | ignore the address space number |
//! | BBRA (`FF200008`), BBRB (`FF200014`) | 5, 4 | match data accesses, fetches |
//! | | 3, 2 | match writes, reads |
//! | | 6, 1:0 | size: any, 1, 2, 4, 8 bytes (0 to 4) |
//! | BDRB (`FF200018`), BDMRB (`FF20001C`) | 31:0 | data of channel B, bits to ignore |
//! | BRCR (`FF200020`) | 15, 14 | CMFA, CMFB: a match happened |
//! | | 10, 6 | PCBA, PCBB: break after (1) the fetched instruction |
//! | | 7 | DBEB: compare the data in channel B |
//! | | 3 | SEQ: channel B counts only after channel A |
//! | | 0 | UBDE: go to DBR instead of VBR + `100` |
//!
//! # Behaviour and quirks
//!
//! 1. **A fetch** is a word read. A break address with bit 0 set never
//!    matches one.
//! 2. **Before the instruction.** The saved PC is the instruction, or its
//!    delayed branch when it sits in a slot. The break comes before the faults
//!    of the fetch. The slot of RTE cannot break this way.
//! 3. **After the instruction.** A delayed branch and its slot end together.
//!    The saved PC is the next instruction. An instruction that is run again
//!    after an exception sets no flag. After TRAPA the flag is set and the
//!    break is lost, because the trap comes first.
//! 4. **SR.BL** masks the break and not the flag. It counts as it was before
//!    the instruction for a break before it, as it is after it for a data
//!    access, and as the OR of both for a break after a fetched instruction.
//! 5. **Data accesses** compare the address down to the size of the access.
//!    PREF, OCBP and OCBWB are longword reads, OCBI a longword write, all
//!    without data, so they never match while DBEB is set. TAS.B is a read and
//!    a write.
//! 6. **Data.** A byte is compared as two equal bytes and a word as it is, both
//!    with the lower half of BDRB. Either half of a quadword can match.
//! 7. **Sequence.** Channel A sets no flag then. A match of channel B, or
//!    clearing SEQ, ends the sequence. Without SEQ, a break after one
//!    instruction and one before the next are a single break with both flags.
//! 8. **Reset.** Only a power-on reset clears the registers. Those that \[2]
//!    calls undefined are zero here.
//!
//! # Known unknowns
//!
//! - A data break with DBEB comes one to four instructions late on the chip;
//!   which one is not specified. Here it comes at once.
//! - A new register value takes some instructions to act on the chip and none
//!   here. The distances at which a sequence is not guaranteed are not
//!   modelled.
//! - A break after SLEEP is forbidden. Here the flag is set and the core
//!   sleeps.
//!
//! # References
//!
//! See the crate root header: \[2] chapter 20.
use top_state::pod_struct;

use crate::bus::{Bus, CacheOp, Fault};
use crate::cpu::{Cpu, Event};
use crate::decode::{Op, decode};
use crate::exception::Exception;
use crate::peripherals::ccn::{BASRA, BASRB};
use crate::peripherals::ubc::{BAMRA, BAMRB, BARA, BARB, BBRA, BBRB, BDMRB, BDRB, BRCR};
use crate::regs::sr;

const BASM: u32 = 1 << 2;

const BBR_WRITABLE: u32 = 0x7F;
const BBR_OPERAND: u32 = 1 << 5;
const BBR_FETCH: u32 = 1 << 4;
const BBR_WRITE: u32 = 1 << 3;
const BBR_READ: u32 = 1 << 2;

const BRCR_WRITABLE: u32 = 0xC4C9;
/// Condition match flags of channels A and B.
const CMF: [u32; 2] = [1 << 15, 1 << 14];
/// Break after the fetched instruction, channels A and B.
const PCB: [u32; 2] = [1 << 10, 1 << 6];
const DBEB: u32 = 1 << 7;
const SEQ: u32 = 1 << 3;
const UBDE: u32 = 1 << 0;

const A: usize = 0;
const B: usize = 1;
/// Matches of the running step: a fetch in bits 0 and 1, a data access in bits
/// 2 and 3.
const FETCHED: u32 = 0;
const ACCESSED: u32 = 2;

/// The conditions of one channel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Channel {
    bar: u32,
    basr: u32,
    bamr: u32,
    bbr: u32,
}
pod_struct!(Channel {
    1 => bar: u32,
    2 => basr: u32,
    3 => bamr: u32,
    4 => bbr: u32,
});

/// A data access as the comparators see it.
#[derive(Clone, Copy)]
struct Access {
    address: u32,
    bytes: u32,
    write: bool,
    /// The value, or `None` for the forms that carry none.
    data: Option<u64>,
}

impl Channel {
    const fn new() -> Self {
        Self {
            bar: 0,
            basr: 0,
            bamr: 0,
            bbr: 0,
        }
    }

    /// True when the channel compares anything.
    const fn on(&self) -> bool {
        self.bbr & (BBR_OPERAND | BBR_FETCH) != 0 && self.bbr & (BBR_WRITE | BBR_READ) != 0
    }

    /// Operand size of the condition in bytes; 0 matches any and `None` none.
    const fn size(&self) -> Option<u32> {
        Some(match (self.bbr & 3) | (self.bbr >> 4) & 4 {
            0 => 0,
            1 => 1,
            2 => 2,
            3 => 4,
            4 => 8,
            _ => return None,
        })
    }

    fn address(&self, address: u32, bytes: u32, asid: u32) -> bool {
        let ignored = match (self.bamr & 3) | (self.bamr >> 1) & 4 {
            0 => 0,
            1 => 0x3FF,
            2 => 0xFFF,
            3 => u32::MAX,
            4 => 0xFFFF,
            5 => 0xF_FFFF,
            _ => return false,
        };
        let same_space = self.bamr & BASM != 0 || self.basr == asid & 0xFF;
        same_space
            && (address ^ self.bar) & !ignored & !(bytes - 1) == 0
            && self.size().is_some_and(|size| size == 0 || size == bytes)
    }

    fn fetch(&self, pc: u32, asid: u32) -> bool {
        let both = BBR_FETCH | BBR_READ;
        self.bbr & both == both && self.bar & 1 == 0 && self.address(pc, 2, asid)
    }

    fn access(&self, access: Access, asid: u32) -> bool {
        let both = BBR_OPERAND | if access.write { BBR_WRITE } else { BBR_READ };
        self.bbr & both == both && self.address(access.address, access.bytes, asid)
    }
}

/// The user break controller.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ubc {
    channels: [Channel; 2],
    bdrb: u32,
    bdmrb: u32,
    brcr: u32,
    /// 1 after channel A matched in a sequence.
    armed: u32,
    /// Matches of the step under way.
    hits: u32,
}
pod_struct!(Ubc {
    1 => channels: [Channel; 2],
    2 => bdrb: u32,
    3 => bdmrb: u32,
    4 => brcr: u32,
    5 => armed: u32,
    6 => hits: u32,
});

impl Ubc {
    /// State after a power-on reset.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            channels: [Channel::new(); 2],
            bdrb: 0,
            bdmrb: 0,
            brcr: 0,
            armed: 0,
            hits: 0,
        }
    }

    /// Reads a register at its P4 address; `None` when there is none. The
    /// value is as wide as the register.
    #[must_use]
    pub const fn read(&self, address: u32) -> Option<u32> {
        Some(match address {
            BARA => self.channels[A].bar,
            BASRA => self.channels[A].basr,
            BAMRA => self.channels[A].bamr,
            BBRA => self.channels[A].bbr,
            BARB => self.channels[B].bar,
            BASRB => self.channels[B].basr,
            BAMRB => self.channels[B].bamr,
            BBRB => self.channels[B].bbr,
            BDRB => self.bdrb,
            BDMRB => self.bdmrb,
            BRCR => self.brcr,
            _ => return None,
        })
    }

    /// Writes a register at its P4 address. False when there is none.
    pub const fn write(&mut self, address: u32, value: u32) -> bool {
        match address {
            BARA => self.channels[A].bar = value,
            BASRA => self.channels[A].basr = value & 0xFF,
            BAMRA => self.channels[A].bamr = value & 0xF,
            BBRA => self.channels[A].bbr = value & BBR_WRITABLE,
            BARB => self.channels[B].bar = value,
            BASRB => self.channels[B].basr = value & 0xFF,
            BAMRB => self.channels[B].bamr = value & 0xF,
            BBRB => self.channels[B].bbr = value & BBR_WRITABLE,
            BDRB => self.bdrb = value,
            BDMRB => self.bdmrb = value,
            BRCR => {
                self.brcr = value & BRCR_WRITABLE;
                if value & SEQ == 0 {
                    self.armed = 0;
                }
            }
            _ => return false,
        }
        true
    }

    /// True when a channel compares anything.
    #[must_use]
    pub const fn on(&self) -> bool {
        self.channels[A].on() || self.channels[B].on()
    }

    /// True when UBC comparators are enabled or have pending match hits from a
    /// step in progress.
    #[must_use]
    pub(crate) const fn active(&self) -> bool {
        self.on() || self.hits != 0
    }

    /// Non-mutating check of whether a break-before will trigger at `pc` under
    /// `asid` (assuming `!cpu.mid_step() && !cpu.asleep() && SR.BL == 0`).
    #[must_use]
    pub(crate) fn would_break_before(&self, pc: u32, asid: u32) -> bool {
        let a = self.brcr & PCB[A] == 0 && self.channels[A].fetch(pc, asid);
        let b = self.brcr & PCB[B] == 0 && self.channels[B].fetch(pc, asid);
        if self.brcr & SEQ == 0 {
            a || b
        } else {
            b && self.armed != 0
        }
    }

    /// Non-mutating check of whether a break-before will trigger on the delay
    /// slot at `slot_pc` of a delayed branch at `branch_pc` under `asid`,
    /// accounting for `SEQ` mode where channel A matching `branch_pc` arms
    /// channel B before the slot fetch.
    #[must_use]
    pub(crate) fn would_break_before_slot(
        &self,
        branch_pc: u32,
        slot_pc: u32,
        asid: u32,
        mid_step: bool,
    ) -> bool {
        if self.brcr & SEQ == 0 {
            return self.would_break_before(slot_pc, asid);
        }
        let branch_arms_a =
            !mid_step && self.brcr & PCB[A] == 0 && self.channels[A].fetch(branch_pc, asid);
        let armed_after_branch = self.armed != 0 || branch_arms_a;
        let b = self.brcr & PCB[B] == 0 && self.channels[B].fetch(slot_pc, asid);
        b && armed_after_branch
    }

    /// Non-mutating check of whether an after-step break (fetch with `PCB = 1`,
    /// data access break, pending mid-step hits, or delay-slot break) may
    /// trigger during a step starting at `pc` under `asid`.
    #[must_use]
    pub(crate) fn may_break_after(&self, pc: u32, asid: u32, touches_data_or_slot: bool) -> bool {
        if self.hits != 0 {
            return true;
        }
        for n in [A, B] {
            if self.brcr & PCB[n] != 0 && self.channels[n].fetch(pc, asid) {
                return true;
            }
            if touches_data_or_slot && self.channels[n].on() {
                return true;
            }
        }
        false
    }

    /// [`Cpu::step`] with the break conditions. `asid` is PTEH.ASID.
    pub fn step<M: Bus + ?Sized>(&mut self, cpu: &mut Cpu, bus: &mut M, asid: u32) -> Event {
        if !self.on() && self.hits == 0 {
            return cpu.step(bus);
        }
        loop {
            if let Some(event) = self.part(cpu, bus, asid) {
                return event;
            }
        }
    }

    /// [`Cpu::part`] with the break conditions. `asid` is PTEH.ASID.
    pub fn part<M: Bus + ?Sized>(
        &mut self,
        cpu: &mut Cpu,
        bus: &mut M,
        asid: u32,
    ) -> Option<Event> {
        if cpu.asleep() || (!self.on() && self.hits == 0) {
            return cpu.part(bus);
        }
        let before = *cpu;
        // The first access of a pending step was its branch.
        let branch = cpu.pending().first().copied();
        if branch.is_none() && self.before(cpu.regs.pc, asid) && !blocked(cpu) {
            return Some(self.raise(cpu, Exception::UserBreakBefore));
        }
        let mut watch = Watch {
            ubc: self,
            bus,
            asid,
            in_slot: branch.is_some(),
            slot: None,
        };
        let event = cpu.part(&mut watch);
        let slot = watch.slot;
        #[allow(clippy::cast_possible_truncation)] // A fetched word.
        let returns = branch.is_some_and(|word| decode(word as u16) == Op::Rte);
        let due = slot.is_some_and(|pc| !returns && self.before(pc, asid));
        if due && !blocked(&before) {
            *cpu = before;
            return Some(self.raise(cpu, Exception::UserBreakBefore));
        }
        event.map(|event| self.after(cpu, event, blocked(&before), asid))
    }

    /// Notes a break before the instruction at `pc`. True when one is due.
    fn before(&mut self, pc: u32, asid: u32) -> bool {
        let [a, b] = [A, B].map(|n| self.brcr & PCB[n] == 0 && self.channels[n].fetch(pc, asid));
        self.note(a, b)
    }

    /// Sets the flags of matching channels and moves the sequence. True when
    /// a match is due as a break.
    const fn note(&mut self, a: bool, b: bool) -> bool {
        if self.brcr & SEQ == 0 {
            self.brcr |= (if a { CMF[A] } else { 0 }) | if b { CMF[B] } else { 0 };
            return a || b;
        }
        if b && self.armed != 0 {
            self.brcr |= CMF[B];
            self.armed = 0;
            return true;
        }
        if a {
            self.armed = 1;
        }
        false
    }

    /// Settles the matches of a step that ended with `event`.
    fn after(&mut self, cpu: &mut Cpu, event: Event, blocked_before: bool, asid: u32) -> Event {
        let hits = core::mem::take(&mut self.hits);
        let trapped = match event {
            Event::Exception(exception) if exception.completion() => true,
            Event::Executed | Event::ExecutedPair | Event::Slept => false,
            _ => return event,
        };
        let hit = |n: usize, kind: u32| hits & ((1_u32 << n) << kind) != 0;
        let [a, b] = [A, B].map(|n| hit(n, FETCHED) || hit(n, ACCESSED));
        // In a sequence the step may arm channel B with its own channel A
        // match; `Watch` has kept only the matches of B that came later.
        let sequence = self.brcr & SEQ != 0;
        let due = if sequence && b {
            self.armed = 1;
            self.note(false, true)
        } else {
            self.note(a, b)
        };
        if !due || trapped || matches!(event, Event::Slept) || blocked(cpu) {
            return event;
        }
        let counts =
            |n| !(sequence && n == A) && (hit(n, ACCESSED) || (hit(n, FETCHED) && !blocked_before));
        if counts(A) || counts(B) {
            if !sequence {
                // One break stands for both, with both flags.
                self.before(cpu.regs.pc, asid);
            }
            self.raise(cpu, Exception::UserBreakAfter)
        } else {
            event
        }
    }

    fn raise(&mut self, cpu: &mut Cpu, kind: Exception) -> Event {
        self.hits = 0;
        let debug = self.brcr & UBDE != 0;
        let vector = debug.then_some(cpu.regs.dbr);
        cpu.user_break(kind, vector)
    }

    /// Keeps a match of the running step.
    const fn hit(&mut self, n: usize, kind: u32) {
        let a: u32 = (1 << FETCHED) | (1 << ACCESSED);
        if n == B && self.brcr & SEQ != 0 && self.armed == 0 && self.hits & a == 0 {
            return;
        }
        self.hits |= (1_u32 << n) << kind;
    }

    /// The data condition of channel B.
    #[allow(clippy::cast_possible_truncation)] // Halves of the value.
    const fn data(&self, access: Access) -> bool {
        if self.brcr & DBEB == 0 {
            return true;
        }
        let Some(data) = access.data else {
            return false;
        };
        match access.bytes {
            1 => self.half((data as u32 & 0xFF) * 0x0101, 0xFFFF),
            2 => self.half(data as u32, 0xFFFF),
            4 => self.half(data as u32, u32::MAX),
            _ => self.half(data as u32, u32::MAX) || self.half((data >> 32) as u32, u32::MAX),
        }
    }

    const fn half(&self, data: u32, compared: u32) -> bool {
        (data ^ self.bdrb) & !self.bdmrb & compared == 0
    }
}

impl Default for Ubc {
    fn default() -> Self {
        Self::new()
    }
}

const fn blocked(cpu: &Cpu) -> bool {
    cpu.regs.sr & sr::BL != 0
}

/// The bus of the core with the comparators on it. An access that faults does
/// not match: its instruction runs again.
struct Watch<'a, M: Bus + ?Sized> {
    ubc: &'a mut Ubc,
    bus: &'a mut M,
    asid: u32,
    /// The step has fetched its delayed branch before.
    in_slot: bool,
    /// Address of the slot instruction when this part fetched it.
    slot: Option<u32>,
}

impl<M: Bus + ?Sized> Watch<'_, M> {
    fn note(&mut self, address: u32, bytes: u32, write: bool, data: Option<u64>) {
        let access = Access {
            address,
            bytes,
            write,
            data,
        };
        for n in [A, B] {
            if self.ubc.channels[n].access(access, self.asid) && (n == A || self.ubc.data(access)) {
                self.ubc.hit(n, ACCESSED);
            }
        }
    }

    fn read<T: Copy + Into<u64>>(
        &mut self,
        address: u32,
        bytes: u32,
        read: impl FnOnce(&mut M, u32) -> Result<T, Fault>,
    ) -> Result<T, Fault> {
        let value = read(self.bus, address)?;
        self.note(address, bytes, false, Some(value.into()));
        Ok(value)
    }

    fn write(
        &mut self,
        address: u32,
        bytes: u32,
        value: u64,
        write: impl FnOnce(&mut M) -> Result<(), Fault>,
    ) -> Result<(), Fault> {
        write(self.bus)?;
        self.note(address, bytes, true, Some(value));
        Ok(())
    }
}

impl<M: Bus + ?Sized> Bus for Watch<'_, M> {
    fn fetch(&mut self, address: u32) -> Result<u16, Fault> {
        if self.in_slot {
            // A break before the slot comes before the faults of its fetch.
            self.slot = Some(address);
        }
        let word = self.bus.fetch(address)?;
        for n in [A, B] {
            if self.ubc.brcr & PCB[n] != 0 && self.ubc.channels[n].fetch(address, self.asid) {
                self.ubc.hit(n, FETCHED);
            }
        }
        Ok(word)
    }
    fn read8(&mut self, address: u32) -> Result<u8, Fault> {
        self.read(address, 1, M::read8)
    }
    fn read16(&mut self, address: u32) -> Result<u16, Fault> {
        self.read(address, 2, M::read16)
    }
    fn read32(&mut self, address: u32) -> Result<u32, Fault> {
        self.read(address, 4, M::read32)
    }
    fn read64(&mut self, address: u32) -> Result<u64, Fault> {
        self.read(address, 8, M::read64)
    }
    fn write8(&mut self, address: u32, value: u8) -> Result<(), Fault> {
        self.write(address, 1, value.into(), |bus| bus.write8(address, value))
    }
    fn write16(&mut self, address: u32, value: u16) -> Result<(), Fault> {
        self.write(address, 2, value.into(), |bus| bus.write16(address, value))
    }
    fn write32(&mut self, address: u32, value: u32) -> Result<(), Fault> {
        self.write(address, 4, value.into(), |bus| bus.write32(address, value))
    }
    fn write64(&mut self, address: u32, value: u64) -> Result<(), Fault> {
        self.write(address, 8, value, |bus| bus.write64(address, value))
    }
    fn prefetch(&mut self, address: u32) -> Result<(), Fault> {
        self.bus.prefetch(address)?;
        self.note(address, 4, false, None);
        Ok(())
    }
    fn cache_block(&mut self, op: CacheOp, address: u32) -> Result<(), Fault> {
        self.bus.cache_block(op, address)?;
        self.note(address, 4, op == CacheOp::Invalidate, None);
        Ok(())
    }
    fn load_tlb(&mut self) {
        self.bus.load_tlb();
    }
    fn set_privileged(&mut self, privileged: bool) {
        self.bus.set_privileged(privileged);
    }
}
