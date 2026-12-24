// SPDX-License-Identifier: MPL-2.0
use std::{collections::VecDeque, vec::Vec};

use top_scsi::bus::{ScsiBus, ScsiInitiator, ScsiPhase, ScsiTarget};

use super::{put, reg, restore, select, wide};
use crate::{
    DmaEffect, DmaInitiator, DmaLane, King, KramAddress, KramBank, KramPage, RainbowPort,
    SoundChannel,
};

#[derive(Clone, Default)]
struct Target {
    initiator: ScsiInitiator,
    phase: ScsiPhase,
    req: bool,
    input: VecDeque<u8>,
    output: Vec<u8>,
}

impl Target {
    fn receiving(phase: ScsiPhase) -> Self {
        Self {
            phase,
            req: true,
            ..Self::default()
        }
    }

    fn sending(bytes: &[u8]) -> Self {
        Self {
            phase: ScsiPhase::DataIn,
            req: true,
            input: bytes.iter().copied().collect(),
            ..Self::default()
        }
    }
}

impl ScsiBus for Target {
    fn target(&self) -> ScsiTarget {
        ScsiTarget {
            phase: self.phase,
            req: self.req,
            data: self.input.front().copied(),
        }
    }

    fn drive(&mut self, initiator: ScsiInitiator) {
        if initiator.rst {
            self.phase = ScsiPhase::BusFree;
            self.req = false;
            self.input.clear();
        } else if initiator.ack && !self.initiator.ack && self.req {
            if self.phase.code() & 1 == 0 {
                self.output.push(initiator.data.unwrap());
            } else {
                let _ = self.input.pop_front();
            }
            self.req = false;
        } else if !initiator.ack && self.initiator.ack {
            self.req = self.phase.code() & 1 == 0 || !self.input.is_empty();
        }
        self.initiator = initiator;
    }
}

#[test]
fn pio_manual_lines_phase_mismatch_and_reset_hold() {
    // Official handshake (note 7) and measured reset IRQ hold (U-1725).
    let mut king = King::power_on();
    let mut target = Target::receiving(ScsiPhase::Command);
    reg(&mut king, 0x00, 0x12);
    reg(&mut king, 0x01, 0x07);
    king.settle_scsi(&mut target);
    assert!(target.initiator.sel && target.initiator.atn);
    assert_eq!(target.initiator.data, Some(0x12));
    reg(&mut king, 0x03, 1);
    reg(&mut king, 0x02, 2);
    king.settle_scsi(&mut target);
    assert!(king.irq_level());
    select(&mut king, 4);
    assert_eq!(king.peek_port(4), 0x6a);
    reg(&mut king, 0x01, 0x11);
    king.settle_scsi(&mut target);
    king.settle_scsi(&mut target);
    assert_eq!(target.output, [0x12]);
    assert!(!target.req);
    let mut king = restore(&king);
    king.settle_scsi(&mut target);
    assert_eq!(target.output, [0x12]);
    reg(&mut king, 0x01, 1);
    king.settle_scsi(&mut target);
    assert!(target.req);
    reg(&mut king, 0x01, 0x80);
    king.settle_scsi(&mut target);
    assert_eq!(target.phase, ScsiPhase::BusFree);
    select(&mut king, 7);
    assert_eq!(king.read_port(4), Some(0xff));
    assert!(king.irq_level());
    reg(&mut king, 0x01, 0);
    king.settle_scsi(&mut target);
    select(&mut king, 7);
    assert_eq!(king.read_port(4), Some(0xff));
    assert!(!king.irq_level());
}

#[test]
fn pseudo_dma_receive_latch_and_send_pump_survive_restore() {
    let mut king = King::power_on();
    let mut target = Target::sending(&[0x35, 0xc2]);
    reg(&mut king, 3, 1);
    reg(&mut king, 2, 2);
    reg(&mut king, 7, 0);
    king.pump_scsi_pseudo_dma(&mut target);
    select(&mut king, 6);
    assert_eq!(king.read_port(4), Some(0x35));
    assert!(target.req);
    select(&mut king, 5);
    assert_eq!(king.peek_port(4), 0x48);
    assert_eq!(king.peek_port(6), 0x35);
    let mut king = restore(&king);
    assert_eq!(king.read_port(6), Some(0x35));
    king.settle_scsi(&mut target);
    assert!(!target.req);
    king.pump_scsi_pseudo_dma(&mut target);
    assert!(target.req);
    king.pump_scsi_pseudo_dma(&mut target);
    assert_eq!(king.read_port(6), Some(0xc2));

    reg(&mut king, 2, 0);
    let mut target = Target::receiving(ScsiPhase::DataOut);
    reg(&mut king, 3, 0);
    reg(&mut king, 2, 2);
    reg(&mut king, 1, 1);
    reg(&mut king, 5, 0);
    king.pump_scsi_pseudo_dma(&mut target);
    assert_eq!(king.peek_port(4), 0x48);
    assert!(king.write_port(6, 0xa5));
    let mut king = restore(&king);
    king.pump_scsi_pseudo_dma(&mut target);
    assert_eq!(target.output, [0xa5]);
    assert!(!target.req);
    king.pump_scsi_pseudo_dma(&mut target);
    assert!(target.req);
    king.pump_scsi_pseudo_dma(&mut target);
    assert_eq!(king.peek_port(4), 0x48);
}

#[test]
fn pseudo_dma_sends_a_command_written_ahead_of_drq_and_flags_the_last_byte() {
    let cdb = [0x28, 0x11, 0x22];
    let mut king = King::power_on();
    let mut target = Target::receiving(ScsiPhase::Command);
    reg(&mut king, 2, 2);
    reg(&mut king, 3, 2);
    reg(&mut king, 1, 1);
    reg(&mut king, 5, 0);
    for (index, byte) in cdb.into_iter().enumerate() {
        // No DRQ poll before the first byte.
        assert_eq!(king.peek_port(4) & 0x40 != 0, index != 0);
        assert!(king.write_port(6, u16::from(byte)));
        assert_eq!(king.peek_port(4) & 0x40, 0);
        king = restore(&king);
        for _ in 0..3 {
            king.pump_scsi_pseudo_dma(&mut target);
            if target.output.len() == cdb.len() && !target.req {
                target.phase = ScsiPhase::Status;
            }
        }
        assert_eq!(target.output, cdb[..=index]);
    }
    assert_eq!(target.phase, ScsiPhase::Status);
    king.pump_scsi_pseudo_dma(&mut target);
    assert_ne!(king.peek_port(4) & 0x40, 0);
    reg(&mut king, 2, 0);
    select(&mut king, 5);
    assert_eq!(king.peek_port(4) & 0x40, 0);
}

fn arm_dma(king: &mut King, count: u16, control: u16) {
    reg(king, 0x61, 1);
    reg(king, 0x0f, 1);
    wide(king, 0x09, 3, 0xffff);
    // The count resets to 3FFFF, so both halves are written.
    wide(king, 0x0a, 0, count);
    reg(king, 3, 1);
    reg(king, 2, 2);
    reg(king, 0x0b, control);
    reg(king, 7, 0);
}

#[test]
fn real_dma_restores_low_lane_and_ungranted_word() {
    // Per-byte count per the manual (U-1733), and 17-bit wrap.
    let mut king = King::power_on();
    arm_dma(&mut king, 2, 3);
    let mut target = Target::sending(&[0x12, 0x34]);
    let low = king.service_scsi_dma(&mut target).unwrap();
    assert_eq!(
        (low.initiator, low.lane, low.effect),
        (DmaInitiator::KingScsi, DmaLane::Low, DmaEffect::ScsiAck)
    );
    assert_eq!(low.data, 0x12);
    assert_eq!(king.register_latch(0x0a), 1);

    let mut king = restore(&king);
    assert!(king.service_scsi_dma(&mut target).is_none());
    assert!(target.req);
    assert!(king.service_scsi_dma(&mut target).is_none());
    let address = KramAddress::new(KramPage::One, KramBank::B, 0x1_ffff);
    assert_eq!(king.peek_kram(address), 0xffff);
    assert_eq!(king.read_port(4), None);
    assert!(target.req);

    let mut replay = restore(&king);
    let mut replay_target = target.clone();
    for (king, target) in [(&mut king, &mut target), (&mut replay, &mut replay_target)] {
        let mut writes = Vec::new();
        king.step_with_dma(5, &mut |clock, event| writes.push((clock, event)));
        assert_eq!(writes.len(), 1);
        let (clock, write) = writes[0];
        assert_eq!(clock, 1);
        assert_eq!(
            (write.effect, write.lane),
            (DmaEffect::KramWrite, DmaLane::Word)
        );
        assert_eq!((write.address, write.data), (address, 0x3412));
        assert_eq!(king.peek_kram(address), 0x3412);
        let high = king.service_scsi_dma(target).unwrap();
        assert_eq!(
            (high.lane, high.effect, high.data),
            (DmaLane::High, DmaEffect::ScsiAck, 0x34)
        );
        assert_eq!(king.register_latch(9), 0x2_0000);
        assert_eq!(king.register_latch(0x0a), 0);
        assert_eq!(king.register_latch(0x0b) & 1, 0);
        assert!(king.irq_level());
        select(king, 0x0b);
        assert_eq!(king.read_port(4), Some(1));
        assert!(!king.irq_level());
        assert!(king.service_scsi_dma(target).is_none());
        assert!(!target.req);
    }
}

#[test]
fn zero_count_and_short_phase_do_not_fabricate_dma_end() {
    let mut king = King::power_on();
    arm_dma(&mut king, 0, 0x81);
    let mut target = Target::sending(&[0x12]);
    assert_eq!(king.service_scsi_dma(&mut target).unwrap().data, 0xed);
    assert_eq!(king.register_latch(0x0a), 0x3_ffff);
    assert!(king.service_scsi_dma(&mut target).is_none());
    target.phase = ScsiPhase::Status;
    target.req = true;
    assert!(king.service_scsi_dma(&mut target).is_none());
    assert!(king.irq_level());
    select(&mut king, 0x0b);
    assert_eq!(king.read_port(4), Some(0));
    assert!(king.irq_level());
    select(&mut king, 7);
    assert_eq!(king.read_port(4), Some(0xff));
    assert!(!king.irq_level());
}

#[test]
fn sound_word_owner_and_inclusive_end_survive_a_pending_grant() {
    // SoundBox note 3 one-word vector; channel one independently repeats.
    let mut king = King::power_on();
    reg(&mut king, 0x61, 1);
    reg(&mut king, 0x0f, 0x100);
    put(&mut king, 1, 1, 0, 0x3210);
    put(&mut king, 1, 0, 0, 0x7654);
    reg(&mut king, 0x58, 0x200);
    wide(&mut king, 0x59, 2, 0);
    reg(&mut king, 0x51, 2);
    reg(&mut king, 0x52, 1);
    reg(&mut king, 0x50, 3);
    assert!(king.request_sound_word(SoundChannel::Zero));
    assert!(!king.request_sound_word(SoundChannel::One));
    let mut king = restore(&king);
    king.step(5);
    assert_eq!(king.take_sound_word(SoundChannel::One), None);
    assert_eq!(king.take_sound_word(SoundChannel::Zero), Some(0x3210));
    assert_eq!(king.register_latch(0x50), 2);
    assert!(!king.request_sound_word(SoundChannel::Zero));
    assert!(king.irq_level());
    for _ in 0..2 {
        assert!(king.request_sound_word(SoundChannel::One));
        king.step(5);
        assert_eq!(king.take_sound_word(SoundChannel::One), Some(0x7654));
    }
    select(&mut king, 0x53);
    assert_eq!(king.read_port(4), Some(5));
    assert!(!king.irq_level());
}

#[derive(Clone, Default)]
struct Decoder {
    starts: u8,
    strips: u8,
    window: u8,
    budget: u8,
    bytes: Vec<u8>,
}

impl RainbowPort for Decoder {
    fn advance_raster(&mut self) {
        self.window = self.window.saturating_sub(1);
    }

    fn begin_transfer(&mut self) -> bool {
        assert_eq!(self.window, 0);
        self.starts += 1;
        true
    }

    fn begin_strip(&mut self) -> bool {
        assert_eq!(self.window, 0);
        self.window = 16;
        self.strips += 1;
        self.budget = if self.strips == 1 { 1 } else { 3 };
        true
    }

    fn wants_byte(&self) -> bool {
        self.budget != 0
    }

    fn push_byte(&mut self, byte: u8) -> bool {
        self.budget -= 1;
        self.bytes.push(byte);
        true
    }
}

#[test]
fn rainbow_wraps_within_the_latched_page_and_carries_high_lane_to_next_strip() {
    let mut king = King::power_on();
    let mut decoder = Decoder::default();
    reg(&mut king, 0x61, 1);
    reg(&mut king, 0x0f, 0x1000);
    put(&mut king, 1, 1, 0x1_ffff, 0x3412);
    put(&mut king, 1, 1, 0, 0x7856);
    wide(&mut king, 0x41, 3, 0xffff);
    reg(&mut king, 0x42, 262);
    reg(&mut king, 0x43, 2);
    reg(&mut king, 0x40, 1);
    king.rainbow_raster(262, &mut decoder);
    assert_eq!(decoder.strips, 0);
    king.rainbow_raster(0, &mut decoder);
    king.step(5);
    king.service_rainbow(&mut decoder);
    assert_eq!(decoder.bytes, [0x12]);

    let mut king = restore(&king);
    reg(&mut king, 0x0f, 0);
    wide(&mut king, 0x41, 0, 1);
    reg(&mut king, 0x43, 1);
    for raster in 1..16 {
        king.rainbow_raster(raster, &mut decoder);
    }
    assert_eq!(decoder.strips, 1);
    king.rainbow_raster(16, &mut decoder);
    king.step(5);
    king.service_rainbow(&mut decoder);
    assert_eq!(decoder.bytes, [0x12, 0x34, 0x56, 0x78]);
    assert_eq!((decoder.starts, decoder.strips), (1, 2));

    reg(&mut king, 0x40, 0);
    for raster in 17..=32 {
        king.rainbow_raster(raster, &mut decoder);
    }
    assert_eq!(decoder.window, 0);
    assert_eq!(decoder.strips, 2);
}

#[test]
fn sound_next_pointer_half_and_end_precedence() {
    let mut king = King::power_on();
    reg(&mut king, 0x59, 64);
    reg(&mut king, 0x5a, 1);
    reg(&mut king, 0x51, 4);
    reg(&mut king, 0x50, 1);
    for _ in 0..63 {
        assert!(king.request_sound_word(SoundChannel::Zero));
        king.step(4);
        assert!(king.take_sound_word(SoundChannel::Zero).is_some());
    }
    assert!(!king.irq_level());
    let mut coincident = restore(&king);
    reg(&mut coincident, 0x59, 63);
    for chip in [&mut king, &mut coincident] {
        assert!(chip.request_sound_word(SoundChannel::Zero));
        chip.step(4);
        assert!(chip.take_sound_word(SoundChannel::Zero).is_some());
        select(chip, 0x53);
    }
    assert!(king.irq_level());
    assert_eq!(king.read_port(4), Some(2));
    assert!(!coincident.irq_level());
    assert_eq!(coincident.read_port(4), Some(1));
}
