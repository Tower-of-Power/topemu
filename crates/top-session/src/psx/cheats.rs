// SPDX-License-Identifier: MPL-2.0
//! `PlayStation` RAM watches, field-entry writes and `RetroAchievements` (U4).
//!
//! # Address map
//!
//! ```text
//! Storage       Processor bus         Achievement map (console 12)
//! Main RAM      00000000..001fffff    000000..1fffff
//! Scratchpad    1f800000..1f8003ff    200000..2003ff
//! ```
//!
//! 1. Watches and raw codes use physical addresses. A code must fit in one
//!    backing store. The debugger can follow bus aliases, but a code cannot
//!    use one to wrap a write. Both stores are little-endian \[1].
//! 2. At field entry the session writes the enabled codes in list order
//!    through the machine's checked storage path. A write dirties the state
//!    pages without issuing a processor access or firing a watchpoint \[2].
//! 3. The first 64 KiB of main RAM is labelled kernel RAM in the published
//!    map. Reads span that boundary and continue into the scratchpad with
//!    no gap at the end of main RAM (official, \[3]\[4]).
//!
//! # Known unknowns
//!
//! None for the memory map or raw RAM patch semantics; disc identification
//! and desktop `RetroAchievements` capture are deferred outside U4
//! (`docs/adr/0022-retroachievements.md` §4).
//!
//! # References
//!
//! 1. `crates/top-psx/src/map.rs:85-96,230-233` (physical map).
//! 2. `crates/top-machine-psx/src/run.rs:351-362,598-606` and
//!    `crates/top-cheats/src/lib.rs:22-41` (host writes and field timing).
//! 3. `rcheevos@1433173220a7eaede6a9ed7a18e94117be1821e0:include/rc_consoles.h:27`.
//! 4. Same revision, `src/rcheevos/consoleinfo.c:805-812`.

use top_cheats::{Memory, Patches, Support, System as CheatSystem, apply_ram};
use top_core::{
    System,
    psx::{Psx, PsxExt, RAM_LEN, SCRATCHPAD_BASE, SCRATCHPAD_LEN, debug::Space},
};
use top_host_api::{AchievementConsole, AchievementMemory, MemoryDescriptor, MemoryMap};
use top_state::StateError;

use super::{PsxSession, debug::BUS};

impl PsxSession {
    /// Codes enabled for the next field, independent of the saved machine.
    #[must_use]
    pub const fn cheats(&self) -> &Patches {
        &self.cheats
    }

    /// Whether an integrity gate is currently held on this session.
    #[must_use]
    pub const fn integrity_mode(&self) -> bool {
        self.gate.forced
    }

    /// Host or debugger writes applied since the last cold boot.
    #[must_use]
    pub const fn outside_writes(&self) -> u64 {
        self.gate.outside_writes
    }

    /// Replace the whole list or keep it unchanged on refusal.
    pub fn set_cheats(&mut self, patches: Patches) -> Support {
        if self.gate.check().is_err() || patches.validate_for(CheatSystem::Psx).is_err() {
            return Support::NONE;
        }
        self.cheats = patches;
        self.taint_for_cheats();
        Support {
            ram: true,
            rom: false,
        }
    }

    /// Clearing codes cannot undo guest writes. Only a cold boot with no
    /// active codes starts a clean timeline (ADR-0005 §10.2).
    pub(super) fn taint_for_cheats(&mut self) {
        if !self.cheats.is_empty() {
            self.gate.record_outside_write();
        }
    }

    pub(super) fn apply_cheats(&mut self) -> Result<(), StateError> {
        if self.cheats.ram_is_empty() {
            return Ok(());
        }
        let mut ram = Ram {
            system: &mut self.system,
            result: Ok(()),
        };
        apply_ram(CheatSystem::Psx, &self.cheats, &mut ram);
        ram.result
    }

    fn ram_regions(&self) -> [&[u8]; 2] {
        let board = self.system.machine().board();
        [board.ram(), board.scratchpad()]
    }
}

struct Ram<'a> {
    system: &'a mut System<Psx>,
    result: Result<(), StateError>,
}

impl Ram<'_> {
    fn write(&mut self, address: u32, bytes: &[u8]) {
        if self.result.is_ok() {
            let (space, offset) = address
                .checked_sub(SCRATCHPAD_BASE)
                .map_or((Space::Ram, address), |at| (Space::Scratchpad, at));
            self.result = self.system.psx_write_memory(space, offset as usize, bytes);
        }
    }
}

impl Memory for Ram<'_> {
    fn write_byte(&mut self, address: u32, value: u8) {
        self.write(address, &[value]);
    }

    fn write_word(&mut self, address: u32, bytes: [u8; 2]) {
        self.write(address, &bytes);
    }
}

impl MemoryMap for PsxSession {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        const MAP: [MemoryDescriptor; 2] = [
            MemoryDescriptor {
                space: BUS,
                start: 0,
                len: RAM_LEN as u64,
                read_only: true,
                big_endian: false,
            },
            MemoryDescriptor {
                space: BUS,
                start: SCRATCHPAD_BASE as u64,
                len: SCRATCHPAD_LEN as u64,
                read_only: true,
                big_endian: false,
            },
        ];
        &MAP
    }

    fn view(&self, region: usize) -> Option<&[u8]> {
        self.ram_regions().get(region).copied()
    }
}

impl AchievementMemory for PsxSession {
    fn achievement_console(&self) -> Option<AchievementConsole> {
        // The memory map precedes disc identification and desktop capture.
        None
    }

    fn achievement_map_id(&self) -> Option<u32> {
        Some(12)
    }

    fn read_achievement_memory(&self, address: u32, out: &mut [u8]) -> usize {
        let Ok(mut offset) = usize::try_from(address) else {
            return 0;
        };
        let mut copied = 0;
        for region in self.ram_regions() {
            if offset >= region.len() {
                offset -= region.len();
                continue;
            }
            let count = (region.len() - offset).min(out.len() - copied);
            out[copied..copied + count].copy_from_slice(&region[offset..offset + count]);
            copied += count;
            if copied == out.len() {
                break;
            }
            offset = 0;
        }
        copied
    }
}
