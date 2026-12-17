// SPDX-License-Identifier: MPL-2.0
//! The Neo Geo CD as the first board of the family debugger
//! (`crates/top-session/src/debug/neo.rs`).
//!
//! Address spaces, after the two CPU maps:
//!
//! ```text
//! Space  Name          Size     68000 decode
//! 2      Program RAM   2 MiB    0x000000-0x1fffff (vectors overlay 0x00-0x7f)
//! 3      System ROM    512 KiB  0xc00000-0xcfffff
//! 4      Palette RAM   2 banks  0x400000-0x7fffff, selected bank
//! 5      Sprite RAM    4 MiB    upload window 0xe00000, sprite bank
//! 6      PCM RAM       1 MiB    upload window, odd bytes
//! 7      Fix RAM       128 KiB  upload window, odd bytes
//! 8      Z80 RAM       64 KiB   upload window, odd bytes; the whole Z80 map
//! 9      Memory card   card     0x800000-0xbfffff, odd bytes
//! 10     Backup RAM    64 KiB   0xd00000-0xdfffff
//! ```
//!
//! The decode column restates the board module
//! (`crates/top-core/src/ngcd/board.rs`, §1). The storage views are the
//! physical blocks, independent of the current window or bank.

use alloc::vec::Vec;
use top_core::{
    M68kRegisters, System, Z80Registers,
    ngcd::{Ngcd, NgcdCpu, NgcdDebugMemory},
};
use top_host_api::{
    AddressSpace, DebugCpu, DebugError, LastWriter, ListingLine, Location, Probe, Register, Rule,
    RuleId, SourceId, StepUnit, Time,
};

use super::NgcdSession;
use crate::debug::neo::{self, NEO_M68K_SPACE, NEO_Z80_SPACE, NeoBoard, NeoCpu, NeoDebugger};

const STORAGE: [(AddressSpace, &str, NgcdDebugMemory); 9] = [
    (AddressSpace(2), "Program RAM", NgcdDebugMemory::Program),
    (AddressSpace(3), "System ROM", NgcdDebugMemory::SystemRom),
    (AddressSpace(4), "Palette RAM", NgcdDebugMemory::Palette),
    (AddressSpace(5), "Sprite RAM", NgcdDebugMemory::Sprite),
    (AddressSpace(6), "PCM RAM", NgcdDebugMemory::Pcm),
    (AddressSpace(7), "Fix RAM", NgcdDebugMemory::Fix),
    (AddressSpace(8), "Z80 RAM", NgcdDebugMemory::SoundRam),
    (AddressSpace(9), "Memory card", NgcdDebugMemory::Card),
    (AddressSpace(10), "Backup RAM", NgcdDebugMemory::Backup),
];

const SPACES: [(AddressSpace, &str); 11] = [
    (NEO_M68K_SPACE, "68000 memory"),
    (NEO_Z80_SPACE, "Z80 memory"),
    (STORAGE[0].0, STORAGE[0].1),
    (STORAGE[1].0, STORAGE[1].1),
    (STORAGE[2].0, STORAGE[2].1),
    (STORAGE[3].0, STORAGE[3].1),
    (STORAGE[4].0, STORAGE[4].1),
    (STORAGE[5].0, STORAGE[5].1),
    (STORAGE[6].0, STORAGE[6].1),
    (STORAGE[7].0, STORAGE[7].1),
    (STORAGE[8].0, STORAGE[8].1),
];

const CPUS: [DebugCpu; 2] = neo::cpus::<System<Ngcd>>();

impl NeoBoard for System<Ngcd> {
    const SPACES: &'static [(AddressSpace, &'static str)] = &SPACES;
    /// Program RAM and Z80 RAM both start at address zero.
    const RAM_START: [u32; 2] = [0, 0];

    fn storage(&self, space: AddressSpace) -> Option<&[u8]> {
        let &(.., memory) = STORAGE.iter().find(|&&(id, ..)| id == space)?;
        Some(self.ngcd_debug_memory(memory))
    }

    fn main_byte(&self, address: u32) -> Option<u8> {
        self.ngcd_debug_main_byte(address)
    }

    fn sound_byte(&self, address: u16) -> Option<u8> {
        Some(self.ngcd_debug_sound_byte(address))
    }

    fn main_registers(&self) -> M68kRegisters {
        self.ngcd_main_registers()
    }

    fn main_pc(&self) -> u32 {
        self.ngcd_main_debug_pc()
    }

    fn sound_registers(&self) -> Z80Registers {
        self.ngcd_sound_registers()
    }

    fn location_pc(&self, cpu: NeoCpu) -> Option<u32> {
        self.ngcd_debug_location(match cpu {
            NeoCpu::M68k => NgcdCpu::Main,
            NeoCpu::Z80 => NgcdCpu::Sound,
        })
    }
}

impl NgcdSession {
    fn admit_debug(&self) -> Result<(), DebugError> {
        NeoDebugger::admit(self.integrity_claim.is_some())
    }
}

impl Probe for NgcdSession {
    fn cpus(&self) -> &[DebugCpu] {
        &CPUS
    }
    fn sources(&self) -> &[(SourceId, &'static str)] {
        neo::sources()
    }
    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        <System<Ngcd> as NeoBoard>::SPACES
    }
    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        neo::memory_len(&self.system, space)
    }
    fn armed(&self) -> bool {
        self.debug.armed()
    }
    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.debug.rules()
    }
    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        self.admit_debug()?;
        self.debug.install(rule, None)
    }
    fn replace_rule(&mut self, id: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        self.admit_debug()?;
        self.debug.install(rule, Some(id))
    }
    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.debug.clear(id)
    }
    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        self.admit_debug()?;
        self.debug.step(unit)
    }
    fn pause(&mut self) -> Result<Time, DebugError> {
        self.admit_debug()?;
        Ok(self.cut())
    }
    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        self.admit_debug()?;
        neo::peek(&self.system, space, address, out)
    }
    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        self.admit_debug()?;
        neo::registers(&self.system, master)
    }
    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        self.admit_debug()?;
        neo::current_location(&self.system, master)
    }
    fn listing(
        &self,
        master: SourceId,
        pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        self.admit_debug()?;
        neo::listing_rows(&self.system, master, pc, rows)
    }
    fn last_writer(&self, _: AddressSpace, _: u64) -> Result<LastWriter, DebugError> {
        Err(DebugError::Unsupported)
    }
    /// Mutation is T-NEO-DBG1, behind the same gate.
    fn write(&mut self, _: AddressSpace, _: u64, _: u8, _: u64, _: Time) -> Result<(), DebugError> {
        self.admit_debug()?;
        Err(DebugError::Unsupported)
    }
}
