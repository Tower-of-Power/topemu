// SPDX-License-Identifier: MPL-2.0
//! Intellivision RAM views, field-entry cheats and `RetroAchievements`
//! memory map (I5, epic `#2861`).
//!
//! # Address map
//!
//! ```text
//! Region              CP1610 word bus    Width   MemoryMap region   RA map (console 45)
//! Compatibility pad   —                  —       —                  000000..=00007F (zeros)
//! STIC registers      0000..=007F        14      —                  000080..=00027F
//! Voice / ECS PSG     0080..=00FF        8/16    —                  000280..=00047F
//! Scratch RAM         0100..=01EF        8       0 (240 B)          000480..=00083F
//! Console PSG         01F0..=01FF        8       —                  000840..=00087F
//! System RAM          0200..=035F        16      1 (704 B, BE)      000880..=000DFF
//! Unused              0360..=03FF        —       —                  000E00..=00107F
//! Ext / Cart RAM      0400..=0FFF        8/10/16 —                  001080..=00407F
//! Executive ROM       1000..=1FFF        10      —                  004080..=00807F
//! ECS / Cart RAM      2000..=2FFF        8/10/16 —                  008080..=00C07F
//! GROM / GRAM         3000..=3FFF        8       2 (GRAM 512 B)     00C080..=01007F
//! ECS / Cart / JLP    4000..=FFFF        8/10/16 3 (ECS 2048 B*)    010080..=04007F
//! ```
//!
//! (`*` Region 3 is present in [`MemoryMap::descriptors`] only when the ECS is
//! attached.)
//!
//! # Behaviour and quirks
//!
//! 1. **`RetroAchievements` Console 45 layout** (official `rcheevos` `v12.5.0`
//!    contract \[1]\[2]). `$000000..=$00007F` holds 128 zero bytes of
//!    compatibility padding so system memory starts at `$000080`. Each CP1610
//!    word address `w` in `$0000..=$FFFF` occupies four little-endian bytes at
//!    `0x80 + w * 4`: `[lo, hi, 0, 0]` derived from side-effect-free
//!    [`Board::peek`]. Reads stop cleanly at `0x040080`.
//! 2. **Map-only scope.** `achievement_map_id()` returns `Some(45)` while
//!    `achievement_console()` remains `None` until desktop cartridge hashing
//!    and live `RetroAchievements` capture are wired (`ADR-0022` §4).
//! 3. **Word-addressed RAM cheats.** Raw codes (`System::Intv`, key `intv`)
//!    target CP1610 word addresses in writable CPU RAM: 8-bit scratch RAM
//!    (`$0100..=$01EF`, byte values only), 16-bit system RAM (`$0200..=$035F`,
//!    byte or word values), 8-bit ECS RAM (`$4000..=$47FF` when attached, byte
//!    values only), and mounted cartridge or active JLP RAM respecting cell
//!    width. The entire patch list is validated before replacing active codes;
//!    STIC registers, GRAM, GROM, PSG, Intellivoice, ROM and unmapped words
//!    are refused.
//! 4. **Field entry and integrity.** Enabled codes write once at field entry
//!    (including speculative fields, never on a mid-field debugger resume) via
//!    [`IntellivisionExt::intv_write_ram`], without issuing CP1610 bus cycles
//!    or firing watchpoints. Active codes are session state (never saved into
//!    savestates) and survive state loads. Installing any non-empty code list
//!    records an outside write in [`crate::IntegrityGate`] until a clean power
//!    cycle; any active `Hardcore`, `Ranked`, or `Verify` gate refuses
//!    `set_cheats`, `load_bytes`, `reset(PowerOn)`, and debugger mutations.
//!
//! # Known unknowns
//!
//! - Unmapped bus words read `$FFFF` (`Board::peek`, `U-4302`) and STIC
//!   registers return their 14-bit peek value; live-set conformance against
//!   published `RetroAchievements` Intellivision sets awaits desktop
//!   identification and owner-supplied media (`U-4304`).
//!
//! # References
//!
//! 1. `rcheevos@1433173220a7eaede6a9ed7a18e94117be1821e0:include/rc_consoles.h:60`
//!    (`RC_CONSOLE_INTELLIVISION = 45`).
//! 2. Same revision, `src/rcheevos/consoleinfo.c:542-581` (128-byte header
//!    padding and 4-byte little-endian word stride `0x80 + addr * 4`).
//! 3. `crates/top-machine-intv/src/board.rs:344-420` (`Board::peek`,
//!    `Board::ram_width`, `Board::poke`) and `crates/top-machine-intv/src/run.rs:461-472`
//!    (`intv_write_ram`).
//! 4. `docs/adr/0022-retroachievements.md` §4 and `crates/top-cheats/src/lib.rs:22-41`.

use alloc::vec::Vec;

use top_cheats::{Memory, Patch, Patches, Support, System as CheatSystem, apply_ram};
use top_core::intv::{
    Board, ECS_RAM_BYTES, GRAM_BYTES, IntellivisionExt, SCRATCH_SIZE, SYSTEM_SIZE,
};
use top_host_api::{AchievementConsole, AchievementMemory, MemoryDescriptor, MemoryMap};
use top_state::StateError;

use super::{
    IntvSession,
    debug::{BUS, GRAM, SCRATCH_RAM, SYSTEM_RAM},
};

/// `RC_CONSOLE_INTELLIVISION` in `rcheevos` `v12.5.0`.
const RA_CONSOLE_ID: u32 = 45;
/// 128-byte compatibility padding ahead of the 64K-word × 4-byte bus image.
const RA_BUS_BASE: u32 = 0x0080;
/// Exclusive end of the flattened `RetroAchievements` address space.
const RA_END: u32 = RA_BUS_BASE + 0x04_0000;

fn patch_fits_board(board: &Board, patch: Patch) -> bool {
    match patch {
        Patch::RamByte { address, .. } => {
            u16::try_from(address).is_ok_and(|addr| board.ram_width(addr).is_some())
        }
        Patch::RamWord { address, value } => {
            u16::try_from(address).is_ok_and(|addr| match board.ram_width(addr) {
                Some(16) => true,
                Some(10) => value <= 0x03ff,
                _ => false,
            })
        }
        Patch::RomByte { .. } | Patch::RomWord { .. } => false,
    }
}

impl IntvSession {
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

    /// Replace the whole cheat list, or keep the previous list on refusal.
    pub fn set_cheats(&mut self, patches: Patches) -> Support {
        if self.gate.check().is_err() || patches.validate_for(CheatSystem::Intv).is_err() {
            return Support::NONE;
        }
        let board = self.system.machine().board();
        if !patches
            .ram_writes()
            .iter()
            .all(|&patch| patch_fits_board(board, patch))
        {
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
        let mut writes = Vec::new();
        {
            let board = self.system.machine().board();
            let mut collector = RamCollector {
                board,
                writes: &mut writes,
            };
            apply_ram(CheatSystem::Intv, &self.cheats, &mut collector);
        }
        if writes.is_empty() {
            return Ok(());
        }
        self.system.intv_write_ram(&writes)?;
        self.sync_system_ram();
        Ok(())
    }

    /// Refresh the big-endian byte view of 16-bit system RAM exposed through
    /// [`MemoryMap`].
    pub(super) fn sync_system_ram(&mut self) {
        let words = &self.system.machine().board().ram().system;
        for (dst, &word) in self.system_ram_view.chunks_exact_mut(2).zip(words) {
            dst.copy_from_slice(&word.to_be_bytes());
        }
    }
}

struct RamCollector<'a> {
    board: &'a Board,
    writes: &'a mut Vec<(u16, u16)>,
}

impl Memory for RamCollector<'_> {
    fn write_byte(&mut self, address: u32, value: u8) {
        if let Ok(addr) = u16::try_from(address)
            && self.board.ram_width(addr).is_some()
        {
            self.writes.push((addr, u16::from(value)));
        }
    }

    fn write_word(&mut self, address: u32, bytes: [u8; 2]) {
        if let Ok(addr) = u16::try_from(address)
            && self.board.ram_width(addr).is_some_and(|width| width > 8)
        {
            self.writes.push((addr, u16::from_be_bytes(bytes)));
        }
    }
}

impl MemoryMap for IntvSession {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        const MAP: [MemoryDescriptor; 4] = [
            MemoryDescriptor {
                space: SCRATCH_RAM,
                start: 0x0100,
                len: SCRATCH_SIZE as u64,
                read_only: true,
                big_endian: false,
            },
            MemoryDescriptor {
                space: SYSTEM_RAM,
                start: 0x0200,
                len: (SYSTEM_SIZE * 2) as u64,
                read_only: true,
                big_endian: true,
            },
            MemoryDescriptor {
                space: GRAM,
                start: 0x3800,
                len: GRAM_BYTES as u64,
                read_only: true,
                big_endian: false,
            },
            MemoryDescriptor {
                space: BUS,
                start: 0x4000,
                len: ECS_RAM_BYTES as u64,
                read_only: true,
                big_endian: false,
            },
        ];
        if self.system.machine().board().ecs_ram().is_some() {
            &MAP
        } else {
            &MAP[..3]
        }
    }

    fn view(&self, region: usize) -> Option<&[u8]> {
        let board = self.system.machine().board();
        match region {
            0 => Some(&board.ram().scratch),
            1 => Some(self.system_ram_view.as_slice()),
            2 => Some(board.graphics().gram),
            3 => board.ecs_ram(),
            _ => None,
        }
    }
}

impl AchievementMemory for IntvSession {
    fn achievement_console(&self) -> Option<AchievementConsole> {
        // The memory map precedes cartridge hashing and desktop capture.
        None
    }

    fn achievement_map_id(&self) -> Option<u32> {
        Some(RA_CONSOLE_ID)
    }

    fn read_achievement_memory(&self, address: u32, out: &mut [u8]) -> usize {
        if address >= RA_END || out.is_empty() {
            return 0;
        }
        let board = self.system.machine().board();
        let mut copied = 0;
        for slot in out.iter_mut() {
            let Some(cur) = u32::try_from(copied)
                .ok()
                .and_then(|delta| address.checked_add(delta))
                .filter(|&addr| addr < RA_END)
            else {
                break;
            };
            *slot = if cur < RA_BUS_BASE {
                0
            } else {
                let rel = cur - RA_BUS_BASE;
                let word_addr = u16::try_from(rel >> 2).expect("rel < 0x04_0000");
                match rel & 3 {
                    0 => board.peek(word_addr).to_le_bytes()[0],
                    1 => board.peek(word_addr).to_le_bytes()[1],
                    _ => 0,
                }
            };
            copied += 1;
        }
        copied
    }
}
