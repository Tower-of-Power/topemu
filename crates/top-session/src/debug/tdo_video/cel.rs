// SPDX-License-Identifier: MPL-2.0
//! Passive 3DO CEL CCB capture, source image preview decoding, projected quad
//! calculation, pixel-to-CEL hit map, and exact-mode cycle accounting
//! (`crates/top-madam/src/lib.rs` CCB table and notes 4–10).

use alloc::{vec, vec::Vec};

use top_core::{
    System, Time,
    tdo::{Tdo, prelude::*},
};
use top_host_api::{
    TDO_NO_CEL_OWNER, TdoCelCycles, TdoCelDisposition, TdoCelEngineSummary, TdoCelEntry,
    TdoCelHitMap, TdoCelSourcePreview,
};

use super::ram::{
    CEL_ADDR_MASK, bits_to_i32, decode_regctl0_width, expand_5_to_8, low_u8, low_u16,
    pack_q16_pair, read_ram_bits, read_ram_bits_lrform, read_ram_byte, read_ram_halfword,
    read_ram_word, unpack_q16_pair,
};

const MAX_CELS_PER_FRAME: usize = 1024;
const MAX_PASSIVE_CHAIN: usize = 256;
const MAX_CEL_PREVIEW_DIM: u16 = 256;
const MAX_HIT_MAP_WIDTH: u16 = 1024;
const MAX_HIT_MAP_HEIGHT: u16 = 512;
const MAX_FETCH_WORDS: usize = 31;

const FLAG_SKIP: u32 = 1 << 31;
const FLAG_LAST: u32 = 1 << 30;
const FLAG_NPABS: u32 = 1 << 29;
const FLAG_SPABS: u32 = 1 << 28;
const FLAG_PPABS: u32 = 1 << 27;
const FLAG_LDSIZE: u32 = 1 << 26;
const FLAG_LDPRS: u32 = 1 << 25;
const FLAG_LDPPMP: u32 = 1 << 24;
const FLAG_LDPLUT: u32 = 1 << 23;
const FLAG_CCBPRE: u32 = 1 << 22;
const FLAG_YOXY: u32 = 1 << 21;
const FLAG_PACKED: u32 = 1 << 9;
const FLAG_BGND: u32 = 1 << 5;
const FLAG_PLUTA_MASK: u32 = 0x0F;

const STATUS_SPRPAU: u32 = 1 << 5;
const PRE0_LINEAR: u32 = 1 << 4;
const PRE0_REP8: u32 = 1 << 3;
const PRE0_BPP_MASK: u32 = 0x7;
const PRE1_LRFORM: u32 = 1 << 11;
const IPNLSB_SHIFT: u32 = 20;

/// Decodes as [`BPP_1`] (`top-madam` note 6, U-1030).
const BPP_0: u32 = 0;
const BPP_1: u32 = 1;
const BPP_2: u32 = 2;
const BPP_4: u32 = 3;
const BPP_6: u32 = 4;
const BPP_8: u32 = 5;
const BPP_16: u32 = 6;

/// Shadowed MADAM CEL register file updated passively from ARM MMIO writes and CCB fetches.
#[derive(Clone, Debug)]
pub(super) struct CelShadow {
    pub(super) cel_ctl0: u32,
    pub(super) ppmpc: u32,
    pub(super) regctl: [u32; 4],
    pub(super) cel_geom: [u32; 8],
    pub(super) pre0: u32,
    pub(super) pre1: u32,
    pub(super) plut: [u16; 32],
}

impl CelShadow {
    pub(super) fn from_system(system: &System<Tdo>) -> Self {
        let madam = system.tdo_madam();
        let snap = system.tdo_peek_cel_state();
        Self {
            cel_ctl0: snap.cel_ctl0,
            ppmpc: snap.ppmpc,
            regctl: snap.regctl,
            cel_geom: core::array::from_fn(|i| {
                madam.peek_word(0x0140 + u32::try_from(i * 4).unwrap_or(0))
            }),
            pre0: snap.pre0,
            pre1: snap.pre1,
            plut: *system.tdo_peek_plut(),
        }
    }

    pub(super) fn apply_arm_write(&mut self, addr: u32, data: u32) {
        let offset = addr & 0x07FC;
        match offset {
            0x0110 => self.cel_ctl0 = data,
            0x0120 => self.ppmpc = data,
            0x0130..=0x013C => {
                let idx = usize::try_from((offset - 0x0130) / 4).unwrap_or(0);
                self.regctl[idx] = data;
            }
            0x0140..=0x015C => {
                let idx = usize::try_from((offset - 0x0140) / 4).unwrap_or(0);
                self.cel_geom[idx] = data;
            }
            0x0180..=0x01BC => {
                let pair = usize::try_from((offset - 0x0180) / 4).unwrap_or(0);
                let [b3, b2, b1, b0] = data.to_be_bytes();
                self.plut[pair * 2] = u16::from_be_bytes([b3, b2]);
                self.plut[pair * 2 + 1] = u16::from_be_bytes([b1, b0]);
            }
            _ => {}
        }
    }

    fn write_base(&self) -> u32 {
        self.regctl[3] & CEL_ADDR_MASK
    }

    fn write_width(&self) -> u16 {
        decode_regctl0_width(low_u8(self.regctl[0] >> 8))
    }

    fn clip_bounds(&self) -> (u16, u16) {
        (
            low_u16(self.regctl[1]) & 0x07FF,
            low_u16(self.regctl[1] >> 16) & 0x07FF,
        )
    }

    fn unpack_geom(&self) -> ([i32; 2], [i32; 2], [i32; 2], [i32; 2]) {
        let (xpos, ypos) = unpack_q16_pair(self.cel_geom[0], self.cel_geom[1]);
        let (vdx, vdy) = unpack_q16_pair(self.cel_geom[2], self.cel_geom[3]);
        let [hdx, hdy, perspective_x, perspective_y] = [
            self.cel_geom[4],
            self.cel_geom[5],
            self.cel_geom[6],
            self.cel_geom[7],
        ]
        .map(bits_to_i32);
        (
            [xpos, ypos],
            [hdx, hdy],
            [vdx, vdy],
            [perspective_x, perspective_y],
        )
    }
}

/// Accumulated observed CCB list and pixel-to-CEL hit map for the current frame.
#[derive(Clone, Debug)]
pub(super) struct CelCapture {
    pub(super) bus_period: u64,
    pub(super) shadow: CelShadow,
    pub(super) entries: Vec<TdoCelEntry>,
    pub(super) omitted: u32,
    pub(super) hit_map: TdoCelHitMap,
    active_index: Option<usize>,
    pending_words: Vec<(u32, u32)>,
    pending_parsed: bool,
}

impl CelCapture {
    pub(super) fn new(system: &System<Tdo>) -> Self {
        let (_, bus_p) = system
            .tdo_config()
            .multiplier
            .arm_bus_periods(system.tdo_timebase());
        Self {
            bus_period: u64::from(bus_p).max(1),
            shadow: CelShadow::from_system(system),
            entries: Vec::new(),
            omitted: 0,
            hit_map: TdoCelHitMap::default(),
            active_index: None,
            pending_words: Vec::with_capacity(MAX_FETCH_WORDS),
            pending_parsed: true,
        }
    }

    pub(super) fn begin_frame(&mut self, system: &System<Tdo>) {
        self.shadow = CelShadow::from_system(system);
        self.entries.clear();
        self.omitted = 0;
        self.hit_map = TdoCelHitMap::default();
        self.active_index = None;
        self.pending_words.clear();
        self.pending_parsed = true;
    }

    pub(super) fn on_arm_reg(&mut self, addr: u32, data: u32) {
        if (addr & 0x07FC) == 0x0104 {
            // SPRSTOP interrupts any in-flight CCB.
            self.finalize_pending_words();
            if let Some(idx) = self.active_index.take()
                && let Some(entry) = self.entries.get_mut(idx)
            {
                entry.disposition = TdoCelDisposition::Interrupted;
            }
            return;
        }
        self.shadow.apply_arm_write(addr, data);
    }

    pub(super) fn on_cel_start(&mut self, at: Time, ccb_addr: u32, flags: u32, next_ccb: u32) {
        self.finalize_pending_words();
        if self.entries.len() >= MAX_CELS_PER_FRAME {
            self.omitted = self.omitted.saturating_add(1);
            self.active_index = None;
            self.pending_words.clear();
            self.pending_parsed = true;
            return;
        }
        let index = u32::try_from(self.entries.len()).unwrap_or(u32::MAX);
        let ([xpos, ypos], [hdx, hdy], [vdx, vdy], [perspective_x, perspective_y]) =
            self.shadow.unpack_geom();
        let (clip_x, clip_y) = self.shadow.clip_bounds();
        self.entries.push(TdoCelEntry {
            index,
            address: ccb_addr,
            flags,
            raw_next_ptr: 0,
            next_ptr: next_ccb,
            raw_source_ptr: 0,
            source_ptr: 0,
            data_ptr: 0,
            raw_plut_ptr: 0,
            plut_ptr: 0,
            pre0: self.shadow.pre0,
            pre1: self.shadow.pre1,
            plut: self.shadow.plut,
            pixc: self.shadow.ppmpc,
            xpos,
            ypos,
            hdx,
            hdy,
            vdx,
            vdy,
            hddx: perspective_x,
            hddy: perspective_y,
            cel_ctl0: self.shadow.cel_ctl0,
            write_base: self.shadow.write_base(),
            write_width: self.shadow.write_width(),
            clip_x,
            clip_y,
            source_width: 0,
            source_height: 0,
            quad_corners: [[0; 2]; 4],
            source_preview: None,
            disposition: TdoCelDisposition::InProgress,
            status: 0,
            cycles: TdoCelCycles {
                started_at: at,
                ..TdoCelCycles::default()
            },
        });
        self.active_index = Some(self.entries.len() - 1);
        self.pending_words.clear();
        self.pending_parsed = false;
    }

    pub(super) fn on_cel_fetch_cycle(&mut self, grant: u64) {
        let Some(idx) = self.active_index else {
            return;
        };
        if let Some(entry) = self.entries.get_mut(idx) {
            entry.cycles.started_at = Time::tdo(grant);
            entry.cycles.fetch_beats = entry.cycles.fetch_beats.saturating_add(1);
            entry.cycles.total_beats =
                u64::from(entry.cycles.fetch_beats).saturating_add(entry.cycles.pixel_write_beats);
        }
    }

    pub(super) fn on_cel_fetch_word(&mut self, addr: u32, data: u32) {
        if self.active_index.is_none() || self.pending_parsed {
            return;
        }
        if self.pending_words.len() < MAX_FETCH_WORDS {
            self.pending_words.push((addr, data));
        }
        if let Some(idx) = self.active_index
            && let Some(entry) = self.entries.get_mut(idx)
        {
            entry.cycles.fetch_words = entry.cycles.fetch_words.saturating_add(1);
        }
    }

    pub(super) fn on_cel_pixel_write(&mut self, addr: u32) {
        self.finalize_pending_words();
        let Some(idx) = self.active_index else {
            return;
        };
        let Some(entry) = self.entries.get_mut(idx) else {
            return;
        };
        entry.cycles.pixel_write_beats = entry.cycles.pixel_write_beats.saturating_add(1);
        entry.cycles.total_beats =
            u64::from(entry.cycles.fetch_beats).saturating_add(entry.cycles.pixel_write_beats);

        let owner_index = entry.index;
        let write_base = entry.write_base;
        let write_width = entry.write_width;
        let clip_y = entry.clip_y;
        self.record_hit_pixel(write_base, write_width, clip_y, addr, owner_index);
    }

    pub(super) fn on_cel_end(&mut self, at: Time, status: u32, next_ccb: u32) {
        self.finalize_pending_words();
        let Some(idx) = self.active_index.take() else {
            return;
        };
        if let Some(entry) = self.entries.get_mut(idx) {
            entry.status = status;
            if next_ccb != 0 {
                entry.next_ptr = next_ccb;
            }
            entry.cycles.ended_at = Some(at);
            let elapsed = at.edge.saturating_sub(entry.cycles.started_at.edge);
            entry.cycles.elapsed_ticks = elapsed;
            entry.cycles.elapsed_b_ticks = elapsed / self.bus_period;
            entry.disposition = if (entry.flags & FLAG_SKIP) != 0 {
                TdoCelDisposition::Skipped
            } else if (status & STATUS_SPRPAU) != 0 {
                TdoCelDisposition::Paused
            } else {
                TdoCelDisposition::Completed
            };
        }
    }

    pub(super) fn finalize_pending_words(&mut self) {
        if self.pending_parsed {
            return;
        }
        self.pending_parsed = true;
        let Some(idx) = self.active_index else {
            self.pending_words.clear();
            return;
        };
        let Some(entry) = self.entries.get_mut(idx) else {
            self.pending_words.clear();
            return;
        };
        apply_fetched_words(entry, &mut self.shadow, &self.pending_words);
        self.pending_words.clear();
    }

    fn record_hit_pixel(
        &mut self,
        write_base: u32,
        write_width: u16,
        clip_y: u16,
        addr: u32,
        owner_index: u32,
    ) {
        if write_width == 0 || addr < write_base {
            return;
        }
        let target_w = write_width.min(MAX_HIT_MAP_WIDTH);
        let target_h = clip_y.saturating_add(1).clamp(1, MAX_HIT_MAP_HEIGHT);
        if self.hit_map.owners.is_empty()
            || self.hit_map.write_base != write_base
            || self.hit_map.width != target_w
            || self.hit_map.height != target_h
        {
            let count = usize::from(target_w) * usize::from(target_h);
            self.hit_map = TdoCelHitMap {
                width: target_w,
                height: target_h,
                write_base,
                owners: vec![TDO_NO_CEL_OWNER; count],
            };
        }
        let rel = addr - write_base;
        let word_idx = rel >> 2;
        let y_lsb = (rel >> 1) & 1;
        let stride = u32::from(write_width);
        let x = word_idx % stride;
        let y = (word_idx / stride).saturating_mul(2).saturating_add(y_lsb);
        if x < u32::from(self.hit_map.width)
            && y < u32::from(self.hit_map.height)
            && let (Ok(y_idx), Ok(x_idx)) = (usize::try_from(y), usize::try_from(x))
        {
            let slot = y_idx * usize::from(self.hit_map.width) + x_idx;
            if let Some(cell) = self.hit_map.owners.get_mut(slot) {
                *cell = owner_index;
            }
        }
    }

    /// Populates passive decoded source previews and projected destination quad
    /// corners for every captured CCB using current RAM without mutating state.
    pub(super) fn materialize_previews(&mut self, dram: &[u8], vram: &[u8]) {
        self.finalize_pending_words();
        for entry in &mut self.entries {
            populate_preview_and_quad(entry, dram, vram);
        }
    }
}

/// Builds a passive live CEL engine register summary from `&System<Tdo>`.
pub(super) fn cel_engine_summary(system: &System<Tdo>, omitted_cels: u32) -> TdoCelEngineSummary {
    let snap = system.tdo_peek_cel_state();
    TdoCelEngineSummary {
        busy: system.tdo_cel_busy(),
        paused: system.tdo_cel_paused(),
        status: snap.status,
        cel_ctl0: snap.cel_ctl0,
        ppmpc: snap.ppmpc,
        regctl: snap.regctl,
        ccb_addr: snap.ccb_addr,
        next_ccb: snap.next_ccb,
        omitted_cels,
    }
}

/// Passively walks the configured CCB chain from live MADAM pointers when no
/// observer ran during execution.
pub(super) fn walk_passive_ccbs(system: &System<Tdo>) -> (Vec<TdoCelEntry>, u32) {
    let snap = system.tdo_peek_cel_state();
    let madam = system.tdo_madam();
    let start_addr = if snap.ccb_addr != 0 {
        snap.ccb_addr
    } else {
        madam.peek_word(0x05A4) & CEL_ADDR_MASK
    };
    if start_addr == 0 {
        return (Vec::new(), 0);
    }
    let dram = system.tdo_dram();
    let vram = system.tdo_vram();
    let mut shadow = CelShadow::from_system(system);
    let mut entries = Vec::new();
    let mut visited = Vec::new();
    let mut cursor = start_addr;
    let mut omitted = 0u32;

    while cursor != 0 && !visited.contains(&cursor) {
        if entries.len() >= MAX_PASSIVE_CHAIN {
            omitted = omitted.saturating_add(1);
            break;
        }
        visited.push(cursor);
        let Some(words) = read_passive_ccb_words(cursor, &shadow, dram, vram) else {
            break;
        };
        let flags = words[0].1;
        let ([xpos, ypos], [hdx, hdy], [vdx, vdy], [perspective_x, perspective_y]) =
            shadow.unpack_geom();
        let (clip_x, clip_y) = shadow.clip_bounds();
        let mut entry = TdoCelEntry {
            index: u32::try_from(entries.len()).unwrap_or(u32::MAX),
            address: cursor,
            flags,
            raw_next_ptr: 0,
            next_ptr: 0,
            raw_source_ptr: 0,
            source_ptr: 0,
            data_ptr: 0,
            raw_plut_ptr: 0,
            plut_ptr: 0,
            pre0: shadow.pre0,
            pre1: shadow.pre1,
            plut: shadow.plut,
            pixc: shadow.ppmpc,
            xpos,
            ypos,
            hdx,
            hdy,
            vdx,
            vdy,
            hddx: perspective_x,
            hddy: perspective_y,
            cel_ctl0: shadow.cel_ctl0,
            write_base: shadow.write_base(),
            write_width: shadow.write_width(),
            clip_x,
            clip_y,
            source_width: 0,
            source_height: 0,
            quad_corners: [[0; 2]; 4],
            source_preview: None,
            disposition: if (flags & FLAG_SKIP) != 0 {
                TdoCelDisposition::Skipped
            } else {
                TdoCelDisposition::Completed
            },
            status: snap.status,
            cycles: TdoCelCycles {
                started_at: system.cut(),
                fetch_words: u16::try_from(words.len()).unwrap_or(u16::MAX),
                ..TdoCelCycles::default()
            },
        };
        apply_fetched_words(&mut entry, &mut shadow, &words);
        populate_preview_and_quad(&mut entry, dram, vram);
        let last = (entry.flags & FLAG_LAST) != 0;
        let next = entry.next_ptr;
        entries.push(entry);
        if last {
            break;
        }
        cursor = next;
    }
    (entries, omitted)
}

fn read_passive_ccb_words(
    ccb_addr: u32,
    shadow: &CelShadow,
    dram: &[u8],
    vram: &[u8],
) -> Option<Vec<(u32, u32)>> {
    let flags = read_ram_word(ccb_addr, dram, vram)?;
    let mut words = Vec::with_capacity(MAX_FETCH_WORDS);
    words.push((ccb_addr, flags));
    for offset in [4u32, 8, 12, 16, 20] {
        let addr = ccb_addr.wrapping_add(offset);
        if let Some(word) = read_ram_word(addr, dram, vram) {
            words.push((addr, word));
        }
    }
    let raw_src = words
        .iter()
        .find(|&&(a, _)| a == ccb_addr.wrapping_add(8))
        .map_or(0, |&(_, w)| w);
    let raw_plut = words
        .iter()
        .find(|&&(a, _)| a == ccb_addr.wrapping_add(12))
        .map_or(0, |&(_, w)| w);
    let source_ptr = resolve_ccb_ptr(
        ccb_addr.wrapping_add(12),
        raw_src,
        (flags & FLAG_SPABS) != 0,
    );
    let plut_ptr = resolve_ccb_ptr(
        ccb_addr.wrapping_add(16),
        raw_plut,
        (flags & FLAG_PPABS) != 0,
    );

    let mut cursor = ccb_addr.wrapping_add(24);
    let push_opt = |words: &mut Vec<(u32, u32)>, addr: u32| {
        if let Some(word) = read_ram_word(addr, dram, vram) {
            words.push((addr, word));
        }
    };
    if (flags & FLAG_LDSIZE) != 0 {
        for off in [0u32, 4, 8, 12] {
            push_opt(&mut words, cursor.wrapping_add(off));
        }
        cursor = cursor.wrapping_add(16);
    }
    if (flags & FLAG_LDPRS) != 0 {
        push_opt(&mut words, cursor);
        push_opt(&mut words, cursor.wrapping_add(4));
        cursor = cursor.wrapping_add(8);
    }
    if (flags & FLAG_LDPPMP) != 0 {
        push_opt(&mut words, cursor);
        cursor = cursor.wrapping_add(4);
    }

    let packed = (flags & FLAG_PACKED) != 0;
    let skipped = (flags & FLAG_SKIP) != 0;
    let mut pre0 = shadow.pre0;
    if (flags & FLAG_CCBPRE) != 0 {
        if let Some(word) = read_ram_word(cursor, dram, vram) {
            pre0 = word;
            words.push((cursor, word));
        }
        if !packed {
            push_opt(&mut words, cursor.wrapping_add(4));
        }
    } else if !skipped && source_ptr != 0 {
        if let Some(word) = read_ram_word(source_ptr, dram, vram) {
            pre0 = word;
            words.push((source_ptr, word));
            if !packed {
                let pre1_addr = source_ptr.wrapping_add(4) & CEL_ADDR_MASK;
                push_opt(&mut words, pre1_addr);
            }
        }
    }

    if (flags & FLAG_LDPLUT) != 0 && plut_ptr != 0 {
        let count = plut_word_count(pre0 & PRE0_BPP_MASK);
        for idx in 0..count {
            let addr = plut_ptr.wrapping_add(u32::try_from(idx * 4).unwrap_or(0));
            if let Some(word) = read_ram_word(addr, dram, vram) {
                words.push((addr, word));
            } else {
                break;
            }
        }
    }
    Some(words)
}

fn take_word(words: &[(u32, u32)], pos: &mut usize, expected_addr: u32) -> Option<u32> {
    let aligned = expected_addr & CEL_ADDR_MASK;
    if let Some(&(addr, data)) = words.get(*pos)
        && (addr & CEL_ADDR_MASK) == aligned
    {
        *pos += 1;
        return Some(data);
    }
    None
}

fn apply_fetched_words(entry: &mut TdoCelEntry, shadow: &mut CelShadow, words: &[(u32, u32)]) {
    let ccb_addr = entry.address;
    let mut pos = 0usize;
    let Some(flags) = take_word(words, &mut pos, ccb_addr) else {
        return;
    };
    let raw_next = take_word(words, &mut pos, ccb_addr.wrapping_add(4)).unwrap_or(0);
    let raw_src = take_word(words, &mut pos, ccb_addr.wrapping_add(8)).unwrap_or(0);
    let raw_plut = take_word(words, &mut pos, ccb_addr.wrapping_add(12)).unwrap_or(0);
    let raw_x = take_word(words, &mut pos, ccb_addr.wrapping_add(16)).unwrap_or(0);
    let raw_y = take_word(words, &mut pos, ccb_addr.wrapping_add(20)).unwrap_or(0);

    let next_ptr = resolve_ccb_ptr(
        ccb_addr.wrapping_add(8),
        raw_next,
        (flags & FLAG_NPABS) != 0,
    );
    let source_ptr = resolve_ccb_ptr(
        ccb_addr.wrapping_add(12),
        raw_src,
        (flags & FLAG_SPABS) != 0,
    );
    let plut_ptr = resolve_ccb_ptr(
        ccb_addr.wrapping_add(16),
        raw_plut,
        (flags & FLAG_PPABS) != 0,
    );

    let skipped = (flags & FLAG_SKIP) != 0;
    if !skipped && (flags & FLAG_YOXY) != 0 {
        let (pos_int, pos_frac) = pack_q16_pair(raw_x, raw_y);
        shadow.cel_geom[0] = pos_int;
        shadow.cel_geom[1] = pos_frac;
    }

    let data_ptr = apply_optional_ccb_words(
        ccb_addr.wrapping_add(24),
        flags,
        source_ptr,
        plut_ptr,
        shadow,
        words,
        &mut pos,
    );

    let ([xpos, ypos], [hdx, hdy], [vdx, vdy], [perspective_x, perspective_y]) =
        shadow.unpack_geom();
    entry.flags = flags;
    entry.raw_next_ptr = raw_next;
    entry.next_ptr = next_ptr;
    entry.raw_source_ptr = raw_src;
    entry.source_ptr = source_ptr;
    entry.data_ptr = data_ptr;
    entry.raw_plut_ptr = raw_plut;
    entry.plut_ptr = plut_ptr;
    entry.pre0 = shadow.pre0;
    entry.pre1 = shadow.pre1;
    entry.plut = shadow.plut;
    entry.pixc = shadow.ppmpc;
    entry.xpos = xpos;
    entry.ypos = ypos;
    entry.hdx = hdx;
    entry.hdy = hdy;
    entry.vdx = vdx;
    entry.vdy = vdy;
    entry.hddx = perspective_x;
    entry.hddy = perspective_y;
}

fn apply_optional_ccb_words(
    mut cursor: u32,
    flags: u32,
    source_ptr: u32,
    plut_ptr: u32,
    shadow: &mut CelShadow,
    words: &[(u32, u32)],
    pos: &mut usize,
) -> u32 {
    let skipped = (flags & FLAG_SKIP) != 0;
    if (flags & FLAG_LDSIZE) != 0 {
        shadow.cel_geom[4] = take_word(words, pos, cursor).unwrap_or(0);
        shadow.cel_geom[5] = take_word(words, pos, cursor.wrapping_add(4)).unwrap_or(0);
        let vd_x = take_word(words, pos, cursor.wrapping_add(8)).unwrap_or(0);
        let vd_y = take_word(words, pos, cursor.wrapping_add(12)).unwrap_or(0);
        let (vd_int, vd_frac) = pack_q16_pair(vd_x, vd_y);
        shadow.cel_geom[2] = vd_int;
        shadow.cel_geom[3] = vd_frac;
        cursor = cursor.wrapping_add(16);
    }
    if (flags & FLAG_LDPRS) != 0 {
        shadow.cel_geom[6] = take_word(words, pos, cursor).unwrap_or(0);
        shadow.cel_geom[7] = take_word(words, pos, cursor.wrapping_add(4)).unwrap_or(0);
        cursor = cursor.wrapping_add(8);
    }
    if (flags & FLAG_LDPPMP) != 0 {
        shadow.ppmpc = take_word(words, pos, cursor).unwrap_or(0);
        cursor = cursor.wrapping_add(4);
    }

    let packed = (flags & FLAG_PACKED) != 0;
    let mut data_ptr = source_ptr;
    if (flags & FLAG_CCBPRE) != 0 {
        shadow.pre0 = take_word(words, pos, cursor).unwrap_or(0);
        if !packed {
            shadow.pre1 = take_word(words, pos, cursor.wrapping_add(4)).unwrap_or(0);
        }
    } else if !skipped && source_ptr != 0 {
        if let Some(pre0) = take_word(words, pos, source_ptr) {
            shadow.pre0 = pre0;
            data_ptr = source_ptr.wrapping_add(4) & CEL_ADDR_MASK;
            if !packed {
                if let Some(pre1) = take_word(words, pos, data_ptr) {
                    shadow.pre1 = pre1;
                }
                data_ptr = data_ptr.wrapping_add(4) & CEL_ADDR_MASK;
            }
        }
    }

    if (flags & FLAG_LDPLUT) != 0 && plut_ptr != 0 {
        let count = plut_word_count(shadow.pre0 & PRE0_BPP_MASK);
        for idx in 0..count {
            let addr = plut_ptr.wrapping_add(u32::try_from(idx * 4).unwrap_or(0));
            let Some(word) = take_word(words, pos, addr) else {
                break;
            };
            let [b3, b2, b1, b0] = word.to_be_bytes();
            shadow.plut[idx * 2] = u16::from_be_bytes([b3, b2]);
            shadow.plut[idx * 2 + 1] = u16::from_be_bytes([b1, b0]);
        }
    }
    data_ptr
}

fn populate_preview_and_quad(entry: &mut TdoCelEntry, dram: &[u8], vram: &[u8]) {
    let packed = entry.is_packed();
    let total_rows = total_source_rows(entry.flags, entry.pre0, entry.pre1);
    let preview = (!entry.is_skip() && is_supported_format(entry.pre0) && entry.data_ptr != 0)
        .then(|| {
            if packed {
                decode_packed_preview(entry, total_rows, dram, vram)
            } else {
                decode_unpacked_preview(entry, total_rows, dram, vram)
            }
        })
        .flatten();

    let (src_w, src_h) = if packed {
        preview
            .as_ref()
            .map_or((0, total_rows), |p| (p.width, total_rows))
    } else {
        (retained_row_width(entry.pre0, entry.pre1), total_rows)
    };
    entry.source_width = src_w;
    entry.source_height = src_h;
    entry.quad_corners = compute_quad_corners(entry, src_w, src_h);
    entry.source_preview = preview;
}

/// Computes projected destination quad corners `[TL, TR, BR, BL]` in integer pixels
/// (`crates/top-madam/src/lib.rs` note 9).
fn compute_quad_corners(entry: &TdoCelEntry, width: u16, height: u16) -> [[i32; 2]; 4] {
    let w = i64::from(width);
    let h = i64::from(height);
    let ox = i64::from(entry.xpos) << 4;
    let oy = i64::from(entry.ypos) << 4;
    let hdx = i64::from(entry.hdx);
    let hdy = i64::from(entry.hdy);
    let vdx = i64::from(entry.vdx) << 4;
    let vdy = i64::from(entry.vdy) << 4;
    let perspective_x = i64::from(entry.hddx);
    let perspective_y = i64::from(entry.hddy);

    let bottom_origin_x = ox.saturating_add(h.saturating_mul(vdx));
    let bottom_origin_y = oy.saturating_add(h.saturating_mul(vdy));
    let bottom_step_x = hdx.saturating_add(h.saturating_mul(perspective_x));
    let bottom_step_y = hdy.saturating_add(h.saturating_mul(perspective_y));

    let corners = [
        (ox, oy),
        (
            ox.saturating_add(w.saturating_mul(hdx)),
            oy.saturating_add(w.saturating_mul(hdy)),
        ),
        (
            bottom_origin_x.saturating_add(w.saturating_mul(bottom_step_x)),
            bottom_origin_y.saturating_add(w.saturating_mul(bottom_step_y)),
        ),
        (bottom_origin_x, bottom_origin_y),
    ];
    corners.map(|(x, y)| [clamp_i32(x >> 20), clamp_i32(y >> 20)])
}

fn clamp_i32(val: i64) -> i32 {
    i32::try_from(val.clamp(i64::from(i32::MIN), i64::from(i32::MAX))).unwrap_or(0)
}

fn decode_unpacked_preview(
    entry: &TdoCelEntry,
    total_rows: u16,
    dram: &[u8],
    vram: &[u8],
) -> Option<TdoCelSourcePreview> {
    let width = retained_row_width(entry.pre0, entry.pre1);
    if width == 0 || total_rows == 0 {
        return None;
    }
    let bpp = entry.pre0 & PRE0_BPP_MASK;
    let bits = bpp_bit_width(bpp)?;
    let skipx = (entry.pre0 >> 24) & 0x0F;
    let woffset = if bpp >= BPP_8 {
        (entry.pre1 >> 16) & 0x03FF
    } else {
        (entry.pre1 >> 24) & 0x00FF
    };
    let row_stride = (woffset + 2) * 4;
    let lrform = entry.is_lrform();

    let out_w = width.min(MAX_CEL_PREVIEW_DIM);
    let out_h = total_rows.min(MAX_CEL_PREVIEW_DIM);
    let truncated = width > MAX_CEL_PREVIEW_DIM || total_rows > MAX_CEL_PREVIEW_DIM;
    let pixel_count = usize::from(out_w) * usize::from(out_h);
    let mut rgb888 = vec![0u8; pixel_count * 3];
    let mut opaque = vec![0u8; pixel_count.div_ceil(8)];

    for row in 0..out_h {
        let row_u32 = u32::from(row);
        for col in 0..out_w {
            let sample_col = skipx + u32::from(col);
            let bit_off = sample_col.wrapping_mul(u32::from(bits));
            let raw = if lrform {
                let pair_base = entry
                    .data_ptr
                    .wrapping_add((row_u32 >> 1).wrapping_mul(row_stride));
                read_ram_bits_lrform(pair_base, (row_u32 & 1) << 1, bit_off, bits, dram, vram)
            } else {
                let row_base = entry
                    .data_ptr
                    .wrapping_add(row_u32.wrapping_mul(row_stride));
                read_ram_bits(row_base, bit_off, bits, dram, vram)
            };
            if let Some(raw) = raw
                && let Some(rgb) = decode_source_sample(entry, raw)
            {
                put_preview_pixel(&mut rgb888, &mut opaque, out_w, col, row, rgb);
            }
        }
    }

    Some(TdoCelSourcePreview {
        width: out_w,
        height: out_h,
        truncated,
        rgb888,
        opaque,
    })
}

fn decode_packed_preview(
    entry: &TdoCelEntry,
    total_rows: u16,
    dram: &[u8],
    vram: &[u8],
) -> Option<TdoCelSourcePreview> {
    if total_rows == 0 {
        return None;
    }
    let bpp = entry.pre0 & PRE0_BPP_MASK;
    let bits = bpp_bit_width(bpp)?;
    let skipx = low_u8((entry.pre0 >> 24) & 0x0F);
    let out_h = total_rows.min(MAX_CEL_PREVIEW_DIM);
    let mut truncated = total_rows > MAX_CEL_PREVIEW_DIM;
    let mut rows_pixels: Vec<Vec<Option<[u8; 3]>>> = Vec::with_capacity(usize::from(out_h));
    let mut max_w = 0u16;
    let mut row_addr = entry.data_ptr;

    for _ in 0..out_h {
        let header = if bpp >= BPP_8 {
            read_ram_halfword(row_addr, dram, vram).map(|h| (u32::from(h & 0x03FF), 16u32))
        } else {
            read_ram_byte(row_addr, dram, vram).map(|b| (u32::from(b), 8u32))
        };
        let Some((woffset, mut bit_pos)) = header else {
            break;
        };
        let row_bits = (woffset + 2) * 32;
        let row_stride_bytes = (woffset + 2) * 4;
        let mut row_out = Vec::new();
        let mut skip_rem = skipx;

        decode_packed_row(
            entry,
            row_addr,
            &mut bit_pos,
            row_bits,
            bits,
            &mut skip_rem,
            &mut row_out,
            &mut truncated,
            dram,
            vram,
        );
        max_w = max_w.max(u16::try_from(row_out.len()).unwrap_or(MAX_CEL_PREVIEW_DIM));
        rows_pixels.push(row_out);
        row_addr = row_addr.wrapping_add(row_stride_bytes) & CEL_ADDR_MASK;
    }

    if max_w == 0 || rows_pixels.is_empty() {
        return None;
    }
    let out_w = max_w.min(MAX_CEL_PREVIEW_DIM);
    let actual_h = u16::try_from(rows_pixels.len()).unwrap_or(out_h);
    let pixel_count = usize::from(out_w) * usize::from(actual_h);
    let mut rgb888 = vec![0u8; pixel_count * 3];
    let mut opaque = vec![0u8; pixel_count.div_ceil(8)];
    for (row_idx, row_data) in rows_pixels.iter().enumerate() {
        let y = u16::try_from(row_idx).unwrap_or(0);
        for (col_idx, pixel) in row_data.iter().take(usize::from(out_w)).enumerate() {
            if let Some(rgb) = *pixel {
                let x = u16::try_from(col_idx).unwrap_or(0);
                put_preview_pixel(&mut rgb888, &mut opaque, out_w, x, y, rgb);
            }
        }
    }

    Some(TdoCelSourcePreview {
        width: out_w,
        height: actual_h,
        truncated,
        rgb888,
        opaque,
    })
}

#[allow(
    clippy::too_many_arguments,
    reason = "Stateful packed bitstream row decoder"
)]
fn decode_packed_row(
    entry: &TdoCelEntry,
    row_addr: u32,
    bit_pos: &mut u32,
    row_bits: u32,
    bits: u8,
    skip_rem: &mut u8,
    out: &mut Vec<Option<[u8; 3]>>,
    truncated: &mut bool,
    dram: &[u8],
    vram: &[u8],
) {
    let max_cols = usize::from(MAX_CEL_PREVIEW_DIM);
    while *bit_pos + 2 <= row_bits {
        let Some(opcode) = read_ram_bits(row_addr, *bit_pos, 2, dram, vram) else {
            break;
        };
        *bit_pos += 2;
        if opcode == 0 || *bit_pos + 6 > row_bits {
            break;
        }
        let Some(cnt_m1) = read_ram_bits(row_addr, *bit_pos, 6, dram, vram) else {
            break;
        };
        *bit_pos += 6;
        let count = u8::try_from(cnt_m1).unwrap_or(0) + 1;

        match opcode {
            2 => {
                let discarded = count.min(*skip_rem);
                *skip_rem -= discarded;
                for _ in 0..(count - discarded) {
                    if out.len() >= max_cols {
                        *truncated = true;
                        return;
                    }
                    out.push(None);
                }
            }
            1 => {
                for _ in 0..count {
                    if *bit_pos + u32::from(bits) > row_bits {
                        return;
                    }
                    let Some(raw) = read_ram_bits(row_addr, *bit_pos, bits, dram, vram) else {
                        return;
                    };
                    *bit_pos += u32::from(bits);
                    if *skip_rem > 0 {
                        *skip_rem -= 1;
                    } else if out.len() >= max_cols {
                        *truncated = true;
                        return;
                    } else {
                        out.push(decode_source_sample(entry, raw));
                    }
                }
            }
            _ => {
                if *bit_pos + u32::from(bits) > row_bits {
                    return;
                }
                let Some(raw) = read_ram_bits(row_addr, *bit_pos, bits, dram, vram) else {
                    return;
                };
                *bit_pos += u32::from(bits);
                let decoded = decode_source_sample(entry, raw);
                let discarded = count.min(*skip_rem);
                *skip_rem -= discarded;
                for _ in 0..(count - discarded) {
                    if out.len() >= max_cols {
                        *truncated = true;
                        return;
                    }
                    out.push(decoded);
                }
            }
        }
    }
}

fn put_preview_pixel(
    rgb888: &mut [u8],
    opaque: &mut [u8],
    width: u16,
    x: u16,
    y: u16,
    rgb: [u8; 3],
) {
    let idx = usize::from(y) * usize::from(width) + usize::from(x);
    let base = idx * 3;
    if base + 3 <= rgb888.len() {
        rgb888[base] = rgb[0];
        rgb888[base + 1] = rgb[1];
        rgb888[base + 2] = rgb[2];
    }
    if let Some(byte) = opaque.get_mut(idx >> 3) {
        *byte |= 0x80u8 >> (idx & 7);
    }
}

fn decode_source_sample(entry: &TdoCelEntry, raw: u16) -> Option<[u8; 3]> {
    let bpp = entry.pre0 & PRE0_BPP_MASK;
    let linear = (entry.pre0 & PRE0_LINEAR) != 0;
    let (r5, g5, b5) = if linear {
        if bpp == BPP_16 {
            let lsb_sel = if entry.is_packed() {
                (entry.cel_ctl0 >> IPNLSB_SHIFT) & 0x3
            } else {
                (entry.pre1 >> 12) & 0x3
            };
            (
                (raw >> 10) & 0x1F,
                (raw >> 5) & 0x1F,
                (raw & 0x1E) | select_blue_lsb(raw, lsb_sel),
            )
        } else {
            let r3 = (raw >> 5) & 0x07;
            let g3 = (raw >> 2) & 0x07;
            let b2 = raw & 0x03;
            if (entry.pre0 & PRE0_REP8) != 0 {
                (
                    (r3 << 2) | (r3 >> 1),
                    (g3 << 2) | (g3 >> 1),
                    (b2 << 3) | (b2 << 1) | (b2 >> 1),
                )
            } else {
                (r3 << 2, g3 << 2, b2 << 3)
            }
        }
    } else {
        let idx = plut_index(bpp, entry.flags, raw);
        let plut_word = entry.plut[idx];
        let ipnlsb = (entry.cel_ctl0 >> IPNLSB_SHIFT) & 0x3;
        (
            (plut_word >> 10) & 0x1F,
            (plut_word >> 5) & 0x1F,
            (plut_word & 0x1E) | select_blue_lsb(plut_word, ipnlsb),
        )
    };

    if (r5 | g5 | b5) == 0 && (entry.flags & FLAG_BGND) == 0 {
        return None;
    }
    Some([
        expand_5_to_8(r5.to_le_bytes()[0]),
        expand_5_to_8(g5.to_le_bytes()[0]),
        expand_5_to_8(b5.to_le_bytes()[0]),
    ])
}

const fn resolve_ccb_ptr(after_field: u32, raw: u32, absolute: bool) -> u32 {
    let resolved = if absolute {
        raw
    } else {
        after_field.wrapping_add(raw)
    };
    resolved & CEL_ADDR_MASK
}

const fn bpp_bit_width(bpp: u32) -> Option<u8> {
    match bpp {
        BPP_0 | BPP_1 => Some(1),
        BPP_2 => Some(2),
        BPP_4 => Some(4),
        BPP_6 => Some(6),
        BPP_8 => Some(8),
        BPP_16 => Some(16),
        _ => None,
    }
}

const fn is_supported_format(pre0: u32) -> bool {
    let bpp = pre0 & PRE0_BPP_MASK;
    if (pre0 & PRE0_LINEAR) != 0 {
        bpp == BPP_8 || bpp == BPP_16
    } else {
        matches!(bpp, BPP_0 | BPP_1 | BPP_2 | BPP_4 | BPP_6 | BPP_8 | BPP_16)
    }
}

const fn select_blue_lsb(word: u16, sel: u32) -> u16 {
    match sel & 0x3 {
        0 => 0,
        1 => word & 1,
        2 => (word >> 4) & 1,
        _ => (word >> 5) & 1,
    }
}

fn plut_index(bpp: u32, flags: u32, raw: u16) -> usize {
    let pluta = flags & FLAG_PLUTA_MASK;
    let raw32 = u32::from(raw);
    let idx = match bpp {
        BPP_0 | BPP_1 => ((pluta & 0x0F) << 1) | (raw32 & 0x01),
        BPP_2 => ((pluta & 0x0E) << 1) | (raw32 & 0x03),
        BPP_4 => ((pluta & 0x08) << 1) | (raw32 & 0x0F),
        _ => raw32 & 0x1F,
    };
    usize::from(low_u8(idx & 0x1F))
}

const fn plut_word_count(bpp: u32) -> usize {
    match bpp {
        BPP_0 | BPP_1 | BPP_2 => 4,
        BPP_4 => 8,
        _ => 16,
    }
}

fn retained_row_width(pre0: u32, pre1: u32) -> u16 {
    let skipx = low_u8((pre0 >> 24) & 0x0F);
    let total = (low_u16(pre1) & 0x07FF) + 1;
    total.saturating_sub(u16::from(skipx))
}

fn total_source_rows(flags: u32, pre0: u32, pre1: u32) -> u16 {
    let vcnt_plus_one = (low_u16(pre0 >> 6) & 0x03FF) + 1;
    if (flags & FLAG_PACKED) == 0 && (pre1 & PRE1_LRFORM) != 0 {
        vcnt_plus_one.saturating_mul(2)
    } else {
        vcnt_plus_one
    }
}
