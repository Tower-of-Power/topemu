// SPDX-License-Identifier: MPL-2.0
//! Passive 3DO VRAM page map, display/work framebuffer RGB888 previews, and
//! SPORT / SVF operation log (`crates/top-madam/src/lib.rs` notes 1 and 14).

use alloc::{collections::VecDeque, vec, vec::Vec};

use top_core::{
    System, Time,
    tdo::{Tdo, prelude::*},
};
use top_host_api::{
    TDO_VRAM_PAGE_BYTES, TDO_VRAM_PAGE_COUNT, TdoCelEntry, TdoFramebufferView, TdoRgbImage,
    TdoSportFunction, TdoSportOp, TdoSportSamStatus, TdoVdlDebug, TdoVdlLine, TdoVramDebug,
    TdoVramPageInfo, tdo_vram_role,
};

use super::ram::{
    CEL_ADDR_MASK, VRAM_BASE, VRAM_END, decode_regctl0_width, expand_5_to_8, low_u8, low_u16,
    read_ram_halfword, rgb555_to_rgb888,
};
use super::vdl::vdl_modulo_words;

const MAX_SPORT_LOG: usize = 256;
const MAX_FB_WIDTH: u16 = 640;
const MAX_FB_HEIGHT: u16 = 512;
const VDL_HIGH_VERTICAL: u32 = 1 << 19;
const DISP_REPLICATE: u32 = 1 << 11;

/// Bounded passive log of SPORT / SVF operations observed on `ARM_MASTER_ID`
/// and `MADAM_SPORT_MASTER_ID`.
#[derive(Clone, Debug)]
pub(super) struct SportCapture {
    pub(super) ops: VecDeque<TdoSportOp>,
    pub(super) dropped: u64,
    next_seq: u64,
    last_sam_page: Option<u16>,
    flash_color: u32,
}

impl SportCapture {
    pub(super) fn from_system(system: &System<Tdo>) -> Self {
        let madam = system.tdo_madam();
        Self {
            ops: VecDeque::new(),
            dropped: 0,
            next_seq: 0,
            last_sam_page: madam
                .peek_sport_sam_valid()
                .then_some(madam.peek_sport_sam_page()),
            flash_color: system.tdo_peek_sport_flash_color(),
        }
    }

    pub(super) fn clear_log(&mut self) {
        self.ops.clear();
        self.dropped = 0;
    }

    pub(super) fn on_arm_sport(
        &mut self,
        at: u64,
        is_write: bool,
        addr: u32,
        data: u32,
        aborted: bool,
    ) {
        let offset = addr & 0x000F_FFFF;
        let func_bits = low_u8((offset >> 13) & 0x7);
        let vram_set = low_u8((offset >> 11) & 0x3);
        let page = low_u16(offset >> 2) & 0x01FF;

        let (function, source_page, dest_page, mask) = match (func_bits, is_write) {
            (0, false) => {
                if !aborted {
                    self.last_sam_page = Some(page);
                }
                (TdoSportFunction::LoadSam, Some(page), None, u32::MAX)
            }
            (0, true) => (TdoSportFunction::Copy, self.last_sam_page, Some(page), data),
            (1, true) => {
                if !aborted {
                    self.flash_color = data;
                }
                (TdoSportFunction::SetColor, None, None, 0)
            }
            (2, true) => (TdoSportFunction::FlashFill, None, Some(page), data),
            (3, true) => {
                if !aborted {
                    self.flash_color = 0;
                    self.last_sam_page = None;
                }
                (TdoSportFunction::CbrReset, None, None, 0)
            }
            _ => (TdoSportFunction::Undocumented, None, None, 0),
        };

        self.push_op(TdoSportOp {
            seq: self.next_seq,
            at: Time::tdo(at),
            function,
            source_page,
            dest_page,
            vram_set,
            mask,
            flash_color: self.flash_color,
            aborted,
            vram_committed: false,
        });
    }

    pub(super) fn on_sport_bus(&mut self, at: u64, is_write: bool, vram_addr: u32) {
        let page = vram_addr_to_page(vram_addr);
        if let Some(last) = self.ops.back_mut()
            && last.at.edge == at
            && !last.vram_committed
        {
            last.vram_committed = true;
            return;
        }
        let (function, source_page, dest_page) = if is_write {
            (TdoSportFunction::Copy, self.last_sam_page, page)
        } else {
            self.last_sam_page = page;
            (TdoSportFunction::LoadSam, page, None)
        };
        self.push_op(TdoSportOp {
            seq: self.next_seq,
            at: Time::tdo(at),
            function,
            source_page,
            dest_page,
            vram_set: 0,
            mask: u32::MAX,
            flash_color: self.flash_color,
            aborted: false,
            vram_committed: true,
        });
    }

    fn push_op(&mut self, op: TdoSportOp) {
        self.next_seq = self.next_seq.saturating_add(1);
        if self.ops.len() >= MAX_SPORT_LOG {
            self.ops.pop_front();
            self.dropped = self.dropped.saturating_add(1);
        }
        self.ops.push_back(op);
    }
}

/// Builds the complete passive VRAM page map, display/work buffer previews,
/// and SPORT status/log view.
pub(super) fn build_vram_view(
    system: &System<Tdo>,
    vdl: &TdoVdlDebug,
    cels: &[TdoCelEntry],
    sport: &SportCapture,
) -> TdoVramDebug {
    let dram = system.tdo_dram();
    let vram = system.tdo_vram();
    let madam = system.tdo_madam();
    let sport_sam_bytes = system.tdo_peek_sport_sam();

    let display_buffer = build_display_buffer(system, vdl, vram);
    let work_buffer = build_work_buffer(system, dram, vram);
    let sport_sam = TdoSportSamStatus {
        valid: madam.peek_sport_sam_valid(),
        page: madam.peek_sport_sam_page(),
        flash_color: system.tdo_peek_sport_flash_color(),
        non_zero_words: count_non_zero_words(sport_sam_bytes),
    };
    let sport_log: Vec<TdoSportOp> = sport.ops.iter().copied().collect();
    let pages = build_vram_page_map(
        vram,
        &display_buffer,
        &work_buffer,
        vdl,
        cels,
        sport_sam,
        &sport_log,
    );

    TdoVramDebug {
        pages,
        display_buffer,
        work_buffer,
        sport_sam,
        sport_log,
        dropped_sport_ops: sport.dropped,
    }
}

fn build_display_buffer(
    system: &System<Tdo>,
    vdl: &TdoVdlDebug,
    vram: &[u8],
) -> TdoFramebufferView {
    let live = system.tdo_peek_vdl_state();
    let is_pal = system.tdo_clio().line_dots() == 944;
    let default_height = if is_pal { 288u16 } else { 240u16 };

    if !vdl.lines.is_empty() {
        let first_bitmap = vdl.lines.iter().find(|line| line.bitmap_dma);
        let lead_line = first_bitmap.unwrap_or(&vdl.lines[0]);
        let width = lead_line.source_width.clamp(1, MAX_FB_WIDTH);
        let height = u16::try_from(vdl.lines.len())
            .unwrap_or(default_height)
            .clamp(1, MAX_FB_HEIGHT);
        let high_vertical = (lead_line.dma_ctrl & VDL_HIGH_VERTICAL) != 0;
        let preview = decode_vdl_display_preview(width, height, &vdl.lines, vram);
        return TdoFramebufferView {
            base_addr: lead_line.source_addr,
            read_base_addr: lead_line.prev_source_addr,
            width,
            height,
            stride_words: lead_line.modulo_words,
            read_stride_words: lead_line.modulo_words,
            clip_x: width.saturating_sub(1),
            clip_y: height.saturating_sub(1),
            lrform: !high_vertical,
            high_vertical,
            uses_vdl_clut: true,
            preview,
        };
    }

    let base_addr = if live.curr_addr != 0 {
        live.curr_addr
    } else {
        VRAM_BASE
    };
    let stride_words = vdl_modulo_words(live.dma_ctrl);
    let width = stride_words.clamp(1, 384);
    let height = default_height;
    let high_vertical = (live.dma_ctrl & VDL_HIGH_VERTICAL) != 0;
    let preview = decode_raw_lrform_preview(base_addr, stride_words, width, height, &[], vram);
    TdoFramebufferView {
        base_addr,
        read_base_addr: live.prev_addr,
        width,
        height,
        stride_words,
        read_stride_words: stride_words,
        clip_x: width.saturating_sub(1),
        clip_y: height.saturating_sub(1),
        lrform: !high_vertical,
        high_vertical,
        uses_vdl_clut: false,
        preview,
    }
}

fn build_work_buffer(system: &System<Tdo>, dram: &[u8], vram: &[u8]) -> TdoFramebufferView {
    let snap = system.tdo_peek_cel_state();
    let base_addr = snap.regctl[3] & CEL_ADDR_MASK;
    let read_base_addr = snap.regctl[2] & CEL_ADDR_MASK;
    let write_stride = decode_regctl0_width(low_u8(snap.regctl[0] >> 8));
    let read_stride = decode_regctl0_width(low_u8(snap.regctl[0]));
    let clip_x = low_u16(snap.regctl[1]) & 0x07FF;
    let clip_y = low_u16(snap.regctl[1] >> 16) & 0x07FF;

    let effective_stride = if write_stride != 0 { write_stride } else { 320 };
    let width = if clip_x != 0 {
        clip_x.saturating_add(1).min(effective_stride)
    } else {
        effective_stride
    }
    .clamp(1, MAX_FB_WIDTH);
    let height = if clip_y != 0 {
        clip_y.saturating_add(1)
    } else {
        240
    }
    .clamp(1, MAX_FB_HEIGHT);

    let effective_base = if base_addr != 0 { base_addr } else { VRAM_BASE };
    let preview =
        decode_raw_lrform_preview(effective_base, effective_stride, width, height, dram, vram);

    TdoFramebufferView {
        base_addr,
        read_base_addr,
        width,
        height,
        stride_words: write_stride,
        read_stride_words: read_stride,
        clip_x,
        clip_y,
        lrform: true,
        high_vertical: false,
        uses_vdl_clut: false,
        preview,
    }
}

fn decode_vdl_display_preview(
    width: u16,
    height: u16,
    lines: &[TdoVdlLine],
    vram: &[u8],
) -> TdoRgbImage {
    let mut rgb888 = vec![0u8; usize::from(width) * usize::from(height) * 3];
    for (row_idx, line) in lines.iter().take(usize::from(height)).enumerate() {
        let row_base = row_idx * usize::from(width) * 3;
        if line.null_output {
            continue;
        }
        if !line.bitmap_dma {
            for col in 0..usize::from(width) {
                let off = row_base + col * 3;
                rgb888[off] = line.background[0];
                rgb888[off + 1] = line.background[1];
                rgb888[off + 2] = line.background[2];
            }
            continue;
        }
        let line_cols = usize::from(line.source_width.min(width));
        for col in 0..line_cols {
            let phys = line
                .source_addr
                .wrapping_add(u32::try_from(col * 4).unwrap_or(u32::MAX));
            let word = read_vram_halfword(phys, vram);
            let rgb = resolve_vdl_pixel(line, word);
            let off = row_base + col * 3;
            rgb888[off] = rgb[0];
            rgb888[off + 1] = rgb[1];
            rgb888[off + 2] = rgb[2];
        }
    }
    TdoRgbImage {
        width,
        height,
        rgb888,
    }
}

fn resolve_vdl_pixel(line: &TdoVdlLine, word: u16) -> [u8; 3] {
    let window = line.bypass_enable && (word & 0x8000) != 0;
    let path = if window {
        line.display_ctrl >> 13
    } else {
        line.display_ctrl >> 2
    };
    let blue_lsb = match (path >> 2) & 3 {
        1 => u8::from((word & (1 << 5)) != 0),
        2 => u8::from((word & 1) != 0),
        _ => 0,
    };
    let r = ((word >> 10) & 31).to_le_bytes()[0];
    let g = ((word >> 5) & 31).to_le_bytes()[0];
    let b = ((word & 0x1E).to_le_bytes()[0]) | blue_lsb;

    if (r | g | b) == 0 {
        return line.background;
    }
    if window {
        let replicate = (line.display_ctrl & DISP_REPLICATE) != 0;
        return if replicate {
            [expand_5_to_8(r), expand_5_to_8(g), expand_5_to_8(b)]
        } else {
            [r << 3, g << 3, b << 3]
        };
    }
    [
        line.clut[usize::from(r)][0],
        line.clut[usize::from(g)][1],
        line.clut[usize::from(b)][2],
    ]
}

fn decode_raw_lrform_preview(
    base_addr: u32,
    stride_words: u16,
    width: u16,
    height: u16,
    dram: &[u8],
    vram: &[u8],
) -> TdoRgbImage {
    let mut rgb888 = vec![0u8; usize::from(width) * usize::from(height) * 3];
    let stride = u32::from(stride_words.max(1));
    for y in 0..height {
        let pair_row = u32::from(y >> 1);
        let half_off = u32::from((y & 1) << 1);
        let row_base = usize::from(y) * usize::from(width) * 3;
        for x in 0..width {
            let word_off = u32::from(x)
                .saturating_add(stride.saturating_mul(pair_row))
                .saturating_mul(4);
            let phys = base_addr.saturating_add(word_off).saturating_add(half_off);
            let word = read_ram_halfword(phys, dram, vram).unwrap_or(0);
            let rgb = rgb555_to_rgb888(word);
            let off = row_base + usize::from(x) * 3;
            rgb888[off] = rgb[0];
            rgb888[off + 1] = rgb[1];
            rgb888[off + 2] = rgb[2];
        }
    }
    TdoRgbImage {
        width,
        height,
        rgb888,
    }
}

fn build_vram_page_map(
    vram: &[u8],
    display: &TdoFramebufferView,
    work: &TdoFramebufferView,
    vdl: &TdoVdlDebug,
    cels: &[TdoCelEntry],
    sport_sam: TdoSportSamStatus,
    sport_log: &[TdoSportOp],
) -> Vec<TdoVramPageInfo> {
    let mut pages = Vec::with_capacity(TDO_VRAM_PAGE_COUNT);
    for page in 0..TDO_VRAM_PAGE_COUNT {
        let start = page * TDO_VRAM_PAGE_BYTES;
        let end = (start + TDO_VRAM_PAGE_BYTES).min(vram.len());
        let non_zero_words = if start < end {
            count_non_zero_words(&vram[start..end])
        } else {
            0
        };
        let page_u16 = u16::try_from(page).unwrap_or(0);
        pages.push(TdoVramPageInfo {
            page: page_u16,
            phys_addr: VRAM_BASE
                + u32::from(page_u16) * u32::try_from(TDO_VRAM_PAGE_BYTES).unwrap_or(2048),
            non_zero_words,
            roles: 0,
        });
    }

    mark_fb_pages(&mut pages, display, tdo_vram_role::DISPLAY_BUFFER);
    mark_fb_pages(&mut pages, work, tdo_vram_role::WORK_BUFFER);
    if work.read_base_addr >= VRAM_BASE && work.read_base_addr < VRAM_END {
        let read_bytes = fb_byte_span(work.read_stride_words.max(work.width), work.height);
        mark_vram_range(
            &mut pages,
            work.read_base_addr,
            read_bytes,
            tdo_vram_role::READ_BUFFER,
        );
    }
    if vdl.vdl_head >= VRAM_BASE && vdl.vdl_head < VRAM_END {
        mark_vram_range(&mut pages, vdl.vdl_head, 16, tdo_vram_role::VDL_LIST);
    }
    for line in &vdl.lines {
        let entry_bytes = u32::from(4 + line.command_count) * 4;
        mark_vram_range(
            &mut pages,
            line.entry_addr,
            entry_bytes,
            tdo_vram_role::VDL_LIST,
        );
        if line.bitmap_dma {
            let line_bytes = u32::from(line.source_width) * 4;
            mark_vram_range(
                &mut pages,
                line.source_addr,
                line_bytes,
                tdo_vram_role::DISPLAY_BUFFER,
            );
        }
    }
    for cel in cels {
        mark_vram_range(&mut pages, cel.address, 24, tdo_vram_role::CEL_DATA);
        mark_vram_range(&mut pages, cel.source_ptr, 4, tdo_vram_role::CEL_DATA);
        mark_vram_range(&mut pages, cel.plut_ptr, 64, tdo_vram_role::CEL_DATA);
    }
    if sport_sam.valid
        && let Some(slot) = pages.get_mut(usize::from(sport_sam.page))
    {
        slot.roles |= tdo_vram_role::SPORT_SRC;
    }
    for op in sport_log {
        if let Some(src) = op.source_page
            && let Some(slot) = pages.get_mut(usize::from(src))
        {
            slot.roles |= tdo_vram_role::SPORT_SRC;
        }
        if let Some(dst) = op.dest_page
            && let Some(slot) = pages.get_mut(usize::from(dst))
        {
            slot.roles |= tdo_vram_role::SPORT_DST;
        }
    }
    pages
}

fn fb_byte_span(stride_words: u16, height: u16) -> u32 {
    let pairs = u32::from(height.div_ceil(2));
    u32::from(stride_words.max(1))
        .saturating_mul(pairs)
        .saturating_mul(4)
}

fn mark_fb_pages(pages: &mut [TdoVramPageInfo], fb: &TdoFramebufferView, role: u8) {
    if fb.base_addr < VRAM_BASE || fb.base_addr >= VRAM_END {
        return;
    }
    let bytes = fb_byte_span(fb.stride_words.max(fb.width), fb.height);
    mark_vram_range(pages, fb.base_addr, bytes, role);
}

fn mark_vram_range(pages: &mut [TdoVramPageInfo], start: u32, len: u32, role: u8) {
    if len == 0 || !(VRAM_BASE..VRAM_END).contains(&start) {
        return;
    }
    let rel_start = start - VRAM_BASE;
    let rel_end = rel_start.saturating_add(len).min(VRAM_END - VRAM_BASE);
    let page_bytes = u32::try_from(TDO_VRAM_PAGE_BYTES).unwrap_or(2048);
    let Ok(first_page) = usize::try_from(rel_start / page_bytes) else {
        return;
    };
    let Ok(last_page) = usize::try_from(rel_end.saturating_sub(1) / page_bytes) else {
        return;
    };
    for slot in pages
        .iter_mut()
        .skip(first_page)
        .take(last_page.saturating_sub(first_page) + 1)
    {
        slot.roles |= role;
    }
}

fn vram_addr_to_page(addr: u32) -> Option<u16> {
    if !(VRAM_BASE..VRAM_END).contains(&addr) {
        return None;
    }
    let page_bytes = u32::try_from(TDO_VRAM_PAGE_BYTES).unwrap_or(2048);
    u16::try_from((addr - VRAM_BASE) / page_bytes).ok()
}

fn read_vram_halfword(addr: u32, vram: &[u8]) -> u16 {
    if !(VRAM_BASE..VRAM_END).contains(&addr) {
        return 0;
    }
    let Ok(off) = usize::try_from((addr - VRAM_BASE) & 0x000F_FFFE) else {
        return 0;
    };
    vram.get(off..off + 2)
        .map_or(0, |b| u16::from_be_bytes([b[0], b[1]]))
}

fn count_non_zero_words(bytes: &[u8]) -> u16 {
    let mut count = 0u16;
    for chunk in bytes.chunks_exact(4) {
        if chunk != [0, 0, 0, 0] {
            count = count.saturating_add(1);
        }
    }
    count
}
