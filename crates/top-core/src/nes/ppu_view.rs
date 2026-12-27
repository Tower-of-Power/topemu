// SPDX-License-Identifier: MPL-2.0
//! Strictly peek-only NES PPU viewer snapshot and CHR bank map (`ADR-0029` §8).
//!
//! # Overview
//!
//! Captures the live PPU registers, scroll latches (`v`, `t`, `x`, `w`),
//! mapped pattern tables (`$0000–$1FFF`), logical nametables (`$2000–$2FFF`),
//! primary and secondary OAM, 32-byte palette RAM, active mirroring mode, and
//! cartridge CHR bank descriptors without mutating any machine or board state.
//!
//! # Guarantees
//!
//! 1. All reads borrow `&NesMachine` exclusively and route through `peek_ppu`,
//!    `peek_oam`, `peek_palette`, and `PpuRegs::peek_reg`. No `$2002` `VBlank`
//!    or `w` clear, no `$2007` buffer refill or `v` increment, no `MMC2`/`MMC4`
//!    tile-latch flip, and no `MMC3` `A12` filter edge occurs. \[1]
//! 2. `NesChrBankMap` derives the eight active 1 KiB CHR slot mappings from
//!    immutable cartridge latch snapshots (`save_state`) and chip lengths. \[2]
//! 3. Physical bank peeks (`peek_chr_bank`) serve any bank from installed
//!    CHR-RAM (`chr_ram_block`), all banks of 8 KiB NROM, and any currently
//!    mapped 1 KiB or 4 KiB bank of banked CHR-ROM cartridges.
//!
//! # Known unknowns
//!
//! None beyond the underlying board and PPU unknowns (`U-1110`–`U-1117`,
//! `U-1140`–`U-1147`). Unmapped physical CHR-ROM banks on multi-bank boards
//! remain unavailable until `top-cart` exposes a physical CHR-ROM slice.
//!
//! # References
//!
//! 1. `crates/top-core/src/nes/ppu_regs.rs:176-214`,
//!    `crates/top-core/src/nes/machine.rs:555-600`,
//!    `crates/top-core/src/nes/board.rs:299-307`.
//! 2. `crates/top-cart/src/nes/discrete.rs:281-395`,
//!    `crates/top-cart/src/nes/mmc1.rs:365-375`,
//!    `crates/top-cart/src/nes/mmc3.rs:378-386`,
//!    `crates/top-cart/src/nes/fme7.rs:316-320`,
//!    `crates/top-cart/src/nes/mmc24.rs:317-321`,
//!    `crates/top-cart/src/nes/vrc24.rs:313-325,379-384`,
//!    `crates/top-cart/src/nes/n163.rs:747-766`,
//!    `crates/top-cart/src/nes/vrc6.rs:637-659`,
//!    `crates/top-cart/src/nes/vrc7.rs:344-349`,
//!    `crates/top-cart/src/nes/mmc5.rs:815-820,983-996`.

use alloc::{boxed::Box, vec, vec::Vec};
use top_ppu::{
    FLAG_NMI_LOW, FLAG_OVERFLOW, FLAG_SPRITE0, FLAG_VBLANK, FLAG_W, PpuRevision, normalize_emphasis,
};
use top_time::NesTimingProfile;

use super::{DiscreteVariant, Mirroring, NesBoard, NesBoardTrait, NesMachine, NesRasterPosition};

const CHR_1K: usize = 1024;
const CHR_4K: usize = 4096;
const CHR_8K: usize = 8192;
const NAMETABLES_LEN: usize = 4096;

/// Target bank or pattern-table window for a peek-only CHR viewer read.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum NesChrBankSelect {
    /// Currently mapped PPU pattern table `0` (`$0000–$0FFF`) or `1` (`$1000–$1FFF`).
    MappedPatternTable(u8),
    /// Currently mapped 1 KiB PPU pattern slot `0..=7` (`$0000`, `$0400`, ..., `$1C00`).
    MappedSlot1k(u8),
    /// Physical 4 KiB CHR bank index (`0..total_4k_banks`).
    PhysicalBank4k(u16),
    /// Physical 1 KiB CHR bank index (`0..total_1k_banks`).
    PhysicalBank1k(u16),
}

/// Active cartridge CHR banking layout and per-slot physical 1 KiB bank indices.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesChrBankMap {
    /// `true` when the cartridge uses writable CHR-RAM, `false` for CHR-ROM.
    pub is_ram: bool,
    /// Total installed CHR-ROM or CHR-RAM bytes.
    pub total_bytes: usize,
    /// Active mapper CHR banking granularity in bytes (`1024`, `4096`, or `8192`).
    pub bank_size_bytes: usize,
    /// Total physical 1 KiB CHR banks installed on the cartridge.
    pub total_1k_banks: u16,
    /// Physical 1 KiB bank mapped at each PPU `$0400` window (`$0000`..=`$1C00`).
    pub mapped_1k_banks: [u16; 8],
    /// `true` when every physical bank is readable peek-only without bank changes.
    pub all_physical_banks_readable: bool,
}

impl NesChrBankMap {
    /// Sentinel bit set in [`Self::mapped_1k_banks`] when a pattern-table slot
    /// maps console CIRAM (`CIRAM_SLOT_BASE | page`, `page` in `0..=1`, as on
    /// Namco 163) instead of cartridge CHR-ROM or CHR-RAM.
    pub const CIRAM_SLOT_BASE: u16 = 0x8000;

    #[cfg(test)]
    const STAND_IN: Self = Self {
        is_ram: false,
        total_bytes: CHR_8K,
        bank_size_bytes: CHR_8K,
        total_1k_banks: 8,
        mapped_1k_banks: [0, 1, 2, 3, 4, 5, 6, 7],
        all_physical_banks_readable: true,
    };

    const fn fixed_8k(is_ram: bool) -> Self {
        Self {
            is_ram,
            total_bytes: CHR_8K,
            bank_size_bytes: CHR_8K,
            total_1k_banks: 8,
            mapped_1k_banks: [0, 1, 2, 3, 4, 5, 6, 7],
            all_physical_banks_readable: true,
        }
    }

    /// Number of physical 4 KiB CHR banks installed on the cartridge.
    #[must_use]
    pub const fn total_4k_banks(&self) -> u16 {
        self.total_1k_banks / 4
    }
}

/// Complete, immutable, peek-only snapshot of live NES PPU and CHR state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NesPpuSnapshot {
    /// `PPUCTRL` (`$2000`) register latch.
    pub ctrl: u8,
    /// `PPUMASK` (`$2001`) register latch.
    pub mask: u8,
    /// Side-effect-free peek of `PPUSTATUS` (`$2002`).
    pub status: u8,
    /// `OAMADDR` (`$2003`) register latch.
    pub oam_addr: u8,
    /// 15-bit current VRAM address / active scroll (`v`).
    pub v: u16,
    /// 15-bit temporary VRAM address / scroll origin (`t`).
    pub t: u16,
    /// 3-bit fine horizontal scroll (`x`, `0..=7`).
    pub fine_x: u8,
    /// Raw `top_ppu::PpuState::flags` bitfield.
    pub ppu_flags: u8,
    /// Internal `$2007` `PPUDATA` read buffer.
    pub read_buffer: u8,
    /// Current PPU raster position and frame counter.
    pub raster: NesRasterPosition,
    /// Active regional timing profile (`Ntsc`, `Pal`, or `Dendy`).
    pub timing: NesTimingProfile,
    /// Active PPU silicon revision (`Rp2c02g`, `Rp2c07`, or `Ua6538`).
    pub revision: PpuRevision,
    /// Active cartridge nametable mirroring mode.
    pub mirroring: Mirroring,
    /// Active sprites evaluated into secondary OAM for the current scanline (`0..=8`).
    pub active_sprite_count: u8,
    /// Active CHR banking geometry and 1 KiB slot assignments.
    pub chr_map: NesChrBankMap,
    /// Currently mapped PPU pattern tables `$0000–$1FFF`.
    pub pattern_tables: Box<[u8; CHR_8K]>,
    /// Currently mapped logical nametables `$2000–$2FFF`.
    pub nametables: Box<[u8; NAMETABLES_LEN]>,
    /// Primary OAM (`256` bytes, attribute bits `4:2` masked).
    pub oam: [u8; 256],
    /// Secondary OAM (`32` bytes).
    pub secondary_oam: [u8; 32],
    /// Palette RAM (`32` bytes, hardware mirrors `$3F10/$14/$18/$1C` resolved, 6-bit masked).
    pub palette: [u8; 32],
}

impl NesPpuSnapshot {
    /// Shared `$2005`/`$2006` write toggle (`w`).
    #[must_use]
    pub const fn write_toggle(&self) -> bool {
        (self.ppu_flags & FLAG_W) != 0
    }

    /// Current `PPUSTATUS.7` (`VBlank`) flag.
    #[must_use]
    pub const fn vblank(&self) -> bool {
        (self.ppu_flags & FLAG_VBLANK) != 0
    }

    /// Current `PPUSTATUS.6` (sprite-zero hit) flag.
    #[must_use]
    pub const fn sprite0_hit(&self) -> bool {
        (self.ppu_flags & FLAG_SPRITE0) != 0
    }

    /// Current `PPUSTATUS.5` (sprite overflow) flag.
    #[must_use]
    pub const fn sprite_overflow(&self) -> bool {
        (self.ppu_flags & FLAG_OVERFLOW) != 0
    }

    /// Current `/NMI` output line driven by the PPU.
    #[must_use]
    pub const fn nmi_low(&self) -> bool {
        (self.ppu_flags & FLAG_NMI_LOW) != 0
    }

    /// Whether `PPUMASK.0` grayscale colour masking (`& $30`) is enabled.
    #[must_use]
    pub const fn grayscale(&self) -> bool {
        (self.mask & 0x01) != 0
    }

    /// Whether `PPUCTRL.5` selects 8×16 sprites (`true`) or 8×8 sprites (`false`).
    #[must_use]
    pub const fn sprite_8x16(&self) -> bool {
        (self.ctrl & 0x20) != 0
    }

    /// Active sprite height in scanlines (`8` or `16`).
    #[must_use]
    pub const fn sprite_height(&self) -> u8 {
        if self.sprite_8x16() { 16 } else { 8 }
    }

    /// Background pattern table base address (`$0000` or `$1000`).
    #[must_use]
    pub const fn bg_pattern_base(&self) -> u16 {
        if (self.ctrl & 0x10) != 0 {
            0x1000
        } else {
            0x0000
        }
    }

    /// 8×8 sprite pattern table base address (`$0000` or `$1000`, ignored in 8×16 mode).
    #[must_use]
    pub const fn sprite_pattern_base(&self) -> u16 {
        if (self.ctrl & 0x08) != 0 {
            0x1000
        } else {
            0x0000
        }
    }

    /// Canonical logical 3-bit `(R, G, B)` emphasis mask (`bit 0 = Red`,
    /// `bit 1 = Green`, `bit 2 = Blue`), normalized for `RP2C07`/`UA6538` swap.
    #[must_use]
    pub const fn emphasis_rgb(&self) -> u8 {
        normalize_emphasis(self.mask, self.revision)
    }

    /// Physical 1 KiB nametable page (`0..=3`) backing each logical nametable
    /// (`$2000`, `$2400`, `$2800`, `$2C00`) under [`Self::mirroring`].
    #[must_use]
    pub const fn physical_nametable_pages(&self) -> [u8; 4] {
        physical_nametable_pages(self.mirroring)
    }
}

/// Map a [`Mirroring`] mode onto the physical 1 KiB page backing each logical
/// nametable (`$2000`, `$2400`, `$2800`, `$2C00`).
#[must_use]
pub const fn physical_nametable_pages(mirroring: Mirroring) -> [u8; 4] {
    match mirroring {
        Mirroring::Horizontal => [0, 0, 1, 1],
        Mirroring::Vertical => [0, 1, 0, 1],
        Mirroring::FourScreen => [0, 1, 2, 3],
        Mirroring::OneScreenLow => [0, 0, 0, 0],
        Mirroring::OneScreenHigh => [1, 1, 1, 1],
    }
}

/// Capture a strictly peek-only snapshot of live PPU registers, memory, and
/// CHR bank mappings.
#[must_use]
pub(super) fn capture(machine: &NesMachine) -> NesPpuSnapshot {
    let timing = machine.config.profile.timing();
    let revision = PpuRevision::from_timing(timing);
    let state = &machine.ppu.state;
    let chr_map = chr_bank_map(machine);

    let mut pattern_tables = Box::new([0u8; CHR_8K]);
    for (idx, byte) in pattern_tables.iter_mut().enumerate() {
        let addr = u16::try_from(idx).unwrap_or(0);
        *byte = machine.peek_ppu(addr);
    }

    let mut nametables = Box::new([0u8; NAMETABLES_LEN]);
    for (idx, byte) in nametables.iter_mut().enumerate() {
        let addr = 0x2000 | u16::try_from(idx).unwrap_or(0);
        *byte = machine.peek_ppu(addr);
    }

    let oam = core::array::from_fn(|idx| machine.peek_oam(u8::try_from(idx).unwrap_or(0)));
    let palette = core::array::from_fn(|idx| machine.peek_palette(u8::try_from(idx).unwrap_or(0)));

    NesPpuSnapshot {
        ctrl: state.ctrl,
        mask: state.mask,
        status: machine.ppu.peek_reg(0x2002),
        oam_addr: state.oam_addr,
        v: state.v,
        t: state.t,
        fine_x: state.fine_x,
        ppu_flags: state.flags,
        read_buffer: state.read_buffer,
        raster: machine.raster_position(),
        timing,
        revision,
        mirroring: machine.cart.mirroring(),
        active_sprite_count: state.active_sprite_count,
        chr_map,
        pattern_tables,
        nametables,
        oam,
        secondary_oam: state.secondary_oam,
        palette,
    }
}

/// Inspect active cartridge CHR banking metadata strictly peek-only.
#[must_use]
pub(super) fn chr_bank_map(machine: &NesMachine) -> NesChrBankMap {
    let is_ram = machine.cart.chr_ram_len() != 0;
    let total_bytes = if is_ram {
        machine.cart.chr_ram_len()
    } else {
        machine.cart.chr_len()
    };
    let total_1k = (total_bytes / CHR_1K).max(1);
    let total_1k_u16 = u16::try_from(total_1k).unwrap_or(u16::MAX);
    let all_readable = is_ram || total_bytes <= CHR_8K;

    let (bank_size_bytes, mapped_1k_banks) = match &machine.cart {
        NesBoard::Nrom(board) => return NesChrBankMap::fixed_8k(board.has_chr_ram()),
        NesBoard::Fds(_) => return NesChrBankMap::fixed_8k(true),
        NesBoard::Discrete(board) => discrete_chr_map(board, total_1k),
        NesBoard::Mmc1(board) => mmc1_chr_map(board, total_1k),
        NesBoard::Mmc3(board) => (CHR_1K, mmc3_chr_map(board, total_1k)),
        NesBoard::Fme7(board) => (CHR_1K, fme7_chr_map(board, total_1k)),
        NesBoard::Mmc24(board) => (CHR_4K, mmc24_chr_map(board, total_1k)),
        NesBoard::Vrc24(board) => (CHR_1K, vrc24_chr_map(board, total_1k)),
        NesBoard::N163(board) => (CHR_1K, n163_chr_map(board, total_1k)),
        NesBoard::Vrc6(board) => (CHR_1K, vrc6_chr_map(board, total_1k)),
        NesBoard::Vrc7(board) => (CHR_1K, vrc7_chr_map(board, total_1k)),
        NesBoard::Mmc5(board) => mmc5_chr_map(board, total_1k),
        NesBoard::Tier2(board) => return tier2_chr_map(board),
        #[cfg(test)]
        NesBoard::StandInMmc3(_) | NesBoard::StandInMmc5(_) | NesBoard::StandInFds(_) => {
            return NesChrBankMap::STAND_IN;
        }
    };

    NesChrBankMap {
        is_ram,
        total_bytes,
        bank_size_bytes,
        total_1k_banks: total_1k_u16,
        mapped_1k_banks,
        all_physical_banks_readable: all_readable,
    }
}

fn tier2_chr_map(board: &top_cart::nes::tier2::Tier2Board) -> NesChrBankMap {
    let rom = board.chr_len();
    let total_bytes = rom + board.chr_ram_block().map_or(0, top_state::MemBlock::len);
    NesChrBankMap {
        is_ram: rom == 0,
        total_bytes,
        bank_size_bytes: board.chr_bank_size(),
        total_1k_banks: u16::try_from(total_bytes / CHR_1K).unwrap_or(u16::MAX),
        mapped_1k_banks: core::array::from_fn(|slot| {
            let addr = u16::try_from(slot * CHR_1K).unwrap_or(0);
            if let Some(offset) = board.wired_ciram_offset(addr) {
                return NesChrBankMap::CIRAM_SLOT_BASE | u16::from(offset >= CHR_1K);
            }
            board.mapped_chr_page(addr).unwrap_or(u16::MAX)
        }),
        all_physical_banks_readable: true,
    }
}

fn discrete_chr_map(board: &super::DiscreteBoard, total_1k: usize) -> (usize, [u16; 8]) {
    let state = board.save_state();
    let nina001 = board.board_identity_bytes()[4] == DiscreteVariant::Nina001 as u8;
    if nina001 {
        (
            CHR_4K,
            map_two_4k(
                usize::from(state.chr_bank_0),
                usize::from(state.chr_bank_1),
                total_1k,
            ),
        )
    } else {
        (CHR_8K, map_one_8k(usize::from(state.chr_bank_0), total_1k))
    }
}

fn mmc1_chr_map(board: &super::Mmc1Board, total_1k: usize) -> (usize, [u16; 8]) {
    let state = board.save_state();
    if (state.control & 0x10) != 0 {
        (
            CHR_4K,
            map_two_4k(
                usize::from(state.chr[0]),
                usize::from(state.chr[1]),
                total_1k,
            ),
        )
    } else {
        let base_4k = usize::from(state.chr[0] & 0x1e);
        (CHR_8K, map_two_4k(base_4k, base_4k + 1, total_1k))
    }
}

fn mmc3_chr_map(board: &super::Mmc3Board, total_1k: usize) -> [u16; 8] {
    let state = board.save_state();
    let invert = usize::from((state.select & 0x80) >> 5);
    core::array::from_fn(|slot| {
        let eff = slot ^ invert;
        let raw = if eff < 4 {
            usize::from(state.banks[eff / 2]) + (eff & 1)
        } else {
            usize::from(state.banks[eff - 2])
        };
        wrap_1k_bank(raw, total_1k)
    })
}

fn fme7_chr_map(board: &super::Fme7Board, total_1k: usize) -> [u16; 8] {
    let state = board.save_state();
    core::array::from_fn(|slot| wrap_1k_bank(usize::from(state.chr_banks[slot]), total_1k))
}

fn mmc24_chr_map(board: &super::Mmc24Board, total_1k: usize) -> [u16; 8] {
    let state = board.save_state();
    let lo = usize::from(state.chr_banks[usize::from(state.latch_fe[0])]);
    let hi = usize::from(state.chr_banks[2 + usize::from(state.latch_fe[1])]);
    map_two_4k(lo, hi, total_1k)
}

fn vrc24_chr_map(board: &super::Vrc24Board, total_1k: usize) -> [u16; 8] {
    let state = board.save_state();
    let shift = board.board_identity_bytes()[7];
    core::array::from_fn(|slot| wrap_1k_bank(usize::from(state.chr_banks[slot] >> shift), total_1k))
}

fn n163_chr_map(board: &super::N163Board, total_1k: usize) -> [u16; 8] {
    let state = board.save_state();
    core::array::from_fn(|slot| {
        let bank = state.chr_banks[slot];
        let disable_bit = if slot < 4 { 1 } else { 2 };
        if bank >= 0xe0 && (state.ciram_disable & disable_bit) == 0 {
            NesChrBankMap::CIRAM_SLOT_BASE | u16::from(bank & 1)
        } else {
            wrap_1k_bank(usize::from(bank), total_1k)
        }
    })
}

fn vrc6_chr_map(board: &super::Vrc6Board, total_1k: usize) -> [u16; 8] {
    let state = board.save_state();
    let regs = &state.chr_banks;
    let pair_bit = (state.ppu_mode & 0x20) != 0;
    let pair = |reg: u8, upper: bool| {
        if pair_bit {
            if upper { reg | 1 } else { reg & !1 }
        } else {
            reg
        }
    };
    core::array::from_fn(|slot| {
        let bank = match state.ppu_mode & 0x03 {
            0 => regs[slot],
            1 => pair(regs[slot >> 1], (slot & 1) != 0),
            _ => {
                if slot < 4 {
                    regs[slot]
                } else {
                    pair(regs[4 + ((slot - 4) >> 1)], (slot & 1) != 0)
                }
            }
        };
        wrap_1k_bank(usize::from(bank), total_1k)
    })
}

fn vrc7_chr_map(board: &super::Vrc7Board, total_1k: usize) -> [u16; 8] {
    let state = board.save_state();
    core::array::from_fn(|slot| wrap_1k_bank(usize::from(state.chr_banks[slot]), total_1k))
}

fn mmc5_chr_map(board: &super::Mmc5Board, total_1k: usize) -> (usize, [u16; 8]) {
    let state = board.save_state();
    let bank_size = CHR_8K >> (state.chr_mode & 3);
    let banks = core::array::from_fn(|slot| wrap_1k_bank(board.peek_chr_1k_bank(slot), total_1k));
    (bank_size, banks)
}

/// Peek raw CHR pattern bytes (`4096` for 4 KiB selections, `1024` for 1 KiB
/// selections) without touching any mapper latches or filters.
#[must_use]
pub(super) fn peek_chr_bank(machine: &NesMachine, select: NesChrBankSelect) -> Option<Vec<u8>> {
    match select {
        NesChrBankSelect::MappedPatternTable(table) if table < 2 => {
            let base = u16::from(table) << 12;
            Some(peek_ppu_range(machine, base, CHR_4K))
        }
        NesChrBankSelect::MappedSlot1k(slot) if slot < 8 => {
            let base = u16::from(slot) << 10;
            Some(peek_ppu_range(machine, base, CHR_1K))
        }
        NesChrBankSelect::PhysicalBank1k(bank) => peek_physical_1k(machine, bank),
        NesChrBankSelect::PhysicalBank4k(bank) => peek_physical_4k(machine, bank),
        NesChrBankSelect::MappedPatternTable(_) | NesChrBankSelect::MappedSlot1k(_) => None,
    }
}

fn peek_physical_1k(machine: &NesMachine, bank: u16) -> Option<Vec<u8>> {
    let map = chr_bank_map(machine);
    if bank >= map.total_1k_banks {
        return None;
    }
    if let NesBoard::Tier2(board) = &machine.cart {
        let start = usize::from(bank) * CHR_1K;
        return (start..start + CHR_1K)
            .map(|offset| board.physical_chr_byte(offset))
            .collect();
    }
    if let Some(ram) = machine.cart.chr_ram_block() {
        let start = usize::from(bank) * CHR_1K;
        return ram.bytes().get(start..start + CHR_1K).map(Vec::from);
    }
    let slot = map
        .mapped_1k_banks
        .iter()
        .position(|&mapped| mapped == bank)?;
    let base = u16::try_from(slot * CHR_1K).ok()?;
    Some(peek_ppu_range(machine, base, CHR_1K))
}

fn peek_physical_4k(machine: &NesMachine, bank: u16) -> Option<Vec<u8>> {
    let map = chr_bank_map(machine);
    if bank >= map.total_4k_banks() {
        return None;
    }
    if let NesBoard::Tier2(board) = &machine.cart {
        let start = usize::from(bank) * CHR_4K;
        return (start..start + CHR_4K)
            .map(|offset| board.physical_chr_byte(offset))
            .collect();
    }
    if let Some(ram) = machine.cart.chr_ram_block() {
        let start = usize::from(bank) * CHR_4K;
        return ram.bytes().get(start..start + CHR_4K).map(Vec::from);
    }
    let first_1k = bank.checked_mul(4)?;
    let mut out = vec![0u8; CHR_4K];
    for sub in 0..4u16 {
        let target = first_1k.checked_add(sub)?;
        let slot = map
            .mapped_1k_banks
            .iter()
            .position(|&mapped| mapped == target)?;
        let base = u16::try_from(slot * CHR_1K).ok()?;
        let dst = usize::from(sub) * CHR_1K;
        for offset in 0..CHR_1K {
            let addr = base + u16::try_from(offset).unwrap_or(0);
            out[dst + offset] = machine.peek_ppu(addr);
        }
    }
    Some(out)
}

fn peek_ppu_range(machine: &NesMachine, base: u16, len: usize) -> Vec<u8> {
    let mut out = vec![0u8; len];
    for (offset, byte) in out.iter_mut().enumerate() {
        let addr = base + u16::try_from(offset).unwrap_or(0);
        *byte = machine.peek_ppu(addr);
    }
    out
}

fn wrap_1k_bank(raw: usize, total_1k: usize) -> u16 {
    u16::try_from(raw % total_1k).unwrap_or(0)
}

fn map_one_8k(bank_8k: usize, total_1k: usize) -> [u16; 8] {
    let base = bank_8k * 8;
    core::array::from_fn(|slot| wrap_1k_bank(base + slot, total_1k))
}

fn map_two_4k(bank_lo: usize, bank_hi: usize, total_1k: usize) -> [u16; 8] {
    let lo = bank_lo * 4;
    let hi = bank_hi * 4;
    core::array::from_fn(|slot| {
        if slot < 4 {
            wrap_1k_bank(lo + slot, total_1k)
        } else {
            wrap_1k_bank(hi + (slot - 4), total_1k)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::super::{
        Mmc3Board, Mmc3Config, Mmc3Revision, Mmc5Board, Mmc5Config, Mmc5Revision, Mmc24Board,
        Mmc24Config, Mmc24Variant, N163AudioLevel, N163Board, N163Config, Nes, NesBootMedia,
        NesConfig, Vrc6Board, Vrc6Config, Vrc6Variant, Vrc7Board, Vrc7Config, Vrc7Variant,
        Vrc24Board, Vrc24Config, Vrc24Variant,
    };
    use super::super::{prelude::*, tests::tamper};
    use super::*;
    use crate::System;
    use core::num::NonZeroU64;

    fn ines_rom(mapper: u8, prg_16k: u8, chr_8k: u8, flags6: u8) -> Vec<u8> {
        let prg_len = usize::from(prg_16k) * 0x4000;
        let chr_len = usize::from(chr_8k) * 0x2000;
        let mut rom = vec![0u8; 16 + prg_len + chr_len];
        rom[..4].copy_from_slice(b"NES\x1a");
        rom[4] = prg_16k;
        rom[5] = chr_8k;
        rom[6] = (mapper << 4) | (flags6 & 0x0f);
        rom[7] = mapper & 0xf0;
        rom[16..16 + prg_len].fill(0xff);
        rom[16..19].copy_from_slice(&[0x4c, 0x00, 0x80]);
        let vec_base = 16 + prg_len - 4;
        rom[vec_base..vec_base + 2].copy_from_slice(&[0x00, 0x80]);
        for bank in 0..chr_len / CHR_1K {
            let tag = u8::try_from(bank + 1).unwrap_or(0xff);
            rom[16 + prg_len + bank * CHR_1K] = tag;
        }
        rom
    }

    fn mmc3_test_system() -> System<Nes> {
        let mut prg = vec![0xeau8; 0x8000];
        prg[..3].copy_from_slice(&[0x4c, 0x00, 0x80]);
        prg[0x7ffc..0x7ffe].copy_from_slice(&[0x00, 0x80]);
        let mut chr = vec![0u8; 16 * CHR_1K];
        for bank in 0..16usize {
            chr[bank * CHR_1K] = u8::try_from(0xa0 + bank).unwrap_or(0);
        }
        let board = Mmc3Board::new(
            prg.into_boxed_slice(),
            chr.into_boxed_slice(),
            Mmc3Config {
                revision: Mmc3Revision::Standard,
                mirroring: Mirroring::Vertical,
                prg_ram_len: 0,
                chr_ram_len: 0,
                prg_battery: false,
                chr_battery: false,
                payload_sha256: [0x11; 32],
            },
            None,
        )
        .unwrap();
        let mut system = System::<Nes>::nes_power_on_board_media(
            NesConfig::ntsc(),
            NesBoard::Mmc3(board),
            NesBootMedia {
                patch_digests: &[],
                battery_ram: None,
                tape: None,
            },
            NonZeroU64::MIN,
        )
        .unwrap();
        tamper(&mut system, |m| {
            m.cart.write_cpu(0x8000, 0x80, 0);
            m.cart.write_cpu(0x8001, 0x02, 1); // R0 -> banks 2, 3 at $1000..$17FF
            m.cart.write_cpu(0x8000, 0x81, 2);
            m.cart.write_cpu(0x8001, 0x06, 3); // R1 -> banks 6, 7 at $1800..$1FFF
            m.cart.write_cpu(0x8000, 0x82, 4);
            m.cart.write_cpu(0x8001, 0x0a, 5); // R2 -> bank 10 at $0000..$03FF
            m.cart.write_cpu(0xc000, 0x01, 6);
            m.cart.write_cpu(0xc001, 0x00, 7);
            m.cart.write_cpu(0xe001, 0x00, 8);
            m.cart.observe_ppu_addr(0x0000, 9);
            m.cart.tick_m2(10);
            m.cart.tick_m2(11);
            m.cart.tick_m2(12);
            m.ppu.state.flags |= FLAG_VBLANK | FLAG_W;
            m.ppu.state.read_buffer = 0x5c;
        });
        system
    }

    #[test]
    fn ppu_snapshot_and_chr_peeks_preserve_state_hash_and_mmc3_filter() {
        let mut system = mmc3_test_system();
        let (mut scratch, mut cache) = system.hash_tools();
        let before_hash = system.state_hash(&mut scratch, &mut cache).unwrap();
        let before_mmc3 = system.machine().cart.save_state().mmc3;
        let before_ppu = system.machine().ppu.state;

        let view = system.nes_debug_view();
        let snap = view.ppu_snapshot();
        assert_eq!(snap.chr_map.bank_size_bytes, CHR_1K);
        assert_eq!(snap.chr_map.total_1k_banks, 16);
        assert_eq!(snap.chr_map.mapped_1k_banks[0], 10);
        assert_eq!(snap.chr_map.mapped_1k_banks[4], 2);
        assert_eq!(snap.chr_map.mapped_1k_banks[5], 3);
        assert_eq!(snap.chr_map.mapped_1k_banks[6], 6);
        assert_eq!(snap.chr_map.mapped_1k_banks[7], 7);
        assert_eq!(snap.pattern_tables[0], 0xaa);
        assert_eq!(snap.pattern_tables[4 * CHR_1K], 0xa2);
        assert!(snap.vblank());
        assert!(snap.write_toggle());
        assert_eq!(snap.read_buffer, 0x5c);

        // Currently mapped physical bank 10 is readable; unmapped bank 15 is None.
        let bank10 = view
            .peek_chr_bank(NesChrBankSelect::PhysicalBank1k(10))
            .unwrap();
        assert_eq!(bank10[0], 0xaa);
        assert!(
            view.peek_chr_bank(NesChrBankSelect::PhysicalBank1k(15))
                .is_none()
        );
        assert!(
            view.peek_chr_bank(NesChrBankSelect::MappedPatternTable(0))
                .is_some()
        );
        assert!(
            view.peek_chr_bank(NesChrBankSelect::MappedPatternTable(1))
                .is_some()
        );

        let after_hash = system.state_hash(&mut scratch, &mut cache).unwrap();
        assert_eq!(before_hash, after_hash);
        assert_eq!(system.machine().cart.save_state().mmc3, before_mmc3);
        assert_eq!(system.machine().ppu.state, before_ppu);
    }

    #[test]
    fn chr_bank_map_reports_cnrom_and_fme7_banks_and_physical_pages() {
        // CNROM (mapper 3) with 2 × 8 KiB CHR-ROM banks.
        let cnrom = ines_rom(3, 2, 2, 0x01);
        let mut system =
            System::<Nes>::nes_power_on_ines(NesConfig::ntsc(), &cnrom, NonZeroU64::MIN).unwrap();
        // Write at $8003 where PRG-ROM is $FF so bus-conflict AND preserves $01.
        tamper(&mut system, |m| m.cart.write_cpu(0x8003, 0x01, 0));
        let snap = system.nes_debug_view().ppu_snapshot();
        assert_eq!(snap.mirroring, Mirroring::Vertical);
        assert_eq!(snap.physical_nametable_pages(), [0, 1, 0, 1]);
        assert_eq!(snap.chr_map.bank_size_bytes, CHR_8K);
        assert_eq!(snap.chr_map.mapped_1k_banks, [8, 9, 10, 11, 12, 13, 14, 15]);
        assert_eq!(snap.pattern_tables[0], 9);

        // FME-7 (mapper 69) with 16 × 1 KiB CHR-ROM banks and single-screen high mirroring.
        let fme7 = ines_rom(69, 4, 2, 0x00);
        let mut system =
            System::<Nes>::nes_power_on_ines(NesConfig::ntsc(), &fme7, NonZeroU64::MIN).unwrap();
        tamper(&mut system, |m| {
            let cart = &mut m.cart;
            cart.write_cpu(0x8000, 0x00, 0);
            cart.write_cpu(0xa000, 0x0d, 1);
            cart.write_cpu(0x8000, 0x0c, 2);
            cart.write_cpu(0xa000, 0x03, 3); // OneScreenHigh
        });
        let snap = system.nes_debug_view().ppu_snapshot();
        assert_eq!(snap.mirroring, Mirroring::OneScreenHigh);
        assert_eq!(snap.physical_nametable_pages(), [1, 1, 1, 1]);
        assert_eq!(snap.chr_map.bank_size_bytes, CHR_1K);
        assert_eq!(snap.chr_map.mapped_1k_banks[0], 13);
        assert_eq!(snap.pattern_tables[0], 14);
    }

    fn mmc2_test_system() -> System<Nes> {
        let mut prg = vec![0xeau8; 0x2_0000];
        prg[..3].copy_from_slice(&[0x4c, 0x00, 0x80]);
        prg[0x1_fffc..0x1_fffe].copy_from_slice(&[0x00, 0x80]);
        let mut chr = vec![0u8; 32 * CHR_1K];
        for bank in 0..32usize {
            chr[bank * CHR_1K] = u8::try_from(0x10 + bank).unwrap_or(0);
        }
        let board = Mmc24Board::new(
            prg.into_boxed_slice(),
            chr.into_boxed_slice(),
            Mmc24Config {
                variant: Mmc24Variant::Mmc2,
                mirroring: Mirroring::Vertical,
                prg_ram_len: 0,
                battery: false,
                payload_sha256: [0x22; 32],
            },
            None,
        )
        .unwrap();
        let mut system = System::<Nes>::nes_power_on_board_media(
            NesConfig::ntsc(),
            NesBoard::Mmc24(board),
            NesBootMedia {
                patch_digests: &[],
                battery_ram: None,
                tape: None,
            },
            NonZeroU64::MIN,
        )
        .unwrap();
        tamper(&mut system, |m| {
            let cart = &mut m.cart;
            cart.write_cpu(0xb000, 1, 0); // lower FD -> 4 KiB bank 1 (1 KiB 4..8)
            cart.write_cpu(0xc000, 3, 1); // lower FE -> 4 KiB bank 3 (1 KiB 12..16)
            cart.write_cpu(0xd000, 5, 2); // upper FD -> 4 KiB bank 5 (1 KiB 20..24)
            cart.write_cpu(0xe000, 7, 3); // upper FE -> 4 KiB bank 7 (1 KiB 28..32)
        });
        system
    }

    #[test]
    fn mmc24_ppu_snapshot_tracks_latches_without_clocking_fd_or_fe() {
        let mut system = mmc2_test_system();
        let (mut scratch, mut cache) = system.hash_tools();
        let before_hash = system.state_hash(&mut scratch, &mut cache).unwrap();
        let before_mmc24 = system.machine().cart.save_state().mmc24;
        assert_eq!(before_mmc24.latch_fe, [true, true]);

        // Full snapshot reads $0FD8/$0FE8/$1FD8..$1FEF via peek_ppu only.
        let view = system.nes_debug_view();
        let snap = view.ppu_snapshot();
        assert_eq!(snap.chr_map.bank_size_bytes, CHR_4K);
        assert_eq!(snap.chr_map.total_1k_banks, 32);
        assert_eq!(
            snap.chr_map.mapped_1k_banks,
            [12, 13, 14, 15, 28, 29, 30, 31]
        );
        assert_eq!(snap.pattern_tables[0], 0x1c);
        assert_eq!(snap.pattern_tables[CHR_4K], 0x2c);
        assert_eq!(
            view.peek_chr_bank(NesChrBankSelect::PhysicalBank4k(3))
                .unwrap()[0],
            0x1c
        );
        assert!(
            view.peek_chr_bank(NesChrBankSelect::PhysicalBank4k(0))
                .is_none()
        );
        assert_eq!(system.machine().cart.save_state().mmc24, before_mmc24);
        assert_eq!(
            system.state_hash(&mut scratch, &mut cache).unwrap(),
            before_hash
        );

        // A live PPU read at $0FD8 flips only the lower latch to FD; peeking $0FE8 keeps it FD.
        let _ = tamper(&mut system, |m| m.cart.read_ppu(0x0fd8, &[0; 2048], 4));
        let after_flip_hash = system.state_hash(&mut scratch, &mut cache).unwrap();
        let after_flip_state = system.machine().cart.save_state().mmc24;
        assert_eq!(after_flip_state.latch_fe, [false, true]);
        let flipped = system.nes_debug_view().ppu_snapshot();
        assert_eq!(
            flipped.chr_map.mapped_1k_banks,
            [4, 5, 6, 7, 28, 29, 30, 31]
        );
        assert_eq!(flipped.pattern_tables[0], 0x14);
        assert_eq!(system.machine().cart.save_state().mmc24, after_flip_state);
        assert_eq!(
            system.state_hash(&mut scratch, &mut cache).unwrap(),
            after_flip_hash
        );
    }

    fn vrc24_test_system(variant: Vrc24Variant) -> System<Nes> {
        let mut prg = vec![0xeau8; 0x8000];
        prg[..3].copy_from_slice(&[0x4c, 0x00, 0x80]);
        prg[0x7ffc..0x7ffe].copy_from_slice(&[0x00, 0x80]);
        let mut chr = vec![0u8; 16 * CHR_1K];
        for bank in 0..16usize {
            chr[bank * CHR_1K] = u8::try_from(0x20 + bank).unwrap_or(0);
        }
        let board = Vrc24Board::new(
            prg.into_boxed_slice(),
            chr.into_boxed_slice(),
            Vrc24Config {
                variant,
                mirroring: Mirroring::Vertical,
                prg_ram_len: 0,
                chr_ram_len: 0,
                battery: false,
                payload_sha256: [0x33; 32],
            },
            None,
        )
        .unwrap();
        System::<Nes>::nes_power_on_board_media(
            NesConfig::ntsc(),
            NesBoard::Vrc24(board),
            NesBootMedia {
                patch_digests: &[],
                battery_ram: None,
                tape: None,
            },
            NonZeroU64::MIN,
        )
        .unwrap()
    }

    #[test]
    fn vrc24_chr_bank_map_applies_vrc2a_shift_and_preserves_state_hash() {
        // VRC2a (mapper 22): pin masks [A0=0x02, A1=0x01], CHR selectors shift right by 1.
        let mut vrc2a = vrc24_test_system(Vrc24Variant::Vrc2a);
        tamper(&mut vrc2a, |m| {
            let cart = &mut m.cart;
            cart.write_cpu(0xb000, 0x06, 0); // bank 0 low = 6 -> 6 >> 1 = 3
            cart.write_cpu(0xb002, 0x00, 1); // bank 0 high = 0
            cart.write_cpu(0xb001, 0x0b, 2); // bank 1 low = 11 -> 11 >> 1 = 5
            cart.write_cpu(0xb003, 0x00, 3); // bank 1 high = 0
        });
        let (mut scratch, mut cache) = vrc2a.hash_tools();
        let before_hash = vrc2a.state_hash(&mut scratch, &mut cache).unwrap();
        let view = vrc2a.nes_debug_view();
        let snap = view.ppu_snapshot();
        assert_eq!(snap.chr_map.bank_size_bytes, CHR_1K);
        assert_eq!(snap.chr_map.mapped_1k_banks[0], 3);
        assert_eq!(snap.chr_map.mapped_1k_banks[1], 5);
        assert_eq!(snap.pattern_tables[0], 0x23);
        assert_eq!(snap.pattern_tables[CHR_1K], 0x25);
        assert_eq!(
            view.peek_chr_bank(NesChrBankSelect::PhysicalBank1k(5))
                .unwrap()[0],
            0x25
        );
        assert_eq!(
            vrc2a.state_hash(&mut scratch, &mut cache).unwrap(),
            before_hash
        );

        // VRC4a (mapper 21.1): pin masks [A0=0x02, A1=0x04], unshifted CHR selectors.
        let mut vrc4a = vrc24_test_system(Vrc24Variant::Vrc4a);
        tamper(&mut vrc4a, |m| {
            let cart = &mut m.cart;
            cart.write_cpu(0xb000, 0x05, 0); // bank 0 low = 5 (no shift)
            cart.write_cpu(0xb002, 0x00, 1); // bank 0 high = 0
        });
        let snap4 = vrc4a.nes_debug_view().ppu_snapshot();
        assert_eq!(snap4.chr_map.mapped_1k_banks[0], 5);
        assert_eq!(snap4.pattern_tables[0], 0x25);
    }

    fn n163_test_system() -> System<Nes> {
        let mut prg = vec![0xeau8; 0x8000];
        prg[..3].copy_from_slice(&[0x4c, 0x00, 0x80]);
        prg[0x7ffc..0x7ffe].copy_from_slice(&[0x00, 0x80]);
        let mut chr = vec![0u8; 16 * CHR_1K];
        for bank in 0..16usize {
            chr[bank * CHR_1K] = u8::try_from(0x40 + bank).unwrap_or(0);
        }
        let board = N163Board::new(
            prg.into_boxed_slice(),
            chr.into_boxed_slice(),
            N163Config {
                audio_level: N163AudioLevel::Low,
                mirroring: Mirroring::Vertical,
                prg_ram_len: 0,
                chr_ram_len: 0,
                prg_battery: false,
                sound_ram_battery: false,
                expansion_audio: true,
                payload_sha256: [0x44; 32],
            },
            None,
        )
        .unwrap();
        let mut system = System::<Nes>::nes_power_on_board_media(
            NesConfig::ntsc(),
            NesBoard::N163(board),
            NesBootMedia {
                patch_digests: &[],
                battery_ram: None,
                tape: None,
            },
            NonZeroU64::MIN,
        )
        .unwrap();
        assert!(tamper(&mut system, |m| m.ppu.ciram.set(0x0000, 0xaa)));
        assert!(tamper(&mut system, |m| m.ppu.ciram.set(0x0400, 0xbb)));
        system
    }

    #[test]
    fn n163_chr_bank_map_gates_ciram_and_preserves_state_hash() {
        const CIRAM_A: u16 = NesChrBankMap::CIRAM_SLOT_BASE;
        const CIRAM_B: u16 = CIRAM_A | 1;

        let mut system = n163_test_system();
        for (slot, bank) in [
            (0u16, 0x05u8),
            (1, 0xe0),
            (2, 0xe1),
            (3, 0x09),
            (4, 0x0a),
            (5, 0xfe),
            (6, 0xff),
            (7, 0x0c),
        ] {
            tamper(&mut system, |m| {
                m.cart.write_cpu(0x8000 + slot * 0x0800, bank, 0)
            });
        }
        // $E800.6/.7 clear: $E0-$FF in both pattern halves map CIRAM pages 0/1.
        tamper(&mut system, |m| m.cart.write_cpu(0xe800, 0x00, 1));

        let (mut scratch, mut cache) = system.hash_tools();
        let before_hash = system.state_hash(&mut scratch, &mut cache).unwrap();
        let before_n163 = system.machine().cart.save_state().n163;

        let view = system.nes_debug_view();
        let snap = view.ppu_snapshot();
        assert_eq!(snap.chr_map.bank_size_bytes, CHR_1K);
        assert_eq!(snap.chr_map.total_1k_banks, 16);
        assert_eq!(
            snap.chr_map.mapped_1k_banks,
            [5, CIRAM_A, CIRAM_B, 9, 10, CIRAM_A, CIRAM_B, 12]
        );
        assert_eq!(snap.pattern_tables[0], 0x45);
        assert_eq!(snap.pattern_tables[CHR_1K], 0xaa);
        assert_eq!(snap.pattern_tables[2 * CHR_1K], 0xbb);
        assert_eq!(snap.pattern_tables[5 * CHR_1K], 0xaa);
        assert_eq!(snap.pattern_tables[6 * CHR_1K], 0xbb);
        // CIRAM-mapped slots do not masquerade as physical CHR-ROM banks 0 or 1.
        assert!(
            view.peek_chr_bank(NesChrBankSelect::PhysicalBank1k(0))
                .is_none()
        );
        assert_eq!(
            view.peek_chr_bank(NesChrBankSelect::PhysicalBank1k(5))
                .unwrap()[0],
            0x45
        );
        assert_eq!(
            view.peek_chr_bank(NesChrBankSelect::MappedSlot1k(1))
                .unwrap()[0],
            0xaa
        );
        assert_eq!(system.machine().cart.save_state().n163, before_n163);
        assert_eq!(
            system.state_hash(&mut scratch, &mut cache).unwrap(),
            before_hash
        );

        // $E800.6 disables CIRAM for low half only: slots 1/2 map CHR banks 0/1 (0xE0/0xE1 mod 16).
        tamper(&mut system, |m| m.cart.write_cpu(0xe800, 0x40, 2));
        let low_chr = system.nes_debug_view().ppu_snapshot();
        assert_eq!(
            low_chr.chr_map.mapped_1k_banks,
            [5, 0, 1, 9, 10, CIRAM_A, CIRAM_B, 12]
        );
        assert_eq!(low_chr.pattern_tables[CHR_1K], 0x40);
        assert_eq!(low_chr.pattern_tables[2 * CHR_1K], 0x41);
        assert_eq!(low_chr.pattern_tables[5 * CHR_1K], 0xaa);
        assert_eq!(
            system
                .nes_debug_view()
                .peek_chr_bank(NesChrBankSelect::PhysicalBank1k(0))
                .unwrap()[0],
            0x40
        );

        // $E800.7 disables CIRAM for high half only: slots 5/6 map CHR banks 14/15 (0xFE/0xFF mod 16).
        tamper(&mut system, |m| m.cart.write_cpu(0xe800, 0x80, 3));
        let high_chr = system.nes_debug_view().ppu_snapshot();
        assert_eq!(
            high_chr.chr_map.mapped_1k_banks,
            [5, CIRAM_A, CIRAM_B, 9, 10, 14, 15, 12]
        );
        assert_eq!(high_chr.pattern_tables[CHR_1K], 0xaa);
        assert_eq!(high_chr.pattern_tables[5 * CHR_1K], 0x4e);
        assert_eq!(high_chr.pattern_tables[6 * CHR_1K], 0x4f);
    }

    fn vrc6_test_system() -> System<Nes> {
        let mut prg = vec![0xeau8; 0x8000];
        prg[..3].copy_from_slice(&[0x4c, 0x00, 0x80]);
        prg[0x7ffc..0x7ffe].copy_from_slice(&[0x00, 0x80]);
        let mut chr = vec![0u8; 16 * CHR_1K];
        for bank in 0..16usize {
            chr[bank * CHR_1K] = u8::try_from(0x60 + bank).unwrap_or(0);
        }
        let board = Vrc6Board::new(
            prg.into_boxed_slice(),
            chr.into_boxed_slice(),
            Vrc6Config {
                variant: Vrc6Variant::Vrc6a,
                mirroring: Mirroring::Vertical,
                prg_ram_len: 0,
                chr_ram_len: 0,
                battery: false,
                expansion_audio: true,
                payload_sha256: [0x66; 32],
            },
            None,
        )
        .unwrap();
        System::<Nes>::nes_power_on_board_media(
            NesConfig::ntsc(),
            NesBoard::Vrc6(board),
            NesBootMedia {
                patch_digests: &[],
                battery_ram: None,
                tape: None,
            },
            NonZeroU64::MIN,
        )
        .unwrap()
    }

    #[test]
    fn vrc6_chr_bank_map_covers_modes_pair_policy_and_preserves_state_hash() {
        let mut system = vrc6_test_system();
        let banks = [3u8, 6, 9, 12, 15, 18, 21, 24];
        for (idx, &bank) in banks.iter().enumerate() {
            let reg = if idx < 4 {
                0xd000 | u16::try_from(idx).unwrap()
            } else {
                0xe000 | u16::try_from(idx - 4).unwrap()
            };
            tamper(&mut system, |m| m.cart.write_cpu(reg, bank, 0));
        }

        let cases = [
            (0x00u8, [3u16, 6, 9, 12, 15, 2, 5, 8]),
            (0x20, [3, 6, 9, 12, 15, 2, 5, 8]),
            (0x01, [3, 3, 6, 6, 9, 9, 12, 12]),
            (0x21, [2, 3, 6, 7, 8, 9, 12, 13]),
            (0x02, [3, 6, 9, 12, 15, 15, 2, 2]),
            (0x03, [3, 6, 9, 12, 15, 15, 2, 2]),
            (0x22, [3, 6, 9, 12, 14, 15, 2, 3]),
            (0x23, [3, 6, 9, 12, 14, 15, 2, 3]),
        ];
        let (mut scratch, mut cache) = system.hash_tools();
        for (mode, expected) in cases {
            tamper(&mut system, |m| m.cart.write_cpu(0xb003, mode, 1));
            let before_hash = system.state_hash(&mut scratch, &mut cache).unwrap();
            let before_vrc6 = system.machine().cart.save_state().vrc6;

            let view = system.nes_debug_view();
            let snap = view.ppu_snapshot();
            assert_eq!(snap.chr_map.bank_size_bytes, CHR_1K);
            assert_eq!(snap.chr_map.total_1k_banks, 16);
            assert_eq!(snap.chr_map.mapped_1k_banks, expected, "mode {mode:#04x}");
            for (slot, &bank) in expected.iter().enumerate() {
                let tag = u8::try_from(0x60 + usize::from(bank)).unwrap();
                assert_eq!(snap.pattern_tables[slot * CHR_1K], tag);
            }
            assert_eq!(
                view.peek_chr_bank(NesChrBankSelect::PhysicalBank1k(expected[0]))
                    .unwrap()[0],
                u8::try_from(0x60 + usize::from(expected[0])).unwrap()
            );
            assert_eq!(system.machine().cart.save_state().vrc6, before_vrc6);
            assert_eq!(
                system.state_hash(&mut scratch, &mut cache).unwrap(),
                before_hash
            );
        }
    }

    fn vrc7_test_system(variant: Vrc7Variant) -> System<Nes> {
        let mut prg = vec![0xeau8; 0x8000];
        prg[..3].copy_from_slice(&[0x4c, 0x00, 0x80]);
        prg[0x7ffc..0x7ffe].copy_from_slice(&[0x00, 0x80]);
        let mut chr = vec![0u8; 16 * CHR_1K];
        for bank in 0..16usize {
            chr[bank * CHR_1K] = u8::try_from(0x60 + bank).unwrap_or(0);
        }
        let board = Vrc7Board::new(
            prg.into_boxed_slice(),
            chr.into_boxed_slice(),
            Vrc7Config {
                variant,
                mirroring: Mirroring::Vertical,
                prg_ram_len: 0,
                chr_ram_len: 0,
                battery: false,
                expansion_audio: matches!(variant, Vrc7Variant::Vrc7a),
                payload_sha256: [0x55; 32],
            },
            None,
        )
        .unwrap();
        System::<Nes>::nes_power_on_board_media(
            NesConfig::ntsc(),
            NesBoard::Vrc7(board),
            NesBootMedia {
                patch_digests: &[],
                battery_ram: None,
                tape: None,
            },
            NonZeroU64::MIN,
        )
        .unwrap()
    }

    #[test]
    fn vrc7_chr_bank_map_tracks_banks_and_preserves_state_hash() {
        let mut system = vrc7_test_system(Vrc7Variant::Vrc7a);
        tamper(&mut system, |m| {
            let cart = &mut m.cart;
            cart.write_cpu(0xa000, 0x03, 0); // slot 0 -> bank 3
            cart.write_cpu(0xa010, 0x07, 1); // slot 1 -> bank 7
            cart.write_cpu(0xb000, 0x12, 2); // slot 2 -> bank 18 % 16 = 2
            cart.write_cpu(0xd010, 0x0f, 3); // slot 7 -> bank 15
            cart.write_cpu(0xe000, 0x01, 4); // Horizontal mirroring
        });
        let (mut scratch, mut cache) = system.hash_tools();
        let before_hash = system.state_hash(&mut scratch, &mut cache).unwrap();
        let before_vrc7 = system.machine().cart.save_state().vrc7;

        let view = system.nes_debug_view();
        let snap = view.ppu_snapshot();
        assert_eq!(snap.mirroring, Mirroring::Horizontal);
        assert_eq!(snap.physical_nametable_pages(), [0, 0, 1, 1]);
        assert_eq!(snap.chr_map.bank_size_bytes, CHR_1K);
        assert_eq!(snap.chr_map.total_1k_banks, 16);
        assert_eq!(snap.chr_map.mapped_1k_banks, [3, 7, 2, 0, 0, 0, 0, 15]);
        assert_eq!(snap.pattern_tables[0], 0x63);
        assert_eq!(snap.pattern_tables[CHR_1K], 0x67);
        assert_eq!(snap.pattern_tables[2 * CHR_1K], 0x62);
        assert_eq!(snap.pattern_tables[7 * CHR_1K], 0x6f);
        assert_eq!(
            view.peek_chr_bank(NesChrBankSelect::PhysicalBank1k(7))
                .unwrap()[0],
            0x67
        );
        assert!(
            view.peek_chr_bank(NesChrBankSelect::PhysicalBank1k(14))
                .is_none()
        );
        assert_eq!(system.machine().cart.save_state().vrc7, before_vrc7);
        assert_eq!(
            system.state_hash(&mut scratch, &mut cache).unwrap(),
            before_hash
        );
    }

    #[test]
    fn mmc5_ppu_snapshot_tracks_chr_modes_and_preserves_state_hash() {
        let mut prg = vec![0xeau8; 0x8000];
        prg[..3].copy_from_slice(&[0x4c, 0x00, 0xe0]);
        prg[0x7ffc..0x7ffe].copy_from_slice(&[0x00, 0xe0]);
        let mut chr = vec![0u8; 32 * CHR_1K];
        for bank in 0..32usize {
            chr[bank * CHR_1K] = u8::try_from(0x60 + bank).unwrap_or(0);
        }
        let board = Mmc5Board::new(
            prg.into_boxed_slice(),
            chr.into_boxed_slice(),
            Mmc5Config {
                revision: Mmc5Revision::Mmc5,
                mirroring: Mirroring::Vertical,
                prg_ram_len: 0,
                prg_nvram_len: 0,
                chr_ram_len: 0,
                split_sl_wiring: true,
                expansion_audio: true,
                payload_sha256: [0x55; 32],
            },
            None,
        )
        .unwrap();
        let mut system = System::<Nes>::nes_power_on_board_media(
            NesConfig::ntsc(),
            NesBoard::Mmc5(board),
            NesBootMedia {
                patch_digests: &[],
                battery_ram: None,
                tape: None,
            },
            NonZeroU64::MIN,
        )
        .unwrap();
        tamper(&mut system, |m| {
            let cart = &mut m.cart;
            cart.write_cpu(0x5101, 1, 0); // 4 KiB CHR mode
            cart.write_cpu(0x5123, 2, 1); // $0000-$0FFF -> 1 KiB banks 8..11
            cart.write_cpu(0x5127, 5, 2); // $1000-$1FFF -> 1 KiB banks 20..23
            cart.write_cpu(0x5105, 0b11_01_00_00, 3); // Q3 = fill mode
            cart.write_cpu(0x5106, 0x7a, 4);
            cart.write_cpu(0x5107, 0x03, 5);
        });
        let (mut scratch, mut cache) = system.hash_tools();
        let before_hash = system.state_hash(&mut scratch, &mut cache).unwrap();
        let before_mmc5 = system.machine().cart.save_state().mmc5;

        let view = system.nes_debug_view();
        let snap = view.ppu_snapshot();
        assert_eq!(snap.chr_map.bank_size_bytes, CHR_4K);
        assert_eq!(snap.chr_map.total_1k_banks, 32);
        assert_eq!(snap.chr_map.mapped_1k_banks, [8, 9, 10, 11, 20, 21, 22, 23]);
        assert_eq!(snap.pattern_tables[0], 0x68);
        assert_eq!(snap.pattern_tables[CHR_4K], 0x74);
        assert_eq!(snap.nametables[0x0c00], 0x7a);
        assert_eq!(snap.nametables[0x0fc0], 0xff);
        assert_eq!(
            view.peek_chr_bank(NesChrBankSelect::PhysicalBank4k(5))
                .unwrap()[0],
            0x74
        );
        assert!(
            view.peek_chr_bank(NesChrBankSelect::PhysicalBank4k(0))
                .is_none()
        );
        assert_eq!(system.machine().cart.save_state().mmc5, before_mmc5);
        assert_eq!(
            system.state_hash(&mut scratch, &mut cache).unwrap(),
            before_hash
        );
    }
}
