// SPDX-License-Identifier: MPL-2.0
//! S-PPU1/S-PPU2 register state, memory port rules, and catch-up driver (spec §§2–4, 8, 10).

use top_state::pod_struct;

use crate::{
    memory::PpuRam,
    raster::{PpuProfile, Raster},
};

/// Consumer of canonical 32-bit SNES pixel codes emitted at exact master edges.
pub trait PixelSink {
    fn pixel(&mut self, raster: u16, master: u64, code: u32);

    /// Emit one canonical pixel code with its native master-clock sample period
    /// (`4` for low-res 256px dots, `2` for hires/pseudo-hires 512px half-dots).
    fn pixel_with_period(&mut self, raster: u16, master: u64, _period: u32, code: u32) {
        self.pixel(raster, master, code);
    }

    /// Emit a contiguous run of canonical pixel codes sharing `period` starting
    /// at `master` (bit-identical to emitting each code individually at
    /// `master + i * period`).
    fn pixel_run(&mut self, raster: u16, master: u64, period: u32, codes: &[u32]) {
        let step = u64::from(period);
        let mut at = master;
        for &code in codes {
            self.pixel_with_period(raster, at, period, code);
            at += step;
        }
    }
}

impl PixelSink for () {
    fn pixel(&mut self, _: u16, _: u64, _: u32) {}
}

/// One timed PPU register write strobe (`$2100–$2133`) in board master clocks.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TimedWrite {
    pub master: u64,
    pub register: u16,
    pub value: u8,
}

/// Fetched BG tilemap word, effective vertical scroll, optional OPT horizontal
/// subtile parity, and up to four character plane words for one 8-dot fetch group.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BgTileSlot {
    pub map_word: u16,
    pub v_scroll: u16,
    pub opt_h_sub: Option<bool>,
    pub planes: [u16; 4],
}

impl BgTileSlot {
    /// Nothing fetched yet for this 8-dot group. Each line starts here.
    pub(crate) const EMPTY: Self = Self {
        map_word: 0,
        v_scroll: 0,
        opt_h_sub: None,
        planes: [0; 4],
    };
}

pod_struct!(BgTileSlot {
    1 => map_word: u16,
    2 => v_scroll: u16,
    3 => opt_h_sub: Option<bool>,
    4 => planes: [u16; 4],
});

/// Held BG pixel sample repeated across a horizontal mosaic block (spec §5).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MosaicBgSample {
    pub opaque: bool,
    pub priority_hi: bool,
    pub direct_color: bool,
    pub index: u8,
    pub palette: u8,
}

pod_struct!(MosaicBgSample {
    1 => opaque: bool,
    2 => priority_hi: bool,
    3 => direct_color: bool,
    4 => index: u8,
    5 => palette: u8,
});

/// Sampled OAM position and size held between the even read (`H=2k`) and odd
/// compare (`H=2k+1`) slots of OBJ evaluation (spec §4).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ObjEvalSample {
    pub valid: bool,
    pub entry: u8,
    pub x: i16,
    pub y: u8,
    pub width: u8,
    pub height: u8,
}

impl ObjEvalSample {
    /// No entry sampled. `valid` gates the other fields.
    pub(crate) const NONE: Self = Self {
        valid: false,
        entry: 0,
        x: 0,
        y: 0,
        width: 0,
        height: 0,
    };
}

pod_struct!(ObjEvalSample {
    1 => valid: bool,
    2 => entry: u8,
    3 => x: i16,
    4 => y: u8,
    5 => width: u8,
    6 => height: u8,
});

/// Sampled OAM position/size held between even and odd OBJ fetch setup slots
/// (`H=270..=339`, spec §4).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ObjSetupPos {
    pub valid: bool,
    pub entry: u8,
    pub x: i16,
    pub y: u8,
    pub width: u8,
    pub height: u8,
    pub col: u8,
}

impl ObjSetupPos {
    /// No entry sampled. `valid` gates the other fields.
    pub(crate) const NONE: Self = Self {
        valid: false,
        entry: 0,
        x: 0,
        y: 0,
        width: 0,
        height: 0,
        col: 0,
    };
}

pod_struct!(ObjSetupPos {
    1 => valid: bool,
    2 => entry: u8,
    3 => x: i16,
    4 => y: u8,
    5 => width: u8,
    6 => height: u8,
    7 => col: u8,
});

/// One OBJ tile row currently fetching its two VRAM plane words (`H=272..=339`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ObjFetchJob {
    pub valid: bool,
    pub x: i16,
    pub vram_addr: u16,
    pub palette: u8,
    pub priority: u8,
    pub hflip: bool,
    pub plane01: u16,
}

impl ObjFetchJob {
    /// No tile row in flight. `valid` gates the other fields.
    pub(crate) const NONE: Self = Self {
        valid: false,
        x: 0,
        vram_addr: 0,
        palette: 0,
        priority: 0,
        hflip: false,
        plane01: 0,
    };
}

pod_struct!(ObjFetchJob {
    1 => valid: bool,
    2 => x: i16,
    3 => vram_addr: u16,
    4 => palette: u8,
    5 => priority: u8,
    6 => hflip: bool,
    7 => plane01: u16,
});

/// Packed OBJ pixel entry stored in the active and prepared scanline buffers.
/// `0` means transparent; bits `3:0` hold color (`1..=15`), bits `6:4` hold
/// palette (`0..=7`), bits `8:7` hold BG-relative priority (`0..=3`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ObjPixel(pub u16);

impl ObjPixel {
    #[must_use]
    pub const fn new(color: u8, palette: u8, priority: u8) -> Self {
        let lo = (color & 0x0f) | ((palette & 0x07) << 4) | ((priority & 0x01) << 7);
        let hi = (priority >> 1) & 0x01;
        Self(u16::from_le_bytes([lo, hi]))
    }

    #[must_use]
    pub const fn color(self) -> u8 {
        self.0.to_le_bytes()[0] & 0x0f
    }

    #[must_use]
    pub const fn palette(self) -> u8 {
        (self.0.to_le_bytes()[0] >> 4) & 0x07
    }

    #[must_use]
    pub const fn priority(self) -> u8 {
        ((self.0 >> 7) & 0x03).to_le_bytes()[0]
    }
}

/// Prepared pixel(s) staged between composition (`H=x+22` or `H=23` for `x=1`)
/// and canonical emission at `line_start + 92 + 4*x` (and `+ 2` for hires main,
/// ADR-0028 §5).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct StagedPixel {
    pub v: u16,
    pub x: u8,
    pub code: u32,
    pub hires_main: Option<u32>,
}

pod_struct!(StagedPixel {
    1 => v: u16,
    2 => x: u8,
    3 => code: u32,
    4 => hires_main: Option<u32>,
});

/// Odd (main) half-dot of a hires/pseudo-hires pixel staged for emission two
/// master clocks after its even (sub) half-dot (`line_start + 94 + 4*x`, ADR-0028 §5).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct StagedHalfPixel {
    pub v: u16,
    pub h_clock: u16,
    pub code: u32,
}

pod_struct!(StagedHalfPixel {
    1 => v: u16,
    2 => h_clock: u16,
    3 => code: u32,
});

/// Scheduled autonomous external H/V beam latch deadline (spec §8).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ExternalLatch {
    pub v: u16,
    pub h: u16,
}

pod_struct!(ExternalLatch {
    1 => v: u16,
    2 => h: u16,
});

/// Complete S-PPU1/S-PPU2 scalar register, port, fetch, evaluation, and output
/// continuation state (spec §10, ADR-0028 §2).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent hardware status flags and port phases.
pub struct PpuCore {
    pub(crate) inidisp: u8,
    pub(crate) obsel: u8,
    pub(crate) oam_reload: u16,
    pub(crate) oam_priority_rotation: bool,
    pub(crate) oam_addr: u16,
    pub(crate) oam_latch: u8,
    pub(crate) bgmode: u8,
    pub(crate) mosaic: u8,
    pub(crate) bg_sc: [u8; 4],
    pub(crate) bg_nba: [u8; 2],
    pub(crate) bg_hofs: [u16; 4],
    pub(crate) bg_vofs: [u16; 4],
    pub(crate) bg_scroll_latch: u8,
    pub(crate) bg_hscroll_latch: u8,
    pub(crate) vmain: u8,
    pub(crate) vram_addr: u16,
    pub(crate) vram_read_buf: u16,
    pub(crate) m7_latch: u8,
    pub(crate) m7sel: u8,
    pub(crate) m7a: i16,
    pub(crate) m7b: i16,
    pub(crate) m7c: i16,
    pub(crate) m7d: i16,
    pub(crate) m7x: i16,
    pub(crate) m7y: i16,
    pub(crate) m7_hofs: i16,
    pub(crate) m7_vofs: i16,
    pub(crate) cgadd: u8,
    pub(crate) cg_high: bool,
    pub(crate) cg_latch: u8,
    pub(crate) cgram_internal_addr: u8,
    pub(crate) w_sel: [u8; 3],
    pub(crate) wh: [u8; 4],
    pub(crate) w_log: [u8; 2],
    pub(crate) tm: u8,
    pub(crate) ts: u8,
    pub(crate) tmw: u8,
    pub(crate) tsw: u8,
    pub(crate) cgwsel: u8,
    pub(crate) cgadsub: u8,
    pub(crate) coldata_r: u8,
    pub(crate) coldata_g: u8,
    pub(crate) coldata_b: u8,
    pub(crate) ppu1_mdr: u8,
    pub(crate) ppu2_mdr: u8,
    pub(crate) obj_range_overflow: bool,
    pub(crate) obj_time_overflow: bool,
    pub(crate) oam_active_entry: u8,
    pub(crate) bg_slots: [[BgTileSlot; 4]; 4],
    pub(crate) obj_eval_start: u8,
    pub(crate) obj_eval_sample: ObjEvalSample,
    pub(crate) obj_selected: [u8; 32],
    pub(crate) obj_selected_count: u8,
    pub(crate) obj_fetch_spr_rem: u8,
    pub(crate) obj_fetch_col: u8,
    pub(crate) obj_fetch_count: u8,
    pub(crate) obj_setup_pos: ObjSetupPos,
    pub(crate) obj_in_flight: ObjFetchJob,
    pub(crate) obj_cur_line: [u16; 256],
    pub(crate) obj_next_line: [u16; 256],
    pub(crate) staged_pixel: Option<StagedPixel>,
    pub(crate) ext_latch: Option<ExternalLatch>,
    pub(crate) opt_h_word: u16,
    pub(crate) opt_v_word: u16,
    pub(crate) m7_hofs_latched: i16,
    pub(crate) m7_vofs_latched: i16,
    pub(crate) mosaic_v_start: u16,
    pub(crate) mosaic_v_count: u8,
    pub(crate) mosaic_h_rem: u8,
    pub(crate) mosaic_bg: [MosaicBgSample; 4],
    pub(crate) prev_main_bgr: u16,
    pub(crate) prev_main_eligible: bool,
    pub(crate) prev_sub_covered: bool,
    pub(crate) staged_half: Option<StagedHalfPixel>,
}

pod_struct!(PpuCore {
    1 => inidisp: u8,
    2 => obsel: u8,
    3 => oam_reload: u16,
    4 => oam_priority_rotation: bool,
    5 => oam_addr: u16,
    6 => oam_latch: u8,
    7 => bgmode: u8,
    8 => mosaic: u8,
    9 => bg_sc: [u8; 4],
    10 => bg_nba: [u8; 2],
    11 => bg_hofs: [u16; 4],
    12 => bg_vofs: [u16; 4],
    13 => bg_scroll_latch: u8,
    14 => bg_hscroll_latch: u8,
    15 => vmain: u8,
    16 => vram_addr: u16,
    17 => vram_read_buf: u16,
    18 => m7_latch: u8,
    19 => m7sel: u8,
    20 => m7a: i16,
    21 => m7b: i16,
    22 => m7c: i16,
    23 => m7d: i16,
    24 => m7x: i16,
    25 => m7y: i16,
    26 => m7_hofs: i16,
    27 => m7_vofs: i16,
    28 => cgadd: u8,
    29 => cg_high: bool,
    30 => cg_latch: u8,
    31 => cgram_internal_addr: u8,
    32 => w_sel: [u8; 3],
    33 => wh: [u8; 4],
    34 => w_log: [u8; 2],
    35 => tm: u8,
    36 => ts: u8,
    37 => tmw: u8,
    38 => tsw: u8,
    39 => cgwsel: u8,
    40 => cgadsub: u8,
    41 => coldata_r: u8,
    42 => coldata_g: u8,
    43 => coldata_b: u8,
    44 => ppu1_mdr: u8,
    45 => ppu2_mdr: u8,
    46 => obj_range_overflow: bool,
    47 => obj_time_overflow: bool,
    48 => oam_active_entry: u8,
    49 => bg_slots: [[BgTileSlot; 4]; 4],
    50 => obj_eval_start: u8,
    51 => obj_eval_sample: ObjEvalSample,
    52 => obj_selected: [u8; 32],
    53 => obj_selected_count: u8,
    54 => obj_fetch_spr_rem: u8,
    55 => obj_fetch_col: u8,
    56 => obj_fetch_count: u8,
    57 => obj_setup_pos: ObjSetupPos,
    58 => obj_in_flight: ObjFetchJob,
    59 => obj_cur_line: [u16; 256],
    60 => obj_next_line: [u16; 256],
    61 => staged_pixel: Option<StagedPixel>,
    62 => ext_latch: Option<ExternalLatch>,
    63 => opt_h_word: u16,
    64 => opt_v_word: u16,
    65 => m7_hofs_latched: i16,
    66 => m7_vofs_latched: i16,
    67 => mosaic_v_start: u16,
    68 => mosaic_v_count: u8,
    69 => mosaic_h_rem: u8,
    70 => mosaic_bg: [MosaicBgSample; 4],
    71 => prev_main_bgr: u16,
    72 => prev_main_eligible: bool,
    73 => prev_sub_covered: bool,
    74 => staged_half: Option<StagedHalfPixel>,
});

impl Default for PpuCore {
    fn default() -> Self {
        Self::cold()
    }
}

impl PpuCore {
    /// Cold power-on state: forced blank active (`INIDISP = $80`), brightness 0.
    #[must_use]
    pub fn cold() -> Self {
        Self {
            inidisp: 0x80,
            obsel: 0,
            oam_reload: 0,
            oam_priority_rotation: false,
            oam_addr: 0,
            oam_latch: 0,
            bgmode: 0,
            mosaic: 0,
            bg_sc: [0; 4],
            bg_nba: [0; 2],
            bg_hofs: [0; 4],
            bg_vofs: [0; 4],
            bg_scroll_latch: 0,
            bg_hscroll_latch: 0,
            vmain: 0,
            vram_addr: 0,
            vram_read_buf: 0,
            m7_latch: 0,
            m7sel: 0,
            m7a: 0,
            m7b: 0,
            m7c: 0,
            m7d: 0,
            m7x: 0,
            m7y: 0,
            m7_hofs: 0,
            m7_vofs: 0,
            cgadd: 0,
            cg_high: false,
            cg_latch: 0,
            cgram_internal_addr: 0,
            w_sel: [0; 3],
            wh: [0; 4],
            w_log: [0; 2],
            tm: 0,
            ts: 0,
            tmw: 0,
            tsw: 0,
            cgwsel: 0,
            cgadsub: 0,
            coldata_r: 0,
            coldata_g: 0,
            coldata_b: 0,
            ppu1_mdr: 0,
            ppu2_mdr: 0,
            obj_range_overflow: false,
            obj_time_overflow: false,
            oam_active_entry: 0,
            bg_slots: [[BgTileSlot::EMPTY; 4]; 4],
            obj_eval_start: 0,
            obj_eval_sample: ObjEvalSample::NONE,
            obj_selected: [0; 32],
            obj_selected_count: 0,
            obj_fetch_spr_rem: 0,
            obj_fetch_col: 0,
            obj_fetch_count: 0,
            obj_setup_pos: ObjSetupPos::NONE,
            obj_in_flight: ObjFetchJob::NONE,
            obj_cur_line: [0; 256],
            obj_next_line: [0; 256],
            staged_pixel: None,
            ext_latch: None,
            opt_h_word: 0,
            opt_v_word: 0,
            m7_hofs_latched: 0,
            m7_vofs_latched: 0,
            mosaic_v_start: 1,
            mosaic_v_count: 0,
            mosaic_h_rem: 0,
            mosaic_bg: [MosaicBgSample::TRANSPARENT; 4],
            prev_main_bgr: 0,
            prev_main_eligible: false,
            prev_sub_covered: false,
            staged_half: None,
        }
    }

    /// Warm reset enters forced blank and clears in-flight pipeline/overflow
    /// state while leaving VRAM, CGRAM and OAM contents intact.
    pub fn reset(&mut self) {
        *self = Self::cold();
    }

    /// Validate all bounded indices and pipeline invariants before restoring state.
    #[must_use]
    pub fn valid(&self) -> bool {
        let valid_dim = |d: u8| matches!(d, 8 | 16 | 32 | 64);
        self.vram_addr <= 0x7fff
            && self.oam_reload <= 0x01ff
            && self.oam_addr <= 0x03ff
            && self.oam_active_entry < 128
            && self.obj_eval_start < 128
            && self.obj_selected_count <= 32
            && self.obj_selected.iter().all(|&e| e < 128)
            && self.obj_fetch_spr_rem <= self.obj_selected_count
            && self.obj_fetch_col <= 8
            && self.obj_fetch_count <= 34
            && (!self.obj_eval_sample.valid
                || (self.obj_eval_sample.entry < 128
                    && valid_dim(self.obj_eval_sample.width)
                    && valid_dim(self.obj_eval_sample.height)))
            && (!self.obj_setup_pos.valid
                || (self.obj_setup_pos.entry < 128
                    && valid_dim(self.obj_setup_pos.width)
                    && valid_dim(self.obj_setup_pos.height)
                    && self.obj_setup_pos.col < self.obj_setup_pos.width / 8))
            && (!self.obj_in_flight.valid
                || (self.obj_in_flight.vram_addr <= 0x7fff
                    && self.obj_in_flight.palette < 8
                    && self.obj_in_flight.priority < 4))
            && self.bg_hofs.iter().all(|&v| v <= 0x03ff)
            && self.bg_vofs.iter().all(|&v| v <= 0x03ff)
            && self.bg_slots.iter().flatten().all(|s| s.v_scroll <= 0x03ff)
            && (-4096..=4095).contains(&self.m7x)
            && (-4096..=4095).contains(&self.m7y)
            && (-4096..=4095).contains(&self.m7_hofs)
            && (-4096..=4095).contains(&self.m7_vofs)
            && (-4096..=4095).contains(&self.m7_hofs_latched)
            && (-4096..=4095).contains(&self.m7_vofs_latched)
            && self.mosaic_v_start <= 239
            && self.mosaic_v_count <= 15
            && self.mosaic_h_rem <= 15
            && self.mosaic_bg.iter().all(|m| m.palette < 8)
            && self.prev_main_bgr <= 0x7fff
            && self.coldata_r <= 31
            && self.coldata_g <= 31
            && self.coldata_b <= 31
            && self.obj_cur_line.iter().all(|&px| px <= 0x01ff)
            && self.obj_next_line.iter().all(|&px| px <= 0x01ff)
            && self.staged_pixel.is_none_or(|p| p.v <= 239)
            && self
                .staged_half
                .is_none_or(|h| h.v <= 239 && h.h_clock < 1368)
            && self.ext_latch.is_none_or(|l| l.v <= 312 && l.h < 1368)
    }

    #[must_use]
    pub const fn force_blank(&self) -> bool {
        self.inidisp & 0x80 != 0
    }

    #[must_use]
    pub const fn brightness(&self) -> u8 {
        self.inidisp & 0x0f
    }

    #[must_use]
    pub const fn bg_mode(&self) -> u8 {
        self.bgmode & 0x07
    }

    #[must_use]
    pub const fn obj_range_overflow(&self) -> bool {
        self.obj_range_overflow
    }

    #[must_use]
    pub const fn obj_time_overflow(&self) -> bool {
        self.obj_time_overflow
    }

    #[must_use]
    pub const fn vram_addr(&self) -> u16 {
        self.vram_addr
    }

    #[must_use]
    pub const fn cgadd(&self) -> u8 {
        self.cgadd
    }

    #[must_use]
    pub const fn oam_addr(&self) -> u16 {
        self.oam_addr
    }

    /// Schedule an autonomous external beam latch at scanline `v`, master clock `h_clock`.
    #[must_use]
    pub fn schedule_external_latch(&mut self, v: u16, h_clock: u16) -> bool {
        if v > 312 || h_clock >= 1368 {
            return false;
        }
        self.ext_latch = Some(ExternalLatch { v, h: h_clock });
        true
    }

    /// Whether an autonomous external H/V beam latch is currently armed.
    #[must_use]
    pub const fn has_external_latch(&self) -> bool {
        self.ext_latch.is_some()
    }

    /// Whether the pending external counter latch will fire at this coordinate.
    #[must_use]
    pub fn external_latch_due(&self, raster: &Raster) -> bool {
        self.ext_latch
            == Some(ExternalLatch {
                v: raster.v,
                h: raster.h,
            })
    }

    /// Generic monomorphized counterpart to [`Self::tick_clock`], avoiding
    /// per-pixel dynamic dispatch when the caller supplies a concrete sink.
    pub fn tick_clock_with<S: PixelSink + ?Sized>(
        &mut self,
        raster: &mut Raster,
        ram: &PpuRam,
        now: u64,
        sink: &mut S,
    ) {
        if self.external_latch_due(raster) {
            raster.latch();
            self.ext_latch = None;
        }
        if let Some(half) = self
            .staged_half
            .filter(|half| half.v == raster.v && half.h_clock == raster.h)
        {
            self.staged_half = None;
            sink.pixel_with_period(half.v, now, 2, half.code);
        }
        if let Some(dot) = raster.dot_at_start() {
            self.tick_dot_with(*raster, ram, dot, now, sink);
        }
    }

    /// Execute any autonomous PPU work due at master clock `now` for the current `raster`
    /// coordinate (Order 2 of ADR-0028 §1: runs before any CPU/DMA/HDMA strobe at `now`).
    pub fn tick_clock(
        &mut self,
        raster: &mut Raster,
        ram: &PpuRam,
        now: u64,
        sink: &mut dyn PixelSink,
    ) {
        self.tick_clock_with(raster, ram, now, sink);
    }

    /// Advance `self` and `raster` over `[*master, target_master)` by jumping
    /// directly between autonomous PPU deadlines (`Play` catch-up), bit-identical
    /// to stepping [`Self::tick_clock_with`] once per master clock.
    #[allow(clippy::too_many_arguments)]
    pub fn catch_up_to<S: PixelSink + ?Sized>(
        &mut self,
        raster: &mut Raster,
        ram: &PpuRam,
        pal: bool,
        line_start: &mut u64,
        master: &mut u64,
        target_master: u64,
        sink: &mut S,
    ) {
        while *master < target_master {
            let now = *master;
            if now != *line_start {
                raster.advance(pal);
                if raster.h == 0 {
                    *line_start = now;
                }
            }
            if raster.h == 0
                && self.ext_latch.is_none()
                && self.staged_half.is_none()
                && !self.force_blank()
                && raster.is_visible_line()
                && !raster.is_hires_output(self.bg_mode())
                && self.mosaic == 0
                && self.tmw == 0
                && self.tsw == 0
                && self.ts == 0
                && target_master >= *line_start + 1104
                && self.try_render_visible_line_fast(
                    raster,
                    ram,
                    *line_start,
                    target_master >= *line_start + 1113,
                    master,
                    sink,
                )
            {
                continue;
            }
            self.tick_clock_with(raster, ram, now, sink);
            *master += 1;
            if *master >= target_master {
                break;
            }
            let deadline = self.next_line_deadline(*raster, pal);
            let max_skip = deadline.saturating_sub(raster.h + 1);
            let rem = target_master - *master;
            let skip = u64::from(max_skip).min(rem);
            if skip > 0 {
                let delta = u16::try_from(skip).unwrap_or(max_skip);
                raster.h += delta;
                *master += u64::from(delta);
            }
        }
    }

    /// Side-effect-free readback of `$2100–$213F` (spec §§3, 8).
    #[must_use]
    pub fn peek(
        &self,
        raster: Raster,
        ram: &PpuRam,
        profile: PpuProfile,
        reg: u16,
        cpu_mdr: u8,
    ) -> u8 {
        match reg {
            0x2104..=0x2106
            | 0x2108..=0x210a
            | 0x2114..=0x2116
            | 0x2118..=0x211a
            | 0x2124..=0x2126
            | 0x2128..=0x212a => self.ppu1_mdr,
            0x2134 => self.m7_product().to_le_bytes()[0],
            0x2135 => self.m7_product().to_le_bytes()[1],
            0x2136 => self.m7_product().to_le_bytes()[2],
            0x2138 => self.read_oam_peek(raster, ram),
            0x2139 => self.vram_read_buf.to_le_bytes()[0],
            0x213a => self.vram_read_buf.to_le_bytes()[1],
            0x213b => self.read_cgram_peek(raster, ram),
            0x213c => counter_byte(raster.h_latch, raster.h_high, self.ppu2_mdr),
            0x213d => counter_byte(raster.v_latch, raster.v_high, self.ppu2_mdr),
            0x213e => {
                (u8::from(self.obj_time_overflow) << 7)
                    | (u8::from(self.obj_range_overflow) << 6)
                    | (self.ppu1_mdr & 0x10)
                    | (profile.ppu1_version & 0x0f)
            }
            0x213f => {
                (u8::from(raster.field) << 7)
                    | (u8::from(raster.latched) << 6)
                    | (self.ppu2_mdr & 0x20)
                    | (u8::from(profile.pal) << 4)
                    | (profile.ppu2_version & 0x0f)
            }
            _ => cpu_mdr,
        }
    }

    /// Guest read of `$2100–$213F` with all port side effects and open-bus latch updates.
    #[must_use]
    pub fn read(
        &mut self,
        raster: &mut Raster,
        ram: &PpuRam,
        profile: PpuProfile,
        reg: u16,
        cpu_mdr: u8,
        latch_enabled: bool,
    ) -> u8 {
        let value = self.peek(*raster, ram, profile, reg, cpu_mdr);
        match reg {
            0x2134..=0x2136 | 0x213e => {
                self.ppu1_mdr = value;
            }
            0x2137 => {
                if latch_enabled {
                    raster.latch();
                }
            }
            0x2138 => {
                self.oam_addr = (self.oam_addr + 1) & 0x03ff;
                self.ppu1_mdr = value;
            }
            0x2139 => {
                if self.vmain & 0x80 == 0 {
                    self.preload_vram(*raster, ram);
                    self.vram_addr = self.vram_addr.wrapping_add(self.vram_step()) & 0x7fff;
                }
                self.ppu1_mdr = value;
            }
            0x213a => {
                if self.vmain & 0x80 != 0 {
                    self.preload_vram(*raster, ram);
                    self.vram_addr = self.vram_addr.wrapping_add(self.vram_step()) & 0x7fff;
                }
                self.ppu1_mdr = value;
            }
            0x213b => {
                if self.cg_high {
                    self.cgadd = self.cgadd.wrapping_add(1);
                }
                self.cg_high = !self.cg_high;
                self.ppu2_mdr = value;
            }
            0x213c => {
                raster.h_high = !raster.h_high;
                self.ppu2_mdr = value;
            }
            0x213d => {
                raster.v_high = !raster.v_high;
                self.ppu2_mdr = value;
            }
            0x213f => {
                raster.h_high = false;
                raster.v_high = false;
                if latch_enabled {
                    raster.latched = false;
                }
                self.ppu2_mdr = value;
            }
            _ => {}
        }
        value
    }

    /// Guest write to `$2100–$213F` (spec §§2–4, 8).
    ///
    /// # Panics
    /// Never panics by construction; register indices are matched to exact
    /// bounded ranges before indexing register arrays.
    #[allow(clippy::too_many_lines)]
    pub fn write(&mut self, raster: &mut Raster, ram: &mut PpuRam, reg: u16, value: u8) {
        match reg {
            0x2100 => {
                let was_blank = self.force_blank();
                self.inidisp = value;
                if raster.v == raster.display_end && was_blank {
                    self.oam_addr = (self.oam_reload & 0x01ff) << 1;
                }
            }
            0x2101 => self.obsel = value,
            0x2102 => {
                let hi = self.oam_reload.to_le_bytes()[1] & 1;
                self.oam_reload = u16::from_le_bytes([value, hi]);
                self.oam_addr = self.oam_reload << 1;
            }
            0x2103 => {
                let lo = self.oam_reload.to_le_bytes()[0];
                self.oam_reload = u16::from_le_bytes([lo, value & 1]);
                self.oam_priority_rotation = value & 0x80 != 0;
                self.oam_addr = self.oam_reload << 1;
            }
            0x2104 => self.write_oam(*raster, ram, value),
            0x2105 => self.bgmode = value,
            0x2106 => {
                let was_off = self.mosaic.trailing_zeros() >= 4;
                self.mosaic = value;
                if was_off && (value & 0x0f != 0) {
                    if raster.is_visible_line() {
                        self.mosaic_v_start = raster.v;
                        self.mosaic_v_count = value >> 4;
                    } else {
                        self.mosaic_v_count = 0;
                    }
                }
            }
            0x2107..=0x210a => {
                let idx = usize::from((reg - 0x2107).to_le_bytes()[0]);
                self.bg_sc[idx] = value;
            }
            0x210b => self.bg_nba[0] = value,
            0x210c => self.bg_nba[1] = value,
            0x210d => {
                self.write_bg_hofs(0, value);
                let raw = u16::from_le_bytes([self.m7_latch, value]);
                self.m7_hofs = sign_extend_13(raw);
                self.m7_latch = value;
            }
            0x210e => {
                self.write_bg_vofs(0, value);
                let raw = u16::from_le_bytes([self.m7_latch, value]);
                self.m7_vofs = sign_extend_13(raw);
                self.m7_latch = value;
            }
            0x210f => self.write_bg_hofs(1, value),
            0x2110 => self.write_bg_vofs(1, value),
            0x2111 => self.write_bg_hofs(2, value),
            0x2112 => self.write_bg_vofs(2, value),
            0x2113 => self.write_bg_hofs(3, value),
            0x2114 => self.write_bg_vofs(3, value),
            0x2115 => self.vmain = value,
            0x2116 => {
                let hi = self.vram_addr.to_le_bytes()[1];
                self.vram_addr = u16::from_le_bytes([value, hi]) & 0x7fff;
                self.preload_vram(*raster, ram);
            }
            0x2117 => {
                let lo = self.vram_addr.to_le_bytes()[0];
                self.vram_addr = u16::from_le_bytes([lo, value & 0x7f]);
                self.preload_vram(*raster, ram);
            }
            0x2118 => {
                if self.vram_access_allowed(*raster) {
                    let translated = self.vram_translate(self.vram_addr);
                    ram.write_vram_low(translated, value);
                }
                if self.vmain & 0x80 == 0 {
                    self.vram_addr = self.vram_addr.wrapping_add(self.vram_step()) & 0x7fff;
                }
            }
            0x2119 => {
                if self.vram_access_allowed(*raster) {
                    let translated = self.vram_translate(self.vram_addr);
                    ram.write_vram_high(translated, value);
                }
                if self.vmain & 0x80 != 0 {
                    self.vram_addr = self.vram_addr.wrapping_add(self.vram_step()) & 0x7fff;
                }
            }
            0x211a => self.m7sel = value,
            0x211b => {
                self.m7a = i16::from_le_bytes([self.m7_latch, value]);
                self.m7_latch = value;
            }
            0x211c => {
                self.m7b = i16::from_le_bytes([self.m7_latch, value]);
                self.m7_latch = value;
            }
            0x211d => {
                self.m7c = i16::from_le_bytes([self.m7_latch, value]);
                self.m7_latch = value;
            }
            0x211e => {
                self.m7d = i16::from_le_bytes([self.m7_latch, value]);
                self.m7_latch = value;
            }
            0x211f => {
                let raw = u16::from_le_bytes([self.m7_latch, value]);
                self.m7x = sign_extend_13(raw);
                self.m7_latch = value;
            }
            0x2120 => {
                let raw = u16::from_le_bytes([self.m7_latch, value]);
                self.m7y = sign_extend_13(raw);
                self.m7_latch = value;
            }
            0x2121 => {
                self.cgadd = value;
                self.cg_high = false;
            }
            0x2122 => {
                if self.cg_high {
                    let index = self.effective_cgram_index(*raster);
                    let word = u16::from_le_bytes([self.cg_latch, value & 0x7f]);
                    ram.write_cgram_word(index, word);
                    self.cgadd = self.cgadd.wrapping_add(1);
                    self.cg_high = false;
                } else {
                    self.cg_latch = value;
                    self.cg_high = true;
                }
            }
            0x2123..=0x2125 => {
                let idx = usize::from((reg - 0x2123).to_le_bytes()[0]);
                self.w_sel[idx] = value;
            }
            0x2126..=0x2129 => {
                let idx = usize::from((reg - 0x2126).to_le_bytes()[0]);
                self.wh[idx] = value;
            }
            0x212a => self.w_log[0] = value,
            0x212b => self.w_log[1] = value,
            0x212c => self.tm = value,
            0x212d => self.ts = value,
            0x212e => self.tmw = value,
            0x212f => self.tsw = value,
            0x2130 => self.cgwsel = value,
            0x2131 => self.cgadsub = value,
            0x2132 => {
                let intensity = value & 0x1f;
                if value & 0x20 != 0 {
                    self.coldata_r = intensity;
                }
                if value & 0x40 != 0 {
                    self.coldata_g = intensity;
                }
                if value & 0x80 != 0 {
                    self.coldata_b = intensity;
                }
            }
            0x2133 => raster.setini = value,
            _ => {}
        }
    }

    pub(crate) const fn vram_access_allowed(&self, raster: Raster) -> bool {
        self.force_blank() || raster.in_vblank()
    }

    pub(crate) const fn cgram_contended(&self, raster: Raster) -> bool {
        !self.force_blank() && raster.is_visible_line() && raster.h >= 88 && raster.h < 1096
    }

    pub(crate) const fn oam_contended(&self, raster: Raster) -> bool {
        !self.force_blank() && !raster.in_vblank()
    }

    const fn effective_cgram_index(&self, raster: Raster) -> u8 {
        if self.cgram_contended(raster) {
            self.cgram_internal_addr
        } else {
            self.cgadd
        }
    }

    const fn vram_step(&self) -> u16 {
        match self.vmain & 3 {
            0 => 1,
            1 => 32,
            _ => 128,
        }
    }

    pub(crate) const fn vram_translate(&self, addr: u16) -> u16 {
        let a = addr & 0x7fff;
        match (self.vmain >> 2) & 3 {
            0 => a,
            1 => (a & 0x7f00) | ((a & 0x001f) << 3) | ((a & 0x00e0) >> 5),
            2 => (a & 0x7e00) | ((a & 0x003f) << 3) | ((a & 0x01c0) >> 6),
            _ => (a & 0x7c00) | ((a & 0x007f) << 3) | ((a & 0x0380) >> 7),
        }
    }

    fn preload_vram(&mut self, raster: Raster, ram: &PpuRam) {
        self.vram_read_buf = if self.vram_access_allowed(raster) {
            ram.read_vram_word(self.vram_translate(self.vram_addr))
        } else {
            0
        };
    }

    fn write_bg_hofs(&mut self, bg: usize, value: u8) {
        let lo = (self.bg_scroll_latch & 0xf8) | (self.bg_hscroll_latch & 0x07);
        self.bg_hofs[bg] = u16::from_le_bytes([lo, value & 0x03]);
        self.bg_scroll_latch = value;
        self.bg_hscroll_latch = value;
    }

    fn write_bg_vofs(&mut self, bg: usize, value: u8) {
        self.bg_vofs[bg] = u16::from_le_bytes([self.bg_scroll_latch, value & 0x03]);
        self.bg_scroll_latch = value;
    }

    fn write_oam(&mut self, raster: Raster, ram: &mut PpuRam, value: u8) {
        if self.oam_addr & 1 == 0 {
            self.oam_latch = value;
        }
        if self.oam_contended(raster) {
            let high_offset = 0x200 + usize::from(self.oam_active_entry >> 2);
            ram.write_oam_byte(high_offset, value);
        } else if self.oam_addr < 0x200 {
            if self.oam_addr & 1 == 1 {
                ram.write_oam_pair(usize::from(self.oam_addr), self.oam_latch, value);
            }
        } else {
            ram.write_oam_byte(0x200 + usize::from(self.oam_addr & 0x1f), value);
        }
        self.oam_addr = (self.oam_addr + 1) & 0x03ff;
    }

    fn read_oam_peek(&self, raster: Raster, ram: &PpuRam) -> u8 {
        if self.oam_contended(raster) {
            ram.read_oam_byte(usize::from(self.oam_active_entry) * 4)
        } else if self.oam_addr < 0x200 {
            ram.read_oam_byte(usize::from(self.oam_addr))
        } else {
            ram.read_oam_byte(0x200 + usize::from(self.oam_addr & 0x1f))
        }
    }

    fn read_cgram_peek(&self, raster: Raster, ram: &PpuRam) -> u8 {
        let idx = usize::from(self.effective_cgram_index(raster));
        if self.cg_high {
            (self.ppu2_mdr & 0x80) | (ram.read_cgram_byte(idx * 2 + 1) & 0x7f)
        } else {
            ram.read_cgram_byte(idx * 2)
        }
    }

    pub(crate) fn m7_product(&self) -> i32 {
        let b_hi = i8::from_le_bytes([self.m7b.to_le_bytes()[1]]);
        i32::from(self.m7a) * i32::from(b_hi)
    }

    /// Compute the next scanline-local master clock strictly greater than
    /// `raster.h` where an autonomous PPU event or raster transition occurs.
    pub(crate) const fn next_line_deadline(&self, raster: Raster, pal: bool) -> u16 {
        let end = raster.line_clocks(pal);
        let mut next = end;
        if !pal && raster.field && raster.v == 240 && raster.h < 1292 && 1292 < next {
            next = 1292;
        }
        if let Some(latch) = self.ext_latch {
            let candidate = latch.h;
            if latch.v == raster.v && candidate > raster.h && candidate < next {
                next = candidate;
            }
        }
        if let Some(half) = self.staged_half {
            let candidate = half.h_clock;
            if half.v == raster.v && candidate > raster.h && candidate < next {
                next = candidate;
            }
        }
        if !raster.in_vblank() {
            let obj_idle = self.obj_fetch_spr_rem == 0
                && !self.obj_setup_pos.valid
                && !self.obj_in_flight.valid;
            if !self.force_blank() || self.staged_pixel.is_some() {
                if self.staged_pixel.is_none() && obj_idle {
                    if raster.h >= 1112 {
                        return next;
                    }
                    if raster.v == 0 && raster.h >= 1024 {
                        return next;
                    }
                }
                if raster.v == 0 && raster.h >= 1024 && raster.h < 1080 {
                    return if 1080 < next { 1080 } else { next };
                }
                let next_dot = raster.dot() + 1;
                let dot_clock = Raster::dot_start_clock(next_dot, raster.short_line);
                if dot_clock > raster.h && dot_clock < next {
                    next = dot_clock;
                }
            } else {
                if raster.is_visible_line() && raster.h < 1112 {
                    let target = if raster.h < 92 {
                        92
                    } else {
                        Raster::dot_start_clock(raster.dot() + 1, raster.short_line)
                    };
                    if target > raster.h && target < next {
                        next = target;
                    }
                }
                if raster.h < 1024 && 1024 < next {
                    next = 1024;
                }
            }
        }
        next
    }
}

const fn counter_byte(counter: u16, high: bool, mdr: u8) -> u8 {
    let [lo, hi] = counter.to_le_bytes();
    if high { (mdr & 0xfe) | (hi & 1) } else { lo }
}

const fn sign_extend_13(raw: u16) -> i16 {
    let masked = raw & 0x1fff;
    let extended = if masked & 0x1000 != 0 {
        masked | 0xe000
    } else {
        masked
    };
    i16::from_le_bytes(extended.to_le_bytes())
}

/// Standalone S-PPU device pairing [`Raster`], [`PpuCore`], and [`PpuRam`]
/// with both exact clock-by-clock and deadline-jumping catch-up execution.
pub struct Ppu {
    pub raster: Raster,
    pub core: PpuCore,
    pub ram: PpuRam,
    pub profile: PpuProfile,
    pub master: u64,
    pub line_start: u64,
}

impl Ppu {
    /// Construct a cold-booted S-PPU at master clock 0.
    #[must_use]
    pub fn new(profile: PpuProfile) -> Self {
        Self {
            raster: Raster::cold(),
            core: PpuCore::cold(),
            ram: PpuRam::default(),
            profile,
            master: 0,
            line_start: 0,
        }
    }

    /// Warm reset at the current master clock.
    pub fn reset(&mut self) {
        self.raster.reset();
        self.core.reset();
        self.line_start = self.master;
    }

    /// Execute `[self.master, target_master)` one master clock at a time (`Exact`).
    pub fn advance_exact_to(&mut self, target_master: u64, sink: &mut dyn PixelSink) {
        while self.master < target_master {
            let now = self.master;
            if now != self.line_start {
                self.raster.advance(self.profile.pal);
                if self.raster.h == 0 {
                    self.line_start = now;
                }
            }
            self.core.tick_clock(&mut self.raster, &self.ram, now, sink);
            self.master += 1;
        }
    }

    /// Execute `[self.master, target_master)` by jumping directly between
    /// autonomous PPU deadlines (`Play` catch-up), bit-identical to [`Self::advance_exact_to`].
    pub fn advance_catch_up_to(&mut self, target_master: u64, sink: &mut dyn PixelSink) {
        self.core.catch_up_to(
            &mut self.raster,
            &self.ram,
            self.profile.pal,
            &mut self.line_start,
            &mut self.master,
            target_master,
            sink,
        );
    }

    /// Consume a timed PPU write strobe at `write.master`: advance through
    /// `write.master` inclusive (applying due work with the old inputs), then
    /// apply the write (ADR-0028 §1).
    pub fn apply_timed_write(&mut self, write: TimedWrite, sink: &mut dyn PixelSink) {
        if let Some(after) = write.master.checked_add(1) {
            self.advance_catch_up_to(after, sink);
        }
        self.core
            .write(&mut self.raster, &mut self.ram, write.register, write.value);
    }

    /// Side-effect-free peek of `$2100–$213F`.
    #[must_use]
    pub fn peek(&self, reg: u16, cpu_mdr: u8) -> u8 {
        self.core
            .peek(self.raster, &self.ram, self.profile, reg, cpu_mdr)
    }

    /// Guest read of `$2100–$213F` after advancing through `at` inclusive.
    #[must_use]
    pub fn read_at(
        &mut self,
        at: u64,
        reg: u16,
        cpu_mdr: u8,
        latch_enabled: bool,
        sink: &mut dyn PixelSink,
    ) -> u8 {
        if let Some(after) = at.checked_add(1) {
            self.advance_catch_up_to(after, sink);
        }
        self.core.read(
            &mut self.raster,
            &self.ram,
            self.profile,
            reg,
            cpu_mdr,
            latch_enabled,
        )
    }
}
