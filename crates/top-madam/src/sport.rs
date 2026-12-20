// SPDX-License-Identifier: MPL-2.0
//! MADAM SPORT / SVF VRAM serial-port transfer operations and SAM buffer layout
//! (`crates/top-madam/src/lib.rs` register map and note 14, ADR-0026).

use top_state::MemBlock;

use crate::{Madam, abort};

/// Memory block key for MADAM's separately stored SAM buffer (`MADA` path `[2, 0, 0, 0]`, key 1).
pub const SAM_KEY: u8 = 1;
/// Size of one VRAM page / SPORT serial transfer register in bytes (2 KiB).
pub const SAM_PAGE_BYTES: usize = 2048;
/// Number of 32-bit words in one VRAM page / SPORT serial transfer register.
pub const SAM_PAGE_WORDS: usize = SAM_PAGE_BYTES / 4;
/// Maximum number of 16-bit pixels captured per scanline in the VDL SAM row buffers.
pub const SAM_LINE_PIXELS: usize = 1024;
/// Byte length of one captured VDL scanline row buffer (`1024 * 2`).
pub const SAM_LINE_BYTES: usize = SAM_LINE_PIXELS * 2;
/// Byte offset of the 2 KiB SPORT serial register inside the SAM `MemBlock`.
pub const SAM_SPORT_OFFSET: usize = 0;
/// Byte offset of the latched current VDL scanline row inside the SAM `MemBlock`.
pub const SAM_VDL_CURR_OFFSET: usize = SAM_PAGE_BYTES;
/// Byte offset of the latched previous VDL scanline row inside the SAM `MemBlock`.
pub const SAM_VDL_PREV_OFFSET: usize = SAM_PAGE_BYTES + SAM_LINE_BYTES;
/// Total byte length of MADAM's SAM `MemBlock` (`2048 + 2048 + 2048 = 6144` bytes).
pub const SAM_MEM_LEN: usize = SAM_PAGE_BYTES + 2 * SAM_LINE_BYTES;

/// Number of 2 KiB pages in one 1 MiB VRAM set (9 page bits).
pub const VRAM_PAGE_COUNT: u16 = 512;

/// `PRIV` (`0x0024`) bit 4: SPORT address range fault.
pub const PRIV_SPORT_RANGE: u32 = 1 << 4;

/// Decoded SPORT / SVF function code (`bits [15:13]` of the `0x0320_0000` window).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum SportFunction {
    /// Function 0: Read loads SAM from VRAM page; Write copies SAM to VRAM page with mask.
    Transfer = 0,
    /// Function 1: Write latches the 32-bit flash-fill color register.
    SetColor = 1,
    /// Function 2: Write fills the selected VRAM page with the latched flash color and mask.
    FlashFill = 2,
    /// Function 3: Write performs a CAS-before-RAS reset of VRAM feature state.
    CbrReset = 3,
    /// Functions 4..=7: Outside the documented transfer functions.
    Undocumented = 4,
}

/// Decoded SPORT / SVF address fields from `0x0320_0000 + (function << 13) + (set << 11) + (page << 2)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SportRequest {
    /// Selected special VRAM function (`0..=3` documented, `4..=7` undocumented).
    pub function: SportFunction,
    /// VRAM set selector (`bits [12:11]`, 0 for retail 1 MiB VRAM).
    pub set: u8,
    /// 9-bit page index within the 1 MiB VRAM set (`0..512`, 2 KiB per page).
    pub page: u16,
}

impl SportRequest {
    /// Decodes a CPU address in the `0x0320_0000..=0x032F_FFFF` SPORT window.
    #[must_use]
    pub const fn decode(addr: u32) -> Self {
        let offset = addr & 0x000F_FFFF;
        let func = ((offset >> 13) & 0x7).to_le_bytes()[0];
        let function = match func {
            0 => SportFunction::Transfer,
            1 => SportFunction::SetColor,
            2 => SportFunction::FlashFill,
            3 => SportFunction::CbrReset,
            _ => SportFunction::Undocumented,
        };
        let set = ((offset >> 11) & 0x3).to_le_bytes()[0];
        let [lo, hi, ..] = ((offset >> 2) & 0x1FF).to_le_bytes();
        let page = u16::from_le_bytes([lo, hi]);
        Self {
            function,
            set,
            page,
        }
    }

    /// Physical byte offset of the targeted 2 KiB page within VRAM.
    #[must_use]
    #[allow(clippy::cast_lossless, reason = "const fn integer widening")]
    pub const fn vram_byte_offset(self) -> usize {
        ((self.set as usize) << 20) + (self.page as usize) * SAM_PAGE_BYTES
    }
}

/// Result of executing one SPORT read or write cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SportOutcome {
    /// Completed without VRAM page traffic (color latch, CBR reset, or undocumented function).
    Done,
    /// Loaded the 2 KiB VRAM page at `vram_offset` into the SPORT SAM register.
    LoadedSam { vram_offset: usize },
    /// Wrote the 2 KiB VRAM page at `vram_offset` (SAM copy or flash fill).
    WroteVram { vram_offset: usize },
    /// Aborted because VRAM serial clocks were active (`ABORT` bit 8).
    AbortedSerialClocks,
    /// Aborted because the target set/page lies outside fitted VRAM (`PRIV` bit 4 + `ABORT` bit 7).
    AbortedRange,
}

impl Madam {
    /// Passive view of the latched 32-bit SPORT flash-fill color.
    #[must_use]
    pub const fn peek_sport_flash_color(&self) -> u32 {
        self.state.sport_flash_color
    }

    /// Passive view of the last VRAM page index loaded into the SPORT SAM register.
    #[must_use]
    pub const fn peek_sport_sam_page(&self) -> u16 {
        self.state.sport_sam_page
    }

    /// Passive indicator of whether the SPORT SAM register holds a loaded VRAM page.
    #[must_use]
    pub const fn peek_sport_sam_valid(&self) -> bool {
        self.state.sport_sam_valid
    }

    /// Executes a CPU SPORT read cycle at `addr` (`0x0320_0000..=0x032F_FFFF`).
    ///
    /// Function 0 loads the selected 2 KiB VRAM page into the SAM serial register.
    /// Accessing SPORT while VRAM serial clocks run aborts with `ABORT` bit 8.
    ///
    /// # Panics
    /// Panics only if `sam` is shorter than [`SAM_MEM_LEN`], which is a core wiring invariant.
    #[must_use]
    pub fn sport_read(
        &mut self,
        addr: u32,
        serial_clocks_active: bool,
        vram: &MemBlock,
        sam: &mut MemBlock,
    ) -> SportOutcome {
        if serial_clocks_active {
            self.record_abort(abort::SPORT_SERIAL);
            return SportOutcome::AbortedSerialClocks;
        }
        let req = SportRequest::decode(addr);
        if req.function != SportFunction::Transfer {
            return SportOutcome::Done;
        }
        let vram_offset = req.vram_byte_offset();
        let Some(end) = vram_offset.checked_add(SAM_PAGE_BYTES) else {
            self.record_priv_fault(PRIV_SPORT_RANGE);
            self.record_abort(abort::ADDR_RANGE);
            return SportOutcome::AbortedRange;
        };
        if end > vram.len() {
            self.record_priv_fault(PRIV_SPORT_RANGE);
            self.record_abort(abort::ADDR_RANGE);
            return SportOutcome::AbortedRange;
        }
        assert!(sam.write(SAM_SPORT_OFFSET, &vram.bytes()[vram_offset..end]));
        self.state.sport_sam_page = req.page;
        self.state.sport_sam_valid = true;
        SportOutcome::LoadedSam { vram_offset }
    }

    /// Executes a CPU SPORT write cycle at `addr` (`0x0320_0000..=0x032F_FFFF`) with 32-bit `data`.
    ///
    /// - Function 0 copies the captured 2 KiB SAM register to the target VRAM page using `data` as a
    ///   32-bit write-enable mask (1 = replace, 0 = keep old VRAM bit).
    /// - Function 1 latches `data` as the 32-bit flash-fill color.
    /// - Function 2 fills the target VRAM page with the latched flash color under mask `data`.
    /// - Function 3 performs CAS-before-RAS reset of the VRAM feature state.
    ///
    /// # Panics
    /// Panics only if `sam` is shorter than [`SAM_MEM_LEN`], which is a core wiring invariant.
    #[must_use]
    pub fn sport_write(
        &mut self,
        addr: u32,
        data: u32,
        serial_clocks_active: bool,
        vram: &mut MemBlock,
        sam: &MemBlock,
    ) -> SportOutcome {
        if serial_clocks_active {
            self.record_abort(abort::SPORT_SERIAL);
            return SportOutcome::AbortedSerialClocks;
        }
        let req = SportRequest::decode(addr);
        match req.function {
            SportFunction::SetColor => {
                self.state.sport_flash_color = data;
                SportOutcome::Done
            }
            SportFunction::CbrReset => {
                self.state.sport_flash_color = 0;
                self.state.sport_sam_valid = false;
                SportOutcome::Done
            }
            SportFunction::Transfer => self.sport_masked_page_write(req, data, None, vram, sam),
            SportFunction::FlashFill => {
                let color = self.state.sport_flash_color;
                self.sport_masked_page_write(req, data, Some(color), vram, sam)
            }
            SportFunction::Undocumented => SportOutcome::Done,
        }
    }

    fn sport_masked_page_write(
        &mut self,
        req: SportRequest,
        mask: u32,
        fill_color: Option<u32>,
        vram: &mut MemBlock,
        sam: &MemBlock,
    ) -> SportOutcome {
        let vram_offset = req.vram_byte_offset();
        let Some(end) = vram_offset.checked_add(SAM_PAGE_BYTES) else {
            self.record_priv_fault(PRIV_SPORT_RANGE);
            self.record_abort(abort::ADDR_RANGE);
            return SportOutcome::AbortedRange;
        };
        if end > vram.len() {
            self.record_priv_fault(PRIV_SPORT_RANGE);
            self.record_abort(abort::ADDR_RANGE);
            return SportOutcome::AbortedRange;
        }
        let mut page_buf = [0u8; SAM_PAGE_BYTES];
        let vram_bytes = vram.bytes();
        let sam_bytes = sam.bytes();
        for word_idx in 0..SAM_PAGE_WORDS {
            let off = word_idx * 4;
            let old_word = read_be_word(vram_bytes, vram_offset + off);
            let src_word =
                fill_color.unwrap_or_else(|| read_be_word(sam_bytes, SAM_SPORT_OFFSET + off));
            let merged = (old_word & !mask) | (src_word & mask);
            page_buf[off..off + 4].copy_from_slice(&merged.to_be_bytes());
        }
        assert!(vram.write(vram_offset, &page_buf));
        SportOutcome::WroteVram { vram_offset }
    }
}

fn read_be_word(bytes: &[u8], offset: usize) -> u32 {
    let chunk: [u8; 4] = bytes[offset..offset + 4]
        .try_into()
        .expect("aligned 4-byte slice within RAM or SAM block");
    u32::from_be_bytes(chunk)
}
