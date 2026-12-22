// SPDX-License-Identifier: MPL-2.0
//! KING R00–R07 initiator, using the handshake of notes 7–8.
//! PIO uses software-driven ACK. Pseudo-DMA adds a byte latch and DRQ, with
//! a ten-V810-clock pump. Reset hold and physical edge timing are U-1732.

use top_state::pod_struct;

use crate::{
    King, KramClient,
    bus::{ScsiBus, ScsiInitiator, ScsiPhase, ScsiTarget},
    king::CLOCKS_PER_DOT,
};

/// V810 clocks between pseudo-DMA pump edges, measured from KING reset.
pub const SCSI_PUMP_CLOCKS: u16 = 10;

pub(crate) const DMA_MODE: u32 = 2;
pub(crate) const DMA_ENABLE: u32 = 1;

const ACK: u32 = 0x10;
const RST: u32 = 0x80;
const RECEIVE: u8 = 1;
const SEND: u8 = 2;

#[derive(Clone, Copy)]
pub(crate) struct Pio {
    direction: u8,
    latch: u8,
    drq: bool,
    ack: bool,
    outgoing: Option<u8>,
    mismatch: bool,
}

impl Pio {
    pub(crate) const IDLE: Self = Self {
        direction: 0,
        latch: 0,
        drq: false,
        ack: false,
        outgoing: None,
        mismatch: false,
    };

    pub(crate) const fn drq(self) -> bool {
        self.drq
    }

    pub(crate) const fn latch(self) -> u8 {
        self.latch
    }
}

pod_struct!(Pio {
    1 => direction: u8 => 0..3,
    2 => latch: u8,
    3 => drq: bool,
    4 => ack: bool,
    5 => outgoing: Option<u8>,
    6 => mismatch: bool,
});

impl King {
    /// Synchronizes initiator outputs and refreshes the register-visible bus
    /// inputs. Call after a port effect and after asynchronous target work.
    pub fn settle_scsi(&mut self, bus: &mut impl ScsiBus) {
        let control = self.state.regs[1];
        let initiator = ScsiInitiator {
            rst: control & RST != 0,
            sel: control & 4 != 0,
            atn: control & 2 != 0,
            ack: self.scsi_ack(),
            data: (control & 1 != 0).then_some(self.state.regs[0].to_le_bytes()[0]),
        };
        bus.drive(initiator);
        let target = bus.target();
        let lines = (u8::from(initiator.rst) << 7)
            | (u8::from(target.phase != ScsiPhase::BusFree) << 6)
            | (u8::from(target.req) << 5)
            | (target.phase.code() << 2)
            | (u8::from(initiator.sel) << 1);
        self.set_scsi_bus(target.data.or(initiator.data).unwrap_or(0), lines);
        let mismatch = !initiator.rst
            && target.req
            && self.state.regs[2] & DMA_MODE != 0
            && !self.scsi_phase_matches(target);
        if mismatch && !self.state.pio.mismatch {
            self.signal_scsi_irq();
        }
        self.state.pio.mismatch = mismatch;
    }

    /// How many clocks, from the one at line position `position`, only count
    /// here. A KRAM request waits for its dot, and pump work for the pump
    /// clock `pump` clocks later. The caller has settled the bus since the
    /// last register access.
    #[must_use]
    pub fn board_quiet_clocks(&self, target: ScsiTarget, position: u16, pump: u16) -> u32 {
        let (regs, dma) = (&self.state.regs, &self.state.dma);
        let requests = self.state.requests.iter().any(Option::is_some);
        let dma_byte = self.scsi_dma_active()
            && target.req
            && target.phase == ScsiPhase::DataIn
            && self.scsi_phase_matches(target)
            && regs[1] & RST == 0
            && !self.scsi_ack();
        let dma_word = dma.waiting() && self.state.requests[KramClient::Scsi as usize].is_none();
        if dma.ack() || dma_word || (dma_byte && !dma.waiting()) {
            return 0;
        }
        let dot = if requests {
            u32::from(position.wrapping_neg() % CLOCKS_PER_DOT)
        } else {
            u32::MAX
        };
        let pump = if self.pump_quiet(target) {
            u32::MAX
        } else {
            u32::from(pump)
        };
        dot.min(pump)
    }

    /// Whether [`King::pump_scsi_pseudo_dma`] would change nothing.
    fn pump_quiet(&self, target: ScsiTarget) -> bool {
        let (regs, pio) = (&self.state.regs, &self.state.pio);
        if pio.ack {
            return false;
        }
        if regs[1] & (RST | ACK) != 0 || regs[0x0b] & DMA_ENABLE != 0 {
            return true;
        }
        if pio.direction == SEND {
            return !target.req
                || target.phase.code() & 1 != 0
                || regs[1] & 1 == 0
                || (pio.outgoing.is_none() && pio.drq);
        }
        if !target.req || !self.scsi_phase_matches(target) {
            return !pio.drq;
        }
        pio.direction != RECEIVE
            || target.phase != ScsiPhase::DataIn
            || regs[2] & DMA_MODE == 0
            || (pio.drq && pio.latch == self.state.scsi_data)
    }

    /// Pass quiet clocks up to line position `position`.
    pub const fn board_coast(&mut self, position: u16) {
        self.state.clock = position;
    }

    pub(crate) fn scsi_phase_matches(&self, target: ScsiTarget) -> bool {
        u32::from(target.phase.code()) == self.state.regs[3]
    }

    pub(crate) const fn scsi_ack(&self) -> bool {
        self.state.regs[1] & ACK != 0 || self.state.pio.ack || self.state.dma.ack()
    }

    pub(crate) fn scsi_control_written(&mut self, old: u32) {
        if old & RST == 0 && self.state.regs[1] & RST != 0 {
            self.state.regs[0] = 0;
            self.state.regs[2] = 0;
            self.state.regs[3] = 0;
            self.state.pio = Pio::IDLE;
            self.disarm_scsi_dma();
            self.signal_scsi_irq();
        }
    }

    pub(crate) fn scsi_mode_cleared(&mut self) {
        self.state.regs[1] &= !ACK;
        self.arm_scsi_pseudo(0);
        self.disarm_scsi_dma();
    }

    pub(crate) fn arm_scsi_receive(&mut self) {
        if self.state.regs[0x0b] & DMA_ENABLE != 0 {
            self.state.pio = Pio::IDLE;
            self.arm_scsi_dma();
        } else {
            self.arm_scsi_pseudo(RECEIVE);
        }
    }

    pub(crate) fn arm_scsi_send(&mut self) {
        if self.state.regs[0x0b] & DMA_ENABLE == 0 {
            self.arm_scsi_pseudo(SEND);
        }
    }

    fn arm_scsi_pseudo(&mut self, direction: u8) {
        let latch = self.state.pio.latch;
        self.state.pio = Pio {
            direction,
            latch,
            ..Pio::IDLE
        };
    }

    pub(crate) fn read_scsi_pseudo(&mut self) {
        let pio = &mut self.state.pio;
        if pio.direction == RECEIVE && pio.drq {
            pio.drq = false;
            pio.ack = true;
        }
    }

    pub(crate) fn write_scsi_pseudo(&mut self, byte: u8) {
        let pio = &mut self.state.pio;
        // The latch also takes a byte written between the arm and the first DRQ.
        // Retail CD code sends the first command byte that way.
        if pio.direction == SEND {
            pio.drq = false;
            pio.outgoing = Some(byte);
        }
    }

    /// Services the R05/R06 byte latch at a reset-relative multiple of
    /// [`SCSI_PUMP_CLOCKS`]. The board supplies that clock and settles target
    /// work before calling this method.
    pub fn pump_scsi_pseudo_dma(&mut self, bus: &mut impl ScsiBus) {
        self.settle_scsi(bus);
        let target = bus.target();
        if self.state.pio.ack {
            if !target.req {
                self.state.pio.ack = false;
                self.settle_scsi(bus);
            }
            return;
        }

        if self.state.regs[1] & (RST | ACK) != 0 || self.state.regs[0x0b] & DMA_ENABLE != 0 {
            return;
        }
        if self.state.pio.direction == SEND {
            // Any phase the initiator drives will do, commands included. DRQ
            // means the latch is empty, so it outlives REQ and the last byte's
            // phase; clearing R02 DMA drops it.
            if !target.req || target.phase.code() & 1 != 0 || self.state.regs[1] & 1 == 0 {
                return;
            }
            if let Some(byte) = self.state.pio.outgoing.take() {
                self.state.regs[0] = u32::from(byte);
                self.settle_scsi(bus);
                self.state.pio.ack = true;
                self.settle_scsi(bus);
            }
            self.state.pio.drq = true;
            return;
        }
        if !target.req || !self.scsi_phase_matches(target) {
            self.state.pio.drq = false;
            return;
        }
        if self.state.pio.direction == RECEIVE
            && target.phase == ScsiPhase::DataIn
            && self.state.regs[2] & DMA_MODE != 0
        {
            self.state.pio.latch = self.state.scsi_data;
            self.state.pio.drq = true;
        }
    }
}
