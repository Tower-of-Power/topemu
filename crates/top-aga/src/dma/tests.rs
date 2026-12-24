// SPDX-License-Identifier: MPL-2.0
//! Synthetic Paula request masks driven through Alice's slot allocator.

use super::{Dma, Reg, Requests, Slot};
use crate::slot::{AUD0EN, Allocator, DMAEN, DSKEN, Owner};

const ALL: u16 = DMAEN | DSKEN | 0x0F;

#[test]
fn each_audio_channel_uses_its_own_slot_and_data_register() {
    let mut dma = Dma {
        audio_pointer: [0x100, 0x200, 0x300, 0x400],
        ..Dma::default()
    };
    dma.latch_line(0x0F, 0, 0);
    let mut arbiter = Allocator::default();
    for (clock, channel, address, reg) in [
        (0x0D, 0, 0x100, Reg::AUD0DAT),
        (0x0F, 1, 0x200, Reg::AUD1DAT),
        (0x11, 2, 0x300, Reg::AUD2DAT),
        (0x13, 3, 0x400, Reg::AUD3DAT),
    ] {
        let slot = Slot::short(clock);
        assert_eq!(
            arbiter.grant(slot, ALL, dma.requests(Requests::default())),
            Owner::Audio(channel)
        );
        assert_eq!(dma.fetch_audio(channel), Some((address, reg)));
        assert_eq!(dma.fetch_audio(channel), None);
    }
    assert_eq!(dma.audio_pointer, [0x102, 0x202, 0x302, 0x402]);
    assert_eq!(dma.fetch_audio(4), None);
    assert_eq!(dma.fetch_audio(u8::MAX), None);
}

#[test]
fn an_audio_restart_reloads_after_the_word_at_the_old_pointer() {
    let mut dma = Dma::default();
    assert!(dma.write(Reg::AUD2LCH, 0xFFFF));
    assert!(dma.write(Reg::AUD2LCL, 0xFFFF));
    assert!(!dma.write(Reg::AUD2DAT, 0xAAAA));
    assert!(!dma.write(Reg::AUD2LEN, 0x0002));
    assert_eq!(dma.audio_location[2], 0x1F_FFFE);
    assert_eq!(dma.audio_pointer[2], 0);

    // The first request returns the old pointer and reloads the start.
    dma.latch_line(0b0100, 0b0100, 0);
    assert_eq!(dma.fetch_audio(2), Some((0, Reg::AUD2DAT)));
    assert_eq!(dma.audio_pointer[2], 0x1F_FFFE);

    dma.latch_line(0b0100, 0, 0);
    assert!(dma.write(Reg::AUD2LCL, 0x1235));
    assert_eq!(dma.fetch_audio(2), Some((0x1F_FFFE, Reg::AUD2DAT)));
    assert_eq!(dma.audio_pointer[2], 0);

    dma.latch_line(0b0100, 0b0100, 0);
    assert_eq!(dma.fetch_audio(2), Some((0, Reg::AUD2DAT)));
    assert_eq!(dma.audio_pointer[2], 0x1F_1234);
    assert_eq!(dma.audio_pointer[0], 0);
}

#[test]
fn the_dma_enables_gate_slots_without_altering_pointers() {
    let mut dma = Dma::default();
    let mut arbiter = Allocator::default();
    dma.latch_line(0x0F, 0x0F, 0x07);
    for (slot, enabled, expected) in [
        (0x07, DSKEN, Owner::Disk),
        (0x09, DSKEN, Owner::Disk),
        (0x0B, DSKEN, Owner::Disk),
        (0x0D, AUD0EN, Owner::Audio(0)),
        (0x0F, AUD0EN << 1, Owner::Audio(1)),
        (0x11, AUD0EN << 2, Owner::Audio(2)),
        (0x13, AUD0EN << 3, Owner::Audio(3)),
    ] {
        let requests = dma.requests(Requests {
            processor: true,
            ..Requests::default()
        });
        for control in [enabled, DMAEN, ALL & !enabled] {
            assert_eq!(
                arbiter.grant(Slot::short(slot), control, requests),
                Owner::Processor
            );
        }
        assert_eq!(
            arbiter.grant(Slot::short(slot), DMAEN | enabled, requests),
            expected
        );
    }
    assert_eq!(dma.audio_pointer, [0; 4]);
    assert_eq!(dma.disk_pointer, 0);
    dma.latch_line(0, 0x0F, 0);
    assert_eq!(dma.requests(Requests::default()), Requests::default());
    assert_eq!(dma.audio_restarts, 0);
}

#[test]
fn disk_read_masks_keep_their_slot_positions_and_advance_one_pointer() {
    let mut dma = Dma::default();
    assert!(dma.write(Reg::DSKPTH, 0xFFFF));
    assert!(dma.write(Reg::DSKPTL, 0xFFFD));
    assert!(!dma.write(Reg::DSKLEN, 0x8002));
    let mut arbiter = Allocator::default();
    for (mask, expected) in [
        (0b100, [None, None, Some(0x1F_FFFC)]),
        (0b110, [None, Some(0x1F_FFFE), Some(0)]),
        (0b111, [Some(2), Some(4), Some(6)]),
    ] {
        dma.latch_line(0, 0, mask);
        for (clock, address) in [0x07, 0x09, 0x0B].into_iter().zip(expected) {
            let slot = Slot::short(clock);
            let owner = arbiter.grant(
                slot,
                ALL,
                dma.requests(Requests {
                    processor: true,
                    ..Requests::default()
                }),
            );
            if owner == Owner::Disk {
                assert_eq!(dma.disk_address(slot), address);
                assert_eq!(dma.disk_address(slot), None);
            } else {
                assert_eq!((owner, address), (Owner::Processor, None));
            }
        }
        assert_eq!(dma.requests(Requests::default()).disk, 0);
    }
    assert_eq!(dma.disk_pointer, 8);
}

#[test]
fn disk_address_changes_on_a_pointer_write_or_a_transferred_word() {
    let mut dma = Dma::default();
    dma.latch_line(0, 0, 0b101);
    assert!(dma.write(Reg::DSKPTL, 0x1000));
    assert_eq!(dma.disk_address(Slot::short(0x05)), None);
    // If Paula fails to deliver a word for $07, the caller leaves the pointer.
    assert_eq!(dma.disk_address(Slot::short(0x09)), None);
    assert_eq!(dma.disk_pointer, 0x1000);
    // The following register write occupies $0A, one slot before disk DMA.
    assert!(dma.write(Reg::DSKPTL, 0x2001));
    assert_eq!(dma.disk_address(Slot::short(0x0B)), Some(0x2000));
    assert_eq!(dma.disk_pointer, 0x2002);
}
