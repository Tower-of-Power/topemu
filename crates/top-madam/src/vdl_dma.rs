// SPDX-License-Identifier: MPL-2.0
//! MADAM VDL DMA fetcher, persistence countdown, framebuffer row-pair pointer
//! stepping, and SAM row capture feeding CLIO VDLP
//! (`crates/top-madam/src/lib.rs` VDL table and note 15, ADR-0026).

use top_state::MemBlock;

use crate::regs::mctl;
use crate::sport::{SAM_LINE_BYTES, SAM_LINE_PIXELS, SAM_VDL_CURR_OFFSET, SAM_VDL_PREV_OFFSET};
use crate::state::{
    DMA_VDL_CTRL_INDEX, DMA_VDL_CURR_INDEX, DMA_VDL_PREV_INDEX, VDL_ADDR_MASK, VDL_NEXT_ADDR_MASK,
    VDL_PERSISTENCE_MASK,
};
use crate::{Madam, RamLayout};

/// Maximum words in a single VDL entry: 4 mandatory header words plus up to
/// 63 command words (6-bit command count in header word 0 bits `[14:9]`).
pub const MAX_VDL_ENTRY_WORDS: usize = 67;

const VDL_HIGH_VERTICAL: u32 = 1 << 19;
const VDL_RELATIVE_LINK: u32 = 1 << 18;
const VDL_ADVANCE_PREVIOUS: u32 = 1 << 17;
const VDL_LOAD_CURRENT: u32 = 1 << 16;
const VDL_LOAD_PREVIOUS: u32 = 1 << 15;

/// Metadata for one VDL entry fetched from RAM by MADAM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VdlFetchRecord {
    /// Physical byte address of the fetched VDL entry.
    pub addr: u32,
    /// Number of 32-bit words read (4 header words + command words).
    pub word_count: usize,
}

/// Metadata for one current/previous scanline SAM row capture from VRAM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VdlRowCapture {
    /// Physical halfword-aligned byte address read for the current row.
    pub curr_addr: u32,
    /// Physical halfword-aligned byte address read for the previous row.
    pub prev_addr: u32,
    /// Number of 16-bit pixels captured per row (`0..=1024`).
    pub pixels: u16,
}

/// Passive, side-effect-free snapshot of MADAM's live VDL DMA sequencer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VdlDmaSnapshot {
    pub dma_ctrl: u32,
    pub curr_addr: u32,
    pub prev_addr: u32,
    pub next_addr: u32,
    pub lines_rem: u16,
    pub hold: bool,
    pub active: bool,
    pub row_pixels: u16,
}

impl Madam {
    /// Returns whether MADAM's CLUT/VDL DMA gate (`MCTL` bit 13) is enabled.
    #[must_use]
    pub const fn clut_dma_enabled(&self) -> bool {
        (self.state.mctl & mctl::CLUT_DMA) != 0
    }

    /// Returns whether MADAM's video transfer gate (`MCTL` bit 14, `VSCTXEN`) is enabled.
    #[must_use]
    pub const fn video_dma_enabled(&self) -> bool {
        (self.state.mctl & mctl::VIDEO_DMA) != 0
    }

    /// Side-effect-free snapshot of MADAM's VDL DMA pointers and persistence state.
    #[must_use]
    pub const fn peek_vdl_state(&self) -> VdlDmaSnapshot {
        let s = &self.state;
        VdlDmaSnapshot {
            dma_ctrl: s.vdl_dma_ctrl,
            curr_addr: s.vdl_curr_addr,
            prev_addr: s.vdl_prev_addr,
            next_addr: s.vdl_next_addr,
            lines_rem: s.vdl_lines_rem,
            hold: s.vdl_hold,
            active: s.vdl_active,
            row_pixels: s.vdl_row_pixels,
        }
    }

    /// Clears the active per-field VDL chain at the end of a field so the next
    /// field begins cleanly at its forced VDL transfer.
    pub fn on_field_end(&mut self) {
        self.state.vdl_active = false;
        self.state.vdl_hold = false;
        self.state.vdl_lines_rem = 0;
        self.state.vdl_row_pixels = 0;
    }

    /// Fetches a VDL entry into `out` when a forced field-start transfer or a
    /// persistence expiration is due and `MCTL` CLUT DMA (`bit 13`) is enabled.
    ///
    /// Returns `Some(record)` with `out[..record.word_count]` populated when an
    /// entry was fetched, or `None` if the current VDL persists or DMA is gated.
    pub fn fetch_vdl_entry(
        &mut self,
        forced: bool,
        vram: &[u8],
        out: &mut [u32; MAX_VDL_ENTRY_WORDS],
    ) -> Option<VdlFetchRecord> {
        if !self.clut_dma_enabled() {
            if forced {
                self.state.vdl_active = false;
                self.state.vdl_hold = false;
                self.state.vdl_lines_rem = 0;
            }
            return None;
        }
        let target = if forced {
            self.vdl_head() & VDL_NEXT_ADDR_MASK
        } else if self.state.vdl_active && !self.state.vdl_hold && self.state.vdl_lines_rem == 0 {
            self.state.vdl_next_addr & VDL_NEXT_ADDR_MASK
        } else {
            return None;
        };
        if target == 0 {
            if forced {
                self.state.vdl_active = false;
                self.state.vdl_hold = false;
                self.state.vdl_lines_rem = 0;
            }
            return None;
        }

        let Some(entry) = vdl_entry_bytes(self.ram_layout(), target, vram) else {
            if forced {
                self.state.vdl_active = false;
                self.state.vdl_hold = false;
                self.state.vdl_lines_rem = 0;
            }
            return None;
        };
        for (word, bytes) in out.iter_mut().zip(entry.chunks_exact(4)) {
            *word = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        }
        let word0 = out[0];
        let total = entry.len() / 4;

        self.state.vdl_dma_ctrl = word0;
        self.state.dma_stack[DMA_VDL_CTRL_INDEX] = word0;
        if (word0 & VDL_LOAD_CURRENT) != 0 {
            self.state.vdl_curr_addr = out[1] & VDL_ADDR_MASK;
        }
        if (word0 & VDL_LOAD_PREVIOUS) != 0 {
            self.state.vdl_prev_addr = out[2] & VDL_ADDR_MASK;
        }
        self.state.dma_stack[DMA_VDL_PREV_INDEX] = self.state.vdl_prev_addr;
        self.state.dma_stack[DMA_VDL_CURR_INDEX] = self.state.vdl_curr_addr;

        self.state.vdl_next_addr = if (word0 & VDL_RELATIVE_LINK) != 0 {
            target.wrapping_add(16).wrapping_add(out[3]) & VDL_NEXT_ADDR_MASK
        } else {
            out[3] & VDL_NEXT_ADDR_MASK
        };

        let [lo, hi, ..] = word0.to_le_bytes();
        let persistence = u16::from_le_bytes([lo, hi]) & VDL_PERSISTENCE_MASK;
        if persistence == 0 {
            self.state.vdl_hold = true;
            self.state.vdl_lines_rem = 0;
        } else {
            self.state.vdl_hold = false;
            self.state.vdl_lines_rem = persistence;
        }
        self.state.vdl_active = true;

        Some(VdlFetchRecord {
            addr: target,
            word_count: total,
        })
    }

    /// Captures the current and previous scanline rows from VRAM into the SAM
    /// `MemBlock` (`SAM_VDL_CURR_OFFSET` and `SAM_VDL_PREV_OFFSET`), then steps
    /// MADAM's current and previous framebuffer addresses for the next scanline.
    ///
    /// # Panics
    /// Panics only if `sam` is shorter than [`crate::SAM_MEM_LEN`], which is a core wiring invariant.
    pub fn capture_vdl_rows(
        &mut self,
        width: u16,
        vram: &MemBlock,
        sam: &mut MemBlock,
    ) -> VdlRowCapture {
        let max_pixels = u16::try_from(SAM_LINE_PIXELS).unwrap_or(u16::MAX);
        let pixels = width.min(max_pixels);
        let curr_addr = self.state.vdl_curr_addr;
        let prev_addr = self.state.vdl_prev_addr;

        let mut row_buf = [0u8; SAM_LINE_BYTES];
        let byte_len = usize::from(pixels) * 2;
        let layout = self.ram_layout();
        capture_vram_row(
            layout,
            curr_addr,
            pixels,
            vram.bytes(),
            &mut row_buf[..byte_len],
        );
        assert!(sam.write(SAM_VDL_CURR_OFFSET, &row_buf[..byte_len]));

        capture_vram_row(
            layout,
            prev_addr,
            pixels,
            vram.bytes(),
            &mut row_buf[..byte_len],
        );
        assert!(sam.write(SAM_VDL_PREV_OFFSET, &row_buf[..byte_len]));

        self.state.vdl_row_pixels = pixels;

        // Reserved modulo encodings 5..=7 fall back to 320 words provisionally (U-1040).
        let modulo = modulo_words(self.state.vdl_dma_ctrl).unwrap_or(320);
        let high_vertical = (self.state.vdl_dma_ctrl & VDL_HIGH_VERTICAL) != 0;
        let advance_previous = (self.state.vdl_dma_ctrl & VDL_ADVANCE_PREVIOUS) != 0;
        let next_curr = step_row_addr(curr_addr, modulo, high_vertical);
        let next_prev = if advance_previous {
            step_row_addr(prev_addr, modulo, high_vertical)
        } else {
            curr_addr
        };
        self.state.vdl_curr_addr = next_curr;
        self.state.vdl_prev_addr = next_prev;
        self.state.dma_stack[DMA_VDL_PREV_INDEX] = next_prev;
        self.state.dma_stack[DMA_VDL_CURR_INDEX] = next_curr;

        VdlRowCapture {
            curr_addr,
            prev_addr,
            pixels,
        }
    }

    /// Consumes one scanline of persistence for the active VDL entry.
    pub fn consume_vdl_line(&mut self) {
        if self.state.vdl_active && !self.state.vdl_hold && self.state.vdl_lines_rem > 0 {
            self.state.vdl_lines_rem -= 1;
        }
    }
}

/// Reads a single 16-bit big-endian pixel from a captured SAM VDL row buffer.
#[must_use]
pub fn read_sam_row_pixel(sam_bytes: &[u8], row_offset: usize, col: u16) -> u16 {
    let idx = row_offset + usize::from(col) * 2;
    if idx + 2 <= sam_bytes.len() {
        u16::from_be_bytes([sam_bytes[idx], sam_bytes[idx + 1]])
    } else {
        0
    }
}

const fn modulo_words(dma_ctrl: u32) -> Option<u16> {
    match (dma_ctrl >> 23) & 7 {
        0 => Some(320),
        1 => Some(384),
        2 => Some(512),
        3 => Some(640),
        4 => Some(1024),
        _ => None,
    }
}

#[allow(clippy::cast_lossless, reason = "const fn integer widening")]
const fn step_row_addr(addr: u32, modulo: u16, high_vertical: bool) -> u32 {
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

fn capture_vram_row(layout: RamLayout, line_addr: u32, pixels: u16, vram: &[u8], dst: &mut [u8]) {
    let base = line_addr & VDL_ADDR_MASK;
    for col in 0..usize::from(pixels) {
        let phys = base.wrapping_add(u32::try_from(col * 4).unwrap_or(u32::MAX));
        let dst_off = col * 2;
        if let Some(vram_off) = layout.vram_offset(phys) {
            if vram_off + 2 <= vram.len() {
                dst[dst_off] = vram[vram_off];
                dst[dst_off + 1] = vram[vram_off + 1];
                continue;
            }
        }
        dst[dst_off] = 0;
        dst[dst_off + 1] = 0;
    }
}

fn vdl_entry_bytes(layout: RamLayout, addr: u32, vram: &[u8]) -> Option<&[u8]> {
    let offset = layout.vram_offset(addr)?;
    let hdr = vram.get(offset..offset + 4)?;
    let ctrl = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
    let words = 4 + ((ctrl >> 9) & 0x3F);
    let last = layout.vram_offset(addr + words * 4 - 1)?;
    vram.get(offset..=last)
}
