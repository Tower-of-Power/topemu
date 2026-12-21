// SPDX-License-Identifier: MPL-2.0
//! Canonical scalar state for MADAM CORE1 (`MADA` chunk).

use top_state::{Pod, StateError};

use crate::audio_dma::AUDIO_DMA_IDLE;
use crate::cel::{CelPacketMode, CelPhase, CelRmwState};
use crate::matrix::MatrixPhase;

/// Cold retail `MSYSBits` value: 1 MiB VRAM (`[2:0] = 1`), 1 MiB DRAM set 0
/// (`[4:3] = 1`), and 1 MiB DRAM set 1 (`[6:5] = 1`).
pub const COLD_MSYSBITS: u32 = 0x0000_0029;

/// Cold player-bus DMA length sentinel stored at DMA stack offset `0x0574`
/// (`board.rs` note 8).
pub const COLD_PBUS_LEN: u32 = 0xFFFF_FFFC;

/// Index of the PBUS DMA receive address (`0x0570`).
pub(crate) const DMA_PBUS_DST_INDEX: usize = (0x0570 - 0x0400) / 4;
/// Index of the PBUS DMA send address (`0x0578`).
pub(crate) const DMA_PBUS_SRC_INDEX: usize = (0x0578 - 0x0400) / 4;

/// Index of the PBUS DMA length register (`0x0574`) within `dma_stack`.
pub(crate) const DMA_PBUS_LEN_INDEX: usize = (0x0574 - 0x0400) / 4;

/// Index of the VDL header address (`0x0580`) within `dma_stack`.
pub(crate) const DMA_VDL_HEAD_INDEX: usize = (0x0580 - 0x0400) / 4;

/// Index of the active VDL video control word (`0x0584`) within `dma_stack`.
pub(crate) const DMA_VDL_CTRL_INDEX: usize = (0x0584 - 0x0400) / 4;

/// Index of the previous framebuffer line pointer (`0x0590`) within `dma_stack`.
pub(crate) const DMA_VDL_PREV_INDEX: usize = (0x0590 - 0x0400) / 4;

/// Index of the current framebuffer line pointer (`0x0594`) within `dma_stack`.
pub(crate) const DMA_VDL_CURR_INDEX: usize = (0x0594 - 0x0400) / 4;

/// Index of the current CCB cursor (`0x05A0`) within `dma_stack`.
pub(crate) const DMA_CEL_CUR_INDEX: usize = (0x05A0 - 0x0400) / 4;
/// Index of the next CCB pointer (`0x05A4`) within `dma_stack`.
pub(crate) const DMA_CEL_NEXT_INDEX: usize = (0x05A4 - 0x0400) / 4;
/// Index of the CEL PLUT pointer (`0x05A8`) within `dma_stack`.
pub(crate) const DMA_CEL_PLUT_INDEX: usize = (0x05A8 - 0x0400) / 4;
/// Index of the CEL source pointer (`0x05AC`) within `dma_stack`.
pub(crate) const DMA_CEL_SRC_INDEX: usize = (0x05AC - 0x0400) / 4;
/// Index of the CEL fetch A address (`0x05B0`) within `dma_stack`.
pub(crate) const DMA_CEL_FETCH_A_ADDR_INDEX: usize = (0x05B0 - 0x0400) / 4;
/// Index of the CEL fetch A count (`0x05B4`) within `dma_stack`.
pub(crate) const DMA_CEL_FETCH_A_CNT_INDEX: usize = (0x05B4 - 0x0400) / 4;
/// Index of the CEL fetch B count (`0x05BC`) within `dma_stack`.
pub(crate) const DMA_CEL_FETCH_B_CNT_INDEX: usize = (0x05BC - 0x0400) / 4;

/// Mask of 24-bit halfword-aligned framebuffer addresses carried by VDL headers.
pub(crate) const VDL_ADDR_MASK: u32 = 0x00FF_FFFE;

/// Mask of 24-bit word-aligned VDL entry link addresses.
pub(crate) const VDL_NEXT_ADDR_MASK: u32 = 0x00FF_FFFC;

/// Mask of 9-bit VDL scanline persistence count (`0..=511`).
pub(crate) const VDL_PERSISTENCE_MASK: u16 = 0x01FF;

/// Mask of the 13-bit MADAM horizontal counter (`HCNT`, `[12:0]`).
pub(crate) const HCNT_MASK: u16 = 0x1FFF;

/// Mask of documented matrix control bits (`[6:0]`).
pub(crate) const MATRIX_CTRL_MASK: u32 = 0x0000_007F;

/// Mask of documented matrix status bits (`[7:0]`).
pub(crate) const MATRIX_STATUS_MASK: u32 = 0x0000_00FF;

/// Mask of documented `Status` register bits (`0x0028`, `[7:0]`).
pub(crate) const STATUS_MASK: u32 = 0x0000_00FF;

/// Mask of documented `ABORT` cause bits (`0x0020`, bits 0..=3 and 5..=12; bit 4
/// is marked obsolete in the vendor map).
pub(crate) const ABORT_MASK: u32 = 0x0000_1FEF;

/// Mask of documented `PRIV` register bits (`0x0024`, `[6:0]`).
pub(crate) const PRIV_MASK: u32 = 0x0000_007F;

/// MADAM silicon revision.
///
/// The Anvil revision register ID remains tracked under U-1013/U-1025 and may
/// be adjusted via the diagnostic write at offset `0x0000`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[repr(u8)]
pub enum MadamRevision {
    /// Discrete Green MADAM (`0x0102_0000`, Panasonic FZ-1 / early FZ-10 / GDO-101M).
    Green = 0,
    /// Discrete Preen MADAM (`0x0102_2000`, Sanyo TRY).
    Preen = 1,
    /// Integrated Anvil MADAM (`0x0400_0000` provisional baseline; U-1013/U-1025).
    Anvil = 2,
}

impl MadamRevision {
    /// Cold power-on revision word returned at MADAM offset `0x0000`.
    #[must_use]
    pub const fn register(self) -> u32 {
        match self {
            Self::Green => 0x0102_0000,
            Self::Preen => 0x0102_2000,
            Self::Anvil => 0x0400_0000,
        }
    }
}

/// Scalar block for the `MADA` chunk (`v9`, adding PBUS DMA, SPORT, VDL DMA, audio DMA,
/// resumable CEL1/CEL2/CEL3/CEL4 geometry/winding state, the resumable MADAM matrix engine,
/// and pending matrix CCB input-group words).
/// Decode into a copy, then validate before replacing the running state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "The registered MADA layout stores independent hardware latches as booleans."
)]
pub struct MadamState {
    #[id(1)]
    pub(crate) revision: MadamRevision,
    #[id(2)]
    pub(crate) rev_reg: u32,
    #[id(3)]
    pub(crate) msysbits: u32,
    #[id(4)]
    pub(crate) mctl: u32,
    #[id(5)]
    pub(crate) sltime: u32,
    #[id(6)]
    pub(crate) abort: u32,
    #[id(7)]
    pub(crate) priv_fault: u32,
    #[id(8)]
    pub(crate) status: u32,
    #[id(9)]
    pub(crate) hcnt: u16,
    #[id(10)]
    pub(crate) anvil_feature: u32,
    #[id(11)]
    pub(crate) cel_ctl0: u32,
    #[id(12)]
    pub(crate) ppmpc: u32,
    #[id(13)]
    pub(crate) regctl: [u32; 4],
    /// Regis shape registers, with X and Y packed into the high and low halfwords.
    #[id(14)]
    pub(crate) cel_geom: [u32; 8],
    #[id(15)]
    pub(crate) plut: [u16; 32],
    #[id(16)]
    pub(crate) fence: [u32; 4],
    #[id(17)]
    pub(crate) mmu_slots: [u32; 64],
    #[id(18)]
    pub(crate) dma_stack: [u32; 128],
    /// Shared coefficients followed by the two physical banks in each register group.
    #[id(19)]
    pub(crate) matrix_stack: [u32; 40],
    #[id(20)]
    pub(crate) matrix_ctrl: u32,
    #[id(21)]
    pub(crate) matrix_status: u32,
    #[id(22)]
    pub(crate) pbus_effect: Option<u64>,
    #[id(23)]
    pub(crate) sport_flash_color: u32,
    #[id(24)]
    pub(crate) sport_sam_page: u16,
    #[id(25)]
    pub(crate) sport_sam_valid: bool,
    #[id(26)]
    pub(crate) vdl_dma_ctrl: u32,
    #[id(27)]
    pub(crate) vdl_curr_addr: u32,
    #[id(28)]
    pub(crate) vdl_prev_addr: u32,
    #[id(29)]
    pub(crate) vdl_next_addr: u32,
    #[id(30)]
    pub(crate) vdl_lines_rem: u16,
    #[id(31)]
    pub(crate) vdl_hold: bool,
    #[id(32)]
    pub(crate) vdl_active: bool,
    #[id(33)]
    pub(crate) vdl_row_pixels: u16,
    #[id(34)]
    pub(crate) audio_channel: u8,
    #[id(35)]
    pub(crate) audio_beats_left: u8,
    #[id(36)]
    pub(crate) audio_effect: Option<u64>,
    #[id(37)]
    pub(crate) audio_gap_until: u64,
    #[id(38)]
    pub(crate) cel_phase: CelPhase,
    #[id(39)]
    pub(crate) cel_effect: Option<u64>,
    #[id(40)]
    pub(crate) cel_ready_at: u64,
    #[id(41)]
    pub(crate) cel_ccb_addr: u32,
    #[id(42)]
    pub(crate) cel_next_ccb: u32,
    #[id(43)]
    pub(crate) cel_source_ptr: u32,
    #[id(44)]
    pub(crate) cel_flags: u32,
    #[id(45)]
    pub(crate) cel_pre0: u32,
    #[id(46)]
    pub(crate) cel_pre1: u32,
    #[id(47)]
    pub(crate) cel_row_ox: i64,
    #[id(48)]
    pub(crate) cel_row_oy: i64,
    #[id(49)]
    pub(crate) cel_row_dx: i64,
    #[id(50)]
    pub(crate) cel_row_dy: i64,
    #[id(51)]
    pub(crate) cel_src_y: u16,
    #[id(52)]
    pub(crate) cel_src_x: u16,
    #[id(53)]
    pub(crate) cel_quad_y: u16,
    #[id(54)]
    pub(crate) cel_quad_y_end: u16,
    #[id(55)]
    pub(crate) cel_quad_x: u16,
    #[id(56)]
    pub(crate) cel_quad_x_end: u16,
    #[id(57)]
    pub(crate) cel_cur_pixel: u16,
    #[id(58)]
    pub(crate) cel_pending_addr: u32,
    #[id(59)]
    pub(crate) cel_pending_pixel: u16,
    #[id(60)]
    pub(crate) cel_burst_count: u8,
    #[id(61)]
    pub(crate) cel_seq: u32,
    #[id(62)]
    pub(crate) cel_pkt_mode: CelPacketMode,
    #[id(63)]
    pub(crate) cel_pkt_row_addr: u32,
    #[id(64)]
    pub(crate) cel_pkt_bit_pos: u16,
    #[id(65)]
    pub(crate) cel_pkt_row_bits: u16,
    #[id(66)]
    pub(crate) cel_pkt_rem: u8,
    #[id(67)]
    pub(crate) cel_pkt_skip_rem: u8,
    #[id(68)]
    pub(crate) cel_pkt_sample: u16,
    #[id(69)]
    pub(crate) cel_rmw_state: CelRmwState,
    #[id(70)]
    pub(crate) cel_rendered_any: bool,
    #[id(71)]
    pub(crate) matrix_phase: MatrixPhase,
    #[id(72)]
    pub(crate) matrix_early_at: u64,
    #[id(73)]
    pub(crate) matrix_ready_at: u64,
    #[id(74)]
    pub(crate) matrix_pending_bank: u8,
    #[id(75)]
    pub(crate) matrix_pending_status: u32,
    #[id(76)]
    pub(crate) matrix_pending_out_mask: u8,
    #[id(77)]
    pub(crate) matrix_pending_ext_mask: u8,
    #[id(78)]
    pub(crate) matrix_pending_out: [u32; 4],
    #[id(79)]
    pub(crate) matrix_pending_ext: [u32; 4],
    /// Pending CCB conversion results for input-group slots 0, 2 and 3.
    #[id(80)]
    pub(crate) matrix_pending_ccb_in: [u32; 3],
}

impl MadamState {
    /// Initializes a cold retail MADAM scalar block for `revision`.
    #[must_use]
    pub const fn power_on(revision: MadamRevision) -> Self {
        let mut dma_stack = [0; 128];
        dma_stack[DMA_PBUS_LEN_INDEX] = COLD_PBUS_LEN;
        Self {
            revision,
            rev_reg: revision.register(),
            msysbits: COLD_MSYSBITS,
            mctl: 0,
            sltime: 0,
            abort: 0,
            priv_fault: 0,
            status: 0,
            hcnt: 0,
            anvil_feature: 0,
            cel_ctl0: 0,
            ppmpc: 0,
            regctl: [0; 4],
            cel_geom: [0; 8],
            plut: [0; 32],
            fence: [0; 4],
            mmu_slots: [0; 64],
            dma_stack,
            matrix_stack: [0; 40],
            matrix_ctrl: 0x01,
            matrix_status: 0,
            pbus_effect: None,
            sport_flash_color: 0,
            sport_sam_page: 0,
            sport_sam_valid: false,
            vdl_dma_ctrl: 0,
            vdl_curr_addr: 0,
            vdl_prev_addr: 0,
            vdl_next_addr: 0,
            vdl_lines_rem: 0,
            vdl_hold: false,
            vdl_active: false,
            vdl_row_pixels: 0,
            audio_channel: AUDIO_DMA_IDLE,
            audio_beats_left: 0,
            audio_effect: None,
            audio_gap_until: 0,
            cel_phase: CelPhase::Idle,
            cel_effect: None,
            cel_ready_at: 0,
            cel_ccb_addr: 0,
            cel_next_ccb: 0,
            cel_source_ptr: 0,
            cel_flags: 0,
            cel_pre0: 0,
            cel_pre1: 0,
            cel_row_ox: 0,
            cel_row_oy: 0,
            cel_row_dx: 0,
            cel_row_dy: 0,
            cel_src_y: 0,
            cel_src_x: 0,
            cel_quad_y: 0,
            cel_quad_y_end: 0,
            cel_quad_x: 0,
            cel_quad_x_end: 0,
            cel_cur_pixel: 0,
            cel_pending_addr: 0,
            cel_pending_pixel: 0,
            cel_burst_count: 0,
            cel_seq: 0,
            cel_pkt_mode: CelPacketMode::Inactive,
            cel_pkt_row_addr: 0,
            cel_pkt_bit_pos: 0,
            cel_pkt_row_bits: 0,
            cel_pkt_rem: 0,
            cel_pkt_skip_rem: 0,
            cel_pkt_sample: 0,
            cel_rmw_state: CelRmwState::None,
            cel_rendered_any: false,
            matrix_phase: MatrixPhase::Idle,
            matrix_early_at: 0,
            matrix_ready_at: 0,
            matrix_pending_bank: 0,
            matrix_pending_status: 0,
            matrix_pending_out_mask: 0,
            matrix_pending_ext_mask: 0,
            matrix_pending_out: [0; 4],
            matrix_pending_ext: [0; 4],
            matrix_pending_ccb_in: [0; 3],
        }
    }

    /// Validates register ranges and bounded counter invariants.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if a counter or control register
    /// exceeds its documented bit width.
    pub const fn validate(&self) -> Result<(), StateError> {
        if self.hcnt > HCNT_MASK
            || (self.abort & !ABORT_MASK) != 0
            || (self.priv_fault & !PRIV_MASK) != 0
            || (self.status & !STATUS_MASK) != 0
            || (self.matrix_ctrl & !MATRIX_CTRL_MASK) != 0
            || (self.matrix_status & !MATRIX_STATUS_MASK) != 0
            || !self.valid_pbus()
            || self.sport_sam_page >= crate::sport::VRAM_PAGE_COUNT
            || (self.vdl_curr_addr & !VDL_ADDR_MASK) != 0
            || (self.vdl_prev_addr & !VDL_ADDR_MASK) != 0
            || (self.vdl_next_addr & !VDL_NEXT_ADDR_MASK) != 0
            || self.vdl_lines_rem > VDL_PERSISTENCE_MASK
            || (self.vdl_hold && self.vdl_lines_rem != 0)
            || (!self.vdl_active && (self.vdl_hold || self.vdl_lines_rem != 0))
            || self.vdl_row_pixels > 1024
            || !self.valid_audio_dma()
            || !self.valid_cel()
            || !self.valid_matrix()
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}
