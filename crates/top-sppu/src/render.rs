// SPDX-License-Identifier: MPL-2.0
//! Dot-level BG fetch, OBJ evaluation/fetch, and Mode 0/1 compositor (spec §§2, 4, 5, 7).

use crate::{
    color::{canonical_pixel_code, force_blank_pixel_code},
    memory::PpuRam,
    ppu::{
        BgTileSlot, ObjEvalSample, ObjFetchJob, ObjPixel, ObjSetupPos, PixelSink, PpuCore,
        StagedPixel,
    },
    raster::Raster,
};

/// OBJ `(width, height)` lookup for `OBSEL[7:5]` small (`0`) and large (`1`) sizes (spec §4).
pub(crate) const OBJ_SIZES: [[(u8, u8); 2]; 8] = [
    [(8, 8), (16, 16)],
    [(8, 8), (32, 32)],
    [(8, 8), (64, 64)],
    [(16, 16), (32, 32)],
    [(16, 16), (64, 64)],
    [(32, 32), (64, 64)],
    [(16, 32), (32, 64)],
    [(16, 32), (32, 32)],
];

#[derive(Clone, Copy)]
struct BgPixel {
    cgram_idx: u8,
    priority_hi: bool,
    opaque: bool,
}

impl BgPixel {
    const TRANSPARENT: Self = Self {
        cgram_idx: 0,
        priority_hi: false,
        opaque: false,
    };
}

impl PpuCore {
    pub(crate) fn tick_dot(
        &mut self,
        raster: Raster,
        ram: &PpuRam,
        dot: u16,
        now: u64,
        sink: &mut dyn PixelSink,
    ) {
        if dot == 0 {
            self.begin_line(raster);
        }
        if raster.in_vblank() {
            return;
        }
        let active = !self.force_blank();

        // 1. OBJ evaluation for the following scanline (H=0..=255, spec §§2, 4).
        if active && dot <= 255 {
            self.step_obj_eval(raster, ram, dot);
        }

        // Arm the reverse-order OBJ fetch cursor after evaluation ends.
        if dot == 256 {
            self.obj_fetch_spr_rem = self.obj_selected_count;
            self.obj_fetch_col = 0;
            self.obj_fetch_count = 0;
            self.obj_setup_pos = ObjSetupPos::default();
            self.obj_in_flight = ObjFetchJob::default();
        }

        // 2. BG map and character word fetches on visible lines (H=0..=263, spec §§2, 5).
        if active && raster.is_visible_line() && dot <= 263 {
            self.step_bg_fetch(raster, ram, dot);
        }

        // 3. Staged pixel emission and composition on visible lines (H=23..=278, ADR-0028 §5).
        if raster.is_visible_line() && (23..=278).contains(&dot) {
            self.step_output(raster, ram, dot, now, sink);
        }

        // 4. OBJ attribute setup and VRAM row-word fetch (H=270..=339, spec §§2, 4).
        if active && (270..=339).contains(&dot) {
            self.step_obj_fetch(raster, ram, dot);
        }
    }

    fn begin_line(&mut self, raster: Raster) {
        self.staged_pixel = None;
        self.bg_slots = [[BgTileSlot::default(); 4]; 4];
        self.obj_eval_sample = ObjEvalSample::default();
        self.obj_selected_count = 0;
        self.obj_fetch_spr_rem = 0;
        self.obj_fetch_col = 0;
        self.obj_fetch_count = 0;
        self.obj_setup_pos = ObjSetupPos::default();
        self.obj_in_flight = ObjFetchJob::default();

        if raster.v == 0 {
            self.obj_range_overflow = false;
            self.obj_time_overflow = false;
            self.obj_cur_line = [0; 256];
            self.obj_next_line = [0; 256];
        } else if raster.v == raster.display_end {
            self.obj_cur_line = [0; 256];
            self.obj_next_line = [0; 256];
            if !self.force_blank() {
                self.oam_addr = (self.oam_reload & 0x01ff) << 1;
            }
        } else if raster.is_visible_line() {
            self.obj_cur_line = self.obj_next_line;
            self.obj_next_line = [0; 256];
        }

        if !raster.in_vblank() {
            self.obj_eval_start = if self.oam_priority_rotation {
                (self.oam_addr >> 2).to_le_bytes()[0] & 0x7f
            } else {
                0
            };
        }
    }

    fn step_obj_eval(&mut self, raster: Raster, ram: &PpuRam, dot: u16) {
        let k = (dot >> 1).to_le_bytes()[0];
        if dot & 1 == 0 {
            let entry = self.obj_eval_start.wrapping_add(k) & 0x7f;
            self.oam_active_entry = entry;
            let (x, y, width, height) = self.read_oam_geometry(ram, entry);
            self.obj_eval_sample = ObjEvalSample {
                valid: true,
                entry,
                x,
                y,
                width,
                height,
            };
        } else if self.obj_eval_sample.valid {
            let sample = self.obj_eval_sample;
            self.obj_eval_sample.valid = false;
            let eval_h = if raster.obj_interlace() {
                sample.height >> 1
            } else {
                sample.height
            };
            let cur_y = raster.v.to_le_bytes()[0];
            let dy = cur_y.wrapping_sub(sample.y);
            let y_in_range = dy < eval_h;
            let x_in_range = sample.x == -256 || sample.x + i16::from(sample.width) > 0;
            if y_in_range && x_in_range {
                if self.obj_selected_count < 32 {
                    self.obj_selected[usize::from(self.obj_selected_count)] = sample.entry;
                    self.obj_selected_count += 1;
                } else {
                    self.obj_range_overflow = true;
                }
            }
        }
    }

    fn step_obj_fetch(&mut self, raster: Raster, ram: &PpuRam, dot: u16) {
        let odd = dot & 1 != 0;

        // Fetch VRAM planes for the already-set-up tile (H=272..=339) before
        // setup overwrites `obj_in_flight` on odd dots.
        if dot >= 272 && self.obj_in_flight.valid {
            if !odd {
                self.obj_in_flight.plane01 = ram.read_vram_word(self.obj_in_flight.vram_addr);
            } else {
                let job = self.obj_in_flight;
                self.obj_in_flight.valid = false;
                let plane23 = ram.read_vram_word(job.vram_addr.wrapping_add(8) & 0x7fff);
                self.commit_obj_tile(job, plane23);
            }
        }

        if !odd {
            self.step_obj_setup_even(ram);
        } else {
            self.step_obj_setup_odd(raster, ram);
        }
    }

    fn step_obj_setup_even(&mut self, ram: &PpuRam) {
        self.obj_setup_pos = ObjSetupPos::default();
        while self.obj_fetch_spr_rem > 0 {
            let spr_idx = usize::from(self.obj_fetch_spr_rem - 1);
            let entry = self.obj_selected[spr_idx];
            self.oam_active_entry = entry;
            let (x, y, width, height) = self.read_oam_geometry(ram, entry);
            let cols = width / 8;
            let mut found = None;
            while self.obj_fetch_col < cols {
                let col = self.obj_fetch_col;
                self.obj_fetch_col += 1;
                let tile_x = x + i16::from(col) * 8;
                if tile_x == -256 || (tile_x + 8 > 0 && tile_x < 256) {
                    found = Some(col);
                    break;
                }
            }
            if self.obj_fetch_col >= cols {
                self.obj_fetch_spr_rem -= 1;
                self.obj_fetch_col = 0;
            }
            if let Some(col) = found {
                self.obj_setup_pos = ObjSetupPos {
                    valid: true,
                    entry,
                    x,
                    y,
                    width,
                    height,
                    col,
                };
                return;
            }
        }
    }

    fn step_obj_setup_odd(&mut self, raster: Raster, ram: &PpuRam) {
        if !self.obj_setup_pos.valid {
            return;
        }
        let pos = self.obj_setup_pos;
        self.obj_setup_pos.valid = false;
        if self.obj_fetch_count >= 34 {
            self.obj_time_overflow = true;
            return;
        }
        self.obj_fetch_count += 1;
        let base_oam = usize::from(pos.entry) * 4;
        let tile_num = ram.read_oam_byte(base_oam + 2);
        let attr = ram.read_oam_byte(base_oam + 3);
        let second_table = attr & 0x01 != 0;
        let palette = (attr >> 1) & 0x07;
        let priority = (attr >> 4) & 0x03;
        let hflip = attr & 0x40 != 0;
        let vflip = attr & 0x80 != 0;

        let cur_y = raster.v.to_le_bytes()[0];
        let mut row = cur_y.wrapping_sub(pos.y);
        if raster.obj_interlace() {
            row = row.wrapping_mul(2).wrapping_add(u8::from(raster.field));
        }
        if vflip {
            // Reverses rows inside the full square sprite or inside each square
            // half of a rectangular (16x32 / 32x64) sprite (spec §4).
            row ^= pos.width - 1;
        }
        let tile_col = if hflip {
            (pos.width / 8 - 1) - pos.col
        } else {
            pos.col
        };
        let tile_row = row / 8;
        let fine_y = row & 7;
        let tx = ((tile_num & 0x0f) + tile_col) & 0x0f;
        let ty = (((tile_num >> 4) & 0x0f) + tile_row) & 0x0f;
        let tile = u16::from((ty << 4) | tx);

        let vram_base = u16::from(self.obsel & 0x07) << 13;
        let gap = if second_table {
            (u16::from((self.obsel >> 3) & 0x03) + 1) << 12
        } else {
            0
        };
        let vram_addr = vram_base
            .wrapping_add(gap)
            .wrapping_add(tile * 16)
            .wrapping_add(u16::from(fine_y))
            & 0x7fff;

        self.obj_in_flight = ObjFetchJob {
            valid: true,
            x: pos.x + i16::from(pos.col) * 8,
            vram_addr,
            palette,
            priority,
            hflip,
            plane01: 0,
        };
    }

    fn commit_obj_tile(&mut self, job: ObjFetchJob, plane23: u16) {
        let [p0, p1] = job.plane01.to_le_bytes();
        let [p2, p3] = plane23.to_le_bytes();
        for px in 0..8_u8 {
            let screen_x = job.x + i16::from(px);
            if !(0..256).contains(&screen_x) {
                continue;
            }
            let bit = if job.hflip { px } else { 7 - px };
            let color = ((p0 >> bit) & 1)
                | (((p1 >> bit) & 1) << 1)
                | (((p2 >> bit) & 1) << 2)
                | (((p3 >> bit) & 1) << 3);
            if color != 0 {
                let x_idx = usize::from(screen_x.to_le_bytes()[0]);
                // Reverse fetch order means earlier rotated entries overwrite later ones.
                self.obj_next_line[x_idx] = ObjPixel::new(color, job.palette, job.priority).0;
            }
        }
    }

    pub(crate) fn read_oam_geometry(&self, ram: &PpuRam, entry: u8) -> (i16, u8, u8, u8) {
        let low_base = usize::from(entry) * 4;
        let x_lo = ram.read_oam_byte(low_base);
        let y = ram.read_oam_byte(low_base + 1);
        let hi_byte = ram.read_oam_byte(0x200 + usize::from(entry >> 2));
        let shift = (entry & 3) * 2;
        let x_hi = (hi_byte >> shift) & 1;
        let large = usize::from((hi_byte >> (shift + 1)) & 1);
        let x = if x_hi != 0 {
            i16::from(x_lo) - 256
        } else {
            i16::from(x_lo)
        };
        let size_pair = usize::from((self.obsel >> 5) & 7);
        let (width, height) = OBJ_SIZES[size_pair][large];
        (x, y, width, height)
    }

    fn step_bg_fetch(&mut self, raster: Raster, ram: &PpuRam, dot: u16) {
        let group = (dot >> 3).to_le_bytes()[0];
        let slot = dot.to_le_bytes()[0] & 7;
        match (self.bg_mode(), slot) {
            // Mode 0: M4, M3, M2, M1, P4.0, P3.0, P2.0, P1.0 (all 2bpp).
            (0, 0) => self.fetch_bg_map(raster, ram, 3, group),
            (0, 1) => self.fetch_bg_map(raster, ram, 2, group),
            (0, 2) => self.fetch_bg_map(raster, ram, 1, group),
            (0, 3) => self.fetch_bg_map(raster, ram, 0, group),
            (0, 4) => self.fetch_bg_chr(ram, 3, group, 0, 8),
            (0, 5) => self.fetch_bg_chr(ram, 2, group, 0, 8),
            (0, 6) => self.fetch_bg_chr(ram, 1, group, 0, 8),
            (0, 7) => self.fetch_bg_chr(ram, 0, group, 0, 8),
            // Mode 1: M3, M2, M1, P3.0 (2bpp), P2.0, P2.1 (4bpp), P1.0, P1.1 (4bpp).
            (1, 0) => self.fetch_bg_map(raster, ram, 2, group),
            (1, 1) => self.fetch_bg_map(raster, ram, 1, group),
            (1, 2) => self.fetch_bg_map(raster, ram, 0, group),
            (1, 3) => self.fetch_bg_chr(ram, 2, group, 0, 8),
            (1, 4) => self.fetch_bg_chr(ram, 1, group, 0, 16),
            (1, 5) => self.fetch_bg_chr(ram, 1, group, 1, 16),
            (1, 6) => self.fetch_bg_chr(ram, 0, group, 0, 16),
            (1, 7) => self.fetch_bg_chr(ram, 0, group, 1, 16),
            // Modes 2-7 are deferred to C-SNES-PPU2 (#882).
            _ => {}
        }
    }

    fn fetch_bg_map(&mut self, raster: Raster, ram: &PpuRam, bg: usize, group: u8) {
        let sc = self.bg_sc[bg];
        let map_base = u16::from(sc & 0xfc) << 8;
        let wide = sc & 1 != 0;
        let tall = sc & 2 != 0;
        let large = self.bg_large_tile(bg);
        let tile_shift: u16 = if large { 4 } else { 3 };

        let eff_x = (u16::from(group) * 8).wrapping_add(self.bg_hofs[bg] & 0x03f8);
        let eff_y = raster.v.wrapping_add(self.bg_vofs[bg]) & 0x03ff;
        let map_x = (eff_x >> tile_shift) & if wide { 63 } else { 31 };
        let map_y = (eff_y >> tile_shift) & if tall { 63 } else { 31 };

        let screen_x = map_x >> 5;
        let screen_y = map_y >> 5;
        let screen_offset = (screen_x + if wide { screen_y * 2 } else { screen_y }) * 0x0400;
        let entry_offset = ((map_y & 31) << 5) | (map_x & 31);
        let map_addr = map_base
            .wrapping_add(screen_offset)
            .wrapping_add(entry_offset)
            & 0x7fff;

        let map_word = ram.read_vram_word(map_addr);
        let ring = usize::from(group & 3);
        self.bg_slots[bg][ring].map_word = map_word;
        self.bg_slots[bg][ring].eff_y = eff_y;
    }

    fn fetch_bg_chr(
        &mut self,
        ram: &PpuRam,
        bg: usize,
        group: u8,
        plane_pair: usize,
        words_per_tile: u16,
    ) {
        let ring = usize::from(group & 3);
        let map_word = self.bg_slots[bg][ring].map_word;
        let eff_y = self.bg_slots[bg][ring].eff_y;

        let mut tile = map_word & 0x03ff;
        let hflip = map_word & 0x4000 != 0;
        let vflip = map_word & 0x8000 != 0;
        let fine_y = if vflip { 7 - (eff_y & 7) } else { eff_y & 7 };

        if self.bg_large_tile(bg) {
            let h_sub = (u16::from(group) + (self.bg_hofs[bg] >> 3)) & 1;
            let v_sub = (eff_y >> 3) & 1;
            let tx = if hflip { h_sub ^ 1 } else { h_sub };
            let ty = if vflip { v_sub ^ 1 } else { v_sub };
            tile = (tile + tx + ty * 16) & 0x03ff;
        }

        let chr_base = self.bg_char_base(bg);
        let plane_off = u16::try_from(plane_pair).unwrap_or(0) * 8;
        let char_addr = chr_base
            .wrapping_add(tile * words_per_tile)
            .wrapping_add(plane_off)
            .wrapping_add(fine_y)
            & 0x7fff;
        self.bg_slots[bg][ring].planes[plane_pair] = ram.read_vram_word(char_addr);
    }

    pub(crate) const fn bg_large_tile(&self, bg: usize) -> bool {
        (self.bgmode & (1 << (4 + bg))) != 0
    }

    pub(crate) const fn bg_char_base(&self, bg: usize) -> u16 {
        let byte = self.bg_nba[bg / 2];
        let nibble = if bg & 1 == 0 { byte & 0x0f } else { byte >> 4 };
        (u16::from_le_bytes([nibble, 0]) << 12) & 0x7fff
    }

    fn step_output(
        &mut self,
        raster: Raster,
        ram: &PpuRam,
        dot: u16,
        now: u64,
        sink: &mut dyn PixelSink,
    ) {
        // Emit any pixel prepared on the previous dot at its exact emission edge.
        if let Some(staged) = self.staged_pixel.take() {
            sink.pixel(staged.v, now, staged.code);
        }

        if dot == 23 {
            // H=23 composes x=0 (emitted at t=92) and x=1 (staged for t=96).
            let code0 = self.compose_pixel(ram, 0);
            sink.pixel(raster.v, now, code0);
            let code1 = self.compose_pixel(ram, 1);
            self.staged_pixel = Some(StagedPixel {
                v: raster.v,
                x: 1,
                code: code1,
            });
        } else if dot <= 277 {
            // H=24..=277 composes x = H - 22 (2..=255), staged for emission at the next dot.
            let x = (dot - 22).to_le_bytes()[0];
            let code = self.compose_pixel(ram, x);
            self.staged_pixel = Some(StagedPixel {
                v: raster.v,
                x,
                code,
            });
        }
    }

    fn compose_pixel(&mut self, ram: &PpuRam, x: u8) -> u32 {
        if self.force_blank() {
            return force_blank_pixel_code();
        }
        let mode = self.bg_mode();
        let bg1 = if self.tm & 0x01 != 0 && mode <= 1 {
            self.sample_bg(0, x, mode)
        } else {
            BgPixel::TRANSPARENT
        };
        let bg2 = if self.tm & 0x02 != 0 && mode <= 1 {
            self.sample_bg(1, x, mode)
        } else {
            BgPixel::TRANSPARENT
        };
        let bg3 = if self.tm & 0x04 != 0 && mode <= 1 {
            self.sample_bg(2, x, mode)
        } else {
            BgPixel::TRANSPARENT
        };
        let bg4 = if self.tm & 0x08 != 0 && mode == 0 {
            self.sample_bg(3, x, mode)
        } else {
            BgPixel::TRANSPARENT
        };
        let obj = if self.tm & 0x10 != 0 {
            ObjPixel(self.obj_cur_line[usize::from(x)])
        } else {
            ObjPixel(0)
        };

        let winner = self.resolve_priority(mode, bg1, bg2, bg3, bg4, obj);
        let cgram_idx = if let Some(idx) = winner {
            idx
        } else {
            self.cgram_internal_addr = 0;
            0
        };
        let bgr555 = ram.read_cgram_word(cgram_idx);
        canonical_pixel_code(bgr555, self.brightness())
    }

    fn sample_bg(&mut self, bg: usize, x: u8, mode: u8) -> BgPixel {
        let fine_h = self.bg_hofs[bg] & 7;
        let sx = u16::from(x) + fine_h;
        let ring = usize::from((sx >> 3) & 3);
        let px = (sx & 7).to_le_bytes()[0];
        let slot = self.bg_slots[bg][ring];

        let hflip = slot.map_word & 0x4000 != 0;
        let bit = if hflip { px } else { 7 - px };
        let [p0, p1] = slot.planes[0].to_le_bytes();
        let four_bpp = mode == 1 && bg < 2;
        let color = if four_bpp {
            let [p2, p3] = slot.planes[1].to_le_bytes();
            ((p0 >> bit) & 1)
                | (((p1 >> bit) & 1) << 1)
                | (((p2 >> bit) & 1) << 2)
                | (((p3 >> bit) & 1) << 3)
        } else {
            ((p0 >> bit) & 1) | (((p1 >> bit) & 1) << 1)
        };
        if color == 0 {
            return BgPixel::TRANSPARENT;
        }
        let palette = ((slot.map_word >> 10) & 7).to_le_bytes()[0];
        let priority_hi = slot.map_word & 0x2000 != 0;
        let bg_u8 = u8::try_from(bg).unwrap_or(0);
        let cgram_idx = if mode == 0 {
            bg_u8 * 32 + palette * 4 + color
        } else if four_bpp {
            palette * 16 + color
        } else {
            palette * 4 + color
        };
        // Update internal CGRAM address during indexed BG lookup (spec §3).
        self.cgram_internal_addr = cgram_idx;
        BgPixel {
            cgram_idx,
            priority_hi,
            opaque: true,
        }
    }

    fn resolve_priority(
        &self,
        mode: u8,
        bg1: BgPixel,
        bg2: BgPixel,
        bg3: BgPixel,
        bg4: BgPixel,
        obj: ObjPixel,
    ) -> Option<u8> {
        let obj_color = obj.color();
        let obj_cgram = 0x80 | (obj.palette() << 4) | obj_color;
        let obj_hit = |prio: u8| (obj_color != 0 && obj.priority() == prio).then_some(obj_cgram);
        let bg_hit =
            |bg: BgPixel, hi: bool| (bg.opaque && bg.priority_hi == hi).then_some(bg.cgram_idx);

        match mode {
            // Mode 0: O3 1+ 2+ O2 1- 2- O1 3+ 4+ O0 3- 4-
            0 => obj_hit(3)
                .or_else(|| bg_hit(bg1, true))
                .or_else(|| bg_hit(bg2, true))
                .or_else(|| obj_hit(2))
                .or_else(|| bg_hit(bg1, false))
                .or_else(|| bg_hit(bg2, false))
                .or_else(|| obj_hit(1))
                .or_else(|| bg_hit(bg3, true))
                .or_else(|| bg_hit(bg4, true))
                .or_else(|| obj_hit(0))
                .or_else(|| bg_hit(bg3, false))
                .or_else(|| bg_hit(bg4, false)),
            // Mode 1 with BG3 boost: 3+ O3 1+ 2+ O2 1- 2- O1 O0 3-
            // Mode 1 normal:         O3 1+ 2+ O2 1- 2- O1 3+ O0 3-
            1 if self.bgmode & 0x08 != 0 => bg_hit(bg3, true)
                .or_else(|| obj_hit(3))
                .or_else(|| bg_hit(bg1, true))
                .or_else(|| bg_hit(bg2, true))
                .or_else(|| obj_hit(2))
                .or_else(|| bg_hit(bg1, false))
                .or_else(|| bg_hit(bg2, false))
                .or_else(|| obj_hit(1))
                .or_else(|| obj_hit(0))
                .or_else(|| bg_hit(bg3, false)),
            1 => obj_hit(3)
                .or_else(|| bg_hit(bg1, true))
                .or_else(|| bg_hit(bg2, true))
                .or_else(|| obj_hit(2))
                .or_else(|| bg_hit(bg1, false))
                .or_else(|| bg_hit(bg2, false))
                .or_else(|| obj_hit(1))
                .or_else(|| bg_hit(bg3, true))
                .or_else(|| obj_hit(0))
                .or_else(|| bg_hit(bg3, false)),
            // Modes 2-7 fall back to OBJ + backdrop until #882.
            _ => (obj_color != 0).then_some(obj_cgram),
        }
    }
}
