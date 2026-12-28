// SPDX-License-Identifier: MPL-2.0
//! LSPC viewer snapshots. Both boards fill one [`LspcView`]. The reads are peeks:
//! no port strobe, no bank change, no counter step.
use alloc::vec;

use top_core::neogeo::prelude::*;
use top_core::ngcd::prelude::*;
use top_core::{
    System,
    neogeo::{FixBank, NeoGeo, NeoGeoDebugMemory, NeoGeoFixSource},
    ngcd::{Ngcd, NgcdDebugMemory},
};
use top_host_api::{
    LSPC_FIX_COLUMNS, LSPC_FIX_ROWS, LspcFixBanking, LspcFixSource, LspcSpriteStore, LspcView,
    NeoGeoLspcCounters,
};

/// The cartridge board's snapshot. A session that grows a `Probe` for
/// `System<NeoGeo>` returns this from `Probe::lspc` and the tile peeks from
/// [`NeoGeoDebugExt::neogeo_debug_sprite_tile`] and [`NeoGeoDebugExt::neogeo_debug_fix_tile`].
#[must_use]
pub fn cartridge_lspc_view(system: &System<NeoGeo>) -> LspcView {
    let controls = system.neogeo_lspc_controls();
    let (source, banking) = system.neogeo_debug_fix_source();
    let sprites = system.neogeo_debug_memory(NeoGeoDebugMemory::Sprites);
    let fix = match source {
        NeoGeoFixSource::Cartridge => system.neogeo_debug_memory(NeoGeoDebugMemory::CartridgeFix),
        NeoGeoFixSource::Board => system.neogeo_debug_memory(NeoGeoDebugMemory::BoardFix),
    };
    let mut fix_banks = vec![0; LSPC_FIX_ROWS * LSPC_FIX_COLUMNS];
    system.neogeo_debug_fix_banks(&mut fix_banks);
    LspcView {
        vram: system.neogeo_debug_memory(NeoGeoDebugMemory::Vram).to_vec(),
        palette: system
            .neogeo_debug_memory(NeoGeoDebugMemory::Palette)
            .to_vec(),
        shadow: controls.shadow,
        palette_bank: controls.palette_bank,
        video_enabled: controls.video_enabled,
        sprites_disabled: controls.sprites_disabled,
        fix_disabled: controls.fix_disabled,
        animation: controls.animation,
        animation_divider: controls.animation_divider,
        animation_speed: controls.animation_speed,
        substitution_disabled: controls.substitution_disabled,
        mode_read: controls.mode_read,
        beam_line: u16::try_from(controls.beam.line).unwrap_or(u16::MAX),
        beam_dot: u16::try_from(controls.beam.h).unwrap_or(u16::MAX),
        hsync: controls.beam.hsync,
        vsync: controls.beam.vsync,
        vblank: controls.beam.vblank,
        fix_source: match source {
            NeoGeoFixSource::Cartridge => LspcFixSource::Cartridge,
            NeoGeoFixSource::Board => LspcFixSource::Board,
        },
        fix_banking: match banking {
            FixBank::None => LspcFixBanking::None,
            FixBank::PerLine => LspcFixBanking::PerLine,
            FixBank::PerTile => LspcFixBanking::PerTile,
        },
        fix_banks,
        sprite_store: LspcSpriteStore::Cartridge,
        sprite_tiles: tile_count(sprites.len(), 128),
        fix_tiles: tile_count(fix.len(), 32),
    }
}

pub(crate) fn ngcd_lspc_view(system: &System<Ngcd>) -> LspcView {
    let controls = system.ngcd_lspc_controls();
    let sprites = system.ngcd_debug_memory(NgcdDebugMemory::Sprite);
    let fix = system.ngcd_debug_memory(NgcdDebugMemory::Fix);
    LspcView {
        vram: system.ngcd_debug_vram().to_vec(),
        palette: system.ngcd_debug_memory(NgcdDebugMemory::Palette).to_vec(),
        shadow: controls.shadow,
        palette_bank: controls.palette_bank,
        video_enabled: controls.video_enabled,
        sprites_disabled: controls.sprites_disabled,
        fix_disabled: controls.fix_disabled,
        animation: controls.animation,
        animation_divider: controls.animation_divider,
        animation_speed: controls.animation_speed,
        substitution_disabled: controls.substitution_disabled,
        mode_read: controls.mode_read,
        beam_line: u16::try_from(controls.beam.line).unwrap_or(u16::MAX),
        beam_dot: u16::try_from(controls.beam.h).unwrap_or(u16::MAX),
        hsync: controls.beam.hsync,
        vsync: controls.beam.vsync,
        vblank: controls.beam.vblank,
        fix_source: LspcFixSource::Cd,
        fix_banking: LspcFixBanking::None,
        fix_banks: vec![0; LSPC_FIX_ROWS * LSPC_FIX_COLUMNS],
        sprite_store: LspcSpriteStore::Cd,
        sprite_tiles: tile_count(sprites.len(), 128),
        fix_tiles: tile_count(fix.len(), 32),
    }
}

/// Side-effect-free LSPC animation counters and mode latches for the cartridge board.
#[must_use]
pub fn cartridge_lspc_counters(system: &System<NeoGeo>) -> NeoGeoLspcCounters {
    let controls = system.neogeo_lspc_controls();
    NeoGeoLspcCounters {
        animation: controls.animation,
        animation_divider: controls.animation_divider,
        animation_speed: controls.animation_speed,
        substitution_disabled: controls.substitution_disabled,
        mode_read: controls.mode_read,
        beam_line: u16::try_from(controls.beam.line).unwrap_or(u16::MAX),
        beam_dot: u16::try_from(controls.beam.h).unwrap_or(u16::MAX),
        vblank: controls.beam.vblank,
    }
}

fn tile_count(bytes: usize, tile_bytes: usize) -> u32 {
    u32::try_from(bytes / tile_bytes).unwrap_or(u32::MAX)
}
