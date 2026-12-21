// SPDX-License-Identifier: MPL-2.0
//! Dot-level BG fetch (Modes 0–7), OBJ evaluation/fetch, mosaic, windows,
//! color math, hi-res/pseudo-hires, and compositor (spec §§2, 4–7).

use crate::{
    color::{canonical_pixel_code, direct_color_bgr555, force_blank_pixel_code},
    memory::PpuRam,
    ppu::{
        BgTileSlot, MosaicBgSample, ObjEvalSample, ObjFetchJob, ObjPixel, ObjSetupPos, PixelSink,
        PpuCore, StagedHalfPixel, StagedPixel,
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
pub(crate) enum WinnerKind {
    Bg1,
    Bg2,
    Bg3,
    Bg4,
    Obj(u8),
    Backdrop,
}

#[derive(Clone, Copy)]
pub(crate) struct ScreenHit {
    pub(crate) bgr555: u16,
    pub(crate) kind: WinnerKind,
}

impl MosaicBgSample {
    pub(crate) const TRANSPARENT: Self = Self {
        opaque: false,
        priority_hi: false,
        direct_color: false,
        index: 0,
        palette: 0,
    };

    fn resolve_bgr555(self, ram: &PpuRam) -> u16 {
        if self.direct_color {
            direct_color_bgr555(self.index, self.palette)
        } else {
            ram.read_cgram_word(self.index)
        }
    }
}

impl PpuCore {
    pub(crate) fn tick_dot_with<S: PixelSink + ?Sized>(
        &mut self,
        raster: Raster,
        ram: &PpuRam,
        dot: u16,
        now: u64,
        sink: &mut S,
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

        // 2. BG map, offset, and character word fetches on visible lines (H=0..=263, spec §§2, 5).
        if active && raster.is_visible_line() && dot <= 263 {
            self.step_bg_fetch(raster, ram, dot);
        }

        // 3. Staged pixel emission and composition on visible lines (H=23..=278, ADR-0028 §5).
        if raster.is_visible_line() && (23..=278).contains(&dot) {
            self.step_output_with(raster, ram, dot, now, sink);
        }

        // 4. OBJ attribute setup and VRAM row-word fetch (H=270..=339, spec §§2, 4).
        if active && (270..=339).contains(&dot) {
            self.step_obj_fetch(raster, ram, dot);
        }
    }

    fn begin_line(&mut self, raster: Raster) {
        self.staged_pixel = None;
        self.staged_half = None;
        self.bg_slots = [[BgTileSlot::default(); 4]; 4];
        self.opt_h_word = 0;
        self.opt_v_word = 0;
        self.mosaic_h_rem = 0;
        self.mosaic_bg = [MosaicBgSample::TRANSPARENT; 4];
        self.prev_main_bgr = 0;
        self.prev_main_eligible = false;
        self.prev_sub_covered = false;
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
            self.mosaic_v_start = 1;
            self.mosaic_v_count = 0;
        } else if raster.v == raster.display_end {
            self.obj_cur_line = [0; 256];
            self.obj_next_line = [0; 256];
            if !self.force_blank() {
                self.oam_addr = (self.oam_reload & 0x01ff) << 1;
            }
        } else if raster.is_visible_line() {
            self.obj_cur_line = self.obj_next_line;
            self.obj_next_line = [0; 256];
            if raster.v == 1 || self.mosaic_v_count == 0 {
                self.mosaic_v_start = raster.v;
                self.mosaic_v_count = self.mosaic >> 4;
            } else {
                self.mosaic_v_count -= 1;
            }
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
            if odd {
                let job = self.obj_in_flight;
                self.obj_in_flight.valid = false;
                let plane23 = ram.read_vram_word(job.vram_addr.wrapping_add(8) & 0x7fff);
                self.commit_obj_tile(job, plane23);
            } else {
                self.obj_in_flight.plane01 = ram.read_vram_word(self.obj_in_flight.vram_addr);
            }
        }

        if odd {
            self.step_obj_setup_odd(raster, ram);
        } else {
            self.step_obj_setup_even(ram);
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

    #[allow(clippy::match_same_arms)] // Keeps the per-mode dot fetch table readable against spec §3.
    fn step_bg_fetch(&mut self, raster: Raster, ram: &PpuRam, dot: u16) {
        let group = (dot >> 3).to_le_bytes()[0];
        let slot = dot.to_le_bytes()[0] & 7;
        let mode = self.bg_mode();
        match (mode, slot) {
            // Mode 0: M4, M3, M2, M1, P4.0, P3.0, P2.0, P1.0 (all 2bpp).
            (0, 0) => self.fetch_bg_map(raster, ram, 3, group, mode),
            (0, 1) => self.fetch_bg_map(raster, ram, 2, group, mode),
            (0, 2) => self.fetch_bg_map(raster, ram, 1, group, mode),
            (0, 3) => self.fetch_bg_map(raster, ram, 0, group, mode),
            (0, 4) => self.fetch_bg_chr(raster, ram, 3, group, 0, 0, 8, None),
            (0, 5) => self.fetch_bg_chr(raster, ram, 2, group, 0, 0, 8, None),
            (0, 6) => self.fetch_bg_chr(raster, ram, 1, group, 0, 0, 8, None),
            (0, 7) => self.fetch_bg_chr(raster, ram, 0, group, 0, 0, 8, None),
            // Mode 1: M3, M2, M1, P3.0 (2bpp), P2.0, P2.1 (4bpp), P1.0, P1.1 (4bpp).
            (1, 0) => self.fetch_bg_map(raster, ram, 2, group, mode),
            (1, 1) => self.fetch_bg_map(raster, ram, 1, group, mode),
            (1, 2) => self.fetch_bg_map(raster, ram, 0, group, mode),
            (1, 3) => self.fetch_bg_chr(raster, ram, 2, group, 0, 0, 8, None),
            (1, 4) => self.fetch_bg_chr(raster, ram, 1, group, 0, 0, 16, None),
            (1, 5) => self.fetch_bg_chr(raster, ram, 1, group, 1, 1, 16, None),
            (1, 6) => self.fetch_bg_chr(raster, ram, 0, group, 0, 0, 16, None),
            (1, 7) => self.fetch_bg_chr(raster, ram, 0, group, 1, 1, 16, None),
            // Mode 2: M2, M1, OH, OV, P2.0, P2.1 (4bpp), P1.0, P1.1 (4bpp).
            (2, 0) => self.fetch_bg_map(raster, ram, 1, group, mode),
            (2, 1) => self.fetch_bg_map(raster, ram, 0, group, mode),
            (2, 2) => self.opt_h_word = self.fetch_opt_word(ram, group, 0),
            (2, 3) => self.opt_v_word = self.fetch_opt_word(ram, group, 8),
            (2, 4) => self.fetch_bg_chr(raster, ram, 1, group, 0, 0, 16, None),
            (2, 5) => self.fetch_bg_chr(raster, ram, 1, group, 1, 1, 16, None),
            (2, 6) => self.fetch_bg_chr(raster, ram, 0, group, 0, 0, 16, None),
            (2, 7) => self.fetch_bg_chr(raster, ram, 0, group, 1, 1, 16, None),
            // Mode 3: M2, M1, P2.0, P2.1 (4bpp), P1.0..P1.3 (8bpp).
            (3, 0) => self.fetch_bg_map(raster, ram, 1, group, mode),
            (3, 1) => self.fetch_bg_map(raster, ram, 0, group, mode),
            (3, 2) => self.fetch_bg_chr(raster, ram, 1, group, 0, 0, 16, None),
            (3, 3) => self.fetch_bg_chr(raster, ram, 1, group, 1, 1, 16, None),
            (3, 4) => self.fetch_bg_chr(raster, ram, 0, group, 0, 0, 32, None),
            (3, 5) => self.fetch_bg_chr(raster, ram, 0, group, 1, 1, 32, None),
            (3, 6) => self.fetch_bg_chr(raster, ram, 0, group, 2, 2, 32, None),
            (3, 7) => self.fetch_bg_chr(raster, ram, 0, group, 3, 3, 32, None),
            // Mode 4: M2, M1, OH/OV (bit 15 selects), P2.0 (2bpp), P1.0..P1.3 (8bpp).
            (4, 0) => self.fetch_bg_map(raster, ram, 1, group, mode),
            (4, 1) => self.fetch_bg_map(raster, ram, 0, group, mode),
            (4, 2) => {
                let word = self.fetch_opt_word(ram, group, 0);
                if word & 0x8000 != 0 {
                    self.opt_h_word = 0;
                    self.opt_v_word = word;
                } else {
                    self.opt_h_word = word;
                    self.opt_v_word = 0;
                }
            }
            (4, 3) => self.fetch_bg_chr(raster, ram, 1, group, 0, 0, 8, None),
            (4, 4) => self.fetch_bg_chr(raster, ram, 0, group, 0, 0, 32, None),
            (4, 5) => self.fetch_bg_chr(raster, ram, 0, group, 1, 1, 32, None),
            (4, 6) => self.fetch_bg_chr(raster, ram, 0, group, 2, 2, 32, None),
            (4, 7) => self.fetch_bg_chr(raster, ram, 0, group, 3, 3, 32, None),
            // Mode 5: M2, M1, P2.0, P2.0' (2bpp hires), P1.0, P1.1, P1.0', P1.1' (4bpp hires).
            (5, 0) => self.fetch_bg_map(raster, ram, 1, group, mode),
            (5, 1) => self.fetch_bg_map(raster, ram, 0, group, mode),
            (5, 2) => self.fetch_bg_chr(raster, ram, 1, group, 0, 0, 8, Some(0)),
            (5, 3) => self.fetch_bg_chr(raster, ram, 1, group, 0, 1, 8, Some(1)),
            (5, 4) => self.fetch_bg_chr(raster, ram, 0, group, 0, 0, 16, Some(0)),
            (5, 5) => self.fetch_bg_chr(raster, ram, 0, group, 1, 1, 16, Some(0)),
            (5, 6) => self.fetch_bg_chr(raster, ram, 0, group, 0, 2, 16, Some(1)),
            (5, 7) => self.fetch_bg_chr(raster, ram, 0, group, 1, 3, 16, Some(1)),
            // Mode 6: M2, M1, OH, OV, P1.0, P1.1, P1.0', P1.1' (4bpp hires + OPT).
            (6, 0) => self.fetch_bg_map(raster, ram, 1, group, mode),
            (6, 1) => self.fetch_bg_map(raster, ram, 0, group, mode),
            (6, 2) => self.opt_h_word = self.fetch_opt_word(ram, group, 0),
            (6, 3) => self.opt_v_word = self.fetch_opt_word(ram, group, 8),
            (6, 4) => self.fetch_bg_chr(raster, ram, 0, group, 0, 0, 16, Some(0)),
            (6, 5) => self.fetch_bg_chr(raster, ram, 0, group, 1, 1, 16, Some(0)),
            (6, 6) => self.fetch_bg_chr(raster, ram, 0, group, 0, 2, 16, Some(1)),
            (6, 7) => self.fetch_bg_chr(raster, ram, 0, group, 1, 3, 16, Some(1)),
            // Mode 7 computes affine map/tile lookups per output dot (§6).
            _ => {}
        }
    }

    pub(crate) fn fetch_opt_word(&self, ram: &PpuRam, group: u8, y_add: u16) -> u16 {
        let sc = self.bg_sc[2];
        let map_base = u16::from(sc & 0xfc) << 8;
        let wide = sc & 1 != 0;
        let tall = sc & 2 != 0;
        let eff_x = (u16::from(group) * 8).wrapping_add(self.bg_hofs[2] & 0x03f8);
        let eff_y = self.bg_vofs[2].wrapping_add(y_add) & 0x03ff;
        let map_x = (eff_x >> 3) & if wide { 63 } else { 31 };
        let map_y = (eff_y >> 3) & if tall { 63 } else { 31 };

        let screen_x = map_x >> 5;
        let screen_y = map_y >> 5;
        let screen_offset = (screen_x + if wide { screen_y * 2 } else { screen_y }) * 0x0400;
        let entry_offset = ((map_y & 31) << 5) | (map_x & 31);
        let map_addr = map_base
            .wrapping_add(screen_offset)
            .wrapping_add(entry_offset)
            & 0x7fff;
        ram.read_vram_word(map_addr)
    }

    fn fetch_bg_map(&mut self, raster: Raster, ram: &PpuRam, bg: usize, group: u8, mode: u8) {
        let sc = self.bg_sc[bg];
        let map_base = u16::from(sc & 0xfc) << 8;
        let wide = sc & 1 != 0;
        let tall = sc & 2 != 0;
        let hires = matches!(mode, 5 | 6);
        let opt_mode = matches!(mode, 2 | 4 | 6);
        let bg_opt_bit: u16 = match bg {
            0 => 0x2000,
            1 => 0x4000,
            _ => 0,
        };
        let use_opt_h = opt_mode && group > 0 && (self.opt_h_word & bg_opt_bit != 0);
        let use_opt_v = opt_mode && group > 0 && (self.opt_v_word & bg_opt_bit != 0);

        let eff_x = if use_opt_h {
            if mode == 6 {
                // Spec §5: Mode 6 applies horizontal replacement in the doubled
                // coordinate before halving it for its map lookup.
                ((u16::from(group) * 16).wrapping_add(self.opt_h_word & 0x03f8)) >> 1
            } else {
                (u16::from(group) * 8).wrapping_add(self.opt_h_word & 0x03f8)
            }
        } else {
            (u16::from(group) * 8).wrapping_add(self.bg_hofs[bg] & 0x03f8)
        };
        let v_scroll = if use_opt_v {
            self.opt_v_word & 0x03ff
        } else {
            self.bg_vofs[bg]
        };
        let eff_y = self.bg_effective_y(raster, bg, v_scroll, hires);

        let large = self.bg_large_tile(bg);
        let x_shift: u16 = if !hires && large { 4 } else { 3 };
        let y_shift: u16 = if large { 4 } else { 3 };
        let map_x = (eff_x >> x_shift) & if wide { 63 } else { 31 };
        let map_y = (eff_y >> y_shift) & if tall { 63 } else { 31 };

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
        self.bg_slots[bg][ring].v_scroll = v_scroll;
        self.bg_slots[bg][ring].opt_h_sub = use_opt_h.then_some((eff_x & 8) != 0);
    }

    #[allow(clippy::too_many_arguments)]
    fn fetch_bg_chr(
        &mut self,
        raster: Raster,
        ram: &PpuRam,
        bg: usize,
        group: u8,
        plane_pair: usize,
        dst_plane: usize,
        words_per_tile: u16,
        hires_half: Option<u16>,
    ) {
        let ring = usize::from(group & 3);
        let slot = self.bg_slots[bg][ring];
        let map_word = slot.map_word;
        let eff_y = self.bg_effective_y(raster, bg, slot.v_scroll, hires_half.is_some());

        let mut tile = map_word & 0x03ff;
        let hflip = map_word & 0x4000 != 0;
        let vflip = map_word & 0x8000 != 0;
        let fine_y = if vflip { 7 - (eff_y & 7) } else { eff_y & 7 };

        if let Some(half) = hires_half {
            let tx = if hflip { half ^ 1 } else { half };
            let ty = if self.bg_large_tile(bg) {
                let v_sub = (eff_y >> 3) & 1;
                if vflip { v_sub ^ 1 } else { v_sub }
            } else {
                0
            };
            tile = (tile + tx + ty * 16) & 0x03ff;
        } else if self.bg_large_tile(bg) {
            let h_sub = if let Some(opt_sub) = slot.opt_h_sub {
                u16::from(opt_sub)
            } else {
                (u16::from(group) + (self.bg_hofs[bg] >> 3)) & 1
            };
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
        self.bg_slots[bg][ring].planes[dst_plane] = ram.read_vram_word(char_addr);
    }

    const fn bg_mosaic_y(&self, raster: Raster, bg: usize) -> u16 {
        if self.mosaic & (1 << bg) != 0 {
            self.mosaic_v_start
        } else {
            raster.v
        }
    }

    fn bg_effective_y(&self, raster: Raster, bg: usize, v_scroll: u16, hires: bool) -> u16 {
        let base_y = self.bg_mosaic_y(raster, bg);
        let y = if hires && raster.screen_interlace() {
            base_y.wrapping_mul(2).wrapping_add(u16::from(raster.field))
        } else {
            base_y
        };
        y.wrapping_add(v_scroll) & 0x03ff
    }

    pub(crate) const fn bg_large_tile(&self, bg: usize) -> bool {
        (self.bgmode & (1 << (4 + bg))) != 0
    }

    pub(crate) const fn bg_char_base(&self, bg: usize) -> u16 {
        let byte = self.bg_nba[bg / 2];
        let nibble = if bg & 1 == 0 { byte & 0x0f } else { byte >> 4 };
        (u16::from_le_bytes([nibble, 0]) << 12) & 0x7fff
    }

    pub(crate) const fn fixed_color_bgr555(&self) -> u16 {
        let r = u16::from_le_bytes([self.coldata_r & 0x1f, 0]);
        let g = u16::from_le_bytes([self.coldata_g & 0x1f, 0]);
        let b = u16::from_le_bytes([self.coldata_b & 0x1f, 0]);
        (b << 10) | (g << 5) | r
    }

    fn step_output_with<S: PixelSink + ?Sized>(
        &mut self,
        raster: Raster,
        ram: &PpuRam,
        dot: u16,
        now: u64,
        sink: &mut S,
    ) {
        // Emit any pixel prepared on the previous dot at its exact emission edge.
        if let Some(staged) = self.staged_pixel.take() {
            if let Some(main_code) = staged.hires_main {
                sink.pixel_with_period(staged.v, now, 2, staged.code);
                self.staged_half = Some(StagedHalfPixel {
                    v: staged.v,
                    h_clock: raster.h + 2,
                    code: main_code,
                });
            } else {
                sink.pixel_with_period(staged.v, now, 4, staged.code);
            }
        }

        if dot == 23 {
            // Mode 7 scroll offsets latch when output begins for the scanline (spec §2).
            self.m7_hofs_latched = self.m7_hofs;
            self.m7_vofs_latched = self.m7_vofs;

            // H=23 composes x=0 (emitted at t=92, plus t=94 if hires) and x=1 (staged for t=96).
            let (code0, main0) = self.compose_pixel(raster, ram, 0);
            if let Some(main_code) = main0 {
                sink.pixel_with_period(raster.v, now, 2, code0);
                self.staged_half = Some(StagedHalfPixel {
                    v: raster.v,
                    h_clock: raster.h + 2,
                    code: main_code,
                });
            } else {
                sink.pixel_with_period(raster.v, now, 4, code0);
            }

            let (code1, main1) = self.compose_pixel(raster, ram, 1);
            self.staged_pixel = Some(StagedPixel {
                v: raster.v,
                x: 1,
                code: code1,
                hires_main: main1,
            });
        } else if dot <= 277 {
            // H=24..=277 composes x = H - 22 (2..=255), staged for emission at the next dot.
            let x = (dot - 22).to_le_bytes()[0];
            let (code, hires_main) = self.compose_pixel(raster, ram, x);
            self.staged_pixel = Some(StagedPixel {
                v: raster.v,
                x,
                code,
                hires_main,
            });
        }
    }

    fn compose_pixel(&mut self, raster: Raster, ram: &PpuRam, x: u8) -> (u32, Option<u32>) {
        // Horizontal mosaic blocks are aligned to x=0 (spec §5).
        let capture_mosaic = x == 0 || self.mosaic_h_rem == 0;
        if capture_mosaic {
            self.mosaic_h_rem = self.mosaic >> 4;
        } else {
            self.mosaic_h_rem -= 1;
        }

        if self.force_blank() {
            return (force_blank_pixel_code(), None);
        }

        let mode = self.bg_mode();
        let extbg = mode == 7 && raster.extbg();
        let hires_bg = matches!(mode, 5 | 6);
        let is_hires_out = raster.is_hires_output(mode);

        let (raw_sub_bgs, raw_main_bgs) = self.sample_all_bgs(raster, ram, x, mode, extbg);
        if capture_mosaic {
            // Spec §5: hires mosaics use the even (sub) sample for the repeated index.
            self.mosaic_bg = raw_sub_bgs;
        }

        let mut sub_bgs = [MosaicBgSample::TRANSPARENT; 4];
        let mut main_bgs = [MosaicBgSample::TRANSPARENT; 4];
        for bg in 0..4 {
            if self.mosaic & (1 << bg) != 0 {
                sub_bgs[bg] = self.mosaic_bg[bg];
                main_bgs[bg] = self.mosaic_bg[bg];
            } else {
                sub_bgs[bg] = raw_sub_bgs[bg];
                main_bgs[bg] = if hires_bg {
                    raw_main_bgs[bg]
                } else {
                    raw_sub_bgs[bg]
                };
            }
        }

        let obj_raw = ObjPixel(self.obj_cur_line[usize::from(x)]);

        // Resolve main screen (updating internal CGRAM address per spec §3).
        let main_hit = self.resolve_screen(
            ram, x, mode, extbg, self.tm, self.tmw, main_bgs, obj_raw, true,
        );
        let main_eligible = self.layer_math_eligible(main_hit.kind);

        // Resolve sub screen independently (skip when `ts == 0`: always uncovered fixed color).
        let (sub_hit, sub_covered) = if self.ts == 0 {
            (
                ScreenHit {
                    bgr555: self.fixed_color_bgr555(),
                    kind: WinnerKind::Backdrop,
                },
                false,
            )
        } else {
            let hit = self.resolve_screen(
                ram, x, mode, extbg, self.ts, self.tsw, sub_bgs, obj_raw, false,
            );
            let covered = !matches!(hit.kind, WinnerKind::Backdrop);
            (hit, covered)
        };
        let bright = self.brightness();
        let math_active = self.cgwsel & 0xf0 != 0 || self.cgadsub & 0x3f != 0;

        let result = if is_hires_out {
            // Spec §7: sub pairs with previous main sample (and previous main eligibility
            // and subscreen coverage) under the current position's color window;
            // main pairs with the current sub sample.
            let (sub_out_bgr, main_out_bgr) = if math_active {
                (
                    self.apply_color_math(
                        sub_hit.bgr555,
                        self.prev_main_bgr,
                        self.prev_main_eligible,
                        self.prev_sub_covered,
                        x,
                    ),
                    self.apply_color_math(
                        main_hit.bgr555,
                        sub_hit.bgr555,
                        main_eligible,
                        sub_covered,
                        x,
                    ),
                )
            } else {
                (sub_hit.bgr555, main_hit.bgr555)
            };
            (
                canonical_pixel_code(sub_out_bgr, bright),
                Some(canonical_pixel_code(main_out_bgr, bright)),
            )
        } else {
            let main_out_bgr = if math_active {
                self.apply_color_math(
                    main_hit.bgr555,
                    sub_hit.bgr555,
                    main_eligible,
                    sub_covered,
                    x,
                )
            } else {
                main_hit.bgr555
            };
            (canonical_pixel_code(main_out_bgr, bright), None)
        };

        self.prev_main_bgr = main_hit.bgr555;
        self.prev_main_eligible = main_eligible;
        self.prev_sub_covered = sub_covered;
        result
    }

    fn sample_all_bgs(
        &self,
        raster: Raster,
        ram: &PpuRam,
        x: u8,
        mode: u8,
        extbg: bool,
    ) -> ([MosaicBgSample; 4], [MosaicBgSample; 4]) {
        let mut sub_bgs = [MosaicBgSample::TRANSPARENT; 4];
        let mut main_bgs = [MosaicBgSample::TRANSPARENT; 4];
        match mode {
            0 => {
                for (bg, dst) in sub_bgs.iter_mut().enumerate() {
                    *dst = self.sample_bg_tiled(bg, x, 0);
                }
            }
            1 => {
                for (bg, dst) in sub_bgs.iter_mut().enumerate().take(3) {
                    *dst = self.sample_bg_tiled(bg, x, 1);
                }
            }
            2..=4 => {
                sub_bgs[0] = self.sample_bg_tiled(0, x, mode);
                sub_bgs[1] = self.sample_bg_tiled(1, x, mode);
            }
            5 => {
                sub_bgs[0] = self.sample_bg_hires(0, x, false);
                main_bgs[0] = self.sample_bg_hires(0, x, true);
                sub_bgs[1] = self.sample_bg_hires(1, x, false);
                main_bgs[1] = self.sample_bg_hires(1, x, true);
            }
            6 => {
                sub_bgs[0] = self.sample_bg_hires(0, x, false);
                main_bgs[0] = self.sample_bg_hires(0, x, true);
            }
            7 => {
                let y1 = self.bg_mosaic_y(raster, 0);
                let byte1 = self.sample_mode7_byte(ram, x, y1);
                if byte1 != 0 {
                    sub_bgs[0] = MosaicBgSample {
                        opaque: true,
                        priority_hi: false,
                        direct_color: self.cgwsel & 0x01 != 0,
                        index: byte1,
                        palette: 0,
                    };
                }
                if extbg {
                    let y2 = self.bg_mosaic_y(raster, 1);
                    let byte2 = if y2 == y1 {
                        byte1
                    } else {
                        self.sample_mode7_byte(ram, x, y2)
                    };
                    let color = byte2 & 0x7f;
                    if color != 0 {
                        sub_bgs[1] = MosaicBgSample {
                            opaque: true,
                            priority_hi: byte2 & 0x80 != 0,
                            direct_color: false,
                            index: color,
                            palette: 0,
                        };
                    }
                }
            }
            _ => {}
        }
        (sub_bgs, main_bgs)
    }

    fn sample_bg_tiled(&self, bg: usize, x: u8, mode: u8) -> MosaicBgSample {
        let fine_h = self.bg_hofs[bg] & 7;
        let sx = u16::from(x) + fine_h;
        let ring = usize::from((sx >> 3) & 3);
        let px = (sx & 7).to_le_bytes()[0];
        let slot = self.bg_slots[bg][ring];

        let hflip = slot.map_word & 0x4000 != 0;
        let bit = if hflip { px } else { 7 - px };
        let [p0, p1] = slot.planes[0].to_le_bytes();

        let eight_bpp = matches!(mode, 3 | 4) && bg == 0;
        let four_bpp = (mode == 1 && bg < 2) || mode == 2 || (mode == 3 && bg == 1);

        let color = if eight_bpp {
            let [p2, p3] = slot.planes[1].to_le_bytes();
            let [p4, p5] = slot.planes[2].to_le_bytes();
            let [p6, p7] = slot.planes[3].to_le_bytes();
            ((p0 >> bit) & 1)
                | (((p1 >> bit) & 1) << 1)
                | (((p2 >> bit) & 1) << 2)
                | (((p3 >> bit) & 1) << 3)
                | (((p4 >> bit) & 1) << 4)
                | (((p5 >> bit) & 1) << 5)
                | (((p6 >> bit) & 1) << 6)
                | (((p7 >> bit) & 1) << 7)
        } else if four_bpp {
            let [p2, p3] = slot.planes[1].to_le_bytes();
            ((p0 >> bit) & 1)
                | (((p1 >> bit) & 1) << 1)
                | (((p2 >> bit) & 1) << 2)
                | (((p3 >> bit) & 1) << 3)
        } else {
            ((p0 >> bit) & 1) | (((p1 >> bit) & 1) << 1)
        };
        if color == 0 {
            return MosaicBgSample::TRANSPARENT;
        }

        let palette = ((slot.map_word >> 10) & 7).to_le_bytes()[0];
        let priority_hi = slot.map_word & 0x2000 != 0;
        if eight_bpp {
            MosaicBgSample {
                opaque: true,
                priority_hi,
                direct_color: self.cgwsel & 0x01 != 0,
                index: color,
                palette,
            }
        } else {
            let bg_u8 = u8::try_from(bg).unwrap_or(0);
            let cgram_idx = if mode == 0 {
                bg_u8 * 32 + palette * 4 + color
            } else if four_bpp {
                palette * 16 + color
            } else {
                palette * 4 + color
            };
            MosaicBgSample {
                opaque: true,
                priority_hi,
                direct_color: false,
                index: cgram_idx,
                palette,
            }
        }
    }

    fn sample_bg_hires(&self, bg: usize, x: u8, odd_sample: bool) -> MosaicBgSample {
        let fine_h = self.bg_hofs[bg] & 7;
        let sx = u16::from(x) + fine_h;
        let ring = usize::from((sx >> 3) & 3);
        let half = usize::from((sx >> 2) & 1);
        let px_in_half = (((sx & 3) * 2) + u16::from(odd_sample)).to_le_bytes()[0];
        let slot = self.bg_slots[bg][ring];

        let hflip = slot.map_word & 0x4000 != 0;
        let bit = if hflip { px_in_half } else { 7 - px_in_half };

        let four_bpp = bg == 0;
        let color = if four_bpp {
            let base = half * 2;
            let [p0, p1] = slot.planes[base].to_le_bytes();
            let [p2, p3] = slot.planes[base + 1].to_le_bytes();
            ((p0 >> bit) & 1)
                | (((p1 >> bit) & 1) << 1)
                | (((p2 >> bit) & 1) << 2)
                | (((p3 >> bit) & 1) << 3)
        } else {
            let [p0, p1] = slot.planes[half].to_le_bytes();
            ((p0 >> bit) & 1) | (((p1 >> bit) & 1) << 1)
        };
        if color == 0 {
            return MosaicBgSample::TRANSPARENT;
        }
        let palette = ((slot.map_word >> 10) & 7).to_le_bytes()[0];
        let priority_hi = slot.map_word & 0x2000 != 0;
        let cgram_idx = if four_bpp {
            palette * 16 + color
        } else {
            palette * 4 + color
        };
        MosaicBgSample {
            opaque: true,
            priority_hi,
            direct_color: false,
            index: cgram_idx,
            palette,
        }
    }

    #[allow(clippy::many_single_char_names)] // Standard Mode 7 affine matrix names (a, b, c, d, x).
    pub(crate) fn sample_mode7_byte(&self, ram: &PpuRam, x: u8, line_y: u16) -> u8 {
        // Full-line H/V flips preserve identical output across any mid-line cut (spec §6).
        let x_eff = if self.m7sel & 0x01 != 0 {
            255_i32 - i32::from(x)
        } else {
            i32::from(x)
        };
        let y_eff = if self.m7sel & 0x02 != 0 {
            255_i32 - i32::from(line_y)
        } else {
            i32::from(line_y)
        };

        let dx = m7_clip(i32::from(self.m7_hofs_latched) - i32::from(self.m7x));
        let dy = m7_clip(i32::from(self.m7_vofs_latched) - i32::from(self.m7y));
        let a = i32::from(self.m7a);
        let b = i32::from(self.m7b);
        let c = i32::from(self.m7c);
        let d = i32::from(self.m7d);

        // Each origin product individually rounds down to a multiple of 64 (spec §6).
        let org_x =
            ((a * dx) & !63) + ((b * dy) & !63) + ((b * y_eff) & !63) + (i32::from(self.m7x) << 8);
        let org_y =
            ((c * dx) & !63) + ((d * dy) & !63) + ((d * y_eff) & !63) + (i32::from(self.m7y) << 8);
        let src_x = (org_x + a * x_eff) >> 8;
        let src_y = (org_y + c * x_eff) >> 8;

        let out_of_range = !((0..1024).contains(&src_x) && (0..1024).contains(&src_y));
        if out_of_range && (self.m7sel & 0x80 != 0) {
            if self.m7sel & 0x40 == 0 {
                return 0;
            }
            let px = (src_x & 7).to_le_bytes()[0];
            let py = (src_y & 7).to_le_bytes()[0];
            let word_addr = u16::from(py) * 8 + u16::from(px);
            return ram.read_vram_word(word_addr).to_le_bytes()[1];
        }

        let col_bytes = (src_x & 0x03ff).to_le_bytes();
        let row_bytes = (src_y & 0x03ff).to_le_bytes();
        let wx = u16::from_le_bytes([col_bytes[0], col_bytes[1]]);
        let wy = u16::from_le_bytes([row_bytes[0], row_bytes[1]]);
        let map_addr = ((wy >> 3) << 7) | (wx >> 3);
        let tile = u16::from(ram.read_vram_word(map_addr).to_le_bytes()[0]);
        let char_addr = tile * 64 + (wy & 7) * 8 + (wx & 7);
        ram.read_vram_word(char_addr).to_le_bytes()[1]
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve_screen(
        &mut self,
        ram: &PpuRam,
        x: u8,
        mode: u8,
        extbg: bool,
        enable_mask: u8,
        window_mask: u8,
        bgs: [MosaicBgSample; 4],
        obj_raw: ObjPixel,
        is_main: bool,
    ) -> ScreenHit {
        let mut active_bgs = [MosaicBgSample::TRANSPARENT; 4];
        for (bg, dst) in active_bgs.iter_mut().enumerate() {
            let bit = 1u8 << bg;
            if enable_mask & bit != 0
                && !((window_mask & bit != 0) && self.window_active(bg, x))
                && bgs[bg].opaque
            {
                *dst = bgs[bg];
                if is_main && mode <= 6 && !bgs[bg].direct_color {
                    // Spec §3: Mesen2 updates internal CGRAM address during
                    // ordinary indexed BG lookups, including losing candidates.
                    self.cgram_internal_addr = bgs[bg].index;
                }
            }
        }
        let obj = if enable_mask & 0x10 != 0
            && obj_raw.0 != 0
            && !((window_mask & 0x10 != 0) && self.window_active(4, x))
        {
            obj_raw
        } else {
            ObjPixel(0)
        };

        if let Some(hit) = self.resolve_priority(ram, mode, extbg, active_bgs, obj) {
            return hit;
        }
        if is_main {
            self.cgram_internal_addr = 0;
            ScreenHit {
                bgr555: ram.read_cgram_word(0),
                kind: WinnerKind::Backdrop,
            }
        } else {
            ScreenHit {
                bgr555: self.fixed_color_bgr555(),
                kind: WinnerKind::Backdrop,
            }
        }
    }

    pub(crate) fn resolve_priority(
        &self,
        ram: &PpuRam,
        mode: u8,
        extbg: bool,
        bgs: [MosaicBgSample; 4],
        obj: ObjPixel,
    ) -> Option<ScreenHit> {
        let obj_color = obj.color();
        let obj_pal = obj.palette();
        let obj_hit = |prio: u8| {
            (obj_color != 0 && obj.priority() == prio).then(|| ScreenHit {
                bgr555: ram.read_cgram_word(0x80 | (obj_pal << 4) | obj_color),
                kind: WinnerKind::Obj(obj_pal),
            })
        };
        let bg_hit = |bg: usize, hi: bool| {
            let sample = bgs[bg];
            (sample.opaque && sample.priority_hi == hi).then(|| ScreenHit {
                bgr555: sample.resolve_bgr555(ram),
                kind: match bg {
                    0 => WinnerKind::Bg1,
                    1 => WinnerKind::Bg2,
                    2 => WinnerKind::Bg3,
                    _ => WinnerKind::Bg4,
                },
            })
        };
        let bg1_any = || {
            let sample = bgs[0];
            sample.opaque.then(|| ScreenHit {
                bgr555: sample.resolve_bgr555(ram),
                kind: WinnerKind::Bg1,
            })
        };

        match mode {
            // Mode 0: O3 1+ 2+ O2 1- 2- O1 3+ 4+ O0 3- 4-
            0 => obj_hit(3)
                .or_else(|| bg_hit(0, true))
                .or_else(|| bg_hit(1, true))
                .or_else(|| obj_hit(2))
                .or_else(|| bg_hit(0, false))
                .or_else(|| bg_hit(1, false))
                .or_else(|| obj_hit(1))
                .or_else(|| bg_hit(2, true))
                .or_else(|| bg_hit(3, true))
                .or_else(|| obj_hit(0))
                .or_else(|| bg_hit(2, false))
                .or_else(|| bg_hit(3, false)),
            // Mode 1 boost: 3+ O3 1+ 2+ O2 1- 2- O1 O0 3-
            1 if self.bgmode & 0x08 != 0 => bg_hit(2, true)
                .or_else(|| obj_hit(3))
                .or_else(|| bg_hit(0, true))
                .or_else(|| bg_hit(1, true))
                .or_else(|| obj_hit(2))
                .or_else(|| bg_hit(0, false))
                .or_else(|| bg_hit(1, false))
                .or_else(|| obj_hit(1))
                .or_else(|| obj_hit(0))
                .or_else(|| bg_hit(2, false)),
            // Mode 1 normal: O3 1+ 2+ O2 1- 2- O1 3+ O0 3-
            1 => obj_hit(3)
                .or_else(|| bg_hit(0, true))
                .or_else(|| bg_hit(1, true))
                .or_else(|| obj_hit(2))
                .or_else(|| bg_hit(0, false))
                .or_else(|| bg_hit(1, false))
                .or_else(|| obj_hit(1))
                .or_else(|| bg_hit(2, true))
                .or_else(|| obj_hit(0))
                .or_else(|| bg_hit(2, false)),
            // Modes 2, 3, 4, 5: O3 1+ O2 2+ O1 1- O0 2-
            2..=5 => obj_hit(3)
                .or_else(|| bg_hit(0, true))
                .or_else(|| obj_hit(2))
                .or_else(|| bg_hit(1, true))
                .or_else(|| obj_hit(1))
                .or_else(|| bg_hit(0, false))
                .or_else(|| obj_hit(0))
                .or_else(|| bg_hit(1, false)),
            // Mode 6: O3 1+ O2 O1 O0 1-
            6 => obj_hit(3)
                .or_else(|| bg_hit(0, true))
                .or_else(|| obj_hit(2))
                .or_else(|| obj_hit(1))
                .or_else(|| obj_hit(0))
                .or_else(|| bg_hit(0, false)),
            // Mode 7 EXTBG: O3 O2 2+ O1 1 O0 2-
            7 if extbg => obj_hit(3)
                .or_else(|| obj_hit(2))
                .or_else(|| bg_hit(1, true))
                .or_else(|| obj_hit(1))
                .or_else(bg1_any)
                .or_else(|| obj_hit(0))
                .or_else(|| bg_hit(1, false)),
            // Mode 7 normal: O3 O2 O1 1 O0
            _ => obj_hit(3)
                .or_else(|| obj_hit(2))
                .or_else(|| obj_hit(1))
                .or_else(bg1_any)
                .or_else(|| obj_hit(0)),
        }
    }

    pub(crate) fn window_active(&self, target: usize, x: u8) -> bool {
        let byte = self.w_sel[target / 2];
        let nibble = if target & 1 == 0 {
            byte & 0x0f
        } else {
            byte >> 4
        };
        let w1_inv = nibble & 0x01 != 0;
        let w1_en = nibble & 0x02 != 0;
        let w2_inv = nibble & 0x04 != 0;
        let w2_en = nibble & 0x08 != 0;
        let w1 = (x >= self.wh[0] && x <= self.wh[1]) ^ w1_inv;
        let w2 = (x >= self.wh[2] && x <= self.wh[3]) ^ w2_inv;
        match (w1_en, w2_en) {
            (false, false) => false,
            (true, false) => w1,
            (false, true) => w2,
            (true, true) => {
                let logic = if target < 4 {
                    (self.w_log[0] >> (target * 2)) & 0x03
                } else {
                    (self.w_log[1] >> ((target - 4) * 2)) & 0x03
                };
                match logic {
                    0 => w1 || w2,
                    1 => w1 && w2,
                    2 => w1 ^ w2,
                    _ => !(w1 ^ w2),
                }
            }
        }
    }

    pub(crate) const fn layer_math_eligible(&self, kind: WinnerKind) -> bool {
        match kind {
            WinnerKind::Bg1 => self.cgadsub & 0x01 != 0,
            WinnerKind::Bg2 => self.cgadsub & 0x02 != 0,
            WinnerKind::Bg3 => self.cgadsub & 0x04 != 0,
            WinnerKind::Bg4 => self.cgadsub & 0x08 != 0,
            // Spec §7: OBJ palettes 0..=3 are exempt from color math; 4..=7 are eligible.
            WinnerKind::Obj(pal) => (self.cgadsub & 0x10 != 0) && pal >= 4,
            WinnerKind::Backdrop => self.cgadsub & 0x20 != 0,
        }
    }

    pub(crate) fn apply_color_math(
        &self,
        primary_bgr: u16,
        paired_bgr: u16,
        eligible: bool,
        sub_covered: bool,
        x: u8,
    ) -> u16 {
        let in_cw = self.window_active(5, x);
        let clip_mode = (self.cgwsel >> 6) & 3;
        let prevent_mode = (self.cgwsel >> 4) & 3;
        let clip_black = match clip_mode {
            0 => false,
            1 => !in_cw,
            2 => in_cw,
            _ => true,
        };
        let prevent_math = match prevent_mode {
            0 => false,
            1 => !in_cw,
            2 => in_cw,
            _ => true,
        };
        let primary = if clip_black { 0 } else { primary_bgr };
        if prevent_math || !eligible {
            return primary;
        }
        let use_sub = self.cgwsel & 0x02 != 0;
        let (secondary, sub_fallback) = if use_sub {
            if sub_covered {
                (paired_bgr, false)
            } else {
                (self.fixed_color_bgr555(), true)
            }
        } else {
            (self.fixed_color_bgr555(), false)
        };
        let subtract = self.cgadsub & 0x80 != 0;
        // Spec §7: suppress half on sub-to-fixed fallback and clip-to-black modes 1/2;
        // Mesen2 baseline preserves half in unconditional clip mode 3.
        let half_suppressed_by_clip = clip_black && matches!(clip_mode, 1 | 2);
        let half = (self.cgadsub & 0x40 != 0) && !sub_fallback && !half_suppressed_by_clip;

        let pr = (primary & 0x1f).to_le_bytes()[0];
        let pg = ((primary >> 5) & 0x1f).to_le_bytes()[0];
        let pb = ((primary >> 10) & 0x1f).to_le_bytes()[0];
        let sr = (secondary & 0x1f).to_le_bytes()[0];
        let sg = ((secondary >> 5) & 0x1f).to_le_bytes()[0];
        let sb = ((secondary >> 10) & 0x1f).to_le_bytes()[0];

        let r = mix_channel(pr, sr, subtract, half);
        let g = mix_channel(pg, sg, subtract, half);
        let b = mix_channel(pb, sb, subtract, half);
        (u16::from(b) << 10) | (u16::from(g) << 5) | u16::from(r)
    }
}

const fn m7_clip(diff: i32) -> i32 {
    if diff & 0x2000 != 0 {
        diff | !0x03ff_i32
    } else {
        diff & 0x03ff
    }
}

fn mix_channel(primary: u8, secondary: u8, subtract: bool, half: bool) -> u8 {
    if subtract {
        let diff = primary.saturating_sub(secondary);
        if half { diff >> 1 } else { diff }
    } else {
        let sum = primary + secondary;
        let val = if half { sum >> 1 } else { sum };
        val.min(31)
    }
}

impl PpuCore {
    /// Fast uninterrupted visible scanline path for Mode 1 (no color math) and
    /// Mode 7 (no EXTBG, fixed-color or no color math) when `mosaic == 0`,
    /// `tmw == 0`, `tsw == 0`, `ts == 0`, not hires/force-blank, and no
    /// external latch or staged half-dot is pending.
    ///
    /// Bit-identical to stepping `tick_clock_with` across dots `0..=last_dot`
    /// (`278` when `full_output`, else `275`).
    pub(crate) fn try_render_visible_line_fast<S: PixelSink + ?Sized>(
        &mut self,
        raster: &mut Raster,
        ram: &PpuRam,
        line_start: u64,
        full_output: bool,
        master: &mut u64,
        sink: &mut S,
    ) -> bool {
        let mode = self.bg_mode();
        if mode == 7 && !raster.extbg() && self.cgwsel & 0xf2 == 0 {
            self.render_mode7_line_fast(raster, ram, line_start, full_output, master, sink);
            return true;
        }
        if mode == 1 && self.cgwsel & 0xf0 == 0 && self.cgadsub.trailing_zeros() >= 6 {
            self.render_mode1_line_fast(raster, ram, line_start, full_output, master, sink);
            return true;
        }
        false
    }

    fn eval_obj_line_fast(&mut self, raster: Raster, ram: &PpuRam) {
        let oam = ram.oam();
        let size_pair = usize::from((self.obsel >> 5) & 7);
        let sizes = OBJ_SIZES[size_pair];
        let obj_interlace = raster.obj_interlace();
        let cur_y = raster.v.to_le_bytes()[0];
        let start = self.obj_eval_start;
        let mut last = ObjEvalSample::default();
        for k in 0..128_u8 {
            let entry = start.wrapping_add(k) & 0x7f;
            let low_base = usize::from(entry) * 4;
            let x_lo = oam.get(low_base).copied().unwrap_or(0);
            let y = oam.get(low_base + 1).copied().unwrap_or(0);
            let hi_byte = oam
                .get(0x200 + usize::from(entry >> 2))
                .copied()
                .unwrap_or(0);
            let shift = (entry & 3) * 2;
            let x_hi = (hi_byte >> shift) & 1;
            let large = usize::from((hi_byte >> (shift + 1)) & 1);
            let x = if x_hi != 0 {
                i16::from(x_lo) - 256
            } else {
                i16::from(x_lo)
            };
            let (width, height) = sizes[large];
            last = ObjEvalSample {
                valid: false,
                entry,
                x,
                y,
                width,
                height,
            };
            let eval_h = if obj_interlace { height >> 1 } else { height };
            let dy = cur_y.wrapping_sub(y);
            if dy < eval_h && (x == -256 || x + i16::from(width) > 0) {
                if self.obj_selected_count < 32 {
                    self.obj_selected[usize::from(self.obj_selected_count)] = entry;
                    self.obj_selected_count += 1;
                } else {
                    self.obj_range_overflow = true;
                }
            }
        }
        self.oam_active_entry = last.entry;
        self.obj_eval_sample = last;
        self.obj_fetch_spr_rem = self.obj_selected_count;
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_line_fast<S: PixelSink + ?Sized>(
        &mut self,
        raster: &mut Raster,
        ram: &PpuRam,
        line_start: u64,
        full_output: bool,
        master: &mut u64,
        codes: &[u32; 256],
        sink: &mut S,
    ) {
        let (last_dot, pixel_count, emit_count): (u16, usize, usize) = if full_output {
            (278, 256, 256)
        } else {
            (275, 254, 253)
        };
        sink.pixel_run(raster.v, line_start + 92, 4, &codes[..emit_count]);
        self.staged_pixel = if full_output {
            None
        } else {
            let last_x = (pixel_count - 1).to_le_bytes()[0];
            Some(StagedPixel {
                v: raster.v,
                x: last_x,
                code: codes[pixel_count - 1],
                hires_main: None,
            })
        };
        if self.obj_selected_count > 0 {
            for dot in 270..=last_dot {
                self.step_obj_fetch(*raster, ram, dot);
            }
        }
        raster.h = last_dot * 4;
        *master = line_start + u64::from(raster.h) + 1;
    }

    #[allow(clippy::too_many_lines, clippy::many_single_char_names)]
    fn render_mode7_line_fast<S: PixelSink + ?Sized>(
        &mut self,
        raster: &mut Raster,
        ram: &PpuRam,
        line_start: u64,
        full_output: bool,
        master: &mut u64,
        sink: &mut S,
    ) {
        let cur_raster = *raster;
        self.begin_line(cur_raster);
        self.eval_obj_line_fast(cur_raster, ram);
        self.m7_hofs_latched = self.m7_hofs;
        self.m7_vofs_latched = self.m7_vofs;

        let pixel_count: usize = if full_output { 256 } else { 254 };
        let flip_x = self.m7sel & 0x01 != 0;
        let y_eff = if self.m7sel & 0x02 != 0 {
            255_i32 - i32::from(cur_raster.v)
        } else {
            i32::from(cur_raster.v)
        };
        let dx = m7_clip(i32::from(self.m7_hofs_latched) - i32::from(self.m7x));
        let dy = m7_clip(i32::from(self.m7_vofs_latched) - i32::from(self.m7y));
        let a = i32::from(self.m7a);
        let b = i32::from(self.m7b);
        let c = i32::from(self.m7c);
        let d = i32::from(self.m7d);
        let org_x =
            ((a * dx) & !63) + ((b * dy) & !63) + ((b * y_eff) & !63) + (i32::from(self.m7x) << 8);
        let org_y =
            ((c * dx) & !63) + ((d * dy) & !63) + ((d * y_eff) & !63) + (i32::from(self.m7y) << 8);
        let mut cur_x = if flip_x { org_x + a * 255 } else { org_x };
        let mut cur_y = if flip_x { org_y + c * 255 } else { org_y };
        let step_x = if flip_x { -a } else { a };
        let step_y = if flip_x { -c } else { c };

        let clip_oob = self.m7sel & 0x80 != 0;
        let repeat_tile0 = self.m7sel & 0x40 != 0;
        let direct_color = self.cgwsel & 0x01 != 0;
        let bg1_en = self.tm & 0x01 != 0;
        let obj_en = self.tm & 0x10 != 0;
        let bright = self.brightness();
        let backdrop_bgr = ram.read_cgram_word(0);
        let fixed_bgr = self.fixed_color_bgr555();
        let fixed_r = (fixed_bgr & 0x1f).to_le_bytes()[0];
        let fixed_g = ((fixed_bgr >> 5) & 0x1f).to_le_bytes()[0];
        let fixed_b = ((fixed_bgr >> 10) & 0x1f).to_le_bytes()[0];
        let subtract = self.cgadsub & 0x80 != 0;
        let half = self.cgadsub & 0x40 != 0;
        let bg1_math = self.cgadsub & 0x01 != 0;
        let obj_math = self.cgadsub & 0x10 != 0;
        let backdrop_math = self.cgadsub & 0x20 != 0;
        let vram = ram.vram();
        let mut cgram_addr = self.cgram_internal_addr;
        let mut codes = [0u32; 256];
        let mut last_bg1 = MosaicBgSample::TRANSPARENT;
        let mut last_main_bgr = 0u16;
        let mut last_eligible = false;

        let mix = |bgr: u16| -> u16 {
            let pr = (bgr & 0x1f).to_le_bytes()[0];
            let pg = ((bgr >> 5) & 0x1f).to_le_bytes()[0];
            let pb = ((bgr >> 10) & 0x1f).to_le_bytes()[0];
            let r = mix_channel(pr, fixed_r, subtract, half);
            let g = mix_channel(pg, fixed_g, subtract, half);
            let b = mix_channel(pb, fixed_b, subtract, half);
            (u16::from(b) << 10) | (u16::from(g) << 5) | u16::from(r)
        };

        for (x, dst) in codes[..pixel_count].iter_mut().enumerate() {
            let src_x = cur_x >> 8;
            let src_y = cur_y >> 8;
            cur_x += step_x;
            cur_y += step_y;

            let byte1 = if !((0..1024).contains(&src_x) && (0..1024).contains(&src_y)) && clip_oob {
                if repeat_tile0 {
                    let px = (src_x & 7).to_le_bytes()[0];
                    let py = (src_y & 7).to_le_bytes()[0];
                    let word_addr = usize::from(py) * 8 + usize::from(px);
                    vram.get(word_addr * 2 + 1).copied().unwrap_or(0)
                } else {
                    0
                }
            } else {
                let wx = usize::from((src_x & 0x03ff).to_le_bytes()[0])
                    | (usize::from((src_x & 0x03ff).to_le_bytes()[1]) << 8);
                let wy = usize::from((src_y & 0x03ff).to_le_bytes()[0])
                    | (usize::from((src_y & 0x03ff).to_le_bytes()[1]) << 8);
                let map_addr = ((wy >> 3) << 7) | (wx >> 3);
                let tile = usize::from(vram.get(map_addr * 2).copied().unwrap_or(0));
                let char_addr = tile * 64 + (wy & 7) * 8 + (wx & 7);
                vram.get(char_addr * 2 + 1).copied().unwrap_or(0)
            };

            let bg1_opaque = bg1_en && byte1 != 0;
            let obj = if obj_en {
                ObjPixel(self.obj_cur_line[x])
            } else {
                ObjPixel(0)
            };
            let obj_color = obj.color();
            let obj_prio = obj.priority();

            let (main_bgr, eligible) = if obj_color != 0 && obj_prio >= 1 {
                let pal = obj.palette();
                (
                    ram.read_cgram_word(0x80 | (pal << 4) | obj_color),
                    obj_math && pal >= 4,
                )
            } else if bg1_opaque {
                let bgr = if direct_color {
                    direct_color_bgr555(byte1, 0)
                } else {
                    ram.read_cgram_word(byte1)
                };
                (bgr, bg1_math)
            } else if obj_color != 0 {
                let pal = obj.palette();
                (
                    ram.read_cgram_word(0x80 | (pal << 4) | obj_color),
                    obj_math && pal >= 4,
                )
            } else {
                cgram_addr = 0;
                (backdrop_bgr, backdrop_math)
            };

            let out_bgr = if eligible { mix(main_bgr) } else { main_bgr };
            *dst = canonical_pixel_code(out_bgr, bright);
            if x + 1 == pixel_count {
                last_bg1 = if byte1 != 0 {
                    MosaicBgSample {
                        opaque: true,
                        priority_hi: false,
                        direct_color,
                        index: byte1,
                        palette: 0,
                    }
                } else {
                    MosaicBgSample::TRANSPARENT
                };
                last_main_bgr = main_bgr;
                last_eligible = eligible;
            }
        }

        self.cgram_internal_addr = cgram_addr;
        self.mosaic_bg = [
            last_bg1,
            MosaicBgSample::TRANSPARENT,
            MosaicBgSample::TRANSPARENT,
            MosaicBgSample::TRANSPARENT,
        ];
        self.prev_main_bgr = last_main_bgr;
        self.prev_main_eligible = last_eligible;
        self.prev_sub_covered = false;
        self.finish_line_fast(raster, ram, line_start, full_output, master, &codes, sink);
    }

    fn fetch_mode1_group(&mut self, raster: Raster, ram: &PpuRam, group: u8, mask: u8) {
        if mask & 0x04 != 0 {
            self.fetch_bg_map(raster, ram, 2, group, 1);
            self.fetch_bg_chr(raster, ram, 2, group, 0, 0, 8, None);
        }
        if mask & 0x02 != 0 {
            self.fetch_bg_map(raster, ram, 1, group, 1);
            self.fetch_bg_chr(raster, ram, 1, group, 0, 0, 16, None);
            self.fetch_bg_chr(raster, ram, 1, group, 1, 1, 16, None);
        }
        if mask & 0x01 != 0 {
            self.fetch_bg_map(raster, ram, 0, group, 1);
            self.fetch_bg_chr(raster, ram, 0, group, 0, 0, 16, None);
            self.fetch_bg_chr(raster, ram, 0, group, 1, 1, 16, None);
        }
    }

    #[allow(clippy::too_many_lines)]
    fn render_mode1_line_fast<S: PixelSink + ?Sized>(
        &mut self,
        raster: &mut Raster,
        ram: &PpuRam,
        line_start: u64,
        full_output: bool,
        master: &mut u64,
        sink: &mut S,
    ) {
        let cur_raster = *raster;
        self.begin_line(cur_raster);
        self.eval_obj_line_fast(cur_raster, ram);
        self.m7_hofs_latched = self.m7_hofs;
        self.m7_vofs_latched = self.m7_vofs;

        let pixel_count: usize = if full_output { 256 } else { 254 };
        let tm = self.tm;
        let bright = self.brightness();
        let backdrop_bgr = ram.read_cgram_word(0);
        let backdrop_code = canonical_pixel_code(backdrop_bgr, bright);
        let mut cgram_addr = self.cgram_internal_addr;
        let mut codes = [0u32; 256];
        let mut last_main_bgr = 0u16;

        let early_mask = tm & 0x07;
        for group in 0..=2_u8 {
            self.fetch_mode1_group(cur_raster, ram, group, early_mask);
        }

        if tm == 0x01 {
            let fine_h = self.bg_hofs[0] & 7;
            for chunk in 0..32_u8 {
                let next_group = chunk + 2;
                if chunk >= 1 && next_group <= 32 {
                    let mask = if next_group >= 29 { 0x07 } else { 0x01 };
                    self.fetch_mode1_group(cur_raster, ram, next_group, mask);
                }
                let base_x = usize::from(chunk) * 8;
                if base_x >= pixel_count {
                    break;
                }
                let end_x = (base_x + 8).min(pixel_count);
                for (x, dst) in codes.iter_mut().enumerate().take(end_x).skip(base_x) {
                    let sx = u16::from(x.to_le_bytes()[0]) + fine_h;
                    let slot = self.bg_slots[0][usize::from((sx >> 3) & 3)];
                    let px = (sx & 7).to_le_bytes()[0];
                    let bit = if slot.map_word & 0x4000 != 0 {
                        px
                    } else {
                        7 - px
                    };
                    let [p0, p1] = slot.planes[0].to_le_bytes();
                    let [p2, p3] = slot.planes[1].to_le_bytes();
                    let color = ((p0 >> bit) & 1)
                        | (((p1 >> bit) & 1) << 1)
                        | (((p2 >> bit) & 1) << 2)
                        | (((p3 >> bit) & 1) << 3);
                    if color != 0 {
                        let palette = ((slot.map_word >> 10) & 7).to_le_bytes()[0];
                        let idx = palette * 16 + color;
                        let bgr = ram.read_cgram_word(idx);
                        cgram_addr = idx;
                        last_main_bgr = bgr;
                        *dst = canonical_pixel_code(bgr, bright);
                    } else {
                        cgram_addr = 0;
                        last_main_bgr = backdrop_bgr;
                        *dst = backdrop_code;
                    }
                }
            }
        } else {
            let bg1_en = tm & 0x01 != 0;
            let bg2_en = tm & 0x02 != 0;
            let bg3_en = tm & 0x04 != 0;
            let obj_en = tm & 0x10 != 0;
            let bg3_boost = self.bgmode & 0x08 != 0;
            for chunk in 0..32_u8 {
                let next_group = chunk + 2;
                if chunk >= 1 && next_group <= 32 {
                    let mask = if next_group >= 29 { 0x07 } else { early_mask };
                    self.fetch_mode1_group(cur_raster, ram, next_group, mask);
                }
                let base_x = usize::from(chunk) * 8;
                if base_x >= pixel_count {
                    break;
                }
                let end_x = (base_x + 8).min(pixel_count);
                for (x, dst) in codes.iter_mut().enumerate().take(end_x).skip(base_x) {
                    let xu8 = x.to_le_bytes()[0];
                    let b0 = if bg1_en {
                        self.sample_bg_tiled(0, xu8, 1)
                    } else {
                        MosaicBgSample::TRANSPARENT
                    };
                    let b1 = if bg2_en {
                        self.sample_bg_tiled(1, xu8, 1)
                    } else {
                        MosaicBgSample::TRANSPARENT
                    };
                    let b2 = if bg3_en {
                        self.sample_bg_tiled(2, xu8, 1)
                    } else {
                        MosaicBgSample::TRANSPARENT
                    };
                    if b0.opaque {
                        cgram_addr = b0.index;
                    }
                    if b1.opaque {
                        cgram_addr = b1.index;
                    }
                    if b2.opaque {
                        cgram_addr = b2.index;
                    }
                    let obj = if obj_en {
                        ObjPixel(self.obj_cur_line[x])
                    } else {
                        ObjPixel(0)
                    };
                    let obj_color = obj.color();
                    let obj_pal = obj.palette();
                    let obj_prio = obj.priority();
                    let obj_bgr = |prio: u8| {
                        (obj_color != 0 && obj_prio == prio)
                            .then(|| ram.read_cgram_word(0x80 | (obj_pal << 4) | obj_color))
                    };
                    let bg_bgr = |sample: MosaicBgSample, hi: bool| {
                        (sample.opaque && sample.priority_hi == hi)
                            .then(|| ram.read_cgram_word(sample.index))
                    };
                    let hit = if bg3_boost {
                        bg_bgr(b2, true)
                            .or_else(|| obj_bgr(3))
                            .or_else(|| bg_bgr(b0, true))
                            .or_else(|| bg_bgr(b1, true))
                            .or_else(|| obj_bgr(2))
                            .or_else(|| bg_bgr(b0, false))
                            .or_else(|| bg_bgr(b1, false))
                            .or_else(|| obj_bgr(1))
                            .or_else(|| obj_bgr(0))
                            .or_else(|| bg_bgr(b2, false))
                    } else {
                        obj_bgr(3)
                            .or_else(|| bg_bgr(b0, true))
                            .or_else(|| bg_bgr(b1, true))
                            .or_else(|| obj_bgr(2))
                            .or_else(|| bg_bgr(b0, false))
                            .or_else(|| bg_bgr(b1, false))
                            .or_else(|| obj_bgr(1))
                            .or_else(|| bg_bgr(b2, true))
                            .or_else(|| obj_bgr(0))
                            .or_else(|| bg_bgr(b2, false))
                    };
                    let bgr = if let Some(color) = hit {
                        color
                    } else {
                        cgram_addr = 0;
                        backdrop_bgr
                    };
                    last_main_bgr = bgr;
                    *dst = canonical_pixel_code(bgr, bright);
                }
            }
        }

        let last_x = (pixel_count - 1).to_le_bytes()[0];
        self.mosaic_bg = [
            self.sample_bg_tiled(0, last_x, 1),
            self.sample_bg_tiled(1, last_x, 1),
            self.sample_bg_tiled(2, last_x, 1),
            MosaicBgSample::TRANSPARENT,
        ];
        self.cgram_internal_addr = cgram_addr;
        self.prev_main_bgr = last_main_bgr;
        self.prev_main_eligible = false;
        self.prev_sub_covered = false;
        self.finish_line_fast(raster, ram, line_start, full_output, master, &codes, sink);
    }
}
