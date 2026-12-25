// SPDX-License-Identifier: MPL-2.0
//! CP15, the system control coprocessor of the ARM920T (crate header, "Register map").

use top_state::Pod;

/// A decoded MRC or MCR instruction (crate header, quirk 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CoprocAccess {
    /// `true` for MRC (coprocessor to ARM register), `false` for MCR.
    pub read: bool,
    /// Coprocessor number, bits 11:8.
    pub coprocessor: u32,
    /// Operation 1, bits 23:21.
    pub opcode1: u32,
    /// Coprocessor register `CRn`, bits 19:16.
    pub crn: u32,
    /// ARM register Rd, bits 15:12.
    pub rd: u32,
    /// Operation 2, bits 7:5.
    pub opcode2: u32,
    /// Coprocessor register `CRm`, bits 3:0.
    pub crm: u32,
}

impl CoprocAccess {
    /// Decode an ARM opcode; `None` when it is not a coprocessor register transfer (bits
    /// 27:24 equal to 1110 with bit 4 set). The condition field is not examined.
    #[must_use]
    pub const fn decode(opcode: u32) -> Option<Self> {
        if (opcode >> 24) & 0xF != 0b1110 || opcode & (1 << 4) == 0 {
            return None;
        }
        Some(Self {
            read: opcode & (1 << 20) != 0,
            coprocessor: (opcode >> 8) & 0xF,
            opcode1: (opcode >> 21) & 0x7,
            crn: (opcode >> 16) & 0xF,
            rd: (opcode >> 12) & 0xF,
            opcode2: (opcode >> 5) & 0x7,
            crm: opcode & 0xF,
        })
    }
}

/// The number of the system control coprocessor.
pub const SYSTEM_CONTROL: u32 = 15;

/// ID code register value (recalled; U-5310).
pub const RECALLED_ID_CODE: u32 = 0x4112_9200;
/// Cache type register value (recalled; U-5310).
pub const RECALLED_CACHE_TYPE: u32 = 0x0D17_2172;

/// Bits of the control register (c1).
pub mod control {
    /// M: memory management unit enabled.
    pub const MMU: u32 = 1 << 0;
    /// A: alignment faults enabled.
    pub const ALIGNMENT: u32 = 1 << 1;
    /// C: data cache enabled.
    pub const DATA_CACHE: u32 = 1 << 2;
    /// Bits 6:3, which read as one on this macrocell (recalled; U-5310).
    pub const RECALLED_READ_AS_ONE: u32 = 0xF << 3;
    /// B: big-endian operation.
    pub const BIG_ENDIAN: u32 = 1 << 7;
    /// S: system protection.
    pub const SYSTEM: u32 = 1 << 8;
    /// R: ROM protection.
    pub const ROM: u32 = 1 << 9;
    /// I: instruction cache enabled.
    pub const INSTRUCTION_CACHE: u32 = 1 << 12;
    /// V: exception vectors at `0xFFFF_0000`.
    pub const HIGH_VECTORS: u32 = 1 << 13;
    /// RR: round-robin cache replacement instead of random.
    pub const ROUND_ROBIN: u32 = 1 << 14;
    /// `nF`: not fast-bus clocking mode.
    pub const NOT_FAST_BUS: u32 = 1 << 30;
    /// `iA`: asynchronous clocking mode.
    pub const ASYNCHRONOUS: u32 = 1 << 31;
}

/// The readable and writable registers of CP15 (the savestate scalars of the coprocessor).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Pod)]
pub struct Registers {
    #[id(1)]
    pub control: u32,
    #[id(2)]
    pub translation_base: u32,
    #[id(3)]
    pub domain_access: u32,
    #[id(4)]
    pub data_fault_status: u32,
    #[id(5)]
    pub prefetch_fault_status: u32,
    #[id(6)]
    pub fault_address: u32,
    /// Lockdown registers: data cache, instruction cache.
    #[id(7)]
    pub cache_lockdown: [u32; 2],
    /// Lockdown registers: data translation buffer, instruction translation buffer.
    #[id(8)]
    pub tlb_lockdown: [u32; 2],
    #[id(9)]
    pub process_id: u32,
}

/// What a write asked the memory system to do, beyond storing a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Effect {
    /// A register changed; nothing else.
    None,
    /// A write to c7. The operation is carried raw: the table of cache operations is not
    /// written here (plan ticket A-12).
    CacheOperation { crm: u32, opcode2: u32, value: u32 },
    /// A write to c8, carried raw (plan ticket A-10).
    TlbOperation { crm: u32, opcode2: u32, value: u32 },
    /// The access names a register this file does not model; the core decides what an
    /// unmodelled register does (U-5310).
    Unmodelled,
}

impl Registers {
    /// The state after reset: every modelled register zero except the control bits that read
    /// as one. The reset values of the other registers are not specified here (U-5310).
    #[must_use]
    pub const fn reset() -> Self {
        Self {
            control: control::RECALLED_READ_AS_ONE,
            translation_base: 0,
            domain_access: 0,
            data_fault_status: 0,
            prefetch_fault_status: 0,
            fault_address: 0,
            cache_lockdown: [0; 2],
            tlb_lockdown: [0; 2],
            process_id: 0,
        }
    }

    /// Read a register; `None` for a register that is write-only or not modelled.
    #[must_use]
    pub const fn read(&self, access: CoprocAccess) -> Option<u32> {
        match (access.crn, access.opcode2) {
            (0, 0) => Some(RECALLED_ID_CODE),
            (0, 1) => Some(RECALLED_CACHE_TYPE),
            (1, 0) => Some(self.control | control::RECALLED_READ_AS_ONE),
            (2, 0) => Some(self.translation_base),
            (3, 0) => Some(self.domain_access),
            (5, 0) => Some(self.data_fault_status),
            (5, 1) => Some(self.prefetch_fault_status),
            (6, 0) => Some(self.fault_address),
            (9, 0) => Some(self.cache_lockdown[0]),
            (9, 1) => Some(self.cache_lockdown[1]),
            (10, 0) => Some(self.tlb_lockdown[0]),
            (10, 1) => Some(self.tlb_lockdown[1]),
            (13, 0) => Some(self.process_id),
            _ => None,
        }
    }

    /// Write a register and report what else the write asks for. Values are stored whole:
    /// the masks of reserved bits are not specified here (U-5310).
    pub fn write(&mut self, access: CoprocAccess, value: u32) -> Effect {
        match (access.crn, access.opcode2) {
            (1, 0) => self.control = value,
            (2, 0) => self.translation_base = value,
            (3, 0) => self.domain_access = value,
            (5, 0) => self.data_fault_status = value,
            (5, 1) => self.prefetch_fault_status = value,
            (6, 0) => self.fault_address = value,
            (9, 0) => self.cache_lockdown[0] = value,
            (9, 1) => self.cache_lockdown[1] = value,
            (10, 0) => self.tlb_lockdown[0] = value,
            (10, 1) => self.tlb_lockdown[1] = value,
            (13, 0) => self.process_id = value,
            (7, _) => {
                return Effect::CacheOperation {
                    crm: access.crm,
                    opcode2: access.opcode2,
                    value,
                };
            }
            (8, _) => {
                return Effect::TlbOperation {
                    crm: access.crm,
                    opcode2: access.opcode2,
                    value,
                };
            }
            _ => return Effect::Unmodelled,
        }
        Effect::None
    }

    /// Apply the process identifier to a virtual address: an address in the lowest 32 MiB is
    /// moved up by the identifier (bits 31:25 of c13) times 32 MiB (crate header, ref. 1,
    /// recalled).
    #[must_use]
    pub const fn remap(&self, address: u32) -> u32 {
        if address < (1 << 25) {
            address | (self.process_id & 0xFE00_0000)
        } else {
            address
        }
    }
}

impl Default for Registers {
    fn default() -> Self {
        Self::reset()
    }
}
