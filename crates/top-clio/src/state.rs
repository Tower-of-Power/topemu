// SPDX-License-Identifier: MPL-2.0
//! Canonical scalar state for CORE1, including partial timer and raster phases.

use top_state::{Pod, StateError};

use crate::vdlp::VdlpState;

pub(crate) const TIMER_SLOTS: u8 = 16;
pub(crate) const SLOT_TICKS: u16 = 4;
pub(crate) const SLACK_MASK: u16 = 0x03ff;
pub(crate) const LINE_MASK: u16 = 0x07ff;
pub(crate) const XFRCNT_MASK: u32 = 0x00ff_ffff;
pub(crate) const DSPP_RELOAD: u16 = 565;
pub(crate) const INITIAL_SEED: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[repr(u8)]
pub enum ClioRevision {
    Green = 0,
    Preen = 1,
    Anvil = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[repr(u8)]
pub enum ClioStandard {
    Ntsc = 0,
    Pal = 1,
}

impl ClioRevision {
    pub(crate) const fn register(self) -> u32 {
        match self {
            Self::Green => 0x0202_0000,
            Self::Preen => 0x0202_2000,
            Self::Anvil => 0x0400_0000,
        }
    }
}

impl ClioStandard {
    /// Total encoder-input dots per full scanline (`780` NTSC, `944` PAL).
    #[must_use]
    pub const fn line_dots(self) -> u16 {
        match self {
            Self::Ntsc => 780,
            Self::Pal => 944,
        }
    }

    /// Total scanlines in an even (`odd == false`) or odd (`odd == true`) field.
    #[must_use]
    pub const fn field_lines(self, odd: bool) -> u16 {
        match (self, odd) {
            (Self::Ntsc, false) => 263,
            (Self::Ntsc, true) => 262,
            (Self::Pal, false) => 312,
            (Self::Pal, true) => 313,
        }
    }

    /// Half-open `[start, end)` range of VDL-driven scanlines per field
    /// (`5..261` NTSC, `8..312` PAL; note 15 and U-1040/U-1043).
    #[must_use]
    pub const fn vdl_line_range(self) -> (u16, u16) {
        match self {
            Self::Ntsc => (5, 261),
            Self::Pal => (8, 312),
        }
    }

    /// Baseline `HBlank` dot offset before active pixels when `HDELAY == 0`.
    #[must_use]
    pub const fn base_h_start(self) -> u16 {
        match self {
            Self::Ntsc => 120,
            Self::Pal => 144,
        }
    }
}

/// Scalar block for the `CLIO` chunk. Decode into a copy, then validate
/// before replacing the running state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "Independent hardware latches"
)]
pub struct ClioState {
    #[id(1)]
    pub(crate) revision: ClioRevision,
    #[id(2)]
    pub(crate) standard: ClioStandard,
    #[id(3)]
    pub(crate) csysbits: u32,
    #[id(4)]
    pub(crate) cstatbits: u32,
    #[id(5)]
    pub(crate) vint0: u16,
    #[id(6)]
    pub(crate) vint1: u16,
    #[id(7)]
    pub(crate) dig_vid_enc: u32,
    #[id(8)]
    pub(crate) sbus_state: u32,
    #[id(9)]
    pub(crate) audin: u32,
    #[id(10)]
    pub(crate) audout: u32,
    #[id(11)]
    pub(crate) hcnt: u16,
    #[id(12)]
    pub(crate) vcnt: u16,
    #[id(13)]
    pub(crate) f0_odd: bool,
    #[id(14)]
    pub(crate) wdog_armed: bool,
    /// Elapsed vertical fields since the last watchdog tickle, including RC dwell.
    #[id(15)]
    pub(crate) wdog_count: u8,
    #[id(16)]
    pub(crate) seed: u32,
    #[id(17)]
    pub(crate) rand: u32,
    #[id(18)]
    pub(crate) int0_edge: u32,
    #[id(19)]
    pub(crate) int0_enable: u32,
    #[id(20)]
    pub(crate) int1_edge: u32,
    #[id(21)]
    pub(crate) int1_enable: u32,
    #[id(22)]
    pub(crate) exint_level: bool,
    #[id(23)]
    pub(crate) pdint_level: bool,
    #[id(24)]
    pub(crate) dma_mode: u32,
    #[id(25)]
    pub(crate) badbits: u32,
    #[id(26)]
    pub(crate) hdelay: u8,
    #[id(27)]
    pub(crate) adbio: u8,
    #[id(28)]
    pub(crate) external_pads: u8,
    #[id(29)]
    pub(crate) adbctl: u32,
    #[id(30)]
    pub(crate) timer_count: [u16; 16],
    #[id(31)]
    pub(crate) timer_reload: [u16; 16],
    #[id(32)]
    pub(crate) timer_ctrl: [u8; 16],
    #[id(33)]
    pub(crate) timer_slot: u8,
    #[id(34)]
    pub(crate) slot_b_rem: u16,
    #[id(35)]
    pub(crate) timer_carry: bool,
    #[id(36)]
    pub(crate) slack: u16,
    #[id(37)]
    pub(crate) dma_req_en: u32,
    #[id(38)]
    pub(crate) ei_fifo_stat: [u8; 13],
    #[id(39)]
    pub(crate) eo_fifo_stat: [u8; 4],
    #[id(40)]
    pub(crate) exp_ctl: u32,
    #[id(41)]
    pub(crate) type0_4: u32,
    #[id(42)]
    pub(crate) xfrcnt: u32,
    #[id(43)]
    pub(crate) dipir1: u16,
    #[id(44)]
    pub(crate) dipir2: u16,
    #[id(45)]
    pub(crate) dev_sel: u8,
    #[id(46)]
    pub(crate) semaphore: u32,
    #[id(47)]
    pub(crate) noise: u16,
    #[id(48)]
    pub(crate) dspp_pc: u16,
    #[id(49)]
    pub(crate) dspp_nr: u16,
    #[id(50)]
    pub(crate) dspp_gw: u32,
    #[id(51)]
    pub(crate) dspp_dma: u32,
    #[id(52)]
    pub(crate) dspp_int: u16,
    #[id(53)]
    pub(crate) dspp_reload: u16,
    #[id(54)]
    pub(crate) vint_sampled: bool,
    #[id(55)]
    pub(crate) vdlp: VdlpState,
    #[id(56)]
    pub(crate) vdlp_line_active: bool,
    #[id(57)]
    pub(crate) vdlp_h_start: u16,
    #[id(58)]
    pub(crate) dot_emitted: bool,
    #[id(59)]
    pub(crate) field_index: u64,
    #[id(60)]
    pub(crate) raster_retime: u32,
}

impl ClioState {
    pub(crate) const fn power_on(revision: ClioRevision, standard: ClioStandard) -> Self {
        Self {
            revision,
            standard,
            csysbits: 0,
            cstatbits: crate::regs::PONBIT,
            vint0: 0,
            vint1: 0,
            dig_vid_enc: 0,
            sbus_state: 0,
            audin: 0,
            audout: 0,
            hcnt: 0,
            vcnt: 0,
            f0_odd: false,
            wdog_armed: false,
            wdog_count: 0,
            seed: INITIAL_SEED,
            rand: INITIAL_SEED,
            int0_edge: 0,
            int0_enable: 0,
            int1_edge: 0,
            int1_enable: 0,
            exint_level: false,
            pdint_level: false,
            dma_mode: 0,
            badbits: 0,
            hdelay: 0,
            adbio: 0,
            external_pads: 0,
            adbctl: 0,
            timer_count: [0; 16],
            timer_reload: [0; 16],
            timer_ctrl: [0; 16],
            timer_slot: 0,
            slot_b_rem: SLOT_TICKS,
            timer_carry: false,
            // Cold baseline from board.rs note 8 (Opera); exact default is U-1045.
            slack: 64,
            dma_req_en: 0,
            ei_fifo_stat: [0; 13],
            eo_fifo_stat: [0; 4],
            exp_ctl: crate::xbus::ARMCTL,
            type0_4: 0,
            xfrcnt: 0,
            dipir1: 0,
            dipir2: 0,
            dev_sel: 0,
            semaphore: 0,
            noise: 0,
            dspp_pc: 0,
            dspp_nr: 0,
            dspp_gw: 0,
            dspp_dma: 0,
            dspp_int: 0,
            dspp_reload: DSPP_RELOAD,
            vint_sampled: false,
            vdlp: VdlpState::power_on(),
            vdlp_line_active: false,
            vdlp_h_start: 0,
            dot_emitted: false,
            field_index: 0,
            raster_retime: 0,
        }
    }

    /// Checks scan phases and the register widths used by the running core.
    ///
    /// # Errors
    /// Returns `InvalidScalar` for an out-of-range register or phase.
    pub fn validate(&self) -> Result<(), StateError> {
        let valid_slot = match self.timer_slot {
            0..TIMER_SLOTS => (1..=SLOT_TICKS).contains(&self.slot_b_rem),
            TIMER_SLOTS => self.slot_b_rem <= SLACK_MASK,
            _ => false,
        };
        if !valid_slot
            || self.slack > SLACK_MASK
            || self.hcnt >= self.standard.line_dots()
            || self.vcnt >= self.standard.field_lines(self.f0_odd) + 4
            || self.vint0 > LINE_MASK
            || self.vint1 > LINE_MASK
            || self.xfrcnt > XFRCNT_MASK
            || self.timer_ctrl.iter().any(|&ctrl| ctrl > 0x0f)
            || self.wdog_count > crate::sync::WDOG_EXPIRY
            || self.rand == 0
        {
            return Err(StateError::InvalidScalar);
        }
        self.vdlp.validate()?;
        let line_dots = self.standard.line_dots();
        if self.vdlp_line_active {
            let active_dots = self.vdlp.line_dots();
            if active_dots == 0
                || u32::from(self.vdlp_h_start) + u32::from(active_dots) > u32::from(line_dots)
            {
                return Err(StateError::InvalidScalar);
            }
            let dots_passed = if self.dot_emitted {
                self.hcnt + 1
            } else {
                self.hcnt
            };
            let expected_dot = dots_passed
                .saturating_sub(self.vdlp_h_start)
                .min(active_dots);
            if self.vdlp.dot_cursor() != expected_dot {
                return Err(StateError::InvalidScalar);
            }
        } else if self.vdlp_h_start != 0 || self.vdlp.source_column().is_some() {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}
