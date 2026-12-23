// SPDX-License-Identifier: MPL-2.0
//! Passive VDL entry decoding, observed per-line display-list reconstruction,
//! and passive `vdl_head` fallback walker (`crates/top-madam/src/lib.rs:214`).

use alloc::{vec, vec::Vec};

use top_core::{
    System,
    tdo::{Tdo, prelude::*},
};
use top_host_api::{TdoVdlDebug, TdoVdlInterpFlags, TdoVdlLine};

use super::ram::{low_u8, low_u16, read_ram_word};

const MAX_VDL_WORDS: usize = 67;
const VDL_ADDR_MASK: u32 = 0x00FF_FFFE;
const VDL_NEXT_MASK: u32 = 0x00FF_FFFC;
const VDL_BITMAP: u32 = 1 << 21;
const VDL_HIGH_VERTICAL: u32 = 1 << 19;
const VDL_RELATIVE_LINK: u32 = 1 << 18;
const VDL_ADVANCE_PREVIOUS: u32 = 1 << 17;
const VDL_LOAD_CURRENT: u32 = 1 << 16;
const VDL_LOAD_PREVIOUS: u32 = 1 << 15;

const DISP_NULL: u32 = 1 << 28;
const DISP_PAL_SELECT: u32 = 1 << 27;
const DISP_SPECIAL_640: u32 = 1 << 26;
const DISP_BYPASS: u32 = 1 << 25;
const DISP_V_INHIBIT: u32 = 1;
const SELECTOR_SHIFTS: [u32; 6] = [4, 6, 8, 15, 17, 19];

#[derive(Clone, Debug)]
struct ObservedVdlEntry {
    addr: u32,
    words: Vec<u32>,
}

/// Accumulated observed `MADAM_VDL_MASTER_ID` per-line traffic for the latest field.
#[derive(Clone, Debug)]
pub(super) struct VdlCapture {
    line_ticks: u64,
    is_pal: bool,
    active_start: u16,
    active_end: u16,
    entries: Vec<Option<ObservedVdlEntry>>,
    row_curr_addrs: Vec<Option<u32>>,
    open_row: Option<usize>,
    has_observed: bool,
}

impl VdlCapture {
    pub(super) fn new(system: &System<Tdo>) -> Self {
        let clio = system.tdo_clio();
        let (active_start, active_end) = clio.standard().vdl_line_range();
        let is_pal = clio.line_dots() == 944;
        let line_ticks = u64::from(system.tdo_timebase().line());
        let rows = usize::from(active_end.saturating_sub(active_start));
        Self {
            line_ticks,
            is_pal,
            active_start,
            active_end,
            entries: vec![None; rows],
            row_curr_addrs: vec![None; rows],
            open_row: None,
            has_observed: false,
        }
    }

    pub(super) fn clear(&mut self) {
        self.entries.fill(None);
        self.row_curr_addrs.fill(None);
        self.open_row = None;
        self.has_observed = false;
    }

    pub(super) fn on_entry_start(&mut self, effect: u64, addr: u32, dma_ctrl: u32) {
        let Some(row) = self.row_index_for_tick(effect) else {
            self.open_row = None;
            return;
        };
        if row == 0 && self.has_observed {
            self.entries.fill(None);
            self.row_curr_addrs.fill(None);
        }
        let expected = 4 + usize::from(low_u8((dma_ctrl >> 9) & 0x3F));
        let mut words = Vec::with_capacity(expected.min(MAX_VDL_WORDS));
        words.push(dma_ctrl);
        self.entries[row] = Some(ObservedVdlEntry { addr, words });
        self.open_row = Some(row);
        self.has_observed = true;
    }

    pub(super) fn on_entry_word(&mut self, data: u32, word_index: usize) {
        let Some(row) = self.open_row else {
            return;
        };
        if let Some(entry) = self.entries.get_mut(row).and_then(Option::as_mut) {
            if word_index == 0 {
                if let Some(first) = entry.words.first_mut() {
                    *first = data;
                }
            } else if entry.words.len() < MAX_VDL_WORDS {
                entry.words.push(data);
            }
        }
    }

    pub(super) fn on_row_capture(&mut self, effect: u64, curr_addr: u32) {
        self.open_row = None;
        if let Some(row) = self.row_index_for_tick(effect) {
            self.row_curr_addrs[row] = Some(curr_addr);
        }
    }

    fn row_index_for_tick(&self, tick: u64) -> Option<usize> {
        let line = scanline_for_tick(tick, self.line_ticks, self.is_pal)?;
        if line < self.active_start || line >= self.active_end {
            return None;
        }
        Some(usize::from(line - self.active_start))
    }

    pub(super) fn build_view(&self, system: &System<Tdo>) -> TdoVdlDebug {
        let madam = system.tdo_madam();
        let clio = system.tdo_clio();
        let live = system.tdo_peek_vdl_state();
        let (active_line_start, active_line_end) = clio.standard().vdl_line_range();
        let clut_dma_enabled = madam.clut_dma_enabled();
        let video_dma_enabled = madam.video_dma_enabled();
        let vdl_head = madam.vdl_head();
        let is_pal = clio.line_dots() == 944;

        let (observed, lines) = if self.has_observed {
            let row_limit =
                if live.active && clio.vcnt() >= active_line_start && clio.vcnt() < active_line_end
                {
                    usize::from(clio.vcnt() - active_line_start) + 1
                } else {
                    self.entries.len()
                };
            (
                true,
                self.reconstruct_observed(video_dma_enabled, is_pal, row_limit),
            )
        } else {
            (
                false,
                walk_passive_vdl(
                    vdl_head,
                    clut_dma_enabled,
                    video_dma_enabled,
                    active_line_start,
                    active_line_end,
                    is_pal,
                    system.tdo_dram(),
                    system.tdo_vram(),
                ),
            )
        };

        TdoVdlDebug {
            vdl_head,
            clut_dma_enabled,
            video_dma_enabled,
            active_line_start,
            active_line_end,
            base_h_start: clio.standard().base_h_start(),
            hdelay: clio.hdelay(),
            line_dots: clio.line_dots(),
            current_vcnt: clio.vcnt(),
            current_hcnt: clio.hcnt(),
            f0_odd: clio.f0_odd(),
            live_dma_ctrl: live.dma_ctrl,
            live_curr_addr: live.curr_addr,
            live_prev_addr: live.prev_addr,
            live_next_addr: live.next_addr,
            live_lines_rem: live.lines_rem,
            live_hold: live.hold,
            live_active: live.active,
            observed,
            lines,
        }
    }

    fn reconstruct_observed(
        &self,
        video_dma_enabled: bool,
        is_pal: bool,
        row_limit: usize,
    ) -> Vec<TdoVdlLine> {
        let mut stepper = VdlStepper::new(video_dma_enabled, is_pal);
        let limit = row_limit.min(self.entries.len());
        let mut out = Vec::with_capacity(limit);
        for row in 0..limit {
            let line = self.active_start + u16::try_from(row).unwrap_or(0);
            let fetched = self.entries[row].as_ref();
            let observed_curr = self.row_curr_addrs[row];
            if let Some(entry) = fetched {
                stepper.apply_entry(entry.addr, &entry.words);
            } else if !stepper.active {
                continue;
            } else {
                stepper.persist_line();
            }
            if let Some(curr) = observed_curr {
                stepper.curr_addr = curr;
            }
            out.push(stepper.snapshot_line(
                line,
                u16::try_from(row).unwrap_or(0),
                fetched.is_some(),
            ));
            stepper.step_after_line();
        }
        out
    }
}

/// Pure passive VDL snapshot when no observer ran.
pub(super) fn passive_vdl_view(system: &System<Tdo>) -> TdoVdlDebug {
    VdlCapture::new(system).build_view(system)
}

#[allow(
    clippy::too_many_arguments,
    reason = "Independent passive VDL walk inputs"
)]
fn walk_passive_vdl(
    vdl_head: u32,
    clut_dma_enabled: bool,
    video_dma_enabled: bool,
    active_start: u16,
    active_end: u16,
    is_pal: bool,
    dram: &[u8],
    vram: &[u8],
) -> Vec<TdoVdlLine> {
    if !clut_dma_enabled || (vdl_head & VDL_NEXT_MASK) == 0 {
        return Vec::new();
    }
    let mut stepper = VdlStepper::new(video_dma_enabled, is_pal);
    let mut out = Vec::with_capacity(usize::from(active_end.saturating_sub(active_start)));
    let mut words = Vec::with_capacity(MAX_VDL_WORDS);

    for line in active_start..active_end {
        let row = line - active_start;
        let target = if line == active_start {
            Some(vdl_head & VDL_NEXT_MASK)
        } else if stepper.active && !stepper.hold && stepper.lines_rem == 0 {
            Some(stepper.next_addr & VDL_NEXT_MASK)
        } else {
            None
        };

        let fetched = if let Some(addr) = target.filter(|&a| a != 0) {
            words.clear();
            if read_vdl_words(addr, dram, vram, &mut words) {
                stepper.apply_entry(addr, &words);
                true
            } else {
                if line == active_start {
                    return out;
                }
                stepper.persist_line();
                false
            }
        } else {
            if !stepper.active {
                break;
            }
            stepper.persist_line();
            false
        };

        out.push(stepper.snapshot_line(line, row, fetched));
        stepper.step_after_line();
    }
    out
}

fn read_vdl_words(addr: u32, dram: &[u8], vram: &[u8], out: &mut Vec<u32>) -> bool {
    let Some(word0) = read_ram_word(addr, dram, vram) else {
        return false;
    };
    let cmd_count = usize::from(low_u8((word0 >> 9) & 0x3F));
    let total = 4 + cmd_count;
    if total > MAX_VDL_WORDS {
        return false;
    }
    out.push(word0);
    for idx in 1..total {
        let phys = addr.wrapping_add(u32::try_from(idx * 4).unwrap_or(0));
        let Some(word) = read_ram_word(phys, dram, vram) else {
            out.clear();
            return false;
        };
        out.push(word);
    }
    true
}

#[allow(
    clippy::struct_excessive_bools,
    reason = "Independent per-line VDL stepper hardware latches"
)]
struct VdlStepper {
    video_dma_enabled: bool,
    is_pal: bool,
    active: bool,
    hold: bool,
    lines_rem: u16,
    entry_addr: u32,
    dma_ctrl: u32,
    curr_addr: u32,
    prev_addr: u32,
    next_addr: u32,
    display_ctrl: u32,
    encoder_ctrl: u16,
    bitmap_enabled: bool,
    clut: [[u8; 3]; 32],
    background: [u8; 3],
}

impl VdlStepper {
    const fn new(video_dma_enabled: bool, is_pal: bool) -> Self {
        Self {
            video_dma_enabled,
            is_pal,
            active: false,
            hold: false,
            lines_rem: 0,
            entry_addr: 0,
            dma_ctrl: 0,
            curr_addr: 0,
            prev_addr: 0,
            next_addr: 0,
            display_ctrl: 0,
            encoder_ctrl: 0,
            bitmap_enabled: false,
            clut: [[0; 3]; 32],
            background: [0; 3],
        }
    }

    fn apply_entry(&mut self, addr: u32, words: &[u32]) {
        if words.len() < 4 {
            return;
        }
        let control = words[0];
        self.entry_addr = addr;
        self.dma_ctrl = control;
        if (control & VDL_LOAD_CURRENT) != 0 {
            self.curr_addr = words[1] & VDL_ADDR_MASK;
        }
        if (control & VDL_LOAD_PREVIOUS) != 0 {
            self.prev_addr = words[2] & VDL_ADDR_MASK;
        }
        self.next_addr = if (control & VDL_RELATIVE_LINK) != 0 {
            addr.wrapping_add(16).wrapping_add(words[3]) & VDL_NEXT_MASK
        } else {
            words[3] & VDL_NEXT_MASK
        };
        let persistence = low_u16(control) & 0x01FF;
        if persistence == 0 {
            self.hold = true;
            self.lines_rem = 0;
        } else {
            self.hold = false;
            self.lines_rem = persistence;
        }
        self.active = true;
        self.display_ctrl &= !DISP_V_INHIBIT;
        self.bitmap_enabled = self.video_dma_enabled && (control & VDL_BITMAP) != 0;

        for &cmd in &words[4..] {
            self.apply_command(cmd);
        }
    }

    fn persist_line(&mut self) {
        self.display_ctrl &= !DISP_V_INHIBIT;
    }

    fn apply_command(&mut self, word: u32) {
        let [tag, r, g, b] = word.to_be_bytes();
        match tag {
            0x00..=0x7F => {
                let idx = usize::from(tag & 31);
                match tag >> 5 {
                    0 => self.clut[idx] = [r, g, b],
                    1 => self.clut[idx][2] = b,
                    2 => self.clut[idx][1] = g,
                    _ => self.clut[idx][0] = r,
                }
            }
            0x80 if (word & 0x00FF_FC00) == 0 => {
                self.encoder_ctrl = u16::from_be_bytes([g, b]);
            }
            0xC0..=0xDF => {
                self.display_ctrl =
                    resolve_display_selectors(self.display_ctrl, word & 0x1FFF_FFFF);
            }
            0xE0 => self.background = [r, g, b],
            _ => {}
        }
    }

    fn snapshot_line(&self, line: u16, display_row: u16, fetched_on_line: bool) -> TdoVdlLine {
        let v_inhibit = (self.display_ctrl & DISP_V_INHIBIT) != 0;
        let source_width = if (self.display_ctrl & DISP_SPECIAL_640) != 0 {
            640
        } else if self.is_pal && (self.display_ctrl & DISP_PAL_SELECT) != 0 {
            384
        } else {
            320
        };
        TdoVdlLine {
            line,
            display_row,
            entry_addr: self.entry_addr,
            fetched_on_line,
            dma_ctrl: self.dma_ctrl,
            display_ctrl: self.display_ctrl,
            encoder_ctrl: self.encoder_ctrl,
            source_addr: self.curr_addr,
            prev_source_addr: self.prev_addr,
            next_entry_addr: self.next_addr,
            bitmap_dma: self.bitmap_enabled,
            bypass_enable: (self.display_ctrl & DISP_BYPASS) != 0,
            null_output: (self.display_ctrl & DISP_NULL) != 0,
            modulo_words: vdl_modulo_words(self.dma_ctrl),
            persistence: low_u16(self.dma_ctrl) & 0x01FF,
            source_width,
            command_count: low_u8((self.dma_ctrl >> 9) & 0x3F),
            interp: TdoVdlInterpFlags {
                h_normal: (self.display_ctrl & (1 << 2)) != 0,
                v_normal: (self.display_ctrl & (1 << 3)) != 0 && !v_inhibit,
                h_window: (self.display_ctrl & (1 << 13)) != 0,
                v_window: (self.display_ctrl & (1 << 14)) != 0 && !v_inhibit,
                v_inhibit_one_line: v_inhibit,
            },
            clut: self.clut,
            background: self.background,
        }
    }

    fn step_after_line(&mut self) {
        if self.bitmap_enabled {
            let modulo = vdl_modulo_words(self.dma_ctrl);
            let high_v = (self.dma_ctrl & VDL_HIGH_VERTICAL) != 0;
            let adv_prev = (self.dma_ctrl & VDL_ADVANCE_PREVIOUS) != 0;
            let next_curr = step_vdl_row_addr(self.curr_addr, modulo, high_v);
            let next_prev = if adv_prev {
                step_vdl_row_addr(self.prev_addr, modulo, high_v)
            } else {
                self.curr_addr
            };
            self.curr_addr = next_curr;
            self.prev_addr = next_prev;
        }
        if self.active && !self.hold && self.lines_rem > 0 {
            self.lines_rem -= 1;
        }
    }
}

pub(super) const fn vdl_modulo_words(dma_ctrl: u32) -> u16 {
    match (dma_ctrl >> 23) & 7 {
        1 => 384,
        2 => 512,
        3 => 640,
        4 => 1024,
        _ => 320,
    }
}

#[allow(clippy::cast_lossless, reason = "const fn integer widening")]
const fn step_vdl_row_addr(addr: u32, modulo: u16, high_vertical: bool) -> u32 {
    let stride = (modulo as u32) * 4;
    let next = if high_vertical {
        addr.wrapping_add(stride)
    } else if addr & 2 == 0 {
        addr.wrapping_add(2)
    } else {
        addr.wrapping_add(stride - 2)
    };
    next & VDL_ADDR_MASK
}

fn resolve_display_selectors(old: u32, mut new: u32) -> u32 {
    for shift in SELECTOR_SHIFTS {
        let mask = 3 << shift;
        if new & mask == mask {
            new = (new & !mask) | (old & mask);
        }
    }
    new
}

fn scanline_for_tick(tick: u64, line_ticks: u64, is_pal: bool) -> Option<u16> {
    if line_ticks == 0 {
        return None;
    }
    let total_lines = tick / line_ticks;
    let (even_lines, pair_lines) = if is_pal {
        (312u64, 625u64)
    } else {
        (263u64, 525u64)
    };
    let rem = total_lines % pair_lines;
    let line = if rem < even_lines {
        rem
    } else {
        rem - even_lines
    };
    u16::try_from(line).ok()
}
