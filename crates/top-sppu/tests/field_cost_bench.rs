// SPDX-License-Identifier: MPL-2.0
//! Synthetic Mode 1 + 32-sprite field-cost benchmark for the consolidated #651 pass.

use std::time::Instant;
use top_sppu::{PixelSink, Ppu, PpuProfile};

struct ChecksumSink(u64);

impl PixelSink for ChecksumSink {
    fn pixel(&mut self, raster: u16, _master: u64, code: u32) {
        self.0 = self
            .0
            .wrapping_mul(0x9e37_79b9_7f4a_7c15)
            .wrapping_add(u64::from(raster) ^ u64::from(code));
    }
}

/// Synthetic 60-field Mode 1 + 32-sprite catch-up benchmark (ADR-0028 §2 / #880).
#[test]
#[ignore = "field-cost benchmark deferred to the consolidated #651 pass"]
fn synthetic_mode1_sprite_field_cost_benchmark() {
    const FIELDS: u64 = 60;
    const NTSC_FIELD_CLOCKS: u64 = 357_368;

    let mut ppu = Ppu::new(PpuProfile::ntsc_baseline());
    // Populate 4bpp BG1/BG2 tiles, 2bpp BG3 tiles, and 32 active 16x16 sprites.
    for word in 0..4096_u16 {
        let [lo, hi] = (word.wrapping_mul(0x0101)).to_le_bytes();
        ppu.ram.write_vram_low(0x2000 + word, lo);
        ppu.ram.write_vram_high(0x2000 + word, hi);
    }
    for entry in 0..1024_u16 {
        let tile = (entry & 0x3f) | ((entry & 7) << 10);
        let [lo, hi] = tile.to_le_bytes();
        ppu.ram.write_vram_low(entry, lo);
        ppu.ram.write_vram_high(entry, hi);
    }
    for idx in 0..=255_u8 {
        let color = (u16::from(idx) * 127) & 0x7fff;
        ppu.ram.write_cgram_word(idx, color);
    }
    for i in 0..32_u8 {
        let low = usize::from(i) * 4;
        ppu.ram.write_oam_byte(low, i.wrapping_mul(8));
        ppu.ram.write_oam_byte(low + 1, (i & 7).wrapping_mul(24));
        ppu.ram.write_oam_byte(low + 2, i);
        ppu.ram.write_oam_byte(low + 3, 0x30 | ((i & 7) << 1));
    }
    for i in 32..128_u8 {
        ppu.ram.write_oam_byte(usize::from(i) * 4 + 1, 240);
    }
    for &(reg, val) in &[
        (0x2101, 0x00), // 8x8 / 16x16 sprites
        (0x2105, 0x09), // Mode 1 + BG3 priority boost
        (0x2107, 0x00), // BG1 map 0x0000
        (0x2108, 0x00), // BG2 map 0x0000
        (0x2109, 0x00), // BG3 map 0x0000
        (0x210b, 0x22), // BG1/BG2 char base 0x2000
        (0x210c, 0x02), // BG3 char base 0x2000
        (0x212c, 0x17), // BG1 + BG2 + BG3 + OBJ
        (0x2100, 0x0f), // Display ON, brightness 15
    ] {
        ppu.core.write(&mut ppu.raster, &mut ppu.ram, reg, val);
    }

    let mut sink = ChecksumSink(0);
    let started = Instant::now();
    for field in 1..=FIELDS {
        ppu.advance_catch_up_to(field * NTSC_FIELD_CLOCKS, &mut sink);
    }
    let elapsed = started.elapsed();
    assert_ne!(sink.0, 0);
    assert!(elapsed.as_nanos() > 0);
}
