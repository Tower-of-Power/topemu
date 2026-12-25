// SPDX-License-Identifier: MPL-2.0
//! Passive 3DO CEL, framebuffer/VRAM, SPORT, and VDL inspection data (`T-3DO-DBG2a`).

use alloc::vec::Vec;

use crate::Time;

/// Number of 2 KiB pages in retail 1 MiB 3DO VRAM (`0x0020_0000..=0x002F_FFFF`).
pub const TDO_VRAM_PAGE_COUNT: usize = 512;
/// Byte size of one 3DO VRAM / SPORT SAM page (2 KiB).
pub const TDO_VRAM_PAGE_BYTES: usize = 2048;
/// Sentinel stored in [`TdoCelHitMap::owners`] when no CEL wrote a pixel.
pub const TDO_NO_CEL_OWNER: u32 = u32::MAX;

/// Bitmask constants for [`TdoVramPageInfo::roles`].
pub mod tdo_vram_role {
    /// Page overlaps the display framebuffer read by VDL.
    pub const DISPLAY_BUFFER: u8 = 1 << 0;
    /// Page overlaps the CEL write surface (`REGCTL3` / `FBD`).
    pub const WORK_BUFFER: u8 = 1 << 1;
    /// Page overlaps the CEL read surface (`REGCTL2`).
    pub const READ_BUFFER: u8 = 1 << 2;
    /// Page contains one or more active VDL list entries.
    pub const VDL_LIST: u8 = 1 << 3;
    /// Page is the active or recently logged SPORT SAM source page.
    pub const SPORT_SRC: u8 = 1 << 4;
    /// Page was targeted by a recent SPORT copy or flash-fill write.
    pub const SPORT_DST: u8 = 1 << 5;
    /// Page holds CCB headers, CEL source pixels, or a PLUT table.
    pub const CEL_DATA: u8 = 1 << 6;
}

/// Decoded row-major RGB888 image buffer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TdoRgbImage {
    pub width: u16,
    pub height: u16,
    /// Tightly packed row-major RGB888 bytes (`width * height * 3`).
    pub rgb888: Vec<u8>,
}

impl TdoRgbImage {
    /// Returns the RGB888 pixel at `(x, y)` if within bounds.
    #[must_use]
    pub fn pixel(&self, x: u16, y: u16) -> Option<[u8; 3]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let base = (usize::from(y) * usize::from(self.width) + usize::from(x)) * 3;
        let [red, green, blue] = *self.rgb888.get(base..base + 3)? else {
            return None;
        };
        Some([red, green, blue])
    }
}

/// Passive decoded CEL source image preview with per-sample opacity mask.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TdoCelSourcePreview {
    pub width: u16,
    pub height: u16,
    /// True when the source extent exceeded the bounded preview ceiling.
    pub truncated: bool,
    /// Tightly packed row-major RGB888 bytes (`width * height * 3`).
    pub rgb888: Vec<u8>,
    /// One bit per pixel, MSB first (`(width * height).div_ceil(8)` bytes).
    /// Set for drawn source samples; clear for transparent runs or transparent zero.
    pub opaque: Vec<u8>,
}

impl TdoCelSourcePreview {
    /// Returns `(rgb888, opaque)` at source coordinates `(x, y)` if within bounds.
    #[must_use]
    pub fn pixel(&self, x: u16, y: u16) -> Option<([u8; 3], bool)> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let index = usize::from(y) * usize::from(self.width) + usize::from(x);
        let base = index * 3;
        let [red, green, blue] = *self.rgb888.get(base..base + 3)? else {
            return None;
        };
        let mask = 0x80u8 >> (index & 7);
        let is_opaque = self
            .opaque
            .get(index >> 3)
            .is_some_and(|b| (*b & mask) != 0);
        Some(([red, green, blue], is_opaque))
    }
}

/// Lifecycle disposition of one captured CCB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TdoCelDisposition {
    InProgress,
    Completed,
    Skipped,
    Paused,
    Interrupted,
}

/// Exact-mode bus beat and tick accounting for one CCB observed on `MADAM_CEL_MASTER_ID`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TdoCelCycles {
    /// Grant tick of the CCB fetch beat (or `Apply` start tick if passive/synthetic).
    pub started_at: Time,
    /// Completion tick when MADAM finished this CCB (`Apply` sample edge).
    pub ended_at: Option<Time>,
    /// Start-to-end duration in 3DO reference ticks (`0` while in progress or unmeasured).
    pub elapsed_ticks: u64,
    /// Start-to-end duration in 25 MHz MADAM B-ticks (`elapsed_ticks / bus_period`).
    pub elapsed_b_ticks: u64,
    /// Number of observed `MADAM_CEL_MASTER_ID` CCB fetch bus beats.
    pub fetch_beats: u32,
    /// Number of 32-bit words fetched during CCB setup (`ProbeEvent::After` reads).
    pub fetch_words: u16,
    /// Number of observed `MADAM_CEL_MASTER_ID` 16-bit pixel write beats.
    pub pixel_write_beats: u64,
    /// Total observed `MADAM_CEL_MASTER_ID` RAM beats (`fetch_beats + pixel_write_beats`).
    pub total_beats: u64,
}

/// One captured 3DO CEL Control Block (CCB) with effective inherited state,
/// decoded source preview, projected destination quad, and exact-mode cycle cost.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TdoCelEntry {
    /// Zero-based index within the captured frame's CCB list.
    pub index: u32,
    /// Physical word-aligned address of this CCB.
    pub address: u32,
    /// CCB word 0 (`FLAGS`).
    pub flags: u32,
    /// Raw `NEXTPTR` word as read from the CCB.
    pub raw_next_ptr: u32,
    /// Resolved physical `NEXTPTR` address.
    pub next_ptr: u32,
    /// Raw `SOURCEPTR` word as read from the CCB.
    pub raw_source_ptr: u32,
    /// Resolved physical `SOURCEPTR` address (before any in-stream preamble).
    pub source_ptr: u32,
    /// Physical address of the first pixel/row data word (after in-stream preamble).
    pub data_ptr: u32,
    /// Raw `PLUTPTR` word as read from the CCB.
    pub raw_plut_ptr: u32,
    /// Resolved physical `PLUTPTR` address.
    pub plut_ptr: u32,
    /// Effective `PRE0` preamble word.
    pub pre0: u32,
    /// Effective `PRE1` preamble word (unpacked CELs).
    pub pre1: u32,
    /// Effective 32-entry 16-bit `PLUT` (RGB555 + `P` bit) active for this CCB.
    pub plut: [u16; 32],
    /// Effective `PIXC` (`PPMPC`) control word (low half `p=0`, high half `p=1`).
    pub pixc: u32,
    /// Signed Q16.16 horizontal origin (`XPOS`).
    pub xpos: i32,
    /// Signed Q16.16 vertical origin (`YPOS`).
    pub ypos: i32,
    /// Signed Q12.20 horizontal step X (`HDX`).
    pub hdx: i32,
    /// Signed Q12.20 horizontal step Y (`HDY`).
    pub hdy: i32,
    /// Signed Q16.16 vertical step X (`VDX`).
    pub vdx: i32,
    /// Signed Q16.16 vertical step Y (`VDY`).
    pub vdy: i32,
    /// Signed Q12.20 horizontal perspective delta X (`HDDX`).
    pub hddx: i32,
    /// Signed Q12.20 horizontal perspective delta Y (`HDDY`).
    pub hddy: i32,
    /// Global `CCOBCTL0` control word in effect for this CCB.
    pub cel_ctl0: u32,
    /// Write surface base (`REGCTL3 & 0x00FF_FFFC`) in effect for this CCB.
    pub write_base: u32,
    /// Decoded write surface stride in pixels (`REGCTL0` write byte).
    pub write_width: u16,
    /// Inclusive horizontal clip limit (`REGCTL1` bits `[10:0]`).
    pub clip_x: u16,
    /// Inclusive vertical clip limit (`REGCTL1` bits `[26:16]`).
    pub clip_y: u16,
    /// Source width in retained pixels (after `SKIPX`).
    pub source_width: u16,
    /// Source height in scan rows (`VCNT + 1`, doubled for `LRFORM`).
    pub source_height: u16,
    /// Projected destination quad corners `[top_left, top_right, bottom_right, bottom_left]`
    /// in integer framebuffer pixel coordinates.
    pub quad_corners: [[i32; 2]; 4],
    /// Passive decoded source image preview (pre-`PIXC`, before `NOBLK` black
    /// promotion), when source data is valid and readable.
    pub source_preview: Option<TdoCelSourcePreview>,
    /// Execution disposition of this CCB.
    pub disposition: TdoCelDisposition,
    /// Settled MADAM `Status` (`0x0028`) word recorded on completion.
    pub status: u32,
    /// Exact-mode beat and tick accounting for this CCB.
    pub cycles: TdoCelCycles,
}

impl TdoCelEntry {
    /// True when `FLAGS.SKIP` (bit 31) is set.
    #[must_use]
    pub const fn is_skip(&self) -> bool {
        (self.flags & (1 << 31)) != 0
    }

    /// True when `FLAGS.LAST` (bit 30) is set.
    #[must_use]
    pub const fn is_last(&self) -> bool {
        (self.flags & (1 << 30)) != 0
    }

    /// True when `FLAGS.PACKED` (bit 9) is set.
    #[must_use]
    pub const fn is_packed(&self) -> bool {
        (self.flags & (1 << 9)) != 0
    }

    /// True when `PRE0.LINEAR` (bit 4, uncoded) is set.
    #[must_use]
    pub const fn is_linear(&self) -> bool {
        (self.pre0 & (1 << 4)) != 0
    }

    /// True when unpacked `PRE1.LRFORM` (bit 11) is set.
    #[must_use]
    pub const fn is_lrform(&self) -> bool {
        !self.is_packed() && (self.pre1 & (1 << 11)) != 0
    }

    /// Decoded source bit depth (`1`, `2`, `4`, `6`, `8`, or `16`), or `0` for the reserved code 7.
    #[must_use]
    pub const fn bpp_bits(&self) -> u8 {
        match self.pre0 & 0x7 {
            0 | 1 => 1,
            2 => 2,
            3 => 4,
            4 => 6,
            5 => 8,
            6 => 16,
            _ => 0,
        }
    }
}

/// Pixel-to-CEL attribution map for the work framebuffer ("click `(x, y)` -> CCB").
/// Mid-frame write-surface changes reset attribution, and surfaces are clamped to `1024×512`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TdoCelHitMap {
    pub width: u16,
    pub height: u16,
    /// Physical write surface base (`REGCTL3 & 0x00FF_FFFC`) mapped by this table.
    pub write_base: u32,
    /// Row-major CCB indices (`width * height`); [`TDO_NO_CEL_OWNER`] when unwritten.
    pub owners: Vec<u32>,
}

impl TdoCelHitMap {
    /// Returns the zero-based CCB index in [`TdoVideoDebug::cels`] that last wrote `(x, y)`.
    #[must_use]
    pub fn owner_at(&self, x: u16, y: u16) -> Option<u32> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let idx = usize::from(y) * usize::from(self.width) + usize::from(x);
        let owner = *self.owners.get(idx)?;
        (owner != TDO_NO_CEL_OWNER).then_some(owner)
    }
}

/// Passive snapshot of MADAM's live CEL engine registers at the current cut.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TdoCelEngineSummary {
    pub busy: bool,
    pub paused: bool,
    pub status: u32,
    pub cel_ctl0: u32,
    pub ppmpc: u32,
    pub regctl: [u32; 4],
    pub ccb_addr: u32,
    pub next_ccb: u32,
    /// Count of CCBs omitted after hitting the per-frame capture cap.
    pub omitted_cels: u32,
}

/// Occupancy and role summary for one 2 KiB retail VRAM page (`0..512`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TdoVramPageInfo {
    pub page: u16,
    /// Physical address `0x0020_0000 + page * 2048`.
    pub phys_addr: u32,
    /// Number of non-zero 32-bit words within this 2 KiB page (`0..=512`).
    pub non_zero_words: u16,
    /// Role bitmask from [`tdo_vram_role`].
    pub roles: u8,
}

/// Metadata and RGB888 decoded preview for a 3DO display or work framebuffer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TdoFramebufferView {
    /// Primary physical base address (VDL source base or `REGCTL3` write base).
    pub base_addr: u32,
    /// Companion physical address (VDL previous row base or `REGCTL2` read base).
    pub read_base_addr: u32,
    pub width: u16,
    pub height: u16,
    /// Horizontal stride in 32-bit words (VDL modulo or `REGCTL0` write width).
    pub stride_words: u16,
    /// Companion read stride in 32-bit words (`REGCTL0` read width or VDL modulo).
    pub read_stride_words: u16,
    pub clip_x: u16,
    pub clip_y: u16,
    /// True when the surface uses 3DO paired-row `LRFORM` addressing.
    pub lrform: bool,
    /// True when VDL high-vertical addressing is active (`bit 19`).
    pub high_vertical: bool,
    /// True when the RGB888 preview resolved pixels through per-line VDL CLUT/bypass rules.
    pub uses_vdl_clut: bool,
    /// Decoded RGB888 preview image.
    pub preview: TdoRgbImage,
}

/// Decoded SPORT / SVF VRAM transfer operation kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TdoSportFunction {
    /// Function 0 read: load selected 2 KiB VRAM page into the SAM register.
    LoadSam,
    /// Function 0 write: masked copy of SAM register into selected 2 KiB VRAM page.
    Copy,
    /// Function 1 write: latch 32-bit flash-fill color register.
    SetColor,
    /// Function 2 write: masked fill of selected 2 KiB VRAM page with flash color.
    FlashFill,
    /// Function 3 write: CAS-before-RAS VRAM feature reset.
    CbrReset,
    /// Functions `4..=7`: outside documented transfer functions.
    Undocumented,
}

/// One passively observed SPORT / SVF operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TdoSportOp {
    pub seq: u64,
    pub at: Time,
    pub function: TdoSportFunction,
    /// Source VRAM page (`0..512`) for `LoadSam` and `Copy` (when SAM was previously loaded).
    pub source_page: Option<u16>,
    /// Destination VRAM page (`0..512`) for `Copy` and `FlashFill`.
    pub dest_page: Option<u16>,
    /// VRAM set selector (`bits [12:11]`).
    pub vram_set: u8,
    /// 32-bit write-enable mask for `Copy`/`FlashFill` (`0xFFFF_FFFF` for `LoadSam`).
    pub mask: u32,
    /// Latched 32-bit flash-fill color in effect.
    pub flash_color: u32,
    /// True when MADAM aborted the transfer (active serial clocks or out-of-range page).
    pub aborted: bool,
    /// True when corroborated by a `MADAM_SPORT_MASTER_ID` VRAM bus transfer event.
    pub vram_committed: bool,
}

/// Passive snapshot of MADAM's 2 KiB SPORT SAM register and flash color latch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TdoSportSamStatus {
    pub valid: bool,
    pub page: u16,
    pub flash_color: u32,
    pub non_zero_words: u16,
}

/// Passive VRAM page map, display/work framebuffers, and SPORT operation log.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TdoVramDebug {
    /// Occupancy and role summary for all 512 retail 2 KiB VRAM pages.
    pub pages: Vec<TdoVramPageInfo>,
    /// Display buffer currently read by VDL.
    pub display_buffer: TdoFramebufferView,
    /// Work buffer (`FBD` / `REGCTL3`) written by the CEL engine.
    pub work_buffer: TdoFramebufferView,
    /// Live SPORT SAM serial register status.
    pub sport_sam: TdoSportSamStatus,
    /// Bounded passive SPORT operation log, oldest first.
    pub sport_log: Vec<TdoSportOp>,
    /// Count of older SPORT records evicted from the bounded log.
    pub dropped_sport_ops: u64,
}

/// Decoded VDLP horizontal and vertical interpolation flags for one scanline.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "Independent hardware H/V interpolation flags"
)]
pub struct TdoVdlInterpFlags {
    /// Normal-path horizontal interpolation (`display_ctrl` bit 2).
    pub h_normal: bool,
    /// Effective normal-path vertical interpolation (`bit 3 && !v_inhibit_one_line`).
    pub v_normal: bool,
    /// Bypass-window horizontal interpolation (`display_ctrl` bit 13).
    pub h_window: bool,
    /// Effective bypass-window vertical interpolation (`bit 14 && !v_inhibit_one_line`).
    pub v_window: bool,
    /// One-line vertical interpolation inhibit (`display_ctrl` bit 0).
    pub v_inhibit_one_line: bool,
}

/// One per-line entry in the 3DO VDL display list.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "Independent per-line VDL hardware state flags"
)]
pub struct TdoVdlLine {
    /// Hardware scanline number (`VCNT`).
    pub line: u16,
    /// Zero-based row index within the active display region (`line - active_line_start`).
    pub display_row: u16,
    /// Physical address of the VDL entry governing this scanline.
    pub entry_addr: u32,
    /// True when MADAM fetched a new VDL entry on this line; false when persisted.
    pub fetched_on_line: bool,
    /// VDL header word 0 (DMA control word).
    pub dma_ctrl: u32,
    /// Resolved VDLP display control word after retain selectors.
    pub display_ctrl: u32,
    /// Last latched 10-bit digital encoder control word.
    pub encoder_ctrl: u16,
    /// Current framebuffer line physical VRAM address read for this scanline.
    pub source_addr: u32,
    /// Previous framebuffer line physical VRAM address read for this scanline.
    pub prev_source_addr: u32,
    /// Resolved next VDL entry address.
    pub next_entry_addr: u32,
    /// Bitmap DMA active on this scanline (`dma_ctrl` bit 21 and `MCTL` video gate).
    pub bitmap_dma: bool,
    /// Bypass window path enabled (`display_ctrl` bit 25).
    pub bypass_enable: bool,
    /// Force encoder null blanking (`display_ctrl` bit 28).
    pub null_output: bool,
    /// Row-pair stride in 32-bit words (`320`, `384`, `512`, `640`, or `1024`).
    pub modulo_words: u16,
    /// Raw 9-bit persistence field from `dma_ctrl[8:0]` (`0` = hold until forced load).
    pub persistence: u16,
    /// Active source pixel width (`320`, `384`, or `640`).
    pub source_width: u16,
    /// Number of command words in the governing VDL entry (`dma_ctrl[14:9]`).
    pub command_count: u8,
    /// Horizontal and vertical interpolation control flags.
    pub interp: TdoVdlInterpFlags,
    /// Effective 32-entry RGB888 CLUT for this scanline.
    pub clut: [[u8; 3]; 32],
    /// Effective RGB888 background color (entry 32).
    pub background: [u8; 3],
}

/// Selected-line highlight metadata for overlaying a VDL scanline onto the display image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TdoVdlLineHighlight {
    /// Hardware scanline number (`VCNT`).
    pub line: u16,
    /// Zero-based row within the active display preview.
    pub display_row: u16,
    /// First active encoder dot (`base_h_start + hdelay`, clamped to line width).
    pub h_start: u16,
    /// Number of active encoder dots on this scanline (`640` or `768`).
    pub active_dots: u16,
    /// Number of source pixels (`320`, `384`, or `640`).
    pub source_width: u16,
    /// Physical address of the governing VDL entry.
    pub entry_addr: u32,
    /// Physical VRAM framebuffer source address read for this line.
    pub source_addr: u32,
}

/// Passive per-line VDL display list and live sequencer snapshot.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "Independent live VDL and raster status flags"
)]
pub struct TdoVdlDebug {
    /// Configured forced-transfer VDL head pointer (`MADAM 0x0580`).
    pub vdl_head: u32,
    pub clut_dma_enabled: bool,
    pub video_dma_enabled: bool,
    /// First VDL-driven scanline (`5` NTSC, `8` PAL).
    pub active_line_start: u16,
    /// Exclusive last VDL-driven scanline (`261` NTSC, `312` PAL).
    pub active_line_end: u16,
    /// Standard baseline active horizontal start dot (`120` NTSC, `144` PAL).
    pub base_h_start: u16,
    /// CLIO `HDELAY` (`0x0080`) byte.
    pub hdelay: u8,
    /// Total encoder dots per scanline (`780` NTSC, `944` PAL).
    pub line_dots: u16,
    pub current_vcnt: u16,
    pub current_hcnt: u16,
    pub f0_odd: bool,
    pub live_dma_ctrl: u32,
    pub live_curr_addr: u32,
    pub live_prev_addr: u32,
    pub live_next_addr: u32,
    pub live_lines_rem: u16,
    pub live_hold: bool,
    pub live_active: bool,
    /// True when `lines` came from observed `MADAM_VDL_MASTER_ID` traffic;
    /// false when reconstructed passively from `vdl_head`.
    pub observed: bool,
    /// Per-line VDL state across the active display region.
    pub lines: Vec<TdoVdlLine>,
}

impl TdoVdlDebug {
    /// Computes overlay highlight metadata for the selected hardware scanline `line`.
    #[must_use]
    pub fn highlight_for_line(&self, line: u16) -> Option<TdoVdlLineHighlight> {
        let entry = self.lines.iter().find(|row| row.line == line)?;
        let active_dots = if entry.source_width == 640 {
            640
        } else {
            entry.source_width.saturating_mul(2)
        };
        let max_start = self.line_dots.saturating_sub(active_dots);
        let h_start = self
            .base_h_start
            .saturating_add(u16::from(self.hdelay))
            .min(max_start);
        Some(TdoVdlLineHighlight {
            line: entry.line,
            display_row: entry.display_row,
            h_start,
            active_dots,
            source_width: entry.source_width,
            entry_addr: entry.entry_addr,
            source_addr: entry.source_addr,
        })
    }
}

/// Complete passive 3DO video inspection snapshot at an exclusive emulation cut.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TdoVideoDebug {
    pub cut: Time,
    pub field_index: u64,
    /// True when built from an active `TdoVideoObserver`; false for a pure passive cut snapshot.
    pub observed: bool,
    pub cel_engine: TdoCelEngineSummary,
    pub cels: Vec<TdoCelEntry>,
    pub cel_hit_map: TdoCelHitMap,
    pub vram: TdoVramDebug,
    pub vdl: TdoVdlDebug,
}

impl TdoVideoDebug {
    /// Returns the captured CCB that last drew pixel `(x, y)` in the work framebuffer.
    #[must_use]
    pub fn cel_at_pixel(&self, x: u16, y: u16) -> Option<&TdoCelEntry> {
        let index = self.cel_hit_map.owner_at(x, y)?;
        let slot = usize::try_from(index).ok()?;
        self.cels.get(slot)
    }

    /// Returns image overlay highlight metadata for the selected VDL scanline `line`.
    #[must_use]
    pub fn vdl_highlight(&self, line: u16) -> Option<TdoVdlLineHighlight> {
        self.vdl.highlight_for_line(line)
    }
}
