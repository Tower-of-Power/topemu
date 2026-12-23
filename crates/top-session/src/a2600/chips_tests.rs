// SPDX-License-Identifier: MPL-2.0
//! The chip snapshot against scripted programs (M-A26 DBG-2). Each program
//! writes registers, idles a few cycles so that every write has taken effect,
//! and stops on a rule at a known instruction. The view must show what the
//! program wrote, and what a read through the bus would return.

use alloc::vec;
use top_core::a2600::A2600Ext;
use top_host_api::{A2600Object, A2600Source, A2600Waveform, DebugError, Probe};

use super::{
    A2600Session,
    tests::{Asm, boot, execute, go},
};
use crate::{IntegrityClaim, debug::a2600::BUS};

const PROLOGUE: [u8; 5] = [0x78, 0xd8, 0xa2, 0xff, 0x9a]; // SEI CLD LDX #$FF TXS

fn store(program: &mut Asm, register: u8, value: u8) {
    program.raw(&[0xa9, value, 0x85, register]); // LDA #value, STA register
}

fn store_at(program: &mut Asm, address: u16, value: u8) {
    let [low, high] = address.to_le_bytes();
    program.raw(&[0xa9, value, 0x8d, low, high]); // LDA #value, STA address
}

/// Run `program` to a stop on the instruction after eight idle cycles.
fn stopped_after(mut program: Asm) -> A2600Session {
    program.raw(&[0xea; 4]);
    let end = 0xf000 + u32::try_from(program.at()).unwrap();
    program.raw(&[0x02]);
    let mut session = boot(program.image());
    session.set_rule(execute(end)).unwrap();
    let stop = go(&mut session);
    assert_eq!(stop.stops.len(), 1);
    session
}

fn read(session: &A2600Session, address: u64) -> u8 {
    let mut byte = [0];
    session.peek(BUS, address, &mut byte).unwrap();
    byte[0]
}

#[test]
fn the_tia_view_reports_what_the_program_wrote() {
    let mut program = Asm(PROLOGUE.to_vec());
    store(&mut program, 0x04, 0x13); // NUSIZ0: missile width 2, three close copies
    store(&mut program, 0x05, 0x25); // NUSIZ1: missile width 4, double size
    for (register, value) in [(0x06, 0x4e), (0x07, 0x9a), (0x08, 0x1c), (0x09, 0x02)] {
        store(&mut program, register, value); // COLUP0, COLUP1, COLUPF, COLUBK
    }
    store(&mut program, 0x0a, 0x35); // CTRLPF: reflect, priority, ball width 8
    store(&mut program, 0x0b, 0x08); // REFP0
    for (register, value) in [(0x0d, 0xa0), (0x0e, 0x55), (0x0f, 0xaa)] {
        store(&mut program, register, value); // PF0, PF1, PF2
    }
    // GRP0, GRP1, GRP0: each write moves the other player's graphics to its
    // delayed copy.
    for (register, value) in [(0x1b, 0x3c), (0x1c, 0xc3), (0x1b, 0x18)] {
        store(&mut program, register, value);
    }
    store(&mut program, 0x25, 0x01); // VDELP0
    store(&mut program, 0x27, 0x01); // VDELBL
    store(&mut program, 0x1d, 0x02); // ENAM0
    store(&mut program, 0x1f, 0x02); // ENABL
    store(&mut program, 0x28, 0x02); // RESMP0
    for (register, value) in [
        (0x20, 0x70),
        (0x21, 0x90),
        (0x22, 0xf0),
        (0x23, 0x10),
        (0x24, 0x80),
    ] {
        store(&mut program, register, value); // HMP0, HMP1, HMM0, HMM1, HMBL
    }
    let session = stopped_after(program);
    let view = session.a2600_view().unwrap();
    let tia = view.tia;

    assert_eq!(tia.nusiz, [0x13, 0x25]);
    assert_eq!(tia.colours, [0x4e, 0x9a, 0x1c, 0x02]);
    assert_eq!(tia.control, 0x35);
    assert_eq!(tia.playfield, [0xa0, 0x55, 0xaa]);

    let [p0, p1] = tia.players;
    assert_eq!((p0.pattern, p1.pattern), (3, 5));
    assert_eq!(p0.pattern_name(), "Three copies, close");
    assert_eq!(p1.pattern_name(), "One copy, double size");
    // Both players are idle when NUSIZ changes, so the size follows at once.
    assert_eq!((p0.scale, p1.scale), (1, 2));
    assert_eq!((p0.graphics, p0.delayed_graphics), (0x18, 0x3c));
    assert_eq!((p1.graphics, p1.delayed_graphics), (0xc3, 0xc3));
    assert_eq!((p0.delayed, p1.delayed), (true, false));
    assert_eq!((p0.drawn_graphics(), p1.drawn_graphics()), (0x3c, 0xc3));
    assert_eq!((p0.reflect, p1.reflect), (true, false));

    let [m0, m1] = tia.missiles;
    assert_eq!((m0.width, m1.width), (2, 4));
    assert_eq!((m0.enabled, m1.enabled), (true, false));
    assert_eq!((m0.locked, m1.locked), (true, false));

    let ball = tia.ball;
    assert_eq!(ball.width, 8);
    assert!(ball.enabled && ball.delayed);
    // ENABL was written after GRP1, so the delayed copy is still clear.
    assert!(!ball.delayed_enabled && !ball.drawn_enabled());

    let objects = [p0.object, p1.object, m0.object, m1.object, ball.object];
    assert_eq!(objects.map(|object| object.motion), [7, 9, 15, 1, 8]);
    assert_eq!(objects.map(A2600Object::motion_left), [7, -7, -1, 1, -8]);
    // No HMOVE ran, so nothing is moving, and no write is in flight.
    assert!(objects.iter().all(|object| !object.moving));
    assert_eq!(tia.hmove_step, 0);
    assert!(!tia.hmove_on_line);
    assert_eq!(tia.queued, [None, None]);
}

#[test]
fn the_audio_view_reports_both_channels_and_their_pitch() {
    let mut program = Asm(PROLOGUE.to_vec());
    for (register, value) in [
        (0x15, 0x04), // AUDC0: divide by two
        (0x16, 0x0c), // AUDC1: divide by six
        (0x17, 0x0f), // AUDF0
        (0x18, 0x00), // AUDF1
        (0x19, 0x0a), // AUDV0
        (0x1a, 0x05), // AUDV1
    ] {
        store(&mut program, register, value);
    }
    let session = stopped_after(program);
    let sound = session.a2600_view().unwrap().sound;
    let [first, second] = sound.channels;

    assert_eq!((first.control, first.frequency, first.volume), (4, 15, 10));
    assert_eq!(
        (second.control, second.frequency, second.volume),
        (12, 0, 5)
    );
    assert_eq!(first.waveform(), A2600Waveform::Tone { shifts: 2 });
    assert_eq!(second.waveform(), A2600Waveform::Tone { shifts: 6 });
    assert!(first.divider < 32 && second.divider < 32);
    assert!(first.shift4 < 16 && second.shift5 < 32);
    // Two output shifts per 228 colour clocks: about 31.4 kHz on NTSC, a little
    // less on the other standards.
    assert!((31_000_000..=31_500_000).contains(&sound.shift_millihertz));
    assert_eq!(
        first.pitch_millihertz(sound.shift_millihertz),
        Some(sound.shift_millihertz / 32)
    );
    assert_eq!(
        second.pitch_millihertz(sound.shift_millihertz),
        Some(sound.shift_millihertz / 6)
    );
}

#[test]
fn the_riot_view_matches_the_registers_and_what_a_read_returns() {
    let mut program = Asm(PROLOGUE.to_vec());
    store_at(&mut program, 0x0281, 0x0f); // SWACNT: the low nibble drives
    store_at(&mut program, 0x0280, 0xa5); // SWCHA latch
    store_at(&mut program, 0x0281, 0xf0); // SWACNT: now the high nibble drives
    store_at(&mut program, 0x0283, 0x30); // SWBCNT: the two output lines of port B
    store_at(&mut program, 0x0282, 0x20); // SWCHB latch
    store_at(&mut program, 0x0296, 0x20); // TIM64T
    let session = stopped_after(program);
    let view = session.a2600_view().unwrap();
    let riot = view.riot;

    // The latches keep what the program wrote, whichever lines drive them.
    assert_eq!((riot.swacnt, riot.swcha_latch), (0xf0, 0xa5));
    assert_eq!((riot.swbcnt, riot.swchb_latch), (0x30, 0x20));
    assert_eq!(riot.interval, 64);
    assert!((1..=64).contains(&riot.remaining));
    // The program stops a few cycles after the load, well inside the first
    // prescaler interval.
    assert!((0x1e..=0x20).contains(&riot.timer), "{:#x}", riot.timer);
    assert!(!riot.timer_flag);
    // What a port reads follows from the latch, the direction and the pins, which
    // the program set: an output line returns its latch bit, an input line its pin.
    // Computed here, not read back through the bus.
    assert_eq!(riot.swcha, 0xa0 | (riot.controller_pins & 0x0f));
    assert_eq!(riot.swchb, 0x20 | (riot.switch_pins & 0xcf));
    assert_eq!(riot.switch_pins, session.system.a2600_switch_pins());
    // The view also equals a bus read, which clears nothing.
    assert_eq!(riot.timer, read(&session, 0x0284));
    assert_eq!(riot.swcha, read(&session, 0x0280));
    assert_eq!(riot.swchb, read(&session, 0x0282));
    let again = session.a2600_view().unwrap();
    assert_eq!(again.riot, view.riot, "taking a view changes nothing");
}

/// A full playfield and a ball that overlaps it, for three lines: only the ball and
/// playfield latch (CXBLPF, bit 7).
fn ball_on_playfield() -> Asm {
    let mut program = Asm(PROLOGUE.to_vec());
    for register in [0x0d, 0x0e, 0x0f] {
        store(&mut program, register, 0xff); // a full playfield
    }
    store(&mut program, 0x0a, 0x30); // CTRLPF: ball width 8
    store(&mut program, 0x1f, 0x02); // ENABL
    program.raw(&[0x85, 0x14]); // RESBL: A still holds 2
    for _ in 0..3 {
        program.raw(&[0x85, 0x02]); // WSYNC
    }
    program
}

#[test]
fn the_collision_matrix_matches_the_latches_a_read_returns() {
    let session = stopped_after(ball_on_playfield());
    let latches = session.a2600_view().unwrap().tia.collisions;

    assert!(latches.hit(A2600Source::Ball, A2600Source::Playfield));
    assert!(latches.hit(A2600Source::Playfield, A2600Source::Ball));
    assert!(!latches.hit(A2600Source::Player0, A2600Source::Player1));
    // The latches the program's picture sets, from the collision table of the TIA
    // spec: CXBLPF D7 alone. The other seven registers hold nothing.
    assert_eq!(latches.registers, [0, 0, 0, 0, 0, 0, 0x80, 0]);
    // A bus read returns the same bits, with the unused low six undriven.
    for (index, &latched) in latches.registers.iter().enumerate() {
        assert_eq!(
            latched,
            read(&session, index as u64) & 0xc0,
            "CX register {index}"
        );
    }
}

#[test]
fn a_cleared_collision_latch_stays_empty_in_the_view_and_on_the_bus() {
    let mut program = ball_on_playfield();
    // Take the ball away, then strobe CXCLR: nothing overlaps afterwards.
    store(&mut program, 0x1f, 0x00); // ENABL off
    store(&mut program, 0x2c, 0x00); // CXCLR
    let session = stopped_after(program);
    let latches = session.a2600_view().unwrap().tia.collisions;

    assert_eq!(latches.registers, [0; 8]);
    assert!(!latches.hit(A2600Source::Ball, A2600Source::Playfield));
    for index in 0..8 {
        assert_eq!(read(&session, index) & 0xc0, 0, "CX register {index}");
    }
}

#[test]
fn a_claim_refuses_the_chip_view() {
    let mut session = boot(Asm(vec![0x02]).image());
    assert!(session.a2600_view().is_ok());
    session
        .enter_integrity_claim(IntegrityClaim::Hardcore)
        .unwrap();
    assert_eq!(session.a2600_view(), Err(DebugError::Refused));
    session.set_integrity_mode(false).unwrap();
    assert!(session.a2600_view().is_ok());
}
