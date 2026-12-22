// SPDX-License-Identifier: MPL-2.0

use super::*;
use top_core::a7800::SallyProposal;

fn strobe(address: u16, direction: SallyDirection, kind: SallyAccessKind) -> GuestStrobe {
    GuestStrobe {
        proposal: SallyProposal {
            id: 0,
            logical_address: address,
            pin_address: address,
            direction,
            kind,
            logical_sync: kind == SallyAccessKind::Opcode,
            pin_sync: Some(kind == SallyAccessKind::Opcode),
            hold_eligible: direction == SallyDirection::Read,
        },
        value: match direction {
            SallyDirection::Read => 0x12,
            SallyDirection::Write(value) => value,
        },
        ram: None,
        bios_opcode: false,
        ntsc_fallback: false,
        locked_inptctrl: None,
        active_ctrl: None,
        bank: None,
        pokey: None,
    }
}

fn cpu(collector: &mut Collector, at: u64, strobe: GuestStrobe) {
    collector.record(BoardEvent::Guest {
        at,
        event: GuestBoardEvent::Cpu(strobe),
    });
}

#[test]
fn guest_ram_reads_require_coverage_and_replay_rewinds_writes_and_findings() {
    let mut capture = Collector::default();
    let mut write = strobe(0x40, SallyDirection::Write(0), SallyAccessKind::DataWrite);
    let mut read = strobe(0x2040, SallyDirection::Read, SallyAccessKind::DataRead);
    write.ram = Some(GuestRam::Board(0x840));
    read.ram = write.ram;

    cpu(&mut capture, 1, read);
    capture.set_enabled(true, Time::a7800(64));
    cpu(&mut capture, 70, read);
    assert!(capture.found.is_empty());
    assert!(!capture.ram_armed);

    capture.restart(true);
    let mark = capture.mark();
    cpu(&mut capture, 10, write);
    capture.clear(Time::a7800(20));
    cpu(&mut capture, 30, read);
    assert!(capture.found.is_empty());

    capture.rewind(&mark);
    cpu(&mut capture, 30, read);
    let found = capture.found[0];
    assert_eq!(found.kind, Kind::A7800UninitialisedRam);
    assert_eq!(found.address, 0x2040);

    capture.rewind(&mark);
    cpu(&mut capture, 30, read);
    assert_eq!(&capture.found, &[found]);

    capture.restart(false);
    cpu(&mut capture, 30, read);
    assert!(capture.found.is_empty());
}

#[test]
fn guest_dma_rules_use_maria_source_and_keep_the_retained_pass() {
    let mut capture = Collector::default();
    capture.set_enabled(true, Time::a7800(100));
    let mark = capture.mark();
    let unmapped = BoardEvent::Guest {
        at: 110,
        event: GuestBoardEvent::Dma {
            address: 0x0020,
            value: 0,
            ram: None,
            mapped_storage: false,
            kind: MariaFetchKind::Header,
        },
    };
    capture.record(unmapped);
    capture.rewind(&mark);
    assert!(capture.found.is_empty());
    capture.record(unmapped);
    assert_eq!(capture.found[0].kind, Kind::A7800MariaFetchUnmapped);
    assert_eq!(capture.found[0].cpu, Cpu::MariaDma);
    assert_eq!(capture.found[0].address, 0x0020);

    for (cutoff, kind) in [
        (MariaCutoff::Header, Kind::A7800MariaListOverrun),
        (MariaCutoff::Graphics, Kind::A7800MariaObjectTruncated),
    ] {
        capture.record(unmapped);
        capture.record(BoardEvent::DmaComplete {
            at: 110,
            pass: top_core::a7800::MariaDmaPass {
                request_dot: 500,
                charged_dots: 431,
                release_dot: 928,
                cutoff,
                dli: false,
            },
        });
        assert_eq!(capture.found.last().unwrap().kind, kind);
        assert_eq!(capture.found.last().unwrap().cpu, Cpu::MariaDma);
    }
}

#[test]
fn guest_dli_ignores_rti_from_nested_irq_until_the_dli_returns() {
    let mut capture = Collector::default();
    capture.set_enabled(true, Time::a7800(100));
    let mut record = |at, event| capture.record(BoardEvent::Guest { at, event });
    record(110, GuestBoardEvent::InterruptEntered { nmi: true });
    record(120, GuestBoardEvent::InterruptEntered { nmi: false });
    record(130, GuestBoardEvent::InterruptReturned);
    record(
        140,
        GuestBoardEvent::Dli {
            prior_pending: false,
        },
    );
    record(150, GuestBoardEvent::InterruptReturned);
    record(
        160,
        GuestBoardEvent::Dli {
            prior_pending: false,
        },
    );
    assert_eq!(capture.found.len(), 1);
    assert_eq!(capture.found[0].at, 140);
    assert_eq!(capture.found[0].kind, Kind::A7800DliOverlap);
}

#[test]
fn guest_cpu_rules_require_an_effect_and_pokey_must_remain_in_init() {
    let mut capture = Collector::default();
    capture.set_enabled(true, Time::a7800(100));
    let store = |address, byte| {
        strobe(
            address,
            SallyDirection::Write(byte),
            SallyAccessKind::DataWrite,
        )
    };
    let mut ctrl = store(0x3c, 0x41);
    ctrl.active_ctrl = Some((0x40, false));
    cpu(&mut capture, 110, ctrl);
    let mut locked = store(1, 0x0d);
    locked.locked_inptctrl = Some(7);
    cpu(&mut capture, 120, locked);
    let mut bank = store(0x8001, 3);
    bank.bank = Some((1, 3, false));
    cpu(&mut capture, 130, bank);
    bank.bank = Some((3, 4, true));
    cpu(&mut capture, 140, bank);
    capture.record(BoardEvent::Guest {
        at: 150,
        event: GuestBoardEvent::Jam {
            pc: 0x8010,
            opcode: 0x02,
        },
    });

    let mut audio = store(0x4001, 0xa2);
    audio.pokey = Some((0, Some(0xa2)));
    cpu(&mut capture, 160, audio);
    capture.pokey_boundary(200);
    let mut init = store(0x400f, 3);
    init.pokey = Some((0, None));
    cpu(&mut capture, 210, init);
    capture.pokey_boundary(300);
    assert_eq!(capture.found.len(), 4);
    cpu(&mut capture, 310, audio);
    capture.pokey_boundary(400);
    capture.pokey_boundary(500);
    assert_eq!(
        capture.found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [
            Kind::A7800ModeChangeDuringDma,
            Kind::A7800LockedInptctrlWrite,
            Kind::A7800DummyBankSwitch,
            Kind::A7800SallyJam,
            Kind::A7800PokeyHeldInInit,
        ]
    );
    assert_eq!(capture.found[2].at, 140);
    assert_eq!(capture.found[4].at, 500);
}

#[test]
fn guest_bios_fallback_requires_the_strobed_instruction_to_come_from_bios() {
    let mut capture = Collector::default();
    capture.set_enabled(true, Time::a7800(100));
    let mut opcode = strobe(0xf020, SallyDirection::Read, SallyAccessKind::Opcode);
    let mut fallback = strobe(8, SallyDirection::Write(0xfd), SallyAccessKind::DataWrite);
    fallback.ntsc_fallback = true;
    cpu(&mut capture, 110, opcode);
    cpu(&mut capture, 120, fallback);
    assert!(capture.found.is_empty());
    opcode.bios_opcode = true;
    cpu(&mut capture, 130, opcode);
    cpu(&mut capture, 140, fallback);
    assert_eq!(capture.found[0].kind, Kind::A7800BiosFallback);
    assert_eq!(capture.found[0].at, 140);
}
