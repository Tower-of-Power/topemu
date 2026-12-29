// SPDX-License-Identifier: MPL-2.0
//! SH7750 memory management unit: the two TLBs and their registers.
//!
//! # Overview
//!
//! **Official · \[2] chapter 3; high unless stated.** The unified TLB has 64
//! entries and translates data accesses. The instruction TLB has four and
//! translates fetches; the hardware fills it from the unified TLB. Pages have 1,
//! 4 or 64 KB or 1 MB. The program fills the unified TLB with LDTLB or through
//! the memory-mapped arrays. [`crate::chip`] decides which addresses come here.
//!
//! # Register map
//!
//! | Address | Bits | Meaning |
//! |---|---|---|
//! | PTEH (`FF000000`) | 31:10, 7:0 | VPN, ASID |
//! | PTEL (`FF000004`) | 28:10 | PPN |
//! | | 8, 7 and 4, 6:5 | V valid, SZ size, PR protection |
//! | | 3, 2, 1, 0 | C cacheable, D dirty, SH shared, WT write through |
//! | PTEA (`FF000034`) | 3, 2:0 | TC, SA, for PCMCIA areas |
//! | TTB (`FF000008`) | 31:0 | free for the program |
//! | MMUCR (`FF000010`) | 31:26 | LRUI: order of use of the instruction TLB |
//! | | 23:18, 15:10 | URB, URC: replace boundary and counter |
//! | | 9, 8, 2, 0 | SQMD, SV, TI, AT |
//! | `F2xxxxxx` | 9:8 entry | instruction TLB: VPN, V, ASID |
//! | `F30xxxxx`, `F38xxxxx` | 9:8 entry | its PTEL and PTEA fields |
//! | `F6xxxxxx` | 13:8 entry, 7 A | unified TLB: VPN, D, V, ASID |
//! | `F70xxxxx`, `F78xxxxx` | 13:8 entry | its PTEL and PTEA fields |
//!
//! # Behaviour and quirks
//!
//! 1. **Match.** An entry matches when V is set, the page numbers agree in the
//!    bits that the page size leaves, and the ASID is that of PTEH. The ASID does
//!    not count for a shared page, or in privileged mode with SV set.
//! 2. **Protection.** PR bit 1 lets user mode in, PR bit 0 allows writes. A
//!    permitted write to a page with D clear raises the initial page write
//!    exception. The instruction TLB keeps only the upper PR bit, no D and no WT.
//! 3. **Two matches** in a TLB raise its multiple hit exception, which resets the
//!    chip. A double match in the unified TLB counts as a data one, also when a
//!    fetch looked there.
//! 4. **Instruction miss.** The entry comes from the unified TLB into the place
//!    that LRUI names. Each fetch that uses an entry updates LRUI.
//! 5. **Replace counter.** Each search of the unified TLB adds one to URC. It
//!    goes back to zero when it reaches URB, with URB above zero, and after 63.
//!    LDTLB writes the entry URC names and does not count.
//! 6. **Associative write.** A write to the address array with bit 7 set changes
//!    D and V of the entry that matches, and V in the instruction TLB. With a
//!    match in both, the instruction TLB receives the whole entry. No match does
//!    nothing.
//! 7. **Faults.** PTEH takes the page number of the address ([`Mmu::fault`]) for
//!    every address error and TLB exception. For the multiple hits chapter 5 of
//!    \[2] says so and chapter 3 does not list it.
//! 8. **Resets** of both kinds clear MMUCR. Only a power-on reset clears the
//!    V bits. The other registers keep their value.
//! 9. **TI** reads zero; writing one clears every V bit.
//!
//! # Known unknowns
//!
//! - U-5210 — which accesses move URC, and what an LRUI value does that the
//!   manual prohibits.
//! - Unused bits of the arrays read zero here; the manual calls them undefined.
//! - SA and TC are kept but do nothing: the console has no PCMCIA area.
//!
//! # References
//!
//! See the crate root header: \[2] chapters 3 and 5.
use top_state::pod_struct;

use crate::exception::Exception;
use crate::peripherals::ccn::{
    MMUCR, MMUCR_AT, MMUCR_LRUI_SHIFT, MMUCR_SQMD, MMUCR_SV, MMUCR_TI, MMUCR_URB_SHIFT,
    MMUCR_URC_SHIFT, PTEA, PTEH, PTEH_ASID, PTEH_VPN, PTEL, PTEL_C, PTEL_D, PTEL_PPN, PTEL_PR,
    PTEL_SH, PTEL_SZ, PTEL_V, PTEL_WT, TTB,
};

/// Entries of the unified TLB.
pub const UNIFIED: usize = 64;
/// Entries of the instruction TLB.
pub const INSTRUCTION: usize = 4;

const PTEL_WRITABLE: u32 =
    PTEL_PPN | PTEL_V | PTEL_SZ | PTEL_PR | PTEL_C | PTEL_D | PTEL_SH | PTEL_WT;
const PTEA_WRITABLE: u32 = 0xF;
/// The upper PR bit: user mode may use the page.
const PR_USER: u32 = 1 << 6;
/// The lower PR bit: the page may be written.
const PR_WRITE: u32 = 1 << 5;
/// What the instruction TLB keeps of PTEL.
const INSTRUCTION_PTEL: u32 = PTEL_WRITABLE & !(PR_WRITE | PTEL_D | PTEL_WT);

const COUNTER: u32 = 0x3F;
const MMUCR_WRITABLE: u32 = (COUNTER << MMUCR_LRUI_SHIFT)
    | (COUNTER << MMUCR_URB_SHIFT)
    | (COUNTER << MMUCR_URC_SHIFT)
    | MMUCR_SQMD
    | MMUCR_SV
    | MMUCR_AT;

/// D and V in the address array of the unified TLB.
const ARRAY_D: u32 = 1 << 9;
const ARRAY_V: u32 = 1 << 8;
/// The association bit in an address of that array.
const ASSOCIATIVE: u32 = 1 << 7;
/// Address bit that selects the PTEA fields in a data array.
const SECOND: u32 = 1 << 23;

const TAGS_I: u32 = 0xF2;
const DATA_I: u32 = 0xF3;
const TAGS_U: u32 = 0xF6;
const DATA_U: u32 = 0xF7;

/// For each entry of the instruction TLB, the LRUI bits its use sets and
/// clears.
const USED: [(u32, u32); INSTRUCTION] = [
    (0, 0b11_1000),
    (0b10_0000, 0b00_0110),
    (0b01_0100, 0b00_0001),
    (0b00_1011, 0),
];
/// For each entry, the LRUI bits that decide on it and the value that names it
/// as the next to replace.
const OLDEST: [(u32, u32); INSTRUCTION] = [
    (0b11_1000, 0b11_1000),
    (0b10_0110, 0b00_0110),
    (0b01_0101, 0b00_0001),
    (0b00_1011, 0),
];

/// One entry of a TLB, in the layout of the registers that fill it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Entry {
    /// VPN and ASID as in PTEH.
    pub pteh: u32,
    /// As in PTEL, with the V bit.
    pub ptel: u32,
    /// As in PTEA.
    pub ptea: u32,
}
pod_struct!(Entry {
    1 => pteh: u32,
    2 => ptel: u32,
    3 => ptea: u32,
});

impl Entry {
    const EMPTY: Self = Self {
        pteh: 0,
        ptel: 0,
        ptea: 0,
    };

    /// Address bits inside the page.
    #[must_use]
    pub const fn offset_mask(self) -> u32 {
        match (self.ptel & (1 << 7) != 0, self.ptel & (1 << 4) != 0) {
            (false, false) => 0x3FF,
            (false, true) => 0xFFF,
            (true, false) => 0xFFFF,
            (true, true) => 0xF_FFFF,
        }
    }

    /// The external address, in 29 bits.
    const fn translate(self, address: u32) -> u32 {
        let offset = self.offset_mask();
        (self.ptel & PTEL_PPN & !offset) | (address & offset)
    }

    /// Quirk 1. `any_space`: the ASID does not count.
    const fn matches(self, address: u32, asid: u32, any_space: bool) -> bool {
        self.ptel & PTEL_V != 0
            && (self.pteh ^ address) & PTEH_VPN & !self.offset_mask() == 0
            && (any_space || self.ptel & PTEL_SH != 0 || self.pteh & PTEH_ASID == asid)
    }

    const fn tag(self) -> u32 {
        self.pteh | (self.ptel & PTEL_V)
    }

    const fn set_flag(&mut self, flag: u32, on: bool) {
        if on {
            self.ptel |= flag;
        } else {
            self.ptel &= !flag;
        }
    }

    const fn for_instructions(self) -> Self {
        Self {
            ptel: self.ptel & INSTRUCTION_PTEL,
            ..self
        }
    }
}

/// Kind of a data access.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Access {
    Read,
    Write,
}

impl Access {
    const fn pick(self, read: Exception, write: Exception) -> Exception {
        match self {
            Self::Read => read,
            Self::Write => write,
        }
    }
}

/// How many entries matched.
enum Found {
    None,
    One(usize),
    Several,
}

fn find(entries: &[Entry], address: u32, asid: u32, any_space: bool) -> Found {
    let mut matches = entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.matches(address, asid, any_space))
        .map(|(index, _)| index);
    match (matches.next(), matches.next()) {
        (None, _) => Found::None,
        (Some(index), None) => Found::One(index),
        (Some(_), Some(_)) => Found::Several,
    }
}

/// The memory management unit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Mmu {
    pteh: u32,
    ptel: u32,
    ptea: u32,
    ttb: u32,
    mmucr: u32,
    unified: [Entry; UNIFIED],
    instruction: [Entry; INSTRUCTION],
}
pod_struct!(Mmu {
    1 => pteh: u32,
    2 => ptel: u32,
    3 => ptea: u32,
    4 => ttb: u32,
    5 => mmucr: u32,
    6 => unified: [Entry; UNIFIED],
    7 => instruction: [Entry; INSTRUCTION],
});

impl Mmu {
    /// State after a power-on reset. All but MMUCR and the V bits is undefined
    /// then; zero is a deterministic choice.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            pteh: 0,
            ptel: 0,
            ptea: 0,
            ttb: 0,
            mmucr: 0,
            unified: [Entry::EMPTY; UNIFIED],
            instruction: [Entry::EMPTY; INSTRUCTION],
        }
    }

    /// A power-on reset.
    pub fn reset(&mut self) {
        self.manual_reset();
        self.invalidate();
    }

    /// A manual reset.
    pub const fn manual_reset(&mut self) {
        self.mmucr = 0;
    }

    fn invalidate(&mut self) {
        for entry in self.unified.iter_mut().chain(&mut self.instruction) {
            entry.ptel &= !PTEL_V;
        }
    }

    /// True when addresses are translated.
    #[must_use]
    pub const fn on(&self) -> bool {
        self.mmucr & MMUCR_AT != 0
    }

    /// True when only privileged mode may use the store queues.
    #[must_use]
    pub const fn queues_privileged(&self) -> bool {
        self.mmucr & MMUCR_SQMD != 0
    }

    /// The address space of the running program.
    #[must_use]
    pub const fn asid(&self) -> u32 {
        self.pteh & PTEH_ASID
    }

    /// Raw `PTEH` control register.
    #[must_use]
    pub const fn pteh(&self) -> u32 {
        self.pteh
    }

    /// Raw `PTEL` control register.
    #[must_use]
    pub const fn ptel(&self) -> u32 {
        self.ptel
    }

    /// Raw `PTEA` control register.
    #[must_use]
    pub const fn ptea(&self) -> u32 {
        self.ptea
    }

    /// Raw `TTB` control register.
    #[must_use]
    pub const fn ttb(&self) -> u32 {
        self.ttb
    }

    /// Raw `MMUCR` control register.
    #[must_use]
    pub const fn mmucr(&self) -> u32 {
        self.mmucr
    }

    /// All 64 unified TLB entries, in array index order.
    #[must_use]
    pub const fn unified(&self) -> &[Entry; UNIFIED] {
        &self.unified
    }

    /// All 4 instruction TLB entries, in array index order.
    #[must_use]
    pub const fn instruction(&self) -> &[Entry; INSTRUCTION] {
        &self.instruction
    }

    /// Notes the address of an address error or TLB exception in PTEH.
    pub const fn fault(&mut self, address: u32) {
        self.pteh = (address & PTEH_VPN) | self.asid();
    }

    const fn any_space(&self, user: bool) -> bool {
        self.mmucr & MMUCR_SV != 0 && !user
    }

    /// Searches the unified TLB for an access (quirk 5).
    fn search(&mut self, address: u32, user: bool) -> Found {
        let urc = ((self.mmucr >> MMUCR_URC_SHIFT) + 1) & COUNTER;
        let urb = (self.mmucr >> MMUCR_URB_SHIFT) & COUNTER;
        let urc = if urb != 0 && urc == urb { 0 } else { urc };
        self.mmucr = (self.mmucr & !(COUNTER << MMUCR_URC_SHIFT)) | (urc << MMUCR_URC_SHIFT);
        find(&self.unified, address, self.asid(), self.any_space(user))
    }

    /// The external address of a data access.
    ///
    /// # Errors
    ///
    /// The exception that the access raises.
    pub fn data(&mut self, address: u32, access: Access, user: bool) -> Result<u32, Exception> {
        let entry = match self.search(address, user) {
            Found::One(index) => self.unified[index],
            Found::None => {
                return Err(access.pick(Exception::DataTlbMissRead, Exception::DataTlbMissWrite));
            }
            Found::Several => return Err(Exception::DataTlbMultipleHit),
        };
        let write = access == Access::Write;
        if (user && entry.ptel & PR_USER == 0) || (write && entry.ptel & PR_WRITE == 0) {
            return Err(access.pick(
                Exception::DataTlbProtectionRead,
                Exception::DataTlbProtectionWrite,
            ));
        }
        if write && entry.ptel & PTEL_D == 0 {
            return Err(Exception::InitialPageWrite);
        }
        Ok(entry.translate(address))
    }

    /// The external address of an instruction fetch.
    ///
    /// # Errors
    ///
    /// The exception that the fetch raises.
    pub fn fetch(&mut self, address: u32, user: bool) -> Result<u32, Exception> {
        let (asid, any_space) = (self.asid(), self.any_space(user));
        let index = match find(&self.instruction, address, asid, any_space) {
            Found::One(index) => index,
            Found::Several => return Err(Exception::InstructionTlbMultipleHit),
            Found::None => match self.search(address, user) {
                Found::One(from) => {
                    let to = self.oldest();
                    self.instruction[to] = self.unified[from].for_instructions();
                    to
                }
                Found::None => return Err(Exception::InstructionTlbMiss),
                Found::Several => return Err(Exception::DataTlbMultipleHit),
            },
        };
        let (set, clear) = USED[index];
        self.mmucr &= !(clear << MMUCR_LRUI_SHIFT);
        self.mmucr |= set << MMUCR_LRUI_SHIFT;
        let entry = self.instruction[index];
        if user && entry.ptel & PR_USER == 0 {
            return Err(Exception::InstructionTlbProtection);
        }
        Ok(entry.translate(address))
    }

    /// Passive data address translation without incrementing `URC`.
    ///
    /// # Errors
    ///
    /// The exception that the data access would raise.
    pub fn peek_data(&self, address: u32, access: Access, user: bool) -> Result<u32, Exception> {
        let entry = match find(&self.unified, address, self.asid(), self.any_space(user)) {
            Found::One(index) => self.unified[index],
            Found::None => {
                return Err(access.pick(Exception::DataTlbMissRead, Exception::DataTlbMissWrite));
            }
            Found::Several => return Err(Exception::DataTlbMultipleHit),
        };
        let write = access == Access::Write;
        if (user && entry.ptel & PR_USER == 0) || (write && entry.ptel & PR_WRITE == 0) {
            return Err(access.pick(
                Exception::DataTlbProtectionRead,
                Exception::DataTlbProtectionWrite,
            ));
        }
        if write && entry.ptel & PTEL_D == 0 {
            return Err(Exception::InitialPageWrite);
        }
        Ok(entry.translate(address))
    }

    /// Returns `true` when `address` already hits in the ITLB without faulting
    /// and is already the most-recently-used entry, so repeated fetches leave
    /// `ITLB`, `URC`, and `LRUI` unchanged.
    #[must_use]
    pub fn is_itlb_mru_hit(&self, address: u32, user: bool) -> bool {
        let (asid, any_space) = (self.asid(), self.any_space(user));
        let Found::One(index) = find(&self.instruction, address, asid, any_space) else {
            return false;
        };
        let entry = self.instruction[index];
        if user && entry.ptel & PR_USER == 0 {
            return false;
        }
        let (set, clear) = USED[index];
        let lrui = (self.mmucr >> MMUCR_LRUI_SHIFT) & COUNTER;
        (lrui & clear == 0) && (lrui & set == set)
    }

    /// Returns `true` if a privileged associative UTLB write with `value`
    /// would match multiple UTLB entries and raise
    /// [`Exception::DataTlbMultipleHit`].
    #[must_use]
    pub fn peek_associative_write_multihit(&self, value: u32) -> bool {
        matches!(
            find(&self.unified, value, self.asid(), self.any_space(false)),
            Found::Several
        )
    }

    /// Passive instruction address translation without filling `ITLB` or
    /// modifying `LRUI` or `URC`.
    ///
    /// # Errors
    ///
    /// The exception that the fetch would raise.
    pub fn peek_fetch(&self, address: u32, user: bool) -> Result<u32, Exception> {
        let (asid, any_space) = (self.asid(), self.any_space(user));
        let entry = match find(&self.instruction, address, asid, any_space) {
            Found::One(index) => self.instruction[index],
            Found::Several => return Err(Exception::InstructionTlbMultipleHit),
            Found::None => match find(&self.unified, address, asid, any_space) {
                Found::One(index) => self.unified[index].for_instructions(),
                Found::None => return Err(Exception::InstructionTlbMiss),
                Found::Several => return Err(Exception::DataTlbMultipleHit),
            },
        };
        if user && entry.ptel & PR_USER == 0 {
            return Err(Exception::InstructionTlbProtection);
        }
        Ok(entry.translate(address))
    }

    /// The instruction TLB entry to replace; entry 0 for a prohibited LRUI.
    fn oldest(&self) -> usize {
        let order = self.mmucr >> MMUCR_LRUI_SHIFT;
        OLDEST
            .iter()
            .position(|&(mask, value)| order & mask == value)
            .unwrap_or(0)
    }

    /// LDTLB.
    pub const fn load(&mut self) {
        let index = (self.mmucr >> MMUCR_URC_SHIFT) & COUNTER;
        self.unified[index as usize] = Entry {
            pteh: self.pteh,
            ptel: self.ptel,
            ptea: self.ptea,
        };
    }

    /// Reads a register or a longword of an array at its P4 address; `None`
    /// when the address is neither.
    #[must_use]
    pub const fn read(&self, address: u32) -> Option<u32> {
        Some(match address {
            PTEH => self.pteh,
            PTEL => self.ptel,
            PTEA => self.ptea,
            TTB => self.ttb,
            MMUCR => self.mmucr,
            _ => {
                let (instruction, unified) = (
                    self.instruction[instruction_index(address)],
                    self.unified[unified_index(address)],
                );
                match address >> 24 {
                    TAGS_I => instruction.tag(),
                    DATA_I if address & SECOND != 0 => instruction.ptea,
                    DATA_I => instruction.ptel,
                    TAGS_U if unified.ptel & PTEL_D != 0 => unified.tag() | ARRAY_D,
                    TAGS_U => unified.tag(),
                    DATA_U if address & SECOND != 0 => unified.ptea,
                    DATA_U => unified.ptel,
                    _ => return None,
                }
            }
        })
    }

    /// Writes a register or a longword of an array at its P4 address. False
    /// when the address is neither.
    ///
    /// # Errors
    ///
    /// An associative write can match several entries.
    pub fn write(&mut self, address: u32, value: u32) -> Result<bool, Exception> {
        match address {
            PTEH => self.pteh = value & (PTEH_VPN | PTEH_ASID),
            PTEL => self.ptel = value & PTEL_WRITABLE,
            PTEA => self.ptea = value & PTEA_WRITABLE,
            TTB => self.ttb = value,
            MMUCR => {
                self.mmucr = value & MMUCR_WRITABLE;
                if value & MMUCR_TI != 0 {
                    self.invalidate();
                }
            }
            _ => return self.write_array(address, value),
        }
        Ok(true)
    }

    fn write_array(&mut self, address: u32, value: u32) -> Result<bool, Exception> {
        let instruction = &mut self.instruction[instruction_index(address)];
        let unified = &mut self.unified[unified_index(address)];
        let tag = value & (PTEH_VPN | PTEH_ASID);
        match address >> 24 {
            TAGS_I => {
                instruction.pteh = tag;
                instruction.set_flag(PTEL_V, value & ARRAY_V != 0);
            }
            DATA_I if address & SECOND != 0 => instruction.ptea = value & PTEA_WRITABLE,
            DATA_I => instruction.ptel = value & INSTRUCTION_PTEL,
            TAGS_U if address & ASSOCIATIVE != 0 => self.write_match(value)?,
            TAGS_U => {
                unified.pteh = tag;
                unified.set_flag(PTEL_V, value & ARRAY_V != 0);
                unified.set_flag(PTEL_D, value & ARRAY_D != 0);
            }
            DATA_U if address & SECOND != 0 => unified.ptea = value & PTEA_WRITABLE,
            DATA_U => unified.ptel = value & PTEL_WRITABLE,
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Quirk 6. Only privileged mode reaches the arrays.
    fn write_match(&mut self, value: u32) -> Result<(), Exception> {
        let (asid, any_space) = (self.asid(), self.any_space(false));
        let source = match find(&self.unified, value, asid, any_space) {
            Found::One(index) => {
                let entry = &mut self.unified[index];
                entry.set_flag(PTEL_V, value & ARRAY_V != 0);
                entry.set_flag(PTEL_D, value & ARRAY_D != 0);
                Some(entry.for_instructions())
            }
            Found::None => None,
            Found::Several => return Err(Exception::DataTlbMultipleHit),
        };
        for entry in &mut self.instruction {
            if entry.matches(value, asid, any_space) {
                *entry = source.unwrap_or(*entry);
                entry.set_flag(PTEL_V, value & ARRAY_V != 0);
            }
        }
        Ok(())
    }
}

impl Default for Mmu {
    fn default() -> Self {
        Self::new()
    }
}

const fn instruction_index(address: u32) -> usize {
    (address >> 8) as usize % INSTRUCTION
}

const fn unified_index(address: u32) -> usize {
    (address >> 8) as usize % UNIFIED
}
