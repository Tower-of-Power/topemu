// SPDX-License-Identifier: MPL-2.0
//! Authored tests for NES PPU viewers (nametable, CHR, OAM/sprite, palette),
//! opt-in dot-grid event viewer, `ADR-0005` claims gating, and peek-only
//! state-hash invariance (`#711`, `ADR-0029` §§8–9).

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_core::nes::prelude::*;
use top_core::{
    System, Time,
    nes::{Mirroring, Nes, NesChrBankSelect, NesConfig, NesMemory, NesTimingProfile, PpuRevision},
};
use top_host_api::{DebugError, StateContext};

use super::{
    NES_VIEWPORT_HEIGHT, NES_VIEWPORT_WIDTH, NesChrPaletteSelect, NesEventGrid, NesEventKind,
    NesScrollCoords, NesSession, NesStep, decode_tile_2bpp,
};
use crate::{IntegrityClaim, NesPalette, PAL_BASE_BYTES};

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;

/// Build an NROM-128 (16 KiB PRG mapped at `$C000–$FFFF`) iNES image with
/// optional 8 KiB CHR-ROM (`chr_rom: Some(bytes)`) or 8 KiB CHR-RAM (`None`).
fn nrom_rom(code: &[u8], nmi_vec: u16, flags6: u8, chr_rom: Option<&[u8; 8192]>) -> Vec<u8> {
    let has_chr = chr_rom.is_some();
    let mut rom = vec![0xeau8; 16 + 0x4000 + usize::from(has_chr) * 0x2000];
    rom[..16].fill(0);
    rom[..4].copy_from_slice(b"NES\x1a");
    rom[4] = 1;
    rom[5] = u8::from(has_chr);
    rom[6] = flags6 & 0x0f;
    rom[16..16 + code.len()].copy_from_slice(code);
    let nmi = nmi_vec.to_le_bytes();
    let reset = 0xc000u16.to_le_bytes();
    rom[16 + 0x3ffa..16 + 0x3ffc].copy_from_slice(&nmi);
    rom[16 + 0x3ffc..16 + 0x3ffe].copy_from_slice(&reset);
    rom[16 + 0x3ffe..16 + 0x4000].copy_from_slice(&nmi);
    if let Some(chr) = chr_rom {
        rom[16 + 0x4000..16 + 0x6000].copy_from_slice(chr);
    }
    rom
}

fn sample_chr_8k() -> [u8; 8192] {
    let mut chr = [0u8; 8192];
    // Pattern table 0, tile 1 ($0010..$001F):
    // row 0: plane0 = 0x55 (0101_0101), plane1 = 0xCC (1100_1100)
    // -> pixels: [2, 3, 0, 1, 2, 3, 0, 1].
    // rows 1..8: solid colour 3 (0xFF, 0xFF) so sprite-0 hit is guaranteed.
    chr[0x0010] = 0x55;
    chr[0x0018] = 0xcc;
    for row in 1..8usize {
        chr[0x0010 + row] = 0xff;
        chr[0x0018 + row] = 0xff;
    }
    // Pattern table 0, tile 2 ($0020..$002F): solid colour 1 (plane0=0xFF, plane1=0x00).
    for row in 0..8usize {
        chr[0x0020 + row] = 0xff;
    }
    // Pattern table 1, tile 2 ($1020..$102F): solid colour 2 (plane0=0x00, plane1=0xFF).
    for row in 0..8usize {
        chr[0x1028 + row] = 0xff;
    }
    // Pattern table 1, tile 3 ($1030..$103F): solid colour 3 (plane0=0xFF, plane1=0xFF).
    for row in 0..8usize {
        chr[0x1030 + row] = 0xff;
        chr[0x1038 + row] = 0xff;
    }
    chr
}

/// Waits two `VBlanks`, populates palette RAM, NT0/NT1 tiles & attributes, sets
/// `PPUCTRL = $01`, `PPUSCROLL = ($1D, $2B)`, `PPUMASK = $0A`, then loops.
const PROG_NAMETABLE: &[u8] = &[
    0x2c, 0x02, 0x20, 0x10, 0xfb, 0x2c, 0x02, 0x20, 0x10, 0xfb, 0x2c, 0x02, 0x20, 0xa9, 0x3f, 0x8d,
    0x06, 0x20, 0xa9, 0x00, 0x8d, 0x06, 0x20, 0xa9, 0x0f, 0x8d, 0x07, 0x20, 0xa9, 0x11, 0x8d, 0x07,
    0x20, 0xa9, 0x21, 0x8d, 0x07, 0x20, 0xa9, 0x31, 0x8d, 0x07, 0x20, 0xa9, 0x0f, 0x8d, 0x07, 0x20,
    0xa9, 0x16, 0x8d, 0x07, 0x20, 0xa9, 0x26, 0x8d, 0x07, 0x20, 0xa9, 0x36, 0x8d, 0x07, 0x20, 0xa9,
    0x0f, 0x8d, 0x07, 0x20, 0xa9, 0x1a, 0x8d, 0x07, 0x20, 0xa9, 0x2a, 0x8d, 0x07, 0x20, 0xa9, 0x3a,
    0x8d, 0x07, 0x20, 0xa9, 0x0f, 0x8d, 0x07, 0x20, 0xa9, 0x12, 0x8d, 0x07, 0x20, 0xa9, 0x22, 0x8d,
    0x07, 0x20, 0xa9, 0x32, 0x8d, 0x07, 0x20, 0xa9, 0x20, 0x8d, 0x06, 0x20, 0xa9, 0x00, 0x8d, 0x06,
    0x20, 0xa9, 0x01, 0x8d, 0x07, 0x20, 0xa9, 0x00, 0x8d, 0x07, 0x20, 0xa9, 0x02, 0x8d, 0x07, 0x20,
    0xa9, 0x23, 0x8d, 0x06, 0x20, 0xa9, 0xc0, 0x8d, 0x06, 0x20, 0xa9, 0xe4, 0x8d, 0x07, 0x20, 0xa9,
    0x24, 0x8d, 0x06, 0x20, 0xa9, 0x00, 0x8d, 0x06, 0x20, 0xa9, 0x03, 0x8d, 0x07, 0x20, 0xa9, 0x01,
    0x8d, 0x00, 0x20, 0xa9, 0x1d, 0x8d, 0x05, 0x20, 0xa9, 0x2b, 0x8d, 0x05, 0x20, 0xa9, 0x0a, 0x8d,
    0x01, 0x20, 0x4c, 0xb2, 0xc0,
];

/// Exercises PPU writes (`$2000–$2007`), APU writes (`$4000–$4017`), mapper
/// write (`$8000`), OAM DMA (`$4014`), DMC DMA (`$4010/$4012/$4013/$4015`),
/// NMI, 4-step APU Frame IRQ, and Sprite-0 hit. `RTI` lives at `$C083`.
const PROG_EVENTS: &[u8] = &[
    0x2c, 0x02, 0x20, 0x10, 0xfb, 0x2c, 0x02, 0x20, 0x10, 0xfb, 0x2c, 0x02, 0x20, 0xa9, 0x20, 0x8d,
    0x06, 0x20, 0xa9, 0x00, 0x8d, 0x06, 0x20, 0xa2, 0xc0, 0xa9, 0x01, 0x8d, 0x07, 0x20, 0xca, 0xd0,
    0xfa, 0xa9, 0xff, 0xa2, 0x00, 0x9d, 0x00, 0x02, 0xe8, 0xd0, 0xfa, 0xa9, 0x0a, 0x8d, 0x00, 0x02,
    0xa9, 0x01, 0x8d, 0x01, 0x02, 0xa9, 0x00, 0x8d, 0x02, 0x02, 0xa9, 0x10, 0x8d, 0x03, 0x02, 0xa9,
    0x00, 0x8d, 0x03, 0x20, 0xa9, 0x02, 0x8d, 0x14, 0x40, 0xa9, 0x3f, 0x8d, 0x00, 0x40, 0xa9, 0x00,
    0x8d, 0x17, 0x40, 0xa9, 0x0f, 0x8d, 0x10, 0x40, 0xa9, 0x00, 0x8d, 0x12, 0x40, 0xa9, 0x01, 0x8d,
    0x13, 0x40, 0xa9, 0x10, 0x8d, 0x15, 0x40, 0xa9, 0x55, 0x8d, 0x00, 0x80, 0xa9, 0x00, 0x8d, 0x05,
    0x20, 0xa9, 0x00, 0x8d, 0x05, 0x20, 0xa9, 0x80, 0x8d, 0x00, 0x20, 0xa9, 0x1e, 0x8d, 0x01, 0x20,
    0x4c, 0x80, 0xc0, 0x40,
];
const PROG_EVENTS_RTI: u16 = 0xc083;

/// Arms APU 4-step Frame IRQ, waits two `VBlanks`, populates `$2007` read buffer
/// with `$5A`, leaves `w = 1` via a single `$2005` write, then loops.
const PROG_HASH_GUARD: &[u8] = &[
    0xa9, 0x00, 0x8d, 0x17, 0x40, 0x2c, 0x02, 0x20, 0x10, 0xfb, 0x2c, 0x02, 0x20, 0x10, 0xfb, 0x2c,
    0x02, 0x20, 0xa9, 0x20, 0x8d, 0x06, 0x20, 0xa9, 0x00, 0x8d, 0x06, 0x20, 0xa9, 0x5a, 0x8d, 0x07,
    0x20, 0xa9, 0x20, 0x8d, 0x06, 0x20, 0xa9, 0x00, 0x8d, 0x06, 0x20, 0xad, 0x07, 0x20, 0xa9, 0x13,
    0x8d, 0x05, 0x20, 0x4c, 0x33, 0xc0,
];

/// Runs at `$E000` in an MMC3 image: sets CHR inversion (`$80`), maps R0=2 and
/// R2=10, arms MMC3 IRQ (`$C000/$C001/$E001`), then loops.
const PROG_MMC3: &[u8] = &[
    0xa9, 0x80, 0x8d, 0x00, 0x80, 0xa9, 0x02, 0x8d, 0x01, 0x80, 0xa9, 0x82, 0x8d, 0x00, 0x80, 0xa9,
    0x0a, 0x8d, 0x01, 0x80, 0xa9, 0x01, 0x8d, 0x00, 0xc0, 0xa9, 0x00, 0x8d, 0x01, 0xc0, 0xa9, 0x00,
    0x8d, 0x01, 0xe0, 0x4c, 0x23, 0xe0,
];

/// Waits two `VBlanks`, sets `PPUMASK = $21` (grayscale + emphasis bit 5), loops.
const PROG_PALETTE_MASK: &[u8] = &[
    0x2c, 0x02, 0x20, 0x10, 0xfb, 0x2c, 0x02, 0x20, 0x10, 0xfb, 0xa9, 0x21, 0x8d, 0x01, 0x20, 0x4c,
    0x0f, 0xc0,
];

/// Waits two `VBlanks`, sets `PPUCTRL = $00` (8×8 sprites, table 0), loops.
const PROG_CTRL_8X8: &[u8] = &[
    0x2c, 0x02, 0x20, 0x10, 0xfb, 0x2c, 0x02, 0x20, 0x10, 0xfb, 0xa9, 0x00, 0x8d, 0x00, 0x20, 0x4c,
    0x0f, 0xc0,
];

/// Waits two `VBlanks`, sets `PPUCTRL = $20` (8×16 sprites), loops.
const PROG_CTRL_8X16: &[u8] = &[
    0x2c, 0x02, 0x20, 0x10, 0xfb, 0x2c, 0x02, 0x20, 0x10, 0xfb, 0xa9, 0x20, 0x8d, 0x00, 0x20, 0x4c,
    0x0f, 0xc0,
];

#[test]
fn nametable_viewer_decodes_mirroring_scroll_window_and_attributes() {
    let chr = sample_chr_8k();
    let rom = nrom_rom(PROG_NAMETABLE, 0xc000, 0x01, Some(&chr)); // Vertical mirroring
    let mut session = NesSession::boot(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    for _ in 0..3 {
        session.run_frame().unwrap();
    }

    let before_hash = session.state_hash().unwrap();
    let nt = session.nes_nametable_view(None).unwrap();
    assert_eq!(session.state_hash().unwrap(), before_hash);

    assert_eq!(nt.mirroring, Mirroring::Vertical);
    assert_eq!(nt.physical_pages, [0, 1, 0, 1]);
    assert_eq!(nt.bg_pattern_base, 0x0000);
    assert_eq!(nt.tables[0].base_addr, 0x2000);
    assert_eq!(nt.tables[1].base_addr, 0x2400);
    assert_eq!(nt.tables[2].base_addr, 0x2800);
    assert_eq!(nt.tables[3].base_addr, 0x2c00);

    // Vertical mirroring aliases NT0<->NT2 and NT1<->NT3.
    assert_eq!(nt.tables[0].tile_at(0, 0), Some(1));
    assert_eq!(nt.tables[2].tile_at(0, 0), Some(1));
    assert_eq!(nt.tables[0].tile_at(2, 0), Some(2));
    assert_eq!(nt.tables[1].tile_at(0, 0), Some(3));
    assert_eq!(nt.tables[3].tile_at(0, 0), Some(3));

    // Attribute byte $23C0 = 0xE4 -> TL=0, TR=1, BL=2, BR=3.
    assert_eq!(nt.tables[0].attributes[0], 0xe4);
    assert_eq!(nt.tables[0].attribute_cell(0, 0), Some(0));
    assert_eq!(nt.tables[0].attribute_cell(1, 0), Some(1));
    assert_eq!(nt.tables[0].attribute_cell(0, 1), Some(2));
    assert_eq!(nt.tables[0].attribute_cell(1, 1), Some(3));
    assert_eq!(nt.tables[0].palette_at_tile(0, 0), Some(0));
    assert_eq!(nt.tables[0].palette_at_tile(2, 0), Some(1));
    assert_eq!(nt.tables[0].palette_at_tile(0, 2), Some(2));
    assert_eq!(nt.tables[0].palette_at_tile(2, 2), Some(3));

    // Tile 1 decoding matches plane0=0x55, plane1=0xCC -> [2, 3, 0, 1, 2, 3, 0, 1].
    let tile1 = nt.decode_tile_indices(0, 0, 0).unwrap();
    assert_eq!(&tile1[..8], &[2, 3, 0, 1, 2, 3, 0, 1]);

    // Decoded colour indices and canonical #683 RGB888 output.
    let color6 = nt.decode_nametable_color6(0).unwrap();
    let rgb = nt.decode_nametable_rgb888(0).unwrap();
    assert_eq!(
        &color6[..8],
        &[0x21, 0x31, 0x0f, 0x11, 0x21, 0x31, 0x0f, 0x11]
    );
    let ntsc = NesPalette::default_ntsc();
    assert_eq!(rgb[0], ntsc.lookup(0x21, 0));
    assert_eq!(rgb[2], ntsc.lookup(0x0f, 0));
    // Tile (2, 0) uses BG palette 1 ($16 for colour index 1).
    assert_eq!(color6[16], 0x16);
    assert_eq!(rgb[16], ntsc.lookup(0x16, 0));
}

#[test]
fn nametable_scroll_overlay_wraps_viewport_and_reports_mirroring_layouts() {
    let chr = sample_chr_8k();
    let rom = nrom_rom(PROG_NAMETABLE, 0xc000, 0x01, Some(&chr));
    let mut session = NesSession::boot(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    for _ in 0..3 {
        session.run_frame().unwrap();
    }
    let nt = session.nes_nametable_view(None).unwrap();

    // Scroll overlay decoded from t = ($2000=$01, $2005=$1D, $2005=$2B).
    let t = nt.scroll.origin_t;
    assert_eq!(t.nametable, 1);
    assert_eq!(t.coarse_x, 3);
    assert_eq!(t.coarse_y, 5);
    assert_eq!(t.fine_x, 5);
    assert_eq!(t.fine_y, 3);
    assert_eq!(t.scroll_x, 285);
    assert_eq!(t.scroll_y, 43);
    assert!(!t.coarse_y_in_attributes());
    assert!(!nt.scroll.write_toggle);

    let (rects, count) = nt.scroll.origin_viewport_rects();
    assert_eq!(count, 2);
    let area: u32 = rects[..count]
        .iter()
        .map(|r| u32::from(r.width) * u32::from(r.height))
        .sum();
    assert_eq!(
        area,
        u32::from(NES_VIEWPORT_WIDTH) * u32::from(NES_VIEWPORT_HEIGHT)
    );

    // 4-rectangle toroidal wrap and attribute-row coarse_y >= 30 flag.
    let wrapped = NesScrollCoords::decode(0x0fff, 7);
    assert!(wrapped.coarse_y_in_attributes());
    let (quad_rects, quad_count) = NesScrollCoords::decode(0x0dd2, 4).viewport_rects();
    assert_eq!(quad_count, 4);
    let quad_area: u32 = quad_rects[..quad_count]
        .iter()
        .map(|r| u32::from(r.width) * u32::from(r.height))
        .sum();
    assert_eq!(
        quad_area,
        u32::from(NES_VIEWPORT_WIDTH) * u32::from(NES_VIEWPORT_HEIGHT)
    );

    // Horizontal and FourScreen physical page layouts.
    let horiz_rom = nrom_rom(PROG_CTRL_8X8, 0xc000, 0x00, Some(&chr));
    let horiz = NesSession::boot(NesConfig::ntsc(), &horiz_rom, INSTANCE).unwrap();
    assert_eq!(
        horiz.nes_nametable_view(None).unwrap().physical_pages,
        [0, 0, 1, 1]
    );
    let four_rom = nrom_rom(PROG_CTRL_8X8, 0xc000, 0x08, Some(&chr));
    let four = NesSession::boot(NesConfig::ntsc(), &four_rom, INSTANCE).unwrap();
    assert_eq!(
        four.nes_nametable_view(None).unwrap().physical_pages,
        [0, 1, 2, 3]
    );
}

#[test]
fn chr_viewer_decodes_nrom_chr_rom_and_chr_ram_with_selectable_palettes() {
    let chr = sample_chr_8k();
    let rom = nrom_rom(PROG_NAMETABLE, 0xc000, 0x01, Some(&chr));
    let mut session = NesSession::boot(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    for _ in 0..3 {
        session.run_frame().unwrap();
    }

    let before_hash = session.state_hash().unwrap();
    let table0 = session
        .nes_chr_view(
            NesChrBankSelect::MappedPatternTable(0),
            NesChrPaletteSelect::Background(0),
            None,
        )
        .unwrap();
    assert_eq!(table0.tile_count, 256);
    assert_eq!((table0.width, table0.height), (128, 128));
    assert!(!table0.bank_map.is_ram);
    assert!(table0.bank_map.all_physical_banks_readable);
    assert_eq!(table0.palette_colors, [0x0f, 0x11, 0x21, 0x31]);
    assert_eq!(
        &table0.tile_indices(1).unwrap()[..8],
        &[2, 3, 0, 1, 2, 3, 0, 1]
    );

    // Tile 1 sits at column 1, row 0 -> pixel offset x = 8..16 on scanline 0.
    assert_eq!(&table0.indices_2bpp[8..16], &[2, 3, 0, 1, 2, 3, 0, 1]);
    let ntsc = NesPalette::default_ntsc();
    assert_eq!(table0.pixels_rgb888[8], ntsc.lookup(0x21, 0));
    assert_eq!(table0.pixels_rgb888[10], ntsc.lookup(0x0f, 0));

    let slot4 = session
        .nes_chr_view(
            NesChrBankSelect::PhysicalBank1k(4),
            NesChrPaletteSelect::Custom([0x0f, 0x16, 0x2a, 0x30]),
            None,
        )
        .unwrap();
    assert_eq!(slot4.tile_count, 64);
    assert_eq!((slot4.width, slot4.height), (128, 32));
    assert_eq!(slot4.tile_indices(2).unwrap(), [2; 64]);
    assert_eq!(slot4.tile_indices(3).unwrap(), [3; 64]);
    assert_eq!(slot4.palette_rgb888[2], ntsc.lookup(0x2a, 0));

    // Invalid selectors are refused with InvalidTarget.
    assert_eq!(
        session.nes_chr_view(
            NesChrBankSelect::MappedPatternTable(2),
            NesChrPaletteSelect::Grayscale,
            None
        ),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        session.nes_chr_view(
            NesChrBankSelect::MappedSlot1k(8),
            NesChrPaletteSelect::Grayscale,
            None
        ),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        session.nes_chr_view(
            NesChrBankSelect::MappedPatternTable(0),
            NesChrPaletteSelect::Background(4),
            None
        ),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(session.state_hash().unwrap(), before_hash);

    // NROM CHR-RAM: edit bytes and read via PhysicalBank4k.
    let ram_rom = nrom_rom(PROG_CTRL_8X8, 0xc000, 0x00, None);
    let mut ram_session = NesSession::boot(NesConfig::ntsc(), &ram_rom, INSTANCE).unwrap();
    ram_session.nes_step(NesStep::Instruction).unwrap();
    ram_session
        .nes_edit(&[
            (NesMemory::ChrRam, 0x0010, 0xff),
            (NesMemory::ChrRam, 0x0018, 0x00),
        ])
        .unwrap();
    let ram_view = ram_session
        .nes_chr_view(
            NesChrBankSelect::PhysicalBank4k(0),
            NesChrPaletteSelect::Grayscale,
            None,
        )
        .unwrap();
    assert!(ram_view.bank_map.is_ram);
    assert_eq!(&ram_view.tile_indices(1).unwrap()[..8], &[1; 8]);
}

#[test]
fn chr_viewer_reads_banked_mmc3_without_clocking_a12_filter() {
    let mut mmc3 = vec![0u8; 16 + 0x8000 + 16 * 1024];
    mmc3[..4].copy_from_slice(b"NES\x1a");
    mmc3[4] = 2; // 32 KiB PRG
    mmc3[5] = 2; // 16 KiB CHR (16 × 1 KiB banks)
    mmc3[6] = 4 << 4 | 0x01; // mapper 4, vertical
    mmc3[7] = 0x08; // NES 2.0
    mmc3[16 + 0x6000..16 + 0x6000 + PROG_MMC3.len()].copy_from_slice(PROG_MMC3);
    mmc3[16 + 0x7ffc..16 + 0x7ffe].copy_from_slice(&0xe000u16.to_le_bytes());
    for bank in 0..16usize {
        let tag = u8::try_from(0xa0 + bank).unwrap_or(0);
        mmc3[16 + 0x8000 + bank * 1024] = tag;
    }
    let system = System::<Nes>::nes_power_on_ines(NesConfig::ntsc(), &mmc3, INSTANCE).unwrap();
    let mut mmc3_session = NesSession::from_system(system);
    mmc3_session.run_frame().unwrap();

    let mmc3_before = mmc3_session.state_hash().unwrap();
    let bank10 = mmc3_session
        .nes_chr_view(
            NesChrBankSelect::PhysicalBank1k(10),
            NesChrPaletteSelect::Grayscale,
            None,
        )
        .unwrap();
    assert_eq!(bank10.bank_map.bank_size_bytes, 1024);
    assert_eq!(bank10.bank_map.mapped_1k_banks[0], 10);
    assert_eq!(bank10.bank_map.mapped_1k_banks[4], 2);
    assert_eq!(bank10.bank_map.mapped_1k_banks[5], 3);
    assert_eq!(bank10.raw_bytes[0], 0xaa);
    assert_eq!(
        mmc3_session.nes_chr_view(
            NesChrBankSelect::PhysicalBank1k(15),
            NesChrPaletteSelect::Grayscale,
            None,
        ),
        Err(DebugError::Unavailable)
    );
    let _ = mmc3_session
        .nes_chr_view(
            NesChrBankSelect::MappedPatternTable(0),
            NesChrPaletteSelect::Grayscale,
            None,
        )
        .unwrap();
    let _ = mmc3_session
        .nes_chr_view(
            NesChrBankSelect::MappedPatternTable(1),
            NesChrPaletteSelect::Grayscale,
            None,
        )
        .unwrap();
    assert_eq!(mmc3_session.state_hash().unwrap(), mmc3_before);
}

fn overflow_oam_edits() -> Vec<(NesMemory, usize, u8)> {
    // Sprites 0..9 at y=19 (lines 20..=27 -> 9 sprites = overflow),
    // sprite 9 at y=22 (lines 23..=30 -> 10 sprites on lines 23..=27),
    // sprites 10..64 hidden at y=239 (screen_y=240).
    let mut edits = vec![
        (NesMemory::Palette, 0x15, 0x16),
        (NesMemory::Palette, 0x16, 0x26),
        (NesMemory::Palette, 0x17, 0x36),
    ];
    let attrs = [0x01u8, 0x41, 0x81, 0xff, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01];
    for (idx, &attr) in attrs.iter().enumerate() {
        let y = if idx == 9 { 22 } else { 19 };
        let x = u8::try_from(16 + idx * 8).unwrap_or(0);
        edits.push((NesMemory::Oam, idx * 4, y));
        edits.push((NesMemory::Oam, idx * 4 + 1, 1));
        edits.push((NesMemory::Oam, idx * 4 + 2, attr));
        edits.push((NesMemory::Oam, idx * 4 + 3, x));
    }
    for idx in 10..64usize {
        edits.push((NesMemory::Oam, idx * 4, 239));
    }
    edits
}

#[test]
fn oam_viewer_decodes_8x8_flips_and_per_scanline_overflow() {
    let chr = sample_chr_8k();
    let rom8 = nrom_rom(PROG_CTRL_8X8, 0xc000, 0x00, Some(&chr));
    let mut s8 = NesSession::boot(NesConfig::ntsc(), &rom8, INSTANCE).unwrap();
    for _ in 0..3 {
        s8.run_frame().unwrap();
    }
    s8.nes_step(NesStep::Instruction).unwrap();
    s8.nes_edit(&overflow_oam_edits()).unwrap();

    let hash8 = s8.state_hash().unwrap();
    let oam = s8.nes_oam_view(None).unwrap();
    assert_eq!(s8.state_hash().unwrap(), hash8);

    assert_eq!(oam.sprite_height, 8);
    assert_eq!(oam.sprites.len(), 64);
    assert!(oam.sprites[0].visible());
    assert!(!oam.sprites[10].visible());
    assert_eq!(oam.sprites[0].screen_y, 20);
    assert_eq!(oam.sprites[0].palette(), 1);
    assert!(!oam.sprites[0].flip_h());
    assert!(!oam.sprites[0].flip_v());
    // Attribute 0xFF masks to 0xE3 (bits 4:2 unimplemented).
    assert_eq!(oam.sprites[3].attributes, 0xe3);
    assert!(oam.sprites[3].behind_background());
    assert!(oam.sprites[3].flip_h());
    assert!(oam.sprites[3].flip_v());

    // Normal vs H-flip vs V-flip on tile 1 (row 0 = [2,3,0,1,2,3,0,1], rows 1..8 = [3;8]).
    assert_eq!(&oam.sprites[0].pixels_2bpp[..8], &[2, 3, 0, 1, 2, 3, 0, 1]);
    assert_eq!(&oam.sprites[1].pixels_2bpp[..8], &[1, 0, 3, 2, 1, 0, 3, 2]);
    assert_eq!(&oam.sprites[2].pixels_2bpp[..8], &[3; 8]);
    assert_eq!(
        &oam.sprites[2].pixels_2bpp[56..64],
        &[2, 3, 0, 1, 2, 3, 0, 1]
    );

    // Sprite RGB888 maps pixel 0 to None (transparent) and 1..=3 to sprite palette 1.
    let rgb0 = oam.sprites[0].pixels_rgb888(&oam.palette);
    assert_eq!(rgb0.len(), 64);
    assert_eq!(rgb0[2], None);
    assert_eq!(rgb0[0], Some(NesPalette::default_ntsc().lookup(0x26, 0)));

    // Per-scanline sprite counts and >8 overflow markers.
    assert_eq!(oam.scanlines[0].count, 0);
    assert_eq!(oam.scanlines[19].count, 0);
    assert_eq!(oam.scanlines[20].count, 9);
    assert!(oam.scanlines[20].overflow);
    assert_eq!(oam.scanlines[20].dropped, 1);
    assert_eq!(
        oam.scanlines[20].rendered_indices,
        [
            Some(0),
            Some(1),
            Some(2),
            Some(3),
            Some(4),
            Some(5),
            Some(6),
            Some(7)
        ]
    );
    assert_eq!(oam.scanlines[23].count, 10);
    assert!(oam.scanlines[23].overflow);
    assert_eq!(oam.scanlines[23].dropped, 2);
    assert_eq!(oam.scanlines[28].count, 1);
    assert!(!oam.scanlines[28].overflow);
    assert_eq!(oam.scanlines[28].rendered_indices[0], Some(9));
    assert_eq!(oam.max_sprites_per_scanline, 10);
    assert_eq!(oam.overflow_scanline_count, 8);
    assert!(oam.any_overflow());
    assert_eq!(
        oam.overflow_scanlines(),
        vec![20, 21, 22, 23, 24, 25, 26, 27]
    );
}

#[test]
fn oam_viewer_decodes_8x16_mode_and_vertical_flip() {
    let chr = sample_chr_8k();
    let rom16 = nrom_rom(PROG_CTRL_8X16, 0xc000, 0x00, Some(&chr));
    let mut s16 = NesSession::boot(NesConfig::ntsc(), &rom16, INSTANCE).unwrap();
    for _ in 0..3 {
        s16.run_frame().unwrap();
    }
    s16.nes_step(NesStep::Instruction).unwrap();
    s16.nes_edit(&[
        (NesMemory::Oam, 0, 30),
        (NesMemory::Oam, 1, 0x03), // bank $1000, tiles $02 (colour 2) and $03 (colour 3)
        (NesMemory::Oam, 2, 0x00),
        (NesMemory::Oam, 3, 40),
        (NesMemory::Oam, 4, 30),
        (NesMemory::Oam, 5, 0x03),
        (NesMemory::Oam, 6, 0x80), // V-flipped: bottom ($03) moves to top half
        (NesMemory::Oam, 7, 56),
    ])
    .unwrap();
    let hash16 = s16.state_hash().unwrap();
    let oam16 = s16.nes_oam_view(None).unwrap();
    assert_eq!(s16.state_hash().unwrap(), hash16);
    assert_eq!(oam16.sprite_height, 16);
    assert_eq!(oam16.sprites[0].pattern_addr, 0x1020);
    assert_eq!(oam16.sprites[0].pixel_count(), 128);
    assert_eq!(oam16.sprites[0].pixel_2bpp(0, 0), Some(2));
    assert_eq!(oam16.sprites[0].pixel_2bpp(0, 8), Some(3));
    assert_eq!(oam16.sprites[1].pixel_2bpp(0, 0), Some(3));
    assert_eq!(oam16.sprites[1].pixel_2bpp(0, 8), Some(2));
}

#[test]
fn palette_viewer_decodes_all_32_entries_grayscale_and_regional_emphasis() {
    let chr = sample_chr_8k();
    let rom = nrom_rom(PROG_PALETTE_MASK, 0xc000, 0x00, Some(&chr));

    for (config, expected_rev, expected_emph, expected_swap) in [
        (NesConfig::ntsc(), PpuRevision::Rp2c02g, 0b001u8, false),
        (NesConfig::pal(), PpuRevision::Rp2c07, 0b010u8, true),
    ] {
        let mut session = NesSession::boot(config, &rom, INSTANCE).unwrap();
        for _ in 0..3 {
            session.run_frame().unwrap();
        }
        session.nes_step(NesStep::Instruction).unwrap();
        let edits: Vec<_> = (0..32usize)
            .filter(|i| !matches!(i, 0x10 | 0x14 | 0x18 | 0x1c))
            .map(|i| {
                (
                    NesMemory::Palette,
                    i,
                    u8::try_from((i + 5) & 0x3f).unwrap_or(0),
                )
            })
            .collect();
        session.nes_edit(&edits).unwrap();

        let before_hash = session.state_hash().unwrap();
        let view = session.nes_palette_view(None).unwrap();
        assert_eq!(session.state_hash().unwrap(), before_hash);

        assert_eq!(view.metadata.revision, expected_rev);
        assert_eq!(view.metadata.mask, 0x21);
        assert!(view.metadata.grayscale);
        assert_eq!(view.metadata.emphasis_rgb, expected_emph);
        assert_eq!(view.metadata.swaps_rg_emphasis, expected_swap);
        assert_eq!(view.metadata.emphasize_red(), !expected_swap);
        assert_eq!(view.metadata.emphasize_green(), expected_swap);
        assert!(!view.metadata.emphasize_blue());

        // Hardware mirrors $3F10/$14/$18/$1C alias $3F00/$04/$08/$0C.
        for mirror in [0x10usize, 0x14, 0x18, 0x1c] {
            let target = mirror - 0x10;
            assert_eq!(
                view.entries[mirror].canonical_index,
                u8::try_from(target).unwrap_or(0)
            );
            assert_eq!(
                view.entries[mirror].raw_color,
                view.entries[target].raw_color
            );
            assert_eq!(
                view.entries[mirror].effective_color,
                view.entries[target].raw_color & 0x30
            );
        }

        let canonical = NesPalette::default_for_revision(expected_rev);
        assert_eq!(view.backdrop, view.entries[0]);
        assert_eq!(
            view.backdrop.base_rgb888,
            canonical.lookup(view.backdrop.raw_color, 0)
        );
        assert_eq!(
            view.backdrop.preview_rgb888,
            canonical.lookup(view.backdrop.effective_color, expected_emph)
        );
        for pal in 0..4 {
            for slot in 0..4 {
                assert_eq!(view.bg_palettes[pal][slot], view.entries[pal * 4 + slot]);
                assert_eq!(
                    view.sprite_palettes[pal][slot],
                    view.entries[16 + pal * 4 + slot]
                );
            }
        }

        // Custom 192-byte .pal override applies cleanly.
        let mut custom_bytes = vec![0u8; PAL_BASE_BYTES];
        for color in 0..64usize {
            let v = u8::try_from(color * 4).unwrap_or(0xff);
            custom_bytes[color * 3] = v;
            custom_bytes[color * 3 + 1] = v.wrapping_add(1);
            custom_bytes[color * 3 + 2] = v.wrapping_add(2);
        }
        let custom = NesPalette::from_pal_bytes(&custom_bytes).unwrap();
        let custom_view = session.nes_palette_view(Some(&custom)).unwrap();
        assert_eq!(
            custom_view.entries[1].base_rgb888,
            custom.lookup(custom_view.entries[1].raw_color, 0)
        );
        assert_eq!(session.state_hash().unwrap(), before_hash);
    }
}

#[test]
fn event_viewer_records_ppu_apu_mapper_dma_nmi_irq_and_sprite0_on_ntsc_grid() {
    let chr = sample_chr_8k();
    let rom = nrom_rom(PROG_EVENTS, PROG_EVENTS_RTI, 0x00, Some(&chr));
    let mut session = NesSession::boot(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    session.nes_events_enabled(true).unwrap();
    assert!(session.nes_events_active());

    let mut saw_ppu_write = false;
    let mut saw_audio_write = false;
    let mut saw_mapper_write = false;
    let mut oam_dma_indices = [false; 256];
    let mut saw_dmc_dma = false;
    let mut saw_nmi = false;
    let mut saw_irq = false;
    let mut saw_sprite0 = false;

    for _ in 0..5 {
        session.run_frame().unwrap();
        let view = session.nes_events_view().unwrap();
        assert_eq!(view.grid, NesEventGrid::from_timing(NesTimingProfile::Ntsc));
        assert_eq!(
            (view.grid.dots_per_line, view.grid.lines_per_frame),
            (341, 262)
        );
        let completed = view.latest_completed().expect("completed event frame");
        assert!(completed.complete);
        let mut prev_seq = None;
        for ev in &completed.events {
            assert!(view.grid.contains(ev.line, ev.dot));
            if let Some(prev) = prev_seq {
                assert!(ev.seq > prev);
            }
            prev_seq = Some(ev.seq);
            match ev.kind {
                NesEventKind::PpuWrite { register, .. } => {
                    assert!((0x2000..=0x2007).contains(&register));
                    saw_ppu_write = true;
                }
                NesEventKind::ApuWrite { address, .. } => {
                    assert!((0x4000..=0x4017).contains(&address));
                    saw_audio_write = true;
                }
                NesEventKind::MapperWrite { address, value } => {
                    assert_eq!(address, 0x8000);
                    assert_eq!(value, 0x55);
                    saw_mapper_write = true;
                }
                NesEventKind::OamDma {
                    source_addr,
                    oam_index,
                    ..
                } => {
                    assert_eq!(source_addr, 0x0200 | u16::from(oam_index));
                    oam_dma_indices[usize::from(oam_index)] = true;
                }
                NesEventKind::DmcDma { address, .. } => {
                    assert!(address >= 0x8000);
                    saw_dmc_dma = true;
                }
                NesEventKind::Nmi => saw_nmi = true,
                NesEventKind::Irq => saw_irq = true,
                NesEventKind::SpriteZeroHit => saw_sprite0 = true,
            }
        }
    }

    assert!(saw_ppu_write);
    assert!(saw_audio_write);
    assert!(saw_mapper_write);
    assert!(oam_dma_indices.iter().all(|&seen| seen));
    assert!(saw_dmc_dma);
    assert!(saw_nmi);
    assert!(saw_irq);
    assert!(saw_sprite0);
    assert!(session.nes_events_view().unwrap().evicted_frames >= 3);
}

#[test]
fn event_viewer_sizes_pal_and_dendy_grids_to_341x312() {
    let chr = sample_chr_8k();
    let rom = nrom_rom(PROG_NAMETABLE, 0xc000, 0x00, Some(&chr));
    for (config, expected_timing, expected_vbl) in [
        (NesConfig::pal(), NesTimingProfile::Pal, 241u16),
        (NesConfig::dendy(), NesTimingProfile::Dendy, 291u16),
    ] {
        let mut session = NesSession::boot(config, &rom, INSTANCE).unwrap();
        session.nes_events_enabled(true).unwrap();
        for _ in 0..3 {
            session.run_frame().unwrap();
        }
        let view = session.nes_events_view().unwrap();
        assert_eq!(view.grid.timing, expected_timing);
        assert_eq!(
            (view.grid.dots_per_line, view.grid.lines_per_frame),
            (341, 312)
        );
        assert_eq!(view.grid.vblank_start_line, expected_vbl);
        assert_eq!(view.grid.pre_render_line, 311);
        let frame = view.latest_completed().unwrap();
        assert!(!frame.events.is_empty());
        assert!(
            frame
                .events
                .iter()
                .all(|ev| view.grid.contains(ev.line, ev.dot))
        );
    }
}

#[test]
fn event_viewer_zero_overhead_when_disabled_and_gated_under_adr0005_claims() {
    let chr = sample_chr_8k();
    let rom = nrom_rom(PROG_NAMETABLE, 0xc000, 0x00, Some(&chr));

    // Disabling returns to zero-overhead Play and preserves exact state_hash parity.
    let mut reference = NesSession::boot(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    let mut toggled = NesSession::boot(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    assert!(!toggled.nes_events_active());
    assert_eq!(toggled.nes_events_view(), Err(DebugError::Unavailable));
    toggled.nes_events_enabled(true).unwrap();
    toggled.run_frame().unwrap();
    reference.run_frame().unwrap();
    assert_eq!(
        toggled.state_hash().unwrap(),
        reference.state_hash().unwrap()
    );

    toggled.nes_events_enabled(false).unwrap();
    assert!(!toggled.nes_events_active());
    assert_eq!(toggled.nes_events_view(), Err(DebugError::Unavailable));
    toggled.run_frame().unwrap();
    reference.run_frame().unwrap();
    assert_eq!(
        toggled.state_hash().unwrap(),
        reference.state_hash().unwrap()
    );

    // ADR-0005 integrity claims gate all viewers and event collection.
    for claim in [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ] {
        // Active event viewer blocks claim entry.
        let mut blocked = NesSession::boot(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
        blocked.nes_events_enabled(true).unwrap();
        assert!(blocked.enter_integrity_claim(claim).is_err());

        // Active claim refuses all PPU viewers and event collector operations.
        let mut claimed = NesSession::boot(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
        claimed.enter_integrity_claim(claim).unwrap();
        assert_eq!(claimed.nes_palette_view(None), Err(DebugError::Refused));
        assert_eq!(claimed.nes_nametable_view(None), Err(DebugError::Refused));
        assert_eq!(
            claimed.nes_chr_view(
                NesChrBankSelect::MappedPatternTable(0),
                NesChrPaletteSelect::Grayscale,
                None
            ),
            Err(DebugError::Refused)
        );
        assert_eq!(claimed.nes_oam_view(None), Err(DebugError::Refused));
        assert_eq!(claimed.nes_ppu_view(None), Err(DebugError::Refused));
        assert_eq!(claimed.nes_events_enabled(true), Err(DebugError::Refused));
        assert_eq!(claimed.nes_events_enabled(false), Err(DebugError::Refused));
        assert_eq!(claimed.nes_events_view(), Err(DebugError::Refused));
        assert_eq!(claimed.nes_clear_events(), Err(DebugError::Refused));

        claimed.leave_integrity_claim();
        assert!(claimed.nes_palette_view(None).is_ok());
        assert!(claimed.nes_events_enabled(true).is_ok());
    }
}

#[test]
fn all_viewers_preserve_state_hash_and_never_clear_vblank_or_irq() {
    let chr = sample_chr_8k();
    let rom = nrom_rom(PROG_HASH_GUARD, 0xc000, 0x00, Some(&chr));
    let mut session = NesSession::boot(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    for _ in 0..4 {
        session.run_frame().unwrap();
    }
    // Step 4 PPU dots (32 half-master ticks) past the exclusive (241, 1) VBlank
    // cut so PPUSTATUS.7 (VBlank) is asserted.
    let target = Time::nes(session.cut().edge + 32);
    assert!(!session.advance_to(target).unwrap());

    let before_hash = session.state_hash().unwrap();
    let before_cpu = session.nes_cpu_view();
    let before_status = session.system().peek_cpu(0x2002);
    let before_4015 = session.system().peek_cpu(0x4015);
    assert_eq!(before_status & 0x80, 0x80);
    assert_eq!(before_4015 & 0x40, 0x40);
    assert_ne!(before_cpu.ppu.signals & 1, 0);

    let pal = session.nes_palette_view(None).unwrap();
    assert_eq!(session.state_hash().unwrap(), before_hash);

    let nt = session.nes_nametable_view(None).unwrap();
    assert!(nt.scroll.write_toggle);
    assert_eq!(session.state_hash().unwrap(), before_hash);

    for (sel, pal_sel) in [
        (
            NesChrBankSelect::MappedPatternTable(0),
            NesChrPaletteSelect::Background(0),
        ),
        (
            NesChrBankSelect::MappedPatternTable(1),
            NesChrPaletteSelect::Sprite(0),
        ),
        (
            NesChrBankSelect::MappedSlot1k(0),
            NesChrPaletteSelect::Grayscale,
        ),
        (
            NesChrBankSelect::PhysicalBank4k(0),
            NesChrPaletteSelect::Custom([0x0f, 0x11, 0x21, 0x31]),
        ),
    ] {
        let _ = session.nes_chr_view(sel, pal_sel, None).unwrap();
        assert_eq!(session.state_hash().unwrap(), before_hash);
    }

    let _ = session.nes_oam_view(None).unwrap();
    assert_eq!(session.state_hash().unwrap(), before_hash);

    let full = session.nes_ppu_view(None).unwrap();
    assert_eq!(full.palette, pal);
    assert_eq!(full.nametable, nt);
    assert_eq!(session.state_hash().unwrap(), before_hash);

    // Verify no $2002 clear, no $2007 refill, no w clear, no $4015 IRQ ack.
    assert_eq!(session.nes_cpu_view(), before_cpu);
    assert_eq!(session.system().peek_cpu(0x2002), before_status);
    assert_eq!(session.system().peek_cpu(0x4015), before_4015);
    assert_eq!(
        session.system().nes_debug_view().ppu_snapshot().read_buffer,
        0x5a
    );
}

#[test]
fn event_viewer_handles_step_back_clear_and_load_state_discontinuities() {
    let chr = sample_chr_8k();
    // STA $4000; STA $8000; JMP $C006.
    let rom = nrom_rom(
        &[
            0xa9, 0x11, 0x8d, 0x00, 0x40, 0x8d, 0x00, 0x80, 0x4c, 0x08, 0xc0,
        ],
        0xc000,
        0x00,
        Some(&chr),
    );
    let mut session = NesSession::boot(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    let saved = session.save_bytes(StateContext::File).unwrap();
    session.nes_events_enabled(true).unwrap();

    // Execute LDA #$11, STA $4000, STA $8000 (first step finishes reset -> LDA).
    for _ in 0..4 {
        session.nes_step(NesStep::Instruction).unwrap();
    }
    let before_back = session.nes_events_view().unwrap();
    let open = before_back.open_frame().expect("open partial frame");
    assert!(open.events.iter().any(|ev| matches!(
        ev.kind,
        NesEventKind::MapperWrite {
            address: 0x8000,
            ..
        }
    )));

    // Step back before STA $8000: APU write remains while future mapper write disappears.
    session.nes_step_back().unwrap();
    let after_back = session.nes_events_view().unwrap();
    let open_after = after_back.open_frame().expect("open partial frame");
    assert!(open_after.events.iter().any(|ev| matches!(
        ev.kind,
        NesEventKind::ApuWrite {
            address: 0x4000,
            ..
        }
    )));
    assert!(!open_after.events.iter().any(|ev| matches!(
        ev.kind,
        NesEventKind::MapperWrite {
            address: 0x8000,
            ..
        }
    )));

    // Manual clear advances epoch and drops retained frames.
    let epoch_before = after_back.epoch;
    session.nes_clear_events().unwrap();
    let cleared = session.nes_events_view().unwrap();
    assert!(cleared.epoch > epoch_before);
    assert!(cleared.frames.is_empty());

    // Loading a savestate triggers a discontinuity and clears stale events.
    session.run_frame().unwrap();
    assert!(!session.nes_events_view().unwrap().frames.is_empty());
    let epoch_pre_load = session.nes_events_view().unwrap().epoch;
    session.load_bytes(StateContext::File, &saved).unwrap();
    let post_load = session.nes_events_view().unwrap();
    assert!(post_load.epoch > epoch_pre_load);
    assert!(post_load.frames.is_empty());
    assert_eq!(decode_tile_2bpp(&[0xaa; 16])[0], 3);
}
