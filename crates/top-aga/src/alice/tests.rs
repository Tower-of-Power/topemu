// SPDX-License-Identifier: MPL-2.0
//! Tests of the chip as a whole. Its parts have their own.

extern crate std;

use std::vec::Vec;

use super::*;
use crate::copper::Instruction;
use crate::counter::LOF;
use crate::interrupts::INT_VERTB;
use crate::lisa::{BPAGEM, BPL32, SPAGEM, SPR32};
use crate::slot::{BLTEN, COPEN, FetchMode, SPREN};

const CLOCKS: u16 = 227;

fn alice() -> Alice {
    Alice::new(Standard::Pal)
}

/// Moves the beam to a position, with every channel idle.
fn go(alice: &mut Alice, line: u16, clock: u8) {
    for _ in 0..u32::from(CLOCKS) * 314 {
        if (alice.counter.line, alice.counter.clock) == (line, clock) {
            return;
        }
        alice.begin(true);
    }
    panic!("the beam does not come to {line}, {clock}");
}

#[test]
fn the_window_opens_and_closes_between_its_lines() {
    let mut alice = alice();
    alice.write(Reg::DIWSTRT, 0x2C81);
    alice.write(Reg::DIWSTOP, 0x2CC1);
    assert_eq!(alice.window.lines(), (0x2C, 0x12C));
    // The line number changes at clock 2.
    go(&mut alice, 0x2B, 1);
    assert!(!alice.window.open);
    alice.begin(true);
    assert!(alice.window.open);
    go(&mut alice, 0x12B, 1);
    assert!(alice.window.open);
    alice.begin(true);
    assert!(!alice.window.open);

    alice.write(Reg::DIWHIGH, 0x0201);
    assert_eq!(alice.window.lines(), (0x12C, 0x22C));
    alice.begin(true);
    assert!(alice.window.open);
    // The stop is below the last line, which closes the window by itself.
    go(&mut alice, 311, 3);
    assert!(!alice.window.open);
    // A stop from 128 on has bit 8 clear.
    alice.write(Reg::DIWSTOP, 0xF4C1);
    assert_eq!(alice.window.lines(), (0x2C, 0xF4));
}

#[test]
fn writes_reach_the_sequencer_and_the_counters_late() {
    let mut alice = alice();
    alice.write(Reg::BPLCON0, 0x1000);
    alice.write(Reg::DDFSTRT, 0x38);
    alice.write(Reg::VPOSW, LOF | 1);
    let seen: [_; 3] = core::array::from_fn(|_| {
        alice.begin(true);
        (
            alice.bplcon0[3],
            alice.fetch_start[2],
            alice.counter.long_field,
        )
    });
    assert_eq!(seen, [(0, 0, false), (0, 0x38, true), (0x1000, 0x38, true)]);
    // The line has changed in the clock of the write.
    assert_eq!(alice.counter.line, 0x101);
}

#[test]
fn a_position_read_is_one_clock_ahead() {
    let mut alice = alice();
    go(&mut alice, 5, 0x40);
    assert_eq!(alice.read(Reg::VHPOSR), Some(0x0541));
    assert_eq!(alice.read(Reg::VPOSR), Some(0x2300));
    assert_eq!(alice.read(Reg::VPOSW), None);
}

#[test]
fn dmacon_sets_and_clears() {
    let mut alice = alice();
    alice.write(Reg::DMACON, 0xFFFF);
    assert_eq!(alice.dmacon, 0x07FF);
    alice.write(Reg::DMACON, 0x0101);
    assert_eq!(alice.dmacon, 0x06FE);
    // The Blitter is at rest with an empty result: only its zero bit shows.
    assert_eq!(
        alice.read(Reg::DMACONR).map(|value| value & 0x47FF),
        Some(0x06FE)
    );
}

#[test]
fn pointer_and_modulo_registers_reach_their_channel() {
    let mut alice = alice();
    for (reg, channel) in [
        (Reg::BLTCPTH, 2),
        (Reg::BLTBPTH, 1),
        (Reg::BLTAPTH, 0),
        (Reg::BLTDPTH, 3),
    ] {
        alice.write(reg, 0x000A);
        alice.write(Reg::new(reg.offset() + 2), 0x1234);
        assert_eq!(alice.blitter.pointer[channel], 0x000A_1234);
    }
    for (reg, channel) in [
        (Reg::BLTCMOD, 2),
        (Reg::BLTBMOD, 1),
        (Reg::BLTAMOD, 0),
        (Reg::BLTDMOD, 3),
    ] {
        alice.write(reg, 0x0040 + reg.offset());
        assert_eq!(alice.blitter.modulo[channel], 0x0040 + reg.offset());
    }
    alice.write(Reg::BLTCON0, 0x0911);
    alice.write(Reg::BLTCON0L, 0xFFF0);
    assert_eq!(alice.blitter.control0, 0x09F0);
}

/// One plane over a whole line, one sprite and a Copper list, each in slots of
/// its own.
#[test]
fn a_line_has_the_owners_of_its_channels() {
    let mut alice = alice();
    for (reg, value) in [
        (Reg::DIWSTRT, 0x2C81),
        (Reg::DIWSTOP, 0x2CC1),
        (Reg::DDFSTRT, 0x38),
        (Reg::DDFSTOP, 0xD0),
        (Reg::BPLCON0, 0x1000),
        (Reg::bitplane_pointer_low(0), 0x4000),
        (Reg::DMACON, 0x8000 | DMAEN | BPLEN | COPEN | SPREN | BLTEN),
        (Reg::COPJMP1, 0),
    ] {
        alice.write(reg, value);
    }
    go(&mut alice, 0x30, 2);
    let (mut planes, mut sprites, mut copper) = (0, 0, 0);
    let first = alice.planes.pointer[0];
    for _ in 0..CLOCKS {
        alice.begin(true);
        let decision = alice.decide();
        match decision.owner {
            Owner::Plane(plane) => {
                let (address, mode) = alice.plane(plane, decision.modulo);
                assert_eq!((address, mode), (first + 2 * planes, FetchMode::Normal));
                planes += 1;
            }
            Owner::Sprite(..) => sprites += 1,
            Owner::Copper => copper += 1,
            _ => {}
        }
        // Every instruction is a SKIP.
        let (end, _) = Instruction::END;
        assert_eq!(alice.copper(decision.copper, |_| end), None);
    }
    assert_eq!(planes, 20);
    assert_eq!(sprites, 0);
    assert!(copper > 0);
}

/// A programmed line ends before the slots of a fixed one, but still has its
/// strobe at the end, so every field raises the interrupt once. Single
/// source for the strobe edge, as in the header of `crate::interrupts`.
#[test]
fn a_programmed_beam_raises_vertical_blank_in_every_field() {
    let mut alice = alice();
    for (reg, value) in [
        (Reg::HTOTAL, 0x71),
        (Reg::VTOTAL, 99),
        (Reg::BEAMCON0, PAL | VARBEAMEN),
    ] {
        alice.write(reg, value);
    }
    let field = 0x72 * 100;
    let mut raised = Vec::new();
    for clock in 0..4 * field {
        alice.begin(true);
        let decision = alice.decide();
        if alice.interrupts(decision, false) & INT_VERTB != 0 {
            raised.push(clock);
        }
    }
    // Reset starts on line zero at clock zero. The first increment comes
    // on the second step, and there are 99 more increments before wrap.
    let first = 1 + 99 * 0x72;
    assert_eq!(raised, [0, 1, 2, 3].map(|n| first + n * field));
}

#[test]
fn alice_routes_independent_bitplane_and_sprite_fetch_modes() {
    let mut alice = alice();
    alice.write(Reg::FMODE, BPL32 | BPAGEM | SPR32);
    alice.write(Reg::bitplane_pointer_low(0), 0x3006);
    alice.write(Reg::BPL1MOD, 2);
    alice.write(Reg::sprite_pointer_low(0), 0x2002);
    // Advance two slots past the writes so LateWrite windows expire (age 2 -> 0).
    for _ in 0..2 {
        alice.planes.late.step();
        alice.sprites.late.step();
    }

    assert_eq!(alice.plane(0, true), (0x3006, FetchMode::Wide64));
    assert_eq!(alice.planes.pointer[0], 0x3008);
    assert_eq!(
        alice.sprite(0, false),
        (0x2002, Reg::SPR0DATA, FetchMode::Wide32)
    );
    assert_eq!(alice.sprites.pointer[0], 0x2006);

    alice.write(Reg::FMODE, BPAGEM | SPR32 | SPAGEM);
    assert_eq!(alice.plane(0, false), (0x3008, FetchMode::DoubleCas16));
    assert_eq!(alice.planes.pointer[0], 0x300C);
    assert_eq!(
        alice.sprite(0, true),
        (0x2006, Reg::SPR0DATB, FetchMode::Wide64)
    );
    assert_eq!(alice.sprites.pointer[0], 0x200E);
}
