// SPDX-License-Identifier: MPL-2.0
//! NES Game Genie CPU-read bus interception and per-field RAM cheat writes.
//!
//! # Hardware topology and timing
//! * **Game Genie (`Patch::RomByte`):** Sits between the console cartridge slot
//!   and the cartridge board, monitoring `/ROMSEL` (`$8000..=$FFFF`). On a CPU
//!   read after the cartridge board selects the visible bank, an active 6-letter
//!   code replaces the driven byte unconditionally and an 8-letter code replaces
//!   it only when its compare byte equals the bank-selected visible byte.
//!   Open-bus/unmapped cartridge reads (`CpuReadResult::OpenBus`) and
//!   side-effect-free debugger peeks (`peek_cpu`) are never patched. When no
//!   ROM patches are active, interception reduces to a single empty check.
//! * **PAR / raw RAM (`Patch::RamByte`, `Patch::RamWord`):** Applied once per
//!   field before guest execution through the `Synced::import_page` barrier so
//!   state hashing, rewind, and speculative run-ahead see ordinary RAM.
//!   Canonical 2 KiB WRAM (`$0000..=$07FF`) and its hardware mirrors
//!   (`$0800..=$1FFF`, normalized via `address & 0x07FF`) are writable; words
//!   must stay within a single 2 KiB mirror block. Cartridge PRG-RAM
//!   (`$6000..=$7FFF`, or `$7000..=$7FFF` on MMC6) is writable only on boards
//!   with a single unbanked PRG-RAM window of at most 8 KiB; boards with banked
//!   or switchable `$6000..=$7FFF` memory (MMC1 SOROM/SXROM, Sunsoft FME-7, or
//!   any split/multi-bank PRG-RAM board) fail closed without touching battery
//!   RAM, and words must not wrap past the physical PRG-RAM window.
//! * **Session state only:** Installed patches are never serialized into
//!   savestates (`NESB` / `NESC` identities remain byte-identical).

use alloc::vec::Vec;
use sha1::{Digest as _, Sha1};
use top_cart::nes::{
    board::CpuReadResult,
    container::{self, Container},
    mmc3::Mmc3Revision,
};
use top_state::MemId;

use super::{Nes, NesBoard, machine::NesMachine};
use crate::System;

/// Intercept a cartridge CPU read on the NES Game Genie bus pass-through.
///
/// Active only on `/ROMSEL` (`$8000..=$FFFF`) when the cartridge drives the
/// data bus. FDS adapter RAM and open-bus reads pass straight through.
#[inline]
pub(super) fn intercept_cpu_read(
    rom_start: u16,
    cheats: &top_cheats::Patches,
    addr: u16,
    read: CpuReadResult,
    open_bus: u8,
) -> u8 {
    let visible = read.resolve(open_bus);
    if cheats.rom_is_empty() || addr < rom_start || matches!(read, CpuReadResult::OpenBus) {
        return visible;
    }
    cheats.rom_byte(u32::from(addr), visible).unwrap_or(visible)
}

/// Whether the mounted cartridge has banked or switchable `$6000..=$7FFF`
/// memory where raw linear RAM cheat writes could corrupt the wrong bank
/// (such as MMC1 SOROM/SXROM battery RAM, Sunsoft FME-7 switchable ROM/RAM,
/// or MMC5 banked PRG-RAM).
#[must_use]
pub(super) fn has_banked_prg_ram(cart: &NesBoard) -> bool {
    cart.extra_prg_ram_block().is_some()
        || cart.prg_ram_block().is_some_and(|block| block.len() > 8192)
        || matches!(cart, NesBoard::Fme7(_) | NesBoard::Mmc5(_))
        || matches!(cart, NesBoard::Tier2(board) if board.protected_prg_ram())
}

/// Active cartridge PRG-RAM CPU aperture `(start, end, physical_len)` if the
/// mounted board provides a single unbanked PRG-RAM window.
#[must_use]
pub(super) fn prg_ram_range(cart: &NesBoard) -> Option<(u16, u16, usize)> {
    if has_banked_prg_ram(cart) {
        return None;
    }
    let len = cart.prg_ram_block()?.len();
    if len == 0 {
        return None;
    }
    if let NesBoard::Mmc3(board) = cart
        && board.board_identity_bytes()[2] == Mmc3Revision::Mmc6 as u8
    {
        return Some((0x7000, 0x7fff, len));
    }
    Some((0x6000, 0x7fff, len))
}

struct WramRegion<'a> {
    bytes: &'a mut [u8],
}

impl top_cheats::Memory for WramRegion<'_> {
    fn write_byte(&mut self, address: u32, value: u8) {
        if let Some(offset) = top_cheats::nes_canonical_wram(address)
            && let Ok(index) = usize::try_from(offset)
            && let Some(cell) = self.bytes.get_mut(index)
        {
            *cell = value;
        }
    }

    fn write_word(&mut self, address: u32, bytes: [u8; 2]) {
        // Whole word inside one 2 KiB WRAM mirror block; never wrap $07FF -> $0000.
        if address <= 0x1fff
            && (address & 0x07ff) < 0x07ff
            && let Ok(index) = usize::try_from(address & 0x07ff)
            && let Some(slot) = self.bytes.get_mut(index..index + 2)
        {
            slot.copy_from_slice(&bytes);
        }
    }
}

struct PrgRamRegion<'a> {
    start: u32,
    end: u32,
    bytes: &'a mut [u8],
}

impl top_cheats::Memory for PrgRamRegion<'_> {
    fn write_byte(&mut self, address: u32, value: u8) {
        if (self.start..=self.end).contains(&address)
            && !self.bytes.is_empty()
            && let Ok(rel) = usize::try_from(address - self.start)
        {
            let index = rel % self.bytes.len();
            self.bytes[index] = value;
        }
    }

    fn write_word(&mut self, address: u32, bytes: [u8; 2]) {
        // Whole word inside the PRG-RAM aperture and one physical RAM window.
        if (self.start..self.end).contains(&address)
            && self.bytes.len() >= 2
            && let Ok(rel) = usize::try_from(address - self.start)
        {
            let index = rel % self.bytes.len();
            if let Some(slot) = self.bytes.get_mut(index..index + 2) {
                slot.copy_from_slice(&bytes);
            }
        }
    }
}

fn collect_changed_pages(
    id: MemId,
    current: &[u8],
    updated: &[u8],
    out: &mut Vec<(MemId, usize, Vec<u8>)>,
) {
    for (page, (new, old)) in updated
        .chunks(top_state::PAGE)
        .zip(current.chunks(top_state::PAGE))
        .enumerate()
    {
        if new != old {
            out.push((id, page, new.to_vec()));
        }
    }
}

impl NesMachine {
    pub(crate) fn cheat_ram_pages(
        &self,
        patches: &top_cheats::Patches,
    ) -> Vec<(MemId, usize, Vec<u8>)> {
        let mut changed = Vec::new();
        if patches.ram_is_empty() {
            return changed;
        }
        let wram_current = self.wram.bytes();
        let mut wram_copy = wram_current.to_vec();
        top_cheats::apply_ram(
            top_cheats::System::Nes,
            patches,
            &mut WramRegion {
                bytes: &mut wram_copy,
            },
        );
        collect_changed_pages(self.wram.id(), wram_current, &wram_copy, &mut changed);

        if let Some((start, end, _)) = prg_ram_range(&self.cart)
            && let Some(block) = self.cart.prg_ram_block()
        {
            let prg_current = block.bytes();
            let mut prg_copy = prg_current.to_vec();
            top_cheats::apply_ram(
                top_cheats::System::Nes,
                patches,
                &mut PrgRamRegion {
                    start: u32::from(start),
                    end: u32::from(end),
                    bytes: &mut prg_copy,
                },
            );
            collect_changed_pages(block.id(), prg_current, &prg_copy, &mut changed);
        }
        changed
    }
}

impl System<Nes> {
    /// Install session-side NES cheat patches (Game Genie ROM overrides).
    /// Session state only: never serialized into savestates.
    pub fn set_cheats(&mut self, patches: &top_cheats::Patches) -> top_cheats::Support {
        self.machine.sys.cheats = patches.clone();
        top_cheats::Support::FULL
    }

    /// Currently installed session-side NES cheat patches.
    #[must_use]
    pub const fn cheats(&self) -> &top_cheats::Patches {
        &self.machine.sys.cheats
    }

    /// Apply one field of NES PAR / raw RAM cheat writes at the current cut
    /// through the `Synced::import_page` barrier. Returns `true` when at least
    /// one memory page changed.
    pub fn apply_cheat_ram(&mut self, patches: &top_cheats::Patches) -> bool {
        let pages = self.machine.sys.cheat_ram_pages(patches);
        let mut changed = false;
        for (id, page, bytes) in pages {
            changed |= self.machine.import_page(id, page, &bytes).unwrap_or(false);
        }
        changed
    }

    /// Mounted board PRG-RAM CPU aperture `(start, end, physical_len)`, if the
    /// board exposes a single unbanked PRG-RAM window.
    #[must_use]
    pub fn nes_prg_ram_range(&self) -> Option<(u16, u16, usize)> {
        prg_ram_range(&self.machine.sys.cart)
    }

    /// Whether the mounted board has banked or switchable `$6000..=$7FFF`
    /// memory (MMC1 SOROM/SXROM, Sunsoft FME-7, or multi-bank PRG-RAM) that
    /// must fail closed for PRG-RAM cheats.
    #[must_use]
    pub fn nes_has_banked_prg_ram(&self) -> bool {
        has_banked_prg_ram(&self.machine.sys.cart)
    }

    /// Canonical PRG+CHR payload SHA-256 of the mounted cartridge.
    #[must_use]
    pub fn nes_payload_sha256(&self) -> [u8; 32] {
        self.machine.sys.cart.payload_sha256()
    }

    /// Compute the canonical PRG+CHR payload SHA-1 for an iNES, NES 2.0, UNIF,
    /// or raw headerless NES image, matching the games-index cheat key.
    #[must_use]
    pub fn nes_payload_sha1(bytes: &[u8]) -> Option<[u8; 20]> {
        let mut hasher = Sha1::new();
        match container::parse(bytes).ok()? {
            Container::Cartridge(image) => {
                for chip in image.chips.prg.iter().chain(&image.chips.chr) {
                    hasher.update(chip);
                }
            }
            Container::Headerless(raw) => {
                hasher.update(raw);
            }
            Container::Other(_) => return None,
        }
        Some(hasher.finalize().into())
    }
}

#[cfg(test)]
mod tests {
    use alloc::{vec, vec::Vec};
    use core::num::NonZeroU64;

    use top_cheats::{Kind, Patch, Patches, System as CheatSystem, decode};
    use top_time::Time;

    use super::*;
    use crate::{
        Play,
        nes::{NesConfig, NromPrgRamPolicy},
    };

    const INSTANCE: NonZeroU64 = NonZeroU64::MIN;

    fn nrom_cheat_rom(prg_ram: bool) -> Vec<u8> {
        let mut rom = vec![0xea; 16 + 0x4000];
        rom[..16].fill(0);
        rom[..4].copy_from_slice(b"NES\x1a");
        rom[4] = 1;
        if prg_ram {
            rom[6] = 2;
            rom[7] = 8;
            rom[10] = 0x70;
            rom[11] = 7;
        }
        // $C000: LDA $8100; STA $0010; LDA $8101; STA $0011; LDA $8102; STA $0012; JMP $C012
        let code: [u8; 21] = [
            0xad, 0x00, 0x81, 0x8d, 0x10, 0x00, 0xad, 0x01, 0x81, 0x8d, 0x11, 0x00, 0xad, 0x02,
            0x81, 0x8d, 0x12, 0x00, 0x4c, 0x12, 0xc0,
        ];
        rom[16..16 + code.len()].copy_from_slice(&code);
        // ROM data at $8100..=$8102 (PRG offset 0x0100..=0x0102).
        rom[16 + 0x0100] = 0x11;
        rom[16 + 0x0101] = 0x22;
        rom[16 + 0x0102] = 0x33;
        // Vectors: NMI=$C012, RESET=$C000, IRQ=$C012.
        rom[16 + 0x3ffa..16 + 0x4000].copy_from_slice(&[0x12, 0xc0, 0x00, 0xc0, 0x12, 0xc0]);
        rom
    }

    fn mmc3_banked_cheat_rom() -> Vec<u8> {
        const PRG_LEN: usize = 32 * 1024;
        const CHR_LEN: usize = 8 * 1024;
        let mut rom = vec![0; 16 + PRG_LEN + CHR_LEN];
        rom[..4].copy_from_slice(b"NES\x1a");
        rom[4] = 2; // 32 KiB PRG (4 x 8 KiB banks)
        rom[5] = 1; // 8 KiB CHR
        rom[6] = 4 << 4; // Mapper 4 (MMC3)
        rom[7] = 8; // NES 2.0
        // Bank 1 ($02000) and Bank 2 ($04000) carry distinct bytes at $8100 and $8101.
        rom[16 + 0x2100] = 0x41;
        rom[16 + 0x2101] = 0x51;
        rom[16 + 0x4100] = 0x42;
        rom[16 + 0x4101] = 0x52;
        // Fixed last bank (bank 3 at $06000 -> CPU $E000..=$FFFF):
        // Select R6 = 1, read $8100->$0020 and $8101->$0022;
        // Select R6 = 2, read $8100->$0021 and $8101->$0023; JMP $E02C.
        let code: [u8; 47] = [
            0xa9, 0x06, 0x8d, 0x00, 0x80, 0xa9, 0x01, 0x8d, 0x01, 0x80, 0xad, 0x00, 0x81, 0x8d,
            0x20, 0x00, 0xad, 0x01, 0x81, 0x8d, 0x22, 0x00, 0xa9, 0x06, 0x8d, 0x00, 0x80, 0xa9,
            0x02, 0x8d, 0x01, 0x80, 0xad, 0x00, 0x81, 0x8d, 0x21, 0x00, 0xad, 0x01, 0x81, 0x8d,
            0x23, 0x00, 0x4c, 0x2c, 0xe0,
        ];
        let fixed = 16 + 3 * 0x2000;
        rom[fixed..fixed + code.len()].copy_from_slice(&code);
        rom[16 + PRG_LEN - 6..16 + PRG_LEN].copy_from_slice(&[0x2c, 0xe0, 0x00, 0xe0, 0x2c, 0xe0]);
        rom
    }

    #[test]
    fn game_genie_six_and_eight_letter_intercept_reads_without_touching_peek_or_open_bus() {
        let rom = nrom_cheat_rom(false);
        let mut system = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
        let gg6 = top_cheats::nes_encode_game_genie_6(0x8100, 0xaa).unwrap();
        let gg8_match = top_cheats::nes_encode_game_genie_8(0x8101, 0xbb, 0x22).unwrap();
        let gg8_miss = top_cheats::nes_encode_game_genie_8(0x8102, 0xcc, 0x99).unwrap();
        let patches = Patches::from_patches([
            decode(
                CheatSystem::Nes,
                Kind::GameGenie,
                core::str::from_utf8(&gg6).unwrap(),
            )
            .unwrap(),
            decode(
                CheatSystem::Nes,
                Kind::GameGenie,
                core::str::from_utf8(&gg8_match).unwrap(),
            )
            .unwrap(),
            decode(
                CheatSystem::Nes,
                Kind::GameGenie,
                core::str::from_utf8(&gg8_miss).unwrap(),
            )
            .unwrap(),
        ]);

        assert_eq!(system.set_cheats(&patches), top_cheats::Support::FULL);
        // Open-bus / unmapped reads are never patched.
        assert_eq!(
            intercept_cpu_read(0x8000, &patches, 0x8100, CpuReadResult::OpenBus, 0x55),
            0x55
        );
        // Non-ROMSEL addresses are never patched.
        assert_eq!(
            intercept_cpu_read(0x8000, &patches, 0x6000, CpuReadResult::Driven(0x11), 0x55),
            0x11
        );

        let mut slot = system.slot();
        let _ = system.run_until(&mut Play, Time::nes(80 * 24), &mut slot);
        assert_eq!(system.peek_cpu(0x0010), 0xaa);
        assert_eq!(system.peek_cpu(0x0011), 0xbb);
        assert_eq!(system.peek_cpu(0x0012), 0x33);
        // Side-effect-free peeks bypass the Game Genie device.
        assert_eq!(system.peek_cpu(0x8100), 0x11);
        assert_eq!(system.peek_cpu(0x8101), 0x22);
        assert_eq!(system.peek_cpu(0x8102), 0x33);

        // Clearing cheats restores original reads on reset.
        system.set_cheats(&Patches::new());
        system.nes_reset();
        let _ = system.run_until(&mut Play, Time::nes(160 * 24), &mut slot);
        assert_eq!(system.peek_cpu(0x0010), 0x11);
        assert_eq!(system.peek_cpu(0x0011), 0x22);
        assert_eq!(system.peek_cpu(0x0012), 0x33);
    }

    #[test]
    fn game_genie_compare_distinguishes_switched_prg_banks_on_mmc3() {
        let rom = mmc3_banked_cheat_rom();
        let mut system =
            System::<Nes>::nes_power_on_ines(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
        let gg8_bank1 = top_cheats::nes_encode_game_genie_8(0x8100, 0xee, 0x41).unwrap();
        let gg6_both = top_cheats::nes_encode_game_genie_6(0x8101, 0xdd).unwrap();
        let patches = Patches::from_patches([
            decode(
                CheatSystem::Nes,
                Kind::GameGenie,
                core::str::from_utf8(&gg8_bank1).unwrap(),
            )
            .unwrap(),
            decode(
                CheatSystem::Nes,
                Kind::GameGenie,
                core::str::from_utf8(&gg6_both).unwrap(),
            )
            .unwrap(),
        ]);
        system.set_cheats(&patches);

        let mut slot = system.slot();
        let _ = system.run_until(&mut Play, Time::nes(120 * 24), &mut slot);
        // Bank 1 visible byte at $8100 is $41 -> matches compare -> patched to $EE.
        assert_eq!(system.peek_cpu(0x0020), 0xee);
        // Bank 2 visible byte at $8100 is $42 -> compare mismatch -> real $42 read.
        assert_eq!(system.peek_cpu(0x0021), 0x42);
        // 6-letter code has no compare -> patches $8101 in both Bank 1 and Bank 2.
        assert_eq!(system.peek_cpu(0x0022), 0xdd);
        assert_eq!(system.peek_cpu(0x0023), 0xdd);
        // Side-effect-free peek sees Bank 2's real ROM bytes.
        assert_eq!(system.peek_cpu(0x8100), 0x42);
        assert_eq!(system.peek_cpu(0x8101), 0x52);
    }

    #[test]
    fn ram_cheats_write_wram_mirrors_prg_ram_and_preserve_state_identity() {
        let mut config = NesConfig::ntsc();
        config.nrom_prg_ram = NromPrgRamPolicy::HeaderOnly;
        let rom_with_ram = nrom_cheat_rom(true);
        let mut system = System::<Nes>::nes_power_on(config, &rom_with_ram, INSTANCE).unwrap();
        assert_eq!(system.nes_prg_ram_range(), Some((0x6000, 0x7fff, 8192)));

        let id_before = system.nes_state_identity();
        let (mut scratch, mut cache) = system.hash_tools();
        let hash_before = system.state_hash(&mut scratch, &mut cache).unwrap();
        let mut slot = system.slot();
        system.save(&mut slot).unwrap();

        let gg = decode(CheatSystem::Nes, Kind::GameGenie, "SXIOPO").unwrap();
        let par_wram = decode(CheatSystem::Nes, Kind::Par, "000010AA").unwrap();
        let mirror_ram = decode(CheatSystem::Nes, Kind::Ram, "0811:BB").unwrap();
        let word_wram = decode(CheatSystem::Nes, Kind::Ram, "0012:3412").unwrap();
        let par_prg_ram = decode(CheatSystem::Nes, Kind::Par, "006005CC").unwrap();
        let bad_wram_word = Patch::RamWord {
            address: 0x07ff,
            value: 0xffff,
        };
        let bad_prg_word = Patch::RamWord {
            address: 0x7fff,
            value: 0xffff,
        };
        let patches = Patches::from_patches([
            gg,
            par_wram,
            mirror_ram,
            word_wram,
            par_prg_ram,
            bad_wram_word,
            bad_prg_word,
        ]);

        // Installing cheats does not change savestate identity or state hash.
        system.set_cheats(&patches);
        assert_eq!(system.nes_state_identity(), id_before);
        assert_eq!(
            system.state_hash(&mut scratch, &mut cache).unwrap(),
            hash_before
        );

        assert!(system.apply_cheat_ram(&patches));
        assert!(!system.apply_cheat_ram(&patches));
        assert_eq!(system.peek_cpu(0x0010), 0xaa);
        assert_eq!(system.peek_cpu(0x0011), 0xbb);
        assert_eq!(system.peek_cpu(0x0012), 0x12);
        assert_eq!(system.peek_cpu(0x0013), 0x34);
        assert_eq!(system.peek_cpu(0x6005), 0xcc);
        assert_eq!(system.peek_cpu(0x07ff), 0x00);
        assert_eq!(system.peek_cpu(0x0000), 0x00);
        assert_eq!(system.peek_cpu(0x7fff), 0x00);
        assert_eq!(system.peek_cpu(0x6000), 0x00);

        // Restoring a savestate reverts RAM while preserving installed cheats.
        system.load(&mut slot).unwrap();
        assert_eq!(system.peek_cpu(0x0010), 0x00);
        assert_eq!(system.peek_cpu(0x6005), 0x00);
        assert_eq!(system.cheats(), &patches);
        assert!(system.apply_cheat_ram(&patches));
        assert_eq!(system.peek_cpu(0x0010), 0xaa);

        // Without PRG-RAM, $6000 writes are a no-op.
        let rom_no_ram = nrom_cheat_rom(false);
        let mut no_ram = System::<Nes>::nes_power_on(config, &rom_no_ram, INSTANCE).unwrap();
        assert_eq!(no_ram.nes_prg_ram_range(), None);
        assert!(!no_ram.nes_has_banked_prg_ram());
        assert!(!no_ram.apply_cheat_ram(&Patches::from_patches([par_prg_ram])));
    }

    fn banked_ram_board_rom(mapper: u8, prg_ram_byte: u8) -> Vec<u8> {
        const PRG_LEN: usize = 32 * 1024;
        let mut rom = vec![0; 16 + PRG_LEN];
        rom[..4].copy_from_slice(b"NES\x1a");
        rom[4] = 2; // 32 KiB PRG (top 8 KiB fixed at $E000..=$FFFF on both MMC1 and FME-7)
        rom[6] = ((mapper & 0x0f) << 4) | 0x02; // battery flag set
        rom[7] = (mapper & 0xf0) | 0x08; // NES 2.0
        rom[10] = prg_ram_byte;
        rom[11] = 0x07; // 8 KiB CHR-RAM
        // $E000 (PRG offset 0x6000): LDA $E100; STA $0010; JMP $E006
        let code: [u8; 9] = [0xad, 0x00, 0xe1, 0x8d, 0x10, 0x00, 0x4c, 0x06, 0xe0];
        let fixed = 16 + 0x6000;
        rom[fixed..fixed + code.len()].copy_from_slice(&code);
        rom[fixed + 0x0100] = 0x44;
        rom[16 + PRG_LEN - 6..16 + PRG_LEN].copy_from_slice(&[0x06, 0xe0, 0x00, 0xe0, 0x06, 0xe0]);
        rom
    }

    #[test]
    fn banked_prg_ram_boards_refuse_prg_ram_writes_while_keeping_game_genie_and_wram() {
        let gg8 = top_cheats::nes_encode_game_genie_8(0xe100, 0xbb, 0x44).unwrap();
        let gg_patch = decode(
            CheatSystem::Nes,
            Kind::GameGenie,
            core::str::from_utf8(&gg8).unwrap(),
        )
        .unwrap();
        let par_wram = decode(CheatSystem::Nes, Kind::Par, "000020AA").unwrap();
        let par_prg = decode(CheatSystem::Nes, Kind::Par, "006005CC").unwrap();
        let prg_only = Patches::from_patches([par_prg]);
        let combined = Patches::from_patches([gg_patch, par_wram, par_prg]);

        // SOROM (mapper 1, 8 KiB NVRAM + 8 KiB RAM), SXROM (mapper 1, 32 KiB NVRAM),
        // and FME-7 (mapper 69, 32 KiB NVRAM and 8 KiB NVRAM) all fail closed on PRG-RAM.
        for (mapper, ram_byte) in [(1, 0x77), (1, 0x90), (69, 0x90), (69, 0x70)] {
            let rom = banked_ram_board_rom(mapper, ram_byte);
            let mut system =
                System::<Nes>::nes_power_on_ines(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
            assert!(system.nes_has_banked_prg_ram());
            assert_eq!(system.nes_prg_ram_range(), None);
            assert!(!system.apply_cheat_ram(&prg_only));
            assert!(
                system
                    .nes_battery_ram()
                    .unwrap()
                    .iter()
                    .all(|&byte| byte == 0)
            );

            // Game Genie + WRAM cheats continue to work without touching battery RAM.
            system.set_cheats(&combined);
            assert!(system.apply_cheat_ram(&combined));
            let mut slot = system.slot();
            let _ = system.run_until(&mut Play, Time::nes(80 * 24), &mut slot);
            assert_eq!(system.peek_cpu(0x0010), 0xbb);
            assert_eq!(system.peek_cpu(0x0020), 0xaa);
            assert_eq!(system.peek_cpu(0xe100), 0x44);
            assert!(
                system
                    .nes_battery_ram()
                    .unwrap()
                    .iter()
                    .all(|&byte| byte == 0)
            );
        }

        // Single-bank 8 KiB MMC1 (SNROM / Standard) still allows PRG-RAM cheats.
        let snrom = banked_ram_board_rom(1, 0x70);
        let mut single_bank =
            System::<Nes>::nes_power_on_ines(NesConfig::ntsc(), &snrom, INSTANCE).unwrap();
        assert!(!single_bank.nes_has_banked_prg_ram());
        assert_eq!(
            single_bank.nes_prg_ram_range(),
            Some((0x6000, 0x7fff, 8192))
        );
        assert!(single_bank.apply_cheat_ram(&prg_only));
        assert_eq!(single_bank.nes_battery_ram().unwrap()[5], 0xcc);
    }
}
