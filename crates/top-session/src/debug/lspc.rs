// SPDX-License-Identifier: MPL-2.0
//! LSPC viewer snapshots. Both boards fill one [`LspcView`]. The reads are peeks:
//! no port strobe, no bank change, no counter step.
use alloc::vec;

use top_core::neogeo::prelude::*;
use top_core::ngcd::prelude::*;
use top_core::{
    System,
    neogeo::{FixBank, LspcControls, NeoGeo, NeoGeoDebugMemory, NeoGeoFixSource, Pixel},
    ngcd::{Ngcd, NgcdDebugMemory},
};
use top_host_api::{
    LSPC_FIX_COLUMNS, LSPC_FIX_ROWS, LspcColor, LspcFixBanking, LspcFixHit, LspcFixSource,
    LspcHitTest, LspcSpriteHit, LspcSpriteStore, LspcView, NeoGeoLspcCounters,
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
        fix_source: fix_source(source),
        fix_banking: fix_banking(banking),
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
    counters(system.neogeo_lspc_controls())
}

pub(crate) fn counters(controls: LspcControls) -> NeoGeoLspcCounters {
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

fn fix_source(source: NeoGeoFixSource) -> LspcFixSource {
    match source {
        NeoGeoFixSource::Cartridge => LspcFixSource::Cartridge,
        NeoGeoFixSource::Board => LspcFixSource::Board,
    }
}

fn fix_banking(banking: FixBank) -> LspcFixBanking {
    match banking {
        FixBank::None => LspcFixBanking::None,
        FixBank::PerLine => LspcFixBanking::PerLine,
        FixBank::PerTile => LspcFixBanking::PerTile,
    }
}

pub(crate) fn cartridge_hit(system: &System<NeoGeo>, x: usize, y: usize) -> Option<LspcHitTest> {
    let (source, banking) = system.neogeo_debug_fix_source();
    Some(hit(
        system.neogeo_lspc_hit_test(x, y)?,
        system.neogeo_lspc_controls(),
        fix_source(source),
        fix_banking(banking),
    ))
}

pub(crate) fn ngcd_hit(system: &System<Ngcd>, x: usize, y: usize) -> Option<LspcHitTest> {
    Some(hit(
        system.ngcd_lspc_hit_test(x, y)?,
        system.ngcd_lspc_controls(),
        LspcFixSource::Cd,
        LspcFixBanking::None,
    ))
}

fn color(pixel: Pixel) -> LspcColor {
    LspcColor {
        index: pixel.index,
        word: pixel.word,
    }
}

fn hit(
    snapshot: top_core::neogeo::LspcHitTest,
    controls: LspcControls,
    fix_source: LspcFixSource,
    fix_banking: LspcFixBanking,
) -> LspcHitTest {
    LspcHitTest {
        logical_y: snapshot.logical_y,
        video_enabled: controls.video_enabled,
        sprites_disabled: controls.sprites_disabled,
        palette_bank: u8::from(controls.palette_bank),
        shadow: controls.shadow,
        counters: counters(controls),
        fix_source,
        fix_banking,
        winner: snapshot.winner(),
        backdrop: color(snapshot.backdrop),
        sprites: snapshot
            .sprites
            .into_iter()
            .map(|s| LspcSpriteHit {
                index: s.index,
                scb1: s.scb1,
                controls: s.controls,
                chain: s.chain,
                x: s.x,
                y: s.y,
                width: s.width,
                height: s.height,
                zoom: s.zoom,
                lookup: s.lookup,
                value: s.value,
                mirrored: s.mirrored,
                slot: s.slot,
                programmed: s.programmed,
                fetched: s.fetched,
                row: s.row,
                column: s.column,
                physical: s.sample.map(|p| (p.tile_base, p.planes, p.bit)),
                color: color(s.pixel),
            })
            .collect(),
        fix: snapshot.fix.map(|f| LspcFixHit {
            cell: f.cell,
            bank: f.bank,
            markers: f.markers,
            physical: f.sample.map(|p| (p.tile_base, p.byte, p.nibble)),
            color: color(f.pixel),
        }),
    }
}
