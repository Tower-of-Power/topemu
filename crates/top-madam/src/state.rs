// SPDX-License-Identifier: MPL-2.0
//! Canonical scalar state for MADAM CORE1 (`MADA` chunk).

use top_state::{Pod, StateError};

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

/// Scalar block for the `MADA` chunk. Decode into a copy, then validate
/// before replacing the running state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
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
    #[id(19)]
    pub(crate) matrix_stack: [u32; 40],
    #[id(20)]
    pub(crate) matrix_ctrl: u32,
    #[id(21)]
    pub(crate) matrix_status: u32,
    #[id(22)]
    pub(crate) pbus_effect: Option<u64>,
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
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}
