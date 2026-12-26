// SPDX-License-Identifier: MPL-2.0
//! Programming model: registers, status register, control registers and
//! the instruction cache.
//!
//! (Official \[1] sections 1.4, 2 and 4; control-register codes \[2],
//! `MOVEC`.)

use top_state::pod_struct;

/// Trace on any instruction (`T1`).
pub const SR_T1: u16 = 0x8000;
/// Trace on change of flow (`T0`).
pub const SR_T0: u16 = 0x4000;
/// Supervisor state.
pub const SR_S: u16 = 0x2000;
/// Master state: selects `MSP` over `ISP` while supervisor.
pub const SR_M: u16 = 0x1000;
/// Interrupt priority mask, bits 10 to 8.
pub const SR_I: u16 = 0x0700;
/// The implemented bits of the status register; the rest read as zero.
pub const SR_MASK: u16 = 0xF71F;

/// Extend.
pub const CCR_X: u16 = 0x10;
/// Negative.
pub const CCR_N: u16 = 0x08;
/// Zero.
pub const CCR_Z: u16 = 0x04;
/// Overflow.
pub const CCR_V: u16 = 0x02;
/// Carry.
pub const CCR_C: u16 = 0x01;

/// Cache enable.
pub const CACR_E: u8 = 0x01;
/// Cache freeze: hits still serve, misses do not replace entries.
pub const CACR_F: u8 = 0x02;
/// Clear the entry selected by `CAAR`. Write-only: reads as zero.
pub const CACR_CE: u8 = 0x04;
/// Clear the whole cache. Write-only: reads as zero.
pub const CACR_C: u8 = 0x08;

/// A register reachable through `MOVEC`, with its 12-bit code.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ControlRegister {
    /// `$000`: source function code, 3 bits.
    Sfc,
    /// `$001`: destination function code, 3 bits.
    Dfc,
    /// `$002`: cache control.
    Cacr,
    /// `$800`: user stack pointer.
    Usp,
    /// `$801`: vector base.
    Vbr,
    /// `$802`: cache address.
    Caar,
    /// `$803`: master stack pointer.
    Msp,
    /// `$804`: interrupt stack pointer.
    Isp,
}

impl ControlRegister {
    /// The register for a `MOVEC` code, or `None` for a code the 68020
    /// does not implement (the instruction then takes the illegal
    /// instruction exception).
    #[must_use]
    pub const fn from_code(code: u16) -> Option<Self> {
        match code & 0x0FFF {
            0x000 => Some(Self::Sfc),
            0x001 => Some(Self::Dfc),
            0x002 => Some(Self::Cacr),
            0x800 => Some(Self::Usp),
            0x801 => Some(Self::Vbr),
            0x802 => Some(Self::Caar),
            0x803 => Some(Self::Msp),
            0x804 => Some(Self::Isp),
            _ => None,
        }
    }
}

/// Which of the three stack pointers `A7` is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Stack {
    /// `USP`: user state.
    User,
    /// `ISP`: supervisor state with `M` clear.
    Interrupt,
    /// `MSP`: supervisor state with `M` set.
    Master,
}

impl Stack {
    /// The stack a status-register value selects.
    #[must_use]
    pub const fn selected(sr: u16) -> Self {
        if sr & SR_S == 0 {
            Self::User
        } else if sr & SR_M == 0 {
            Self::Interrupt
        } else {
            Self::Master
        }
    }
}

/// The programmer-visible registers.
///
/// `a[7]` is the active stack pointer. The field of the active stack
/// among `usp`, `isp` and `msp` is stale while that stack is active;
/// [`Registers::set_sr`] keeps the three in step.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Registers {
    /// `D0..D7`.
    pub d: [u32; 8],
    /// `A0..A7`.
    pub a: [u32; 8],
    /// Program counter. All 32 bits are kept; the EC part drives only
    /// `A23..A0`.
    pub pc: u32,
    /// Status register, already masked with [`SR_MASK`].
    pub sr: u16,
    /// User stack pointer while it is not active.
    pub usp: u32,
    /// Interrupt stack pointer while it is not active.
    pub isp: u32,
    /// Master stack pointer while it is not active.
    pub msp: u32,
    /// Vector base register.
    pub vbr: u32,
    /// Source function code, 3 bits.
    pub sfc: u8,
    /// Destination function code, 3 bits.
    pub dfc: u8,
    /// The two stored cache-control bits, [`CACR_E`] and [`CACR_F`].
    pub cacr: u8,
    /// Cache address register.
    pub caar: u32,
    /// Stopped by `STOP` until an interrupt or reset.
    pub stopped: bool,
}

pod_struct!(Registers {
    1 => d: [u32; 8],
    2 => a: [u32; 8],
    3 => pc: u32,
    4 => sr: u16,
    5 => usp: u32,
    6 => isp: u32,
    7 => msp: u32,
    8 => vbr: u32,
    9 => sfc: u8 => 0..8,
    10 => dfc: u8 => 0..8,
    11 => cacr: u8 => 0..4,
    12 => caar: u32,
    13 => stopped: bool,
});

impl Registers {
    /// Read the data or address register named by an extension word.
    pub(crate) fn read_general(&self, reg: crate::second::GeneralRegister) -> u32 {
        let idx = usize::from(reg.number & 7);
        if reg.address {
            self.a[idx]
        } else {
            self.d[idx]
        }
    }

    /// Write a full data or address register.
    pub(crate) fn write_general(&mut self, reg: crate::second::GeneralRegister, value: u32) {
        let idx = usize::from(reg.number & 7);
        if reg.address {
            self.a[idx] = value;
        } else {
            self.d[idx] = value;
        }
    }

    /// The state reset establishes before the two vector reads: trace
    /// off, supervisor, interrupt stack, mask 7, vector base zero, cache
    /// disabled. Data and address registers are not affected by reset;
    /// zero stands in for the cold values. (Official \[1] section 6.)
    #[must_use]
    pub const fn reset() -> Self {
        Self {
            d: [0; 8],
            a: [0; 8],
            pc: 0,
            sr: SR_S | SR_I,
            usp: 0,
            isp: 0,
            msp: 0,
            vbr: 0,
            sfc: 0,
            dfc: 0,
            cacr: 0,
            caar: 0,
            stopped: false,
        }
    }

    /// Writes the whole status register and switches `A7` when the write
    /// selects another stack.
    pub fn set_sr(&mut self, value: u16) {
        let value = value & SR_MASK;
        let old = Stack::selected(self.sr);
        let new = Stack::selected(value);
        if old != new {
            let active = self.a[7];
            *self.inactive(old) = active;
            let next = *self.inactive(new);
            self.a[7] = next;
        }
        self.sr = value;
    }

    /// Writes the condition codes only.
    pub fn set_ccr(&mut self, value: u16) {
        self.sr = (self.sr & 0xFF00) | (value & 0x001F);
    }

    /// True in supervisor state.
    #[must_use]
    pub const fn supervisor(&self) -> bool {
        self.sr & SR_S != 0
    }

    /// The interrupt priority mask, 0 to 7.
    #[must_use]
    pub const fn interrupt_mask(&self) -> u16 {
        (self.sr & SR_I) >> 8
    }

    fn inactive(&mut self, stack: Stack) -> &mut u32 {
        match stack {
            Stack::User => &mut self.usp,
            Stack::Interrupt => &mut self.isp,
            Stack::Master => &mut self.msp,
        }
    }
}

/// Number of entries of the instruction cache.
pub const CACHE_ENTRIES: usize = 64;

/// The on-chip instruction cache: 64 direct-mapped long-word entries.
///
/// An entry is selected by address bits 7 to 2. Its tag holds address
/// bits 31 to 8 and the supervisor function-code bit, so user and
/// supervisor code never share an entry. Only instruction-stream reads
/// use the cache; a data write to cached memory does not update it.
/// (Official \[1] section 4.)
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Cache {
    /// Tag of each entry: address bits 31 to 8 in bits 23 to 0 and the
    /// supervisor bit in bit 24.
    pub tag: [u32; CACHE_ENTRIES],
    /// The cached long word of each entry.
    pub data: [u32; CACHE_ENTRIES],
    /// Valid bit of each entry, entry 0 in bit 0.
    pub valid: u64,
}

pod_struct!(Cache {
    1 => tag: [u32; CACHE_ENTRIES],
    2 => data: [u32; CACHE_ENTRIES],
    3 => valid: u64,
});

impl Cache {
    /// An empty cache at power-on.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            tag: [0; CACHE_ENTRIES],
            data: [0; CACHE_ENTRIES],
            valid: 0,
        }
    }

    /// The entry an address selects.
    #[must_use]
    pub fn index(address: u32) -> usize {
        let [.., low] = address.to_be_bytes();
        usize::from(low >> 2)
    }

    /// The tag an address and privilege level produce.
    #[must_use]
    pub const fn tag_of(address: u32, supervisor: bool) -> u32 {
        (address >> 8) | if supervisor { 1 << 24 } else { 0 }
    }

    /// The cached long word for an instruction-stream address, if present.
    #[must_use]
    pub fn lookup(&self, address: u32, supervisor: bool) -> Option<u32> {
        let index = Self::index(address);
        let valid = (self.valid >> index) & 1 == 1;
        if valid && self.tag[index] == Self::tag_of(address, supervisor) {
            Some(self.data[index])
        } else {
            None
        }
    }

    /// Stores a long word fetched from the bus. The caller checks the
    /// enable and freeze bits.
    pub fn fill(&mut self, address: u32, supervisor: bool, data: u32) {
        let index = Self::index(address);
        self.tag[index] = Self::tag_of(address, supervisor);
        self.data[index] = data;
        self.valid |= 1 << index;
    }

    /// Reset and [`CACR_C`] invalidate every entry (UM §§4.2–4.3.1).
    pub fn clear(&mut self) {
        self.valid = 0;
    }

    /// Invalidates the entry `CAAR` selects ([`CACR_CE`]).
    pub fn clear_entry(&mut self, caar: u32) {
        self.valid &= !(1 << Self::index(caar));
    }
}
