// SPDX-License-Identifier: MPL-2.0
use super::*;

const START: Position = Position {
    frame: 0,
    scanline: 8,
    cycle: 1,
};

fn capture() -> Capture {
    Capture::new(true, Vec::from([(0x4ff6, 0x4ff9)]), false)
}

fn event(capture: &mut Capture, position: Position, detail: Detail) {
    capture.event(Event {
        detail,
        ..event_at(position, 0)
    });
}

fn read(capture: &mut Capture, owner: Owner, address: u16, value: u8, cycle: u8) {
    event(
        capture,
        Position { cycle, ..START },
        Detail::Read {
            owner,
            address,
            value,
        },
    );
}

fn write(capture: &mut Capture, address: u16, value: u8, register: Option<(Chip, u8)>) {
    event(
        capture,
        START,
        Detail::Write {
            address,
            register,
            value,
        },
    );
}

fn context(role: Option<AccessRole>, irqst: u8, allpot: u8) -> Context<impl Fn(u16) -> u8> {
    Context {
        position: START,
        registers: [0; 6],
        peek: move |address| if address == 0xe80e { irqst } else { allpot },
        interrupt: None,
        returning: false,
        access_role: role,
        backing: None,
        window: None,
        ignored_write: None,
    }
}

fn cpu(
    capture: &mut Capture,
    role: AccessRole,
    kind: CycleKind,
    address: u16,
    value: u8,
    allpot: u8,
) {
    let transfer = ProbeEvent::After {
        master: 0,
        addr: address.into(),
        size: top_core::Size::Byte,
        pc: None,
        data: value.into(),
        kind,
        at: 0,
    };
    capture.probe(&transfer, &context(Some(role), 0xff, allpot), None);
}

fn opcode(capture: &mut Capture, value: u8) {
    cpu(
        capture,
        AccessRole::Opcode,
        CycleKind::Fetch,
        0x4000,
        value,
        0,
    );
}

fn entry(capture: &mut Capture, source: Interrupt, irqst: u8) {
    let mut ctx = context(None, irqst, 0);
    ctx.registers[4] = 0xfc;
    capture.probe(
        &ProbeEvent::HandlerEntry {
            master: 0,
            pc: 0xfc00,
            at: 0,
        },
        &ctx,
        Some(source),
    );
}

fn rti(capture: &mut Capture) {
    opcode(capture, 0x40);
    let mut ctx = context(None, 0xff, 0);
    ctx.returning = true;
    ctx.registers[4] = 0xff;
    capture.probe(&ProbeEvent::InsnEnd { master: 0, at: 0 }, &ctx, None);
}

fn found(capture: &Capture, kind: Kind, expected: bool) {
    assert_eq!(
        capture.found.iter().any(|finding| finding.kind == kind),
        expected,
        "{kind:?}"
    );
}

#[test]
fn list_wrap_requires_sequential_reads() {
    for jump in [false, true] {
        let mut c = capture();
        if jump {
            read(&mut c, Owner::DisplayList, 0x13fd, 0x01, 1);
            read(&mut c, Owner::DisplayList, 0x13fe, 0, 6);
            read(&mut c, Owner::DisplayList, 0x13ff, 0x10, 7);
        } else {
            read(&mut c, Owner::DisplayList, 0x13ff, 0, 1);
        }
        read(&mut c, Owner::DisplayList, 0x1000, 0, 1);
        found(&c, Kind::A5200ListWrap, !jump);
    }
}

#[test]
fn screen_wrap_requires_no_lms_between_reads() {
    for lms in [false, true] {
        let mut c = capture();
        read(&mut c, Owner::CharacterName, 0x2fff, 0, 12);
        if lms {
            read(&mut c, Owner::Lms, 0x1001, 0, 6);
            read(&mut c, Owner::Lms, 0x1002, 0x20, 7);
        }
        read(&mut c, Owner::Playfield, 0x2000, 0, 13);
        found(&c, Kind::A5200ScreenWrap, !lms);
    }
}

#[test]
fn base_alignment_follows_resolution_and_character_mode() {
    for ignored in [false, true] {
        let mut pm = capture();
        write(
            &mut pm,
            0xd400,
            if ignored { 0x10 } else { 0 },
            Some((Chip::Antic, 0)),
        );
        write(&mut pm, 0xd407, 0x44, Some((Chip::Antic, 7)));
        found(&pm, Kind::A5200BaseBits, ignored);

        let mut ch = capture();
        read(
            &mut ch,
            Owner::DisplayList,
            0x1200,
            if ignored { 2 } else { 6 },
            1,
        );
        write(&mut ch, 0xd409, 0x42, Some((Chip::Antic, 9)));
        found(&ch, Kind::A5200BaseBits, ignored);
    }
}

#[test]
fn interrupts_overrun_only_while_active() {
    for returns in [false, true] {
        let mut dli = capture();
        entry(&mut dli, Interrupt::Dli, 0xff);
        if returns {
            rti(&mut dli);
        }
        event(
            &mut dli,
            START,
            Detail::NmiEdge {
                source: Interrupt::Dli,
                already_pending: false,
            },
        );
        found(&dli, Kind::A5200DliOverlap, !returns);

        let mut vbi = capture();
        entry(&mut vbi, Interrupt::Vbi, 0xff);
        if returns {
            rti(&mut vbi);
        }
        event(
            &mut vbi,
            Position {
                frame: 1,
                scanline: 248,
                cycle: 0,
            },
            Detail::Slot { owner: Owner::Idle },
        );
        found(&vbi, Kind::A5200VbiOverrun, !returns);
    }
}

#[test]
fn hardware_dispatch_requires_both_ram_vector_bytes() {
    for initialised in [false, true] {
        let mut c = capture();
        write(&mut c, 0x0206, 0, None);
        if initialised {
            write(&mut c, 0x0207, 0x40, None);
        }
        entry(&mut c, Interrupt::Dli, 0xff);
        opcode(&mut c, 0x6c);
        cpu(
            &mut c,
            AccessRole::Operand,
            CycleKind::Read,
            0x4001,
            0x06,
            0,
        );
        cpu(
            &mut c,
            AccessRole::Operand,
            CycleKind::Read,
            0x4002,
            0x02,
            0,
        );
        cpu(&mut c, AccessRole::Data, CycleKind::Read, 0x0206, 0, 0);
        cpu(&mut c, AccessRole::Data, CycleKind::Read, 0x0207, 0x40, 0);
        found(&c, Kind::A5200UnwrittenVector, !initialised);
        found(&c, Kind::A5200UninitialisedRam, false);
    }
}

#[test]
fn acknowledging_a_pokey_irq_breaks_the_streak() {
    for ack in [false, true] {
        let mut c = capture();
        write(&mut c, 0xe80e, 1, Some((Chip::Pokey, 14)));
        for _ in 0..3 {
            entry(&mut c, Interrupt::Pokey, 0xfe);
            if ack {
                write(&mut c, 0xe80e, 0, Some((Chip::Pokey, 14)));
                write(&mut c, 0xe80e, 1, Some((Chip::Pokey, 14)));
            }
        }
        found(&c, Kind::A5200IrqStorm, !ack);
    }
}

#[test]
fn early_direct_pot_read_checks_the_channel_and_scan_owner() {
    for (pc, allpot, expected) in [(0x4000, 2, true), (0x4000, 1, false), (0xf800, 2, false)] {
        let mut c = capture();
        cpu(&mut c, AccessRole::Opcode, CycleKind::Fetch, pc, 0x8d, 0);
        write(&mut c, 0xefab, 0, Some((Chip::Pokey, 11)));
        cpu(&mut c, AccessRole::Data, CycleKind::Read, 0xe8a1, 0, allpot);
        found(&c, Kind::A5200EarlyPot, expected);
    }
}

#[test]
fn ram_rule_requires_cold_history_and_a_purposeful_read() {
    for (written, role, expected) in [
        (false, AccessRole::Data, true),
        (true, AccessRole::Data, false),
        (false, AccessRole::Dummy, false),
    ] {
        let mut c = capture();
        if written {
            write(&mut c, 0x3fff, 0, None);
        }
        cpu(&mut c, role, CycleKind::Read, 0x3fff, 0, 0);
        found(&c, Kind::A5200UninitialisedRam, expected);
    }
    let mut c = Capture::new(false, Vec::new(), false);
    cpu(&mut c, AccessRole::Data, CycleKind::Read, 0x3fff, 0, 0);
    found(&c, Kind::A5200UninitialisedRam, false);
}

#[test]
fn stack_wrap_alone_is_legal_but_overwriting_a_live_byte_is_not() {
    for pull in [false, true] {
        let mut c = capture();
        for n in 0u8..=255 {
            cpu(
                &mut c,
                AccessRole::StackPush,
                CycleKind::Write,
                0x100 + u16::from(1u8.wrapping_sub(n)),
                0,
                0,
            );
        }
        found(&c, Kind::A5200StackOverflow, false);
        if pull {
            cpu(&mut c, AccessRole::StackPull, CycleKind::Read, 0x102, 0, 0);
        }
        cpu(
            &mut c,
            AccessRole::StackPush,
            CycleKind::Write,
            if pull { 0x102 } else { 0x101 },
            0,
            0,
        );
        found(&c, Kind::A5200StackOverflow, !pull);
    }
}

#[test]
fn jam_requires_an_opcode_fetch() {
    for role in [AccessRole::Opcode, AccessRole::Dummy] {
        let mut c = capture();
        cpu(&mut c, role, CycleKind::Fetch, 0x4000, 0x02, 0);
        found(&c, Kind::A5200Jam, role == AccessRole::Opcode);
    }
}

#[test]
fn indexed_hotspot_requires_a_bank_change_and_an_outside_base() {
    for (base, switches, expected) in [
        (0xf5, true, true),
        (0xf6, true, false),
        (0xf5, false, false),
    ] {
        let mut c = capture();
        opcode(&mut c, 0x9d);
        cpu(
            &mut c,
            AccessRole::Operand,
            CycleKind::Read,
            0x4001,
            base,
            0,
        );
        cpu(
            &mut c,
            AccessRole::Operand,
            CycleKind::Read,
            0x4002,
            0x4f,
            0,
        );
        write(&mut c, 0x4ff7, 0, None);
        if switches {
            event(
                &mut c,
                START,
                Detail::Bank {
                    address: 0x4ff7,
                    before: [0, 0],
                    after: [1, 0],
                },
            );
        }
        cpu(&mut c, AccessRole::Data, CycleKind::Write, 0x4ff7, 0, 0);
        found(&c, Kind::A5200HotspotWrite, expected);
    }
}

#[test]
fn speculative_pass_does_not_publish_or_latch_a_finding() {
    use top_core::{Observer, Rewind};
    let mut observer = super::super::observe::A5200SharedObserver {
        faults: Some(Box::new(capture())),
        ..Default::default()
    };
    let mark = observer.mark();
    let before = Event {
        detail: Detail::Read {
            owner: Owner::DisplayList,
            address: 0x13ff,
            value: 0,
        },
        ..event_at(START, 0)
    };
    let after = Event {
        detail: Detail::Read {
            owner: Owner::DisplayList,
            address: 0x1000,
            value: 0,
        },
        ..event_at(START, 4)
    };
    observer.a5200_event(before);
    observer.a5200_event(after);
    found(
        observer.faults.as_deref().unwrap(),
        Kind::A5200ListWrap,
        true,
    );
    observer.rewind(&mark);
    observer.a5200_event(after);
    found(
        observer.faults.as_deref().unwrap(),
        Kind::A5200ListWrap,
        false,
    );
    observer.a5200_event(before);
    observer.a5200_event(after);
    found(
        observer.faults.as_deref().unwrap(),
        Kind::A5200ListWrap,
        true,
    );
}
