// SPDX-License-Identifier: MPL-2.0
//! CLIO's XBUS selection, host control and media-change protection (CLIO §4).

use crate::Clio;

pub(crate) const ARMCTL: u32 = 1 << 7;
const ARMCTLRQ: u32 = 1 << 6;
const DMAWR: u32 = 1 << 9;
const DMAACT: u32 = 1 << 10;
const DMAON: u32 = 1 << 11;
const EXP_RW: u32 = DMAON | DMAWR;
const DPR: u16 = 1 << 15;
const OLD_DPR: u16 = 1 << 14;

/// External read cycles requested by CLIO.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum XbusCpuReadOp {
    Poll,
    CmdStat,
    Data,
}

/// External write cycles requested by CLIO, with the byte driven on XBUS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum XbusCpuWriteOp {
    Select(u8),
    Poll(u8),
    CmdStat(u8),
    Data(u8),
}

impl Clio {
    pub(crate) fn select_xbus(&mut self, dev_sel: u8) {
        self.state.dev_sel = dev_sel;
        self.state.exp_ctl |= ARMCTLRQ;
    }

    pub(crate) fn set_exp_ctl(&mut self, value: u32) {
        // EXPRST and DMARST are strobes. The board can consume these bits
        // from the original write, and neither bit is retained for readback.
        self.state.exp_ctl |= value & EXP_RW;
    }

    pub(crate) fn clear_exp_ctl(&mut self, value: u32) {
        self.state.exp_ctl &= !(value & (EXP_RW | ARMCTL));
    }

    pub(crate) fn reset_xbus_host(&mut self) {
        self.state.exp_ctl = ARMCTL;
        self.state.dev_sel = 0;
        self.state.xfrcnt = 0;
        self.state.type0_4 = 0;
    }

    /// Returns whether XBUS DMA is enabled in both `EXPCTL.DMAON` (bit 11) and
    /// `DMAREQEN` bit 20 (`CLIO` §4 note 13).
    #[must_use]
    pub const fn xbus_dma_requested(&self) -> bool {
        (self.state.exp_ctl & DMAON) != 0 && (self.state.dma_req_en & (1 << 20)) != 0
    }

    /// Returns whether XBUS DMA direction is RAM-to-XBUS (`EXPCTL.DMAWR` bit 9).
    #[must_use]
    pub const fn xbus_dma_write(&self) -> bool {
        (self.state.exp_ctl & DMAWR) != 0
    }

    /// Returns the latched XBUS device selection byte (`0x0500`).
    #[must_use]
    pub const fn xbus_dev_sel(&self) -> u8 {
        self.state.dev_sel
    }

    /// Returns the programmed XBUS timing register (`TYPE0_4`, `0x0408`).
    #[must_use]
    pub const fn xbus_type0_4(&self) -> u32 {
        self.state.type0_4
    }

    /// Returns the remaining 24-bit XBUS DMA byte count (`XFRCNT`, `0x040C`).
    #[must_use]
    pub const fn xbus_xfrcnt(&self) -> u32 {
        self.state.xfrcnt
    }

    /// Updates `XFRCNT` (`0x040C`) masked to its 24-bit hardware width.
    pub fn set_xbus_xfrcnt(&mut self, count: u32) {
        self.state.xfrcnt = count & crate::state::XFRCNT_MASK;
    }

    /// Updates CLIO's `DMAACT` (bit 10) and `ARMCTL`/`ARMCTLRQ` (bits 7..=6)
    /// when board-level XBUS DMA takes or releases bus ownership.
    pub fn set_xbus_dma_active(&mut self, active: bool) {
        if active {
            self.state.exp_ctl |= DMAACT;
            self.state.exp_ctl &= !ARMCTL;
        } else {
            self.state.exp_ctl &= !(DMAACT | ARMCTLRQ);
            self.state.exp_ctl |= ARMCTL;
        }
    }

    /// Completes or cancels XBUS DMA by clearing `DMAON`, `DMAACT`, `ARMCTLRQ`,
    /// and `DMAREQEN` bit 20 while restoring `ARMCTL`.
    pub fn finish_xbus_dma(&mut self) {
        self.state.exp_ctl &= !(DMAON | DMAACT | ARMCTLRQ);
        self.state.exp_ctl |= ARMCTL;
        self.state.dma_req_en &= !(1 << 20);
    }

    /// Captures a media-change device address. Returns true if a latch was
    /// filled. The first active latch asserts the DIPIR interrupt edge.
    #[must_use]
    pub fn record_dipir(&mut self, dev_addr: u8) -> bool {
        let active1 = self.state.dipir1 & DPR != 0;
        let active2 = self.state.dipir2 & DPR != 0;
        if active_device(self.state.dipir1, dev_addr) || active_device(self.state.dipir2, dev_addr)
        {
            return false;
        }

        let entry = DPR | u16::from(dev_addr);
        if !active1 {
            self.state.dipir1 = entry;
        } else if !active2 {
            self.state.dipir2 = entry;
        } else {
            return false;
        }
        if !active1 && !active2 {
            self.raise_int1(1 << 1);
        }
        true
    }

    /// Returns whether DIPIR permits a CPU read cycle for the supplied device.
    #[must_use]
    pub fn dipir_allows_read(&self, op: XbusCpuReadOp, dev_sel: u8) -> bool {
        if op == XbusCpuReadOp::Poll {
            self.dipir_allows_poll(dev_sel)
        } else {
            self.dipir_allows_dma(dev_sel)
        }
    }

    /// Returns whether DIPIR permits a CPU write cycle for the supplied device.
    #[must_use]
    pub fn dipir_allows_write(&self, op: XbusCpuWriteOp, dev_sel: u8) -> bool {
        match op {
            XbusCpuWriteOp::Select(_) => true,
            XbusCpuWriteOp::Poll(_) => self.dipir_allows_poll(dev_sel),
            XbusCpuWriteOp::CmdStat(_) | XbusCpuWriteOp::Data(_) => self.dipir_allows_dma(dev_sel),
        }
    }

    /// Returns whether DIPIR permits XBUS DMA to or from the supplied device.
    #[must_use]
    pub fn dipir_allows_dma(&self, dev_sel: u8) -> bool {
        !(self.both_dipir_active() || self.dipir_has_device(dev_sel))
    }

    pub(crate) fn clear_dipir(&mut self) {
        for latch in [&mut self.state.dipir1, &mut self.state.dipir2] {
            if *latch & DPR != 0 {
                *latch = (*latch & !DPR) | OLD_DPR;
            }
        }
    }

    fn dipir_allows_poll(&self, dev_sel: u8) -> bool {
        !self.both_dipir_active() || self.dipir_has_device(dev_sel)
    }

    fn both_dipir_active(&self) -> bool {
        self.state.dipir1 & self.state.dipir2 & DPR != 0
    }

    fn dipir_has_device(&self, dev_sel: u8) -> bool {
        active_device(self.state.dipir1, dev_sel) || active_device(self.state.dipir2, dev_sel)
    }
}

fn active_device(latch: u16, dev_sel: u8) -> bool {
    latch & (DPR | 0xff) == (DPR | u16::from(dev_sel))
}
