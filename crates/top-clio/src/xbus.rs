// SPDX-License-Identifier: MPL-2.0
//! CLIO's XBUS selection, host control and media-change protection (CLIO §4).

use crate::Clio;

pub(crate) const ARMCTL: u32 = 1 << 7;
const ARMCTLRQ: u32 = 1 << 6;
const EXP_RW: u32 = (1 << 11) | (1 << 9);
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
