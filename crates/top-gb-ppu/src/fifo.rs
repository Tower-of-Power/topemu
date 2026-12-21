// SPDX-License-Identifier: MPL-2.0
//! Game Boy pixel FIFO, BG/window/OBJ fetchers, window quirks, and exact mode-3 stepping (R-PPU §§2–4).

use top_bus::av::PixelCode;
use top_state::Pod;

use crate::{
    oam::{MAX_LINE_OBJS, OamLineBuffer},
    regs::{
        CgbSeam, GB_PIXEL_BLANK, LCDC_BG_ENABLE, LCDC_BG_MAP, LCDC_OBJ_ENABLE, LCDC_OBJ_TALL,
        LCDC_TILE_UNSIGNED, LCDC_WIN_ENABLE, LCDC_WIN_MAP, PpuBus, PpuModel, TransientGlitches,
        cgb_rgb555_pixel, dmg_shade_pixel,
    },
};

const BG_FIFO_CAP: usize = 16;
const OBJ_FIFO_CAP: usize = 8;

/// One background or window pixel in the BG FIFO.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct BgPixel {
    /// 2-bit tile colour index (`0..=3`).
    #[id(1)]
    pub color: u8,
    /// CGB bank-1 tile attribute byte (`0` on DMG; seam for `#795`).
    #[id(2)]
    pub attr: u8,
}

impl BgPixel {
    pub const ZERO: Self = Self { color: 0, attr: 0 };
}

/// One object pixel in the OBJ FIFO.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct ObjPixel {
    /// 2-bit sprite colour index (`0` = transparent).
    #[id(1)]
    pub color: u8,
    /// Raw OAM flags byte (palette bit 4, X/Y flip bits 5/6, behind-BG bit 7; CGB bank/pal).
    #[id(2)]
    pub flags: u8,
    /// Raw OAM X coordinate (used by DMG coordinate priority).
    #[id(3)]
    pub x: u8,
    /// OAM table index (`0..40`, tie-breaker on DMG and primary key in CGB index mode).
    #[id(4)]
    pub oam_index: u8,
}

impl ObjPixel {
    pub const TRANSPARENT: Self = Self {
        color: 0,
        flags: 0,
        x: 0,
        oam_index: 0xff,
    };
}

/// Fixed-capacity BG/window pixel ring buffer (up to 16 entries for zero-injection safety).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct BgFifo {
    #[id(1)]
    pub items: [BgPixel; BG_FIFO_CAP],
    #[id(2)]
    pub head: u8,
    #[id(3)]
    pub len: u8,
}

impl BgFifo {
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            items: [BgPixel::ZERO; BG_FIFO_CAP],
            head: 0,
            len: 0,
        }
    }

    pub const fn clear(&mut self) {
        self.head = 0;
        self.len = 0;
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[must_use]
    pub const fn len(&self) -> u8 {
        self.len
    }

    pub fn push(&mut self, px: BgPixel) {
        if usize::from(self.len) >= BG_FIFO_CAP {
            return;
        }
        let idx = (usize::from(self.head) + usize::from(self.len)) % BG_FIFO_CAP;
        self.items[idx] = px;
        self.len += 1;
    }

    #[inline]
    pub fn push_tile_row(&mut self, lo: u8, hi: u8, attr: u8, x_flip: bool) {
        if self.len == 0 {
            if x_flip {
                for i in 0u8..8 {
                    let color = (((hi >> i) & 1) << 1) | ((lo >> i) & 1);
                    self.items[usize::from(i)] = BgPixel { color, attr };
                }
            } else {
                for i in 0u8..8 {
                    let bit = 7 - i;
                    let color = (((hi >> bit) & 1) << 1) | ((lo >> bit) & 1);
                    self.items[usize::from(i)] = BgPixel { color, attr };
                }
            }
            self.head = 0;
            self.len = 8;
            return;
        }
        for i in 0u8..8 {
            let bit = if x_flip { i } else { 7 - i };
            let color = (((hi >> bit) & 1) << 1) | ((lo >> bit) & 1);
            self.push(BgPixel { color, attr });
        }
    }

    #[inline]
    pub fn pop(&mut self) -> Option<BgPixel> {
        if self.len == 0 {
            return None;
        }
        let px = self.items[usize::from(self.head)];
        self.head = (self.head + 1) & 0x0f;
        self.len -= 1;
        Some(px)
    }

    #[must_use]
    pub fn valid(&self) -> bool {
        usize::from(self.head) < BG_FIFO_CAP && usize::from(self.len) <= BG_FIFO_CAP
    }
}

/// Fixed-capacity 8-pixel OBJ overlay ring buffer.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct ObjFifo {
    #[id(1)]
    pub items: [ObjPixel; OBJ_FIFO_CAP],
    #[id(2)]
    pub head: u8,
    #[id(3)]
    pub len: u8,
}

impl ObjFifo {
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            items: [ObjPixel::TRANSPARENT; OBJ_FIFO_CAP],
            head: 0,
            len: 0,
        }
    }

    pub const fn clear(&mut self) {
        self.head = 0;
        self.len = 0;
    }

    #[inline]
    pub fn pop(&mut self) -> Option<ObjPixel> {
        if self.len == 0 {
            return None;
        }
        let px = self.items[usize::from(self.head)];
        self.head = (self.head + 1) & 0x07;
        self.len -= 1;
        Some(px)
    }

    /// Overlay an 8-pixel sprite row at the front of the OBJ FIFO (R-PPU §§2, 4).
    #[allow(clippy::too_many_arguments, reason = "pure sprite row overlay inputs")]
    pub fn overlay(
        &mut self,
        lo: u8,
        hi: u8,
        flags: u8,
        x: u8,
        oam_index: u8,
        coord_priority: bool,
    ) {
        let x_flip = (flags & 0x20) != 0;
        while usize::from(self.len) < OBJ_FIFO_CAP {
            let idx = (usize::from(self.head) + usize::from(self.len)) & 0x07;
            self.items[idx] = ObjPixel::TRANSPARENT;
            self.len += 1;
        }
        for i in 0u8..8 {
            let bit = if x_flip { i } else { 7 - i };
            let color = (((hi >> bit) & 1) << 1) | ((lo >> bit) & 1);
            if color == 0 {
                continue;
            }
            let slot = (usize::from(self.head) + usize::from(i)) & 0x07;
            let cur = self.items[slot];
            let wins = if cur.color == 0 {
                true
            } else if coord_priority {
                x < cur.x || (x == cur.x && oam_index < cur.oam_index)
            } else {
                oam_index < cur.oam_index
            };
            if wins {
                self.items[slot] = ObjPixel {
                    color,
                    flags,
                    x,
                    oam_index,
                };
            }
        }
    }

    #[must_use]
    pub fn valid(&self) -> bool {
        usize::from(self.head) < OBJ_FIFO_CAP && usize::from(self.len) <= OBJ_FIFO_CAP
    }
}

/// Six-dot BG/window fetcher phases plus push-wait state (R-PPU §2).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum BgFetchPhase {
    TileAddr = 0,
    TileData = 1,
    LowAddr = 2,
    LowData = 3,
    HighAddr = 4,
    HighData = 5,
    Push = 6,
}

/// Sprite service state machine: alignment wait + 6-dot `1, 2, 2, 1` groups (R-PPU §2).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum ObjServicePhase {
    Idle = 0,
    WaitBg = 1,
    Group1 = 2,
    Group2Dot0 = 3,
    Group2Dot1 = 4,
    Group3Dot0 = 5,
    Group3Dot1 = 6,
    Group4 = 7,
}

/// Outcome of advancing Mode 3 by one dot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode3Step {
    /// Mode 3 continues; optionally emitted one canonical LCD pixel on this dot.
    Running(Option<PixelCode>),
    /// Final ordinary iteration completed pixel 159 and enters `HBlank` on this dot.
    Finished(Option<PixelCode>),
}

/// Immutable register view passed into [`Mode3State::step_dot`].
#[derive(Clone, Copy, Debug)]
pub struct Mode3Inputs<'a> {
    pub model: PpuModel,
    pub cgb: &'a CgbSeam,
    pub glitches: TransientGlitches,
    pub line: u8,
    pub lcdc: u8,
    pub scy: u8,
    pub scx: u8,
    pub bgp: u8,
    pub obp0: u8,
    pub obp1: u8,
    pub wx: u8,
    pub wy_triggered: bool,
    pub suppressed_first_frame: bool,
}

/// Complete serializable Mode-3 pixel-FIFO and fetcher state (R-PPU §§2–4).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent hardware mode-3 FIFO and window latches"
)]
pub struct Mode3State {
    #[id(1)]
    pub active: bool,
    #[id(2)]
    pub lead_in: u8,
    #[id(3)]
    pub cursor: i16,
    #[id(4)]
    pub panel_x: u8,
    #[id(5)]
    pub bg_fifo: BgFifo,
    #[id(6)]
    pub obj_fifo: ObjFifo,
    #[id(7)]
    pub bg_phase: BgFetchPhase,
    #[id(8)]
    pub obj_phase: ObjServicePhase,
    #[id(9)]
    pub obj_slot: u8,
    #[id(10)]
    pub fetch_map_addr: u16,
    #[id(11)]
    pub fetch_tile: u8,
    #[id(12)]
    pub fetch_attr: u8,
    #[id(13)]
    pub fetch_lo: u8,
    #[id(14)]
    pub fetch_hi: u8,
    #[id(15)]
    pub fetch_scy: u8,
    #[id(16)]
    pub fetch_is_window: bool,
    #[id(17)]
    pub obj_tile: u8,
    #[id(18)]
    pub obj_flags: u8,
    #[id(19)]
    pub obj_lo: u8,
    #[id(20)]
    pub window_active: bool,
    #[id(21)]
    pub win_tile_x: u8,
    #[id(22)]
    pub wx0_stall_pending: bool,
    #[id(23)]
    pub wx166_armed_next_line: bool,
    #[id(24)]
    pub late_match_repeat: bool,
    #[id(25)]
    pub last_emitted_pixel: u32,
    #[id(26)]
    pub last_pattern_addr: u16,
}

impl Mode3State {
    /// Idle Mode-3 state (outside pixel transfer or LCD off).
    #[must_use]
    pub const fn idle() -> Self {
        Self {
            active: false,
            lead_in: 0,
            cursor: -16,
            panel_x: 0,
            bg_fifo: BgFifo::empty(),
            obj_fifo: ObjFifo::empty(),
            bg_phase: BgFetchPhase::TileAddr,
            obj_phase: ObjServicePhase::Idle,
            obj_slot: 0,
            fetch_map_addr: 0x9800,
            fetch_tile: 0,
            fetch_attr: 0,
            fetch_lo: 0,
            fetch_hi: 0,
            fetch_scy: 0,
            fetch_is_window: false,
            obj_tile: 0,
            obj_flags: 0,
            obj_lo: 0,
            window_active: false,
            win_tile_x: 0,
            wx0_stall_pending: false,
            wx166_armed_next_line: false,
            late_match_repeat: false,
            last_emitted_pixel: GB_PIXEL_BLANK.0,
            last_pattern_addr: 0x8000,
        }
    }

    /// Initialize Mode 3 at the start of pixel transfer on a visible scanline (R-PPU §§2–3).
    pub fn begin(&mut self, lcdc: u8, wy_triggered: bool, win_line: &mut i16) {
        self.active = true;
        self.lead_in = 5;
        self.cursor = -16;
        self.panel_x = 0;
        self.bg_fifo.clear();
        for _ in 0..8 {
            self.bg_fifo.push(BgPixel::ZERO);
        }
        self.obj_fifo.clear();
        self.bg_phase = BgFetchPhase::TileAddr;
        self.obj_phase = ObjServicePhase::Idle;
        self.obj_slot = 0;
        self.fetch_tile = 0;
        self.fetch_attr = 0;
        self.fetch_lo = 0;
        self.fetch_hi = 0;
        self.fetch_is_window = false;
        self.wx0_stall_pending = false;
        self.late_match_repeat = false;
        if self.wx166_armed_next_line && wy_triggered && (lcdc & LCDC_WIN_ENABLE) != 0 {
            self.wx166_armed_next_line = false;
            self.window_active = true;
            self.win_tile_x = 1;
            *win_line += 1;
        } else {
            self.wx166_armed_next_line = false;
            self.window_active = false;
            self.win_tile_x = 0;
        }
    }

    /// Inject a zero-index BG pixel on DMG WX change / disabled-window boundary (R-PPU §3).
    pub fn inject_zero_bg_pixel(&mut self) {
        self.bg_fifo.push(BgPixel::ZERO);
    }

    /// Step Mode 3 by one PPU dot.
    #[inline]
    pub fn step_dot(
        &mut self,
        inp: &Mode3Inputs<'_>,
        win_line: &mut i16,
        objs: &mut OamLineBuffer,
        bus: &impl PpuBus,
    ) -> Mode3Step {
        if !self.active {
            return Mode3Step::Running(None);
        }
        if self.lead_in > 0 {
            self.lead_in -= 1;
            return Mode3Step::Running(None);
        }
        if self.wx0_stall_pending {
            self.wx0_stall_pending = false;
            self.trigger_window(win_line);
            return Mode3Step::Running(None);
        }
        if self.obj_phase != ObjServicePhase::Idle {
            self.step_obj_service(inp, *win_line, objs, bus);
            return Mode3Step::Running(None);
        }

        if self.check_window_trigger(inp, win_line) {
            return Mode3Step::Running(None);
        }
        if self.try_start_obj(inp, *win_line, objs, bus) {
            return Mode3Step::Running(None);
        }

        let emitted = self.step_pop_pixel(inp);
        if self.cursor >= 160 {
            self.active = false;
            let final_px = if self.late_match_repeat && emitted.is_none() {
                Some(PixelCode(self.last_emitted_pixel))
            } else {
                emitted
            };
            return Mode3Step::Finished(final_px);
        }

        self.step_bg_fetch(inp, *win_line, bus, false);
        Mode3Step::Running(emitted)
    }

    fn trigger_window(&mut self, win_line: &mut i16) {
        *win_line += 1;
        self.window_active = true;
        self.win_tile_x = 0;
        self.bg_fifo.clear();
        self.bg_phase = BgFetchPhase::TileAddr;
    }

    /// Returns `true` if a 1-dot `WX=0` stall was consumed on this dot.
    fn check_window_trigger(&mut self, inp: &Mode3Inputs<'_>, win_line: &mut i16) -> bool {
        if !inp.wy_triggered || (inp.lcdc & LCDC_WIN_ENABLE) == 0 || self.window_active {
            return false;
        }
        let fine = inp.scx & 7;
        if inp.wx == 0
            && (((-15)..=(-7)).contains(&self.cursor) || (self.cursor == -16 && fine != 0))
        {
            if inp.model.is_dmg_family() && fine != 0 {
                self.wx0_stall_pending = true;
                return true;
            }
            self.trigger_window(win_line);
            return false;
        }
        if self.cursor + 7 == i16::from(inp.wx) && inp.wx <= 166 {
            self.trigger_window(win_line);
            if inp.model.is_dmg_family() && inp.wx == 166 && self.cursor == 159 {
                self.wx166_armed_next_line = true;
            }
            return false;
        }
        if inp.model.is_dmg_family()
            && inp.glitches.wx_inhibit_ticks == 0
            && ((-7)..=159).contains(&self.cursor)
            && self.cursor + 6 == i16::from(inp.wx)
            && inp.wx <= 166
        {
            self.trigger_window(win_line);
            if self.panel_x > 0 {
                self.panel_x -= 1;
                self.late_match_repeat = true;
            }
        }
        false
    }

    fn try_start_obj(
        &mut self,
        inp: &Mode3Inputs<'_>,
        win_line: i16,
        objs: &mut OamLineBuffer,
        bus: &impl PpuBus,
    ) -> bool {
        if objs.count == 0 {
            return false;
        }
        let clamped = (self.cursor + 8).clamp(0, 255);
        let target_x = u8::try_from(clamped).unwrap_or(0);
        objs.retire_passed(target_x);
        if inp.model.is_dmg_family() && (inp.lcdc & LCDC_OBJ_ENABLE) == 0 {
            return false;
        }
        let Some(slot) = objs.next_eligible(target_x) else {
            return false;
        };
        self.obj_slot = u8::try_from(slot).unwrap_or(0);
        self.obj_phase = ObjServicePhase::WaitBg;
        self.step_obj_service(inp, win_line, objs, bus);
        true
    }

    fn step_obj_service(
        &mut self,
        inp: &Mode3Inputs<'_>,
        win_line: i16,
        objs: &mut OamLineBuffer,
        bus: &impl PpuBus,
    ) {
        let dmg_aborted = inp.model.is_dmg_family() && (inp.lcdc & LCDC_OBJ_ENABLE) == 0;
        let slot = usize::from(self.obj_slot).min(MAX_LINE_OBJS - 1);
        let obj = objs.entries[slot];

        match self.obj_phase {
            ObjServicePhase::Idle => {}
            ObjServicePhase::WaitBg => {
                let bg_ready = matches!(self.bg_phase, BgFetchPhase::HighData | BgFetchPhase::Push)
                    && !self.bg_fifo.is_empty();
                if bg_ready {
                    self.step_bg_fetch(inp, win_line, bus, true);
                    self.obj_phase = if dmg_aborted {
                        ObjServicePhase::Idle
                    } else {
                        ObjServicePhase::Group2Dot0
                    };
                } else {
                    self.step_bg_fetch(inp, win_line, bus, true);
                    if dmg_aborted {
                        self.obj_phase = ObjServicePhase::Idle;
                    }
                }
            }
            ObjServicePhase::Group1 => {
                self.step_bg_fetch(inp, win_line, bus, true);
                self.obj_phase = if dmg_aborted {
                    ObjServicePhase::Idle
                } else {
                    ObjServicePhase::Group2Dot0
                };
            }
            ObjServicePhase::Group2Dot0 => {
                self.step_bg_fetch(inp, win_line, bus, true);
                let base = obj.oam_index * 4;
                self.obj_tile = bus.read_oam(base + 2);
                self.obj_flags = bus.read_oam(base + 3);
                self.obj_phase = ObjServicePhase::Group2Dot1;
            }
            ObjServicePhase::Group2Dot1 => {
                self.obj_phase = if dmg_aborted {
                    ObjServicePhase::Idle
                } else {
                    ObjServicePhase::Group3Dot0
                };
            }
            ObjServicePhase::Group3Dot0 => {
                let addr = self.obj_plane_addr(inp.line, obj.y, inp.lcdc, 0);
                self.last_pattern_addr = addr;
                let bank = if inp.cgb.cgb_native {
                    (self.obj_flags >> 3) & 1
                } else {
                    0
                };
                self.obj_lo = bus.read_vram(bank, addr);
                self.obj_phase = ObjServicePhase::Group3Dot1;
            }
            ObjServicePhase::Group3Dot1 => {
                self.obj_phase = if dmg_aborted {
                    ObjServicePhase::Idle
                } else {
                    ObjServicePhase::Group4
                };
            }
            ObjServicePhase::Group4 => {
                let addr = self.obj_plane_addr(inp.line, obj.y, inp.lcdc, 1);
                self.last_pattern_addr = addr;
                let bank = if inp.cgb.cgb_native {
                    (self.obj_flags >> 3) & 1
                } else {
                    0
                };
                let obj_hi = bus.read_vram(bank, addr);
                self.obj_fifo.overlay(
                    self.obj_lo,
                    obj_hi,
                    self.obj_flags,
                    obj.x,
                    obj.oam_index,
                    inp.cgb.opri_coord,
                );
                objs.entries[slot].served = true;
                self.obj_phase = ObjServicePhase::Idle;
            }
        }
    }

    fn obj_plane_addr(&self, line: u8, obj_y: u8, lcdc: u8, plane: u16) -> u16 {
        let tall = (lcdc & LCDC_OBJ_TALL) != 0;
        let height: u8 = if tall { 16 } else { 8 };
        let mut row = line.wrapping_add(16).wrapping_sub(obj_y) & (height - 1);
        if (self.obj_flags & 0x40) != 0 {
            row = (height - 1) - row;
        }
        let tile = if tall {
            self.obj_tile & !0x01
        } else {
            self.obj_tile
        };
        0x8000 + u16::from(tile) * 16 + u16::from(row) * 2 + plane
    }

    #[inline]
    fn step_pop_pixel(&mut self, inp: &Mode3Inputs<'_>) -> Option<PixelCode> {
        let bg_px = self.bg_fifo.pop()?;
        let obj_px = if self.obj_fifo.len == 0 {
            ObjPixel::TRANSPARENT
        } else {
            self.obj_fifo.pop().unwrap_or(ObjPixel::TRANSPARENT)
        };

        if self.cursor < -8 {
            let fine = i16::from(inp.scx & 7);
            let phase = self.cursor.rem_euclid(8);
            let matched = phase == fine || (self.window_active && fine == 7 && phase == 6);
            if matched {
                self.cursor = -7;
            } else if self.cursor == -9 {
                self.cursor = -16;
            } else {
                self.cursor += 1;
            }
            return None;
        }
        if self.cursor < 0 {
            self.cursor += 1;
            return None;
        }

        let pixel = if inp.suppressed_first_frame {
            GB_PIXEL_BLANK
        } else if inp.model.is_color_family() {
            mix_cgb_pixel(inp, bg_px, obj_px)
        } else if obj_px.color == 0 {
            let bg_enabled = inp.glitches.effective_lcdc0(inp.lcdc, true);
            let bg_color = if bg_enabled { bg_px.color & 0x03 } else { 0 };
            let bgp = inp.glitches.effective_bgp(inp.bgp, true);
            let shade = (bgp >> (bg_color * 2)) & 0x03;
            dmg_shade_pixel(shade)
        } else {
            mix_dmg_pixel(inp, bg_px, obj_px)
        };
        self.last_emitted_pixel = pixel.0;
        self.panel_x = self.panel_x.saturating_add(1);
        self.cursor += 1;
        Some(pixel)
    }

    #[inline]
    fn step_bg_fetch(
        &mut self,
        inp: &Mode3Inputs<'_>,
        win_line: i16,
        bus: &impl PpuBus,
        during_obj: bool,
    ) {
        match self.bg_phase {
            BgFetchPhase::TileAddr => {
                self.fetch_is_window = self.window_active;
                if self.fetch_is_window {
                    let base: u16 = if (inp.lcdc & LCDC_WIN_MAP) != 0 {
                        0x9c00
                    } else {
                        0x9800
                    };
                    let wy = u16::try_from(win_line.max(0)).unwrap_or(0);
                    let row = (wy >> 3) & 31;
                    let col = u16::from(self.win_tile_x & 31);
                    self.fetch_map_addr = base + row * 32 + col;
                } else {
                    let base: u16 = if (inp.lcdc & LCDC_BG_MAP) != 0 {
                        0x9c00
                    } else {
                        0x9800
                    };
                    self.fetch_scy = inp.scy;
                    let row = u16::from(inp.line.wrapping_add(inp.scy) >> 3);
                    let col = if self.cursor < -8 {
                        u16::from(inp.scx >> 3)
                    } else {
                        let adj = i16::from(!during_obj && inp.model.is_color_family());
                        let sum = i16::from(inp.scx) + self.cursor + 8 - adj;
                        u16::try_from(sum.div_euclid(8).rem_euclid(32)).unwrap_or(0)
                    };
                    self.fetch_map_addr = base + row * 32 + col;
                }
                self.bg_phase = BgFetchPhase::TileData;
            }
            BgFetchPhase::TileData => {
                self.fetch_tile = bus.read_vram(0, self.fetch_map_addr);
                self.fetch_attr = if inp.model.is_color_family() && inp.cgb.cgb_native {
                    bus.read_vram(1, self.fetch_map_addr)
                } else {
                    0
                };
                self.bg_phase = BgFetchPhase::LowAddr;
            }
            BgFetchPhase::LowAddr => {
                self.bg_phase = BgFetchPhase::LowData;
            }
            BgFetchPhase::LowData => {
                let addr = self.bg_pattern_addr(inp, win_line, 0);
                self.last_pattern_addr = addr;
                let bank = if inp.cgb.cgb_native {
                    (self.fetch_attr >> 3) & 1
                } else {
                    0
                };
                self.fetch_lo = bus.read_vram(bank, addr);
                self.bg_phase = BgFetchPhase::HighAddr;
            }
            BgFetchPhase::HighAddr => {
                self.bg_phase = BgFetchPhase::HighData;
            }
            BgFetchPhase::HighData => {
                let addr = self.bg_pattern_addr(inp, win_line, 1);
                self.last_pattern_addr = addr;
                let bank = if inp.cgb.cgb_native {
                    (self.fetch_attr >> 3) & 1
                } else {
                    0
                };
                self.fetch_hi = bus.read_vram(bank, addr);
                if self.fetch_is_window {
                    self.win_tile_x = (self.win_tile_x + 1) & 31;
                }
                if self.bg_fifo.is_empty() {
                    let x_flip = inp.cgb.cgb_native && (self.fetch_attr & 0x20) != 0;
                    self.bg_fifo.push_tile_row(
                        self.fetch_lo,
                        self.fetch_hi,
                        self.fetch_attr,
                        x_flip,
                    );
                    self.bg_phase = BgFetchPhase::TileAddr;
                } else {
                    self.bg_phase = BgFetchPhase::Push;
                }
            }
            BgFetchPhase::Push => {
                if self.bg_fifo.is_empty() {
                    let x_flip = inp.cgb.cgb_native && (self.fetch_attr & 0x20) != 0;
                    self.bg_fifo.push_tile_row(
                        self.fetch_lo,
                        self.fetch_hi,
                        self.fetch_attr,
                        x_flip,
                    );
                    self.bg_phase = BgFetchPhase::TileAddr;
                }
            }
        }
    }

    fn bg_pattern_addr(&self, inp: &Mode3Inputs<'_>, win_line: i16, plane: u16) -> u16 {
        let mut row: u8 = if self.fetch_is_window {
            u8::try_from(win_line.max(0) & 7).unwrap_or(0)
        } else {
            let eff_scy = if inp.model.latches_scy_at_map() {
                self.fetch_scy
            } else {
                inp.scy
            };
            inp.line.wrapping_add(eff_scy) & 7
        };
        if inp.cgb.cgb_native && (self.fetch_attr & 0x40) != 0 {
            row = 7 - row;
        }
        let base: u16 = if (inp.lcdc & LCDC_TILE_UNSIGNED) != 0 {
            0x8000 + u16::from(self.fetch_tile) * 16
        } else {
            let signed = i16::from(i8::from_ne_bytes([self.fetch_tile]));
            u16::try_from(0x9000_i32 + i32::from(signed) * 16).unwrap_or(0x8800)
        };
        base + u16::from(row) * 2 + plane
    }

    /// Validate Mode-3 scalar invariants for savestate restore.
    #[must_use]
    pub fn valid(&self) -> bool {
        self.lead_in <= 5
            && (-16..=160).contains(&self.cursor)
            && self.panel_x <= 160
            && usize::from(self.obj_slot) < MAX_LINE_OBJS
            && self.win_tile_x < 32
            && self.bg_fifo.valid()
            && self.obj_fifo.valid()
    }
}

#[inline]
fn mix_cgb_pixel(inp: &Mode3Inputs<'_>, bg_px: BgPixel, obj_px: ObjPixel) -> PixelCode {
    let obj_enabled = (inp.lcdc & LCDC_OBJ_ENABLE) != 0;
    if inp.cgb.cgb_native {
        let bg_color = bg_px.color & 0x03;
        let bg_prio = (bg_px.attr & 0x80) != 0;
        let master_prio = (inp.lcdc & LCDC_BG_ENABLE) != 0;
        if obj_enabled && obj_px.color != 0 {
            let obj_behind_bg = (obj_px.flags & 0x80) != 0;
            let show_obj = bg_color == 0 || !master_prio || (!bg_prio && !obj_behind_bg);
            if show_obj {
                let pal = obj_px.flags & 0x07;
                return cgb_rgb555_pixel(inp.cgb.obj_color(pal, obj_px.color & 0x03));
            }
        }
        let bg_pal = bg_px.attr & 0x07;
        cgb_rgb555_pixel(inp.cgb.bg_color(bg_pal, bg_color))
    } else {
        let bg_enabled = (inp.lcdc & LCDC_BG_ENABLE) != 0;
        let bg_color = if bg_enabled { bg_px.color & 0x03 } else { 0 };
        if obj_enabled && obj_px.color != 0 {
            let obj_behind_bg = (obj_px.flags & 0x80) != 0;
            if bg_color == 0 || !obj_behind_bg {
                let obp_idx = (obj_px.flags >> 4) & 1;
                let palette = if obp_idx != 0 { inp.obp1 } else { inp.obp0 };
                let shade = (palette >> ((obj_px.color & 0x03) * 2)) & 0x03;
                return cgb_rgb555_pixel(inp.cgb.obj_color(obp_idx, shade));
            }
        }
        let shade = (inp.bgp >> (bg_color * 2)) & 0x03;
        cgb_rgb555_pixel(inp.cgb.bg_color(0, shade))
    }
}

#[inline]
fn mix_dmg_pixel(inp: &Mode3Inputs<'_>, bg_px: BgPixel, obj_px: ObjPixel) -> PixelCode {
    let is_dmg = inp.model.is_dmg_family();
    let bg_enabled = inp.glitches.effective_lcdc0(inp.lcdc, is_dmg);
    let bg_color = if bg_enabled { bg_px.color & 0x03 } else { 0 };
    let obj_enabled = (inp.lcdc & LCDC_OBJ_ENABLE) != 0;

    if obj_enabled && obj_px.color != 0 {
        let obj_behind_bg = (obj_px.flags & 0x80) != 0;
        let show_obj = bg_color == 0 || !obj_behind_bg;
        if show_obj {
            let palette = if (obj_px.flags & 0x10) != 0 {
                inp.glitches.effective_obp1(inp.obp1, is_dmg)
            } else {
                inp.glitches.effective_obp0(inp.obp0, is_dmg)
            };
            let shade = (palette >> ((obj_px.color & 0x03) * 2)) & 0x03;
            return dmg_shade_pixel(shade);
        }
    }

    let bgp = inp.glitches.effective_bgp(inp.bgp, is_dmg);
    let shade = (bgp >> (bg_color * 2)) & 0x03;
    dmg_shade_pixel(shade)
}
