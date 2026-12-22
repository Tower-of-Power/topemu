// SPDX-License-Identifier: MPL-2.0
//! KING R09–R0B real SCSI DMA (note 8).
//! Count bytes on ACK and hold the high byte's ACK until the paired KRAM
//! write receives a grant. Phase IRQ and count END are independent (U-1733).

use top_state::pod_struct;

use crate::{
    King, KramAddress, KramClient, KramOperation,
    bus::{ScsiBus, ScsiPhase},
    scsi_pio::{DMA_ENABLE, DMA_MODE},
};

/// Owner of a DMA effect.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DmaInitiator {
    KingScsi,
}

/// Lane affected within the little-endian DMA word.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DmaLane {
    Low,
    High,
    Word,
}

/// Effect edge at which a debugger can observe a DMA event.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DmaEffect {
    ScsiAck,
    KramWrite,
}

/// One observable DMA effect. KRAM writes report the physical word address.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DmaEvent {
    pub initiator: DmaInitiator,
    pub lane: DmaLane,
    pub effect: DmaEffect,
    pub address: KramAddress,
    pub data: u16,
}

impl DmaEvent {
    pub(crate) const fn scsi(
        lane: DmaLane,
        effect: DmaEffect,
        address: KramAddress,
        data: u16,
    ) -> Self {
        Self {
            initiator: DmaInitiator::KingScsi,
            lane,
            effect,
            address,
            data,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Dma {
    armed: bool,
    ack: bool,
    low: Option<u8>,
    waiting: bool,
    address: u32,
}

impl Dma {
    /// A byte is being acknowledged or a word waits for its KRAM slot.
    pub(crate) const fn busy(&self) -> bool {
        self.ack || self.waiting
    }

    pub(crate) const IDLE: Self = Self {
        armed: false,
        ack: false,
        low: None,
        waiting: false,
        address: 0,
    };

    pub(crate) const fn ack(self) -> bool {
        self.ack
    }

    pub(crate) const fn waiting(self) -> bool {
        self.waiting
    }

    pub(crate) const fn valid(self) -> bool {
        !self.waiting || (self.armed && !self.ack && self.low.is_some())
    }
}

pod_struct!(Dma {
    1 => armed: bool,
    2 => ack: bool,
    3 => low: Option<u8>,
    4 => waiting: bool,
    5 => address: u32 => 0..0x8_0000,
});

impl King {
    pub(crate) fn arm_scsi_dma(&mut self) {
        if !self.state.dma.armed && !self.state.dma.ack {
            self.state.dma.armed = true;
        }
    }

    pub(crate) fn disarm_scsi_dma(&mut self) {
        if self.state.dma.waiting {
            self.cancel_kram(KramClient::Scsi);
        }
        self.state.dma = Dma::IDLE;
    }

    pub(crate) const fn scsi_dma_active(&self) -> bool {
        self.state.dma.armed
            && self.state.regs[2] & DMA_MODE != 0
            && self.state.regs[0x0b] & DMA_ENABLE != 0
    }

    /// Services real DMA after target work and after each available KRAM
    /// grant. Call again on subsequent edges while waiting. A returned event
    /// marks an ACK effect. [`King::step_with_dma`] emits the KRAM write edge.
    /// The caller restores the target's own handshake state separately.
    pub fn service_scsi_dma(&mut self, bus: &mut impl ScsiBus) -> Option<DmaEvent> {
        self.settle_scsi(bus);
        let target = bus.target();
        if self.state.dma.ack {
            if !target.req {
                self.state.dma.ack = false;
                self.settle_scsi(bus);
            }
            return None;
        }
        if self.state.dma.waiting {
            let word = self.take_kram_result(KramClient::Scsi)?;
            return Some(self.finish_scsi_word(bus, word));
        }
        if !self.scsi_dma_active()
            || self.scsi_ack()
            || self.state.regs[1] & 0x80 != 0
            || !target.req
            || target.phase != ScsiPhase::DataIn
            || !self.scsi_phase_matches(target)
        {
            return None;
        }
        let byte = self.state.scsi_data
            ^ if self.state.regs[0x0b] & 0x80 != 0 {
                0xff
            } else {
                0
            };
        if let Some(low) = self.state.dma.low {
            let address = KramAddress(self.state.dma.address);
            let word = u16::from_le_bytes([low, byte]);
            self.state.dma.waiting =
                self.request_kram(KramClient::Scsi, address, KramOperation::Write(word));
            return None;
        }

        let address =
            KramAddress::from_pointer(self.kram_page(KramClient::Scsi), self.state.regs[9]);
        self.state.dma.address = address.0;
        self.state.dma.low = Some(byte);
        self.decrement_scsi_count();
        self.ack_scsi_dma(bus);
        Some(DmaEvent::scsi(
            DmaLane::Low,
            DmaEffect::ScsiAck,
            address,
            u16::from(byte),
        ))
    }

    fn finish_scsi_word(&mut self, bus: &mut impl ScsiBus, word: u16) -> DmaEvent {
        let address = KramAddress(self.state.dma.address);
        self.state.dma.waiting = false;
        self.state.dma.low = None;
        let next = address.advance(1);
        self.state.regs[9] = next.0 & 0x3_ffff;
        self.decrement_scsi_count();
        self.ack_scsi_dma(bus);
        if self.state.regs[0x0a] == 0 {
            self.state.dma.armed = false;
            self.complete_scsi_dma();
        }
        DmaEvent::scsi(
            DmaLane::High,
            DmaEffect::ScsiAck,
            address,
            u16::from(word.to_le_bytes()[1]),
        )
    }

    fn ack_scsi_dma(&mut self, bus: &mut impl ScsiBus) {
        self.state.dma.ack = true;
        self.settle_scsi(bus);
    }

    fn decrement_scsi_count(&mut self) {
        self.state.regs[0x0a] = self.state.regs[0x0a].wrapping_sub(1) & 0x3_ffff;
    }
}
